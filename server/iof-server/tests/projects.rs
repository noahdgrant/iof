//! Projects: one install serves independent products, and nothing done in one reaches
//! another (IOF-186 to IOF-190, IOF-193, IOF-231 to IOF-233, IOF-239). See
//! `design/projects.md`. The calls go through the server's own routes.

use iof_server_test_support::database as test_database;

use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderValue, Method, Request, StatusCode};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, VerifyingKey};
use serde_json::{Value, json};
use sqlx::AnyPool;
use tower::ServiceExt;

use iof_protocol::flag_set::{Flag, FlagSet, Protocol, encode, to_be_signed};
use iof_protocol::report::{
    Declared, FlagState, Full, Refusal, RefusalReason, Report, RevertReason, State,
};
use iof_protocol::vectors;
use iof_server::config::SignerConfig;
use iof_server::keys;
use iof_server::reports::Outcome;
use iof_server::roles::Role;
use iof_server::server::{App, routes};
use iof_server::signer::{Credential, ServiceSigner, Signer};
use iof_server::{database, reports};

/// An install with the default project, which signs with test key 1, and the project
/// "lab", which signs with test key 2. `root` is an install admin key.
struct Install {
    _dir: tempfile::TempDir,
    pool: AnyPool,
    routes: Router,
    root: String,
}

/// The file signer of the shared test key `id`.
fn signer(dir: &std::path::Path, id: u64) -> Signer {
    let path = dir.join(format!("key-{id}.pem"));
    std::fs::copy(vectors::path(&format!("keys/key-{id}-private.pem")), &path).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    Signer::open(&SignerConfig::File { path, key_id: id }).unwrap()
}

/// A migrated database with an install admin key, and no other project yet.
async fn migrated() -> (tempfile::TempDir, AnyPool, String) {
    let dir = tempfile::tempdir().unwrap();
    let path = test_database::database(dir.path());
    database::migrate(&path).await.unwrap();
    let pool = database::pool(&path).await.unwrap();
    let mut connection = pool.acquire().await.unwrap();
    let (_, root) = keys::create_install_admin(&mut connection, "root", "test", 1)
        .await
        .unwrap();
    drop(connection);
    (dir, pool, root)
}

impl Install {
    async fn new() -> Self {
        let (dir, pool, root) = migrated().await;
        let app = App::new(pool.clone(), signer(dir.path(), 1))
            .project_signer("lab", signer(dir.path(), 2))
            .unwrap();
        let install = Self {
            routes: routes(Arc::new(app), false),
            _dir: dir,
            pool,
            root,
        };
        install.project("lab").await;
        install
    }

