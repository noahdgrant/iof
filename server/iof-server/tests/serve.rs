//! `iof-server serve <config>` run as an operator runs it: HTTPS or plain HTTP, the
//! request size limit, and the lock that keeps a second copy off the same data.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, Output, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;

use iof_server_test_support::source;
use source::{Publisher, Source};

const BINARY: &str = env!("CARGO_BIN_EXE_iof-server");

struct Workspace {
    dir: tempfile::TempDir,
}

impl Workspace {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// A configuration on a free port, with `extra` keys for the transport.
    fn config(&self, extra: &str) -> PathBuf {
        self.config_with_edge(
            extra,
            "request_timeout_seconds = 30\ndatabase_wait_ms = 10000\nrate_limit_requests = 1000\n\
             rate_limit_window_seconds = 60\n",
        )
    }

    /// A configuration on a free port, with `extra` keys for the transport and `edge`
    /// for the request timeout and the rate limit.
    fn config_with_edge(&self, extra: &str, edge: &str) -> PathBuf {
        self.config_of_size(100, extra, edge)
    }

    /// As [`Workspace::config_with_edge`], taking bodies of `max_body_bytes`.
    fn config_of_size(&self, max_body_bytes: usize, extra: &str, edge: &str) -> PathBuf {
        let path = self.path("iof.toml");
        let body = format!(
            "listen = \"127.0.0.1:0\"\ndatabase = \"{}\"\nmax_body_bytes = {max_body_bytes}\n{edge}{extra}{}",
            self.path("iof.db").display(),
            self.signer()
        );
        std::fs::write(&path, body).unwrap();
        path
    }

    /// The `[signer]` table for a key file holding the shared test key 1, which `serve`
    /// opens before it listens.
    fn signer(&self) -> String {
        let key = self.path("signing.pem");
        let vectors = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../protocol/vectors/keys");
        std::fs::copy(vectors.join("key-1-private.pem"), &key).unwrap();
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
        format!(
            "[signer]\nkind = \"file\"\npath = \"{}\"\nkey_id = 1\n",
            key.display()
        )
    }

    /// A self-signed certificate for 127.0.0.1, written as the operator's PEM files.
    /// Returns the configuration keys that name them and the certificate itself.
    fn certificate(&self) -> (String, rustls::pki_types::CertificateDer<'static>) {
        let issued = rcgen::generate_simple_self_signed(["127.0.0.1".to_string()]).unwrap();
        std::fs::write(self.path("cert.pem"), issued.cert.pem()).unwrap();
        std::fs::write(self.path("key.pem"), issued.signing_key.serialize_pem()).unwrap();
        let keys = format!(
            "tls_cert = \"{}\"\ntls_key = \"{}\"\n",
            self.path("cert.pem").display(),
            self.path("key.pem").display()
        );
        (keys, issued.cert.der().clone())
    }
}

/// A running server, stopped when dropped.
struct Server {
    child: Child,
    address: SocketAddr,
    stderr: BufReader<ChildStderr>,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Starts the server and waits for the line that says where it serves.
fn start(config: &Path, scheme: &str) -> Server {
    start_trusting(config, scheme, None)
}

/// As [`start`], trusting the certificate authority in `roots` when it downloads.
fn start_trusting(config: &Path, scheme: &str, roots: Option<&Path>) -> Server {
    let mut command = Command::new(BINARY);
    if let Some(roots) = roots {
        command.env("SSL_CERT_FILE", roots);
    }
    start_as(command, config, scheme)
}

/// Starts the server with `command`, which runs the binary with the arguments it is given.
fn start_as(mut command: Command, config: &Path, scheme: &str) -> Server {
    let mut child = command
        .arg("serve")
        .arg(config)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stderr = BufReader::new(child.stderr.take().unwrap());
    let mut line = String::new();
    stderr.read_line(&mut line).unwrap();
    let prefix = format!("iof-server: serving {scheme}://");
    let address = line
        .trim_end()
        .strip_prefix(&prefix)
        .unwrap_or_else(|| panic!("unexpected first line: {line:?}"))
        .parse()
        .unwrap();
    Server {
        child,
        address,
        stderr,
    }
}

impl Server {
    /// Stops the server and returns what it wrote on stderr after the "serving" line.
    fn stop(&mut self) -> String {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let mut rest = String::new();
        self.stderr.read_to_string(&mut rest).unwrap();
        rest
    }
}

fn run(args: &[&Path]) -> Output {
    Command::new(BINARY).args(args).output().unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

/// Sends `request` and returns the whole response, or what arrived before the server
/// closed the connection.
fn exchange(mut stream: impl Read + Write, request: &str) -> String {
    stream.write_all(request.as_bytes()).unwrap();
    let mut response = Vec::new();
    let _ = stream.read_to_end(&mut response);
    String::from_utf8_lossy(&response).into_owned()
}

/// Asks for what is not served, whether or not the web application is built in.
const GET: &str = "GET /v1/nothing HTTP/1.1\r\nHost: iof\r\nConnection: close\r\n\r\n";

fn post(length: usize) -> String {
    format!(
        "POST / HTTP/1.1\r\nHost: iof\r\nConnection: close\r\nContent-Length: {length}\r\n\r\n{}",
        "x".repeat(length)
    )
}

fn status_line(response: &str) -> &str {
    response.lines().next().unwrap_or("")
}

#[test]
fn insecure_http_serves_plain_http() {
    let workspace = Workspace::new();
    let server = start(&workspace.config("insecure_http = true\n"), "http");

    let response = exchange(TcpStream::connect(server.address).unwrap(), GET);

    assert_eq!(status_line(&response), "HTTP/1.1 404 Not Found");
}

#[test]
fn the_operator_api_is_served() {
    let workspace = Workspace::new();
    let server = start(&workspace.config("insecure_http = true\n"), "http");

    let response = exchange(
        TcpStream::connect(server.address).unwrap(),
        "GET /v1/devices HTTP/1.1\r\nHost: iof\r\nConnection: close\r\n\r\n",
    );

    assert_eq!(status_line(&response), "HTTP/1.1 401 Unauthorized");
}

#[test]
fn the_web_ui_is_served_and_says_sign_in_is_off_without_oidc() {
    let workspace = Workspace::new();
    let server = start(&workspace.config("insecure_http = true\n"), "http");

    let response = exchange(
        TcpStream::connect(server.address).unwrap(),
        "GET /api/session HTTP/1.1\r\nHost: iof\r\nConnection: close\r\n\r\n",
    );

    assert_eq!(status_line(&response), "HTTP/1.1 401 Unauthorized");
    assert!(response.contains("\"sign_in\":false"), "{response}");
}

/// The demo image's server says in its log that it is not for production, after the
/// line that says it serves.
#[test]
fn a_server_not_for_production_says_so_at_start() {
    let (one, other) = (Workspace::new(), Workspace::new());
    let mut plain = start(&one.config("insecure_http = true\n"), "http");
    let mut marked = start(
        &other.config("insecure_http = true\nnot_for_production = true\n"),
        "http",
    );

    let warning = "iof-server: this install is for trying IoF and not for production";
    assert!(!plain.stop().contains(warning));
    assert!(marked.stop().contains(warning));
}

#[test]
fn an_oidc_client_secret_others_can_read_stops_the_server() {
    let workspace = Workspace::new();
    let secret = workspace.path("oidc-secret");
    std::fs::write(&secret, "s").unwrap();
    std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o644)).unwrap();
    let oidc = format!(
        "insecure_http = true\n[oidc]\nissuer = \"https://id.example\"\nclient_id = \"iof\"\n\
         client_secret_file = \"{}\"\nredirect_url = \"http://127.0.0.1/callback\"\n\
         session_seconds = 3600\n",
        secret.display()
    );
    let config = workspace.config(&oidc);

