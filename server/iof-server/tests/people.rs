//! People who sign in to the web UI: where their role comes from (IOF-164),
//! and their sessions. See "Sign-in" in design/ui.md.

use iof_server_test_support::database as test_database;

use sqlx::AnyConnection;

use iof_server::config::Mapping;
use iof_server::database::{self, Pool};
use iof_server::keys::{Caller, Holder, Kind};
use iof_server::oidc::Identity;
use iof_server::people;
use iof_server::roles::Role;
use iof_server::teams::{self, Party};

const ISSUER: &str = "https://id.example";

/// A migrated database: a connection of the test's own, for what it starts from and
/// checks, and the server's pool, which the functions of a sign-in take their turns on.
async fn migrated() -> (tempfile::TempDir, AnyConnection, Pool) {
    let dir = tempfile::tempdir().unwrap();
    let path = test_database::database(dir.path());
    database::migrate(&path).await.unwrap();
    let connection = database::open(&path).await.unwrap();
    let pool = database::pool(&path).await.unwrap();
    (dir, connection, pool)
}

fn ann(groups: &[&str]) -> Identity {
    Identity {
        subject: "ann".to_owned(),
        name: "Ann".to_owned(),
        groups: groups.iter().map(|group| (*group).to_owned()).collect(),
    }
}

fn map() -> Vec<Mapping> {
    vec![
        Mapping {
            provider_group: "iof-admins".to_owned(),
            role: Role::ProjectAdmin,
            project: None,
        },
        Mapping {
            provider_group: "lab-team".to_owned(),
            role: Role::Editor,
            project: None,
        },
    ]
}

/// The person's role and where it comes from.
async fn access(connection: &mut AnyConnection) -> (Option<Role>, &'static str) {
    let listed = people::list(connection, "default").await.unwrap();
    assert_eq!(listed.len(), 1);
    (listed[0].role, listed[0].access_from)
}

#[tokio::test]
async fn with_a_map_the_first_matching_entry_gives_the_access_at_each_sign_in() {
    let (_dir, mut connection, pool) = migrated().await;

    people::sign_in(
        &pool,
        ISSUER,
        &ann(&["lab-team", "iof-admins"]),
        &map(),
        1,
        i64::MAX,
    )
    .await
    .unwrap();
    let first = access(&mut connection).await;
    people::sign_in(&pool, ISSUER, &ann(&["lab-team"]), &map(), 2, i64::MAX)
        .await
        .unwrap();
    let second = access(&mut connection).await;
    people::sign_in(&pool, ISSUER, &ann(&["sales"]), &map(), 3, i64::MAX)
        .await
        .unwrap();
    let unmatched = access(&mut connection).await;

    assert_eq!(first, (Some(Role::ProjectAdmin), "provider"));
    assert_eq!(second, (Some(Role::Editor), "provider"));
    assert_eq!(unmatched, (None, "provider"));
}

#[tokio::test]
async fn without_a_map_a_new_person_has_no_role_until_a_project_admin_gives_one() {
    let (_dir, mut connection, pool) = migrated().await;
    let id = people::sign_in(&pool, ISSUER, &ann(&["iof-admins"]), &[], 1, i64::MAX)
        .await
        .unwrap()
        .person;
    let before = access(&mut connection).await;

    people::set_access(&mut connection, "default", id, Role::Viewer)
        .await
        .unwrap();
    people::sign_in(&pool, ISSUER, &ann(&["iof-admins"]), &map(), 2, i64::MAX)
        .await
        .unwrap();

    assert_eq!(before, (None, "iof"));
    assert_eq!(access(&mut connection).await, (Some(Role::Viewer), "iof"));
}

#[tokio::test]
async fn a_sign_in_keeps_the_person_and_updates_their_name_and_time() {
    let (_dir, mut connection, pool) = migrated().await;
    let first = people::sign_in(&pool, ISSUER, &ann(&[]), &[], 1, i64::MAX)
        .await
        .unwrap()
        .person;
    let mut renamed = ann(&[]);
    renamed.name = "Ann B".to_owned();

    let again = people::sign_in(&pool, ISSUER, &renamed, &[], 5, i64::MAX)
        .await
        .unwrap()
        .person;
    let other_issuer = people::sign_in(&pool, "https://other.example", &ann(&[]), &[], 6, i64::MAX)
        .await
        .unwrap()
        .person;

    assert_eq!(again, first);
    assert_ne!(other_issuer, first);
    let listed = people::list(&mut connection, "default").await.unwrap();
    assert_eq!(
        (
            listed[0].name.as_str(),
            listed[0].first_sign_in,
            listed[0].last_sign_in
        ),
        ("Ann B", 1, 5)
    );
}

