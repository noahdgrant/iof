//! What only an install on PostgreSQL does (IOF-242 to IOF-247): several copies of
//! `iof-server` on one database, moving to it from SQLite, and backing it up. Each test
//! runs when `IOF_TEST_POSTGRES` is set, as `scripts/check.sh postgres` sets it.

use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use p256::ecdsa::signature::{Signer as _, Verifier as _};
use p256::ecdsa::{Signature, SigningKey, VerifyingKey};
use p256::pkcs8::DecodePrivateKey;
use reqwest::Method;
use serde_json::{Value, json};
use sqlx::{AnyConnection, Connection, Row};
use wiremock::{Mock, MockServer, ResponseTemplate, matchers};

use iof_protocol::flag_set::to_be_signed;
use iof_protocol::report::{Declared, Full, Report};
use iof_protocol::vectors::{self, open_sign1};
use iof_server::config::SignerConfig;
use iof_server::database::locks::{LOCKS, PLUGINS};
use iof_server::database::{self, Location};
use iof_server::sets::check_in as library_check_in;
use iof_server::signer::{Credential, ServiceSigner, Signer};

#[path = "support/balancer.rs"]
mod balancer;

use balancer::Balancer;
use iof_server_test_support::component as build;
use iof_server_test_support::database as test_database;

const BINARY: &str = env!("CARGO_BIN_EXE_iof-server");
/// How long a test waits for what should happen, however loaded the machine.
const PATIENCE: Duration = Duration::from_secs(60);

/// Whether these tests have a PostgreSQL to run against.
fn postgres() -> bool {
    let set = std::env::var_os("IOF_TEST_POSTGRES").is_some();
    if !set {
        eprintln!("skipped: IOF_TEST_POSTGRES is not set");
    }
    set
}

/// A directory holding one install's files.
struct Install {
    dir: tempfile::TempDir,
    database: Location,
}