    let output = run(&[Path::new("serve"), &config]);

    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("the OIDC client secret file")
            && stderr(&output).contains("can be read by others than its owner"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_certificate_serves_https_and_nothing_in_plain() {
    let workspace = Workspace::new();
    let (keys, certificate) = workspace.certificate();
    let server = start(&workspace.config(&keys), "https");

    let mut roots = rustls::RootCertStore::empty();
    roots.add(certificate).unwrap();
    let client = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_root_certificates(roots)
    .with_no_client_auth();
    let connection =
        rustls::ClientConnection::new(Arc::new(client), "127.0.0.1".try_into().unwrap()).unwrap();
    let tls = rustls::StreamOwned::new(connection, TcpStream::connect(server.address).unwrap());

    assert_eq!(status_line(&exchange(tls, GET)), "HTTP/1.1 404 Not Found");

    let plain = exchange(TcpStream::connect(server.address).unwrap(), GET);
    assert!(
        !plain.starts_with("HTTP/"),
        "plain HTTP answered: {plain:?}"
    );
}

#[test]
fn a_body_over_max_body_bytes_is_refused() {
    let workspace = Workspace::new();
    let server = start(&workspace.config("insecure_http = true\n"), "http");

    let over = exchange(TcpStream::connect(server.address).unwrap(), &post(101));
    let at = exchange(TcpStream::connect(server.address).unwrap(), &post(100));

    assert_eq!(status_line(&over), "HTTP/1.1 413 Payload Too Large");
    assert_eq!(status_line(&at), "HTTP/1.1 404 Not Found");
}

#[test]
fn a_second_copy_on_the_same_data_is_refused() {
    let workspace = Workspace::new();
    let config = workspace.config("insecure_http = true\n");
    let _first = start(&config, "http");
    let refusal = format!(
        "iof-server: another iof-server is using {}: {} is locked\n",
        workspace.path("iof.db").display(),
        workspace.path("iof.db.lock").display()
    );

    let second = run(&[Path::new("serve"), &config]);
    let migrate = run(&[Path::new("migrate"), &config]);

    assert_eq!(second.status.code(), Some(2));
    assert_eq!(stderr(&second), refusal);
    assert_eq!(migrate.status.code(), Some(2));
    assert_eq!(stderr(&migrate), refusal);
}

#[test]
fn the_lock_is_released_when_the_server_stops() {
    let workspace = Workspace::new();
    let config = workspace.config("insecure_http = true\n");
    drop(start(&config, "http"));

    let migrate = run(&[Path::new("migrate"), &config]);

    assert_eq!(
        migrate.status.code(),
        Some(0),
        "stderr: {}",
        stderr(&migrate)
    );
}

#[test]
fn a_certificate_it_cannot_read_is_reported() {
    let workspace = Workspace::new();
    let (keys, _) = workspace.certificate();
    std::fs::remove_file(workspace.path("cert.pem")).unwrap();

    let output = run(&[Path::new("serve"), &workspace.config(&keys)]);

    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).starts_with(&format!(
            "iof-server: cannot read the TLS certificate {}:",
            workspace.path("cert.pem").display()
        )),
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn a_key_that_is_not_pem_is_reported() {
    let workspace = Workspace::new();
    let (keys, _) = workspace.certificate();
    std::fs::write(workspace.path("key.pem"), "not a key").unwrap();

    let output = run(&[Path::new("serve"), &workspace.config(&keys)]);

    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).starts_with(&format!(
            "iof-server: cannot read the TLS key {}:",
            workspace.path("key.pem").display()
        )),
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn a_key_that_does_not_match_the_certificate_is_reported() {
    let workspace = Workspace::new();
    let (keys, _) = workspace.certificate();
    let other = rcgen::KeyPair::generate().unwrap();
    std::fs::write(workspace.path("key.pem"), other.serialize_pem()).unwrap();

    let output = run(&[Path::new("serve"), &workspace.config(&keys)]);

    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).starts_with(&format!(
            "iof-server: the TLS certificate {} and key {} do not make a usable pair:",
            workspace.path("cert.pem").display(),
            workspace.path("key.pem").display()
        )),
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn an_address_in_use_is_reported() {
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = taken.local_addr().unwrap();
    let workspace = Workspace::new();
    let config = workspace.config("insecure_http = true\n");
    let body = std::fs::read_to_string(&config)
        .unwrap()
        .replace("127.0.0.1:0", &address.to_string());
    std::fs::write(&config, body).unwrap();

    let output = run(&[Path::new("serve"), &config]);

    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).starts_with(&format!("iof-server: cannot listen on {address}:")),
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn it_will_not_start_without_max_body_bytes() {
    let workspace = Workspace::new();
    let config = workspace.config("insecure_http = true\n");
    let body = std::fs::read_to_string(&config)
        .unwrap()
        .replace("max_body_bytes = 100\n", "");
    std::fs::write(&config, body).unwrap();

    let output = run(&[Path::new("serve"), &config]);

    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("missing field `max_body_bytes`"),
        "stderr: {}",
        stderr(&output)
    );
    assert!(!workspace.path("iof.db").exists());
}

/// The tables the migrations made, by name.
fn tables(database: &Path) -> Vec<String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let url = format!("sqlite://{}?mode=ro", database.display());
            use sqlx::Connection;
            let mut connection = sqlx::SqliteConnection::connect(&url).await.unwrap();
            sqlx::query_scalar(
                "SELECT name FROM sqlite_schema WHERE type = 'table' \
                 AND name NOT LIKE 'sqlite_%' AND name NOT LIKE '_sqlx_%' ORDER BY name",
            )
            .fetch_all(&mut connection)
            .await
            .unwrap()
        })
}