#[tokio::test]
async fn setting_access_checks_the_person() {
    let (_dir, mut connection, _pool) = migrated().await;

    let unknown_person = people::set_access(&mut connection, "default", 99, Role::Viewer).await;

    assert_eq!(
        unknown_person.unwrap_err().to_string(),
        "no person has the ID 99"
    );
}

#[tokio::test]
async fn a_session_is_the_person_until_it_expires_or_is_closed() {
    let (_dir, mut connection, pool) = migrated().await;
    let id = people::sign_in(&pool, ISSUER, &ann(&["iof-admins"]), &map(), 1, i64::MAX)
        .await
        .unwrap()
        .person;
    let token = people::open_session(&pool, id, 100).await.unwrap();
    let other = people::open_session(&pool, id, 100).await.unwrap();

    let live = people::session(&mut connection, &token, 99).await.unwrap();
    people::close_session(&pool, &other).await.unwrap();
    let closed = people::session(&mut connection, &other, 99).await.unwrap();
    let expired = people::session(&mut connection, &token, 100).await.unwrap();

    assert_eq!(
        live,
        Some(Caller {
            id,
            name: "Ann".to_owned(),
            kind: Kind::Operator,
            role: Some(Role::ProjectAdmin),
            holder: Holder::Person,
            project: "default".to_string(),
            system_admin: false,
        })
    );
    assert_eq!(token.len(), 64);
    assert_eq!(closed, None);
    assert_eq!(expired, None);
}

#[tokio::test]
async fn a_sign_in_under_way_is_taken_once_and_not_after_it_expires() {
    let (_dir, _connection, pool) = migrated().await;
    people::begin_sign_in(&pool, "s-1", "n-1", "v-1", 100, 0)
        .await
        .unwrap();
    people::begin_sign_in(&pool, "s-2", "n-2", "v-2", 100, 0)
        .await
        .unwrap();

    let taken = people::take_sign_in(&pool, "s-1", 99).await.unwrap();
    let again = people::take_sign_in(&pool, "s-1", 99).await.unwrap();
    let expired = people::take_sign_in(&pool, "s-2", 100).await.unwrap();

    assert_eq!(taken, Some(("n-1".to_owned(), "v-1".to_owned())));
    assert_eq!(again, None);
    assert_eq!(expired, None);
}

#[tokio::test]
async fn starting_a_sign_in_deletes_the_expired_ones() {
    let (_dir, mut connection, pool) = migrated().await;
    for n in 0..5 {
        people::begin_sign_in(&pool, &format!("s-{n}"), "n", "v", 100, 0)
            .await
            .unwrap();
    }

    people::begin_sign_in(&pool, "s-new", "n", "v", 300, 200)
        .await
        .unwrap();

    let (rows,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM sign_ins")
        .fetch_one(&mut connection)
        .await
        .unwrap();
    assert_eq!(rows, 1);
}

/// On PostgreSQL an expired sign-in another transaction is deleting is left to it: a new
/// sign-in neither waits for it nor fails.
#[tokio::test]
async fn postgresql_a_sign_in_skips_the_expired_ones_another_is_deleting() {
    let (_dir, _connection, pool) = migrated().await;
    let Some(mut holder) = test_database::holder(&pool).await else {
        return;
    };
    people::begin_sign_in(&pool, "s-old", "n", "v", 100, 0)
        .await
        .unwrap();
    test_database::run(
        &mut holder,
        "BEGIN; SELECT 1 FROM sign_ins WHERE state = 's-old' FOR UPDATE",
    )
    .await;

    let started = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        people::begin_sign_in(&pool, "s-new", "n", "v", 300, 200),
    );
    let taken = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        people::take_sign_in(&pool, "s-new", 200),
    );

    started.await.unwrap().unwrap();
    assert!(taken.await.unwrap().unwrap().is_some());
    test_database::run(&mut holder, "ROLLBACK").await;
}

// Teams linked to a provider group: IOF-179.