impl Install {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let database = test_database::database(dir.path());
        let install = Self { dir, database };
        install.secret(
            "signing.pem",
            &std::fs::read(vectors::path("keys/key-1-private.pem")).unwrap(),
        );
        install.secret("postgres-url", install.url().as_bytes());
        install
    }

    fn url(&self) -> &str {
        match &self.database {
            Location::Postgres(url) => url,
            Location::Sqlite(_) => unreachable!("these tests run on PostgreSQL"),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn secret(&self, name: &str, bytes: &[u8]) {
        std::fs::write(self.path(name), bytes).unwrap();
        std::fs::set_permissions(self.path(name), std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    /// A configuration on this install's database, with `rest` after it.
    fn config(&self, name: &str, rest: &str) -> PathBuf {
        let path = self.path(name);
        let body = format!(
            "listen = \"127.0.0.1:0\"\ninsecure_http = true\n\
             postgres.url_file = \"{}\"\npostgres.connections = 2\n\
             postgres.stop_notice_seconds = 0\nmax_body_bytes = 65536\n\
             request_timeout_seconds = 30\ndatabase_wait_ms = 10000\nrate_limit_requests = 100000\n\
             rate_limit_window_seconds = 60\n{rest}",
            self.path("postgres-url").display()
        );
        std::fs::write(&path, body).unwrap();
        path
    }

    fn signer(&self, key: &str, key_id: u64) -> String {
        format!(
            "[signer]\nkind = \"file\"\npath = \"{}\"\nkey_id = {key_id}\n",
            self.path(key).display()
        )
    }

    fn plain_config(&self) -> PathBuf {
        self.config("iof.toml", &self.signer("signing.pem", 1))
    }
}

fn command(args: &[&str]) -> Output {
    Command::new(BINARY).args(args).output().unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

fn init(config: &Path) -> String {
    let output = command(&["init", text(config), "alice"]);
    assert!(output.status.success(), "{}", stderr(&output));
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// A running `iof-server serve`, killed when dropped.
struct Server {
    child: Child,
    url: String,
    lines: Receiver<String>,
    owner: bool,
}

impl Server {
    fn start(config: &Path) -> Self {
        let mut child = Command::new(BINARY)
            .args(["serve", text(config)])
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let output = BufReader::new(child.stderr.take().unwrap());
        let (said, lines) = channel();
        std::thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                // Read to the end even once nobody listens, so the server can write.
                let _ = said.send(line);
            }
        });
        let mut server = Self {
            child,
            url: String::new(),
            lines,
            owner: false,
        };
        let serving = server.wait_for("iof-server: serving ");
        server.url = serving;
        server
    }

    /// Reads what the server says until a line starting with `start`, and returns the rest
    /// of it.
    fn wait_for(&mut self, start: &str) -> String {
        let deadline = Instant::now() + PATIENCE;
        let mut said = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let line = self
                .lines
                .recv_timeout(left)
                .unwrap_or_else(|_| panic!("the server never said {start:?}, only {said:?}"));
            self.owner |= line.contains("now does the timed work");
            if let Some(rest) = line.strip_prefix(start) {
                return rest.to_owned();
            }
            said.push(line);
        }
    }

    /// Waits until it has said it does the timed work. It may say so before it says it is
    /// serving, while `start` reads to that line, so the line may already have been read.
    fn wait_to_own(&mut self) {
        if !self.owner {
            self.wait_for("iof-server: this copy now does the timed work");
        }
    }

    /// Whether it has said it does the timed work.
    fn owns(&mut self) -> bool {
        while let Ok(line) = self.lines.try_recv() {
            self.owner |= line.contains("now does the timed work");
        }
        self.owner
    }

    /// Tells it to stop, as a supervisor does.
    fn tell_to_stop(&self) {
        let told = Command::new("kill")
            .args(["-TERM", &self.child.id().to_string()])
            .status();
        assert!(told.unwrap().success());
    }

    /// Waits until it has stopped by itself, having failed at nothing.
    async fn stopped(mut self) {
        let status = until("the copy to stop", async || self.child.try_wait().unwrap()).await;
        let said: Vec<String> = self.lines.iter().collect();
        assert_eq!(status.code(), Some(0), "{said:?}");
        let last = said.last().map(String::as_str);
        assert_eq!(last, Some("iof-server: stopped"), "{said:?}");
        assert!(
            !said.iter().any(|line| line.contains("cut off")),
            "{said:?}"
        );
    }

    /// Stops it as a crash would.
    fn stop(mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

async fn call(
    server: &Server,
    key: &str,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> Value {
    call_at(&server.url, key, method, path, body).await
}

/// As [`call`], to whatever answers at `url`.
async fn call_at(url: &str, key: &str, method: Method, path: &str, body: Option<Value>) -> Value {
    let mut request = reqwest::Client::new()
        .request(method.clone(), format!("{url}{path}"))
        .bearer_auth(key)
        .timeout(PATIENCE);
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request.send().await.unwrap();
    let status = response.status();
    let answer: Value = response.json().await.unwrap_or(Value::Null);
    assert!(status.is_success(), "{method} {path}: {status} {answer}");
    answer
}

/// Device "d" checks in, with a report when there is one, and the set it is given, if any.
async fn check_in(server: &Server, connector: &str, report: Option<&[u8]>) -> Option<Vec<u8>> {
    let body = match report {
        Some(report) => json!({"report": BASE64.encode(report)}),
        None => json!({}),
    };
    let path = "/connector/v1/devices/d/check-ins";
    let answer = call(server, connector, Method::POST, path, Some(body)).await;
    answer["flag_set"]
        .as_str()
        .map(|set| BASE64.decode(set).unwrap())
}

/// A changes-only report from "d": version [1, 0], `sequence`, holding the set `set`.
fn holding(sequence: u8, set: &[u8]) -> Vec<u8> {
    let mut report = vec![
        0xa4, 0x00, 0x82, 0x01, 0x00, 0x01, 0x61, b'd', 0x02, sequence, 0x03, 0x1b,
    ];
    report.extend(number(&open_sign1(set).1).to_be_bytes());
    report
}

/// The number of a set: the uint after key 2 of its payload.
fn number(payload: &[u8]) -> u64 {
    let mut payload = minicbor::Decoder::new(payload);
    payload.map().unwrap();
    for key in 0..2 {
        assert_eq!(payload.u8().unwrap(), key);
        payload.skip().unwrap();
    }
    assert_eq!(payload.u8().unwrap(), 2);
    payload.u64().unwrap()
}

/// Asks until `found` says so.
async fn until<T>(what: &str, mut found: impl AsyncFnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + PATIENCE;
    loop {
        if let Some(found) = found().await {
            return found;
        }
        assert!(Instant::now() < deadline, "never: {what}");
        // pause: what it asks tells nobody when it changes.
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn delivered(receiver: &MockServer, count: usize) {
    until("every webhook delivery", async || {
        (receiver.received_requests().await.unwrap().len() >= count).then_some(())
    })
    .await;
}

/// Where the copies that serve are.
type Serving = Arc<Mutex<Vec<String>>>;

/// Devices that check in without pause, each check-in asking the copies in turn until one
/// answers, as a load balancer does.
struct Load {
    stop: Arc<AtomicBool>,
    answered: Arc<AtomicUsize>,
    devices: Vec<tokio::task::JoinHandle<()>>,
}

impl Load {
    fn start(serving: &Serving, connector: &str) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let answered = Arc::new(AtomicUsize::new(0));
        let devices = (0..4)
            .map(|device| {
                let (serving, stop, answered) = (serving.clone(), stop.clone(), answered.clone());
                let connector = connector.to_owned();
                tokio::spawn(async move {
                    let client = reqwest::Client::new();
                    let path = format!("/connector/v1/devices/load-{device}/check-ins");
                    while !stop.load(Ordering::SeqCst) {
                        let deadline = Instant::now() + PATIENCE;
                        'answered: loop {
                            let urls = serving.lock().unwrap().clone();
                            for url in urls {
                                let sent = client
                                    .post(format!("{url}{path}"))
                                    .bearer_auth(&connector)
                                    .json(&json!({}))
                                    .timeout(PATIENCE)
                                    .send()
                                    .await;
                                // A copy that was stopped answers nothing: ask the next.
                                if let Ok(response) = sent {
                                    let status = response.status();
                                    assert!(status.is_success(), "a check-in got {status}");
                                    break 'answered;
                                }
                            }
                            assert!(Instant::now() < deadline, "a check-in went unanswered");
                        }
                        answered.fetch_add(1, Ordering::SeqCst);
                        // pause: the pace of a device.
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                })
            })
            .collect();
        Self {
            stop,
            answered,
            devices,
        }
    }

    /// Waits until more check-ins have been answered, so some are under way.
    async fn busy(&self) {
        let before = self.answered.load(Ordering::SeqCst);
        until("check-ins under way", async || {
            (self.answered.load(Ordering::SeqCst) > before + 8).then_some(())
        })
        .await;
    }

    /// Every device's check-ins were answered.
    async fn finish(self) {
        self.stop.store(true, Ordering::SeqCst);
        for device in self.devices {
            device.await.unwrap();
        }
    }
}

/// Waits until `count` deliveries are recorded as made. One that was sent and not yet
/// recorded when its copy stops is sent again.
async fn recorded(connection: &mut AnyConnection, count: i64) {
    until("every delivery to be recorded", async || {
        let made: i64 =
            sqlx::query_scalar("SELECT count(*) FROM webhook_deliveries WHERE state = 'delivered'")
                .fetch_one(&mut *connection)
                .await
                .unwrap();
        (made >= count).then_some(())
    })
    .await;
}

/// The change log's entries for `action`.
async fn entries(server: &Server, admin: &str, action: &str) -> usize {
    let log = call(server, admin, Method::GET, "/v1/change-log", None).await;
    let entries = log["entries"].as_array().unwrap();
    entries.iter().filter(|e| e["action"] == action).count()
}

/// IOF-243 to IOF-245: three copies serve one database, each is stopped in turn during
/// check-ins, a schedule step and disabling a flag, and nothing is lost or done twice.
#[tokio::test(flavor = "multi_thread")]
async fn three_copies_lose_nothing_and_do_nothing_twice_when_each_stops() {
    if !postgres() {
        return;
    }
    let receiver = MockServer::start().await;
    Mock::given(matchers::method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&receiver)
        .await;
    let install = Install::new();
    std::fs::write(
        install.path("schedules.wasm"),
        build::component("rollout_schedules"),
    )
    .unwrap();
    let config = install.config(
        "iof.toml",
        &format!(
            "{}[webhooks]\ntimeout_seconds = 10\nattempts = 20\nfirst_retry_seconds = 1\n\
             keep_seconds = 3600\nallow_http = true\n[[plugins]]\nfile = \"{}\"\n",
            install.signer("signing.pem", 1),
            install.path("schedules.wasm").display()
        ),
    );
    let admin = init(&config);
    let mut copies: Vec<Option<Server>> = Vec::new();
    let mut first = Server::start(&config);
    // The first copy takes the timed work before the others join.
    first.wait_to_own();
    copies.push(Some(first));
    copies.push(Some(Server::start(&config)));
    copies.push(Some(Server::start(&config)));
    let copy = |copies: &Vec<Option<Server>>, i: usize| copies[i].as_ref().unwrap().url.clone();
    let urls: Vec<String> = (0..3).map(|i| copy(&copies, i)).collect();
    let one = copies[0].as_ref().unwrap();
    let two = copies[1].as_ref().unwrap();

    let connector = call(
        one,
        &admin,
        Method::POST,
        "/v1/keys",
        Some(json!({"name": "lwm2m", "kind": "connector"})),
    )
    .await["key"]
        .as_str()
        .unwrap()
        .to_owned();
    call(
        one,
        &admin,
        Method::POST,
        "/v1/flags",
        Some(json!({"name": "a"})),
    )
    .await;
    // A change made through one copy is seen through another.
    let flags = call(two, &admin, Method::GET, "/v1/flags", None).await;
    assert_eq!(flags["flags"][0]["name"], "a");
    let hook = json!({"url": receiver.uri(), "events": ["flag.setting_set", "flag.disabled"]});
    call(two, &admin, Method::POST, "/v1/webhooks", Some(hook)).await;
    let plugin = "/v1/plugins/rollout-schedules";
    let grant = json!({
        "projects": ["default"], "role": "project_admin", "storage_bytes": 1 << 20, "clock": true,
        "events": ["flag.setting_set", "flag.limits_set", "flag.disabled", "flag.enabled",
            "flag.deleted"],
    });
    call(
        one,
        &admin,
        Method::PUT,
        &format!("{plugin}/grant"),
        Some(grant),
    )
    .await;
    call(
        two,
        &admin,
        Method::PUT,
        &format!("{plugin}/enabled"),
        Some(json!({"enabled": true})),
    )
    .await;

    // The device reports in full to one copy, and each gives it the same set.
    let full = vectors::read("report/ok-full.hex");
    let set = check_in(one, &connector, Some(&full)).await.unwrap();
    for server in copies.iter().flatten() {
        assert_eq!(check_in(server, &connector, None).await, Some(set.clone()));
    }

    let schedule = json!({
        "flag": "a", "confirmed_percent": 0,
        "steps": [{"percent": 0, "wait_seconds": 15}, {"percent": 100, "wait_seconds": 3600}],
    });
    let serving: Serving = Arc::new(Mutex::new(urls.clone()));
    let load = Load::start(&serving, &connector);
    let mut database = database::open(&install.database).await.unwrap();

    // While a plugin's turn is taken, as by another copy's call, no copy calls it.
    let mut turn = database::open(&install.database).await.unwrap();
    let theirs = format!("pg_advisory_lock({PLUGINS}, (SELECT CAST(id AS integer) FROM plugins))");
    sqlx::query(sqlx::AssertSqlSafe(format!("SELECT {theirs}")))
        .execute(&mut turn)
        .await
        .unwrap();
    let started = tokio::spawn({
        let url = format!("{}{plugin}/actions/create", urls[2]);
        let admin = admin.clone();
        async move {
            let deadline = Instant::now() + PATIENCE;
            loop {
                let request = reqwest::Client::new()
                    .post(&url)
                    .bearer_auth(&admin)
                    .json(&schedule);
                if request.send().await.unwrap().status().is_success() {
                    return;
                }
                assert!(Instant::now() < deadline, "the plugin took no schedule");
                // pause: before it asks again.
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    });
    // pause: only time shows that the call does not end.
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(!started.is_finished(), "the call did not wait for its turn");
    turn.close().await.unwrap();
    started.await.unwrap();
    delivered(&receiver, 1).await;
    recorded(&mut database, 1).await;

    // The owner stops before the schedule's next step: another copy takes it.
    load.busy().await;
    let one = copies[0].as_ref().unwrap();
    assert_eq!(
        entries(one, &admin, "set_setting").await,
        1,
        "the step is due"
    );
    copies[0].take().unwrap().stop();
    for server in copies.iter().flatten() {
        assert!(check_in(server, &connector, None).await.is_some());
    }
    delivered(&receiver, 2).await;
    recorded(&mut database, 2).await;
    let owner = until("another copy to take the timed work", async || {
        (1..3).find(|&i| copies[i].as_mut().unwrap().owns())
    })
    .await;
    copies[0] = Some(Server::start(&config));
    serving.lock().unwrap()[0] = copy(&copies, 0);

    // The new owner stops while the flag is disabled through a copy that is left.
    load.busy().await;
    let stopping = copies[owner].take().unwrap();
    let left = copies[0].as_ref().unwrap();
    tokio::join!(
        call(left, &admin, Method::PUT, "/v1/flags/a/disable", None),
        async { stopping.stop() },
    );
    let mut disabled = Vec::new();
    for server in copies.iter().flatten() {
        disabled.push(check_in(server, &connector, None).await.unwrap());
    }
    assert_eq!(
        disabled[0], disabled[1],
        "every copy offers the one set with the disabled flag"
    );
    delivered(&receiver, 3).await;
    recorded(&mut database, 3).await;
    copies[owner] = Some(Server::start(&config));
    serving.lock().unwrap()[owner] = copy(&copies, owner);

    // The copy not yet stopped.
    let third = 3 - owner;
    load.busy().await;
    copies[third].take().unwrap().stop();
    load.busy().await;
    load.finish().await;
    let left = copies[0].as_ref().unwrap();
    // The device says it holds the set with the disabled flag, and is not sent it again.
    assert_eq!(
        check_in(left, &connector, Some(&holding(2, &disabled[0]))).await,
        None
    );
    let right = copies[owner].as_ref().unwrap();
    assert_eq!(check_in(right, &connector, None).await, None);

    let log = call(left, &admin, Method::GET, "/v1/change-log", None).await;
    let entries = log["entries"].as_array().unwrap();
    let made = |action: &str| entries.iter().filter(|e| e["action"] == action).count();
    // The schedule's first step and its second, each once, and the flag disabled once.
    assert_eq!((made("set_setting"), made("disable_flag")), (2, 1), "{log}");
    let received = receiver.received_requests().await.unwrap();
    let mut ids: Vec<_> = received
        .iter()
        .map(|request| request.headers["webhook-id"].to_str().unwrap().to_owned())
        .collect();
    ids.sort();
    ids.dedup();
    assert_eq!((received.len(), ids.len()), (3, 3));
}

/// IOF-244: the owner stops after a schedule's step has changed the flag and before the
/// step is written down. The copy that takes over takes the step once and goes on.
#[tokio::test(flavor = "multi_thread")]
async fn a_copy_that_stops_part_way_through_a_schedule_step_loses_none_of_it() {
    if !postgres() {
        return;
    }
    let install = Install::new();
    std::fs::write(
        install.path("schedules.wasm"),
        build::component("rollout_schedules"),
    )
    .unwrap();
    let config = install.config(
        "iof.toml",
        &format!(
            "{}[[plugins]]\nfile = \"{}\"\n",
            install.signer("signing.pem", 1),
            install.path("schedules.wasm").display()
        ),
    );
    let admin = init(&config);
    let mut owner = Server::start(&config);
    owner.wait_to_own();
    let other = Server::start(&config);
    let flag = json!({"name": "a"});
    call(&owner, &admin, Method::POST, "/v1/flags", Some(flag)).await;
    let plugin = "/v1/plugins/rollout-schedules";
    let grant = json!({
        "projects": ["default"], "role": "project_admin", "storage_bytes": 1 << 20, "clock": true,
    });
    let path = format!("{plugin}/grant");
    call(&owner, &admin, Method::PUT, &path, Some(grant)).await;
    let path = format!("{plugin}/enabled");
    let on = json!({"enabled": true});
    call(&owner, &admin, Method::PUT, &path, Some(on)).await;

    // Each write of a schedule waits for this lock once the flag is at the second step.
    let mut database = database::open(&install.database).await.unwrap();
    sqlx::raw_sql(
        "SELECT pg_advisory_lock(999);
         CREATE FUNCTION held() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
             IF EXISTS (SELECT 1 FROM settings WHERE value = '40%') THEN
                 PERFORM pg_advisory_xact_lock(999);
             END IF;
             RETURN NEW; END $$;
         CREATE TRIGGER held BEFORE UPDATE ON plugin_storage
             FOR EACH ROW EXECUTE FUNCTION held()",
    )
    .execute(&mut database)
    .await
    .unwrap();
    let schedule = json!({
        "flag": "a", "confirmed_percent": 0,
        "steps": [{"percent": 20, "wait_seconds": 1}, {"percent": 40, "wait_seconds": 3600}],
    });
    let path = format!("{plugin}/actions/create");
    call(&owner, &admin, Method::POST, &path, Some(schedule)).await;
    let writing: i32 = until("the step to be written down", async || {
        sqlx::query_scalar(
            "SELECT pid FROM pg_stat_activity WHERE datname = current_database()
             AND wait_event = 'advisory' AND query LIKE '%INTO plugin_storage%'",
        )
        .fetch_optional(&mut database)
        .await
        .unwrap()
    })
    .await;
    owner.stop();
    // PostgreSQL does not see that a copy is gone while it waits for a lock.
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "SELECT pg_terminate_backend({writing}); SELECT pg_advisory_unlock(999)"
    )))
    .execute(&mut database)
    .await
    .unwrap();

    let path = format!("{plugin}/actions/list");
    let taken = until("the step to be recorded", async || {
        let listed = call(&other, &admin, Method::POST, &path, Some(json!({}))).await;
        let schedule = listed["schedules"][0].clone();
        (schedule["step"] == 2 || schedule["state"] != "running").then_some(schedule)
    })
    .await;
    assert_eq!(
        (&taken["step"], &taken["state"]),
        (&json!(2), &json!("running")),
        "{taken}"
    );
    assert_eq!(entries(&other, &admin, "set_setting").await, 2);
}

/// IOF-243: copies started at once with the same `[[plugins]]` entry all serve, and the
/// plugin is installed once.
#[tokio::test(flavor = "multi_thread")]
async fn copies_that_start_together_install_a_configured_plugin_once() {
    if !postgres() {
        return;
    }
    let install = Install::new();
    std::fs::write(
        install.path("schedules.wasm"),
        build::component("rollout_schedules"),
    )
    .unwrap();
    let config = install.config(
        "iof.toml",
        &format!(
            "{}[[plugins]]\nfile = \"{}\"\n",
            install.signer("signing.pem", 1),
            install.path("schedules.wasm").display()
        ),
    );
    database::migrate(&install.database).await.unwrap();

    let starting: Vec<_> = (0..3)
        .map(|_| {
            let config = config.clone();
            std::thread::spawn(move || Server::start(&config))
        })
        .collect();
    let _copies: Vec<Server> = starting.into_iter().map(|s| s.join().unwrap()).collect();

    let mut connection = database::open(&install.database).await.unwrap();
    let installed: i64 =
        sqlx::query_scalar("SELECT count(*) FROM install_log WHERE action = 'install_plugin'")
            .fetch_one(&mut connection)
            .await
            .unwrap();
    assert_eq!(installed, 1);
}

/// Each table of the schema as `catalog` describes it: its columns with whether each
/// takes a null, its primary and unique keys, its other indexes and its foreign keys.
async fn schema(location: &Location, catalog: &[&'static str]) -> Vec<String> {
    let mut connection = database::open(location).await.unwrap();
    let mut described = Vec::new();
    for query in catalog {
        let rows: Vec<String> = sqlx::query_scalar(*query)
            .fetch_all(&mut connection)
            .await
            .unwrap();
        described.extend(rows);
    }
    described.sort();
    described
}

/// The tables of SQLite's schema, each as `t`.
macro_rules! sqlite_tables {
    () => {
        "(SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%'
              AND name <> '_sqlx_migrations') t"
    };
}

const SQLITE_CATALOG: &[&str] = &[
    // A primary key's column takes no null, which SQLite does not report for them all.
    concat!(
        "SELECT t.name || ' column ' || c.name || ' ' ||
             CASE WHEN c.\"notnull\" = 1 OR c.pk > 0 THEN 'not null' ELSE 'null' END
         FROM ",
        sqlite_tables!(),
        ", pragma_table_info(t.name) c"
    ),
    // Each key and index: whether it is unique, and its columns in order.
    concat!(
        "SELECT t.name || CASE WHEN i.\"unique\" = 1 THEN ' unique ' ELSE ' index ' END ||
             (SELECT group_concat(name, ',') FROM
                  (SELECT name FROM pragma_index_info(i.name) ORDER BY seqno))
         FROM ",
        sqlite_tables!(),
        ", pragma_index_list(t.name) i"
    ),
    // A key that is the row ID has no index.
    concat!(
        "SELECT t.name || ' unique ' || c.name FROM ",
        sqlite_tables!(),
        ", pragma_table_info(t.name) c WHERE c.pk > 0 AND NOT EXISTS
             (SELECT 1 FROM pragma_index_list(t.name) WHERE origin = 'pk')"
    ),
    concat!(
        "SELECT t.name || ' references ' || f.\"table\" || ' ' || group_concat(f.\"from\", ',') ||
             ' on delete ' || f.on_delete
         FROM ",
        sqlite_tables!(),
        ", pragma_foreign_key_list(t.name) f GROUP BY t.name, f.id"
    ),
];

const POSTGRES_CATALOG: &[&str] = &[
    "SELECT c.table_name || ' column ' || c.column_name || ' ' ||
         CASE WHEN c.is_nullable = 'NO' THEN 'not null' ELSE 'null' END
     FROM information_schema.columns c
     JOIN information_schema.tables t USING (table_schema, table_name)
     WHERE c.table_schema = 'public' AND t.table_type = 'BASE TABLE'
         AND c.table_name NOT IN ('_sqlx_migrations', 'signers', 'plugin_settings_held')",
    "SELECT t.relname || CASE WHEN i.indisunique THEN ' unique ' ELSE ' index ' END ||
         string_agg(a.attname, ',' ORDER BY k.place)
     FROM pg_index i
     JOIN pg_class t ON t.oid = i.indrelid
     JOIN pg_namespace n ON n.oid = t.relnamespace
     CROSS JOIN LATERAL unnest(i.indkey) WITH ORDINALITY k(number, place)
     JOIN pg_attribute a ON a.attrelid = t.oid AND a.attnum = k.number
     WHERE n.nspname = 'public' AND t.relname NOT IN ('_sqlx_migrations', 'signers', 'plugin_settings_held')
     GROUP BY t.relname, i.indexrelid, i.indisunique",
    "SELECT t.relname || ' references ' || f.relname || ' ' ||
         string_agg(a.attname, ',' ORDER BY k.place) || ' on delete ' ||
         CASE c.confdeltype WHEN 'c' THEN 'CASCADE' WHEN 'a' THEN 'NO ACTION' ELSE 'other' END
     FROM pg_constraint c
     JOIN pg_class t ON t.oid = c.conrelid
     JOIN pg_class f ON f.oid = c.confrelid
     CROSS JOIN LATERAL unnest(c.conkey) WITH ORDINALITY k(number, place)
     JOIN pg_attribute a ON a.attrelid = t.oid AND a.attnum = k.number
     WHERE c.contype = 'f'
     GROUP BY t.relname, f.relname, c.oid, c.confdeltype",
];

/// The two migration directories make one schema. `signers` and
/// `plugin_settings_held` are PostgreSQL's alone, and so is where it keeps set numbers
/// (IOF-408): a sequence, a project's `outdated_through` and a loose freeze's `began_at`
/// in place of SQLite's two in `meta`. What each `CHECK` refuses is tried on both in
/// `schema.rs`.
#[tokio::test]
async fn both_backends_have_the_same_tables_columns_and_keys() {
    if !postgres() {
        return;
    }
    let install = Install::new();
    database::migrate(&install.database).await.unwrap();
    let path = install.path("iof.db");
    database::migrate(&path).await.unwrap();

    let mut sqlite = schema(&Location::Sqlite(path), SQLITE_CATALOG).await;
    let mut postgres = schema(&install.database, POSTGRES_CATALOG).await;
    let sqlite_alone = [
        "meta column last_set_number not null",
        "meta column outdated_through not null",
    ];
    let postgres_alone = [
        "loose_freezes column began_at not null",
        "projects column outdated_through not null",
    ];
    sqlite.retain(|line| !sqlite_alone.contains(&line.as_str()));
    postgres.retain(|line| !postgres_alone.contains(&line.as_str()));

    assert_eq!(postgres, sqlite);
}

/// Ends every connection to the install's database but the one asking, as PostgreSQL
/// does when it restarts.
async fn end_every_connection(connection: &mut AnyConnection) {
    sqlx::query(
        "SELECT count(pg_terminate_backend(pid)) FROM pg_stat_activity
         WHERE datname = current_database() AND pid <> pg_backend_pid()",
    )
    .execute(connection)
    .await
    .unwrap();
}

/// How many connections to this database hold the advisory lock `key` of IoF's.
async fn holders(connection: &mut AnyConnection, key: i64) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM pg_locks
         WHERE locktype = 'advisory' AND classid = $2 AND objid = $1 AND granted
             AND database = (SELECT oid FROM pg_database WHERE datname = current_database())",
    )
    .bind(key)
    .bind(i64::from(LOCKS))
    .fetch_one(connection)
    .await
    .unwrap()
}

/// IOF-243 and IOF-244: copies whose connections end stop the timed work, take their
/// places again and serve, and one of them does the timed work.
#[tokio::test(flavor = "multi_thread")]
async fn copies_that_lose_their_connections_rejoin_and_one_does_the_timed_work() {
    if !postgres() {
        return;
    }
    let install = Install::new();
    let config = install.plain_config();
    let admin = init(&config);
    let mut first = Server::start(&config);
    first.wait_to_own();
    let mut copies = [first, Server::start(&config), Server::start(&config)];

    let mut connection = database::open(&install.database).await.unwrap();
    end_every_connection(&mut connection).await;

    // The owner gives the work up before any copy takes it again.
    copies[0].wait_for("iof-server: lost the connection that holds its place");
    until("every copy back in its place, and one owner", async || {
        let serving = holders(&mut connection, 3).await;
        let owners = holders(&mut connection, 2).await;
        (serving == 3 && owners == 1).then_some(())
    })
    .await;
    for server in &copies {
        call(server, &admin, Method::GET, "/v1/flags", None).await;
    }
}

/// A way to PostgreSQL that can be cut, as a network is.
struct Relay {
    url: String,
    cut: tokio::sync::watch::Sender<bool>,
}

impl Relay {
    /// Passes connections on to the server of `url`, a connection URL.
    async fn to(url: &str) -> Self {
        let mut through = reqwest::Url::parse(url).unwrap();
        let database = format!(
            "{}:{}",
            through.host_str().unwrap(),
            through.port().unwrap_or(5432)
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        through.set_host(Some("127.0.0.1")).unwrap();
        let port = listener.local_addr().unwrap().port();
        through.set_port(Some(port)).unwrap();
        let (cut, state) = tokio::sync::watch::channel(false);
        tokio::spawn(async move {
            loop {
                let (mut near, _) = listener.accept().await.unwrap();
                let (mut state, database) = (state.clone(), database.clone());
                tokio::spawn(async move {
                    if *state.borrow() {
                        return;
                    }
                    let mut far = tokio::net::TcpStream::connect(database).await.unwrap();
                    tokio::select! {
                        _ = tokio::io::copy_bidirectional(&mut near, &mut far) => {}
                        _ = state.wait_for(|cut| *cut) => {}
                    }
                });
            }
        });
        Self {
            url: through.to_string(),
            cut,
        }
    }
}

/// IOF-414: a load balancer that asks each copy whether it can serve stops sending to one
/// whose database is out of reach, so every check-in is answered, and sends to it again
/// once the database is back.
#[tokio::test(flavor = "multi_thread")]
async fn a_load_balancer_skips_a_copy_whose_database_is_out_of_reach() {
    if !postgres() {
        return;
    }
    let install = Install::new();
    let config = install.plain_config();
    let admin = init(&config);
    let relay = Relay::to(install.url()).await;
    install.secret("relayed-url", relay.url.as_bytes());
    let relayed = install.path("relayed.toml");
    let body = std::fs::read_to_string(&config).unwrap();
    std::fs::write(&relayed, body.replace("postgres-url", "relayed-url")).unwrap();
    let whole = Server::start(&config);
    let cut_off = Server::start(&relayed);
    let connector = call(
        &whole,
        &admin,
        Method::POST,
        "/v1/keys",
        Some(json!({"name": "gateway", "kind": "connector"})),
    )
    .await;
    let connector = connector["key"].as_str().unwrap();
    let balancer = Balancer::start().await;
    balancer.add(&whole.url);
    balancer.add(&cut_off.url);
    let both = async || {
        until("both copies to be sent to", async || {
            (balancer.sends_to(&whole.url) && balancer.sends_to(&cut_off.url)).then_some(())
        })
        .await;
    };
    both().await;

    relay.cut.send(true).unwrap();
    until("the copy to be skipped", async || {
        (!balancer.sends_to(&cut_off.url)).then_some(())
    })
    .await;
    let before = balancer.answered(&cut_off.url);
    // Each check-in is asserted to be answered.
    let load = Load::start(&Arc::new(Mutex::new(vec![balancer.url.clone()])), connector);
    load.busy().await;
    let skipped = balancer.answered(&cut_off.url) == before;
    let live = reqwest::get(format!("{}/health/live", cut_off.url)).await;

    relay.cut.send(false).unwrap();
    both().await;
    until("the copy to answer check-ins again", async || {
        (balancer.answered(&cut_off.url) > before).then_some(())
    })
    .await;
    load.finish().await;

    assert!(skipped, "a check-in went to the copy that cannot serve");
    assert!(live.unwrap().status().is_success());
}

/// IOF-416, IOF-417: three copies behind a load balancer are each told to stop and started
/// again under steady check-ins and an operator's changes. Every request is answered, and
/// each change's webhook delivery is sent once.
#[tokio::test(flavor = "multi_thread")]
async fn a_rolling_restart_fails_no_request_and_sends_no_delivery_twice() {
    if !postgres() {
        return;
    }
    let receiver = MockServer::start().await;
    // Slow enough that one is often under way as its copy is told to stop.
    let slow = ResponseTemplate::new(200).set_delay(Duration::from_millis(300));
    Mock::given(matchers::method("POST"))
        .respond_with(slow)
        .mount(&receiver)
        .await;
    let install = Install::new();
    let config = install.config(
        "iof.toml",
        &format!(
            "{}[webhooks]\ntimeout_seconds = 10\nattempts = 20\nfirst_retry_seconds = 1\n\
             keep_seconds = 3600\nallow_http = true\n",
            install.signer("signing.pem", 1)
        ),
    );
    // Many times as long as the load balancer waits between its questions.
    let body = std::fs::read_to_string(&config).unwrap();
    let noticed = body.replace("stop_notice_seconds = 0", "stop_notice_seconds = 4");
    assert_ne!(noticed, body);
    std::fs::write(&config, noticed).unwrap();
    let admin = init(&config);
    let mut copies = Vec::new();
    let balancer = Balancer::start().await;
    for _ in 0..3 {
        let server = Server::start(&config);
        balancer.add(&server.url);
        copies.push(server);
    }
    let sent_to = async |url: &str| {
        until("the copy to be sent to", async || {
            balancer.sends_to(url).then_some(())
        })
        .await;
    };
    for server in &copies {
        sent_to(&server.url).await;
    }
    let connector = json!({"name": "gateway", "kind": "connector"});
    let connector = call_at(
        &balancer.url,
        &admin,
        Method::POST,
        "/v1/keys",
        Some(connector),
    )
    .await;
    let connector = connector["key"].as_str().unwrap();
    let hook = json!({"url": receiver.uri(), "events": ["flag.created"]});
    call_at(
        &balancer.url,
        &admin,
        Method::POST,
        "/v1/webhooks",
        Some(hook),
    )
    .await;

    // Each check-in and each change is asserted to be answered well.
    let serving: Serving = Arc::new(Mutex::new(vec![balancer.url.clone()]));
    let load = Load::start(&serving, connector);
    let done = Arc::new(AtomicBool::new(false));
    let operator = tokio::spawn({
        let (url, admin, done) = (balancer.url.clone(), admin.clone(), done.clone());
        async move {
            let mut made = 0;
            while !done.load(Ordering::SeqCst) {
                let flag = json!({"name": format!("flag-{made}")});
                call_at(&url, &admin, Method::POST, "/v1/flags", Some(flag)).await;
                made += 1;
                // pause: the pace of an operator.
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            made
        }
    });
    for _ in 0..3 {
        load.busy().await;
        let stopping = copies.remove(0);
        stopping.tell_to_stop();
        stopping.stopped().await;
        let server = Server::start(&config);
        balancer.add(&server.url);
        sent_to(&server.url).await;
        copies.push(server);
    }
    load.busy().await;
    load.finish().await;
    done.store(true, Ordering::SeqCst);
    let made: usize = operator.await.unwrap();

    let mut database = database::open(&install.database).await.unwrap();
    recorded(&mut database, i64::try_from(made).unwrap()).await;
    let received = receiver.received_requests().await.unwrap();
    let mut ids: Vec<_> = received
        .iter()
        .map(|request| request.headers["webhook-id"].to_str().unwrap().to_owned())
        .collect();
    ids.sort();
    ids.dedup();
    assert_eq!((received.len(), ids.len()), (made, made));
}

/// How many sessions wait for one of IoF's advisory locks.
async fn waiting(connection: &mut AnyConnection) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM pg_locks
         WHERE locktype = 'advisory' AND classid = $1 AND NOT granted
             AND database = (SELECT oid FROM pg_database WHERE datname = current_database())",
    )
    .bind(i64::from(LOCKS))
    .fetch_one(connection)
    .await
    .unwrap()
}

/// IOF-417: the timed work is another copy's before the copy that was told to stop has
/// finished its requests, and its place is given up once it has.
#[tokio::test(flavor = "multi_thread")]
async fn a_copy_told_to_stop_hands_on_the_timed_work_while_it_finishes() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    if !postgres() {
        return;
    }
    let install = Install::new();
    let config = install.plain_config();
    let admin = init(&config);
    let mut first = Server::start(&config);
    first.wait_to_own();
    let mut second = Server::start(&config);
    let mut connection = database::open(&install.database).await.unwrap();
    let flag = "{\"name\": \"f\"}";
    let address = first.url.strip_prefix("http://").unwrap();
    let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
    let head = format!(
        "POST /v1/flags HTTP/1.1\r\nHost: iof\r\nAuthorization: Bearer {admin}\r\n\
         Content-Type: application/json\r\nExpect: 100-continue\r\nContent-Length: {}\r\n\r\n",
        flag.len()
    );
    stream.write_all(head.as_bytes()).await.unwrap();
    // The server says so once the route reads the body: the request is under way.
    let mut going = [0; 25];
    stream.read_exact(&mut going).await.unwrap();
    assert_eq!(&going, b"HTTP/1.1 100 Continue\r\n\r\n");

    first.tell_to_stop();
    second.wait_to_own();
    assert!(
        first.child.try_wait().unwrap().is_none(),
        "it stopped early"
    );
    assert_eq!(holders(&mut connection, 3).await, 2);
    stream.write_all(flag.as_bytes()).await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();

    assert!(answer.starts_with("HTTP/1.1 201 "), "{answer}");
    first.stopped().await;
    until("the place to be given up", async || {
        (holders(&mut connection, 3).await == 1).then_some(())
    })
    .await;
}

/// A copy told to stop while it waits to join stops, with nothing to finish.
#[tokio::test(flavor = "multi_thread")]
async fn a_copy_told_to_stop_before_it_serves_stops_at_once() {
    if !postgres() {
        return;
    }
    let install = Install::new();
    let config = install.plain_config();
    init(&config);
    let mut joining = database::open(&install.database).await.unwrap();
    // The lock copies join under.
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT CAST(pg_advisory_lock({LOCKS}, 4) AS text)"
    )))
    .execute(&mut joining)
    .await
    .unwrap();
    let child = Command::new(BINARY)
        .args(["serve", text(&config)])
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut connection = database::open(&install.database).await.unwrap();
    until("the copy to wait to join", async || {
        (waiting(&mut connection).await == 1).then_some(())
    })
    .await;

    let told = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status();
    assert!(told.unwrap().success());
    let output = child.wait_with_output().unwrap();

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        stderr(&output),
        "iof-server: told to stop before it served\n"
    );
}