#[test]
fn serve_applies_the_migrations_first() {
    let workspace = Workspace::new();
    let _server = start(&workspace.config("insecure_http = true\n"), "http");

    assert_eq!(
        tables(&workspace.path("iof.db")),
        [
            "api_keys",
            "change_log",
            "change_log_flags",
            "decision_hooks",
            "deleted_flags",
            "device_fields",
            "device_flags",
            "device_sets",
            "devices",
            "disabled_flags",
            "field_definitions",
            "flag_attachments",
            "flag_fields",
            "flag_limits",
            "flag_owners",
            "flag_templates",
            "flags",
            "frozen_devices",
            "frozen_flags",
            "group_conditions",
            "group_devices",
            "groups",
            "install_log",
            "loose_devices",
            "loose_freezes",
            "meta",
            "people",
            "person_access",
            "plugin_entries",
            "plugin_events",
            "plugin_maximum",
            "plugin_storage",
            "plugin_timers",
            "plugins",
            "projects",
            "publishers",
            "retries",
            "sessions",
            "settings",
            "sign_ins",
            "standing_exclusions",
            "team_members",
            "teams",
            "webhook_deliveries",
            "webhooks",
        ]
    );
}

#[test]
fn serve_stops_when_migration_fails() {
    let workspace = Workspace::new();
    std::fs::create_dir(workspace.path("iof.db")).unwrap();
    let mut child = Command::new(BINARY)
        .arg("serve")
        .arg(workspace.config("insecure_http = true\n"))
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // A server that started anyway is killed when this guard drops, so the test fails
    // instead of waiting on it.
    struct Kill(Child);
    impl Drop for Kill {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let mut stderr = BufReader::new(child.stderr.take().unwrap());
    let mut child = Kill(child);

    let mut line = String::new();
    stderr.read_line(&mut line).unwrap();

    assert!(
        line.starts_with(&format!(
            "iof-server: cannot open the database {}:",
            workspace.path("iof.db").display()
        )),
        "first line: {line:?}"
    );
    assert_eq!(child.0.wait().unwrap().code(), Some(2));
}

#[test]
fn each_request_is_logged_with_its_peer_and_status() {
    let workspace = Workspace::new();
    let mut server = start(&workspace.config("insecure_http = true\n"), "http");
    let stream = TcpStream::connect(server.address).unwrap();
    let peer = stream.local_addr().unwrap();

    exchange(
        stream,
        "GET /v1/nothing?key=secret HTTP/1.1\r\nHost: iof\r\nConnection: close\r\n\r\n",
    );

    assert_eq!(
        server.stop(),
        format!("iof-server: {peer} GET /v1/nothing 404\n")
    );
}

#[test]
fn requests_over_the_rate_limit_are_refused() {
    let workspace = Workspace::new();
    let config = workspace.config_with_edge(
        "insecure_http = true\n",
        "request_timeout_seconds = 30\ndatabase_wait_ms = 10000\nrate_limit_requests = 2\n\
         rate_limit_window_seconds = 3600\n",
    );
    let mut server = start(&config, "http");

    let statuses: Vec<String> = (0..3)
        .map(|_| {
            let response = exchange(TcpStream::connect(server.address).unwrap(), GET);
            status_line(&response).to_string()
        })
        .collect();

    assert_eq!(
        statuses,
        [
            "HTTP/1.1 404 Not Found",
            "HTTP/1.1 404 Not Found",
            "HTTP/1.1 429 Too Many Requests",
        ]
    );
    let logged = server.stop();
    assert_eq!(
        logged
            .lines()
            .map(|line| line.rsplit(' ').next().unwrap())
            .collect::<Vec<_>>(),
        ["404", "404", "429"],
        "{logged}"
    );
}

/// Asks for one of the health check's routes.
fn health(server: &Server, route: &str) -> String {
    let response = exchange(
        TcpStream::connect(server.address).unwrap(),
        &format!("GET /health/{route} HTTP/1.1\r\nHost: iof\r\nConnection: close\r\n\r\n"),
    );
    // Neither answer holds anything of the install.
    assert_eq!(response.split_once("\r\n\r\n").unwrap().1, "");
    status_line(&response).to_owned()
}

const YES: &str = "HTTP/1.1 200 OK";
const NO: &str = "HTTP/1.1 503 Service Unavailable";

/// Asks whether the server can serve until it answers `status`.
fn wait_until_ready_is(server: &Server, status: &str) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while health(server, "ready") != status {
        assert!(Instant::now() < deadline, "never answered {status}");
        // pause: the server tells nobody when its health changes.
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// IOF-414: the health check takes no key, uses up no peer's requests, which a load
/// balancer shares with every client behind it, and writes nothing to the log.
#[test]
fn the_health_check_passes_no_edge() {
    let workspace = Workspace::new();
    let config = workspace.config_with_edge(
        "insecure_http = true\n",
        "request_timeout_seconds = 30\ndatabase_wait_ms = 10000\nrate_limit_requests = 1\n\
         rate_limit_window_seconds = 3600\n",
    );
    let mut server = start(&config, "http");

    for _ in 0..3 {
        assert_eq!(health(&server, "live"), YES);
        assert_eq!(health(&server, "ready"), YES);
    }
    let served = exchange(TcpStream::connect(server.address).unwrap(), GET);
    let refused = exchange(TcpStream::connect(server.address).unwrap(), GET);
    assert_eq!(health(&server, "ready"), YES);

    assert_eq!(status_line(&served), "HTTP/1.1 404 Not Found");
    assert_eq!(status_line(&refused), "HTTP/1.1 429 Too Many Requests");
    let logged = server.stop();
    assert_eq!(logged.lines().count(), 2, "{logged}");
}

/// IOF-414: a server whose database is gone is alive and cannot serve, and can again once
/// it is back.
#[test]
fn a_server_that_cannot_read_its_database_says_it_cannot_serve() {
    let workspace = Workspace::new();
    let server = start(&workspace.config("insecure_http = true\n"), "http");
    let away = workspace.path("away.db");

    std::fs::rename(workspace.path("iof.db"), &away).unwrap();
    wait_until_ready_is(&server, NO);
    let alive = health(&server, "live");
    std::fs::rename(&away, workspace.path("iof.db")).unwrap();
    wait_until_ready_is(&server, YES);

    assert_eq!(alive, YES);
}

/// IOF-415: while another holds the database, so requests that need it are refused, the
/// server says it can serve, at once.
#[test]
fn a_server_that_is_only_busy_says_it_can_serve() {
    use sqlx::Connection;
    let workspace = Workspace::new();
    let config = workspace.config_with_edge(
        "insecure_http = true\n",
        "request_timeout_seconds = 30\ndatabase_wait_ms = 200\nrate_limit_requests = 1000\n\
         rate_limit_window_seconds = 60\n",
    );
    let key = admin(&config);
    let server = start(&config, "http");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut holding = runtime.block_on(async {
        let url = format!("sqlite://{}", workspace.path("iof.db").display());
        let mut connection = sqlx::SqliteConnection::connect(&url).await.unwrap();
        sqlx::raw_sql("BEGIN IMMEDIATE")
            .execute(&mut connection)
            .await
            .unwrap();
        connection
    });

    // Past several of the server's own reads of the database.
    let until = Instant::now() + Duration::from_secs(4);
    let address = server.address;
    let changes: Vec<_> = (0..4)
        .map(|_| {
            let key = key.clone();
            std::thread::spawn(move || {
                let mut refused = 0;
                while Instant::now() < until {
                    let answer = api_post(address, &key, "/v1/flags", "{\"name\": \"f\"}");
                    refused += usize::from(status_line(&answer) == NO);
                }
                refused
            })
        })
        .collect();
    let mut asked = 0;
    while Instant::now() < until {
        assert_eq!(health(&server, "ready"), YES);
        assert_eq!(health(&server, "live"), YES);
        asked += 1;
        // pause: the pace of a health check.
        std::thread::sleep(Duration::from_millis(20));
    }

    let refused: usize = changes.into_iter().map(|one| one.join().unwrap()).sum();
    assert!(refused > 0, "no change was refused");
    assert!(asked > 1, "the health check waited for the database");
    runtime.block_on(async {
        sqlx::raw_sql("ROLLBACK")
            .execute(&mut holding)
            .await
            .unwrap();
    });
}

impl Server {
    fn signal(&self, name: &str) {
        let sent = Command::new("kill")
            .args([format!("-{name}"), self.child.id().to_string()])
            .status();
        assert!(sent.unwrap().success());
    }

    /// Reads what it says until a line that starts with `start`, and returns the rest of it.
    fn wait_for(&mut self, start: &str) -> String {
        let mut line = String::new();
        while !line.starts_with(start) {
            line.clear();
            let read = self.stderr.read_line(&mut line).unwrap();
            assert!(read > 0, "the server never said {start:?}");
        }
        line[start.len()..].trim_end().to_owned()
    }

    /// Waits until it ends by itself, and returns its exit code and the rest it said.
    fn ended(&mut self) -> (Option<i32>, String) {
        let mut rest = String::new();
        self.stderr.read_to_string(&mut rest).unwrap();
        (self.child.wait().unwrap().code(), rest)
    }
}

const FLAG: &str = "{\"name\": \"f\"}";

/// Sends a request that creates a flag, but for its body, and returns once its route waits
/// for that: the request is under way until the body is sent.
fn under_way(server: &Server, key: &str) -> TcpStream {
    let mut stream = TcpStream::connect(server.address).unwrap();
    let head = format!(
        "POST /v1/flags HTTP/1.1\r\nHost: iof\r\nAuthorization: Bearer {key}\r\n\
         Content-Type: application/json\r\nExpect: 100-continue\r\nContent-Length: {}\r\n\r\n",
        FLAG.len()
    );
    stream.write_all(head.as_bytes()).unwrap();
    let mut going = [0; 25];
    stream.read_exact(&mut going).unwrap();
    assert_eq!(&going, b"HTTP/1.1 100 Continue\r\n\r\n");
    stream
}

/// IOF-416: told to stop, by either signal, the server closes the connections nothing is
/// asked on, takes no more, answers what it has under way and ends well. Its metrics can be
/// read meanwhile.
#[test]
fn a_server_told_to_stop_finishes_the_request_under_way() {
    for signal in ["TERM", "INT"] {
        let workspace = Workspace::new();
        let config = workspace.config("insecure_http = true\nmetrics_listen = \"127.0.0.1:0\"\n");
        let key = admin(&config);
        let mut server = start(&config, "http");
        let metrics = server.wait_for("iof-server: metrics on http://");
        let metrics = metrics.strip_suffix("/metrics").unwrap();
        let mut idle = TcpStream::connect(server.address).unwrap();
        idle.write_all(b"GET /health/live HTTP/1.1\r\nHost: iof\r\n\r\n")
            .unwrap();
        idle.read_exact(&mut [0; 15]).unwrap();
        let mut request = under_way(&server, &key);

        server.signal(signal);
        server.wait_for("iof-server: told to stop");
        // Ends only once the server closes it.
        idle.read_to_end(&mut Vec::new()).unwrap();
        // The listener closes beside the idle connection, in no set order.
        let deadline = Instant::now() + Duration::from_secs(20);
        while TcpStream::connect(server.address).is_ok() {
            assert!(Instant::now() < deadline, "{signal}: it takes connections");
            // pause: the server does not say when its listener closes.
            std::thread::sleep(Duration::from_millis(10));
        }
        let measured = exchange(
            TcpStream::connect(metrics).unwrap(),
            "GET /metrics HTTP/1.1\r\nHost: iof\r\nConnection: close\r\n\r\n",
        );
        let running = server.child.try_wait().unwrap().is_none();
        request.write_all(FLAG.as_bytes()).unwrap();
        let mut answer = String::new();
        request.read_to_string(&mut answer).unwrap();
        let (code, rest) = server.ended();

        assert_eq!(status_line(&measured), YES, "{signal}");
        assert!(running, "{signal}: it ended with a request under way");
        assert_eq!(status_line(&answer), "HTTP/1.1 201 Created", "{signal}");
        assert!(answer.contains("connection: close"), "{signal}: {answer}");
        assert_eq!(code, Some(0), "{signal}: {rest}");
        assert!(rest.ends_with("iof-server: stopped\n"), "{signal}: {rest}");
    }
}

/// When the one device in the database last checked in, as it is stored.
fn stored_check_in(database: &Path) -> i64 {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let mut connection = iof_server::database::open(database).await.unwrap();
            sqlx::query_scalar("SELECT last_check_in FROM devices")
                .fetch_one(&mut connection)
                .await
                .unwrap()
        })
}

