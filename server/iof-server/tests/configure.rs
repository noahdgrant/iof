//! `iof-server configure <config> <flags>` run as an operator runs it on a new install: it
//! writes the configuration and a new signing key, prints the key's public half, and
//! overwrites nothing (IOF-39, IOF-56).

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use iof_server::config::{Config, SignerConfig, Transport};
use iof_server::database::Location;
use iof_server::signer::Signer;
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, VerifyingKey};

struct Workspace {
    dir: tempfile::TempDir,
}

impl Workspace {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn config(&self) -> PathBuf {
        self.dir.path().join("iof.toml")
    }

    fn key(&self) -> PathBuf {
        self.dir.path().join("signing-key.pem")
    }

    fn database(&self) -> PathBuf {
        self.dir.path().join("iof.db")
    }

    /// Every value a SQLite install over plain HTTP needs.
    fn flags(&self) -> Vec<String> {
        [
            "--listen",
            "127.0.0.1:8443",
            "--database",
            self.database().to_str().unwrap(),
            "--insecure-http",
            "--max-body-bytes",
            "65536",
            "--request-timeout-seconds",
            "30",
            "--database-wait-ms",
            "10000",
            "--rate-limit-requests",
            "600",
            "--rate-limit-window-seconds",
            "60",
            "--key-id",
            "7",
        ]
        .map(String::from)
        .to_vec()
    }

    fn configure(&self, flags: &[String]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_iof-server"))
            .arg("configure")
            .arg(self.config())
            .args(flags)
            .output()
            .unwrap()
    }