/// A copy that cannot take its place again, for a reason that does not pass, stops.
#[tokio::test(flavor = "multi_thread")]
async fn a_copy_that_can_never_rejoin_stops() {
    if !postgres() {
        return;
    }
    let install = Install::new();
    let mut server = Server::start(&install.plain_config());
    let (cluster, name) = install.url().rsplit_once('/').unwrap();
    let (cluster, name) = (cluster.to_owned(), name.to_owned());
    let mut connection = database::open(&install.database).await.unwrap();
    let mut admin = database::open(&Location::Postgres(format!("{cluster}/postgres")))
        .await
        .unwrap();

    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "ALTER DATABASE {name} ALLOW_CONNECTIONS false"
    )))
    .execute(&mut admin)
    .await
    .unwrap();
    end_every_connection(&mut connection).await;

    let status = until("the copy to stop", async || {
        server.child.try_wait().unwrap()
    })
    .await;
    assert_eq!(status.code(), Some(2));
    server.wait_for("iof-server: cannot open the database (PostgreSQL)");
}

/// A signing service that holds test key 1.
struct SigningService;

impl wiremock::Respond for SigningService {
    fn respond(&self, request: &wiremock::Request) -> ResponseTemplate {
        if request.url.path() == "/keys" {
            return ResponseTemplate::new(200).set_body_json(json!({"keys": [{"id": 1}]}));
        }
        let asked: Value = serde_json::from_slice(&request.body).unwrap();
        let bytes = BASE64.decode(asked["bytes"].as_str().unwrap()).unwrap();
        let pem = std::fs::read_to_string(vectors::path("keys/key-1-private.pem")).unwrap();
        let signature: Signature = SigningKey::from_pkcs8_pem(&pem).unwrap().sign(&bytes);
        let signature = BASE64.encode(signature.to_bytes());
        ResponseTemplate::new(200).set_body_json(json!({ "signature": signature }))
    }
}

