//! Each action of the operator API, called through the client against a real iof-server
//! on a local port (IOF-157). Each test has its own server and database.

use iof_server_test_support::database as test_database;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use iof_server::database::Pool;
use serde_json::{Value, json};

use iof_client::{
    ChangeLog, ChangeLogQuery, Client, Condition, CreatedKey, DecisionHook, DeclaringVersion,
    Delivery, Device, DeviceFlag, DeviceQuery, Devices, Entry, Error, Field, FieldChoices,
    FieldDefinitions, FieldEdit, FieldPreview, FieldTarget, FirmwareLimit, Flag, FlagChange,
    FlagDetail, FlagEffect, FlagQuery, FlagReverts, FlagSelector, FlagState, FlagStatus,
    FlagTemplate, Flags, FlagsSet, Group, GroupDetail, GroupDevices, GroupLimit, GroupMember,
    Groups, Health, ImportChange, ImportCounts, ImportReach, ImportSummary, Imported, Kept,
    KeptOff, Key, KeyKind, KeyQuery, Keys, Limits, ListedLimits, ListedTemplateSettings,
    ManySetting, Member, MemberChanges, NamedFlag, NarrowedFlag, Narrowing, NewFlag, OnNoAnswer,
    Owner, Page, Party, PartyKind, People, Person, PersonQuery, PluginFieldSource, PluginGrant,
    PluginHook, Preview, Project, ProjectDetail, Refusal, Reported, Retried, RevertReasons,
    RevertedCounts, RevertsOf, Role, Rollout, Rollouts, Scope, SetFlag, Setting, Settings,
    SkippedFlag, StaleCriteria, StaleFlag, StandingChange, StandingExclusion, StandingExclusions,
    StandingPreview, Team, TeamLink, Teams, TemplateParts, TemplateRequirement, TemplateSettings,
    Templates, Webhook,
};
use iof_server_test_support::component::component;

use iof_server::roles;
use iof_server::{api, database, keys};

/// The time every server in these tests reads, in Unix milliseconds.
const NOW: i64 = 1_764_633_600_000;

struct Server {
    _dir: tempfile::TempDir,
    url: String,
    key: String,
    pool: Pool,
    client: Client,
}

impl Server {
    /// A server with one operator key, alice's, and a client that calls it with that key.
    async fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = test_database::database(dir.path());
        database::migrate(&path).await.unwrap();
        let pool = database::pool(&path).await.unwrap();
        let mut connection = test_database::fixture(&pool).await;
        let (_, key) = keys::create(
            &mut connection,
            "alice",
            keys::Kind::Operator,
            Some(roles::Role::ProjectAdmin),
            "test",
            0,
        )
        .await
        .unwrap();
        connection.commit().await.unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let router = api::router(pool.clone(), false, Arc::new(|| NOW), Vec::new());
        tokio::spawn(async move { axum::serve(listener, router).await });
        let client = client(&url, &key);
        Self {
            _dir: dir,
            url,
            key,
            pool,
            client,
        }
    }

    /// Records a device as having checked in, which only a connector's check-in does.
    async fn device(&self, id: &str) {
        sqlx::query("INSERT INTO devices (id, first_check_in, last_check_in) VALUES ($1, 1, 2)")
            .bind(id)
            .execute(&mut *test_database::connection(&self.pool).await)
            .await
            .unwrap();
    }

    /// Records a sign-in to the web UI by a person named `name`, who has no role yet.
    async fn person(&self, name: &str) -> i64 {
        let identity = iof_server::oidc::Identity {
            subject: format!("sub-{name}"),
            name: name.to_owned(),
            groups: vec![],
        };
        iof_server::people::sign_in(
            &self.pool,
            "https://id.example",
            &identity,
            &[],
            NOW,
            i64::MAX,
        )
        .await
        .unwrap()
        .person
    }

    /// The JSON the server answers a request with, read without the client.
    async fn raw(&self, method: reqwest::Method, path: &str, body: Option<Value>) -> Value {
        let request = reqwest::Client::new()
            .request(method, format!("{}{path}", self.url))
            .bearer_auth(&self.key);
        let request = match body {
            Some(body) => request.json(&body),
            None => request,
        };
        let response = request.send().await.unwrap();
        assert!(response.status().is_success(), "{}", response.status());
        response.json().await.unwrap()
    }

    /// pump-3, with every optional field of a device and of its one flag set: a refused
    /// set, a flag on at the all-devices role that the device reverted before a restart,
    /// and an operator's retry of that revert.
    async fn populated_device(&self) {
        self.client.create_flag("dark-mode", "").await.unwrap();
        self.client
            .set_flag("dark-mode", Scope::AllDevices, Setting::On)
            .await
            .unwrap();
        self.device("pump-3").await;
        sqlx::query(
            "UPDATE devices SET firmware_version = '3.0.1', hardware_revision = 'C',
                 protocol_major = 1, protocol_minor = 0, key_ids = '[4]', held_set = 8,
                 declared_flags = '[[\"dark-mode\", true]]' WHERE id = 'pump-3'",
        )
        .execute(&mut *test_database::connection(&self.pool).await)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO device_flags
                 (device_id, flag, state, waiting_for_restart, revert_reason, revert_number)
             VALUES ('pump-3', 'dark-mode', 'reverted', 1, 'reset', 4)",
        )
        .execute(&mut *test_database::connection(&self.pool).await)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO device_sets (device_id, number, content_hash, bytes, key_id, refusal_reason)
             VALUES ('pump-3', 9, $1, $1, 4, 'too_large')",
        )
        .bind(vec![0u8])
        .execute(&mut *test_database::connection(&self.pool).await)
        .await
        .unwrap();
        self.client
            .retry_flag("dark-mode", Some("pump-3"))
            .await
            .unwrap();
    }

    /// The last change log entry's action and detail.
    async fn last(&self) -> (String, Value) {
        let entry = self
            .client
            .change_log()
            .await
            .unwrap()
            .entries
            .pop()
            .unwrap();
        (entry.action, entry.detail)
    }
}

fn client(url: &str, key: &str) -> Client {
    Client::new(url, key, Duration::ZERO, Duration::from_secs(10)).unwrap()
}

fn log(action: &str, detail: Value) -> (String, Value) {
    (action.to_owned(), detail)
}

#[tokio::test]
async fn create_flag_answers_the_flag() {
    let server = Server::start().await;
    assert_eq!(
        server
            .client
            .create_flag("dark-mode", "A darker screen")
            .await,
        Ok(Flag {
            name: "dark-mode".to_owned(),
            description: "A darker screen".to_owned(),
            created_at: NOW,
        })
    );
}

/// IOF-368, IOF-369, IOF-373.
#[tokio::test]
async fn a_flag_is_created_with_limits_that_narrow_its_template_s() {
    let server = Server::start().await;
    let limits = Limits {
        firmware: vec![
            FirmwareLimit::Exact("nightly-7".to_owned()),
            FirmwareLimit::Range {
                min: Some("2.0.0".to_owned()),
                max: None,
            },
        ],
        hardware: vec!["B".to_owned()],
    };
    server
        .client
        .create_field(FieldTarget::Flag, "ticket")
        .await
        .unwrap();
    let new = NewFlag {
        description: Some("A darker screen"),
        template: None,
        limits: &limits,
        fields: &BTreeMap::from([("ticket".to_owned(), Some("UI-12".to_owned()))]),
    };
    let flag = server
        .client
        .create_flag_with("dark-mode", &new)
        .await
        .unwrap();
    assert_eq!(flag.description, "A darker screen");
    assert_eq!(
        flag.limits,
        ListedLimits {
            firmware: vec![json!({"exact": "nightly-7"}), json!({"min": "2.0.0"})],
            hardware: vec!["B".to_owned()],
        }
    );
    assert_eq!(flag.fields["ticket"], "UI-12");

    let parts = TemplateParts {
        limits: Limits {
            firmware: Vec::new(),
            hardware: vec!["A".to_owned()],
        },
        ..TemplateParts::default()
    };
    server
        .client
        .create_template("radio", &parts)
        .await
        .unwrap();
    let from = NewFlag {
        template: Some("radio"),
        ..new
    };
    assert!(matches!(
        server.client.create_flag_with("new-radio", &from).await,
        Err(Error::Conflict(why)) if why.contains("no hardware revision")
    ));
}

/// IOF-371, IOF-372, IOF-373.
#[tokio::test]
async fn the_limits_of_many_flags_are_narrowed_after_a_dry_run() {
    let server = Server::start().await;
    for name in ["radio-a", "radio-b", "screen"] {
        server.client.create_flag(name, "").await.unwrap();
    }
    let chosen = FlagSelector {
        name: Some("radio-*".to_owned()),
        state: Some(FlagState::Active),
        ..FlagSelector::default()
    };
    let by = Limits {
        firmware: vec![FirmwareLimit::Range {
            min: Some("2.1.0".to_owned()),
            max: None,
        }],
        hardware: Vec::new(),
    };
    let after = ListedLimits {
        firmware: vec![json!({"min": "2.1.0"})],
        hardware: Vec::new(),
    };
    let narrowed = |effect: Option<FlagEffect>| {
        ["radio-a", "radio-b"]
            .map(|flag| NarrowedFlag {
                flag: flag.to_owned(),
                before: ListedLimits::default(),
                after: after.clone(),
                effect: effect.clone(),
            })
            .to_vec()
    };
    let none = FlagEffect {
        turns_on: 0,
        turns_off: 0,
        reverted: 0,
        on_trial: 0,
        not_yet_reported: 0,
        declaring: 0,
        versions: Vec::new(),
        kept_off_now: Vec::new(),
        kept_off_after: Vec::new(),
    };

    let preview = server.client.preview_narrowing(&chosen, &by).await.unwrap();
    assert_eq!(
        preview,
        Narrowing {
            devices: Some(0),
            flags: narrowed(Some(none)),
        }
    );
    let made = server.client.narrow_limits(&chosen, &by).await.unwrap();
    assert_eq!(
        made,
        Narrowing {
            devices: None,
            flags: narrowed(None),
        }
    );
    let screen = server.client.flag("screen").await.unwrap();
    assert_eq!(screen.limits, ListedLimits::default());

    let one_x = Limits {
        firmware: vec![FirmwareLimit::Range {
            min: None,
            max: Some("1.9.9".to_owned()),
        }],
        hardware: Vec::new(),
    };
    let every = FlagSelector {
        all: true,
        ..FlagSelector::default()
    };
    assert!(matches!(
        server.client.narrow_limits(&every, &one_x).await,
        Err(Error::Conflict(why)) if why.contains("\"radio-a\"") && why.contains("\"radio-b\"")
    ));
}

/// IOF-389, IOF-391.
#[tokio::test]
async fn one_setting_is_given_to_many_flags_after_a_dry_run() {
    let server = Server::start().await;
    server.client.create_group("vip").await.unwrap();
    for flag in ["radio-a", "radio-b", "screen"] {
        server.client.create_flag(flag, "").await.unwrap();
    }
    let group = Scope::Group("vip");
    server
        .client
        .set_flag("radio-b", group, Setting::On)
        .await
        .unwrap();
    let many = ManySetting {
        flags: FlagSelector {
            name: Some("radio-*".to_owned()),
            ..FlagSelector::default()
        },
        scope: group,
        setting: Setting::Off,
        skip_set: true,
    };
    let skipped = vec![SkippedFlag {
        flag: "radio-b".to_owned(),
        setting: "on".to_owned(),
    }];
    let preview = server.client.preview_set_flags(&many).await.unwrap();
    assert_eq!(preview.devices, Some(0));
    assert_eq!(preview.skipped, skipped);
    assert_eq!(preview.flags.len(), 1);
    assert!(preview.flags[0].effect.is_some());
    let made = server.client.set_flags(&many).await.unwrap();
    assert_eq!(
        made,
        FlagsSet {
            devices: None,
            flags: vec![SetFlag {
                flag: "radio-a".to_owned(),
                before: "unset".to_owned(),
                after: "off".to_owned(),
                effect: None,
            }],
            skipped,
        }
    );
    let radio = server.client.flag("radio-a").await.unwrap();
    assert_eq!(
        radio.settings.groups.get("vip").map(String::as_str),
        Some("off")
    );

    let missing = ManySetting {
        flags: FlagSelector {
            names: Some(vec!["gone".to_owned()]),
            ..FlagSelector::default()
        },
        ..many
    };
    assert!(matches!(
        server.client.set_flags(&missing).await,
        Err(Error::NotFound(_))
    ));
}

/// IOF-374, IOF-375.
#[tokio::test]
async fn many_flags_are_created_in_one_change_or_none() {
    let server = Server::start().await;
    let limits = Limits {
        firmware: vec![FirmwareLimit::Range {
            min: Some("2.1.0".to_owned()),
            max: None,
        }],
        hardware: Vec::new(),
    };
    let flags = [
        NamedFlag {
            name: "new-radio",
            description: Some("Uses the new radio profile"),
        },
        NamedFlag {
            name: "new-led",
            description: None,
        },
    ];
    let created = server
        .client
        .create_flags(&flags, None, &limits)
        .await
        .unwrap();
    let made: Vec<(&str, &str)> = created
        .flags
        .iter()
        .map(|flag| (flag.name.as_str(), flag.description.as_str()))
        .collect();
    assert_eq!(
        made,
        [("new-radio", "Uses the new radio profile"), ("new-led", "")]
    );
    assert_eq!(
        created.flags[0].limits.firmware,
        vec![json!({"min": "2.1.0"})]
    );

    let again = [
        NamedFlag {
            name: "other",
            description: None,
        },
        flags[1],
    ];
    assert!(matches!(
        server.client.create_flags(&again, None, &limits).await,
        Err(Error::Conflict(why)) if why.contains("\"new-led\" already exists")
    ));
    assert_eq!(server.client.flags().await.unwrap().flags.len(), 2);
}