    fn files(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

/// The 65 bytes of the C array that stdout prints.
fn printed_point(stdout: &str) -> Vec<u8> {
    let start = stdout.find('{').unwrap() + 1;
    let end = stdout[start..].find('}').unwrap() + start;
    stdout[start..end]
        .split(',')
        .map(str::trim)
        .filter(|byte| !byte.is_empty())
        .map(|byte| u8::from_str_radix(byte.strip_prefix("0x").unwrap(), 16).unwrap())
        .collect()
}

fn without(flags: &[String], flag: &str) -> Vec<String> {
    let at = flags.iter().position(|each| each == flag).unwrap();
    let mut flags = flags.to_vec();
    flags.remove(at);
    if flag != "--insecure-http" {
        flags.remove(at);
    }
    flags
}

#[test]
fn writes_a_configuration_the_server_loads_and_a_key_only_its_owner_reads() {
    let workspace = Workspace::new();

    let output = workspace.configure(&workspace.flags());

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let config = Config::load(&workspace.config()).unwrap();
    assert_eq!(config.listen, "127.0.0.1:8443".parse().unwrap());
    assert_eq!(config.database, Location::Sqlite(workspace.database()));
    assert_eq!(config.transport, Transport::Http);
    assert_eq!(config.max_body_bytes, 65536);
    assert_eq!(config.request_timeout.as_secs(), 30);
    assert_eq!(config.rate_limit.requests, 600);
    assert_eq!(config.rate_limit.window.as_secs(), 60);
    assert_eq!(
        config.signer,
        SignerConfig::File {
            path: workspace.key(),
            key_id: 7
        }
    );
    assert_eq!(mode(&workspace.key()), 0o600);
    assert_eq!(
        mode(&workspace.config()) & 0o007,
        0,
        "others can read the configuration"
    );
    // The server opens the key it wrote, and the key signs.
    Signer::open(&config.signer).unwrap();
}

#[test]
fn prints_the_public_key_as_struct_iof_key_takes_it_and_says_what_to_back_up() {
    let workspace = Workspace::new();

    let output = workspace.configure(&workspace.flags());

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let stdout = text(&output.stdout);
    let point = printed_point(&stdout);
    assert_eq!(point.len(), 65, "{stdout}");
    assert_eq!(point[0], 0x04, "not an uncompressed point: {stdout}");
    assert!(stdout.contains(".id = 7"), "{stdout}");
    // The printed point is the public half of the key written.
    let public = VerifyingKey::from_sec1_bytes(&point).unwrap();
    let config = Config::load(&workspace.config()).unwrap();
    let signer = Signer::open(&config.signer).unwrap();
    let signature = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(signer.sign(7, b"flag set"))
        .unwrap();
    public
        .verify(b"flag set", &Signature::from_slice(&signature).unwrap())
        .unwrap();
    let stderr = text(&output.stderr);
    assert!(stderr.contains("offline copy"), "{stderr}");
    assert!(
        stderr.contains(workspace.key().to_str().unwrap()),
        "{stderr}"
    );
}

#[test]
fn running_it_again_changes_nothing_and_says_so() {
    let workspace = Workspace::new();
    let first = workspace.configure(&workspace.flags());
    assert_eq!(first.status.code(), Some(0), "{}", text(&first.stderr));
    let config = std::fs::read(workspace.config()).unwrap();
    let key = std::fs::read(workspace.key()).unwrap();

    let again = workspace.configure(&workspace.flags());

    assert_eq!(again.status.code(), Some(0), "{}", text(&again.stderr));
    assert_eq!(std::fs::read(workspace.config()).unwrap(), config);
    assert_eq!(std::fs::read(workspace.key()).unwrap(), key);
    let stderr = text(&again.stderr);
    assert!(stderr.contains("changed nothing"), "{stderr}");
    // It prints the same public key again, read from the key that is there.
    assert_eq!(
        printed_point(&text(&again.stdout)),
        printed_point(&text(&first.stdout))
    );
}

#[test]
fn a_configuration_it_cannot_read_is_reported_as_such_and_left_alone() {
    let workspace = Workspace::new();
    let first = workspace.configure(&workspace.flags());
    assert_eq!(first.status.code(), Some(0), "{}", text(&first.stderr));
    std::fs::set_permissions(workspace.config(), std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read(workspace.config()).is_ok() {
        return; // Run as root, which reads any file: nothing to test.
    }

    let again = workspace.configure(&workspace.flags());

    assert_ne!(again.status.code(), Some(0));
    let stderr = text(&again.stderr);
    assert!(stderr.contains("cannot read"), "{stderr}");
    assert!(!stderr.contains("other values"), "{stderr}");
    assert_eq!(mode(&workspace.config()), 0o000);
}

#[test]
fn a_file_already_there_alone_is_not_overwritten_and_nothing_is_written() {
    let workspace = Workspace::new();
    std::fs::write(workspace.config(), "mine").unwrap();

    let output = workspace.configure(&workspace.flags());

    assert_eq!(output.status.code(), Some(2));
    assert_eq!(std::fs::read_to_string(workspace.config()).unwrap(), "mine");
    assert_eq!(workspace.files(), ["iof.toml"]);
    let stderr = text(&output.stderr);
    assert!(
        stderr.contains(workspace.config().to_str().unwrap()),
        "{stderr}"
    );
}

#[test]
fn a_key_already_there_alone_is_not_overwritten_and_nothing_is_written() {
    let workspace = Workspace::new();
    std::fs::write(workspace.key(), "mine").unwrap();

    let output = workspace.configure(&workspace.flags());

    assert_eq!(output.status.code(), Some(2));
    assert_eq!(std::fs::read_to_string(workspace.key()).unwrap(), "mine");
    assert_eq!(workspace.files(), ["signing-key.pem"]);
}

#[test]
fn a_missing_value_with_no_default_stops_it_naming_the_flag_and_nothing_is_written() {
    for flag in [
        "--listen",
        "--database",
        "--max-body-bytes",
        "--request-timeout-seconds",
        "--database-wait-ms",
        "--rate-limit-requests",
        "--rate-limit-window-seconds",
        "--key-id",
    ] {
        let workspace = Workspace::new();

        let output = workspace.configure(&without(&workspace.flags(), flag));

        assert_eq!(output.status.code(), Some(2), "without {flag}");
        let stderr = text(&output.stderr);
        assert!(stderr.contains(flag), "without {flag}: {stderr}");
        assert!(
            workspace.files().is_empty(),
            "without {flag}: {:?}",
            workspace.files()
        );
    }
}

#[test]
fn neither_tls_nor_plain_http_stops_it_naming_both() {
    let workspace = Workspace::new();

    let output = workspace.configure(&without(&workspace.flags(), "--insecure-http"));

    assert_eq!(output.status.code(), Some(2));
    let stderr = text(&output.stderr);
    for flag in ["--tls-cert", "--tls-key", "--insecure-http"] {
        assert!(stderr.contains(flag), "{stderr}");
    }
    assert!(workspace.files().is_empty());
}

#[test]
fn writes_https_postgres_and_a_signing_key_path_of_the_operators_choice() {
    let workspace = Workspace::new();
    let url_file = workspace.dir.path().join("postgres-url");
    std::fs::write(&url_file, "postgres://iof@db/iof\n").unwrap();
    std::fs::set_permissions(&url_file, std::fs::Permissions::from_mode(0o600)).unwrap();
    let key = workspace.dir.path().join("keys").join("sensor.pem");
    std::fs::create_dir(key.parent().unwrap()).unwrap();
    let mut flags = without(
        &without(&workspace.flags(), "--insecure-http"),
        "--database",
    );
    for (flag, value) in [
        ("--tls-cert", "/etc/iof/tls-cert.pem"),
        ("--tls-key", "/etc/iof/tls-key.pem"),
        ("--postgres-url-file", url_file.to_str().unwrap()),
        ("--postgres-connections", "4"),
        ("--stop-notice-seconds", "15"),
        ("--signing-key", key.to_str().unwrap()),
    ] {
        flags.push(flag.to_owned());
        flags.push(value.to_owned());
    }

    let output = workspace.configure(&flags);

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let config = Config::load(&workspace.config()).unwrap();
    assert_eq!(
        config.transport,
        Transport::Https {
            cert: "/etc/iof/tls-cert.pem".into(),
            key: "/etc/iof/tls-key.pem".into()
        }
    );
    assert_eq!(
        config.database,
        Location::Postgres("postgres://iof@db/iof".to_owned())
    );
    assert_eq!(config.stop_notice, std::time::Duration::from_secs(15));
    assert_eq!(
        config.signer,
        SignerConfig::File {
            path: key.clone(),
            key_id: 7
        }
    );
    assert_eq!(mode(&key), 0o600);
    assert!(!workspace.key().exists());
}

#[test]
fn both_tls_and_plain_http_or_both_databases_are_refused() {
    let workspace = Workspace::new();
    let mut tls_and_http = workspace.flags();
    tls_and_http.extend(["--tls-cert", "/c.pem", "--tls-key", "/k.pem"].map(String::from));
    let mut two_databases = workspace.flags();
    two_databases.extend(["--postgres-url-file", "/u"].map(String::from));

    for flags in [tls_and_http, two_databases] {
        let output = workspace.configure(&flags);

        assert_eq!(output.status.code(), Some(2), "{flags:?}");
        assert!(workspace.files().is_empty(), "{flags:?}");
    }
}