/// The time of a check-in the server holds, and has not written, is written as it stops.
#[test]
fn a_server_told_to_stop_writes_the_last_check_in_times_it_holds() {
    let workspace = Workspace::new();
    let config = workspace.config("insecure_http = true\n");
    let key = admin(&config);
    let mut server = start(&config, "http");
    let body = "{\"name\": \"gateway\", \"kind\": \"connector\"}";
    let made = api_post(server.address, &key, "/v1/keys", body);
    let made: serde_json::Value =
        serde_json::from_str(made.split_once("\r\n\r\n").unwrap().1).unwrap();
    let connector = made["key"].as_str().unwrap();
    let check_in = || {
        let path = "/connector/v1/devices/d/check-ins";
        let answer = api_post(server.address, connector, path, "{}");
        assert_eq!(status_line(&answer), YES, "{answer}");
    };
    check_in();
    let first = stored_check_in(&workspace.path("iof.db"));
    // pause: so that the clock tells the two check-ins apart.
    std::thread::sleep(Duration::from_millis(20));

    let second = iof_server::api::system_time();
    check_in();
    server.signal("TERM");
    let (code, said) = server.ended();

    assert_eq!(code, Some(0), "{said}");
    let stored = stored_check_in(&workspace.path("iof.db"));
    assert!(
        first < second && second <= stored,
        "{first} {second} {stored}"
    );
}