/// Whether each member of the team 1 is there by hand and from the provider.
async fn members(connection: &mut AnyConnection) -> Vec<(i64, bool, bool)> {
    teams::list(connection, "default").await.unwrap()[0]
        .members
        .iter()
        .map(|member| (member.id, member.by_hand, member.from_provider))
        .collect()
}

#[tokio::test]
async fn a_linked_person_joins_and_leaves_the_team_at_each_sign_in() {
    let (_dir, mut connection, pool) = migrated().await;
    teams::create(&mut connection, "default", "radio", Some("radio-devs"), 1)
        .await
        .unwrap();
    let sign_in = |groups: &'static [&'static str]| ann(groups);

    people::sign_in(&pool, ISSUER, &sign_in(&["radio-devs"]), &[], 1, i64::MAX)
        .await
        .unwrap();
    let joined = members(&mut connection).await;
    people::sign_in(&pool, ISSUER, &sign_in(&["sales"]), &[], 2, i64::MAX)
        .await
        .unwrap();
    let left = members(&mut connection).await;

    assert_eq!(joined, [(1, false, true)]);
    assert_eq!(left, []);
}

#[tokio::test]
async fn a_member_added_by_hand_stays_whatever_the_provider_says() {
    let (_dir, mut connection, pool) = migrated().await;
    teams::create(&mut connection, "default", "radio", Some("radio-devs"), 1)
        .await
        .unwrap();
    let id = people::sign_in(&pool, ISSUER, &ann(&["radio-devs"]), &[], 1, i64::MAX)
        .await
        .unwrap()
        .person;
    let person = Party {
        kind: teams::Kind::Person,
        id,
    };

    teams::set_members(&mut connection, "default", 1, &[person])
        .await
        .unwrap();
    let both = members(&mut connection).await;
    people::sign_in(&pool, ISSUER, &ann(&[]), &[], 2, i64::MAX)
        .await
        .unwrap();
    let by_hand = members(&mut connection).await;
    people::sign_in(&pool, ISSUER, &ann(&["radio-devs"]), &[], 3, i64::MAX)
        .await
        .unwrap();
    // Setting no members by hand leaves the one the provider gives.
    teams::set_members(&mut connection, "default", 1, &[])
        .await
        .unwrap();
    let provided = members(&mut connection).await;

    assert_eq!(both, [(1, true, true)]);
    assert_eq!(by_hand, [(1, true, false)]);
    assert_eq!(provided, [(1, false, true)]);
}

#[tokio::test]
async fn changing_a_teams_link_lets_go_the_members_the_old_group_gave() {
    let (_dir, mut connection, pool) = migrated().await;
    teams::create(&mut connection, "default", "radio", Some("radio-devs"), 1)
        .await
        .unwrap();
    people::sign_in(&pool, ISSUER, &ann(&["radio-devs"]), &[], 1, i64::MAX)
        .await
        .unwrap();

    teams::update(&mut connection, "default", 1, "modem", teams::Link::Keep)
        .await
        .unwrap();
    let renamed = members(&mut connection).await;
    teams::update(
        &mut connection,
        "default",
        1,
        "modem",
        teams::Link::To("modem-devs"),
    )
    .await
    .unwrap();
    let relinked = members(&mut connection).await;

    assert_eq!(renamed, [(1, false, true)]);
    assert_eq!(relinked, []);
}

// A person's access is per project: IOF-193, IOF-233. See design/projects.md.

fn entry(provider_group: &str, role: Role, project: &str) -> Mapping {
    Mapping {
        provider_group: provider_group.to_owned(),
        role,
        project: Some(project.to_owned()),
    }
}

/// The role the person with the session `token` has in `project`.
async fn role_in(connection: &mut AnyConnection, token: &str, project: &str) -> Option<Role> {
    people::session_in(connection, token, project, 1)
        .await
        .unwrap()
        .unwrap()
        .role
}