    async fn project(&self, name: &str) {
        let (status, answer) = self
            .call(
                &self.root,
                None,
                Method::POST,
                "/v1/projects",
                Some(json!({"name": name})),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{answer}");
    }

    async fn call(
        &self,
        key: &str,
        project: Option<&str>,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {key}"));
        if let Some(project) = project {
            request = request.header("IoF-Project", project);
        }
        let request = match body {
            Some(body) => request
                .header("content-type", "application/json")
                .body(Body::from(body.to_string())),
            None => request.body(Body::empty()),
        }
        .unwrap();
        let response = self.routes.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    /// Makes a call as the install admin in `project` that succeeds.
    async fn ok(&self, project: &str, method: Method, path: &str, body: Option<Value>) -> Value {
        let (status, answer) = self
            .call(&self.root, Some(project), method.clone(), path, body)
            .await;
        assert!(
            status.is_success(),
            "{method} {path} in {project}: {status} {answer}"
        );
        answer
    }

    /// The refusal `key` gets, as its status and sentence.
    async fn refusal(
        &self,
        key: &str,
        project: Option<&str>,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (u16, String) {
        let (status, answer) = self.call(key, project, method, path, body).await;
        let sentence = answer["error"].as_str().unwrap_or_default().to_owned();
        (status.as_u16(), sentence)
    }

    /// Makes a key of `project` and returns its ID and token.
    async fn key(&self, project: &str, name: &str, role: Option<&str>) -> (i64, String) {
        let body = match role {
            Some(role) => json!({"name": name, "kind": "operator", "role": role}),
            None => json!({"name": name, "kind": "connector"}),
        };
        let created = self.ok(project, Method::POST, "/v1/keys", Some(body)).await;
        (
            created["id"].as_i64().unwrap(),
            created["key"].as_str().unwrap().to_owned(),
        )
    }

    /// Records a full report from the device of `project`, which declares `new_ui` and
    /// holds both test keys, with `states`.
    async fn report(&self, project: &str, device: &str, states: Vec<State>) {
        let report = Report {
            version: (1, 0),
            device_id: device.to_owned(),
            sequence: 1,
            held_set: None,
            full: Some(Full {
                firmware_version: "1.0.0".to_owned(),
                hardware_revision: "A".to_owned(),
                declared: vec![Declared {
                    name: "new_ui".to_owned(),
                    restart: false,
                }],
            }),
            states,
            refusal: None,
            key_ids: Some(vec![1, 2]),
            fields: None,
            take: None,
        };
        let mut connection = self.pool.acquire().await.unwrap();
        reports::apply(&mut connection, project, device, Some(&report), 1)
            .await
            .unwrap();
    }

    /// The set a connector with this key gets for the device, if any.
    async fn check_in(&self, connector: &str, device: &str) -> Option<Vec<u8>> {
        let path = format!("/connector/v1/devices/{device}/check-ins");
        let (status, answer) = self
            .call(connector, None, Method::POST, &path, Some(json!({})))
            .await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        answer["flag_set"]
            .as_str()
            .map(|set| BASE64.decode(set).unwrap())
    }

    /// The payload a set for the device of `project` has when it lists `on` and `disabled`.
    async fn payload(
        &self,
        project: &str,
        device: &str,
        on: &[&str],
        disabled: &[&str],
    ) -> Vec<u8> {
        let number: i64 = sqlx::query_scalar(
            "SELECT number FROM device_sets WHERE project = $1 AND device_id = $2",
        )
        .bind(project)
        .bind(device)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        encode(&FlagSet {
            protocol: Protocol::V1,
            device_id: device.to_owned(),
            number: number as u64,
            flags: on
                .iter()
                .map(|name| Flag {
                    name: (*name).to_owned(),
                    limits: Vec::new(),
                    retry: None,
                })
                .collect(),
            disabled: disabled.iter().map(|name| (*name).to_owned()).collect(),
            full_report: false,
        })
    }

    /// Everything the project's admin can read of it.
    async fn state(&self, project: &str) -> Vec<Value> {
        let mut state = Vec::new();
        for path in [
            "/v1/flags",
            "/v1/groups",
            "/v1/devices",
            "/v1/keys",
            "/v1/people",
            "/v1/roles",
            "/v1/teams",
            "/v1/change-log",
        ] {
            state.push(self.ok(project, Method::GET, path, None).await);
        }
        state
    }
}

/// Whether the set's signature verifies with the public half of test key `id`.
fn signed_by(set: &[u8], id: u64) -> bool {
    let (header, payload, signature) = vectors::open_sign1(set);
    let key = VerifyingKey::from_sec1_bytes(&vectors::read(&format!("keys/key-{id}-public.hex")))
        .unwrap();
    key.verify(
        &to_be_signed(&header, &payload),
        &Signature::from_slice(&signature).unwrap(),
    )
    .is_ok()
}

fn payload_of(set: &[u8]) -> Vec<u8> {
    vectors::open_sign1(set).1
}

fn on() -> Option<Value> {
    Some(json!({"value": "on"}))
}

const DISABLE: &str = "/v1/flags/new_ui/disable";
const ALL: &str = "/v1/flags/new_ui/settings/all";

/// A set is of one project, so only its flags need identifiers apart (IOF-253): these two
/// names share one, and each is accepted in a project of its own.
#[tokio::test]
async fn two_projects_may_each_hold_one_of_two_names_with_one_identifier() {
    let install = Install::new().await;
    for (project, name) in [("default", "costarring"), ("lab", "liquid")] {
        let flag = Some(json!({"name": name}));
        install.ok(project, Method::POST, "/v1/flags", flag).await;
    }
}

#[tokio::test]
async fn two_projects_flags_of_one_name_never_change_each_others_sets() {
    let install = Install::new().await;
    let (_, here) = install.key("default", "lwm2m", None).await;
    let (_, there) = install.key("lab", "lwm2m", None).await;
    for project in ["default", "lab"] {
        let flag = Some(json!({"name": "new_ui"}));
        install.ok(project, Method::POST, "/v1/flags", flag).await;
        install.report(project, "d1", Vec::new()).await;
    }

    // All devices of one project are not all devices of the other.
    install.ok("default", Method::PUT, ALL, on()).await;
    let first = install.check_in(&here, "d1").await.unwrap();
    let other = install.check_in(&there, "d1").await.unwrap();
    assert_eq!(
        payload_of(&first),
        install.payload("default", "d1", &["new_ui"], &[]).await
    );
    assert_eq!(
        payload_of(&other),
        install.payload("lab", "d1", &[], &[]).await
    );

    // Disabling a flag is of one project: the other device is sent the very set it was.
    install.ok("lab", Method::PUT, DISABLE, None).await;
    let unchanged = install.check_in(&here, "d1").await.unwrap();
    let disabled = install.check_in(&there, "d1").await.unwrap();
    assert_eq!(unchanged, first);
    assert_eq!(
        payload_of(&disabled),
        install.payload("lab", "d1", &[], &["new_ui"]).await
    );

    // So is enabling it, which clears only its own project's settings, and a delete.
    install.ok("lab", Method::DELETE, DISABLE, None).await;
    install.ok("lab", Method::PUT, ALL, on()).await;
    install
        .ok("lab", Method::DELETE, "/v1/flags/new_ui?force=true", None)
        .await;
    assert_eq!(install.check_in(&here, "d1").await.unwrap(), first);
    let flags = install.ok("default", Method::GET, "/v1/flags", None).await;
    assert_eq!(flags["flags"][0]["settings"]["all_devices"], "on");
}

/// A rollout's counts are a read, so they hold only their own project's devices (IOF-187).
#[tokio::test]
async fn a_percentage_counts_only_its_own_projects_devices() {
    let install = Install::new().await;
    // The same flag and group names in both. The default project has two devices, one in
    // its group; lab has five, three in its group.
    for (project, devices, members) in [
        ("default", &["d1", "d2"][..], &["d1"][..]),
        (
            "lab",
            &["d1", "d2", "d3", "d4", "d5"][..],
            &["d1", "d2", "d3"][..],
        ),
    ] {
        let flag = Some(json!({"name": "new_ui"}));
        install.ok(project, Method::POST, "/v1/flags", flag).await;
        let group = Some(json!({"name": "staging"}));
        install.ok(project, Method::POST, "/v1/groups", group).await;
        for device in devices {
            install.report(project, device, Vec::new()).await;
        }
        let members = Some(json!({"devices": members}));
        let path = "/v1/groups/staging/devices";
        install.ok(project, Method::PUT, path, members).await;
        for path in [ALL, "/v1/flags/new_ui/settings/groups/staging"] {
            let all_in = Some(json!({"value": "100%"}));
            install.ok(project, Method::PUT, path, all_in).await;
        }
    }

    // The group's setting decides for its members, so the one for all devices for the rest.
    for (project, all, staging) in [("default", 1, 1), ("lab", 2, 3)] {
        let counted = "/v1/flags?counts=true";
        let flags = install.ok(project, Method::GET, counted, None).await;
        assert_eq!(
            flags["flags"][0]["rollouts"],
            json!({
                "all_devices": {"in": all, "devices": all},
                "groups": {"staging": {"in": staging, "devices": staging}},
            }),
            "{project}"
        );
    }
}

#[tokio::test]
async fn groups_and_device_settings_of_one_project_reach_none_of_the_other() {
    let install = Install::new().await;
    let (_, here) = install.key("default", "lwm2m", None).await;
    for project in ["default", "lab"] {
        let flag = Some(json!({"name": "new_ui"}));
        install.ok(project, Method::POST, "/v1/flags", flag).await;
        let group = Some(json!({"name": "staging"}));
        install.ok(project, Method::POST, "/v1/groups", group).await;
        install.report(project, "d1", Vec::new()).await;
    }
    // The default project's group is empty; lab's group of the same name holds d1.
    let members = Some(json!({"devices": ["d1"]}));
    install
        .ok("lab", Method::PUT, "/v1/groups/staging/devices", members)
        .await;
    for path in [
        "/v1/flags/new_ui/settings/groups/staging",
        "/v1/flags/new_ui/settings/devices/d1",
    ] {
        install.ok("lab", Method::PUT, path, on()).await;
    }
    install
        .ok(
            "default",
            Method::PUT,
            "/v1/flags/new_ui/settings/groups/staging",
            on(),
        )
        .await;

    let set = install.check_in(&here, "d1").await.unwrap();

    assert_eq!(
        payload_of(&set),
        install.payload("default", "d1", &[], &[]).await
    );
}

#[tokio::test]
async fn no_change_made_in_one_project_changes_what_another_reads() {
    let install = Install::new().await;
    // The same names and IDs in both projects, each with a team, a role and a person's
    // access.
    sqlx::query(
        "INSERT INTO people (issuer, subject, name, access_from, first_sign_in, last_sign_in)
         VALUES ('i', 's', 'Pat', 'iof', 1, 1)",
    )
    .execute(&install.pool)
    .await
    .unwrap();
    let mut teams = Vec::new();
    for project in ["default", "lab"] {
        let flag = Some(json!({"name": "new_ui"}));
        install.ok(project, Method::POST, "/v1/flags", flag).await;
        let group = Some(json!({"name": "staging"}));
        install.ok(project, Method::POST, "/v1/groups", group).await;
        let members = Some(json!({"devices": ["d1"]}));
        install
            .ok(project, Method::PUT, "/v1/groups/staging/devices", members)
            .await;
        let reverted = State {
            name: "new_ui".to_owned(),
            state: FlagState::Reverted,
            waiting_for_restart: false,
            revert_reason: Some(RevertReason::Failure),
            revert_number: Some(1),
            confirmed_by_condition: false,
        };
        install.report(project, "d1", vec![reverted]).await;
        let role = Some(json!({"name": "rollout", "permissions": ["flags.set"]}));
        install.ok(project, Method::POST, "/v1/roles", role).await;
        let team = Some(json!({"name": "radio"}));
        let team = install.ok(project, Method::POST, "/v1/teams", team).await;
        teams.push(team["id"].as_i64().unwrap());
        let access = Some(json!({"role": "viewer"}));
        install
            .ok(project, Method::PUT, "/v1/people/1/access", access)
            .await;
        install.key(project, "ci", Some("operator")).await;
    }
    let before = install.state("default").await;
    let keys = install.ok("lab", Method::GET, "/v1/keys", None).await;
    let ci = keys["keys"]
        .as_array()
        .unwrap()
        .iter()
        .find(|key| key["name"] == "ci")
        .and_then(|key| key["id"].as_i64())
        .unwrap();
    let team = teams[1];

    // Every route that changes a project, in lab.
    let changes: Vec<(Method, String, Option<Value>)> = vec![
        (
            Method::PUT,
            "/v1/flags/new_ui/limits".into(),
            Some(json!({"hardware": ["B"]})),
        ),
        (Method::PUT, ALL.into(), on()),
        (
            Method::PUT,
            "/v1/flags/new_ui/settings/groups/staging".into(),
            on(),
        ),
        (
            Method::PUT,
            "/v1/flags/new_ui/settings/devices/d1".into(),
            on(),
        ),
        (
            Method::POST,
            "/v1/flags/new_ui/retries".into(),
            Some(json!({})),
        ),
        (Method::PUT, DISABLE.into(), None),
        (Method::DELETE, DISABLE.into(), None),
        (Method::PUT, "/v1/flags/new_ui/owners/person/1".into(), None),
        (
            Method::DELETE,
            "/v1/flags/new_ui/owners/person/1".into(),
            None,
        ),
        (
            Method::PUT,
            "/v1/groups/staging/devices".into(),
            Some(json!({"devices": ["d9"]})),
        ),
        (Method::POST, "/v1/devices/d1/report-requests".into(), None),
        (Method::DELETE, "/v1/devices/d1".into(), None),
        (
            Method::PUT,
            "/v1/roles/rollout".into(),
            Some(json!({"permissions": []})),
        ),
        (Method::DELETE, "/v1/roles/rollout".into(), None),
        (
            Method::PUT,
            format!("/v1/teams/{team}"),
            Some(json!({"name": "wireless"})),
        ),
        (
            Method::PUT,
            format!("/v1/teams/{team}/members"),
            Some(json!({"members": [{"kind": "person", "id": 1}]})),
        ),
        (Method::DELETE, format!("/v1/teams/{team}"), None),
        (
            Method::PUT,
            "/v1/people/1/access".into(),
            Some(json!({"role": "admin"})),
        ),
        (
            Method::PUT,
            format!("/v1/keys/{ci}/access"),
            Some(json!({"role": "viewer"})),
        ),
        (Method::DELETE, format!("/v1/keys/{ci}"), None),
        (Method::DELETE, "/v1/flags/new_ui".into(), None),
    ];
    for (method, path, body) in changes {
        install.ok("lab", method, &path, body).await;
    }

    assert_eq!(install.state("default").await, before);
}

#[tokio::test]
async fn a_key_or_team_of_another_project_is_not_there() {
    let install = Install::new().await;
    let (theirs, _) = install.key("default", "ci", Some("operator")).await;
    let team = Some(json!({"name": "radio"}));
    let team = install.ok("default", Method::POST, "/v1/teams", team).await;
    let team = team["id"].as_i64().unwrap();
    let (_, admin) = install.key("lab", "boss", Some("admin")).await;
    let flag = Some(json!({"name": "new_ui"}));
    install.ok("lab", Method::POST, "/v1/flags", flag).await;
    let mine = Some(json!({"name": "mine"}));
    let mine = install.ok("lab", Method::POST, "/v1/teams", mine).await;
    let mine = mine["id"].as_i64().unwrap();

    let no_key = (404, format!("no key has the ID {theirs}"));
    let access = Some(json!({"role": "viewer"}));
    let key = format!("/v1/keys/{theirs}");
    assert_eq!(
        install
            .refusal(&admin, None, Method::DELETE, &key, None)
            .await,
        no_key
    );
    let path = format!("{key}/access");
    assert_eq!(
        install
            .refusal(&admin, None, Method::PUT, &path, access)
            .await,
        no_key
    );
    let no_team = (404, format!("no team has the ID {team}"));
    let there = format!("/v1/teams/{team}");
    for (method, path, body) in [
        (Method::PUT, there.clone(), Some(json!({"name": "x"}))),
        (Method::DELETE, there.clone(), None),
        (
            Method::PUT,
            format!("{there}/members"),
            Some(json!({"members": []})),
        ),
        (
            Method::PUT,
            format!("/v1/flags/new_ui/owners/team/{team}"),
            None,
        ),
    ] {
        let refused = install.refusal(&admin, None, method, &path, body).await;
        assert_eq!(refused, no_team, "{path}");
    }
    let path = format!("/v1/flags/new_ui/owners/key/{theirs}");
    let (status, _) = install
        .refusal(&admin, None, Method::PUT, &path, None)
        .await;
    assert_eq!(status, 404);
    let path = format!("/v1/teams/{mine}/members");
    let body = Some(json!({"members": [{"kind": "key", "id": theirs}]}));
    let (status, _) = install
        .refusal(&admin, None, Method::PUT, &path, body)
        .await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn a_key_acts_in_its_own_project_and_is_refused_every_other() {
    let install = Install::new().await;
    let (_, bob) = install.key("default", "bob", Some("admin")).await;
    let (_, amy) = install.key("lab", "amy", Some("admin")).await;

    // Without the header, a lab key acts in lab.
    let flag = Some(json!({"name": "lab_only"}));
    let (status, _) = install
        .call(&amy, None, Method::POST, "/v1/flags", flag)
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, flags) = install
        .call(&bob, None, Method::GET, "/v1/flags", None)
        .await;
    assert_eq!(flags, json!({"flags": []}));

    // A project that exists and one that does not are refused in the same words.
    for asked in ["lab", "nowhere"] {
        let refused = install
            .refusal(&bob, Some(asked), Method::GET, "/v1/flags", None)
            .await;
        let sentence = format!(
            "this needs access to the project \"{asked}\", and the key \"bob\" belongs to the \
             project \"default\""
        );
        assert_eq!(refused, (403, sentence));
    }
    let refused = install
        .refusal(
            &install.root,
            Some("nowhere"),
            Method::GET,
            "/v1/flags",
            None,
        )
        .await;
    assert_eq!(refused, (404, "no project is named \"nowhere\"".to_owned()));

    // A header that is not text names nothing.
    let request = Request::get("/v1/flags")
        .header("authorization", format!("Bearer {bob}"))
        .header("IoF-Project", HeaderValue::from_bytes(b"\xff").unwrap())
        .body(Body::empty())
        .unwrap();
    let response = install.routes.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn only_an_install_admin_manages_the_install() {
    let install = Install::new().await;
    let (_, bob) = install.key("default", "bob", Some("admin")).await;
    sqlx::query(
        "INSERT INTO people (issuer, subject, name, access_from, first_sign_in, last_sign_in)
         VALUES ('i', 's', 'Pat', 'iof', 1, 1)",
    )
    .execute(&install.pool)
    .await
    .unwrap();
    let keys = install.ok("default", Method::GET, "/v1/keys", None).await;
    let root = keys["keys"][0]["id"].as_i64().unwrap();
    assert_eq!(keys["keys"][0]["install_admin"], true);

    let not_one = "this needs an install admin, and the key \"bob\" is not one".to_owned();
    for (method, path, body) in [
        (
            Method::POST,
            "/v1/projects".to_owned(),
            Some(json!({"name": "mine"})),
        ),
        (Method::GET, "/v1/install/change-log".to_owned(), None),
        (
            Method::PUT,
            "/v1/people/1/install-admin".to_owned(),
            Some(json!({"install_admin": true})),
        ),
        (
            Method::POST,
            "/v1/keys".to_owned(),
            Some(json!({"name": "x", "kind": "operator", "install_admin": true})),
        ),
        (Method::DELETE, format!("/v1/keys/{root}"), None),
        (
            Method::PUT,
            format!("/v1/keys/{root}/access"),
            Some(json!({"role": "viewer"})),
        ),
    ] {
        let refused = install.refusal(&bob, None, method, &path, body).await;
        assert_eq!(refused, (403, not_one.clone()), "{path}");
    }
    // A project's admin neither sees the install admin keys nor other projects.
    let (_, listed) = install
        .call(&bob, None, Method::GET, "/v1/keys", None)
        .await;
    assert_eq!(listed["keys"].as_array().unwrap().len(), 1);
    let (_, projects) = install
        .call(&bob, None, Method::GET, "/v1/projects", None)
        .await;
    assert_eq!(
        projects,
        json!({"projects": [{"name": "default", "created_at": 0, "default": true}]})
    );
    // Nor may even an install admin change what an install admin key is.
    let path = format!("/v1/keys/{root}/access");
    let (status, _) = install
        .refusal(
            &install.root,
            None,
            Method::PUT,
            &path,
            Some(json!({"role": "viewer"})),
        )
        .await;
    assert_eq!(status, 409);
    for body in [
        json!({"name": "x", "kind": "connector", "install_admin": true}),
        json!({"name": "x", "kind": "operator", "role": "viewer", "install_admin": true}),
        json!({"name": "x", "kind": "operator", "groups": ["g"], "install_admin": true}),
        json!({"name": "x", "kind": "operator", "own_flags": true, "install_admin": true}),
    ] {
        let (status, sentence) = install
            .refusal(
                &install.root,
                None,
                Method::POST,
                "/v1/keys",
                Some(body.clone()),
            )
            .await;
        assert_eq!(status, 400, "{body}: {sentence}");
    }
}

#[tokio::test]
async fn a_project_says_its_signing_key_id_and_never_another_projects() {
    let install = Install::new().await;
    install.project("bare").await;

    let default = install
        .ok("default", Method::GET, "/v1/project", None)
        .await;
    assert_eq!(
        default,
        json!({"name": "default", "created_at": 0, "signer": {"kind": "file", "key_id": 1}})
    );
    let lab = install.ok("lab", Method::GET, "/v1/project", None).await;
    assert_eq!(lab["signer"], json!({"kind": "file", "key_id": 2}));
    assert!(lab["created_at"].as_i64().unwrap() > 0, "{lab}");
    // A project the configuration gives no signer says so, and borrows no other's.
    let bare = install.ok("bare", Method::GET, "/v1/project", None).await;
    assert_eq!(bare["signer"], Value::Null, "{bare}");
}

#[tokio::test]
async fn a_project_needs_a_new_name_of_letters_digits_hyphens_and_underscores() {
    let install = Install::new().await;

    for name in ["", " ", "a b", "a/b", "a.b", "é", ".."] {
        let (status, sentence) = install
            .refusal(
                &install.root,
                None,
                Method::POST,
                "/v1/projects",
                Some(json!({"name": name})),
            )
            .await;
        assert_eq!(status, 400, "{name:?}: {sentence}");
    }
    let again = install
        .refusal(
            &install.root,
            None,
            Method::POST,
            "/v1/projects",
            Some(json!({"name": "lab"})),
        )
        .await;
    assert_eq!(
        again,
        (409, "a project named \"lab\" already exists".to_owned())
    );
    install.project("Heat-Pump_2").await;
    let listed = install
        .ok("default", Method::GET, "/v1/projects", None)
        .await;
    let names: Vec<&str> = listed["projects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|project| project["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Heat-Pump_2", "default", "lab"]);
}

#[tokio::test]
async fn the_install_log_records_changes_to_the_install_and_a_projects_log_its_own() {
    let install = Install::new().await;
    sqlx::query(
        "INSERT INTO people (issuer, subject, name, access_from, first_sign_in, last_sign_in)
         VALUES ('i', 's', 'Pat', 'iof', 1, 1)",
    )
    .execute(&install.pool)
    .await
    .unwrap();
    let body = Some(json!({"name": "ops", "kind": "operator", "install_admin": true}));
    let ops = install.ok("lab", Method::POST, "/v1/keys", body).await;
    let id = ops["id"].as_i64().unwrap();
    let made = Some(json!({"install_admin": true}));
    install
        .ok("lab", Method::PUT, "/v1/people/1/install-admin", made)
        .await;
    install
        .ok("lab", Method::DELETE, &format!("/v1/keys/{id}"), None)
        .await;
    install.key("lab", "ci", Some("viewer")).await;

    let log = install
        .ok("lab", Method::GET, "/v1/install/change-log", None)
        .await;
    let entries: Vec<(&str, &str, &Value)> = log["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            (
                entry["action"].as_str().unwrap(),
                entry["by"].as_str().unwrap(),
                &entry["detail"],
            )
        })
        .collect();
    assert_eq!(
        entries,
        [
            ("create_project", "root", &json!({"name": "lab"})),
            (
                "create_key",
                "root",
                &json!({"id": id, "name": "ops", "kind": "operator", "role": "admin",
                        "groups": null, "own_flags": false, "install_admin": true})
            ),
            (
                "set_install_admin",
                "root",
                &json!({"id": 1, "name": "Pat", "install_admin": true})
            ),
            ("revoke_key", "root", &json!({"id": id, "name": "ops"})),
        ]
    );
    let lab = install.ok("lab", Method::GET, "/v1/change-log", None).await;
    assert_eq!(lab["entries"].as_array().unwrap().len(), 1);
    assert_eq!(lab["entries"][0]["detail"]["name"], "ci");
    let default = install
        .ok("default", Method::GET, "/v1/change-log", None)
        .await;
    assert_eq!(default, json!({"entries": []}));
}

#[tokio::test]
async fn an_install_admin_keys_name_is_no_other_live_keys() {
    let install = Install::new().await;
    install.key("lab", "ci", Some("viewer")).await;

    for (project, body) in [
        ("lab", json!({"name": "root", "kind": "connector"})),
        (
            "lab",
            json!({"name": "ci", "kind": "operator", "install_admin": true}),
        ),
    ] {
        let (status, sentence) = install
            .refusal(
                &install.root,
                Some(project),
                Method::POST,
                "/v1/keys",
                Some(body),
            )
            .await;
        assert_eq!(status, 409, "{sentence}");
    }
    // Two projects may each have a key of one name.
    install.key("default", "ci", Some("viewer")).await;
}

#[tokio::test]
async fn a_role_is_a_projects_own_and_in_use_only_there() {
    let install = Install::new().await;
    for (project, permission) in [("default", "flags.disable"), ("lab", "devices.read")] {
        let role = Some(json!({"name": "rollout", "permissions": [permission]}));
        install.ok(project, Method::POST, "/v1/roles", role).await;
    }
    let flag = Some(json!({"name": "new_ui"}));
    install.ok("lab", Method::POST, "/v1/flags", flag).await;
    let (_, dev) = install.key("lab", "dev", Some("rollout")).await;

    // The key has lab's "rollout", not the default project's.
    let (status, sentence) = install
        .refusal(&dev, None, Method::PUT, DISABLE, None)
        .await;
    assert_eq!(status, 403, "{sentence}");
    // The default project's role is free to go; lab's is in use.
    install
        .ok("default", Method::DELETE, "/v1/roles/rollout", None)
        .await;
    let (status, _) = install
        .refusal(
            &install.root,
            Some("lab"),
            Method::DELETE,
            "/v1/roles/rollout",
            None,
        )
        .await;
    assert_eq!(status, 409);
}

// Signing keys: IOF-190.

#[tokio::test]
async fn each_projects_sets_are_signed_with_its_own_key_and_no_others() {
    let install = Install::new().await;
    for (project, own, other) in [("default", 1, 2), ("lab", 2, 1)] {
        let (_, connector) = install.key(project, "lwm2m", None).await;
        install.report(project, "d1", Vec::new()).await;

        let set = install.check_in(&connector, "d1").await.unwrap();

        assert!(signed_by(&set, own), "{project}");
        assert!(!signed_by(&set, other), "{project}");
    }
}

#[tokio::test]
async fn a_project_with_no_signer_records_the_device_and_sends_no_set() {
    let install = Install::new().await;
    install.project("unsigned").await;
    let (_, connector) = install.key("unsigned", "lwm2m", None).await;

    let set = install.check_in(&connector, "d1").await;

    assert_eq!(set, None);
    let devices = install
        .ok("unsigned", Method::GET, "/v1/devices", None)
        .await;
    assert_eq!(devices["devices"][0]["id"], "d1");
}

#[tokio::test]
async fn a_project_is_not_given_a_key_another_has() {
    let (dir, pool, _) = migrated().await;
    let app = App::new(pool.clone(), signer(dir.path(), 1))
        .project_signer("lab", signer(dir.path(), 2))
        .unwrap();

    // The default project's key, under another ID and in another file.
    let copy = dir.path().join("copy.pem");
    std::fs::copy(dir.path().join("key-1.pem"), &copy).unwrap();
    let copy = Signer::open(&SignerConfig::File {
        path: copy,
        key_id: 7,
    })
    .unwrap();
    let refused = app.project_signer("third", copy).err();

    assert_eq!(
        refused.as_deref(),
        Some(
            "the default project and the project \"third\" have the same signing key: each \
             project needs its own"
        )
    );
}

#[tokio::test]
async fn two_projects_are_not_given_one_signing_service() {
    let (dir, pool, _) = migrated().await;
    let service = |url: &str| {
        let credential = dir.path().join("credential");
        std::fs::write(&credential, "secret").unwrap();
        std::fs::set_permissions(&credential, std::fs::Permissions::from_mode(0o600)).unwrap();
        let signer = ServiceSigner::new(
            url,
            Credential::read(&credential).unwrap(),
            std::time::Duration::from_secs(1),
            std::time::Duration::ZERO,
        )
        .unwrap();
        Signer::Service(signer)
    };
    let app = App::new(pool, service("https://signer.test/a"))
        .project_signer("lab", service("https://signer.test/b"))
        .unwrap();

    let refused = app.project_signer("third", service("https://signer.test/b/"));

    assert!(refused.is_err());
}

// A caller limited to groups, and reports: IOF-187, IOF-189.

fn reverted(number: u64) -> State {
    State {
        name: "new_ui".to_owned(),
        state: FlagState::Reverted,
        waiting_for_restart: false,
        revert_reason: Some(RevertReason::Failure),
        revert_number: Some(number),
        confirmed_by_condition: false,
    }
}

fn confirmed(name: &str) -> State {
    State {
        name: name.to_owned(),
        state: FlagState::Confirmed,
        waiting_for_restart: false,
        revert_reason: None,
        revert_number: None,
        confirmed_by_condition: false,
    }
}

#[tokio::test]
async fn a_group_of_the_same_name_elsewhere_gives_a_limited_key_no_device() {
    let install = Install::new().await;
    for project in ["default", "lab"] {
        let flag = Some(json!({"name": "new_ui"}));
        install.ok(project, Method::POST, "/v1/flags", flag).await;
        let group = Some(json!({"name": "staging"}));
        install.ok(project, Method::POST, "/v1/groups", group).await;
        install.report(project, "d1", vec![reverted(1)]).await;
    }
    // Only lab's "staging" holds d1.
    let members = Some(json!({"devices": ["d1"]}));
    install
        .ok("lab", Method::PUT, "/v1/groups/staging/devices", members)
        .await;
    let body = Some(json!({
        "name": "field", "kind": "operator", "role": "operator", "groups": ["staging"],
    }));
    let key = install.ok("default", Method::POST, "/v1/keys", body).await;
    let key = key["key"].as_str().unwrap();

    let (_, devices) = install
        .call(key, None, Method::GET, "/v1/devices", None)
        .await;
    let (read, _) = install
        .call(key, None, Method::GET, "/v1/devices/d1", None)
        .await;
    let path = "/v1/flags/new_ui/retries";
    let (_, retried) = install
        .call(key, None, Method::POST, path, Some(json!({})))
        .await;

    assert_eq!(devices, json!({"devices": []}));
    assert_eq!(read, StatusCode::FORBIDDEN);
    assert_eq!(retried, json!({"retried": 0}));
}

#[tokio::test]
async fn nothing_is_limited_to_a_group_only_another_project_has() {
    let install = Install::new().await;
    let group = Some(json!({"name": "staging"}));
    install.ok("lab", Method::POST, "/v1/groups", group).await;
    sqlx::query(
        "INSERT INTO people (issuer, subject, name, access_from, first_sign_in, last_sign_in)
         VALUES ('i', 's', 'Pat', 'iof', 1, 1)",
    )
    .execute(&install.pool)
    .await
    .unwrap();
    let (key, _) = install.key("default", "ci", Some("viewer")).await;

    let limited = json!({"role": "viewer", "groups": ["staging"]});
    let mut made = limited.clone();
    made["name"] = json!("field");
    made["kind"] = json!("operator");
    for (method, path, body) in [
        (Method::POST, "/v1/keys".to_owned(), made),
        (
            Method::PUT,
            format!("/v1/keys/{key}/access"),
            limited.clone(),
        ),
        (Method::PUT, "/v1/people/1/access".to_owned(), limited),
    ] {
        let (status, sentence) = install
            .refusal(&install.root, None, method, &path, Some(body))
            .await;
        assert!(status == 400 || status == 404, "{path}: {status}");
        assert!(sentence.contains("staging"), "{path}: {sentence}");
    }
}

#[tokio::test]
async fn a_devices_reports_change_nothing_of_its_namesake_in_another_project() {
    let install = Install::new().await;
    let mut connectors = Vec::new();
    for project in ["default", "lab"] {
        let flag = Some(json!({"name": "new_ui"}));
        install.ok(project, Method::POST, "/v1/flags", flag).await;
        connectors.push(install.key(project, "lwm2m", None).await.1);
    }
    // The default project's d1 has reverted a flag, which is being retried, has refused
    // its set, and has confirmed another flag.
    install
        .report("default", "d1", vec![reverted(1), confirmed("dark")])
        .await;
    let path = "/v1/flags/new_ui/retries";
    install
        .ok("default", Method::POST, path, Some(json!({})))
        .await;
    // lab's d1 reverted it too, and a retry there is of that one device.
    install.report("lab", "d1", vec![reverted(1)]).await;
    let retried = install.ok("lab", Method::POST, path, Some(json!({}))).await;
    assert_eq!(retried, json!({"retried": 1}));
    install.check_in(&connectors[0], "d1").await.unwrap();
    install.check_in(&connectors[1], "d1").await.unwrap();
    let number: i64 =
        sqlx::query_scalar("SELECT number FROM device_sets WHERE project = 'default'")
            .fetch_one(&install.pool)
            .await
            .unwrap();
    let set = number as u64;
    // Each project numbers its own device's sets, so the two can be the same. Only the
    // project then tells them apart.
    sqlx::query("UPDATE device_sets SET number = $1 WHERE project = 'lab'")
        .bind(number)
        .execute(&install.pool)
        .await
        .unwrap();
    let mut connection = install.pool.acquire().await.unwrap();
    let report = |sequence| Report {
        version: (1, 0),
        device_id: "d1".to_owned(),
        sequence,
        held_set: None,
        full: None,
        states: Vec::new(),
        refusal: None,
        key_ids: None,
        fields: None,
        take: None,
    };
    let refusal = |reason| Some(Refusal { set, reason });
    // The default project's d1 is ahead of lab's, with no report missing.
    for sequence in 2..=5 {
        let mut refused = report(sequence);
        refused.refusal = refusal(RefusalReason::TooLarge);
        reports::apply(&mut connection, "default", "d1", Some(&refused), 2)
            .await
            .unwrap();
    }
    let before = reports::device(&mut connection, "default", "d1")
        .await
        .unwrap()
        .unwrap();
    assert!(!before.full_report_requested);
    // lab's full reports so far dropped no flag of its namesake's.
    let names: Vec<&str> = before.flags.iter().map(|flag| flag.name.as_str()).collect();
    assert_eq!(names, ["dark", "new_ui"]);

    // A changes-only report, older than the default project's last and not than lab's,
    // which skips a number, ends no retry of its namesake and refuses its own set.
    let mut changes = report(3);
    changes.states = vec![confirmed("new_ui")];
    changes.refusal = refusal(RefusalReason::Malformed);
    changes.key_ids = Some(vec![2]);
    let outcome = reports::apply(&mut connection, "lab", "d1", Some(&changes), 3)
        .await
        .unwrap();
    assert_eq!(outcome, Outcome::Recorded);
    // Nor does one that holds the set clear the other's refusal.
    let mut held = report(4);
    held.held_set = Some(set);
    reports::apply(&mut connection, "lab", "d1", Some(&held), 4)
        .await
        .unwrap();
    // Nor does a full report, which replaces the record with fewer flags.
    drop(connection);
    install.report("lab", "d1", Vec::new()).await;

    let mut connection = install.pool.acquire().await.unwrap();
    let after = reports::device(&mut connection, "default", "d1")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(after, before);
}

#[tokio::test]
async fn a_role_the_map_names_in_one_project_is_free_to_delete_in_another() {
    let (dir, pool, root) = migrated().await;
    let app = App::new(pool.clone(), signer(dir.path(), 1)).mapped_roles(vec![(
        Some("lab".to_owned()),
        Role::Custom("rollout".to_owned()),
    )]);
    let install = Install {
        routes: routes(Arc::new(app), false),
        _dir: dir,
        pool,
        root,
    };
    install.project("lab").await;
    for project in ["default", "lab"] {
        let role = Some(json!({"name": "rollout", "permissions": []}));
        install.ok(project, Method::POST, "/v1/roles", role).await;
    }

    install
        .ok("default", Method::DELETE, "/v1/roles/rollout", None)
        .await;
    let (status, sentence) = install
        .refusal(
            &install.root,
            Some("lab"),
            Method::DELETE,
            "/v1/roles/rollout",
            None,
        )
        .await;
    assert_eq!(status, 409, "{sentence}");
}

#[tokio::test]
async fn an_install_admin_key_revoking_itself_is_in_the_install_log() {
    let install = Install::new().await;
    let body = Some(json!({"name": "ops", "kind": "operator", "install_admin": true}));
    let ops = install.ok("default", Method::POST, "/v1/keys", body).await;
    let (id, token) = (ops["id"].as_i64().unwrap(), ops["key"].as_str().unwrap());

    let path = format!("/v1/keys/{id}");
    let (status, _) = install.call(token, None, Method::DELETE, &path, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let log = install
        .ok("default", Method::GET, "/v1/install/change-log", None)
        .await;
    let last = log["entries"].as_array().unwrap().last().unwrap();
    assert_eq!(
        (&last["action"], &last["by"], &last["detail"]),
        (
            &json!("revoke_key"),
            &json!("ops"),
            &json!({"id": id, "name": "ops"})
        )
    );
    let project = install
        .ok("default", Method::GET, "/v1/change-log", None)
        .await;
    assert_eq!(project, json!({"entries": []}));
}

/// A device's report of `new_ui`.
fn says(state: FlagState, revert_reason: Option<RevertReason>) -> Vec<State> {
    vec![State {
        name: "new_ui".to_owned(),
        state,
        waiting_for_restart: false,
        revert_reason,
        revert_number: revert_reason.map(|_| 1),
        confirmed_by_condition: false,
    }]
}

/// The two projects hold the same flag, group and device IDs, and differ in every row the
/// status is counted from (IOF-187, IOF-319).
#[tokio::test]
async fn a_flags_status_counts_only_its_own_projects_devices() {
    const STATUS: &str = "/v1/flags/new_ui/status";
    let install = Install::new().await;
    for (project, name) in [
        ("default", "new_ui"),
        ("lab", "new_ui"),
        ("lab", "lab_only"),
    ] {
        let flag = Some(json!({"name": name}));
        install.ok(project, Method::POST, "/v1/flags", flag).await;
    }

    let failed = says(FlagState::Reverted, Some(RevertReason::Failure));
    for (project, device, states) in [
        ("default", "d1", says(FlagState::Confirmed, None)),
        ("default", "d2", Vec::new()),
        ("default", "d3", Vec::new()),
        ("default", "d4", failed),
        ("lab", "d1", Vec::new()),
        ("lab", "d2", says(FlagState::OnTrial, None)),
        ("lab", "d3", Vec::new()),
        ("lab", "d4", Vec::new()),
    ] {
        install.report(project, device, states).await;
    }
    for (project, members) in [("default", vec!["d1"]), ("lab", vec!["d3", "d4"])] {
        let group = Some(json!({"name": "beta"}));
        install.ok(project, Method::POST, "/v1/groups", group).await;
        let members = Some(json!({"devices": members}));
        let path = "/v1/groups/beta/devices";
        install.ok(project, Method::PUT, path, members).await;
        let path = "/v1/flags/new_ui/settings/groups/beta";
        install.ok(project, Method::PUT, path, on()).await;
    }
    let own = "/v1/flags/new_ui/settings/devices/d2";
    install.ok("default", Method::PUT, own, on()).await;
    install.ok("lab", Method::PUT, ALL, on()).await;

    // On for d1 by its group and d2 by its own setting. d3 has no setting, so anything
    // that leaks in from the other project turns it on, and d4 reverted the flag.
    let here = json!({
        "on_for": 2, "on_trial": 0, "confirmed": 1,
        "reverted": {"devices": 1, "reset": 0, "failure": 1, "lost_contact": 0},
        "not_yet_reported": 1,
        "turning_off": 0
    });
    assert_eq!(install.ok("default", Method::GET, STATUS, None).await, here);
    // On for all four.
    assert_eq!(
        install.ok("lab", Method::GET, STATUS, None).await,
        json!({
            "on_for": 4, "on_trial": 1, "confirmed": 0,
            "reverted": {"devices": 0, "reset": 0, "failure": 0, "lost_contact": 0},
            "not_yet_reported": 3,
            "turning_off": 0
        })
    );

    // A caller limited to the group reaches the members its own project gave it: d1.
    let body = json!({"name": "field", "kind": "operator", "role": "operator", "groups": ["beta"]});
    let created = install
        .ok("default", Method::POST, "/v1/keys", Some(body))
        .await;
    let key = created["key"].as_str().unwrap();
    let (status, answer) = install.call(key, None, Method::GET, STATUS, None).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(
        answer,
        json!({
            "on_for": 1, "on_trial": 0, "confirmed": 1,
            "reverted": {"devices": 0, "reset": 0, "failure": 0, "lost_contact": 0},
            "not_yet_reported": 0,
            "turning_off": 0
        })
    );

    // A limit, disabling a flag and a closing in the other project leave these counts.
    let limits = Some(json!({"firmware": [{"min": "2.0.0"}], "hardware": []}));
    let path = "/v1/flags/new_ui/limits";
    install.ok("lab", Method::PUT, path, limits).await;
    install.ok("lab", Method::PUT, DISABLE, None).await;
    let close = Some(json!({"state": "dropped"}));
    let path = "/v1/flags/new_ui/state";
    install.ok("lab", Method::PUT, path, close).await;
    assert_eq!(
        install.ok("lab", Method::GET, STATUS, None).await["on_for"],
        0
    );
    assert_eq!(install.ok("default", Method::GET, STATUS, None).await, here);

    // One flag is read as its own project's list has it, and another's is not there.
    let listed = install.ok("default", Method::GET, "/v1/flags", None).await;
    let mut shown = install
        .ok("default", Method::GET, "/v1/flags/new_ui", None)
        .await;
    // Only one flag's read says how many devices each of its groups holds, counted in
    // its own project.
    let sizes = shown.as_object_mut().unwrap().remove("group_sizes");
    assert_eq!(sizes, Some(json!({"beta": 1})));
    assert_eq!(shown, listed["flags"][0]);
    for path in ["/v1/flags/lab_only", "/v1/flags/lab_only/status"] {
        let refused = install
            .refusal(&install.root, Some("default"), Method::GET, path, None)
            .await;
        assert_eq!(refused, (404, "no flag is named \"lab_only\"".to_owned()));
    }
}

/// An install with only the default project, whose app `configure` adds to.
async fn install_with(configure: impl FnOnce(App, &std::path::Path) -> App) -> Install {
    let (dir, pool, root) = migrated().await;
    let app = configure(App::new(pool.clone(), signer(dir.path(), 1)), dir.path());
    Install {
        routes: routes(Arc::new(app), false),
        _dir: dir,
        pool,
        root,
    }
}

impl Install {
    /// Renames `from` to `to` as `key`, and returns the status and answer.
    async fn rename(&self, key: &str, from: &str, to: &str) -> (u16, Value) {
        let path = format!("/v1/projects/{from}/name");
        let (status, answer) = self
            .call(key, None, Method::PUT, &path, Some(json!({"name": to})))
            .await;
        (status.as_u16(), answer)
    }

    /// The names of the projects, as an install admin lists them.
    async fn names(&self) -> Vec<String> {
        let listed = self.ok("default", Method::GET, "/v1/projects", None).await;
        listed["projects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|project| project["name"].as_str().unwrap().to_owned())
            .collect()
    }
}

/// A rename moves everything the project holds, in one transaction, so its keys, people's
/// roles, flags and devices go with it, and a device is sent a set signed with the key the
/// configuration gives the new name (IOF-386).
#[tokio::test]
async fn renaming_a_project_moves_everything_it_holds() {
    let install =
        install_with(|app, dir| app.project_signer("prod", signer(dir, 2)).unwrap()).await;
    install.project("demo").await;
    sqlx::query(
        "INSERT INTO people (issuer, subject, name, access_from, first_sign_in, last_sign_in)
         VALUES ('i', 's', 'Pat', 'iof', 1, 1)",
    )
    .execute(&install.pool)
    .await
    .unwrap();
    // The same names in the default project, which the rename leaves alone.
    let mut connectors = Vec::new();
    for project in ["default", "demo"] {
        let flag = Some(json!({"name": "new_ui"}));
        install.ok(project, Method::POST, "/v1/flags", flag).await;
        let group = Some(json!({"name": "staging"}));
        install.ok(project, Method::POST, "/v1/groups", group).await;
        let members = Some(json!({"devices": ["d1"]}));
        install
            .ok(project, Method::PUT, "/v1/groups/staging/devices", members)
            .await;
        install.report(project, "d1", Vec::new()).await;
        let role = Some(json!({"name": "rollout", "permissions": ["flags.set"]}));
        install.ok(project, Method::POST, "/v1/roles", role).await;
        let team = Some(json!({"name": "radio"}));
        install.ok(project, Method::POST, "/v1/teams", team).await;
        let access = Some(json!({"role": "viewer"}));
        install
            .ok(project, Method::PUT, "/v1/people/1/access", access)
            .await;
        install
            .ok(
                project,
                Method::PUT,
                "/v1/flags/new_ui/owners/person/1",
                None,
            )
            .await;
        install.key(project, "ci", Some("operator")).await;
        connectors.push(install.key(project, "lwm2m", None).await.1);
    }
    install.ok("demo", Method::PUT, ALL, on()).await;
    let (_, ci) = install.key("demo", "deploy", Some("operator")).await;
    let default = install.state("default").await;
    let mut before = install.state("demo").await;
    let log_before = before.pop().unwrap();

    let (status, answer) = install.rename(&install.root, "demo", "prod").await;
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["name"], "prod");

    assert_eq!(install.names().await, ["default", "prod"]);
    assert_eq!(install.state("default").await, default);
    let mut after = install.state("prod").await;
    let log_after = after.pop().unwrap();
    assert_eq!(after, before);
    let entries = log_after["entries"].as_array().unwrap();
    let earlier = log_before["entries"].as_array().unwrap();
    assert_eq!(entries[..earlier.len()], earlier[..]);
    let last = entries.last().unwrap();
    assert_eq!(last["action"], "rename_project");
    assert_eq!(last["detail"], json!({"from": "demo", "to": "prod"}));

    // No row anywhere still names the old project.
    for table in [
        "flags",
        "settings",
        "devices",
        "device_sets",
        "api_keys",
        "person_access",
    ] {
        let left: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT count(*) FROM {table} WHERE project = 'demo'"
        )))
        .fetch_one(&install.pool)
        .await
        .unwrap();
        assert_eq!(left, 0, "{table}");
    }

    // The project's keys act in it under its new name, and the old name is not theirs.
    let (status, flags) = install
        .call(&ci, None, Method::GET, "/v1/flags", None)
        .await;
    assert_eq!(status, StatusCode::OK, "{flags}");
    assert_eq!(flags["flags"][0]["name"], "new_ui");
    let (status, sentence) = install
        .refusal(&ci, Some("demo"), Method::GET, "/v1/flags", None)
        .await;
    assert_eq!(
        (status, sentence.as_str()),
        (
            403,
            "this needs access to the project \"demo\", and the key \"deploy\" belongs to the \
             project \"prod\""
        )
    );
    // Its connector checks the device in, which is sent a set signed with prod's key.
    let set = install.check_in(&connectors[1], "d1").await.unwrap();
    assert!(signed_by(&set, 2));
    assert_eq!(
        payload_of(&set),
        install.payload("prod", "d1", &["new_ui"], &[]).await
    );
}

#[tokio::test]
async fn a_renamed_projects_old_name_is_free_and_names_an_empty_project() {
    let install = install_with(|app, _| app).await;
    install.project("demo").await;
    let flag = Some(json!({"name": "new_ui"}));
    install.ok("demo", Method::POST, "/v1/flags", flag).await;
    let (status, answer) = install.rename(&install.root, "demo", "prod").await;
    assert_eq!(status, 200, "{answer}");

    install.project("demo").await;
    let flags = install.ok("demo", Method::GET, "/v1/flags", None).await;
    assert_eq!(flags["flags"], json!([]));
    assert_eq!(install.names().await, ["default", "demo", "prod"]);
}

#[tokio::test]
async fn the_install_log_records_a_rename() {
    let install = install_with(|app, _| app).await;
    install.project("demo").await;
    install.rename(&install.root, "demo", "prod").await;

    let log = install
        .ok("default", Method::GET, "/v1/install/change-log", None)
        .await;
    let last = log["entries"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["action"], "rename_project");
    assert_eq!(last["by"], "root");
    assert_eq!(last["detail"], json!({"from": "demo", "to": "prod"}));
}

/// Each refusal leaves every project as it was.
#[tokio::test]
async fn a_rename_is_refused_to_a_caller_and_names_that_cannot_be() {
    let install = install_with(|app, _| app).await;
    install.project("demo").await;
    install.project("lab").await;
    let (_, admin) = install.key("demo", "boss", Some("admin")).await;

    for (key, from, to, status, says) in [
        (
            admin.as_str(),
            "demo",
            "prod",
            403,
            "this needs an install admin, and the key \"boss\" is not one",
        ),
        (
            install.root.as_str(),
            "demo",
            "no spaces",
            400,
            "\"no spaces\" cannot name a project: use ASCII letters, digits, \"-\" and \"_\"",
        ),
        (
            install.root.as_str(),
            "gone",
            "prod",
            404,
            "there is no project \"gone\"",
        ),
        (
            install.root.as_str(),
            "demo",
            "lab",
            409,
            "a project named \"lab\" already exists",
        ),
        (
            install.root.as_str(),
            "demo",
            "default",
            409,
            "a project named \"default\" already exists",
        ),
    ] {
        let (got, answer) = install.rename(key, from, to).await;
        assert_eq!(
            (got, answer["error"].as_str().unwrap()),
            (status, says),
            "{from} to {to}"
        );
    }
    assert_eq!(install.names().await, ["default", "demo", "lab"]);
}

/// The install records which project is the default, so it is renamed as any other and
/// stays the default: a call, key or check-in that names no project acts in it under its
/// new name, and a new project may take its old name without becoming the default (IOF-191,
/// IOF-386).
#[tokio::test]
async fn the_default_project_is_renamed_and_stays_the_default() {
    let mut install = install_with(|app, _| app).await;
    let flag = Some(json!({"name": "new_ui"}));
    install.ok("default", Method::POST, "/v1/flags", flag).await;
    install.ok("default", Method::PUT, ALL, on()).await;
    install.report("default", "d1", Vec::new()).await;
    let (_, connector) = install.key("default", "lwm2m", None).await;
    let (_, ci) = install.key("default", "ci", Some("operator")).await;

    let (status, answer) = install.rename(&install.root, "default", "main").await;
    assert_eq!(status, 200, "{answer}");
    assert_eq!(
        answer,
        json!({"name": "main", "created_at": 0, "default": true})
    );

    // A call that names no project acts in it under its new name.
    for key in [&install.root, &ci] {
        let (status, flags) = install
            .call(key, None, Method::GET, "/v1/flags", None)
            .await;
        assert_eq!(status, StatusCode::OK, "{flags}");
        assert_eq!(flags["flags"][0]["name"], "new_ui");
    }
    let project = install.ok("main", Method::GET, "/v1/project", None).await;
    assert_eq!(project["signer"], json!({"kind": "file", "key_id": 1}));
    // A key made now with no project named is of it.
    let made = Some(json!({"name": "later", "kind": "operator", "role": "viewer"}));
    let (_, made) = install
        .call(&install.root, None, Method::POST, "/v1/keys", made)
        .await;
    let (_, keys) = install
        .call(&install.root, None, Method::GET, "/v1/keys", None)
        .await;
    let names: Vec<&str> = keys["keys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|key| key["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"later"), "{made} {keys}");
    // Its devices are still sent sets signed with [signer]'s key.
    let set = install.check_in(&connector, "d1").await.unwrap();
    assert!(signed_by(&set, 1));
    assert_eq!(
        payload_of(&set),
        install.payload("main", "d1", &["new_ui"], &[]).await
    );