/// IOF-416: a request that outlasts `stop_timeout_seconds` is cut off, and the server says
/// so.
#[test]
fn a_server_told_to_stop_waits_no_longer_than_stop_timeout() {
    let workspace = Workspace::new();
    let config = workspace.config("insecure_http = true\nstop_timeout_seconds = 1\n");
    let key = admin(&config);
    let mut server = start(&config, "http");
    let mut request = under_way(&server, &key);

    server.signal("TERM");
    let (code, said) = server.ended();
    let mut answer = String::new();
    let _ = request.read_to_string(&mut answer);

    assert_eq!(answer, "");
    assert_eq!(code, Some(0), "{said}");
    assert!(
        said.contains("iof-server: stop_timeout_seconds ran out: cut off 1 connections\n"),
        "{said}"
    );
}

#[test]
fn a_second_signal_stops_the_server_at_once() {
    let workspace = Workspace::new();
    let config = workspace.config("insecure_http = true\n");
    let key = admin(&config);
    let mut server = start(&config, "http");
    let _request = under_way(&server, &key);

    server.signal("TERM");
    server.wait_for("iof-server: told to stop");
    server.signal("INT");
    let (code, rest) = server.ended();

    assert_eq!(code, Some(0), "{rest}");
    assert_eq!(
        rest,
        "iof-server: told again to stop: stopping with requests unfinished\n"
    );
}

#[test]
fn a_request_that_stalls_is_cut_off() {
    let workspace = Workspace::new();
    let config = workspace.config_with_edge(
        "insecure_http = true\n",
        "request_timeout_seconds = 1\ndatabase_wait_ms = 500\nrate_limit_requests = 1000\n\
         rate_limit_window_seconds = 60\n",
    );
    let server = start(&config, "http");
    let mut stream = TcpStream::connect(server.address).unwrap();
    // Only a guard: the server closes the connection long before this.
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(20)))
        .unwrap();

    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: iof\r\n")
        .unwrap();
    let mut response = Vec::new();
    let read = stream.read_to_end(&mut response);

    assert!(
        read.is_ok(),
        "the server kept the connection open: {read:?}"
    );
    let response = String::from_utf8_lossy(&response);
    assert!(
        response.is_empty() || status_line(&response) == "HTTP/1.1 408 Request Timeout",
        "{response:?}"
    );
}

#[test]
fn a_tls_handshake_that_stalls_is_cut_off() {
    let workspace = Workspace::new();
    let (keys, _) = workspace.certificate();
    let config = workspace.config_with_edge(
        &keys,
        "request_timeout_seconds = 1\ndatabase_wait_ms = 500\nrate_limit_requests = 1000\n\
         rate_limit_window_seconds = 60\n",
    );
    let server = start(&config, "https");
    let mut stream = TcpStream::connect(server.address).unwrap();
    // Only a guard: axum-server's own handshake timeout is 10 seconds, the configured
    // one is 1.
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();

    let mut response = Vec::new();
    let read = stream.read_to_end(&mut response);

    assert!(
        read.is_ok(),
        "the server kept the connection open: {read:?}"
    );
    assert_eq!(response, b"");
}

/// Sends one operator API request with `token` and returns the status line.
fn operator(server: &Server, token: &str, method: &str, path: &str, body: &str) -> String {
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: iof\r\nConnection: close\r\n\
         Authorization: Bearer {token}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\n\r\n{body}",
        body.len()
    );
    exchange(TcpStream::connect(server.address).unwrap(), &request)
}

/// The settings `serve` left in the database, as (flag, scope, value).
fn settings(database: &Path) -> Vec<(String, String, String)> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let url = format!("sqlite://{}?mode=ro", database.display());
            use sqlx::Connection;
            let mut connection = sqlx::SqliteConnection::connect(&url).await.unwrap();
            sqlx::query_as("SELECT flag, scope, value FROM settings ORDER BY flag, scope")
                .fetch_all(&mut connection)
                .await
                .unwrap()
        })
}

/// Serves a configuration with `extra` keys, then over HTTP creates a flag, sets it on
/// for all devices, disables it and enables it. Returns the settings left afterwards.
fn settings_after_enabling(extra: &str) -> Vec<(String, String, String)> {
    let workspace = Workspace::new();
    let config = workspace.config(&format!("insecure_http = true\n{extra}"));
    let init = run(&[Path::new("init"), &config, Path::new("alice")]);
    assert!(init.status.success(), "init failed: {}", stderr(&init));
    let token = String::from_utf8(init.stdout).unwrap().trim().to_owned();
    let mut server = start(&config, "http");

    let steps = [
        ("POST", "/v1/flags", r#"{"name":"new-radio"}"#),
        (
            "PUT",
            "/v1/flags/new-radio/settings/all",
            r#"{"value":"on"}"#,
        ),
        ("PUT", "/v1/flags/new-radio/disable", ""),
        ("DELETE", "/v1/flags/new-radio/disable", ""),
    ]
    .map(|(method, path, body)| {
        status_line(&operator(&server, &token, method, path, body)).to_owned()
    });
    server.stop();

    assert_eq!(
        steps,
        [
            "HTTP/1.1 201 Created",
            "HTTP/1.1 204 No Content",
            "HTTP/1.1 204 No Content",
            "HTTP/1.1 204 No Content",
        ]
    );
    settings(&workspace.path("iof.db"))
}

#[test]
fn enabling_a_flag_follows_restore_on_enable_in_the_config() {
    let kept = settings_after_enabling("restore_on_enable = true\n");
    let cleared = settings_after_enabling("");

    assert_eq!(
        kept,
        [("new-radio".to_owned(), "all".to_owned(), "on".to_owned())]
    );
    assert_eq!(cleared, []);
}

#[test]
fn it_will_not_start_with_a_key_file_others_can_read() {
    let workspace = Workspace::new();
    let config = workspace.config("insecure_http = true\n");
    let key = workspace.path("signing.pem");
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o644)).unwrap();

    let output = run(&[Path::new("serve"), &config]);

    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        stderr(&output),
        format!(
            "iof-server: the key file {} can be read by others than its owner; run chmod 600 on it\n",
            key.display()
        )
    );
}

// A signing key belongs to one project: IOF-190.

#[test]
fn a_project_given_the_default_projects_key_stops_the_server() {
    let workspace = Workspace::new();
    // The `[signer]` table follows, and writes the key this table names.
    let config = workspace.config(&format!(
        "insecure_http = true\n[projects.lab.signer]\nkind = \"file\"\npath = \"{}\"\nkey_id = 2\n",
        workspace.path("signing.pem").display()
    ));

    let output = run(&[Path::new("serve"), &config]);

    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output)
            .contains("the default project and the project \"lab\" have the same signing key"),
        "{}",
        stderr(&output)
    );
}

