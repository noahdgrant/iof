//! Operator and connector keys: created and shown once, stored as fingerprints, checked
//! on each request and revoked (IOF-40, IOF-41, IOF-73, IOF-120).

use iof_server_test_support::database as test_database;

use sqlx::AnyConnection;

use iof_server::database;
use iof_server::keys::{self, Caller, Error, Holder, Kind};
use iof_server::roles::{Access, Role};

/// An admin for every device.
const ADMIN: Access = Access {
    role: Role::Admin,
    groups: None,
    own_flags: false,
};

/// An `api_keys` row: name, kind, fingerprint, created by, created at, revoked at.
type KeyRow = (String, String, Vec<u8>, String, i64, Option<i64>);

async fn migrated() -> (tempfile::TempDir, AnyConnection) {
    let dir = tempfile::tempdir().unwrap();
    let path = test_database::database(dir.path());
    database::migrate(&path).await.unwrap();
    let connection = database::open(&path).await.unwrap();
    (dir, connection)
}

#[tokio::test]
async fn a_key_names_its_kind_and_authenticates_its_holder() {
    let (_dir, mut connection) = migrated().await;

    let (id, token) = keys::create(
        &mut connection,
        "alice",
        Kind::Operator,
        Some(&ADMIN),
        "root",
        1000,
    )
    .await
    .unwrap();

    assert!(token.starts_with("iof_operator_"), "{token}");
    assert_eq!(token.len(), "iof_operator_".len() + 64);
    assert_eq!(
        keys::authenticate(&mut connection, &token, Kind::Operator).await,
        Ok(Caller {
            id,
            name: "alice".to_string(),
            kind: Kind::Operator,
            role: Some(Role::Admin),
            permissions: Role::Admin.built_in_permissions(),
            groups: None,
            own_flags: false,
            holder: Holder::Key,
            project: "default".to_string(),
            install_admin: false,
        })
    );
}

// Roles and groups: IOF-68, IOF-161.

#[tokio::test]
async fn a_key_limited_to_groups_holds_them_sorted_once_each() {
    let (_dir, mut connection) = migrated().await;
    sqlx::raw_sql("INSERT INTO groups (name, created_at) VALUES ('lab', 1), ('beta', 1)")
        .execute(&mut connection)
        .await
        .unwrap();
    let access = Access::limited(Role::Viewer, &["lab", "beta", "lab"]);

    let (id, token) = keys::create(
        &mut connection,
        "bob",
        Kind::Operator,
        Some(&access),
        "alice",
        1,
    )
    .await
    .unwrap();

    assert_eq!(
        keys::authenticate(&mut connection, &token, Kind::Operator).await,
        Ok(Caller {
            id,
            name: "bob".to_string(),
            kind: Kind::Operator,
            role: Some(Role::Viewer),
            permissions: Role::Viewer.built_in_permissions(),
            groups: Some(vec!["beta".to_string(), "lab".to_string()]),
            own_flags: false,
            holder: Holder::Key,
            project: "default".to_string(),
            install_admin: false,
        })
    );
}