/// IOF-245: copies that ask one signing service join one install.
#[test]
fn copies_with_a_signing_service_join_one_install() {
    if !postgres() {
        return;
    }
    let install = Install::new();
    install.secret("credential", b"secret");
    let config = install.config(
        "iof.toml",
        &format!(
            "[signer]\nkind = \"service\"\nurl = \"https://signer.example\"\n\
             credential_file = \"{}\"\ntimeout_ms = 1000\n",
            install.path("credential").display()
        ),
    );

    let _one = Server::start(&config);
    let _two = Server::start(&config);
}

/// The set number of a set a device would accept: test key 1 signed it.
fn accepted(set: &[u8]) -> u64 {
    let (header, payload, signature) = open_sign1(set);
    VerifyingKey::from_sec1_bytes(&vectors::read("keys/key-1-public.hex"))
        .unwrap()
        .verify(
            &to_be_signed(&header, &payload),
            &Signature::from_slice(&signature).unwrap(),
        )
        .unwrap();
    number(&payload)
}

/// IOF-245: with each choice of signing, each of three copies signs a set, and disabling a flag is
/// signed by another once the copy that signed last has stopped.
#[tokio::test]
async fn each_copy_signs_with_a_key_file_and_with_a_signing_service() {
    if !postgres() {
        return;
    }
    let service = MockServer::start().await;
    Mock::given(matchers::any())
        .respond_with(SigningService)
        .mount(&service)
        .await;
    for choice in ["file", "service"] {
        let install = Install::new();
        install.secret("credential", b"secret");
        database::migrate(&install.database).await.unwrap();
        let signer = || {
            if choice == "file" {
                Signer::open(&SignerConfig::File {
                    path: install.path("signing.pem"),
                    key_id: 1,
                })
                .unwrap()
            } else {
                let credential = Credential::read(&install.path("credential")).unwrap();
                let wait = Duration::ZERO;
                Signer::Service(
                    ServiceSigner::new(&service.uri(), credential, PATIENCE, wait).unwrap(),
                )
            }
        };
        let mut copies = Vec::new();
        for _ in 0..3 {
            let pool = database::pool(&install.database).await.unwrap();
            copies.push((pool, signer()));
        }
        let full = Report {
            version: (1, 0),
            device_id: "d".to_owned(),
            sequence: 1,
            held_set: None,
            full: Some(Full {
                firmware_version: "1.0.0".to_owned(),
                hardware_revision: "r1".to_owned(),
                declared: vec![Declared {
                    name: "a".to_owned(),
                    restart: false,
                }],
            }),
            states: Vec::new(),
            refusal: None,
            fields: None,
            key_ids: Some(vec![1]),
            take: None,
        };
        let check_in = async |copy: &(iof_server::database::Pool, Signer),
                              report: Option<&Report>| {
            library_check_in(
                &copy.0,
                Some(&copy.1),
                "default",
                "d",
                report,
                1_764_547_200_000,
            )
            .await
            .unwrap()
            .unwrap()
        };

        let first = check_in(&copies[0], Some(&full)).await;
        execute(
            &install.database,
            "INSERT INTO flags (name, description, created_at, project)
                 VALUES ('a', '', 1, 'default');
             INSERT INTO settings VALUES ('a', 'all', '', 'on', 'default')",
        )
        .await;
        let second = check_in(&copies[1], None).await;
        execute(&install.database, "UPDATE settings SET value = 'off'").await;
        let third = check_in(&copies[2], None).await;
        let stopped = copies.pop().unwrap();
        stopped.0.close().await;
        execute(
            &install.database,
            "INSERT INTO disabled_flags VALUES ('a', 'alice', 3, 'default')",
        )
        .await;
        let disable = check_in(&copies[0], None).await;

        let numbers = [first, second, third, disable].map(|set| accepted(&set));
        assert!(numbers.is_sorted_by(|a, b| a < b), "{choice}: {numbers:?}");
    }
}