#[tokio::test]
async fn the_provider_gives_each_project_its_own_role_and_a_project_admin_overrides_one() {
    let (_dir, mut connection, pool) = migrated().await;
    iof_server::projects::create(&mut connection, "lab", 1)
        .await
        .unwrap();
    iof_server::projects::create(&mut connection, "other", 1)
        .await
        .unwrap();
    let map = [
        entry("staff", Role::Viewer, "default"),
        entry("staff", Role::ProjectAdmin, "lab"),
        entry("staff", Role::Editor, "later"),
    ];
    let id = people::sign_in(&pool, ISSUER, &ann(&["staff"]), &map, 1, i64::MAX)
        .await
        .unwrap()
        .person;
    let token = people::open_session(&pool, id, 100).await.unwrap();

    assert_eq!(
        role_in(&mut connection, &token, "default").await,
        Some(Role::Viewer)
    );
    assert_eq!(
        role_in(&mut connection, &token, "lab").await,
        Some(Role::ProjectAdmin)
    );
    assert_eq!(role_in(&mut connection, &token, "other").await, None);
    // An entry for a project that does not exist grants nothing until it does.
    assert_eq!(role_in(&mut connection, &token, "later").await, None);
    iof_server::projects::create(&mut connection, "later", 1)
        .await
        .unwrap();
    assert_eq!(
        role_in(&mut connection, &token, "later").await,
        Some(Role::Editor)
    );

    // What a project admin set stays; the rest follows the provider, which takes back.
    people::set_access(&mut connection, "lab", id, Role::Editor)
        .await
        .unwrap();
    people::sign_in(&pool, ISSUER, &ann(&[]), &map, 2, i64::MAX)
        .await
        .unwrap();

    assert_eq!(role_in(&mut connection, &token, "default").await, None);
    assert_eq!(
        role_in(&mut connection, &token, "lab").await,
        Some(Role::Editor)
    );
}

#[tokio::test]
async fn a_role_of_iofs_in_the_default_project_leaves_a_new_project_to_the_map() {
    let default = [entry("staff", Role::Viewer, "default")];
    let both = [
        entry("staff", Role::Viewer, "default"),
        entry("staff", Role::Editor, "lab"),
    ];
    for admin_set in [false, true] {
        let (_dir, mut connection, pool) = migrated().await;
        // First seen with no map, or given a role in the default project by a project admin.
        let first: &[Mapping] = if admin_set { &default } else { &[] };
        let id = people::sign_in(&pool, ISSUER, &ann(&["staff"]), first, 1, i64::MAX)
            .await
            .unwrap()
            .person;
        if admin_set {
            people::set_access(&mut connection, "default", id, Role::ProjectAdmin)
                .await
                .unwrap();
        }
        let token = people::open_session(&pool, id, 100).await.unwrap();
        iof_server::projects::create(&mut connection, "lab", 1)
            .await
            .unwrap();
        // The listing says the provider sets the access of a project with none yet.
        let listed = people::list(&mut connection, "lab").await.unwrap();
        assert_eq!(listed[0].access_from, "provider", "{admin_set}");

        people::sign_in(&pool, ISSUER, &ann(&["staff"]), &both, 2, i64::MAX)
            .await
            .unwrap();

        assert_eq!(
            role_in(&mut connection, &token, "lab").await,
            Some(Role::Editor),
            "{admin_set}"
        );
        // The default project stays IoF's.
        assert_eq!(
            role_in(&mut connection, &token, "default").await,
            admin_set.then_some(Role::ProjectAdmin),
            "{admin_set}"
        );
        assert_eq!(access(&mut connection).await.1, "iof", "{admin_set}");
    }
}

#[tokio::test]
async fn a_system_admin_is_a_project_admin_in_every_project_and_no_project_sets_their_role() {
    let (_dir, mut connection, pool) = migrated().await;
    iof_server::projects::create(&mut connection, "lab", 1)
        .await
        .unwrap();
    let id = people::sign_in(&pool, ISSUER, &ann(&[]), &[], 1, i64::MAX)
        .await
        .unwrap()
        .person;
    let token = people::open_session(&pool, id, 100).await.unwrap();

    people::set_system_admin(&mut connection, id, true)
        .await
        .unwrap();

    assert_eq!(
        role_in(&mut connection, &token, "lab").await,
        Some(Role::ProjectAdmin)
    );
    let refused = people::set_access(&mut connection, "lab", id, Role::Viewer).await;
    assert_eq!(refused, Err(people::Error::SystemAdmin(id)));
    let unknown = people::set_system_admin(&mut connection, id + 1, true).await;
    assert_eq!(unknown, Err(people::Error::NotFound(id + 1)));

    people::set_system_admin(&mut connection, id, false)
        .await
        .unwrap();
    assert_eq!(role_in(&mut connection, &token, "lab").await, None);
}
