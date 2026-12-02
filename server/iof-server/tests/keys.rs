//! Operator and connector keys: created and shown once, stored as fingerprints, checked
//! on each request and revoked (IOF-40, IOF-41, IOF-73, IOF-120).

use sqlx::SqliteConnection;

use iof_server::database;
use iof_server::keys::{self, Caller, Error, Kind};

/// An `api_keys` row: name, kind, fingerprint, created by, created at, revoked at.
type KeyRow = (String, String, Vec<u8>, String, i64, Option<i64>);

async fn migrated() -> (tempfile::TempDir, SqliteConnection) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("iof.db");
    database::migrate(&path).await.unwrap();
    let connection = database::open(&path).await.unwrap();
    (dir, connection)
}

#[tokio::test]
async fn a_key_names_its_kind_and_authenticates_its_holder() {
    let (_dir, mut connection) = migrated().await;

    let (id, token) = keys::create(&mut connection, "alice", Kind::Operator, "root", 1000)
        .await
        .unwrap();

    assert!(token.starts_with("iof_operator_"), "{token}");
    assert_eq!(token.len(), "iof_operator_".len() + 64);
    assert_eq!(
        keys::authenticate(&mut connection, &token, Kind::Operator).await,
        Ok(Caller {
            id,
            name: "alice".to_string(),
            kind: Kind::Operator
        })
    );
}

#[tokio::test]
async fn a_connector_key_has_its_own_prefix() {
    let (_dir, mut connection) = migrated().await;

    let (_, token) = keys::create(&mut connection, "leshan", Kind::Connector, "alice", 1)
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
    let path = dir.path().join("iof.db");
    database::migrate(&path).await.unwrap();
    let mut connection = database::open(&path).await.unwrap();

    let (_, token) = keys::create(&mut connection, "alice", Kind::Operator, "root", 1)
        .await
        .unwrap();
    let rows: Vec<KeyRow> = sqlx::query_as(
        "SELECT name, kind, fingerprint, created_by, created_at, revoked_at FROM api_keys",
    )
    .fetch_all(&mut connection)
    .await
    .unwrap();
    drop(connection);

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
}

#[tokio::test]
async fn a_missing_or_wrong_key_is_refused() {
    let (_dir, mut connection) = migrated().await;
    let (_, token) = keys::create(&mut connection, "alice", Kind::Operator, "root", 1)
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
    let (id, token) = keys::create(&mut connection, "alice", Kind::Operator, "root", 1)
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
    let (id, _) = keys::create(&mut connection, "alice", Kind::Operator, "root", 1)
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
    let (alice, _) = keys::create(&mut connection, "alice", Kind::Operator, "root", 1)
        .await
        .unwrap();
    let (_, bob) = keys::create(&mut connection, "bob", Kind::Operator, "alice", 1)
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
    let (_, token) = keys::create(&mut connection, "leshan", Kind::Connector, "alice", 1)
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
    let (_, token) = keys::create(&mut connection, "alice", Kind::Operator, "root", 1)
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
    let (_, alice) = keys::create(&mut connection, "alice", Kind::Operator, "root", 1)
        .await
        .unwrap();
    let (_, bob) = keys::create(&mut connection, "bob", Kind::Operator, "alice", 1)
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
    keys::create(&mut connection, "alice", Kind::Operator, "root", 1)
        .await
        .unwrap();

    for kind in [Kind::Operator, Kind::Connector] {
        assert_eq!(
            keys::create(&mut connection, "alice", kind, "root", 2).await,
            Err(Error::NameInUse("alice".to_string()))
        );
    }
}

#[tokio::test]
async fn the_name_of_a_revoked_key_can_be_used_again() {
    let (_dir, mut connection) = migrated().await;
    let (old, _) = keys::create(&mut connection, "alice", Kind::Operator, "root", 1)
        .await
        .unwrap();
    keys::revoke(&mut connection, old, 2).await.unwrap();

    let (_, token) = keys::create(&mut connection, "alice", Kind::Operator, "root", 3)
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
            keys::create(&mut connection, name, Kind::Operator, "root", 1).await,
            Err(Error::EmptyName),
            "{name:?}"
        );
    }
}

#[tokio::test]
async fn two_keys_are_never_the_same() {
    let (_dir, mut connection) = migrated().await;
    let (_, first) = keys::create(&mut connection, "a", Kind::Operator, "root", 1)
        .await
        .unwrap();
    let (_, second) = keys::create(&mut connection, "b", Kind::Operator, "root", 1)
        .await
        .unwrap();

    assert_ne!(first, second);
}