/// Which project is the default is the database's, so a signer table of its name is refused
/// at start, when the server can see it (IOF-190, IOF-386).
#[test]
fn a_signer_table_of_the_default_projects_name_stops_the_server() {
    let workspace = Workspace::new();
    let other = workspace.path("other.pem");
    std::fs::copy(
        iof_protocol::vectors::path("keys/key-2-private.pem"),
        &other,
    )
    .unwrap();
    std::fs::set_permissions(&other, std::fs::Permissions::from_mode(0o600)).unwrap();
    let config = workspace.config(&format!(
        "insecure_http = true\n[projects.default.signer]\nkind = \"file\"\npath = \"{}\"\n\
         key_id = 2\n",
        other.display()
    ));

    let output = run(&[Path::new("serve"), &config]);

    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(
        stderr(&output).contains(
            "[projects.default.signer] names the default project, which signs with [signer]"
        ),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_project_signer_that_cannot_be_opened_stops_the_server() {
    let workspace = Workspace::new();
    let config = workspace.config(
        "insecure_http = true\n[projects.lab.signer]\nkind = \"file\"\npath = \"missing.pem\"\n\
         key_id = 2\n",
    );

    let output = run(&[Path::new("serve"), &config]);

    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("the signer of the project \"lab\""),
        "{}",
        stderr(&output)
    );
}

/// Makes the first admin key of the configuration's database.
fn admin(config: &Path) -> String {
    let output = run(&[Path::new("init"), config, Path::new("alice")]);
    assert!(output.status.success(), "{}", stderr(&output));
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// A POST of `body` to the operator API with `key`.
fn api_post(address: SocketAddr, key: &str, path: &str, body: &str) -> String {
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: iof\r\nConnection: close\r\nAuthorization: Bearer {key}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    exchange(TcpStream::connect(address).unwrap(), &request)
}

const WEBHOOKS: &str = "insecure_http = true\n[webhooks]\ntimeout_seconds = 30\nattempts = 2\n\
                        first_retry_seconds = 30\nkeep_seconds = 60\nallow_http = true\n";

#[test]
fn the_server_sends_what_is_queued_and_warns_once_webhooks_are_turned_off() {
    let workspace = Workspace::new();
    let receiver = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", receiver.local_addr().unwrap());
    let config = workspace.config(WEBHOOKS);
    let key = admin(&config);
    let mut server = start(&config, "http");

    let registered = api_post(
        server.address,
        &key,
        "/v1/webhooks",
        &format!("{{\"url\":\"{url}\",\"events\":[\"flag.created\"]}}"),
    );
    api_post(server.address, &key, "/v1/flags", "{\"name\":\"f\"}");
    // The test waits for the delivery itself: accept returns when it arrives.
    let (mut delivery, _) = receiver.accept().unwrap();
    let mut first = [0; 15];
    delivery.read_exact(&mut first).unwrap();
    server.stop();

    assert_eq!(status_line(&registered), "HTTP/1.1 201 Created");
    assert_eq!(&first, b"POST / HTTP/1.1");

    // Without the table the server says that nothing will send, and registers no more.
    let config = workspace.config("insecure_http = true\n");
    let mut off = Command::new(BINARY)
        .arg("serve")
        .arg(&config)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(off.stderr.take().unwrap()).lines();
    let warning = lines.next().unwrap().unwrap();
    let serving = lines.next().unwrap().unwrap();
    let address = serving.rsplit("//").next().unwrap().parse().unwrap();
    let refused = api_post(
        address,
        &key,
        "/v1/webhooks",
        &format!("{{\"url\":\"{url}\",\"events\":[\"flag.created\"]}}"),
    );
    off.kill().unwrap();
    off.wait().unwrap();

    assert_eq!(
        warning,
        "iof-server: 1 webhook endpoints are registered and the configuration has no \
         [webhooks] table: their events are queued and not sent"
    );
    assert_eq!(status_line(&refused), "HTTP/1.1 409 Conflict");
}

const HOOKS_EDGE: &str = "request_timeout_seconds = 30\ndatabase_wait_ms = 10000\nrate_limit_requests = 1000\n\
                          rate_limit_window_seconds = 60\n";

/// `[decision_hooks]` and the request timeout reach both the API and the web UI of a
/// running server.
#[test]
fn serve_gives_the_api_and_the_web_ui_the_decision_hook_settings() {
    let workspace = Workspace::new();
    let secret = workspace.path("oidc-secret");
    std::fs::write(&secret, "s").unwrap();
    std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o600)).unwrap();
    let config = workspace.config_of_size(
        1000,
        &format!(
            "insecure_http = true\n[decision_hooks]\nallow_http = true\n\
             [oidc]\nissuer = \"https://id.example\"\nclient_id = \"iof\"\n\
             client_secret_file = \"{}\"\nredirect_url = \"http://127.0.0.1/callback\"\n\
             session_seconds = 3600\ngroups_claim = \"groups\"\n",
            secret.display()
        ),
        HOOKS_EDGE,
    );
    let init = run(&[Path::new("init"), &config, Path::new("alice")]);
    assert!(init.status.success(), "init failed: {}", stderr(&init));
    let token = String::from_utf8(init.stdout).unwrap().trim().to_owned();
    let session = admin_session(&workspace.path("iof.db"));
    let server = start(&config, "http");
    let register = |url: &str, timeout: u32| {
        let body = format!(r#"{{"url":"{url}","timeout_ms":{timeout},"on_no_answer":"deny"}}"#);
        operator(&server, &token, "POST", "/v1/decision-hooks", &body)
    };

    let made = register("http://127.0.0.1:9/a", 100);
    let slow = register("http://127.0.0.1:9/b", 30_000);

    assert_eq!(status_line(&made), "HTTP/1.1 201 Created", "{made}");
    assert!(
        slow.contains("under the server's request timeout of 30000 ms"),
        "{slow}"
    );

    let browse = |method: &str, path: &str, csrf: &str, body: &str| {
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: iof\r\nConnection: close\r\n\
             Cookie: iof_session={session}\r\nX-IoF-CSRF: {csrf}\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        exchange(TcpStream::connect(server.address).unwrap(), &request)
    };
    let signed_in = browse("GET", "/api/session", "", "");
    let at = signed_in.find("\"csrf\":\"").unwrap() + 8;
    let csrf = &signed_in[at..at + 64];
    let register = |url: &str, timeout: u32| {
        let body = format!(r#"{{"url":"{url}","timeout_ms":{timeout},"on_no_answer":"deny"}}"#);
        browse("POST", "/api/v1/decision-hooks", csrf, &body)
    };

    let made = register("http://127.0.0.1:9/c", 100);
    let slow = register("http://127.0.0.1:9/d", 30_000);

    assert_eq!(status_line(&made), "HTTP/1.1 201 Created", "{made}");
    assert!(
        slow.contains("under the server's request timeout of 30000 ms"),
        "{slow}"
    );
}

/// Makes a system admin who is signed in, and returns the session's token.
fn admin_session(database: &Path) -> String {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let mut connection = iof_server::database::open(database).await.unwrap();
            let pool = iof_server::database::pool(database).await.unwrap();
            let identity = iof_server::oidc::Identity {
                subject: "sub-ada".to_owned(),
                name: "Ada".to_owned(),
                groups: Vec::new(),
            };
            let now = iof_server::api::system_time();
            let signed_in = iof_server::people::sign_in(
                &pool,
                "https://id.example",
                &identity,
                &[],
                now,
                now + 3_600_000,
            )
            .await
            .unwrap();
            iof_server::people::set_system_admin(&mut connection, signed_in.person, true)
                .await
                .unwrap();
            signed_in.token
        })
}