#[tokio::test]
async fn templates_are_made_read_changed_used_and_removed() {
    let server = Server::start().await;
    server.client.create_group("pumps").await.unwrap();
    let parts = TemplateParts {
        description: "Behind a ticket".to_owned(),
        limits: Limits {
            firmware: vec![],
            hardware: vec!["B".to_owned()],
        },
        owners: vec![Party {
            kind: PartyKind::Key,
            id: 1,
        }],
        fields: BTreeMap::new(),
        settings: TemplateSettings {
            all_devices: Some(Setting::Percentage(25)),
            groups: BTreeMap::from([("pumps".to_owned(), Setting::On)]),
        },
        attachments: Vec::new(),
    };
    let made = server
        .client
        .create_template("radio", &parts)
        .await
        .unwrap();
    let expected = FlagTemplate {
        name: "radio".to_owned(),
        created_at: NOW,
        description: "Behind a ticket".to_owned(),
        limits: ListedLimits {
            firmware: vec![],
            hardware: vec!["B".to_owned()],
        },
        owners: vec![Owner {
            kind: "key".to_owned(),
            id: 1,
            name: "alice".to_owned(),
        }],
        fields: BTreeMap::new(),
        settings: ListedTemplateSettings {
            all_devices: Some("25%".to_owned()),
            groups: BTreeMap::from([("pumps".to_owned(), "on".to_owned())]),
        },
        attachments: Vec::new(),
    };
    assert_eq!(made, expected);
    assert_eq!(server.client.template("radio").await, Ok(expected.clone()));
    assert_eq!(
        server.client.templates().await,
        Ok(Templates {
            templates: vec![expected]
        })
    );

    let flag = server
        .client
        .create_flag_from("new-radio", "radio", None)
        .await
        .unwrap();
    assert_eq!(flag.template.as_deref(), Some("radio"));
    assert_eq!(flag.description, "Behind a ticket");
    assert_eq!(flag.settings.all_devices.as_deref(), Some("25%"));
    let other = server
        .client
        .create_flag_from("other", "radio", Some("Mine"))
        .await
        .unwrap();
    assert_eq!(other.description, "Mine");

    let changed = server
        .client
        .edit_template("radio", &TemplateParts::default())
        .await
        .unwrap();
    assert_eq!(changed.settings.all_devices, None);
    assert_eq!(server.client.delete_template("radio").await, Ok(()));
    assert_eq!(
        server.client.templates().await,
        Ok(Templates { templates: vec![] })
    );
}

#[tokio::test]
async fn requiring_a_template_is_asked_set_and_refused_for_a_project_with_none() {
    let server = Server::start().await;
    assert_eq!(
        server.client.template_requirement().await,
        Ok(TemplateRequirement { required: false })
    );
    assert!(matches!(
        server.client.require_templates(true).await,
        Err(Error::Conflict(_))
    ));
    server
        .client
        .create_template("radio", &TemplateParts::default())
        .await
        .unwrap();
    assert_eq!(
        server.client.require_templates(true).await,
        Ok(TemplateRequirement { required: true })
    );
    assert_eq!(
        server.client.template_requirement().await,
        Ok(TemplateRequirement { required: true })
    );
    assert!(matches!(
        server.client.create_flag("bare", "").await,
        Err(Error::BadRequest(_))
    ));
    assert!(matches!(
        server.client.delete_template("radio").await,
        Err(Error::Conflict(_))
    ));
    server
        .client
        .create_flag_from("fine", "radio", None)
        .await
        .unwrap();
    assert_eq!(
        server.client.require_templates(false).await,
        Ok(TemplateRequirement { required: false })
    );
}

#[tokio::test]
async fn a_name_in_use_is_a_conflict() {
    let server = Server::start().await;
    server.client.create_flag("dark-mode", "").await.unwrap();
    assert_eq!(
        server.client.create_flag("dark-mode", "").await,
        Err(Error::Conflict(
            "a flag named \"dark-mode\" already exists".to_owned()
        ))
    );
}

#[tokio::test]
async fn delete_flag_deletes_it() {
    let server = Server::start().await;
    server.client.create_flag("dark-mode", "").await.unwrap();
    assert_eq!(server.client.delete_flag("dark-mode", false).await, Ok(()));
    assert_eq!(
        server.last().await,
        log(
            "delete_flag",
            json!({"flag": "dark-mode", "forced": false, "devices": 0})
        )
    );
}

#[tokio::test]
async fn a_missing_flag_is_not_found_and_says_so() {
    let server = Server::start().await;
    let error = server.client.disable_flag("missing").await.unwrap_err();
    assert_eq!(
        error,
        Error::NotFound("no flag is named \"missing\"".to_owned())
    );
    assert_eq!(error.status(), Some(404));
    assert_eq!(
        error.to_string(),
        "the server refused the request (404): no flag is named \"missing\""
    );
}

#[tokio::test]
async fn set_limits_replaces_the_limits() {
    let server = Server::start().await;
    server.client.create_flag("dark-mode", "").await.unwrap();
    let limits = Limits {
        firmware: vec![
            FirmwareLimit::Exact("2.0.0-rc1".to_owned()),
            FirmwareLimit::Range {
                min: Some("2.1.0".to_owned()),
                max: Some("2.3.0".to_owned()),
            },
            FirmwareLimit::Range {
                min: Some("3.0.0".to_owned()),
                max: None,
            },
            FirmwareLimit::Range {
                min: None,
                max: Some("1.0.0".to_owned()),
            },
        ],
        hardware: vec!["B".to_owned()],
    };
    assert_eq!(server.client.set_limits("dark-mode", &limits).await, Ok(()));
    assert_eq!(
        server.last().await,
        log(
            "set_limits",
            json!({
                "flag": "dark-mode",
                "firmware": [
                    {"exact": "2.0.0-rc1"},
                    {"min": "2.1.0", "max": "2.3.0"},
                    {"min": "3.0.0"},
                    {"max": "1.0.0"},
                ],
                "hardware": ["B"],
            })
        )
    );
    server
        .client
        .set_limits("dark-mode", &Limits::default())
        .await
        .unwrap();
    assert_eq!(
        server.last().await,
        log(
            "set_limits",
            json!({"flag": "dark-mode", "firmware": [], "hardware": []})
        )
    );
}

#[tokio::test]
async fn a_range_with_no_ends_is_a_bad_request() {
    let server = Server::start().await;
    server.client.create_flag("dark-mode", "").await.unwrap();
    let limits = Limits {
        firmware: vec![FirmwareLimit::Range {
            min: None,
            max: None,
        }],
        hardware: vec![],
    };
    let error = server
        .client
        .set_limits("dark-mode", &limits)
        .await
        .unwrap_err();
    assert!(matches!(error, Error::BadRequest(_)), "{error:?}");
}

#[tokio::test]
async fn set_flag_sets_all_devices_a_group_or_a_device() {
    let server = Server::start().await;
    server.client.create_flag("dark-mode", "").await.unwrap();
    server.client.create_group("beta").await.unwrap();
    let client = &server.client;
    assert_eq!(
        client
            .set_flag("dark-mode", Scope::AllDevices, Setting::On)
            .await,
        Ok(())
    );
    assert_eq!(
        server.last().await,
        log(
            "set_setting",
            json!({"flag": "dark-mode", "scope": "all", "value": "on"})
        )
    );
    client
        .set_flag("dark-mode", Scope::Group("beta"), Setting::Off)
        .await
        .unwrap();
    assert_eq!(
        server.last().await,
        log(
            "set_setting",
            json!({"flag": "dark-mode", "scope": "group", "group": "beta", "value": "off"})
        )
    );
    client
        .set_flag("dark-mode", Scope::Device("sensor-17"), Setting::Unset)
        .await
        .unwrap();
    assert_eq!(
        server.last().await,
        log(
            "set_setting",
            json!({"flag": "dark-mode", "scope": "device", "device": "sensor-17", "value": "unset"})
        )
    );
}

/// IOF-57: a percentage is set as any setting is, and the flag list counts who is in.
#[tokio::test]
async fn set_flag_sets_a_percentage_and_flags_counts_the_devices_in() {
    let server = Server::start().await;
    let client = &server.client;
    client.create_flag("new_ui", "").await.unwrap();
    client.create_group("beta").await.unwrap();
    // Their buckets of new_ui are 29 and 66, so 30% takes in d1 alone.
    server.device("d1").await;
    server.device("d6").await;
    client
        .set_group_devices("beta", &["d6".to_owned()])
        .await
        .unwrap();

    client
        .set_flag("new_ui", Scope::AllDevices, Setting::Percentage(30))
        .await
        .unwrap();
    assert_eq!(
        server.last().await,
        log(
            "set_setting",
            json!({"flag": "new_ui", "scope": "all", "value": "30%"})
        )
    );
    client
        .set_flag("new_ui", Scope::Group("beta"), Setting::Percentage(100))
        .await
        .unwrap();
    let counted = FlagQuery {
        counts: true,
        ..FlagQuery::default()
    };
    let mut page = client.find_flags(&counted).await.unwrap();
    let flag = page.list.flags.remove(0);
    assert_eq!(flag.settings.all_devices.as_deref(), Some("30%"));
    // Beta decides for d6, so the share for all devices picks among d1 alone.
    assert_eq!(
        flag.rollouts,
        Some(Rollouts {
            all_devices: Some(Rollout {
                taken: 1,
                devices: 1
            }),
            groups: [(
                "beta".to_owned(),
                Rollout {
                    taken: 1,
                    devices: 1
                }
            )]
            .into(),
        })
    );

    let refused = client
        .set_flag("new_ui", Scope::Device("d1"), Setting::Percentage(5))
        .await
        .unwrap_err();
    assert_eq!(
        refused,
        Error::BadRequest(
            "a percentage is for all devices or a group, not for one device".to_owned()
        )
    );
}

#[tokio::test]
async fn close_reopen_and_delete_a_declared_flag() {
    let server = Server::start().await;
    let client = &server.client;
    client.create_flag("dark-mode", "").await.unwrap();
    sqlx::query(
        "INSERT INTO devices (id, first_check_in, last_check_in, firmware_version,
             declared_flags) VALUES ('d1', 0, 0, '1.0.0', '[[\"dark-mode\", false]]')",
    )
    .execute(&mut *test_database::connection(&server.pool).await)
    .await
    .unwrap();
    let state = async || client.flags().await.unwrap().flags[0].state;
    let mut from = "active";
    for to in [FlagState::Kept, FlagState::Active, FlagState::Dropped] {
        let moved = client.set_flag_state("dark-mode", to).await;
        assert_eq!(moved, Ok(()));
        let detail = json!({"flag": "dark-mode", "state": to.as_str(), "from": from, "devices": 1});
        assert_eq!(server.last().await, log("set_state", detail));
        assert_eq!(state().await, to);
        from = to.as_str();
    }
    let other = client.set_flag_state("dark-mode", FlagState::Kept).await;
    assert!(matches!(other, Err(Error::Conflict(_))), "{other:?}");

    let unforced = client.delete_flag("dark-mode", false).await;
    assert!(matches!(unforced, Err(Error::Conflict(_))), "{unforced:?}");
    assert_eq!(client.delete_flag("dark-mode", true).await, Ok(()));
    assert_eq!(
        server.last().await,
        log(
            "delete_flag",
            json!({"flag": "dark-mode", "forced": true, "devices": 1})
        )
    );
    let again = client.create_flag("dark-mode", "").await;
    assert!(matches!(again, Err(Error::Conflict(_))), "{again:?}");
}

/// Each criterion has a value of its own, and the flag it is for meets it by exactly that:
/// the ages are the thresholds, and three of four and one of four devices are on. A
/// criterion dropped, or two swapped, changes what is stale.
#[tokio::test]
async fn stale_flags_sends_each_criterion() {
    let server = Server::start().await;
    for name in ["on-most", "on-few", "made", "gone"] {
        server.client.create_flag(name, "").await.unwrap();
    }
    for (name, state) in [("made", FlagState::Kept), ("gone", FlagState::Dropped)] {
        server.client.set_flag_state(name, state).await.unwrap();
    }
    for (name, days) in [("on-most", 4), ("on-few", 4), ("made", 3), ("gone", 1)] {
        sqlx::query("UPDATE flags SET state_since = $1 WHERE name = $2")
            .bind(NOW - days * 24 * 60 * 60 * 1000_i64)
            .bind(name)
            .execute(&mut *test_database::connection(&server.pool).await)
            .await
            .unwrap();
    }
    for device in 1..=4 {
        sqlx::query(
            "INSERT INTO devices (id, first_check_in, last_check_in, firmware_version,
                 declared_flags)
             VALUES ($1, 0, 0, '1.0.0', '[[\"on-most\", false], [\"on-few\", false]]')",
        )
        .bind(format!("d{device}"))
        .execute(&mut *test_database::connection(&server.pool).await)
        .await
        .unwrap();
    }
    for (device, flag) in [
        ("d1", "on-most"),
        ("d2", "on-most"),
        ("d3", "on-most"),
        ("d1", "on-few"),
    ] {
        sqlx::query(
            "INSERT INTO device_flags (device_id, flag, state) VALUES ($1, $2, 'confirmed')",
        )
        .bind(device)
        .bind(flag)
        .execute(&mut *test_database::connection(&server.pool).await)
        .await
        .unwrap();
    }

    let none = server
        .client
        .stale_flags(&StaleCriteria::default())
        .await
        .unwrap();
    let all = server
        .client
        .stale_flags(&StaleCriteria {
            active_days: Some(4),
            kept_days: Some(3),
            dropped_days: Some(1),
            on_at_least: Some(75),
            on_at_most: Some(25),
            not_declared_from: Some("2.0.0".to_owned()),
        })
        .await
        .unwrap();

    assert_eq!(
        none.flags[3],
        StaleFlag {
            name: "on-most".to_owned(),
            state: FlagState::Active,
            state_since: NOW - 4 * 24 * 60 * 60 * 1000,
            age_days: 4,
            devices: 4,
            declaring: 4,
            on: 3,
            on_percent: Some(75),
            versions: vec![DeclaringVersion {
                firmware_version: Some("1.0.0".to_owned()),
                devices: 4,
            }],
            stale: vec![],
        }
    );
    let met: BTreeMap<&str, Vec<&str>> = all
        .flags
        .iter()
        .map(|flag| {
            let met = flag.stale.iter().map(String::as_str).collect();
            (flag.name.as_str(), met)
        })
        .collect();
    assert_eq!(
        met,
        BTreeMap::from([
            ("gone", vec!["age", "not_declared_from"]),
            ("made", vec!["age", "not_declared_from"]),
            ("on-few", vec!["age", "on_at_most", "not_declared_from"]),
            ("on-most", vec!["age", "on_at_least", "not_declared_from"]),
        ])
    );
}

