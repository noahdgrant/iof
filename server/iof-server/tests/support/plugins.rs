//! The test plugins, and a server that hosts them.

use iof_server_test_support::database as test_database;

use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use iof_server::database::Pool;
use serde_json::{Value, json};
use tower::ServiceExt;

use iof_protocol::vectors;
use iof_server::config::SignerConfig;
use iof_server::decision_hooks::Settings;
use iof_server::keys::{self, Kind};
use iof_server::plugins::{Options, Plugins};
use iof_server::server::{App, routes};
use iof_server::signer::Signer;
use iof_server::webhooks::Registration;
use iof_server::{api, database, projects};

pub use build::component;
use iof_server_test_support::component as build;

/// What an action of [`text_plugin_describing`] needs, as the interface's enum numbers it.
#[derive(Clone, Copy)]
pub enum Needs {
    Reading = 0,
    SettingAFlag = 1,
}

/// One action of [`text_plugin_describing`]: its name, what it needs, whether it changes
/// anything and its input. It is on the project's page and answers any JSON.
pub struct Described<'a> {
    pub name: &'a str,
    pub needs: Needs,
    pub changes: bool,
    pub input: Value,
}

/// One attachment of [`text_plugin_declaring`]: its name, its title and its schema.
pub struct Attached<'a> {
    pub name: &'a str,
    pub title: &'a str,
    pub schema: Value,
}

/// The plugin of `support/text.wat`, declaring the name `declared` and describing
/// `actions`, which it answers with `{}`: any description a test needs, with no build.
pub fn text_plugin_describing(declared: &str, actions: &[Described]) -> Vec<u8> {
    text_plugin_declaring(declared, actions, &[])
}

/// As [`text_plugin_describing`], with `attachments` too, each of whose values it takes.
pub fn text_plugin_declaring(
    declared: &str,
    actions: &[Described],
    attachments: &[Attached],
) -> Vec<u8> {
    // The records go at 8192, 40 bytes for each action and then 24 for each attachment,
    // and the text after them; what the plugin allocates comes after that.
    const RECORDS: u32 = 8192;
    let word = |value: u32| value.to_le_bytes().to_vec();
    let mut text = Vec::new();
    let mut records = Vec::new();
    let attached_at = RECORDS + 40 * actions.len() as u32;
    let mut at = attached_at + 24 * attachments.len() as u32;
    let mut placed = |bytes: &[u8]| {
        let start = at;
        text.extend_from_slice(bytes);
        at += bytes.len() as u32;
        [word(start), word(bytes.len() as u32)].concat()
    };
    for action in actions {
        let input = action.input.to_string();
        records.extend(placed(action.name.as_bytes()));
        // Its description is the summary, at 16.
        records.extend([word(16), word(36)].concat());
        records.extend([action.needs as u8, 0, 0, 0]);
        records.extend(placed(input.as_bytes()));
        // Its result is the "{}" at 256.
        records.extend([word(256), word(2)].concat());
        records.extend([u8::from(action.changes), 0, 0, 0]);
    }
    for attachment in attachments {
        let schema = attachment.schema.to_string();
        records.extend(placed(attachment.name.as_bytes()));
        records.extend(placed(attachment.title.as_bytes()));
        records.extend(placed(schema.as_bytes()));
    }
    assert!(
        at < 65536,
        "the actions do not fit below what the plugin allocates"
    );
    let hex = |bytes: &[u8]| {
        bytes
            .iter()
            .map(|byte| format!("\\{byte:02x}"))
            .collect::<String>()
    };
    let description = [
        word(16),
        word(36),
        word(0),
        word(0),
        word(RECORDS),
        word(actions.len() as u32),
        word(1),
        word(400),
        word(79),
        word(attached_at),
        word(attachments.len() as u32),
    ]
    .concat();
    let wat = include_str!("text.wat");
    let described = "    (data (i32.const 320) \"";
    let start = wat
        .find(described)
        .expect("the text plugin describes itself at 320");
    let end = start + wat[start..].find('\n').unwrap();
    let data = format!(
        "{described}{}\")\n    (data (i32.const {RECORDS}) \"{}{}\")",
        hex(&description),
        hex(&records),
        hex(&text)
    );
    let name = "\\\"name\\\":\\\"example\\\"";
    assert!(wat.contains(name));
    let wat = format!("{}{data}{}", &wat[..start], &wat[end..])
        .replace(
            "(global $next (mut i32) (i32.const 4096))",
            "(global $next (mut i32) (i32.const 65536))",
        )
        .replace(name, &format!("\\\"name\\\":\\\"{declared}\\\""));
    wat::parse_str(wat).unwrap()
}