#[test]
fn serve_warns_of_a_hook_whose_timeout_is_no_longer_under_the_request_timeout() {
    let workspace = Workspace::new();
    let config = workspace.config_of_size(1000, "insecure_http = true\n", HOOKS_EDGE);
    let init = run(&[Path::new("init"), &config, Path::new("alice")]);
    assert!(init.status.success(), "init failed: {}", stderr(&init));
    let token = String::from_utf8(init.stdout).unwrap().trim().to_owned();
    let mut server = start(&config, "http");
    let body = r#"{"url":"https://d.example","timeout_ms":20000,"on_no_answer":"allow"}"#;
    let made = operator(&server, &token, "POST", "/v1/decision-hooks", body);
    assert_eq!(status_line(&made), "HTTP/1.1 201 Created", "{made}");
    server.stop();
    let shorter = HOOKS_EDGE.replace("= 30\n", "= 20\n");
    let config = workspace.config_of_size(1000, "insecure_http = true\n", &shorter);

    // The warning comes before the line that says where the server serves.
    let mut child = Command::new(BINARY)
        .arg("serve")
        .arg(config)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stderr.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let _ = child.kill();
    let _ = child.wait();

    assert_eq!(
        line,
        "iof-server: 1 decision hooks have a timeout that is not under request_timeout_seconds: \
         a change they are silent about fails, whatever their rule says\n"
    );
}