#[tokio::test]
async fn disable_and_enable() {
    let server = Server::start().await;
    server.client.create_flag("dark-mode", "").await.unwrap();
    server
        .client
        .set_flag("dark-mode", Scope::AllDevices, Setting::On)
        .await
        .unwrap();
    assert_eq!(server.client.disable_flag("dark-mode").await, Ok(()));
    assert_eq!(
        server.last().await,
        log("disable_flag", json!({"flag": "dark-mode"}))
    );
    assert_eq!(server.client.enable_flag("dark-mode").await, Ok(()));
    assert_eq!(
        server.last().await,
        log(
            "enable_flag",
            json!({"flag": "dark-mode", "settings_kept": false, "settings_cleared": 1})
        )
    );
}

#[tokio::test]
async fn freeze_and_unfreeze() {
    let server = Server::start().await;
    let client = &server.client;
    client.create_flag("dark-mode", "").await.unwrap();
    let preview = client.preview_flag("dark-mode", &FlagChange::Freeze).await;
    assert_eq!(preview.unwrap().keeps, Some(0));

    let kept = client.freeze_flag("dark-mode").await;
    assert_eq!(kept, Ok(Kept { devices: 0 }));
    assert_eq!(
        server.last().await,
        log("freeze_flag", json!({"flag": "dark-mode", "devices": 0}))
    );
    let frozen = client.flag("dark-mode").await.unwrap().frozen.unwrap();
    assert_eq!(frozen.by, "alice");
    let keeps = DeviceQuery {
        keeps: Some("dark-mode".to_owned()),
        ..DeviceQuery::default()
    };
    let devices = client.find_devices(&keeps).await.unwrap();
    assert_eq!(devices.list.devices, []);

    let preview = client.preview_flag("dark-mode", &FlagChange::Unfreeze);
    assert_eq!(preview.await.unwrap().keeps, Some(0));
    assert_eq!(client.unfreeze_flag("dark-mode").await, Ok(()));
    assert_eq!(
        server.last().await,
        log("unfreeze_flag", json!({"flag": "dark-mode"}))
    );
    let again = client.unfreeze_flag("dark-mode").await;
    assert!(matches!(again, Err(Error::Conflict(_))), "{again:?}");
}

/// IOF-400.
#[tokio::test]
async fn standing_exclusions_are_previewed_added_listed_and_removed_through_the_client() {
    use reqwest::Method;

    let server = Server::start().await;
    let client = &server.client;
    for flag in ["dark-mode", "night-mode"] {
        client.create_flag(flag, "").await.unwrap();
        client
            .set_flag(flag, Scope::AllDevices, Setting::On)
            .await
            .unwrap();
    }
    server.device("pump-3").await;
    sqlx::query(
        "UPDATE devices SET declared_flags = '[[\"dark-mode\",false],[\"night-mode\",false]]'",
    )
    .execute(&mut *test_database::connection(&server.pool).await)
    .await
    .unwrap();
    client
        .set_flag_state("night-mode", FlagState::Kept)
        .await
        .unwrap();
    client.create_group("lab").await.unwrap();
    client
        .set_group_devices("lab", &["pump-3".to_owned()])
        .await
        .unwrap();
    let standing = KeptOff {
        by: "standing".to_owned(),
        group: Some("lab".to_owned()),
        setting: None,
        devices: 1,
    };

    let adding = client
        .preview_standing_exclusion("lab", StandingChange::Add)
        .await
        .unwrap();
    assert_eq!((adding.group.as_str(), adding.devices), ("lab", 1));
    let flags: Vec<(&str, u64, bool)> = adding
        .flags
        .iter()
        .map(|of| (of.flag.as_str(), of.effect.turns_off, of.closed_as_kept))
        .collect();
    assert_eq!(flags, [("dark-mode", 1, false), ("night-mode", 1, true)]);
    assert_eq!(
        adding.flags[0].effect.kept_off_after,
        std::slice::from_ref(&standing)
    );
    let kept = adding.closed_as_kept.unwrap();
    assert_eq!(kept.flags, ["night-mode"]);
    assert!(kept.note.contains("firmware"), "{}", kept.note);
    assert_eq!(
        client
            .standing_exclusions()
            .await
            .unwrap()
            .standing_exclusions,
        []
    );

    let added = client
        .add_standing_exclusion("lab", "the lab runs no new behaviour")
        .await
        .unwrap();
    let expected = StandingExclusion {
        group: "lab".to_owned(),
        why: "the lab runs no new behaviour".to_owned(),
        added_by: "alice".to_owned(),
        added_at: NOW,
        devices: None,
        keeps_open: None,
    };
    assert_eq!(added, expected);
    assert_eq!(
        server.last().await,
        log(
            "add_standing_exclusion",
            json!({"group": "lab", "why": "the lab runs no new behaviour"})
        )
    );
    assert_eq!(
        client.standing_exclusions().await,
        Ok(StandingExclusions {
            // night-mode is closed as kept already, so only dark-mode is kept open.
            standing_exclusions: vec![StandingExclusion {
                devices: Some(1),
                keeps_open: Some(1),
                ..expected
            }],
            devices: Some(1),
        })
    );
    let status = client.flag_status("dark-mode").await.unwrap();
    assert_eq!(status.standing, [standing]);
    let device = client.device("pump-3").await.unwrap();
    assert_eq!(device.standing_exclusion.as_deref(), Some("lab"));
    assert_eq!(device.flags[0].level.as_deref(), Some("standing"));
    round_trips::<StandingExclusions>(
        &server
            .raw(Method::GET, "/v1/standing-exclusions", None)
            .await,
    );
    round_trips::<Device>(&server.raw(Method::GET, "/v1/devices/pump-3", None).await);
    round_trips::<FlagStatus>(
        &server
            .raw(Method::GET, "/v1/flags/dark-mode/status", None)
            .await,
    );
    round_trips::<StandingPreview>(
        &server
            .raw(
                Method::POST,
                "/v1/standing-exclusions/lab/preview",
                Some(json!({"change": "remove"})),
            )
            .await,
    );

    let removing = client
        .preview_standing_exclusion("lab", StandingChange::Remove)
        .await
        .unwrap();
    assert_eq!(removing.flags.len(), 2);
    assert_eq!(removing.flags[0].effect.turns_on, 1);
    assert_eq!(removing.closed_as_kept, None);
    assert_eq!(client.remove_standing_exclusion("lab").await, Ok(()));
    assert_eq!(
        server.last().await,
        log(
            "remove_standing_exclusion",
            json!({"group": "lab", "why": "the lab runs no new behaviour"})
        )
    );
    assert_eq!(
        client
            .standing_exclusions()
            .await
            .unwrap()
            .standing_exclusions,
        []
    );
    let again = client.remove_standing_exclusion("lab").await;
    assert!(matches!(again, Err(Error::NotFound(_))), "{again:?}");
}

/// IOF-400: only a project admin manages standing exclusions.
#[tokio::test]
async fn an_editor_may_list_standing_exclusions_and_not_change_them() {
    let server = Server::start().await;
    server.client.create_group("lab").await.unwrap();
    let created = server
        .client
        .create_key("bob", KeyKind::Operator, Some(Role::Editor))
        .await
        .unwrap();
    let operator = client(&server.url, &created.key);

    let added = operator
        .add_standing_exclusion("lab", "no new behaviour")
        .await;
    let previewed = operator
        .preview_standing_exclusion("lab", StandingChange::Add)
        .await;
    server
        .client
        .add_standing_exclusion("lab", "no new behaviour")
        .await
        .unwrap();
    let removed = operator.remove_standing_exclusion("lab").await;

    for refused in [added.map(|_| ()), previewed.map(|_| ()), removed] {
        let error = refused.unwrap_err();
        assert_eq!(error.status(), Some(403), "{error:?}");
        assert!(
            error.to_string().contains("standing-exclusions.manage"),
            "{error}"
        );
    }
    assert_eq!(
        operator
            .standing_exclusions()
            .await
            .unwrap()
            .standing_exclusions
            .len(),
        1
    );
}

/// The answer, decoded into `T` and written again, is the server's JSON unchanged.
fn round_trips<T: serde::de::DeserializeOwned + serde::Serialize>(raw: &Value) {
    let typed: T = serde_json::from_value(raw.clone()).unwrap();
    assert_eq!(&serde_json::to_value(typed).unwrap(), raw);
}

#[tokio::test]
async fn retry_flag_on_every_device_or_one() {
    let server = Server::start().await;
    server.client.create_flag("dark-mode", "").await.unwrap();
    assert_eq!(
        server.client.retry_flag("dark-mode", None).await,
        Ok(Retried { retried: 0 })
    );
    assert_eq!(
        server.last().await,
        log(
            "retry",
            json!({"flag": "dark-mode", "device": null, "retried": 0})
        )
    );
    server
        .client
        .retry_flag("dark-mode", Some("sensor-17"))
        .await
        .unwrap();
    assert_eq!(
        server.last().await,
        log(
            "retry",
            json!({"flag": "dark-mode", "device": "sensor-17", "retried": 0})
        )
    );
}

#[tokio::test]
async fn import_and_export_a_project() {
    let server = Server::start().await;
    let file = "{\"version\": 1, \"flags\": [\n{\"name\": \"dark-mode\"}]}";
    let nothing = ImportCounts {
        created: 0,
        changed: 0,
        unchanged: 0,
    };
    let detail = json!({"flag": "dark-mode", "name": "dark-mode", "description": ""});
    let preview = server.client.preview_import(file).await.unwrap();
    assert_eq!(preview.digest.len(), 64);
    let expected = Imported {
        summary: ImportSummary {
            fields: nothing.clone(),
            groups: nothing.clone(),
            standing_exclusions: nothing.clone(),
            templates: nothing.clone(),
            flags: ImportCounts {
                created: 1,
                changed: 0,
                unchanged: 0,
            },
            devices: nothing,
        },
        changes: vec![ImportChange {
            line: 2,
            action: "create_flag".to_owned(),
            detail: detail.as_object().unwrap().clone(),
        }],
        warnings: Vec::new(),
        digest: preview.digest.clone(),
    };

    assert_eq!(preview, expected);
    // A flag that nothing sets reaches no device.
    let digest = Some(preview.digest.as_str());
    assert_eq!(
        server.client.count_import(file, digest).await,
        Ok(ImportReach { flags: Vec::new() })
    );
    let changed = server.client.count_import(file, Some("another")).await;
    assert!(matches!(changed, Err(Error::Conflict(_))), "{changed:?}");
    assert_eq!(server.client.flags().await.unwrap().flags, []);
    assert_eq!(server.client.import(file).await, Ok(expected));
    assert_eq!(server.last().await.0, "import");

    let exported = server.client.export().await.unwrap();
    assert!(exported.starts_with("{\n  \"version\": 1,\n"), "{exported}");
    let again = server.client.import(&exported).await.unwrap();
    assert_eq!((again.changes, again.summary.flags.unchanged), (vec![], 1));
    assert_eq!(
        server
            .client
            .import("{\"version\": 1,\n\"flag\": []}")
            .await,
        Err(Error::BadRequest(
            "line 2: the file has no \"flag\": it has version, fields, groups, standing_exclusions, templates, templates_required, flags, devices"
                .to_owned()
        ))
    );
}

#[tokio::test]
async fn preview_each_change_to_a_flag() {
    let server = Server::start().await;
    server.client.create_flag("dark-mode", "").await.unwrap();
    server.client.create_group("beta").await.unwrap();
    let devices = ["sensor-17".to_owned(), "sensor-18".to_owned()];
    server
        .client
        .set_group_devices("beta", &devices)
        .await
        .unwrap();
    server.device("pump-3").await;
    let limits = Limits {
        firmware: vec![FirmwareLimit::Range {
            min: Some("1.0.0".to_owned()),
            max: None,
        }],
        hardware: vec!["A".to_owned()],
    };
    // The one device that has checked in declares nothing, so no change turns it on.
    let none = FlagEffect {
        turns_on: 0,
        turns_off: 0,
        reverted: 0,
        on_trial: 0,
        not_yet_reported: 0,
        declaring: 0,
        versions: vec![],
        kept_off_now: Vec::new(),
        kept_off_after: Vec::new(),
    };
    let counted = |reach: &str, devices, taken: Option<u64>, effect: Option<FlagEffect>| {
        Ok(Preview {
            reach: reach.to_owned(),
            devices: Some(devices),
            picked: taken.map(|taken| Rollout { taken, devices: 1 }),
            effect,
            keeps: None,
            name_stays_taken: None,
        })
    };
    let preview = |reach: &str, devices, taken| counted(reach, devices, taken, Some(none.clone()));
    let retry = |reach: &str, devices| counted(reach, devices, None, None);
    let ending = |name_stays_taken| {
        Ok(Preview {
            reach: "all_devices".to_owned(),
            devices: Some(1),
            picked: None,
            effect: Some(none.clone()),
            keeps: None,
            name_stays_taken,
        })
    };
    let before = server.last().await;
    let set = |scope, setting| FlagChange::Set { scope, setting };

    for (change, answer) in [
        (
            set(Scope::AllDevices, Setting::Percentage(100)),
            preview("all_devices", 1, Some(1)),
        ),
        (
            set(Scope::Group("beta"), Setting::On),
            preview("group", 2, None),
        ),
        (
            set(Scope::Device("sensor-17"), Setting::Off),
            preview("device", 1, None),
        ),
        (FlagChange::Disable, preview("all_devices", 1, None)),
        (FlagChange::Limits(&limits), preview("all_devices", 1, None)),
        (FlagChange::Retry { device: None }, retry("reverted", 0)),
        (
            FlagChange::Retry {
                device: Some("sensor-17"),
            },
            retry("device", 0),
        ),
        (FlagChange::State(FlagState::Kept), ending(None)),
        (FlagChange::State(FlagState::Dropped), ending(None)),
        (FlagChange::State(FlagState::Active), ending(None)),
        (FlagChange::Delete { force: true }, ending(Some(false))),
    ] {
        assert_eq!(
            server.client.preview_flag("dark-mode", &change).await,
            answer,
            "{change:?}"
        );
    }
    assert_eq!(server.last().await, before);

    server.client.disable_flag("dark-mode").await.unwrap();
    assert_eq!(
        server
            .client
            .preview_flag("dark-mode", &FlagChange::Enable)
            .await,
        preview("all_devices", 1, None)
    );
}