/// IOF-245: a copy that would sign otherwise than the install does not join it.
#[test]
fn a_copy_whose_signer_is_not_the_install_s_refuses_to_start() {
    if !postgres() {
        return;
    }
    let install = Install::new();
    install.secret(
        "other.pem",
        &std::fs::read(vectors::path("keys/key-2-private.pem")).unwrap(),
    );
    install.secret("credential", b"secret");
    let running = Server::start(&install.plain_config());
    let refused = |name: &str, signers: &str| {
        let config = install.config(name, signers);
        let output = command(&["serve", text(&config)]);
        assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
        stderr(&output)
    };

    let other_key = refused("key.toml", &install.signer("other.pem", 1));
    let service = refused(
        "service.toml",
        &format!(
            "[signer]\nkind = \"service\"\nurl = \"https://signer.example\"\n\
             credential_file = \"{}\"\ntimeout_ms = 1000\n",
            install.path("credential").display()
        ),
    );
    let more = refused(
        "more.toml",
        &format!(
            "{}[projects.lab.signer]\nkind = \"file\"\npath = \"{}\"\nkey_id = 1\n",
            install.signer("signing.pem", 1),
            install.path("other.pem").display()
        ),
    );
    assert!(
        other_key.contains("another private key has this key ID"),
        "{other_key}"
    );
    assert!(
        service.contains("one is a key file and the other a signing service"),
        "{service}"
    );
    assert!(more.contains("the other copies have none for it"), "{more}");

    // A new key ID is a rotation, and joins. The copy that lacks a recorded project's
    // signer does not.
    let rotated = Server::start(&install.config("rotated.toml", &install.signer("other.pem", 2)));
    rotated.stop();
    running.stop();
    // With no copy serving, the next one sets the choice anew.
    let lab = install.config(
        "lab.toml",
        &format!(
            "{}[projects.lab.signer]\nkind = \"file\"\npath = \"{}\"\nkey_id = 1\n",
            install.signer("other.pem", 1),
            install.path("signing.pem").display()
        ),
    );
    let _running = Server::start(&lab);
    let fewer = refused("fewer.toml", &install.signer("other.pem", 1));
    assert!(fewer.contains("has no signer for it"), "{fewer}");
}