/// The clock's reading when a test begins, in Unix milliseconds.
pub const NOW: i64 = 1_764_633_600_000;

/// Memory enough for a test plugin.
pub const MEMORY: u64 = 32 * 1024 * 1024;
/// Time enough for any call of a test plugin that ends, however loaded the machine.
pub const TIMEOUT: u64 = 60_000;

pub struct Install {
    pub dir: Arc<tempfile::TempDir>,
    pub pool: Pool,
    pub plugins: Plugins,
    /// The operator API, the check-in call and the MCP server.
    pub router: Router,
    /// A system admin's key.
    pub root: String,
    /// A connector's key in the default project.
    pub connector: String,
    /// What the clock reads.
    pub now: Arc<AtomicI64>,
}

pub fn options(request_timeout: Option<Duration>) -> Options {
    Options {
        restore_on_enable: false,
        mapped_projects: Vec::new(),
        webhooks: Some(Registration { allow_http: true }),
        decision_hooks: Settings {
            allow_http: true,
            request_timeout,
            first_wait: Duration::ZERO,
        },
        sources: iof_server::plugins::source::Settings {
            first_wait: Duration::ZERO,
            iof_key: None,
            ..Default::default()
        },
        signing: Default::default(),
    }
}

impl Install {
    /// A server with the projects `default` and `lab`.
    pub async fn new() -> Self {
        Self::with(options(None)).await
    }

    pub async fn with(options: Options) -> Self {
        let dir = Arc::new(tempfile::tempdir().unwrap());
        let path = test_database::database(dir.path());
        database::migrate(&path).await.unwrap();
        let pool = database::pool(&path).await.unwrap();
        let mut connection = test_database::fixture(&pool).await;
        let (_, root) = keys::create_system_admin(&mut connection, "root", "test", 1)
            .await
            .unwrap();
        let (_, connector) =
            keys::create(&mut connection, "lwm2m", Kind::Connector, None, "root", 1)
                .await
                .unwrap();
        projects::create(&mut connection, "lab", 1).await.unwrap();
        connection.commit().await.unwrap();
        let key = dir.path().join("signing.pem");
        std::fs::copy(vectors::path("keys/key-1-private.pem"), &key).unwrap();
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
        let now = Arc::new(AtomicI64::new(NOW));
        Self::serve(dir, pool, options, root, connector, now)
    }

    fn serve(
        dir: Arc<tempfile::TempDir>,
        pool: Pool,
        options: Options,
        root: String,
        connector: String,
        now: Arc<AtomicI64>,
    ) -> Self {
        let signer = Signer::open(&SignerConfig::File {
            path: dir.path().join("signing.pem"),
            key_id: 1,
        })
        .unwrap();
        let reads = now.clone();
        let clock: api::Clock = Arc::new(move || reads.load(Ordering::SeqCst));
        let plugins = Plugins::new(pool.clone(), clock, options);
        let app = App::new(pool.clone(), signer).plugins(plugins.clone());
        let router = routes(Arc::new(app), false);
        Self {
            dir,
            pool,
            plugins,
            router,
            root,
            connector,
            now,
        }
    }

    /// The same data served by a new host, as after a restart.
    pub async fn restarted(&self) -> Self {
        let pool = database::pool(test_database::database(self.dir.path()))
            .await
            .unwrap();
        Self::serve(
            self.dir.clone(),
            pool,
            options(None),
            self.root.clone(),
            self.connector.clone(),
            self.now.clone(),
        )
    }

    pub fn advance(&self, milliseconds: i64) {
        self.now.fetch_add(milliseconds, Ordering::SeqCst);
    }