#[tokio::test]
async fn create_group_and_set_its_devices() {
    let server = Server::start().await;
    assert_eq!(
        server.client.create_group("beta").await,
        Ok(Group {
            name: "beta".to_owned(),
            created_at: NOW,
        })
    );
    let devices = ["sensor-17".to_owned(), "sensor-18".to_owned()];
    assert_eq!(
        server.client.set_group_devices("beta", &devices).await,
        Ok(())
    );
    assert_eq!(
        server.last().await,
        log(
            "set_group_devices",
            json!({"group": "beta", "devices": ["sensor-17", "sensor-18"]})
        )
    );
}

#[tokio::test]
async fn add_remove_and_list_a_groups_devices() {
    let server = Server::start().await;
    server.client.create_group("beta").await.unwrap();
    server.device("sensor-17").await;
    let devices = ["sensor-17".to_owned(), "unseen".to_owned()];
    assert_eq!(
        server.client.add_group_devices("beta", &devices).await,
        Ok(MemberChanges {
            added: 2,
            removed: 0
        })
    );
    assert_eq!(
        server.last().await,
        log(
            "add_group_devices",
            json!({"group": "beta", "devices": ["sensor-17", "unseen"]})
        )
    );

    let page = Page {
        limit: Some(1),
        ..Page::default()
    };
    let listed = server.client.group_devices("beta", &page).await.unwrap();
    assert_eq!(listed.total, Some(2));
    let [GroupMember { id, device }] = listed.list.devices.as_slice() else {
        panic!("{listed:?}");
    };
    assert_eq!(
        (
            id.as_str(),
            device.as_ref().map(|device| device.id.as_str())
        ),
        ("sensor-17", Some("sensor-17"))
    );
    let rest = Page {
        cursor: listed.next_cursor,
        ..page
    };
    let listed = server.client.group_devices("beta", &rest).await.unwrap();
    let unseen = GroupMember {
        id: "unseen".to_owned(),
        device: None,
    };
    assert_eq!(
        listed.list,
        GroupDevices {
            devices: vec![unseen]
        }
    );

    assert_eq!(
        server
            .client
            .remove_group_devices("beta", &devices[1..])
            .await,
        Ok(MemberChanges {
            added: 0,
            removed: 1
        })
    );
    assert_eq!(
        server.last().await,
        log(
            "remove_group_devices",
            json!({"group": "beta", "devices": ["unseen"]})
        )
    );
}

#[tokio::test]
async fn devices_device_request_report_and_remove_device() {
    let server = Server::start().await;
    server.client.create_flag("dark-mode", "").await.unwrap();
    server
        .client
        .set_flag("dark-mode", Scope::AllDevices, Setting::On)
        .await
        .unwrap();
    server.device("sensor-17").await;
    // A full report's record: the device declares dark-mode and a flag IoF has none for,
    // and reverted dark-mode after a failure.
    sqlx::query(
        "UPDATE devices SET firmware_version = '2.1.0', hardware_revision = 'B',
             protocol_major = 1, protocol_minor = 2, key_ids = '[1, 2]', held_set = 7,
             declared_flags = '[[\"dark-mode\", false], [\"legacy\", true]]'",
    )
    .execute(&mut *test_database::connection(&server.pool).await)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO device_flags (device_id, flag, state, revert_reason, revert_number)
         VALUES ('sensor-17', 'dark-mode', 'reverted', 'failure', 3)",
    )
    .execute(&mut *test_database::connection(&server.pool).await)
    .await
    .unwrap();
    let mut device = Device {
        fields: BTreeMap::new(),
        field_sources: BTreeMap::new(),
        missing_fields: Vec::new(),
        standing_exclusion: None,
        id: "sensor-17".to_owned(),
        first_check_in: 1,
        last_check_in: 2,
        firmware_version: Some("2.1.0".to_owned()),
        hardware_revision: Some("B".to_owned()),
        protocol_version: Some([1, 2]),
        key_ids: Some(vec![1, 2]),
        held_set: Some(7),
        full_report_requested: false,
        refusal: None,
        flags: vec![DeviceFlag {
            name: "dark-mode".to_owned(),
            resolution: "reverted".to_owned(),
            level: None,
            state: Some("reverted".to_owned()),
            waiting_for_restart: false,
            confirmed_by_condition: false,
            revert_reason: Some("failure".to_owned()),
            revert_number: Some(3),
            retry: None,
            pending: false,
        }],
        unknown_flags: vec!["legacy".to_owned()],
    };
    assert_eq!(
        server.client.devices().await,
        Ok(Devices {
            devices: vec![device.clone()],
        })
    );
    assert_eq!(server.client.device("sensor-17").await, Ok(device.clone()));

    assert_eq!(server.client.request_report("sensor-17").await, Ok(()));
    device.full_report_requested = true;
    assert_eq!(server.client.device("sensor-17").await, Ok(device));

    assert_eq!(server.client.delete_device("sensor-17").await, Ok(()));
    assert_eq!(
        server.client.devices().await,
        Ok(Devices { devices: vec![] })
    );
    assert!(matches!(
        server.client.device("sensor-17").await,
        Err(Error::NotFound(_))
    ));
}

#[tokio::test]
async fn a_device_with_every_optional_field_set_is_read_whole() {
    let server = Server::start().await;
    server.populated_device().await;
    let device = Device {
        fields: BTreeMap::new(),
        field_sources: BTreeMap::new(),
        missing_fields: Vec::new(),
        standing_exclusion: None,
        id: "pump-3".to_owned(),
        first_check_in: 1,
        last_check_in: 2,
        firmware_version: Some("3.0.1".to_owned()),
        hardware_revision: Some("C".to_owned()),
        protocol_version: Some([1, 0]),
        key_ids: Some(vec![4]),
        held_set: Some(8),
        full_report_requested: false,
        refusal: Some(Refusal {
            set: 9,
            reason: "too_large".to_owned(),
        }),
        flags: vec![DeviceFlag {
            name: "dark-mode".to_owned(),
            resolution: "on".to_owned(),
            level: Some("all_devices".to_owned()),
            state: Some("reverted".to_owned()),
            waiting_for_restart: true,
            confirmed_by_condition: false,
            revert_reason: Some("reset".to_owned()),
            revert_number: Some(4),
            retry: Some(4),
            pending: true,
        }],
        unknown_flags: vec![],
    };
    assert_eq!(server.client.device("pump-3").await, Ok(device.clone()));
    assert_eq!(
        server.client.devices().await,
        Ok(Devices {
            devices: vec![device],
        })
    );
}

/// Every answer with a body, as the server writes it, is what the client's type holds:
/// the type names every field the server sends, so none is dropped before `iof` prints it.
#[tokio::test]
async fn every_answer_round_trips_the_servers_json() {
    use reqwest::Method;

    /// The answer, decoded into `T` and written again, is the server's JSON unchanged.
    fn round_trips<T: serde::de::DeserializeOwned + serde::Serialize>(raw: &Value) {
        let typed: T = serde_json::from_value(raw.clone()).unwrap();
        assert_eq!(&serde_json::to_value(typed).unwrap(), raw);
    }

    let server = Server::start().await;
    server.populated_device().await;

    let device = server.raw(Method::GET, "/v1/devices/pump-3", None).await;
    assert_eq!(
        serde_json::to_value(server.client.device("pump-3").await.unwrap()).unwrap(),
        device
    );
    let devices = server.raw(Method::GET, "/v1/devices", None).await;
    assert_eq!(
        serde_json::to_value(server.client.devices().await.unwrap()).unwrap(),
        devices
    );
    let change_log = server.raw(Method::GET, "/v1/change-log", None).await;
    assert_eq!(
        serde_json::to_value(server.client.change_log().await.unwrap()).unwrap(),
        change_log
    );

    // A write answers once, so its answer is decoded from the raw call itself.
    let flag = json!({"name": "night-mode", "description": "Dimmer at night"});
    round_trips::<Flag>(&server.raw(Method::POST, "/v1/flags", Some(flag)).await);
    let template = json!({"name": "radio", "settings": {"all_devices": "on"},
        "limits": {"hardware": ["C"]}, "owners": [{"kind": "key", "id": 1}]});
    round_trips::<FlagTemplate>(
        &server
            .raw(Method::POST, "/v1/flag-templates", Some(template))
            .await,
    );
    let from = json!({"name": "from-radio", "template": "radio"});
    round_trips::<FlagDetail>(&server.raw(Method::POST, "/v1/flags", Some(from)).await);
    let templates = server.raw(Method::GET, "/v1/flag-templates", None).await;
    round_trips::<Templates>(&templates);
    let requirement = server
        .raw(Method::GET, "/v1/flag-template-requirement", None)
        .await;
    round_trips::<TemplateRequirement>(&requirement);
    let retry = json!({"device": "pump-3"});
    round_trips::<Retried>(
        &server
            .raw(Method::POST, "/v1/flags/dark-mode/retries", Some(retry))
            .await,
    );
    let group = json!({"name": "pumps"});
    round_trips::<Group>(&server.raw(Method::POST, "/v1/groups", Some(group)).await);
    let key = json!({"name": "bob", "kind": "operator", "role": "viewer"});
    round_trips::<CreatedKey>(&server.raw(Method::POST, "/v1/keys", Some(key)).await);
    server
        .client
        .set_limits(
            "dark-mode",
            &Limits {
                firmware: vec![
                    FirmwareLimit::Exact("3.0.1".to_owned()),
                    FirmwareLimit::Range {
                        min: Some("3.0.0".to_owned()),
                        max: None,
                    },
                ],
                hardware: vec!["C".to_owned()],
            },
        )
        .await
        .unwrap();
    server
        .client
        .set_flag("dark-mode", Scope::Group("pumps"), Setting::Off)
        .await
        .unwrap();
    server
        .client
        .set_flag("dark-mode", Scope::Device("pump-3"), Setting::On)
        .await
        .unwrap();
    server.client.disable_flag("night-mode").await.unwrap();
    server
        .client
        .set_group_devices("pumps", &["pump-3".to_owned()])
        .await
        .unwrap();
    let flags = server.raw(Method::GET, "/v1/flags", None).await;
    assert_eq!(
        serde_json::to_value(server.client.flags().await.unwrap()).unwrap(),
        flags
    );
    let groups = server.raw(Method::GET, "/v1/groups", None).await;
    assert_eq!(
        serde_json::to_value(server.client.groups().await.unwrap()).unwrap(),
        groups
    );
    server.person("Ann").await;
    let people = server.raw(Method::GET, "/v1/people", None).await;
    assert_eq!(
        serde_json::to_value(server.client.people().await.unwrap()).unwrap(),
        people
    );
    let keys = server.raw(Method::GET, "/v1/keys", None).await;
    round_trips::<Keys>(&keys);
    assert_eq!(
        serde_json::to_value(server.client.keys().await.unwrap()).unwrap(),
        keys
    );
}

/// A server that does not say whether a flag is disabled, such as one from before the word
/// was used, is an error: the flag is never taken for one that nobody disabled.
#[tokio::test]
async fn a_flag_that_does_not_say_whether_it_is_disabled_is_not_read() {
    let server = Server::start().await;
    server.populated_device().await;
    let mut flags = server.raw(reqwest::Method::GET, "/v1/flags", None).await;
    let flag = flags["flags"][0].as_object_mut().unwrap();
    assert_eq!(flag.remove("disabled"), Some(Value::Null));

    let error = serde_json::from_value::<FlagDetail>(json!(flag)).unwrap_err();
    assert_eq!(error.to_string(), "missing field `disabled`");
}

#[tokio::test]
async fn flag_and_flag_status_read_one_flag_and_its_devices() {
    let server = Server::start().await;
    server.client.create_flag("dark-mode", "").await.unwrap();
    server.client.create_flag("night-mode", "").await.unwrap();
    server
        .client
        .set_flag("night-mode", Scope::AllDevices, Setting::On)
        .await
        .unwrap();
    server.device("sensor-17").await;
    sqlx::query("UPDATE devices SET declared_flags = '[[\"night-mode\",false]]'")
        .execute(&mut *test_database::connection(&server.pool).await)
        .await
        .unwrap();

    let flag = server.client.flag("night-mode").await.unwrap();
    assert_eq!(
        serde_json::to_value(&flag).unwrap(),
        server
            .raw(reqwest::Method::GET, "/v1/flags/night-mode", None)
            .await
    );
    assert_eq!(flag.name, "night-mode");
    assert_eq!(
        server.client.flag_status("night-mode").await,
        Ok(FlagStatus {
            on_for: 1,
            on_trial: 0,
            confirmed: 0,
            reverted: RevertedCounts {
                devices: 0,
                reset: 0,
                failure: 0,
                lost_contact: 0,
            },
            not_yet_reported: 1,
            turning_off: 0,
            standing: Vec::new(),
        })
    );
    assert!(matches!(
        server.client.flag_status("nothing").await,
        Err(Error::NotFound(_))
    ));
}