#[tokio::test]
async fn a_key_with_access_that_does_not_fit_its_kind_is_refused() {
    let (_dir, mut connection) = migrated().await;
    sqlx::raw_sql("INSERT INTO groups (name, created_at) VALUES ('lab', 1)")
        .execute(&mut connection)
        .await
        .unwrap();
    let cases: [(Kind, Option<Access>, Error); 4] = [
        (Kind::Operator, None, Error::RoleNeeded),
        (
            Kind::Connector,
            Some(Access::unlimited(Role::Viewer)),
            Error::ConnectorAccess,
        ),
        (
            Kind::Operator,
            Some(Access::limited(Role::Operator, &[])),
            Error::NoGroups,
        ),
        (
            Kind::Operator,
            Some(Access::limited(Role::Operator, &["lab", "beta"])),
            Error::UnknownGroup("beta".to_string()),
        ),
    ];

    for (kind, access, expected) in cases {
        assert_eq!(
            keys::create(&mut connection, "k", kind, access.as_ref(), "alice", 1).await,
            Err(expected)
        );
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM api_keys")
        .fetch_one(&mut connection)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn an_admin_changes_an_operator_keys_access_but_not_a_connectors() {
    let (_dir, mut connection) = migrated().await;
    sqlx::raw_sql("INSERT INTO groups (name, created_at) VALUES ('lab', 1)")
        .execute(&mut connection)
        .await
        .unwrap();
    let (bob, token) = keys::create(
        &mut connection,
        "bob",
        Kind::Operator,
        Some(&ADMIN),
        "alice",
        1,
    )
    .await
    .unwrap();
    let (gateway, _) = keys::create(
        &mut connection,
        "gateway",
        Kind::Connector,
        None,
        "alice",
        1,
    )
    .await
    .unwrap();

    keys::set_access(
        &mut connection,
        bob,
        &Access::limited(Role::Operator, &["lab"]),
    )
    .await
    .unwrap();
    let caller = keys::authenticate(&mut connection, &token, Kind::Operator)
        .await
        .unwrap();

    assert_eq!(caller.role, Some(Role::Operator));
    assert_eq!(caller.groups, Some(vec!["lab".to_string()]));
    assert_eq!(
        keys::set_access(&mut connection, gateway, &ADMIN).await,
        Err(Error::ConnectorAccess)
    );
    assert_eq!(
        keys::set_access(&mut connection, 99, &ADMIN).await,
        Err(Error::NotFound(99))
    );
}

#[tokio::test]
async fn a_key_made_before_roles_has_none() {
    let (_dir, mut connection) = migrated().await;
    let (_, token) = keys::create(
        &mut connection,
        "old",
        Kind::Operator,
        Some(&ADMIN),
        "root",
        1,
    )
    .await
    .unwrap();
    sqlx::raw_sql("UPDATE api_keys SET role = NULL")
        .execute(&mut connection)
        .await
        .unwrap();

    let caller = keys::authenticate(&mut connection, &token, Kind::Operator)
        .await
        .unwrap();

    assert_eq!((caller.role, caller.groups), (None, None));
}

#[tokio::test]
async fn a_connector_key_has_its_own_prefix() {
    let (_dir, mut connection) = migrated().await;

    let (_, token) = keys::create(&mut connection, "leshan", Kind::Connector, None, "alice", 1)
        .await
        .unwrap();

    assert!(token.starts_with("iof_connector_"), "{token}");
    assert_eq!(
        keys::authenticate(&mut connection, &token, Kind::Connector)
            .await
            .map(|caller| caller.name),
        Ok("leshan".to_string())
    );
}

#[tokio::test]
async fn only_a_fingerprint_of_the_key_is_stored() {
    let dir = tempfile::tempdir().unwrap();
    let path = test_database::database(dir.path());
    database::migrate(&path).await.unwrap();
    let mut connection = database::open(&path).await.unwrap();

    let (_, token) = keys::create(
        &mut connection,
        "alice",
        Kind::Operator,
        Some(&ADMIN),
        "root",
        1,
    )
    .await
    .unwrap();
    let rows: Vec<KeyRow> = sqlx::query_as(
        "SELECT name, kind, fingerprint, created_by, created_at, revoked_at FROM api_keys",
    )
    .fetch_all(&mut connection)
    .await
    .unwrap();

    assert_eq!(rows.len(), 1);
    let (name, kind, fingerprint, created_by, created_at, revoked_at) = &rows[0];
    assert_eq!(
        (
            name.as_str(),
            kind.as_str(),
            created_by.as_str(),
            *created_at,
            *revoked_at
        ),
        ("alice", "operator", "root", 1, None)
    );
    assert_eq!(fingerprint.len(), 32);
    let secret = token.trim_start_matches("iof_operator_");
    for file in std::fs::read_dir(dir.path()).unwrap() {
        let bytes = std::fs::read(file.unwrap().path()).unwrap();
        assert!(
            !bytes.windows(secret.len()).any(|w| w == secret.as_bytes()),
            "the key is in the database files"
        );
    }
    // Only now, since closing it writes the write-ahead log into the database and removes it.
    drop(connection);
}

#[tokio::test]
async fn a_missing_or_wrong_key_is_refused() {
    let (_dir, mut connection) = migrated().await;
    let (_, token) = keys::create(
        &mut connection,
        "alice",
        Kind::Operator,
        Some(&ADMIN),
        "root",
        1,
    )
    .await
    .unwrap();
    let mut wrong = token.clone();
    wrong.pop();
    wrong.push(if token.ends_with('0') { '1' } else { '0' });

    for presented in ["", "iof_operator_", wrong.as_str()] {
        assert_eq!(
            keys::authenticate(&mut connection, presented, Kind::Operator).await,
            Err(Error::Refused),
            "{presented:?}"
        );
    }
}

#[tokio::test]
async fn a_revoked_key_is_refused() {
    let (_dir, mut connection) = migrated().await;
    let (id, token) = keys::create(
        &mut connection,
        "alice",
        Kind::Operator,
        Some(&ADMIN),
        "root",
        1,
    )
    .await
    .unwrap();

    keys::revoke(&mut connection, id, 2000).await.unwrap();

    assert_eq!(
        keys::authenticate(&mut connection, &token, Kind::Operator).await,
        Err(Error::Refused)
    );
}

#[tokio::test]
async fn revoking_again_keeps_the_first_revocation_time() {
    let (_dir, mut connection) = migrated().await;
    let (id, _) = keys::create(
        &mut connection,
        "alice",
        Kind::Operator,
        Some(&ADMIN),
        "root",
        1,
    )
    .await
    .unwrap();

    keys::revoke(&mut connection, id, 2000).await.unwrap();
    keys::revoke(&mut connection, id, 3000).await.unwrap();

    let revoked_at: Option<i64> = sqlx::query_scalar("SELECT revoked_at FROM api_keys")
        .fetch_one(&mut connection)
        .await
        .unwrap();
    assert_eq!(revoked_at, Some(2000));
}

#[tokio::test]
async fn revoking_a_key_that_does_not_exist_says_so() {
    let (_dir, mut connection) = migrated().await;

    assert_eq!(
        keys::revoke(&mut connection, 42, 1).await,
        Err(Error::NotFound(42))
    );
}

#[tokio::test]
async fn revoking_one_key_leaves_the_others_working() {
    let (_dir, mut connection) = migrated().await;
    let (alice, _) = keys::create(
        &mut connection,
        "alice",
        Kind::Operator,
        Some(&ADMIN),
        "root",
        1,
    )
    .await
    .unwrap();
    let (_, bob) = keys::create(
        &mut connection,
        "bob",
        Kind::Operator,
        Some(&ADMIN),
        "alice",
        1,
    )
    .await
    .unwrap();

    keys::revoke(&mut connection, alice, 2).await.unwrap();

    assert_eq!(
        keys::authenticate(&mut connection, &bob, Kind::Operator)
            .await
            .map(|caller| caller.name),
        Ok("bob".to_string())
    );
}

#[tokio::test]
async fn a_connector_key_is_refused_where_an_operator_key_is_needed() {
    let (_dir, mut connection) = migrated().await;
    let (_, token) = keys::create(&mut connection, "leshan", Kind::Connector, None, "alice", 1)
        .await
        .unwrap();

    assert_eq!(
        keys::authenticate(&mut connection, &token, Kind::Operator).await,
        Err(Error::WrongKind)
    );
}

#[tokio::test]
async fn an_operator_key_is_refused_where_a_connector_key_is_needed() {
    let (_dir, mut connection) = migrated().await;
    let (_, token) = keys::create(
        &mut connection,
        "alice",
        Kind::Operator,
        Some(&ADMIN),
        "root",
        1,
    )
    .await
    .unwrap();

    assert_eq!(
        keys::authenticate(&mut connection, &token, Kind::Connector).await,
        Err(Error::WrongKind)
    );
}

#[tokio::test]
async fn two_operators_are_told_apart_by_their_keys() {
    let (_dir, mut connection) = migrated().await;
    let (_, alice) = keys::create(
        &mut connection,
        "alice",
        Kind::Operator,
        Some(&ADMIN),
        "root",
        1,
    )
    .await
    .unwrap();
    let (_, bob) = keys::create(
        &mut connection,
        "bob",
        Kind::Operator,
        Some(&ADMIN),
        "alice",
        1,
    )
    .await
    .unwrap();

    let mut names = Vec::new();
    for token in [&alice, &bob] {
        let caller = keys::authenticate(&mut connection, token, Kind::Operator)
            .await
            .unwrap();
        names.push(caller.name);
    }
    assert_eq!(names, ["alice", "bob"]);
}

#[tokio::test]
async fn two_live_keys_cannot_share_a_name() {
    let (_dir, mut connection) = migrated().await;
    keys::create(
        &mut connection,
        "alice",
        Kind::Operator,
        Some(&ADMIN),
        "root",
        1,
    )
    .await
    .unwrap();

    for (kind, access) in [(Kind::Operator, Some(&ADMIN)), (Kind::Connector, None)] {
        assert_eq!(
            keys::create(&mut connection, "alice", kind, access, "root", 2).await,
            Err(Error::NameInUse("alice".to_string()))
        );
    }
}

#[tokio::test]
async fn the_name_of_a_revoked_key_can_be_used_again() {
    let (_dir, mut connection) = migrated().await;
    let (old, _) = keys::create(
        &mut connection,
        "alice",
        Kind::Operator,
        Some(&ADMIN),
        "root",
        1,
    )
    .await
    .unwrap();
    keys::revoke(&mut connection, old, 2).await.unwrap();

    let (_, token) = keys::create(
        &mut connection,
        "alice",
        Kind::Operator,
        Some(&ADMIN),
        "root",
        3,
    )
    .await
    .unwrap();

    assert_eq!(
        keys::authenticate(&mut connection, &token, Kind::Operator)
            .await
            .map(|caller| caller.name),
        Ok("alice".to_string())
    );
}

#[tokio::test]
async fn a_key_needs_a_name() {
    let (_dir, mut connection) = migrated().await;

    for name in ["", "  "] {
        assert_eq!(
            keys::create(
                &mut connection,
                name,
                Kind::Operator,
                Some(&ADMIN),
                "root",
                1
            )
            .await,
            Err(Error::EmptyName),
            "{name:?}"
        );
    }
}

#[tokio::test]
async fn two_keys_are_never_the_same() {
    let (_dir, mut connection) = migrated().await;
    let (_, first) = keys::create(
        &mut connection,
        "a",
        Kind::Operator,
        Some(&ADMIN),
        "root",
        1,
    )
    .await
    .unwrap();
    let (_, second) = keys::create(
        &mut connection,
        "b",
        Kind::Operator,
        Some(&ADMIN),
        "root",
        1,
    )
    .await
    .unwrap();

    assert_ne!(first, second);
}

#[tokio::test]
async fn init_makes_an_admin_again_when_the_only_one_is_limited_to_its_flags() {
    let (_dir, mut connection) = migrated().await;
    let limited = Access {
        own_flags: true,
        ..Access::unlimited(Role::Admin)
    };
    keys::create(
        &mut connection,
        "lead",
        Kind::Operator,
        Some(&limited),
        "test",
        1,
    )
    .await
    .unwrap();

    let first = keys::create_first_admin(&mut connection, "admin", 2).await;
    let second = keys::create_first_admin(&mut connection, "again", 3).await;

    assert!(first.is_ok(), "{first:?}");
    assert!(second.is_err());
}