/// The plugin settings the database holds for the install: the signature requirement,
/// the most memory and the most call time.
async fn stored_settings(location: &Location) -> (i64, Option<i64>, Option<i64>) {
    let mut connection = database::open(location).await.unwrap();
    sqlx::query_as("SELECT require_signatures, memory_bytes, call_timeout_ms FROM plugin_maximum")
        .fetch_one(&mut connection)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_copy_whose_plugin_settings_are_not_the_install_s_refuses_to_start() {
    if !postgres() {
        return;
    }
    let install = Install::new();
    let signer = install.signer("signing.pem", 1);
    let config =
        |name: &str, top: &str, table: &str| install.config(name, &format!("{top}{signer}{table}"));
    let strict = config(
        "strict.toml",
        "require_plugin_signatures = true\n",
        "[plugin_maximum]\nmemory_bytes = 134217728\n",
    );
    let unsigned = config(
        "unsigned.toml",
        "require_plugin_signatures = false\n",
        "[plugin_maximum]\nmemory_bytes = 134217728\n",
    );
    let unbounded = config("unbounded.toml", "require_plugin_signatures = true\n", "");
    let refused = |config: &Path| {
        let output = command(&["serve", text(config)]);
        assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
        stderr(&output)
    };
    let running = Server::start(&strict);

    let said = refused(&unsigned);
    assert!(
        said.contains("require_plugin_signatures is false here and true for the install"),
        "{said}"
    );
    let said = refused(&unbounded);
    assert!(
        said.contains("[plugin_maximum] memory_bytes is none here and 134217728 for the install"),
        "{said}"
    );
    assert_eq!(
        stored_settings(&install.database).await,
        (1, Some(134217728), None)
    );
    // The install keeps its settings with no copy serving too.
    running.stop();
    refused(&unsigned);
    assert_eq!(
        stored_settings(&install.database).await,
        (1, Some(134217728), None)
    );
}

/// The serving copy is held to what `apply-plugin-settings` writes, with no restart.
#[tokio::test]
async fn a_serving_copy_follows_apply_plugin_settings_at_once() {
    if !postgres() {
        return;
    }
    let install = Install::new();
    let signer = install.signer("signing.pem", 1);
    let strict = install.config(
        "strict.toml",
        &format!(
            "require_plugin_signatures = true\n{signer}\
             [plugin_maximum]\nmemory_bytes = 524288\ncall_timeout_ms = 500\n"
        ),
    );
    let loose = install.config(
        "loose.toml",
        &format!(
            "require_plugin_signatures = false\n{signer}\
             [plugin_maximum]\nmemory_bytes = 134217728\ncall_timeout_ms = 2000\n"
        ),
    );
    database::migrate(&install.database).await.unwrap();
    let key = init(&strict);
    let running = Server::start(&strict);
    // It declares 1 MiB and 1000 ms, and is not signed.
    let component = wat::parse_str(include_str!("support/text.wat")).unwrap();
    let body = json!({"component": BASE64.encode(component)});
    let install_plugin = async || {
        let response = reqwest::Client::new()
            .post(format!("{}/v1/plugins", running.url))
            .bearer_auth(&key)
            .json(&body)
            .timeout(PATIENCE)
            .send()
            .await
            .unwrap();
        (response.status().as_u16(), response.text().await.unwrap())
    };
    let (status, answer) = install_plugin().await;
    assert!(
        status >= 400 && answer.contains("missing signature"),
        "{status} {answer}"
    );

    let applied = command(&["apply-plugin-settings", text(&loose)]);

    assert!(applied.status.success(), "{}", stderr(&applied));
    assert_eq!(
        String::from_utf8(applied.stdout).unwrap(),
        "require_plugin_signatures: true -> false\n\
         [plugin_maximum] memory_bytes: 524288 -> 134217728\n\
         [plugin_maximum] call_timeout_ms: 500 -> 2000\n"
    );
    assert_eq!(
        stored_settings(&install.database).await,
        (0, Some(134217728), Some(2000))
    );
    let (status, answer) = install_plugin().await;
    assert_eq!(status, 201, "{answer}");
    // A copy with the applied values joins; one with the old values does not.
    Server::start(&loose).stop();
    let old = command(&["serve", text(&strict)]);
    assert_eq!(old.status.code(), Some(2), "{}", stderr(&old));
    assert!(
        stderr(&old).contains("require_plugin_signatures is true here and false for the install"),
        "{}",
        stderr(&old)
    );
    running.stop();
}

async fn execute(location: &Location, sql: &'static str) {
    let mut connection = database::open(location).await.unwrap();
    sqlx::raw_sql(sql).execute(&mut connection).await.unwrap();
    // Waited for, since closing a SQLite file writes its write-ahead log into it.
    connection.close().await.unwrap();
}

/// A row or two in every table, with nulls, bytes, and IDs that are not next in line.
const EVERY_TABLE: &str = r#"
INSERT INTO projects (name, created_at, templates_required) VALUES ('lab', 2, 1);
INSERT INTO flags (name, description, created_at, project) VALUES ('f', 'd', 1, 'lab');
INSERT INTO flag_limits (id, flag, kind, value, project) VALUES (7, 'f', 'hardware', 'B', 'lab');
INSERT INTO settings VALUES ('f', 'all', '', '25%', 'lab');
INSERT INTO disabled_flags VALUES ('f', 'alice', 3, 'lab');
INSERT INTO groups VALUES ('g', 1, 'lab', 0, NULL);
INSERT INTO group_devices VALUES ('g', 'd', 'lab');
INSERT INTO devices (id, first_check_in, last_check_in, key_ids, project)
    VALUES ('d', 1, 2, '[1]', 'lab');
INSERT INTO device_flags VALUES ('d', 'f', 'reverted', 0, 'reset', 4, 'lab', 1);
INSERT INTO retries VALUES ('d', 'f', 4, 'alice', 5, 'lab');
INSERT INTO device_sets VALUES ('d', 9, x'0001', x'ff00', 1, NULL, 'lab');
INSERT INTO api_keys (id, name, kind, fingerprint, created_by, created_at, project, role)
    VALUES (5, 'k', 'operator', zeroblob(32), 'test', 1, 'lab', 'viewer');
INSERT INTO change_log (id, at, key_name, action, detail) VALUES (11, 1, 'k', 'a', '{}');
INSERT INTO change_log_flags VALUES ('lab', 'f', 11);
INSERT INTO install_log VALUES (3, 1, 'k', 'key', 5, 'a', '{}');
UPDATE meta SET last_set_number = 9;
INSERT INTO people (id, issuer, subject, name, access_from, first_sign_in, last_sign_in)
    VALUES (2, 'i', 's', 'n', 'iof', 1, 2);
INSERT INTO person_access (person, project, role, access_from)
    VALUES (2, 'lab', 'editor', 'iof');
INSERT INTO sessions VALUES (x'aa', 2, 100);
INSERT INTO sign_ins VALUES ('s', 'n', 'v', 100);
INSERT INTO teams (id, name, created_at, project) VALUES (4, 't', 1, 'lab');
INSERT INTO teams (id, name, created_at, project) VALUES (8, 'gone', 1, 'lab');
DELETE FROM teams WHERE id = 8;
INSERT INTO team_members VALUES (4, 'key', 5, 1, 0);
INSERT INTO flag_owners VALUES ('f', 'team', 4, 'lab');
UPDATE flags SET template = 'radio';
INSERT INTO flag_templates VALUES ('lab', 'radio', '{"description":"d"}', 1);
INSERT INTO webhooks (id, project, url, events, secret, created_at)
    VALUES (1, 'lab', 'https://e.example', '["flag.disabled"]', zeroblob(32), 1);
INSERT INTO webhook_deliveries (id, webhook, event_id, type, body, created_at, next_attempt_at)
    VALUES (6, 1, 'e', 'flag.disabled', '{}', 1, 1);
INSERT INTO decision_hooks VALUES (2, 'lab', 'https://h.example', zeroblob(32), 5, 'deny', 1);
INSERT INTO field_definitions (project, target, name, created_at, version, reported,
                               connector, must_be_known, makes_groups, max_groups)
    VALUES ('lab', 'device', 'site', 1, 1, 1, 0, 1, 0, NULL),
           ('lab', 'device', 'tier', 1, 0, 0, 1, 0, 1, 3),
           ('lab', 'flag', 'owner', 1, 0, 0, 0, 0, 0, NULL);
INSERT INTO device_fields (project, device_id, name, value, set_at)
    VALUES ('lab', 'd', 'site', 'x', 7);
INSERT INTO flag_fields (project, flag, name, value) VALUES ('lab', 'f', 'owner', 'y');
INSERT INTO groups VALUES ('matched', 1, 'lab', 1, NULL), ('tier=vip', 1, 'lab', 0, 'tier');
INSERT INTO group_conditions (project, group_name, position, name, op, operands)
    VALUES ('lab', 'matched', 1, 'site', 'equals', '["x"]'),
           ('lab', 'matched', 2, NULL, 'at_least', '["1.0.0"]');
INSERT INTO plugins (id, name, component, sha256, description, memory_bytes, call_timeout_ms,
        installed_at)
    VALUES (3, 'p', x'0061736d', 'h', '{}', 1, 1, 1);
INSERT INTO plugin_storage VALUES (3, 'key', x'01', NULL), (3, 'key', x'02', 'lab');
INSERT INTO plugin_events (id, plugin, body, project) VALUES (2, 3, '{}', 'lab');
INSERT INTO plugin_timers (id, plugin, name, due_at) VALUES (2, 3, 't', 1);
UPDATE plugin_maximum SET memory_bytes = 10, require_signatures = 1;
UPDATE plugins SET source = 'https://p.example/p.wasm', version = '1.0.0', publisher_key = 'k',
    signature = 's';
INSERT INTO plugin_entries VALUES ('p', '{}');
INSERT INTO publishers VALUES (4, 'acme', 'k', 'F', 0), (6, 'gone', 'l', 'G', 1);
"#;

/// Every row of every table of the SQLite file, and the IDs it has given, as sorted text.
async fn contents(path: &Path) -> Vec<String> {
    let mut connection = database::open(path).await.unwrap();
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_schema WHERE type = 'table' AND name <> '_sqlx_migrations'
         ORDER BY name",
    )
    .fetch_all(&mut connection)
    .await
    .unwrap();
    let mut rows = Vec::new();
    for table in tables {
        let columns: Vec<String> = sqlx::query_scalar(
            // Each write of a project's rows gives it a new one, a copy of them included.
            "SELECT name FROM pragma_table_info($1) WHERE name <> 'settings_version'
                 ORDER BY cid",
        )
        .bind(&table)
        .fetch_all(&mut connection)
        .await
        .unwrap();
        let quoted: Vec<String> = columns.iter().map(|c| format!("quote({c})")).collect();
        let read = format!("SELECT {} FROM {table}", quoted.join(" || ',' || "));
        let found: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(read))
            .fetch_all(&mut connection)
            .await
            .unwrap();
        rows.extend(found.into_iter().map(|row| format!("{table}: {row}")));
    }
    rows.sort();
    rows
}