#[tokio::test]
async fn create_key_answers_a_key_that_works_until_it_is_revoked() {
    let server = Server::start().await;
    let created = server
        .client
        .create_key("bob", KeyKind::Operator, Some(Role::Viewer))
        .await
        .unwrap();
    assert_eq!(
        (
            created.name.as_str(),
            created.kind.as_str(),
            created.role,
            created.system_admin
        ),
        ("bob", "operator", Some(Role::Viewer), false)
    );
    let bob = client(&server.url, &created.key);
    assert_eq!(bob.devices().await, Ok(Devices { devices: vec![] }));

    assert_eq!(server.client.revoke_key(created.id).await, Ok(()));
    assert_eq!(
        server.last().await,
        log("revoke_key", json!({"id": created.id, "name": "bob"}))
    );
    assert!(matches!(bob.devices().await, Err(Error::Unauthorized(_))));
}

#[tokio::test]
async fn keys_lists_them_and_set_key_access_changes_one() {
    let server = Server::start().await;
    let bob = server
        .client
        .create_key("bob", KeyKind::Operator, Some(Role::ProjectAdmin))
        .await
        .unwrap();

    assert_eq!(
        server.client.set_key_access(bob.id, Role::Editor).await,
        Ok(())
    );
    let Keys { keys } = server.client.keys().await.unwrap();

    assert_eq!(
        keys[1],
        Key {
            id: bob.id,
            name: "bob".to_owned(),
            kind: "operator".to_owned(),
            role: Some(Role::Editor),
            created_by: "alice".to_owned(),
            created_at: NOW,
            revoked_at: None,
            last_used_at: None,
            system_admin: false,
        }
    );
    assert_eq!(
        server.last().await,
        log(
            "set_key_access",
            json!({"id": bob.id, "name": "bob", "role": "editor"})
        )
    );
    let error = client(&server.url, &bob.key).keys().await.unwrap_err();
    assert_eq!(
        error,
        Error::Forbidden(
            "this needs the permission keys.manage, and the key \"bob\" is an editor".to_owned()
        )
    );
}

/// IOF-161: a key and a person are each given any of the three roles of a project.
#[tokio::test]
async fn a_key_and_a_person_are_given_each_role() {
    let server = Server::start().await;
    let ann = server.person("Ann").await;
    let bob = server
        .client
        .create_key("bob", KeyKind::Operator, None)
        .await
        .unwrap_err();
    assert!(matches!(bob, Error::BadRequest(_)), "{bob:?}");

    for role in [Role::Viewer, Role::Editor, Role::ProjectAdmin] {
        let name = format!("key-{}", role.as_str());
        let made = server
            .client
            .create_key(&name, KeyKind::Operator, Some(role))
            .await
            .unwrap();
        server.client.set_key_access(made.id, role).await.unwrap();
        server.client.set_person_access(ann, role).await.unwrap();

        let keys = server.client.keys().await.unwrap().keys;
        let listed = keys.iter().find(|key| key.id == made.id).unwrap();
        let person = &server.client.people().await.unwrap().people[0];
        assert_eq!(
            (made.role, listed.role, person.role),
            (Some(role), Some(role), Some(role))
        );
    }
}

#[tokio::test]
async fn flags_and_groups_list_what_the_server_holds() {
    let server = Server::start().await;
    server
        .client
        .create_flag("dark-mode", "Darker")
        .await
        .unwrap();
    server.client.create_group("pumps").await.unwrap();
    server
        .client
        .set_group_devices("pumps", &["pump-3".to_owned()])
        .await
        .unwrap();
    server
        .client
        .set_flag("dark-mode", Scope::Group("pumps"), Setting::On)
        .await
        .unwrap();

    assert_eq!(
        server.client.flags().await,
        Ok(Flags {
            flags: vec![FlagDetail {
                fields: BTreeMap::new(),
                template: None,
                attachments: Vec::new(),
                name: "dark-mode".to_owned(),
                description: "Darker".to_owned(),
                created_at: NOW,
                state: FlagState::Active,
                state_since: NOW,
                disabled: None,
                frozen: None,
                limits: ListedLimits {
                    firmware: vec![],
                    hardware: vec![],
                },
                settings: Settings {
                    all_devices: None,
                    groups: [("pumps".to_owned(), "on".to_owned())].into(),
                    devices: Default::default(),
                },
                counts: None,
                rollouts: None,
                group_sizes: None,
                last_change: server.client.change_log().await.unwrap().entries.pop(),
                owners: vec![Owner {
                    kind: "key".to_owned(),
                    id: 1,
                    name: "alice".to_owned(),
                }],
                owned: true,
            }],
        })
    );
    assert_eq!(
        server.client.groups().await,
        Ok(Groups {
            groups: vec![GroupDetail {
                terms: BTreeMap::new(),
                conditions: Vec::new(),
                any: false,
                name: "pumps".to_owned(),
                created_at: NOW,
                devices: vec!["pump-3".to_owned()],
                made_by: None,
            }],
        })
    );
}

#[tokio::test]
async fn people_lists_them_and_set_person_access_changes_one() {
    let server = Server::start().await;
    let ann = server.person("Ann").await;

    assert_eq!(
        server.client.set_person_access(ann, Role::Editor).await,
        Ok(())
    );

    assert_eq!(
        server.client.people().await,
        Ok(People {
            people: vec![Person {
                id: ann,
                issuer: "https://id.example".to_owned(),
                subject: "sub-Ann".to_owned(),
                name: "Ann".to_owned(),
                role: Some(Role::Editor),
                system_admin: false,
                access_from: "iof".to_owned(),
                first_sign_in: NOW,
                last_sign_in: NOW,
            }],
        })
    );
    assert_eq!(
        server.last().await,
        log(
            "set_person_access",
            json!({"id": ann, "name": "Ann", "role": "editor"})
        )
    );
}

#[tokio::test]
async fn a_connector_key_is_forbidden() {
    let server = Server::start().await;
    let CreatedKey { key, kind, .. } = server
        .client
        .create_key("bridge", KeyKind::Connector, None)
        .await
        .unwrap();
    assert_eq!(kind, "connector");
    let error = client(&server.url, &key).devices().await.unwrap_err();
    assert!(matches!(error, Error::Forbidden(_)), "{error:?}");
    assert_eq!(error.status(), Some(403));
}

#[tokio::test]
async fn change_log_lists_every_change_oldest_first() {
    let server = Server::start().await;
    server.client.create_flag("dark-mode", "").await.unwrap();
    server.client.disable_flag("dark-mode").await.unwrap();
    let ChangeLog { entries } = server.client.change_log().await.unwrap();
    assert_eq!(
        entries,
        [
            Entry {
                id: 1,
                at: NOW,
                by: "alice".to_owned(),
                by_kind: "key".to_owned(),
                by_id: Some(1),
                action: "create_flag".to_owned(),
                detail: json!({"name": "dark-mode", "description": "", "created_at": NOW}),
            },
            Entry {
                id: 2,
                at: NOW,
                by: "alice".to_owned(),
                by_kind: "key".to_owned(),
                by_id: Some(1),
                action: "disable_flag".to_owned(),
                detail: json!({"flag": "dark-mode"}),
            },
        ]
    );
}

#[tokio::test]
async fn openapi_answers_the_servers_document() {
    let server = Server::start().await;
    assert_eq!(
        server.client.openapi().await,
        Ok(serde_json::from_str::<Value>(api::OPENAPI).unwrap())
    );
}

#[tokio::test]
async fn a_name_is_sent_as_one_path_segment() {
    let server = Server::start().await;
    server.client.create_flag("a/b ?#", "").await.unwrap();
    server.client.disable_flag("a/b ?#").await.unwrap();
    assert_eq!(
        server.last().await,
        log("disable_flag", json!({"flag": "a/b ?#"}))
    );
}

/// A URL drops a path segment of `.`, climbs out of `..`, and strips a tab, line feed or
/// carriage return, so the call would reach another name or route. Such a name is refused
/// before anything is called.
#[tokio::test]
async fn a_name_a_url_would_change_is_refused_and_reaches_no_route() {
    let server = Server::start().await;
    server.client.create_flag("disable", "").await.unwrap();
    server.client.create_flag("dark-mode", "").await.unwrap();
    for name in ["..", ".", ".\t.", "..\n", "\r.", "\t.", "dark\t-mode"] {
        server.client.create_flag(name, "").await.unwrap();
    }
    let before = server.client.change_log().await.unwrap();
    for name in ["..", ".", ".\t.", "..\n", "\r.", "dark\t-mode"] {
        assert_eq!(
            server.client.disable_flag(name).await,
            Err(Error::InvalidRequest(format!(
                "the name {name:?} cannot be sent in a URL path"
            ))),
            "{name:?}"
        );
    }
    assert!(matches!(
        server.client.device("\t.").await,
        Err(Error::InvalidRequest(_))
    ));
    assert_eq!(server.client.change_log().await.unwrap(), before);
}

#[tokio::test]
async fn a_server_url_that_is_not_http_is_refused() {
    let result = Client::new("ftp://example.net", "k", Duration::ZERO, Duration::ZERO);
    assert_eq!(
        result.err(),
        Some(Error::InvalidRequest(
            "the server URL \"ftp://example.net\" is not an http or https URL".to_owned()
        ))
    );
}

#[tokio::test]
async fn add_owner_and_remove_owner_change_a_flags_owners() {
    let server = Server::start().await;
    server.client.create_flag("dark-mode", "").await.unwrap();
    let team = server.client.create_team("radio", None).await.unwrap();
    let owner = Party {
        kind: PartyKind::Team,
        id: team.id,
    };

    assert_eq!(server.client.add_owner("dark-mode", owner).await, Ok(()));
    let alice = Party {
        kind: PartyKind::Key,
        id: 1,
    };
    assert_eq!(server.client.remove_owner("dark-mode", alice).await, Ok(()));

    let Flags { flags } = server.client.flags().await.unwrap();
    assert_eq!(
        flags[0].owners,
        [Owner {
            kind: "team".to_owned(),
            id: team.id,
            name: "radio".to_owned(),
        }]
    );
    assert!(!flags[0].owned);
}

#[tokio::test]
async fn teams_are_made_renamed_given_members_listed_and_removed() {
    let server = Server::start().await;
    let ann = server.person("Ann").await;
    let made = server
        .client
        .create_team("radio", Some("radio-devs"))
        .await
        .unwrap();
    assert_eq!(
        made,
        Team {
            id: made.id,
            name: "radio".to_owned(),
            provider_group: Some("radio-devs".to_owned()),
            members: vec![],
        }
    );
    assert_eq!(
        server
            .client
            .edit_team(made.id, "modem", TeamLink::Unlink)
            .await,
        Ok(())
    );
    let members = [
        Party {
            kind: PartyKind::Key,
            id: 1,
        },
        Party {
            kind: PartyKind::Person,
            id: ann,
        },
    ];
    assert_eq!(
        server.client.set_team_members(made.id, &members).await,
        Ok(())
    );
    let member = |kind: &str, id, name: &str| Member {
        kind: kind.to_owned(),
        id,
        name: name.to_owned(),
        by_hand: true,
        from_provider: false,
    };
    assert_eq!(
        server.client.teams().await,
        Ok(Teams {
            teams: vec![Team {
                id: made.id,
                name: "modem".to_owned(),
                provider_group: None,
                members: vec![member("key", 1, "alice"), member("person", ann, "Ann")],
            }],
        })
    );

    assert_eq!(server.client.delete_team(made.id).await, Ok(()));
    assert_eq!(server.client.teams().await, Ok(Teams { teams: vec![] }));
}

// Projects: IOF-194. See design/projects.md.

impl Server {
    /// A new system admin key named `name`.
    async fn admin(&self, name: &str) -> String {
        let mut connection = test_database::fixture(&self.pool).await;
        let (_, token) = keys::create_system_admin(&mut connection, name, "test", 0)
            .await
            .unwrap();
        connection.commit().await.unwrap();
        token
    }

    async fn root(&self) -> Client {
        client(&self.url, &self.admin("root").await)
    }
}

#[tokio::test]
async fn a_system_admin_creates_a_project_and_acts_in_it() {
    let server = Server::start().await;
    let root = server.root().await;
    server.client.create_flag("new_ui", "").await.unwrap();

    let created = root.create_project("lab").await.unwrap();
    let lab = client(&server.url, &server.admin("lab-root").await)
        .in_project("lab")
        .unwrap();
    lab.create_flag("new_ui", "").await.unwrap();
    lab.disable_flag("new_ui").await.unwrap();

    assert_eq!(
        created,
        Project {
            name: "lab".to_owned(),
            created_at: NOW,
            default: false,
        }
    );
    let names: Vec<String> = root
        .projects()
        .await
        .unwrap()
        .projects
        .into_iter()
        .map(|project| project.name)
        .collect();
    assert_eq!(names, ["default", "lab"]);
    assert_eq!(
        lab.project().await.unwrap(),
        ProjectDetail {
            name: "lab".to_owned(),
            created_at: NOW,
            signer: None,
        }
    );
    assert!(lab.flags().await.unwrap().flags[0].disabled.is_some());
    assert!(
        server.client.flags().await.unwrap().flags[0]
            .disabled
            .is_none()
    );
    let log = root.install_change_log().await.unwrap();
    assert_eq!(log.entries[0].action, "create_project");
}

#[tokio::test]
async fn a_system_admin_renames_a_project_and_it_keeps_what_it_holds() {
    let server = Server::start().await;
    let key = server.admin("root").await;
    let root = client(&server.url, &key);
    root.create_project("demo").await.unwrap();
    let demo = client(&server.url, &key).in_project("demo").unwrap();
    demo.create_flag("new_ui", "").await.unwrap();

    let renamed = root.rename_project("demo", "prod").await.unwrap();

    assert_eq!(
        renamed,
        Project {
            name: "prod".to_owned(),
            created_at: NOW,
            default: false,
        }
    );
    let prod = client(&server.url, &key).in_project("prod").unwrap();
    assert_eq!(prod.flags().await.unwrap().flags[0].name, "new_ui");
    let log = root.install_change_log().await.unwrap();
    assert_eq!(log.entries.last().unwrap().action, "rename_project");
    // The default project is renamed too, and stays the default.
    let main = root.rename_project("default", "main").await.unwrap();
    assert!(main.default, "{main:?}");
}

