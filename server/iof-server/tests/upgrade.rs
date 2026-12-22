//! Upgrading a data file from before projects moves everything in it into the default
//! project (IOF-192). See "Upgrading" in `design/projects.md`.

use iof_server_test_support::database as test_database;
use std::path::Path;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use iof_server::database::Pool;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::AnyConnection;
use tower::ServiceExt;

use iof_server::config::Mapping;
use iof_server::keys::{self, Kind};
use iof_server::oidc::Identity;
use iof_server::roles::Role;
use iof_server::{api, database, people, teams};

/// A data file as the release before projects left it: the first five migrations, which
/// are never edited, and then what an install with one product holds.
async fn earlier(dir: &Path) -> std::path::PathBuf {
    let path = dir.join("iof.db");
    let released = dir.join("released");
    std::fs::create_dir(&released).unwrap();
    for name in [
        "0001_schema.sql",
        "0002_api_key_names.sql",
        "0003_roles.sql",
        "0004_people.sql",
        "0005_permissions.sql",
    ] {
        let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
        std::fs::copy(from.join(name), released.join(name)).unwrap();
    }
    let mut connection = database::open(&path).await.unwrap();
    sqlx::migrate::Migrator::new(released.as_path())
        .await
        .unwrap()
        .run(&mut connection)
        .await
        .unwrap();
    sqlx::raw_sql(
        "INSERT INTO flags (name, description, created_at) VALUES ('new_ui', 'The UI', 1);
         INSERT INTO flag_limits (flag, kind, value) VALUES ('new_ui', 'hardware', 'A');
         INSERT INTO settings VALUES ('new_ui', 'all', '', 'on');
         INSERT INTO kills VALUES ('new_ui', 'boss', 2);
         INSERT INTO groups VALUES ('lab', 1);
         INSERT INTO group_devices VALUES ('lab', 'd1');
         INSERT INTO devices (id, first_check_in, last_check_in) VALUES ('d1', 1, 2);
         INSERT INTO device_flags (device_id, flag, state, revert_reason, revert_number)
             VALUES ('d1', 'new_ui', 'reverted', 'reset', 3);
         INSERT INTO retries VALUES ('d1', 'new_ui', 3, 'boss', 4);
         INSERT INTO device_sets VALUES ('d1', 7, x'00', x'0102', 1, NULL);
         INSERT INTO roles VALUES ('rollout', '[\"flags.set\",\"settings.manage\"]', 1);
         INSERT INTO teams (name, created_at) VALUES ('radio', 1), ('gone', 1);
         DELETE FROM teams WHERE name = 'gone';
         INSERT INTO flag_owners VALUES ('new_ui', 'team', 1);
         INSERT INTO people
             (issuer, subject, name, role, access_from, first_sign_in, last_sign_in)
             VALUES ('i', 'a', 'Ada', 'admin', 'iof', 1, 1),
                    ('i', 'v', 'Vic', 'viewer', 'iof', 1, 1),
                    ('i', 'p', 'Pia', 'admin', 'provider', 1, 1);
         INSERT INTO team_members VALUES (1, 'person', 2, 1, 0);
         INSERT INTO change_log (at, key_name, action, detail, by_kind, by_id)
             VALUES (1, 'boss', 'create_flag', '{\"name\":\"new_ui\"}', 'key', 1),
                    (2, 'boss', 'import', '{\"flags\":[\"new_ui\"],\"changes\":[]}', 'key', 1);",
    )
    .execute(&mut connection)
    .await
    .unwrap();
    for (name, role, groups) in [
        ("boss", Some("admin"), None),
        ("lab-boss", Some("admin"), Some("[\"lab\"]")),
        ("lwm2m", None, None),
    ] {
        let kind = if role.is_some() {
            "operator"
        } else {
            "connector"
        };
        key(&mut connection, name, kind, role, groups).await;
    }
    sqlx::query("INSERT INTO sessions VALUES ($1, 2, 100)")
        .bind(Sha256::digest(b"vics-session").to_vec())
        .execute(&mut connection)
        .await
        .unwrap();
    path
}

async fn key(
    connection: &mut AnyConnection,
    name: &str,
    kind: &str,
    role: Option<&str>,
    groups: Option<&str>,
) {
    sqlx::query(
        "INSERT INTO api_keys (name, kind, fingerprint, created_by, created_at, role, groups)
         VALUES ($1, $2, $3, 'test', 1, $4, $5)",
    )
    .bind(name)
    .bind(kind)
    .bind(Sha256::digest(format!("token-of-{name}").as_bytes()).to_vec())
    .bind(role)
    .bind(groups)
    .execute(connection)
    .await
    .unwrap();
}