/// `rows` of [`contents`] but `meta`'s, and where `meta` says set numbers stand: the last
/// given, and the last a freeze made outdated.
fn numbered(mut rows: Vec<String>) -> (Vec<String>, (i64, i64)) {
    let at = rows
        .iter()
        .position(|row| row.starts_with("meta: "))
        .unwrap();
    let meta = rows.remove(at);
    let values: Vec<i64> = meta["meta: ".len()..]
        .split(',')
        .map(|value| value.parse().unwrap())
        .collect();
    (rows, (values[1], values[2]))
}

async fn sqlite_install(install: &Install) -> PathBuf {
    let path = install.path("iof.db");
    database::migrate(&path).await.unwrap();
    execute(&Location::Sqlite(path.clone()), EVERY_TABLE).await;
    path
}

/// IOF-246: one command moves everything, and nothing in the install changes.
#[tokio::test]
async fn move_takes_an_install_to_postgresql_whole() {
    if !postgres() {
        return;
    }
    let install = Install::new();
    let config = install.plain_config();
    let sqlite = sqlite_install(&install).await;
    let before = std::fs::read(&sqlite).unwrap();
    let started = iof_server::api::system_time();

    let moved = command(&["move", text(&config), text(&sqlite)]);

    assert!(moved.status.success(), "{}", stderr(&moved));
    assert_eq!(
        std::fs::read(&sqlite).unwrap(),
        before,
        "the source is only read"
    );
    let backup = install.path("backup.db");
    database::backup(&install.database, &backup).await.unwrap();
    let (moved_rows, moved_numbers) = numbered(contents(&backup).await);
    let (rows, numbers) = numbered(contents(&sqlite).await);
    assert_eq!(moved_rows, rows);
    // Set numbers go on from the greater of the file's last and the clock (IOF-408).
    assert_eq!(numbers, (9, 0));
    assert!(moved_numbers.0 >= started, "{moved_numbers:?}");
    assert_eq!(moved_numbers.1, 0);
    // A removed team's ID is never given to another, after the move either.
    execute(
        &install.database,
        "INSERT INTO teams (name, created_at, project) VALUES ('new', 1, 'lab')",
    )
    .await;
    let mut connection: AnyConnection = database::open(&install.database).await.unwrap();
    let row = sqlx::query("SELECT id FROM teams WHERE name = 'new'")
        .fetch_one(&mut connection)
        .await
        .unwrap();
    assert_eq!(row.get::<i64, _>("id"), 9);

    let again = command(&["move", text(&config), text(&sqlite)]);
    assert_eq!(again.status.code(), Some(2));
    assert!(
        stderr(&again).contains("already holds an install"),
        "{}",
        stderr(&again)
    );
}