#[tokio::test]
async fn system_admins_are_made_through_the_client_and_nobody_else_may() {
    let server = Server::start().await;
    let root = server.root().await;
    let ann = server.person("Ann").await;

    let refused = server.client.set_system_admin(ann, true).await;
    root.set_system_admin(ann, true).await.unwrap();

    assert_eq!(
        refused,
        Err(Error::Forbidden(
            "this needs a system admin, and the key \"alice\" is not one".to_owned()
        ))
    );
    let person = &root.people().await.unwrap().people[0];
    assert!(person.system_admin);
    assert_eq!(person.role, Some(Role::ProjectAdmin));
}

#[tokio::test]
async fn a_key_of_one_project_is_refused_another_through_the_client() {
    let server = Server::start().await;
    server.root().await.create_project("lab").await.unwrap();

    let alice = client(&server.url, &server.key).in_project("lab").unwrap();
    let read = alice.flags().await;
    let changed = alice.create_flag("sneaky", "").await;

    let refused = Error::Forbidden(
        "this needs access to the project \"lab\", and the key \"alice\" belongs to the project \
         \"default\""
            .to_owned(),
    );
    assert_eq!(read, Err(refused.clone()));
    assert_eq!(changed, Err(refused));
}

#[test]
fn a_project_name_no_header_can_carry_is_refused_before_any_call() {
    let refused = client("http://127.0.0.1:1", "key").in_project("a\nb");

    assert!(matches!(refused, Err(Error::InvalidRequest(_))));
}

#[tokio::test]
async fn webhooks_are_registered_changed_listed_and_removed_through_the_client() {
    let server = Server::start().await;
    let client = &server.client;

    let made = client
        .create_webhook("https://hooks.example/a", &["flag.disabled".to_owned()])
        .await
        .unwrap();
    client
        .edit_webhook(
            made.id,
            "https://hooks.example/b",
            &["flag.created".to_owned()],
        )
        .await
        .unwrap();
    client.create_flag("dark-mode", "").await.unwrap();
    let listed = client.webhooks().await.unwrap();
    let deliveries = client.webhook_deliveries(made.id).await.unwrap().deliveries;
    client.delete_webhook(made.id).await.unwrap();

    assert!(made.secret.starts_with("whsec_"));
    assert_eq!(made.events, ["flag.disabled"]);
    assert_eq!(
        listed.webhooks,
        [Webhook {
            id: made.id,
            url: "https://hooks.example/b".to_owned(),
            events: vec!["flag.created".to_owned()],
            created_at: NOW,
        }]
    );
    assert!(deliveries[0].event_id.starts_with("evt_"));
    assert_eq!(
        deliveries,
        [Delivery {
            event_id: deliveries[0].event_id.clone(),
            event_type: "flag.created".to_owned(),
            state: "pending".to_owned(),
            attempts: 0,
            created_at: NOW,
            last_attempt_at: None,
            next_attempt_at: Some(NOW),
            response_status: None,
            error: None,
        }]
    );
    assert_eq!(client.webhooks().await.unwrap().webhooks, []);
    assert_eq!(
        client.webhook_deliveries(made.id).await.map(|_| ()),
        Err(Error::NotFound(format!(
            "no webhook has the ID {}",
            made.id
        )))
    );
}

#[tokio::test]
async fn decision_hooks_are_registered_changed_listed_and_removed_through_the_client() {
    let server = Server::start().await;
    let client = &server.client;

    let made = client
        .create_decision_hook("https://decide.example/a", 2000, OnNoAnswer::Deny)
        .await
        .unwrap();
    client
        .edit_decision_hook(made.id, "https://decide.example/b", 500, OnNoAnswer::Allow)
        .await
        .unwrap();
    let listed = client.decision_hooks().await.unwrap();
    client.delete_decision_hook(made.id).await.unwrap();

    assert!(made.secret.starts_with("whsec_"));
    assert_eq!(
        (made.timeout_ms, made.on_no_answer),
        (2000, OnNoAnswer::Deny)
    );
    assert_eq!(
        listed.hooks,
        [DecisionHook {
            id: made.id,
            url: "https://decide.example/b".to_owned(),
            timeout_ms: 500,
            on_no_answer: OnNoAnswer::Allow,
            created_at: made.created_at,
        }]
    );
    assert_eq!(client.decision_hooks().await.unwrap().hooks, []);
}

#[tokio::test]
async fn request_calls_any_route() {
    let server = Server::start().await;
    let created = server
        .client
        .request("POST", &["flags"], &[], None, Some(json!({"name": "a b"})))
        .await
        .unwrap();
    assert_eq!(
        created,
        (
            201,
            Some(json!({"name": "a b", "description": "", "created_at": NOW}))
        )
    );
    let disabled = server
        .client
        .request("PUT", &["flags", "a b", "disable"], &[], None, None)
        .await
        .unwrap();
    assert_eq!(disabled, (204, None));
}

#[tokio::test]
async fn request_sends_its_query_and_its_project_in_place_of_the_clients() {
    let stand_in = wiremock::MockServer::start().await;
    wiremock::Mock::given(wiremock::matchers::any())
        .respond_with(wiremock::ResponseTemplate::new(200))
        .mount(&stand_in)
        .await;
    let client = client(&stand_in.uri(), "any").in_project("pump").unwrap();
    let query = [("q".to_owned(), "a b&c".to_owned())];
    for (query, project) in [(&query[..], Some("sensor")), (&[], None)] {
        client
            .request("GET", &["flags"], query, project, None)
            .await
            .unwrap();
    }

    let sent: Vec<(Option<String>, String)> = stand_in
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .map(|request| {
            let query = request.url.query().map(str::to_owned);
            let project = request.headers["IoF-Project"].to_str().unwrap();
            (query, project.to_owned())
        })
        .collect();
    assert_eq!(
        sent,
        [
            (Some("q=a+b%26c".to_owned()), "sensor".to_owned()),
            (None, "pump".to_owned()),
        ]
    );
}

#[tokio::test]
async fn request_answers_a_refusal_with_its_status_and_sentence() {
    let server = Server::start().await;
    let answer = server
        .client
        .request("GET", &["flags"], &[], Some("sensor"), None)
        .await
        .unwrap();
    assert_eq!(answer.0, 403);
    let sentence = answer.1.unwrap()["error"].as_str().unwrap().to_owned();
    assert!(sentence.contains("sensor"), "{sentence}");
}

#[tokio::test]
async fn request_refuses_what_cannot_be_sent() {
    let server = Server::start().await;
    for (method, path, project) in [
        ("NOT A METHOD", vec!["flags"], None),
        ("DELETE", vec!["flags", ".."], None),
        ("GET", vec!["flags"], Some("a\nb")),
    ] {
        let refused = server
            .client
            .request(method, &path, &[], project, None)
            .await;
        assert!(
            matches!(refused, Err(Error::InvalidRequest(_))),
            "{method} {path:?}: {refused:?}"
        );
    }
}

#[tokio::test]
async fn fields_are_defined_set_matched_and_removed() {
    let server = Server::start().await;
    let client = &server.client;
    client.create_flag("dark-mode", "").await.unwrap();
    server.device("pump-3").await;
    client.create_group("north").await.unwrap();
    let oslo = BTreeMap::from([("site".to_owned(), "oslo".to_owned())]);
    let ticket = BTreeMap::from([("ticket".to_owned(), "12".to_owned())]);

    assert_eq!(
        client.create_field(FieldTarget::Device, "site").await,
        Ok(Field {
            on: "device".to_owned(),
            name: "site".to_owned(),
            version: false,
            reported: false,
            connector: false,
            plugin: false,
            must_be_known: None,
            makes_groups: false,
            max_groups: None,
            choices: None,
        })
    );
    client
        .create_field(FieldTarget::Flag, "ticket")
        .await
        .unwrap();
    assert_eq!(
        client.fields().await,
        Ok(FieldDefinitions {
            device: vec!["site".to_owned()],
            flag: vec!["ticket".to_owned()],
            versions: Vec::new(),
            reported: Vec::new(),
            connector: Vec::new(),
            plugin: Vec::new(),
            must_be_known: Vec::new(),
            makes_groups: BTreeMap::new(),
            choices: FieldChoices::default(),
        })
    );
    assert_eq!(client.set_device_fields("pump-3", &oslo).await, Ok(()));
    assert_eq!(client.set_flag_fields("dark-mode", &ticket).await, Ok(()));
    assert_eq!(client.set_group_match("north", &oslo).await, Ok(()));

    assert_eq!(client.device("pump-3").await.unwrap().fields, oslo);
    assert_eq!(client.flags().await.unwrap().flags[0].fields, ticket);
    let group = client.groups().await.unwrap().groups.remove(0);
    assert_eq!(
        (group.terms, group.devices),
        (oslo, vec!["pump-3".to_owned()])
    );

    assert_eq!(
        client.set_group_match("north", &BTreeMap::new()).await,
        Ok(())
    );
    assert_eq!(
        client.delete_field(FieldTarget::Device, "site").await,
        Ok(())
    );
    assert_eq!(
        server.last().await,
        log(
            "delete_field",
            json!({"on": "device", "name": "site", "values_removed": 1})
        )
    );
}

/// An edit that gives a field these choices.
fn choosing(choices: &[String]) -> FieldEdit {
    FieldEdit {
        choices: Some(choices.to_vec()),
        ..FieldEdit::default()
    }
}

/// IOF-407: every part of a field is edited, and what the edit does is counted first.
#[tokio::test]
async fn a_field_is_previewed_and_edited_through_the_client() {
    let server = Server::start().await;
    let client = &server.client;
    server.device("pump-3").await;
    let tier = client.create_field(FieldTarget::Device, "tier").await;
    let vip = BTreeMap::from([("tier".to_owned(), "vip".to_owned())]);
    client.set_device_fields("pump-3", &vip).await.unwrap();

    let edit = FieldEdit {
        name: Some("plan".to_owned()),
        version: Some(true),
        connector: Some(true),
        must_be_known: Some(true),
        makes_groups: Some(true),
        max_groups: Some(Some(4)),
        ..FieldEdit::default()
    };
    let counted = client.preview_field(FieldTarget::Device, "tier", &edit);
    assert_eq!(
        counted.await,
        Ok(FieldPreview {
            devices_without_value: 0,
            devices: 0,
            flags: Vec::new(),
        })
    );
    assert_eq!(client.fields().await.unwrap().device, ["tier"]);
    let edited = client.edit_field(FieldTarget::Device, "tier", &edit);
    assert_eq!(edited.await, Ok(()));
    let after = Field {
        name: "plan".to_owned(),
        version: true,
        connector: true,
        must_be_known: Some(true),
        makes_groups: true,
        max_groups: Some(4),
        ..tier.clone().unwrap()
    };
    assert_eq!(
        server.last().await,
        log(
            "edit_field",
            json!({"on": "device", "name": "tier", "before": tier.unwrap(), "after": after})
        )
    );
    let sources = client.device("pump-3").await.unwrap().field_sources;
    assert_eq!(sources["plan"].source, "connector");
    assert_eq!(sources["plan"].given_by.as_deref(), Some("operator"));

    // No limit is told from a limit left as it is.
    let unlimited = FieldEdit {
        max_groups: Some(None),
        ..FieldEdit::default()
    };
    let edited = client.edit_field(FieldTarget::Device, "plan", &unlimited);
    assert_eq!(edited.await, Ok(()));
    assert_eq!(
        client.fields().await.unwrap().makes_groups["plan"],
        GroupLimit { max_groups: None }
    );

    // An edit made from a read that is not the field as it is now is refused.
    let stale = FieldEdit {
        max_groups: Some(Some(3)),
        was: Some(Box::new(FieldEdit {
            max_groups: Some(Some(25)),
            ..FieldEdit::default()
        })),
        ..FieldEdit::default()
    };
    let edited = client.edit_field(FieldTarget::Device, "plan", &stale).await;
    assert!(
        matches!(&edited, Err(Error::Conflict(why)) if why.contains("changed since")),
        "{edited:?}"
    );
}

/// IOF-401: a field's choices are given at its definition and later, listed, and refuse a
/// value outside them, and a list over values outside it is refused naming them.
#[tokio::test]
async fn a_fields_choices_are_given_listed_changed_and_taken_off_through_the_client() {
    let server = Server::start().await;
    let client = &server.client;
    server.device("pump-3").await;
    let tiers = ["standard".to_owned(), "vip".to_owned()];

    let created = client
        .create_field_with_choices(FieldTarget::Device, "tier", false, false, &tiers)
        .await
        .unwrap();
    assert_eq!(created.choices, Some(tiers.to_vec()));
    client
        .create_field(FieldTarget::Flag, "state")
        .await
        .unwrap();
    let states = ["open".to_owned(), "done".to_owned()];
    assert_eq!(
        client
            .edit_field(FieldTarget::Flag, "state", &choosing(&states))
            .await,
        Ok(())
    );
    assert_eq!(
        client.fields().await.unwrap().choices,
        FieldChoices {
            device: BTreeMap::from([("tier".to_owned(), tiers.to_vec())]),
            flag: BTreeMap::from([("state".to_owned(), states.to_vec())]),
        }
    );
    assert_eq!(
        server.last().await,
        log(
            "edit_field",
            json!({"on": "flag", "name": "state",
                   "before": {"on": "flag", "name": "state"},
                   "after": {"on": "flag", "name": "state", "choices": ["open", "done"]}})
        )
    );

    let gold = BTreeMap::from([("tier".to_owned(), "gold".to_owned())]);
    assert_eq!(
        client.set_device_fields("pump-3", &gold).await,
        Err(Error::BadRequest(
            "\"gold\" is not one of the choices of the field \"tier\": \"standard\", \"vip\""
                .to_owned()
        ))
    );
    let vip = BTreeMap::from([("tier".to_owned(), "vip".to_owned())]);
    client.set_device_fields("pump-3", &vip).await.unwrap();
    assert_eq!(
        client
            .edit_field(FieldTarget::Device, "tier", &choosing(&tiers[..1]))
            .await,
        Err(Error::Conflict(
            "the device field \"tier\" has values outside these choices: \"vip\"; change them \
             first"
                .to_owned()
        ))
    );
    assert_eq!(
        client
            .edit_field(FieldTarget::Device, "tier", &choosing(&[]))
            .await,
        Ok(())
    );
    assert_eq!(client.set_device_fields("pump-3", &gold).await, Ok(()));
    assert_eq!(
        client.fields().await.unwrap().choices.device,
        BTreeMap::new()
    );
}

