//! People who sign in to the web UI: where their role and groups come from (IOF-164),
//! and their sessions. See "Sign-in" in design/ui/v1.md.

#[path = "../../test-support/database.rs"]
mod test_database;

use sqlx::AnyConnection;

use iof_server::config::Mapping;
use iof_server::database;
use iof_server::keys::{Caller, Holder, Kind};
use iof_server::oidc::Identity;
use iof_server::people;
use iof_server::roles::{Access, Role};
use iof_server::teams::{self, Party};

const ISSUER: &str = "https://id.example";

async fn migrated() -> (tempfile::TempDir, AnyConnection) {
    let dir = tempfile::tempdir().unwrap();
    let path = test_database::database(dir.path());
    database::migrate(&path).await.unwrap();
    let connection = database::open(&path).await.unwrap();
    (dir, connection)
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
            role: Role::Admin,
            groups: None,
            own_flags: false,
            project: None,
        },
        Mapping {
            provider_group: "lab-team".to_owned(),
            role: Role::Operator,
            groups: Some(vec!["lab".to_owned(), "beta".to_owned(), "lab".to_owned()]),
            own_flags: false,
            project: None,
        },
    ]
}

/// The person's role, groups and where they come from.
async fn access(
    connection: &mut AnyConnection,
) -> (Option<Role>, Option<Vec<String>>, &'static str) {
    let listed = people::list(connection, "default").await.unwrap();
    assert_eq!(listed.len(), 1);
    (
        listed[0].role.clone(),
        listed[0].groups.clone(),
        listed[0].access_from,
    )
}

#[tokio::test]
async fn with_a_map_the_first_matching_entry_gives_the_access_at_each_sign_in() {
    let (_dir, mut connection) = migrated().await;

    people::sign_in(
        &mut connection,
        ISSUER,
        &ann(&["lab-team", "iof-admins"]),
        &map(),
        1,
    )
    .await
    .unwrap();
    let first = access(&mut connection).await;
    people::sign_in(&mut connection, ISSUER, &ann(&["lab-team"]), &map(), 2)
        .await
        .unwrap();
    let second = access(&mut connection).await;
    people::sign_in(&mut connection, ISSUER, &ann(&["sales"]), &map(), 3)
        .await
        .unwrap();
    let unmatched = access(&mut connection).await;

    assert_eq!(first, (Some(Role::Admin), None, "provider"));
    assert_eq!(
        second,
        (
            Some(Role::Operator),
            Some(vec!["beta".to_owned(), "lab".to_owned()]),
            "provider"
        )
    );
    assert_eq!(unmatched, (None, None, "provider"));
}

#[tokio::test]
async fn without_a_map_a_new_person_has_no_role_until_an_admin_gives_one() {
    let (_dir, mut connection) = migrated().await;
    let id = people::sign_in(&mut connection, ISSUER, &ann(&["iof-admins"]), &[], 1)
        .await
        .unwrap();
    let before = access(&mut connection).await;

    people::set_access(
        &mut connection,
        "default",
        id,
        &Access::unlimited(Role::Viewer),
    )
    .await
    .unwrap();
    people::sign_in(&mut connection, ISSUER, &ann(&["iof-admins"]), &map(), 2)
        .await
        .unwrap();

    assert_eq!(before, (None, None, "iof"));
    assert_eq!(
        access(&mut connection).await,
        (Some(Role::Viewer), None, "iof")
    );
}