    /// Calls the server with `token` in `project`.
    pub async fn call(
        &self,
        token: &str,
        project: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {token}"))
            .header("IoF-Project", project)
            .header("content-type", "application/json");
        let body = body.map_or(Body::empty(), |body| Body::from(body.to_string()));
        let response = self
            .router
            .clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    /// As the system admin in the default project.
    pub async fn send(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.call(&self.root, "default", method, path, body).await
    }

    pub async fn ok(&self, method: Method, path: &str, body: Option<Value>) -> Value {
        let (status, answer) = self.send(method.clone(), path, body).await;
        assert!(status.is_success(), "{method} {path}: {status} {answer}");
        answer
    }

    /// Sends and expects a refusal with this status, returning its sentence.
    pub async fn refused(
        &self,
        status: StatusCode,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> String {
        let (got, answer) = self.send(method.clone(), path, body).await;
        assert_eq!(got, status, "{method} {path}: {answer}");
        answer["error"].as_str().unwrap().to_owned()
    }

    /// A device of the default project checks in and is answered.
    pub async fn check_in(&self) {
        let (status, answer) = self
            .call(
                &self.connector,
                "default",
                Method::POST,
                "/connector/v1/devices/dev-1/check-ins",
                Some(json!({})),
            )
            .await;
        assert!(status.is_success(), "check-in: {status} {answer}");
    }

    pub async fn install(&self, name: &str, component: &[u8], memory: u64, timeout: u64) {
        let body = json!({
            "name": name,
            "component": BASE64.encode(component),
            "memory_bytes": memory,
            "call_timeout_ms": timeout,
        });
        self.ok(Method::POST, "/v1/plugins", Some(body)).await;
    }

    /// Installs a plugin with no numbers: it is held to what it declares.
    pub async fn install_declared(&self, name: &str, component: &[u8]) -> Value {
        let body = json!({"name": name, "component": BASE64.encode(component)});
        self.ok(Method::POST, "/v1/plugins", Some(body)).await
    }

    pub async fn grant(&self, name: &str, grant: Value) {
        self.ok(
            Method::PUT,
            &format!("/v1/plugins/{name}/grant"),
            Some(grant),
        )
        .await;
    }

    pub async fn settings(&self, name: &str, settings: Value) {
        let body = json!({"settings": settings});
        self.ok(
            Method::PUT,
            &format!("/v1/plugins/{name}/settings"),
            Some(body),
        )
        .await;
    }

    pub async fn enable(&self, name: &str, enabled: bool) {
        let body = json!({"enabled": enabled});
        self.ok(
            Method::PUT,
            &format!("/v1/plugins/{name}/enabled"),
            Some(body),
        )
        .await;
    }

    /// The probe, installed as `name` with this grant and these settings, and turned on.
    /// Its `start` has not run.
    pub async fn probe(&self, name: &str, grant: Value, settings: Value) {
        self.install(name, &component("probe"), MEMORY, TIMEOUT)
            .await;
        self.grant(name, grant).await;
        self.settings(name, settings).await;
        self.enable(name, true).await;
    }

    pub async fn show(&self, name: &str) -> Value {
        self.ok(Method::GET, &format!("/v1/plugins/{name}"), None)
            .await
    }

    /// The value of a plugin's status line, or `None`.
    pub async fn status(&self, name: &str, label: &str) -> Option<String> {
        self.show(name).await["status"]
            .as_array()
            .unwrap()
            .iter()
            .find(|line| line["label"] == label)
            .map(|line| line["value"].as_str().unwrap().to_owned())
    }

    /// What the probe's commands answered when it last ran some, one line each.
    pub async fn ran(&self, name: &str) -> Vec<String> {
        let ran = self.status(name, "ran").await.unwrap_or_default();
        ran.lines().map(str::to_owned).collect()
    }

    pub async fn flag(&self, name: &str) {
        self.ok(Method::POST, "/v1/flags", Some(json!({"name": name})))
            .await;
    }

    /// Sets `flag` for every device of the default project.
    pub async fn set_all(&self, flag: &str, value: &str) -> (StatusCode, Value) {
        let path = format!("/v1/flags/{flag}/settings/all");
        self.send(Method::PUT, &path, Some(json!({"value": value})))
            .await
    }

    /// The change log of the default project, as (who, kind, action, detail).
    pub async fn log(&self, path: &str) -> Vec<(String, String, String, Value)> {
        let log = self.ok(Method::GET, path, None).await;
        log["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| {
                let text = |key: &str| entry[key].as_str().unwrap_or_default().to_owned();
                (
                    text("by"),
                    text("by_kind"),
                    text("action"),
                    entry["detail"].clone(),
                )
            })
            .collect()
    }
}