#[tokio::test]
async fn conditions_and_a_version_field_are_set_and_read_through_the_client() {
    let server = Server::start().await;
    let client = &server.client;
    client.create_group("north").await.unwrap();

    assert_eq!(
        client.create_version_field("modem").await,
        Ok(Field {
            on: "device".to_owned(),
            name: "modem".to_owned(),
            version: true,
            reported: false,
            connector: false,
            plugin: false,
            must_be_known: None,
            makes_groups: false,
            max_groups: None,
            choices: None,
        })
    );
    assert_eq!(client.fields().await.unwrap().versions, ["modem"]);
    let line = |line: &str| Condition::Line(line.to_owned());
    assert_eq!(
        client
            .set_group_conditions(
                "north",
                &[line("modem range 1.0.0..2.0.0"), line("modem not in 1.5.0")],
                true,
            )
            .await,
        Ok(())
    );

    let group = client.groups().await.unwrap().groups.remove(0);
    let range = Condition::Parts {
        field: "modem".to_owned(),
        op: "range".to_owned(),
        value: None,
        values: None,
        min: Some("1.0.0".to_owned()),
        max: Some("2.0.0".to_owned()),
    };
    let left_out = Condition::Parts {
        field: "modem".to_owned(),
        op: "not_in".to_owned(),
        value: None,
        values: Some(vec!["1.5.0".to_owned()]),
        min: None,
        max: None,
    };
    assert_eq!(
        (group.terms, group.conditions, group.any),
        (BTreeMap::new(), vec![range, left_out], true)
    );
}

#[tokio::test]
async fn a_prefix_condition_is_set_and_read_through_the_client() {
    let server = Server::start().await;
    let client = &server.client;
    client
        .create_field(FieldTarget::Device, "database")
        .await
        .unwrap();
    for (device, database) in [
        ("pump-1", Some("ups_eu")),
        ("pump-2", Some("upsx")),
        ("pump-3", Some("UPS_EU")),
        ("pump-4", Some("1FT")),
        ("pump-5", None),
    ] {
        server.device(device).await;
        if let Some(database) = database {
            let fields = BTreeMap::from([("database".to_owned(), database.to_owned())]);
            client.set_device_fields(device, &fields).await.unwrap();
        }
    }
    client.create_group("ups").await.unwrap();

    assert_eq!(
        client
            .set_group_conditions(
                "ups",
                &[Condition::Line("database^=ups_,1FT".to_owned())],
                false,
            )
            .await,
        Ok(())
    );

    let group = client.groups().await.unwrap().groups.remove(0);
    let prefixes = Condition::Parts {
        field: "database".to_owned(),
        op: "starts_with".to_owned(),
        value: None,
        values: Some(vec!["ups_".to_owned(), "1FT".to_owned()]),
        min: None,
        max: None,
    };
    assert_eq!(
        (group.conditions, group.devices),
        (
            vec![prefixes],
            vec!["pump-1".to_owned(), "pump-4".to_owned()]
        )
    );
}

#[tokio::test]
async fn plugins_are_installed_granted_set_listed_and_removed_through_the_client() {
    let server = Server::start().await;
    server.client.create_flag("dark-mode", "").await.unwrap();
    let mut connection = test_database::fixture(&server.pool).await;
    let (_, root) = keys::create_system_admin(&mut connection, "root", "test", NOW)
        .await
        .unwrap();
    connection.commit().await.unwrap();
    let admin = client(&server.url, &root);
    let refused = server.client.plugins().await.unwrap_err();
    assert_eq!(refused.status(), Some(403));

    let made = admin
        .install_plugin(
            Some("watch"),
            &component("example"),
            Some(33_554_432),
            Some(60_000),
        )
        .await
        .unwrap();
    assert_eq!((made.state.as_str(), made.enabled), ("off", false));
    let grant = PluginGrant {
        projects: vec!["default".to_owned()],
        role: Some(Role::Editor),
        events: vec!["flag.disabled".to_owned()],
        decision_hook: Some(PluginHook {
            on_no_answer: OnNoAnswer::Allow,
        }),
        field_source: Some(PluginFieldSource {
            timeout_ms: 800,
            max_concurrent: 4,
        }),
        ..PluginGrant::default()
    };
    admin.set_plugin_grant("watch", &grant).await.unwrap();
    admin
        .set_plugin_limits("watch", Some(16_777_216), Some(500))
        .await
        .unwrap();
    let settings = BTreeMap::from([("group".to_owned(), "beta".to_owned())]);
    admin.set_plugin_settings("watch", &settings).await.unwrap();
    admin.set_plugin_enabled("watch", true).await.unwrap();

    let shown = admin.plugin("watch").await.unwrap();
    assert_eq!(shown.grant, grant);
    assert_eq!(shown.settings, settings);
    assert_eq!(
        (
            shown.memory_bytes,
            shown.call_timeout_ms,
            shown.state.as_str()
        ),
        (16_777_216, 500, "running")
    );
    assert_eq!(shown.settings_schema[0].name, "group");
    assert_eq!(
        admin.plugins().await.unwrap().plugins,
        std::slice::from_ref(&shown)
    );

    let owner = Party {
        kind: PartyKind::Plugin,
        id: shown.id,
    };
    server.client.add_owner("dark-mode", owner).await.unwrap();
    let Flags { flags } = server.client.flags().await.unwrap();
    assert!(flags[0].owners.contains(&Owner {
        kind: "plugin".to_owned(),
        id: shown.id,
        name: "watch".to_owned(),
    }));

    admin.delete_plugin("watch").await.unwrap();
    assert_eq!(admin.plugins().await.unwrap().plugins, []);
}

#[tokio::test]
async fn publishers_are_trusted_and_removed_and_a_source_is_refused_through_the_client() {
    use iof_client::{RemovedPublisher, publisher_fingerprint};

    let server = Server::start().await;
    let mut connection = test_database::fixture(&server.pool).await;
    let (_, root) = keys::create_system_admin(&mut connection, "root", "test", NOW)
        .await
        .unwrap();
    connection.commit().await.unwrap();
    let admin = client(&server.url, &root);
    let key = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
    let fingerprint = publisher_fingerprint(key).unwrap();
    assert_eq!(publisher_fingerprint("RWQ="), None);

    let added = admin
        .add_publisher("acme", key, &fingerprint)
        .await
        .unwrap();
    assert_eq!(added.fingerprint, fingerprint);
    assert_eq!(admin.publishers().await.unwrap().publishers, [added]);
    assert_eq!(
        admin.remove_publisher("acme").await,
        Ok(RemovedPublisher {
            plugins: Vec::new()
        })
    );

    let refused = admin
        .install_plugin_from(None, "http://example.invalid/p.wasm", None, None, None)
        .await
        .unwrap_err();
    assert!(
        refused.to_string().contains("only an https URL"),
        "{refused}"
    );
    let refused = admin
        .install_signed_plugin(None, b"x", "junk", None, None)
        .await
        .unwrap_err();
    assert!(refused.to_string().contains("bad signature"), "{refused}");
    let refused = admin.upgrade_plugin("nothing", None).await.unwrap_err();
    assert!(
        refused
            .to_string()
            .contains("no plugin is named \"nothing\""),
        "{refused}"
    );
}

#[tokio::test]
async fn a_reported_fields_source_and_time_are_shown() {
    let server = Server::start().await;
    server.device("d1").await;
    for statement in [
        "INSERT INTO field_definitions (project, target, name, reported, created_at)
         VALUES ('default', 'device', 'channel', 1, 0), ('default', 'device', 'site', 0, 0)",
        "INSERT INTO device_fields (project, device_id, name, value, set_at)
         VALUES ('default', 'd1', 'channel', 'beta', 7), ('default', 'd1', 'site', 'oslo', 9)",
    ] {
        sqlx::query(statement)
            .execute(&mut *test_database::connection(&server.pool).await)
            .await
            .unwrap();
    }

    let device = server.client.device("d1").await.unwrap();
    let sources: Vec<_> = device
        .field_sources
        .iter()
        .map(|(name, from)| (name.as_str(), from.source.as_str(), from.at))
        .collect();
    assert_eq!(
        sources,
        [
            ("channel", "device", Some(7)),
            ("site", "operator", Some(9))
        ]
    );
}

#[tokio::test]
async fn a_field_devices_report_is_defined_and_listed_through_the_client() {
    let server = Server::start().await;
    let client = &server.client;

    assert_eq!(
        client.create_reported_field("modem", true).await,
        Ok(Field {
            on: "device".to_owned(),
            name: "modem".to_owned(),
            version: true,
            reported: true,
            connector: false,
            plugin: false,
            must_be_known: None,
            makes_groups: false,
            max_groups: None,
            choices: None,
        })
    );
    assert_eq!(client.fields().await.unwrap().reported, ["modem"]);
}

#[tokio::test]
async fn a_field_that_must_be_known_is_defined_listed_and_named_where_missing() {
    let server = Server::start().await;
    server.device("d1").await;
    let client = &server.client;

    assert_eq!(
        client
            .create_must_be_known_field("tier", false, false)
            .await,
        Ok(Field {
            on: "device".to_owned(),
            name: "tier".to_owned(),
            version: false,
            reported: false,
            connector: false,
            plugin: false,
            must_be_known: Some(true),
            makes_groups: false,
            max_groups: None,
            choices: None,
        })
    );
    assert_eq!(client.fields().await.unwrap().must_be_known, ["tier"]);
    assert_eq!(client.device("d1").await.unwrap().missing_fields, ["tier"]);
}

#[tokio::test]
async fn a_field_the_connector_sets_is_defined_listed_and_its_values_shown_as_the_connectors() {
    let server = Server::start().await;
    server.device("d1").await;
    let client = &server.client;

    for must_be_known in [false, true] {
        let name = if must_be_known { "tier" } else { "channel" };
        assert_eq!(
            client
                .create_connector_field(name, false, must_be_known)
                .await,
            Ok(Field {
                on: "device".to_owned(),
                name: name.to_owned(),
                version: false,
                reported: false,
                connector: true,
                plugin: false,
                must_be_known: Some(must_be_known),
                makes_groups: false,
                max_groups: None,
                choices: None,
            })
        );
    }
    assert_eq!(
        client.fields().await.unwrap().connector,
        ["channel", "tier"]
    );
    sqlx::query(
        "INSERT INTO device_fields (project, device_id, name, value, set_at) \
         VALUES ('default', 'd1', 'channel', 'beta', 5)",
    )
    .execute(&mut *test_database::connection(&server.pool).await)
    .await
    .unwrap();
    let device = client.device("d1").await.unwrap();
    assert_eq!(device.field_sources["channel"].source, "connector");
    let fields = [("channel".to_owned(), "dev".to_owned())]
        .into_iter()
        .collect();
    let refused = client.set_device_fields("d1", &fields).await;
    let message = "the device field \"channel\" is set by the connector, so no operator sets it";
    assert_eq!(refused, Err(Error::Conflict(message.to_owned())));
}

#[tokio::test]
async fn a_field_a_plugin_sets_is_defined_and_listed_through_the_client() {
    let server = Server::start().await;
    let client = &server.client;

    let created = client
        .create_plugin_field("tier", false, true, true, Some(3))
        .await
        .unwrap();
    assert_eq!(
        (created.plugin, created.must_be_known, created.max_groups),
        (true, Some(true), Some(3))
    );
    assert_eq!(client.fields().await.unwrap().plugin, ["tier"]);
}

#[tokio::test]
async fn a_field_that_makes_groups_is_marked_listed_and_its_groups_removed_through_the_client() {
    let server = Server::start().await;
    let client = &server.client;

    let created = client
        .create_connector_field_making_groups("site", false, false, Some(5))
        .await
        .unwrap();
    assert_eq!((created.makes_groups, created.max_groups), (true, Some(5)));
    client
        .create_connector_field("tier", false, false)
        .await
        .unwrap();
    let making = |makes_groups| FieldEdit {
        makes_groups: Some(makes_groups),
        ..FieldEdit::default()
    };
    client
        .edit_field(FieldTarget::Device, "tier", &making(true))
        .await
        .unwrap();
    assert_eq!(
        client.fields().await.unwrap().makes_groups,
        BTreeMap::from([
            (
                "site".to_owned(),
                GroupLimit {
                    max_groups: Some(5)
                }
            ),
            ("tier".to_owned(), GroupLimit { max_groups: None }),
        ])
    );
    client
        .edit_field(FieldTarget::Device, "tier", &making(false))
        .await
        .unwrap();
    assert_eq!(client.fields().await.unwrap().makes_groups.len(), 1);

    sqlx::query(
        "INSERT INTO groups (name, created_at, project, made_by) \
         VALUES ('site=oslo', 1, 'default', 'site')",
    )
    .execute(&mut *test_database::connection(&server.pool).await)
    .await
    .unwrap();
    let groups = client.groups().await.unwrap().groups;
    assert_eq!(groups[0].made_by.as_deref(), Some("site"));
    client.delete_group("site=oslo").await.unwrap();
    assert!(client.groups().await.unwrap().groups.is_empty());
    let refused = client.delete_group("site=oslo").await;
    let message = "no group is named \"site=oslo\"";
    assert_eq!(refused, Err(Error::NotFound(message.to_owned())));
}

/// The first page of one item of a list, searched for `search` and sorted by `sort`.
fn first(search: &str, sort: &str) -> Page {
    Page {
        limit: Some(1),
        cursor: None,
        search: Some(search.to_owned()),
        sort: Some(sort.to_owned()),
    }
}