    // A new project may take the name, and is not the default. Its signer table is
    // configured, and the server restarted, once the name is free.
    let app = App::new(install.pool.clone(), signer(install._dir.path(), 1))
        .project_signer("default", signer(install._dir.path(), 2))
        .unwrap();
    install.routes = routes(Arc::new(app), false);
    install.project("default").await;
    let listed = install.ok("main", Method::GET, "/v1/projects", None).await;
    assert_eq!(
        listed["projects"],
        json!([
            {"name": "default", "created_at": listed["projects"][0]["created_at"]},
            {"name": "main", "created_at": 0, "default": true},
        ])
    );
    let (_, flags) = install
        .call(&install.root, None, Method::GET, "/v1/flags", None)
        .await;
    assert_eq!(flags["flags"][0]["name"], "new_ui");
    let other = install.ok("default", Method::GET, "/v1/flags", None).await;
    assert_eq!(other["flags"], json!([]));
    // It signs with its own [projects.default.signer], not the default project's key.
    let (_, theirs) = install.key("default", "lwm2m", None).await;
    install.report("default", "d1", Vec::new()).await;
    let theirs = install.check_in(&theirs, "d1").await.unwrap();
    assert!(signed_by(&theirs, 2));
}

/// The default project signs with [signer], so a table of the name it would take would give
/// it a second key (IOF-190).
#[tokio::test]
async fn the_default_project_is_not_renamed_to_a_name_with_a_signer_table() {
    let install =
        install_with(|app, dir| app.project_signer("main", signer(dir, 2)).unwrap()).await;

    let (status, answer) = install.rename(&install.root, "default", "main").await;

    assert_eq!(status, 409, "{answer}");
    assert_eq!(
        answer["error"],
        "the server's configuration has [projects.main.signer], and the default project signs \
         with [signer]: remove that table and restart the server first"
    );
    assert_eq!(install.names().await, ["default"]);
}