#[tokio::test]
async fn a_sign_in_keeps_the_person_and_updates_their_name_and_time() {
    let (_dir, mut connection) = migrated().await;
    let first = people::sign_in(&mut connection, ISSUER, &ann(&[]), &[], 1)
        .await
        .unwrap();
    let mut renamed = ann(&[]);
    renamed.name = "Ann B".to_owned();

    let again = people::sign_in(&mut connection, ISSUER, &renamed, &[], 5)
        .await
        .unwrap();
    let other_issuer = people::sign_in(&mut connection, "https://other.example", &ann(&[]), &[], 6)
        .await
        .unwrap();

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
async fn setting_access_checks_the_groups_and_the_person() {
    let (_dir, mut connection) = migrated().await;
    let id = people::sign_in(&mut connection, ISSUER, &ann(&[]), &[], 1)
        .await
        .unwrap();

    let unknown_group = people::set_access(
        &mut connection,
        "default",
        id,
        &Access::limited(Role::Viewer, &["nowhere"]),
    )
    .await;
    let unknown_person = people::set_access(
        &mut connection,
        "default",
        99,
        &Access::unlimited(Role::Viewer),
    )
    .await;

    assert_eq!(
        unknown_group.unwrap_err().to_string(),
        "no group is named \"nowhere\""
    );
    assert_eq!(
        unknown_person.unwrap_err().to_string(),
        "no person has the ID 99"
    );
}

#[tokio::test]
async fn a_session_is_the_person_until_it_expires_or_is_closed() {
    let (_dir, mut connection) = migrated().await;
    let id = people::sign_in(&mut connection, ISSUER, &ann(&["iof-admins"]), &map(), 1)
        .await
        .unwrap();
    let token = people::open_session(&mut connection, id, 100)
        .await
        .unwrap();
    let other = people::open_session(&mut connection, id, 100)
        .await
        .unwrap();

    let live = people::session(&mut connection, &token, 99).await.unwrap();
    people::close_session(&mut connection, &other)
        .await
        .unwrap();
    let closed = people::session(&mut connection, &other, 99).await.unwrap();
    let expired = people::session(&mut connection, &token, 100).await.unwrap();

    assert_eq!(
        live,
        Some(Caller {
            id,
            name: "Ann".to_owned(),
            kind: Kind::Operator,
            role: Some(Role::Admin),
            permissions: Role::Admin.built_in_permissions(),
            groups: None,
            own_flags: false,
            holder: Holder::Person,
            project: "default".to_string(),
            install_admin: false,
        })
    );
    assert_eq!(token.len(), 64);
    assert_eq!(closed, None);
    assert_eq!(expired, None);
}

#[tokio::test]
async fn a_sign_in_under_way_is_taken_once_and_not_after_it_expires() {
    let (_dir, mut connection) = migrated().await;
    people::begin_sign_in(&mut connection, "s-1", "n-1", "v-1", 100, 0)
        .await
        .unwrap();
    people::begin_sign_in(&mut connection, "s-2", "n-2", "v-2", 100, 0)
        .await
        .unwrap();

    let taken = people::take_sign_in(&mut connection, "s-1", 99)
        .await
        .unwrap();
    let again = people::take_sign_in(&mut connection, "s-1", 99)
        .await
        .unwrap();
    let expired = people::take_sign_in(&mut connection, "s-2", 100)
        .await
        .unwrap();

    assert_eq!(taken, Some(("n-1".to_owned(), "v-1".to_owned())));
    assert_eq!(again, None);
    assert_eq!(expired, None);
}

#[tokio::test]
async fn starting_a_sign_in_deletes_the_expired_ones() {
    let (_dir, mut connection) = migrated().await;
    for n in 0..5 {
        people::begin_sign_in(&mut connection, &format!("s-{n}"), "n", "v", 100, 0)
            .await
            .unwrap();
    }

    people::begin_sign_in(&mut connection, "s-new", "n", "v", 300, 200)
        .await
        .unwrap();

    let (rows,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM sign_ins")
        .fetch_one(&mut connection)
        .await
        .unwrap();
    assert_eq!(rows, 1);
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
    let (_dir, mut connection) = migrated().await;
    teams::create(&mut connection, "default", "radio", Some("radio-devs"), 1)
        .await
        .unwrap();
    let sign_in = |groups: &'static [&'static str]| ann(groups);

    people::sign_in(&mut connection, ISSUER, &sign_in(&["radio-devs"]), &[], 1)
        .await
        .unwrap();
    let joined = members(&mut connection).await;
    people::sign_in(&mut connection, ISSUER, &sign_in(&["sales"]), &[], 2)
        .await
        .unwrap();
    let left = members(&mut connection).await;

    assert_eq!(joined, [(1, false, true)]);
    assert_eq!(left, []);
}

#[tokio::test]
async fn a_member_added_by_hand_stays_whatever_the_provider_says() {
    let (_dir, mut connection) = migrated().await;
    teams::create(&mut connection, "default", "radio", Some("radio-devs"), 1)
        .await
        .unwrap();
    let id = people::sign_in(&mut connection, ISSUER, &ann(&["radio-devs"]), &[], 1)
        .await
        .unwrap();
    let person = Party {
        kind: teams::Kind::Person,
        id,
    };

    teams::set_members(&mut connection, "default", 1, &[person])
        .await
        .unwrap();
    let both = members(&mut connection).await;
    people::sign_in(&mut connection, ISSUER, &ann(&[]), &[], 2)
        .await
        .unwrap();
    let by_hand = members(&mut connection).await;
    people::sign_in(&mut connection, ISSUER, &ann(&["radio-devs"]), &[], 3)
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
    let (_dir, mut connection) = migrated().await;
    teams::create(&mut connection, "default", "radio", Some("radio-devs"), 1)
        .await
        .unwrap();
    people::sign_in(&mut connection, ISSUER, &ann(&["radio-devs"]), &[], 1)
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

// A person's access is per project: IOF-193, IOF-233. See design/projects/v1.md.

fn entry(provider_group: &str, role: Role, project: &str) -> Mapping {
    Mapping {
        provider_group: provider_group.to_owned(),
        role,
        groups: None,
        own_flags: false,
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
async fn the_provider_gives_each_project_its_own_role_and_an_admin_overrides_one() {
    let (_dir, mut connection) = migrated().await;
    iof_server::projects::create(&mut connection, "lab", 1)
        .await
        .unwrap();
    iof_server::projects::create(&mut connection, "other", 1)
        .await
        .unwrap();
    let map = [
        entry("staff", Role::Viewer, "default"),
        entry("staff", Role::Admin, "lab"),
        entry("staff", Role::Operator, "later"),
    ];
    let id = people::sign_in(&mut connection, ISSUER, &ann(&["staff"]), &map, 1)
        .await
        .unwrap();
    let token = people::open_session(&mut connection, id, 100)
        .await
        .unwrap();

    assert_eq!(
        role_in(&mut connection, &token, "default").await,
        Some(Role::Viewer)
    );
    assert_eq!(
        role_in(&mut connection, &token, "lab").await,
        Some(Role::Admin)
    );
    assert_eq!(role_in(&mut connection, &token, "other").await, None);
    // An entry for a project that does not exist grants nothing until it does.
    assert_eq!(role_in(&mut connection, &token, "later").await, None);
    iof_server::projects::create(&mut connection, "later", 1)
        .await
        .unwrap();
    assert_eq!(
        role_in(&mut connection, &token, "later").await,
        Some(Role::Operator)
    );

    // What an admin set stays; the rest follows the provider, which takes back.
    people::set_access(
        &mut connection,
        "lab",
        id,
        &Access::unlimited(Role::Operator),
    )
    .await
    .unwrap();
    people::sign_in(&mut connection, ISSUER, &ann(&[]), &map, 2)
        .await
        .unwrap();

    assert_eq!(role_in(&mut connection, &token, "default").await, None);
    assert_eq!(
        role_in(&mut connection, &token, "lab").await,
        Some(Role::Operator)
    );
}

#[tokio::test]
async fn a_role_of_iofs_in_the_default_project_leaves_a_new_project_to_the_map() {
    let default = [entry("staff", Role::Viewer, "default")];
    let both = [
        entry("staff", Role::Viewer, "default"),
        entry("staff", Role::Operator, "lab"),
    ];
    for admin_set in [false, true] {
        let (_dir, mut connection) = migrated().await;
        // First seen with no map, or given a role in the default project by an admin.
        let first: &[Mapping] = if admin_set { &default } else { &[] };
        let id = people::sign_in(&mut connection, ISSUER, &ann(&["staff"]), first, 1)
            .await
            .unwrap();
        if admin_set {
            let access = Access::unlimited(Role::Admin);
            people::set_access(&mut connection, "default", id, &access)
                .await
                .unwrap();
        }
        let token = people::open_session(&mut connection, id, 100)
            .await
            .unwrap();
        iof_server::projects::create(&mut connection, "lab", 1)
            .await
            .unwrap();
        // The listing says the provider sets the access of a project with none yet.
        let listed = people::list(&mut connection, "lab").await.unwrap();
        assert_eq!(listed[0].access_from, "provider", "{admin_set}");

        people::sign_in(&mut connection, ISSUER, &ann(&["staff"]), &both, 2)
            .await
            .unwrap();

        assert_eq!(
            role_in(&mut connection, &token, "lab").await,
            Some(Role::Operator),
            "{admin_set}"
        );
        // The default project stays IoF's.
        assert_eq!(
            role_in(&mut connection, &token, "default").await,
            admin_set.then_some(Role::Admin),
            "{admin_set}"
        );
        assert_eq!(access(&mut connection).await.2, "iof", "{admin_set}");
    }
}

#[tokio::test]
async fn an_install_admin_is_admin_in_every_project_and_no_project_sets_their_role() {
    let (_dir, mut connection) = migrated().await;
    iof_server::projects::create(&mut connection, "lab", 1)
        .await
        .unwrap();
    let id = people::sign_in(&mut connection, ISSUER, &ann(&[]), &[], 1)
        .await
        .unwrap();
    let token = people::open_session(&mut connection, id, 100)
        .await
        .unwrap();

    people::set_install_admin(&mut connection, id, true)
        .await
        .unwrap();

    assert_eq!(
        role_in(&mut connection, &token, "lab").await,
        Some(Role::Admin)
    );
    let access = Access::unlimited(Role::Viewer);
    let refused = people::set_access(&mut connection, "lab", id, &access).await;
    assert_eq!(refused, Err(people::Error::InstallAdmin(id)));
    let unknown = people::set_install_admin(&mut connection, id + 1, true).await;
    assert_eq!(unknown, Err(people::Error::NotFound(id + 1)));

    people::set_install_admin(&mut connection, id, false)
        .await
        .unwrap();
    assert_eq!(role_in(&mut connection, &token, "lab").await, None);
}