#[tokio::test]
async fn find_flags_sends_its_page_and_filters() {
    let server = Server::start().await;
    let client = &server.client;
    for name in ["ui-a", "ui-b", "ui-c", "other"] {
        client.create_flag(name, "").await.unwrap();
    }
    client.disable_flag("ui-b").await.unwrap();
    let mut query = FlagQuery {
        page: first("ui", "-name"),
        state: Some(FlagState::Active),
        disabled: Some(false),
        frozen: Some(false),
        owner: Some(Party {
            kind: PartyKind::Key,
            id: 1,
        }),
        group: None,
        counts: false,
    };

    let page = client.find_flags(&query).await.unwrap();
    assert_eq!(page.total, Some(2));
    assert_eq!(page.list.flags[0].name, "ui-c");
    query.page.cursor = page.next_cursor;
    let page = client.find_flags(&query).await.unwrap();
    assert_eq!(page.list.flags[0].name, "ui-a");
    assert_eq!(page.next_cursor, None);

    let whole = client.find_flags(&FlagQuery::default()).await.unwrap();
    assert_eq!(whole.total, None);
    assert_eq!(whole.list, client.flags().await.unwrap());
}

#[tokio::test]
async fn find_flags_reads_each_flags_counts_when_asked() {
    let server = Server::start().await;
    let client = &server.client;
    client.create_flag("dark-mode", "").await.unwrap();
    let half = Setting::Percentage(50);
    client
        .set_flag("dark-mode", Scope::AllDevices, half)
        .await
        .unwrap();
    server.device("sensor-17").await;
    let query = FlagQuery {
        counts: true,
        ..FlagQuery::default()
    };

    let listed = client.find_flags(&query).await.unwrap().list;

    let status = client.flag_status("dark-mode").await.unwrap();
    assert_eq!(listed.flags[0].counts, Some(status));
    let raw = server
        .raw(reqwest::Method::GET, "/v1/flags?counts=true", None)
        .await;
    assert_eq!(serde_json::to_value(&listed).unwrap(), raw);
    assert_eq!(client.flags().await.unwrap().flags[0].counts, None);
}

#[tokio::test]
async fn find_devices_sends_its_page_and_filters() {
    let server = Server::start().await;
    let client = &server.client;
    server.populated_device().await;
    server.device("pump-4").await;
    client.create_group("lab").await.unwrap();
    client
        .set_group_devices("lab", &["pump-3".to_owned()])
        .await
        .unwrap();
    client
        .create_field(FieldTarget::Device, "site")
        .await
        .unwrap();
    let site = BTreeMap::from([("site".to_owned(), "north".to_owned())]);
    client.set_device_fields("pump-3", &site).await.unwrap();
    let query = DeviceQuery {
        page: first("pump", "-last_check_in"),
        health: Some(Health::Refused),
        firmware: vec!["3.0.1".to_owned(), "9.9.9".to_owned()],
        hardware: vec!["B".to_owned(), "C".to_owned()],
        conditions: vec!["site=north".to_owned(), "site!=south & east".to_owned()],
        checked_in_before: Some(i64::MAX),
        checked_in_after: Some(0),
        group: Some("lab".to_owned()),
        keeps: None,
        flag: None,
        state: None,
    };

    let page = client.find_devices(&query).await.unwrap();

    assert_eq!(page.total, Some(1));
    assert_eq!(page.list.devices[0].id, "pump-3");
    for (health, expected) in [(Health::Ok, "pump-4"), (Health::Reverted, "pump-3")] {
        let query = DeviceQuery {
            health: Some(health),
            ..DeviceQuery::default()
        };
        let page = client.find_devices(&query).await.unwrap();
        assert_eq!(page.list.devices.len(), 1, "{health:?}");
        assert_eq!(page.list.devices[0].id, expected);
    }
}

#[tokio::test]
async fn a_flags_reverted_devices_are_counted_and_listed() {
    let server = Server::start().await;
    let client = &server.client;
    server.populated_device().await;
    server.device("pump-4").await;

    assert_eq!(
        client.flag_reverts("dark-mode").await,
        Ok(FlagReverts {
            devices: 1,
            reasons: RevertReasons {
                reset: 1,
                failure: 0,
                lost_contact: 0,
                not_given: 0,
            },
            firmware: vec![RevertsOf {
                value: Some("3.0.1".to_owned()),
                devices: 1,
            }],
            hardware: vec![RevertsOf {
                value: Some("C".to_owned()),
                devices: 1,
            }],
        })
    );
    let raw = server
        .raw(reqwest::Method::GET, "/v1/flags/dark-mode/reverts", None)
        .await;
    let read = client.flag_reverts("dark-mode").await.unwrap();
    assert_eq!(serde_json::to_value(&read).unwrap(), raw);
    assert!(matches!(
        client.flag_reverts("nothing").await,
        Err(Error::NotFound(_))
    ));
    for (state, expected) in [
        (Reported::Reverted, vec!["pump-3"]),
        (Reported::Confirmed, vec![]),
    ] {
        let query = DeviceQuery {
            flag: Some("dark-mode".to_owned()),
            state: Some(state),
            ..DeviceQuery::default()
        };
        let page = client.find_devices(&query).await.unwrap();
        let ids: Vec<&str> = page
            .list
            .devices
            .iter()
            .map(|device| device.id.as_str())
            .collect();
        assert_eq!(ids, expected, "{state:?}");
    }
}

#[tokio::test]
async fn each_flag_filter_narrows_the_list() {
    let server = Server::start().await;
    let client = &server.client;
    for name in ["new", "shipped", "gone"] {
        client.create_flag(name, "").await.unwrap();
    }
    for (name, state) in [("shipped", FlagState::Kept), ("gone", FlagState::Dropped)] {
        client.set_flag_state(name, state).await.unwrap();
    }
    client.disable_flag("shipped").await.unwrap();
    let team = client.create_team("radio", None).await.unwrap().id;
    let person = server.person("Ann").await;
    let party = |kind, id| Party { kind, id };
    for (flag, owner) in [
        ("gone", party(PartyKind::Team, team)),
        ("shipped", party(PartyKind::Person, person)),
    ] {
        client.add_owner(flag, owner).await.unwrap();
    }
    client
        .remove_owner("new", party(PartyKind::Key, 1))
        .await
        .unwrap();

    let state = |state| FlagQuery {
        state: Some(state),
        ..FlagQuery::default()
    };
    let disabled = |disabled| FlagQuery {
        disabled: Some(disabled),
        ..FlagQuery::default()
    };
    let owner = |kind, id| FlagQuery {
        owner: Some(party(kind, id)),
        ..FlagQuery::default()
    };
    client.create_group("lab").await.unwrap();
    client
        .set_flag("new", Scope::Group("lab"), Setting::Off)
        .await
        .unwrap();
    let group = FlagQuery {
        group: Some("lab".to_owned()),
        ..FlagQuery::default()
    };
    let cases: [(FlagQuery, &[&str]); 10] = [
        (group, &["new"]),
        (state(FlagState::Active), &["new"]),
        (state(FlagState::Kept), &["shipped"]),
        (state(FlagState::Dropped), &["gone"]),
        (disabled(true), &["shipped"]),
        (disabled(false), &["gone", "new"]),
        (owner(PartyKind::Key, 1), &["gone", "shipped"]),
        (owner(PartyKind::Team, team), &["gone"]),
        (owner(PartyKind::Person, person), &["shipped"]),
        (owner(PartyKind::Plugin, 1), &[]),
    ];
    for (query, expected) in cases {
        let page = client.find_flags(&query).await.unwrap();
        let found: Vec<&str> = page.list.flags.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(found, expected, "{query:?}");
    }
}

#[tokio::test]
async fn each_device_filter_narrows_the_list() {
    let server = Server::start().await;
    let client = &server.client;
    for id in ["d-ok", "d-refused", "d-reverted"] {
        server.device(id).await;
    }
    for statement in [
        "UPDATE devices SET firmware_version = '2.0.0' WHERE id = 'd-ok'",
        "UPDATE devices SET hardware_revision = 'B' WHERE id = 'd-reverted'",
        "INSERT INTO device_flags
             (device_id, flag, state, waiting_for_restart, revert_reason, revert_number)
         VALUES ('d-reverted', 'dark-mode', 'reverted', 0, 'reset', 1)",
    ] {
        sqlx::query(statement)
            .execute(&mut *test_database::connection(&server.pool).await)
            .await
            .unwrap();
    }
    sqlx::query(
        "INSERT INTO device_sets (device_id, number, content_hash, bytes, key_id, refusal_reason)
         VALUES ('d-refused', 1, $1, $1, 1, 'signature')",
    )
    .bind(vec![0_u8; 32])
    .execute(&mut *test_database::connection(&server.pool).await)
    .await
    .unwrap();
    client.create_group("lab").await.unwrap();
    client
        .set_group_devices("lab", &["d-reverted".to_owned()])
        .await
        .unwrap();
    client
        .create_field(FieldTarget::Device, "site")
        .await
        .unwrap();
    let site = BTreeMap::from([("site".to_owned(), "north".to_owned())]);
    client.set_device_fields("d-refused", &site).await.unwrap();

    let health = |health| DeviceQuery {
        health: Some(health),
        ..DeviceQuery::default()
    };
    let cases: [(DeviceQuery, &str); 7] = [
        (health(Health::Ok), "d-ok"),
        (health(Health::Refused), "d-refused"),
        (health(Health::Reverted), "d-reverted"),
        (
            DeviceQuery {
                firmware: vec!["2.0.0".to_owned()],
                ..DeviceQuery::default()
            },
            "d-ok",
        ),
        (
            DeviceQuery {
                hardware: vec!["B".to_owned()],
                ..DeviceQuery::default()
            },
            "d-reverted",
        ),
        (
            DeviceQuery {
                group: Some("lab".to_owned()),
                ..DeviceQuery::default()
            },
            "d-reverted",
        ),
        (
            DeviceQuery {
                conditions: vec!["site=north".to_owned()],
                ..DeviceQuery::default()
            },
            "d-refused",
        ),
    ];
    for (query, expected) in cases {
        let page = client.find_devices(&query).await.unwrap();
        let found: Vec<&str> = page.list.devices.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(found, [expected], "{query:?}");
    }
}

#[tokio::test]
async fn each_change_log_filter_narrows_the_list() {
    let server = Server::start().await;
    let client = &server.client;
    let bob = client
        .create_key("bob", KeyKind::Operator, Some(Role::ProjectAdmin))
        .await
        .unwrap()
        .key;
    let bob = self::client(&server.url, &bob);
    bob.create_group("lab").await.unwrap();
    client.create_flag("dark-mode", "").await.unwrap();
    client.create_flag("other", "").await.unwrap();
    client.disable_flag("other").await.unwrap();

    let cases: [(ChangeLogQuery, &[&str]); 3] = [
        (
            ChangeLogQuery {
                flag: Some("dark-mode".to_owned()),
                ..ChangeLogQuery::default()
            },
            &["create_flag"],
        ),
        (
            ChangeLogQuery {
                by: Some("bob".to_owned()),
                ..ChangeLogQuery::default()
            },
            &["create_group"],
        ),
        (
            ChangeLogQuery {
                action: Some("disable_flag".to_owned()),
                ..ChangeLogQuery::default()
            },
            &["disable_flag"],
        ),
    ];
    for (query, expected) in cases {
        let page = client.find_change_log(&query).await.unwrap();
        let found: Vec<&str> = page
            .list
            .entries
            .iter()
            .map(|e| e.action.as_str())
            .collect();
        assert_eq!(found, expected, "{query:?}");
    }
}

#[tokio::test]
async fn find_groups_keys_people_and_changes_send_their_page() {
    let server = Server::start().await;
    let client = &server.client;
    client.create_group("lab-a").await.unwrap();
    client.create_group("lab-b").await.unwrap();
    server.person("Ann").await;
    server.person("Bo").await;

    let groups = client.find_groups(&first("lab", "-name")).await.unwrap();
    assert_eq!(groups.list.groups[0].name, "lab-b");
    assert_eq!(groups.total, Some(2));
    let mut live = KeyQuery {
        page: first("ALI", "name"),
        revoked: Some(false),
        id: None,
    };
    let keys = client.find_keys(&live).await.unwrap();
    assert_eq!(keys.list.keys[0].name, "alice");
    assert_eq!(keys.total, Some(1));
    live.revoked = Some(true);
    assert_eq!(client.find_keys(&live).await.unwrap().total, Some(0));
    let people = PersonQuery {
        page: first("o", "name"),
        id: None,
    };
    let people = client.find_people(&people).await.unwrap();
    assert_eq!(people.list.people[0].name, "Bo");
    assert_eq!(people.total, Some(1));
    // One key or one person, by its ID, for a page of its own.
    let alice = keys.list.keys[0].id;
    let one = KeyQuery {
        id: Some(alice),
        ..KeyQuery::default()
    };
    let one = client.find_keys(&one).await.unwrap().list.keys;
    assert_eq!(one.iter().map(|key| key.id).collect::<Vec<_>>(), [alice]);
    let bo = people.list.people[0].id;
    let one = PersonQuery {
        id: Some(bo),
        ..PersonQuery::default()
    };
    let one = client.find_people(&one).await.unwrap().list.people;
    assert_eq!(one.iter().map(|person| person.id).collect::<Vec<_>>(), [bo]);
    let changes = client
        .find_change_log(&ChangeLogQuery {
            page: first("lab", "-id"),
            flag: None,
            by: Some("alice".to_owned()),
            by_holder: None,
            action: Some("create_group".to_owned()),
        })
        .await
        .unwrap();
    assert_eq!(changes.total, Some(2));
    assert_eq!(changes.list.entries[0].detail["name"], "lab-b");
    client.create_flag("dark-mode", "").await.unwrap();
    let changes = client
        .find_change_log(&ChangeLogQuery {
            flag: Some("dark-mode".to_owned()),
            ..ChangeLogQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(changes.list.entries.len(), 1);

    // One holder, by its kind and ID, which a name does not say.
    let by_alice = changes.list.entries[0].by_id.unwrap();
    let held = client
        .find_change_log(&ChangeLogQuery {
            by_holder: Some(("key".to_owned(), by_alice)),
            ..ChangeLogQuery::default()
        })
        .await
        .unwrap();
    assert!(!held.list.entries.is_empty());
    assert!(
        held.list
            .entries
            .iter()
            .all(|entry| entry.by_id == Some(by_alice))
    );
}