#[test]
fn mcp_is_served_to_a_key_behind_the_edge() {
    let workspace = Workspace::new();
    let config = workspace.config("insecure_http = true\n");
    let init = run(&[Path::new("init"), &config, Path::new("alice")]);
    assert!(init.status.success(), "init failed: {}", stderr(&init));
    let token = String::from_utf8(init.stdout).unwrap().trim().to_owned();
    let server = start(&config, "http");
    let post = |authorization: &str, body: &str| {
        let request = format!(
            "POST /mcp HTTP/1.1\r\nHost: iof.example.net\r\nConnection: close\r\n\
             Accept: application/json, text/event-stream\r\n\
             Content-Type: application/json\r\n{authorization}\
             Content-Length: {}\r\n\r\n{body}",
            body.len()
        );
        exchange(TcpStream::connect(server.address).unwrap(), &request)
    };
    let key = format!("Authorization: Bearer {token}\r\n");
    let ping = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;

    let answered = post(&key, ping);
    assert_eq!(status_line(&answered), "HTTP/1.1 200 OK", "{answered}");
    assert!(answered.contains(r#""id":1"#), "{answered}");
    assert_eq!(status_line(&post("", ping)), "HTTP/1.1 401 Unauthorized");
    // The configuration's max_body_bytes is 100.
    let long = format!("{ping}{}", " ".repeat(101 - ping.len()));
    assert_eq!(
        status_line(&post(&key, &long)),
        "HTTP/1.1 413 Payload Too Large"
    );
}

/// A `[[plugins]]` entry for `watch`, whose component is written to `watch.wasm`.
fn plugin_entry(workspace: &Workspace, call_timeout_ms: u64, enabled: bool) -> String {
    let file = workspace.path("watch.wasm");
    std::fs::write(
        &file,
        wat::parse_str(include_str!("support/text.wat")).unwrap(),
    )
    .unwrap();
    format!(
        "insecure_http = true\n[[plugins]]\nname = \"watch\"\nfile = \"{}\"\n\
         memory_bytes = 1048576\ncall_timeout_ms = {call_timeout_ms}\nenabled = {enabled}\n",
        file.display()
    )
}

#[test]
fn serve_installs_the_plugins_the_configuration_names() {
    let workspace = Workspace::new();
    let config = workspace.config_of_size(1000, &plugin_entry(&workspace, 1000, true), HOOKS_EDGE);
    let init = run(&[Path::new("init"), &config, Path::new("alice")]);
    assert!(init.status.success(), "init failed: {}", stderr(&init));
    let token = String::from_utf8(init.stdout).unwrap().trim().to_owned();
    let server = start(&config, "http");

    let shown = operator(&server, &token, "GET", "/v1/plugins/watch", "");

    assert_eq!(status_line(&shown), "HTTP/1.1 200 OK", "{shown}");
    assert!(shown.contains(r#""enabled":true"#), "{shown}");
}

#[test]
fn serve_applies_the_configured_publishers_and_signature_rule() {
    let workspace = Workspace::new();
    let source = Source::start();
    let acme = Publisher::new();
    let entry = format!(
        "insecure_http = true\nrequire_plugin_signatures = true\n[[publishers]]\n\
         name = \"acme\"\nkey = \"{}\"\nfingerprint = \"{}\"\n",
        acme.key, acme.fingerprint
    );
    let config = workspace.config_of_size(10_000, &entry, HOOKS_EDGE);
    let init = run(&[Path::new("init"), &config, Path::new("alice")]);
    assert!(init.status.success(), "init failed: {}", stderr(&init));
    let token = String::from_utf8(init.stdout).unwrap().trim().to_owned();
    std::fs::write(workspace.path("ca.pem"), &source.pem).unwrap();
    let server = start_trusting(&config, "http", Some(&workspace.path("ca.pem")));

    let publishers = operator(&server, &token, "GET", "/v1/publishers", "");
    assert!(publishers.contains(&acme.fingerprint), "{publishers}");

    let component = wat::parse_str(include_str!("support/text.wat")).unwrap();
    let body = format!(
        r#"{{"name":"watch","component":"{}"}}"#,
        BASE64.encode(&component)
    );
    let unsigned = operator(&server, &token, "POST", "/v1/plugins", &body);
    assert_eq!(status_line(&unsigned), "HTTP/1.1 400 Bad Request");
    assert!(unsigned.contains("missing signature"), "{unsigned}");

    // max_body_bytes also bounds what is downloaded.
    source.put("/large.wasm", &[0; 10_001]);
    let body = format!(r#"{{"source":"{}/large.wasm"}}"#, source.url);
    let large = operator(&server, &token, "POST", "/v1/plugins", &body);
    assert!(
        large.contains("larger than the server's max_body_bytes"),
        "{large}"
    );
}

#[test]
fn serve_refuses_to_start_when_a_configured_plugin_cannot_be_read() {
    let workspace = Workspace::new();
    let entry = plugin_entry(&workspace, 1000, true);
    std::fs::remove_file(workspace.path("watch.wasm")).unwrap();
    let config = workspace.config_of_size(1000, &entry, HOOKS_EDGE);

    let output = run(&[Path::new("serve"), &config]);

    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("the plugin \"watch\": cannot read"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn serve_warns_of_a_hook_plugin_whose_timeout_is_not_under_the_request_timeout() {
    let workspace = Workspace::new();
    let entry = plugin_entry(&workspace, 25_000, true);
    let config = workspace.config_of_size(1000, &entry, HOOKS_EDGE);
    let init = run(&[Path::new("init"), &config, Path::new("alice")]);
    assert!(init.status.success(), "init failed: {}", stderr(&init));
    let token = String::from_utf8(init.stdout).unwrap().trim().to_owned();
    let mut server = start(&config, "http");
    let grant = r#"{"projects":["default"],"decision_hook":{"on_no_answer":"deny"}}"#;
    let made = operator(&server, &token, "PUT", "/v1/plugins/watch/grant", grant);
    assert_eq!(status_line(&made), "HTTP/1.1 204 No Content", "{made}");
    server.stop();
    let shorter = HOOKS_EDGE.replace("= 30\n", "= 20\n");
    let config = workspace.config_of_size(1000, &entry, &shorter);

    let mut child = Command::new(BINARY)
        .arg("serve")
        .arg(config)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stderr.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let _ = child.kill();
    let _ = child.wait();

    assert_eq!(
        line,
        "iof-server: 1 plugins that are decision hooks have a call_timeout_ms that is not under \
         request_timeout_seconds: a change one of them is silent about fails, whatever its rule \
         says\n"
    );
}

/// Starts the server under `ulimit <limits>`, as a service manager starts it.
fn start_limited(config: &Path, limits: &str) -> Server {
    let mut command = Command::new("sh");
    command
        .arg("-c")
        .arg(format!("ulimit {limits} && exec \"$0\" \"$@\""))
        .arg(BINARY);
    start_as(command, config, "http")
}

/// Holds `count` connections open, sending nothing.
fn connections(server: &Server, count: usize) -> Vec<TcpStream> {
    (0..count)
        .map(|_| TcpStream::connect(server.address).unwrap())
        .collect()
}

/// What the server answers a new connection within `wait`, or `""`.
fn answered_within(server: &Server, wait: Duration) -> String {
    let stream = TcpStream::connect(server.address).unwrap();
    stream.set_read_timeout(Some(wait)).unwrap();
    status_line(&exchange(stream, GET)).to_owned()
}

/// IOF-409: systemd and Docker start the server with a soft limit on open files far below
/// its hard one. Past the soft limit it still accepts connections, an operator's among them.
#[test]
fn a_server_serves_more_connections_than_its_soft_limit_on_open_files() {
    let workspace = Workspace::new();
    let server = start_limited(&workspace.config("insecure_http = true\n"), "-Sn 100");
    let _held = connections(&server, 200);

    let answer = answered_within(&server, Duration::from_secs(20));

    assert_eq!(answer, "HTTP/1.1 404 Not Found");
}

/// A server at its hard limit cannot accept, so it says so, once and not at each try, and
/// serves again once connections close.
#[test]
fn a_server_out_of_open_files_says_so_and_serves_again_once_some_close() {
    let workspace = Workspace::new();
    let mut server = start_limited(&workspace.config("insecure_http = true\n"), "-n 100");
    let held = connections(&server, 200);

    let refused = answered_within(&server, Duration::from_secs(1));
    drop(held);
    let served = answered_within(&server, Duration::from_secs(20));

    assert_eq!(refused, "");
    assert_eq!(served, "HTTP/1.1 404 Not Found");
    let log = server.stop();
    let said = "cannot accept connections: it holds all of the 100 files it may have open";
    assert_eq!(log.matches(said).count(), 1, "{log}");
}

/// Connections that arrive faster than the server accepts them wait, and none is ignored
/// until its client tries again. One out of open files accepts none, so they all wait.
#[test]
fn hundreds_of_new_connections_wait_to_be_accepted() {
    let workspace = Workspace::new();
    let server = start_limited(&workspace.config("insecure_http = true\n"), "-n 100");

    let mut held = Vec::new();
    for count in 0..400 {
        let connected = TcpStream::connect_timeout(&server.address, Duration::from_secs(20));
        held.push(connected.unwrap_or_else(|error| panic!("after {count}: {error}")));
    }
}

/// A serving copy writes the last check-in times it holds within seconds, by itself.
#[test]
fn a_known_devices_last_check_in_is_written_within_seconds() {
    let workspace = Workspace::new();
    let config = workspace.config("insecure_http = true\n");
    let path = workspace.path("iof.db");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let key = runtime.block_on(async {
        iof_server::database::migrate(&path).await.unwrap();
        let mut connection = iof_server::database::open(&path).await.unwrap();
        let connector = iof_server::keys::Kind::Connector;
        iof_server::keys::create(&mut connection, "lwm2m", connector, None, "alice", 1)
            .await
            .unwrap()
            .1
    });
    let server = start(&config, "http");
    let check_in = format!(
        "POST /connector/v1/devices/d/check-ins HTTP/1.1\r\nHost: iof\r\nConnection: close\r\n\
         Authorization: Bearer {key}\r\nContent-Type: application/json\r\n\
         Content-Length: 2\r\n\r\n{{}}"
    );
    let times = || -> (i64, i64) {
        runtime.block_on(async {
            let mut connection = iof_server::database::open(&path).await.unwrap();
            sqlx::query_as("SELECT first_check_in, last_check_in FROM devices")
                .fetch_one(&mut connection)
                .await
                .unwrap()
        })
    };
    for _ in 0..2 {
        let answer = exchange(TcpStream::connect(server.address).unwrap(), &check_in);
        assert_eq!(status_line(&answer), "HTTP/1.1 200 OK");
        // pause: so that the clock tells the two check-ins apart.
        std::thread::sleep(std::time::Duration::from_millis(20));
    }

    let started = std::time::Instant::now();
    loop {
        let (first, last) = times();
        if last > first {
            break;
        }
        assert!(started.elapsed().as_secs() < 60, "the time was not written");
        // pause: the database tells nobody when it is written.
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}