#[tokio::test]
async fn move_refuses_a_served_database_a_file_that_is_not_iof_s_and_a_sqlite_configuration() {
    if !postgres() {
        return;
    }
    let install = Install::new();
    let config = install.plain_config();
    let sqlite = sqlite_install(&install).await;
    let not_iof = install.path("signing.pem");

    let wrong_file = command(&["move", text(&config), text(&not_iof)]);
    let missing = command(&["move", text(&config), text(&install.path("none.db"))]);
    let server = Server::start(&config);
    let served = command(&["move", text(&config), text(&sqlite)]);
    server.stop();
    let to_sqlite = install.path("sqlite.toml");
    std::fs::write(
        &to_sqlite,
        std::fs::read_to_string(&config).unwrap().replace(
            &format!(
                "postgres.url_file = \"{}\"\npostgres.connections = 2\n\
                 postgres.stop_notice_seconds = 0",
                install.path("postgres-url").display()
            ),
            &format!("database = \"{}\"", install.path("other.db").display()),
        ),
    )
    .unwrap();
    let no_postgres = command(&["move", text(&to_sqlite), text(&sqlite)]);

    for (output, why) in [
        (wrong_file, "it is not a backup of an IoF database"),
        (missing, "is not a file"),
        (served, "Stop every copy first"),
        (no_postgres, "chooses no PostgreSQL database"),
    ] {
        assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
        assert!(stderr(&output).contains(why), "{why}: {}", stderr(&output));
    }
    assert!(!install.path("none.db.lock").exists());
}

/// IOF-246: a server that serves the SQLite file would go on changing it, so the move
/// waits for it to stop.
#[tokio::test]
async fn move_is_refused_while_a_server_holds_the_sqlite_file() {
    if !postgres() {
        return;
    }
    let install = Install::new();
    let config = install.plain_config();
    let sqlite = sqlite_install(&install).await;
    // As a server on this file holds it.
    let held = database::lock(&sqlite).unwrap();

    let moved = command(&["move", text(&config), text(&sqlite)]);

    drop(held);
    assert_eq!(moved.status.code(), Some(2));
    assert!(stderr(&moved).contains("is locked"), "{}", stderr(&moved));
    // Nothing was written: the database does not even have the schema.
    let mut connection = database::open(&install.database).await.unwrap();
    let tables: i64 =
        sqlx::query_scalar("SELECT count(*) FROM pg_tables WHERE schemaname = 'public'")
            .fetch_one(&mut connection)
            .await
            .unwrap();
    assert_eq!(tables, 0);
}

/// A column's name is the file's, so it is never read as SQL.
#[tokio::test]
async fn move_reads_a_doctored_column_name_as_a_name() {
    if !postgres() {
        return;
    }
    let install = Install::new();
    let config = install.plain_config();
    let sqlite = sqlite_install(&install).await;
    execute(
        &Location::Sqlite(sqlite.clone()),
        r#"ALTER TABLE projects ADD COLUMN "x) SELECT 'in', 1 --" TEXT"#,
    )
    .await;

    let moved = command(&["move", text(&config), text(&sqlite)]);

    assert_eq!(moved.status.code(), Some(2));
    assert!(
        stderr(&moved)
            .contains(r#"column "x) SELECT 'in', 1 --" of relation "projects" does not exist"#),
        "{}",
        stderr(&moved)
    );
}

/// IOF-247: a backup, then a restore, reads back the backed-up state.
#[tokio::test]
async fn restore_reads_back_what_was_backed_up() {
    if !postgres() {
        return;
    }
    let install = Install::new();
    // The plugin settings the install holds, which its copy has to share.
    let signer = install.signer("signing.pem", 1);
    let config = install.config(
        "iof.toml",
        &format!("require_plugin_signatures = true\n{signer}[plugin_maximum]\nmemory_bytes = 10\n"),
    );
    let sqlite = sqlite_install(&install).await;
    database::move_to_postgres(&install.database, &sqlite)
        .await
        .unwrap();
    // A moved install keeps them: a copy with others does not start.
    let other = command(&["serve", text(&install.config("other.toml", &signer))]);
    assert_eq!(other.status.code(), Some(2), "{}", stderr(&other));
    assert!(
        stderr(&other).contains(
            "require_plugin_signatures is false here and true for the install, and \
             [plugin_maximum] memory_bytes is none here and 10 for the install"
        ),
        "{}",
        stderr(&other)
    );
    let backup = install.path("backup.db");
    let server = Server::start(&config);

    // While a copy serves, a backup is taken and a restore is not.
    let taken = command(&["backup", text(&config), text(&backup)]);
    assert!(taken.status.success(), "{}", stderr(&taken));
    assert_eq!(
        std::fs::metadata(&backup).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let served = command(&["restore", text(&config), text(&backup)]);
    assert_eq!(served.status.code(), Some(2));
    assert!(
        stderr(&served).contains("Stop every copy first"),
        "{}",
        stderr(&served)
    );
    let again = command(&["backup", text(&config), text(&backup)]);
    assert_eq!(again.status.code(), Some(2));
    assert!(
        stderr(&again).contains("already exists"),
        "{}",
        stderr(&again)
    );
    server.stop();
    execute(
        &install.database,
        "DELETE FROM disabled_flags; INSERT INTO projects (name, created_at) VALUES ('later', 1)",
    )
    .await;

    let restored = command(&["restore", text(&config), text(&backup)]);

    assert!(restored.status.success(), "{}", stderr(&restored));
    let after = install.path("after.db");
    database::backup(&install.database, &after).await.unwrap();
    let (restored_rows, restored_numbers) = numbered(contents(&after).await);
    let (rows, numbers) = numbered(contents(&backup).await);
    assert_eq!(restored_rows, rows);
    assert!(
        restored_numbers >= numbers,
        "{restored_numbers:?} {numbers:?}"
    );
    assert!(!install.path("backup.db.partial").exists());
}

/// A backup that fails leaves no file behind.
#[tokio::test]
async fn a_backup_of_a_database_that_is_not_there_leaves_nothing() {
    if !postgres() {
        return;
    }
    let install = Install::new();
    let backup = install.path("backup.db");
    let url = format!("{}_missing", install.url());

    let failed = database::backup(Location::Postgres(url), &backup).await;

    assert!(failed.unwrap_err().contains("(PostgreSQL)"));
    assert!(!backup.exists() && !install.path("backup.db.partial").exists());
}

#[tokio::test]
async fn an_upgrade_is_refused_while_a_copy_serves() {
    if !postgres() {
        return;
    }
    let install = Install::new();
    let config = install.plain_config();
    let server = Server::start(&config);
    // As if the database were behind this program by one migration.
    execute(
        &install.database,
        "DELETE FROM _sqlx_migrations
         WHERE version = (SELECT max(version) FROM _sqlx_migrations)",
    )
    .await;

    let output = command(&["migrate", text(&config)]);

    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("Stop every copy"),
        "{}",
        stderr(&output)
    );
    server.stop();
}