async fn get(pool: &Pool, path: &str) -> Value {
    let router = api::router(pool.clone(), false, Arc::new(|| 5), Vec::new());
    let request = Request::get(path)
        .header("authorization", "Bearer token-of-boss")
        .body(Body::empty())
        .unwrap();
    let response = router.oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK, "{path}");
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn an_earlier_data_file_upgrades_into_the_default_project() {
    let dir = tempfile::tempdir().unwrap();
    let path = earlier(dir.path()).await;

    database::migrate(&path).await.unwrap();

    let pool = database::pool(&path).await.unwrap();
    let broken: Vec<(String,)> = sqlx::query_as("SELECT \"table\" FROM pragma_foreign_key_check")
        .fetch_all(pool.raw())
        .await
        .unwrap();
    assert_eq!(broken, []);
    let flags = get(&pool, "/v1/flags").await;
    assert_eq!(
        flags["flags"][0],
        json!({
            "name": "new_ui", "description": "The UI", "created_at": 1,
            "disabled": {"by": "boss", "at": 2},
            "frozen": null,
            "limits": {"firmware": [], "hardware": ["A"]},
            "settings": {"all_devices": "on", "groups": {}, "devices": {}},
            "owners": [{"kind": "team", "id": 1, "name": "radio"}],
            "owned": false,
            "state": "active", "state_since": 1,
            "last_change": {
                "id": 2, "at": 2, "by": "boss", "by_kind": "key", "by_id": 1,
                "action": "import", "detail": {"flags": ["new_ui"]},
            },
        })
    );
    let groups = get(&pool, "/v1/groups").await;
    assert_eq!(groups["groups"][0]["devices"], json!(["d1"]));
    let device = get(&pool, "/v1/devices/d1").await;
    assert_eq!(device["flags"][0]["revert_number"], 3);
    assert_eq!(device["flags"][0]["retry"], 3);
    let team = get(&pool, "/v1/teams").await;
    assert_eq!(
        team["teams"][0]["members"][0],
        json!({"kind": "person", "id": 2, "name": "Vic", "by_hand": true, "from_provider": false})
    );
    let log = get(&pool, "/v1/change-log").await;
    assert_eq!(log["entries"][0]["action"], "create_flag");
    assert_eq!(
        get(&pool, "/v1/projects").await,
        json!({"projects": [{"name": "default", "created_at": 0, "default": true}]})
    );

    let mut connection = test_database::connection(&pool).await;
    // The set a device holds is kept, so nothing is signed again.
    let set: (String, i64, Vec<u8>) =
        sqlx::query_as("SELECT project, number, bytes FROM device_sets")
            .fetch_one(&mut *connection)
            .await
            .unwrap();
    assert_eq!(set, ("default".to_owned(), 7, vec![1, 2]));
    // A deleted team's ID is still not given again.
    let next = teams::create(&mut connection, "default", "new", None, 5)
        .await
        .unwrap();
    assert_eq!(next, 3);
    // The admin key with no limits manages the server; the one limited to groups becomes a
    // viewer, and the connector key has no role.
    for (name, kind, role, system_admin) in [
        ("boss", Kind::Operator, Some(Role::ProjectAdmin), true),
        ("lab-boss", Kind::Operator, Some(Role::Viewer), false),
        ("lwm2m", Kind::Connector, None, false),
    ] {
        let caller = keys::authenticate(&mut connection, &format!("token-of-{name}"), kind)
            .await
            .unwrap();
        assert_eq!(
            (caller.project.as_str(), caller.role, caller.system_admin),
            ("default", role, system_admin),
            "{name}"
        );
    }
    // So does an admin an admin made, and not one the identity provider's groups made.
    let listed = people::list(&mut connection, "default").await.unwrap();
    let access: Vec<(&str, Option<Role>, bool, &str)> = listed
        .iter()
        .map(|person| {
            (
                person.name.as_str(),
                person.role,
                person.system_admin,
                person.access_from,
            )
        })
        .collect();
    assert_eq!(
        access,
        [
            ("Ada", Some(Role::ProjectAdmin), true, "iof"),
            ("Vic", Some(Role::Viewer), false, "iof"),
            ("Pia", Some(Role::ProjectAdmin), false, "provider"),
        ]
    );
    // A session carries on.
    let vic = people::session(&mut connection, "vics-session", 5)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (vic.name.as_str(), vic.role, vic.project.as_str()),
        ("Vic", Some(Role::Viewer), "default")
    );
    // A role an admin set before the upgrade is the default project's alone: the identity
    // provider's map gives Vic one in a project made since.
    iof_server::projects::create(&mut connection, "lab", 5)
        .await
        .unwrap();
    let map = ["default", "lab"].map(|project| Mapping {
        provider_group: "staff".to_owned(),
        role: Role::Editor,
        project: Some(project.to_owned()),
    });
    let identity = Identity {
        subject: "v".to_owned(),
        name: "Vic".to_owned(),
        groups: vec!["staff".to_owned()],
    };
    drop(connection);
    people::sign_in(&pool, "i", &identity, &map, 6, i64::MAX)
        .await
        .unwrap();
    let mut connection = test_database::connection(&pool).await;
    for (project, role) in [("default", Role::Viewer), ("lab", Role::Editor)] {
        let vic = people::session_in(&mut connection, "vics-session", project, 7)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(vic.role, Some(role), "{project}");
    }
    // A live key's name is still taken, and the same name is free in another project.
    let again = keys::create(
        &mut connection,
        "lab-boss",
        Kind::Operator,
        Some(Role::Viewer),
        "test",
        5,
    )
    .await;
    assert_eq!(again, Err(keys::Error::NameInUse("lab-boss".to_owned())));
}