/// What the server's configuration names can't follow a rename, so the configuration is
/// changed first (IOF-386).
#[tokio::test]
async fn a_rename_is_refused_while_the_configuration_names_the_project() {
    let install = install_with(|app, dir| {
        app.project_signer("signed", signer(dir, 2))
            .unwrap()
            .mapped_roles(vec![(Some("mapped".to_owned()), Role::Viewer)])
    })
    .await;
    install.project("signed").await;
    install.project("mapped").await;

    let (status, answer) = install.rename(&install.root, "signed", "prod").await;
    assert_eq!(status, 409, "{answer}");
    assert_eq!(
        answer["error"],
        "the server's configuration names the project \"signed\" in [projects.signed.signer]: \
         name \"prod\" there and restart the server first"
    );
    let (status, answer) = install.rename(&install.root, "mapped", "prod").await;
    assert_eq!(status, 409, "{answer}");
    assert_eq!(
        answer["error"],
        "the server's configuration names the project \"mapped\" in an [[oidc.map]] entry: \
         name \"prod\" there and restart the server first"
    );
    assert_eq!(install.names().await, ["default", "mapped", "signed"]);
}

/// A plugin's grant names the project under its new name, at the same place, and nothing
/// else of the plugin changes, so it is not started again (IOF-386).
#[tokio::test]
async fn a_rename_names_the_new_name_in_a_plugins_grant() {
    let install = install_with(|app, _| app).await;
    install.project("demo").await;
    install.project("lab").await;
    sqlx::query(
        "INSERT INTO plugins (name, component, sha256, description, memory_bytes,
                              call_timeout_ms, grants, installed_at)
         VALUES ('lookup', $1, '', '{}', 1, 1, $2, 1)",
    )
    .bind(vec![0u8])
    .bind(json!({"projects": ["demo", "lab"], "storage_bytes": 9}).to_string())
    .execute(&install.pool)
    .await
    .unwrap();

    let (status, answer) = install.rename(&install.root, "demo", "prod").await;
    assert_eq!(status, 200, "{answer}");

    let (grants, generation): (String, i64) =
        sqlx::query_as("SELECT grants, generation FROM plugins WHERE name = 'lookup'")
            .fetch_one(&install.pool)
            .await
            .unwrap();
    let grants: Value = serde_json::from_str(&grants).unwrap();
    assert_eq!(grants["projects"], json!(["prod", "lab"]));
    assert_eq!(grants["storage_bytes"], 9);
    assert_eq!(generation, 0);
}
