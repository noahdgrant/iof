//! The configuration file: how the server serves (HTTPS with the operator's certificate,
//! or plain HTTP only when the file switches it on), its limits, and the `[signer]` table.

use std::path::PathBuf;
use std::time::Duration;

use std::num::NonZeroU64;

use iof_server::config::{Config, Mapping, Oidc, RateLimit, SignerConfig, Transport, Webhooks};
use iof_server::plugins::Configured;
use iof_server::roles::Role;

/// Writes `body` to a configuration file and loads it.
fn load_file(body: &str) -> Result<Config, String> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("iof.toml");
    std::fs::write(&path, body).unwrap();
    Config::load(&path).map_err(|message| message.replace(&path.display().to_string(), "FILE"))
}

/// Loads `top`, the keys above the tables, followed by a file signer.
fn load(top: &str) -> Result<Config, String> {
    load_file(&format!("{top}{SIGNER}"))
}

/// Loads a valid plain HTTP file whose `[signer]` table is `signer`.
fn load_signer(signer: &str) -> Result<Config, String> {
    load_file(&format!("{BASE}insecure_http = true\n{signer}"))
}

const SIGNER: &str = "[signer]\nkind = \"file\"\npath = \"signing.pem\"\nkey_id = 1\n";

const BASE: &str = "listen = \"127.0.0.1:8443\"\ndatabase = \"iof.db\"\nmax_body_bytes = 65536\n\
                    request_timeout_seconds = 30\ndatabase_wait_ms = 10000\nrate_limit_requests = 600\n\
                    rate_limit_window_seconds = 60\n";

#[test]
fn a_certificate_and_key_serve_https() {
    let config = load(&format!(
        "{BASE}tls_cert = \"/etc/iof/cert.pem\"\ntls_key = \"/etc/iof/key.pem\"\n"
    ))
    .unwrap();

    assert_eq!(
        config,
        Config {
            listen: "127.0.0.1:8443".parse().unwrap(),
            metrics_listen: None,
            database: iof_server::database::Location::Sqlite(PathBuf::from("iof.db")),
            connections: 1,
            max_body_bytes: 65536,
            request_timeout: Duration::from_secs(30),
            database_wait: Duration::from_millis(10_000),
            stop_notice: Duration::ZERO,
            stop_timeout: Duration::from_secs(30),
            rate_limit: RateLimit {
                requests: 600,
                window: Duration::from_secs(60),
            },
            transport: Transport::Https {
                cert: PathBuf::from("/etc/iof/cert.pem"),
                key: PathBuf::from("/etc/iof/key.pem"),
            },
            signer: SignerConfig::File {
                path: PathBuf::from("signing.pem"),
                key_id: 1,
            },
            project_signers: Default::default(),
            restore_on_enable: false,
            oidc: None,
            ui_refresh: Duration::from_secs(10),
            webhooks: None,
            decision_hooks_allow_http: false,
            plugins: Vec::new(),
            plugin_maximum: iof_server::plugins::Maximum::default(),
            publishers: Vec::new(),
            require_plugin_signatures: false,
            not_for_production: false,
        }
    );
}

#[test]
fn insecure_http_serves_plain_http() {
    let config = load(&format!("{BASE}insecure_http = true\n")).unwrap();

    assert_eq!(config.transport, Transport::Http);
}

/// IOF-411: the metrics are served only where the operator says.
#[test]
fn metrics_listen_is_read_from_the_file() {
    let set = load(&format!(
        "{BASE}insecure_http = true\nmetrics_listen = \"127.0.0.1:9464\"\n"
    ))
    .unwrap();

    assert_eq!(set.metrics_listen, Some("127.0.0.1:9464".parse().unwrap()));
}

#[test]
fn restore_on_enable_is_off_unless_the_file_sets_it() {
    let default = load(&format!("{BASE}insecure_http = true\n")).unwrap();
    let set = load(&format!(
        "{BASE}insecure_http = true\nrestore_on_enable = true\n"
    ))
    .unwrap();

    assert!(!default.restore_on_enable);
    assert!(set.restore_on_enable);
}

#[test]
fn neither_tls_nor_insecure_http_is_refused() {
    let refusal = "FILE has no tls_cert and tls_key: set them to serve HTTPS, \
                   or set insecure_http = true to serve plain HTTP";

    assert_eq!(load(BASE), Err(refusal.to_string()));
    assert_eq!(
        load(&format!("{BASE}insecure_http = false\n")),
        Err(refusal.to_string())
    );
}

#[test]
fn half_a_certificate_is_refused() {
    assert_eq!(
        load(&format!("{BASE}tls_cert = \"cert.pem\"\n")),
        Err("FILE sets tls_cert without tls_key".to_string())
    );
    assert_eq!(
        load(&format!("{BASE}tls_key = \"key.pem\"\n")),
        Err("FILE sets tls_key without tls_cert".to_string())
    );
}

#[test]
fn tls_and_insecure_http_together_are_refused() {
    assert_eq!(
        load(&format!(
            "{BASE}tls_cert = \"cert.pem\"\ntls_key = \"key.pem\"\ninsecure_http = true\n"
        )),
        Err("FILE sets both tls_cert and insecure_http = true: choose one".to_string())
    );
}

#[test]
fn max_body_bytes_has_no_default() {
    let error = load("listen = \"127.0.0.1:8443\"\ndatabase = \"iof.db\"\ninsecure_http = true\n")
        .unwrap_err();

    assert!(error.contains("missing field `max_body_bytes`"), "{error}");
}

#[test]
fn listen_has_no_default() {
    let error =
        load("database = \"iof.db\"\nmax_body_bytes = 1\ninsecure_http = true\n").unwrap_err();

    assert!(error.contains("missing field `listen`"), "{error}");
}

#[test]
fn the_edge_limits_have_no_default() {
    for key in [
        "request_timeout_seconds",
        "database_wait_ms",
        "rate_limit_requests",
        "rate_limit_window_seconds",
    ] {
        let body: String = format!("{BASE}insecure_http = true\n")
            .lines()
            .filter(|line| !line.starts_with(key))
            .map(|line| format!("{line}\n"))
            .collect();

        let error = load(&body).unwrap_err();

        assert!(error.contains(&format!("missing field `{key}`")), "{error}");
    }
}

/// A request answered at its timeout could not be refused within its wait.
#[test]
fn a_database_wait_not_under_the_request_timeout_is_refused() {
    let body = format!("{BASE}insecure_http = true\n")
        .replace("database_wait_ms = 10000", "database_wait_ms = 30000");

    let error = load(&body).unwrap_err();

    assert!(
        error.ends_with(
            "sets database_wait_ms to 30000, which must be under request_timeout_seconds \
             (30000 ms)"
        ),
        "{error}"
    );
}

#[test]
fn an_edge_limit_of_zero_is_refused() {
    for key in [
        "request_timeout_seconds",
        "database_wait_ms",
        "rate_limit_requests",
        "rate_limit_window_seconds",
    ] {
        let body: String = format!("{BASE}insecure_http = true\n")
            .lines()
            .map(|line| {
                if line.starts_with(key) {
                    format!("{key} = 0\n")
                } else {
                    format!("{line}\n")
                }
            })
            .collect();

        let error = load(&body).unwrap_err();

        assert!(error.contains("expected a nonzero u64"), "{key}: {error}");
    }
}

#[test]
fn reads_a_file_signer() {
    let config =
        load_signer("[signer]\nkind = \"file\"\npath = \"/etc/iof/signing.pem\"\nkey_id = 2\n");

    assert_eq!(
        config.unwrap().signer,
        SignerConfig::File {
            path: PathBuf::from("/etc/iof/signing.pem"),
            key_id: 2
        }
    );
}

#[test]
fn reads_a_service_signer() {
    let config = load_signer(
        "[signer]\nkind = \"service\"\nurl = \"https://signer.example\"\n\
         credential_file = \"/etc/iof/signer.credential\"\ntimeout_ms = 5000\n",
    );

    assert_eq!(
        config.unwrap().signer,
        SignerConfig::Service {
            url: "https://signer.example".into(),
            credential_file: PathBuf::from("/etc/iof/signer.credential"),
            timeout_ms: 5000,
        }
    );
}

#[test]
fn refuses_a_credential_written_in_the_configuration() {
    let error = load_signer(
        "[signer]\nkind = \"service\"\nurl = \"https://signer.example\"\n\
         credential = \"secret\"\ntimeout_ms = 5000\n",
    )
    .unwrap_err();

    assert!(error.contains("unknown field `credential`"), "{error}");
}

#[test]
fn refuses_a_service_signer_without_a_timeout() {
    let error = load_signer(
        "[signer]\nkind = \"service\"\nurl = \"https://signer.example\"\n\
         credential_file = \"c\"\n",
    )
    .unwrap_err();

    assert!(error.contains("missing field `timeout_ms`"), "{error}");
}

#[test]
fn refuses_a_configuration_without_a_signer() {
    let error = load_signer("").unwrap_err();

    assert!(error.contains("missing field `signer`"), "{error}");
}

#[test]
fn refuses_an_unknown_kind_of_signer() {
    let error = load_signer("[signer]\nkind = \"vault\"\n").unwrap_err();

    assert!(error.contains("unknown variant `vault`"), "{error}");
}

#[test]
fn refuses_an_unknown_key_in_the_signer() {
    let error = load_signer("[signer]\nkind = \"file\"\npath = \"k.pem\"\nkey_id = 2\nkeyid = 3\n")
        .unwrap_err();

    assert!(error.contains("unknown field `keyid`"), "{error}");
}

#[test]
fn the_ui_table_sets_how_often_pages_read_again_and_never_at_0() {
    let refresh = |table: &str| {
        load(&format!("{BASE}insecure_http = true\n{table}")).map(|config| config.ui_refresh)
    };

    assert_eq!(refresh(""), Ok(Duration::from_secs(10)));
    assert_eq!(refresh("[ui]\n"), Ok(Duration::from_secs(10)));
    assert_eq!(
        refresh("[ui]\nrefresh_seconds = 60\n"),
        Ok(Duration::from_secs(60))
    );
    let zero = refresh("[ui]\nrefresh_seconds = 0\n").unwrap_err();
    assert!(zero.contains("refresh_seconds"), "{zero}");
    let unknown = refresh("[ui]\nrefresh = 5\n").unwrap_err();
    assert!(unknown.contains("unknown field `refresh`"), "{unknown}");
}

/// The docs check holds the server design's configuration table to `config-keys.txt`
/// (scripts/check-docs.py), so the file lists every key the server reads. The keys come from
/// the server's own refusal of an unknown key, which lists them all.
#[test]
fn the_config_keys_file_lists_every_key() {
    let refusal = load(&format!("{BASE}insecure_http = true\nnot_a_key = 1\n")).unwrap_err();
    let expected = refusal.split("expected one of ").nth(1).unwrap();
    let mut read: Vec<&str> = expected.split('`').skip(1).step_by(2).collect();
    read.sort_unstable();
    let listed: Vec<&str> = include_str!("../config-keys.txt").lines().collect();

    assert_eq!(
        listed, read,
        "list every key, one on each line and sorted, in server/iof-server/config-keys.txt"
    );
}

// Sign-in to the web UI: the [oidc] table (IOF-163, IOF-164).

const OIDC: &str = "[oidc]\nissuer = \"https://id.example\"\nclient_id = \"iof-ui\"\n\
                    client_secret_file = \"/etc/iof/oidc-secret\"\n\
                    redirect_url = \"https://iof.example/callback\"\nsession_seconds = 28800\n";

/// Loads a valid HTTPS file with a file signer and then `oidc`.
fn load_oidc(oidc: &str) -> Result<Config, String> {
    load_file(&format!(
        "{BASE}tls_cert = \"c.pem\"\ntls_key = \"k.pem\"\n{SIGNER}{oidc}"
    ))
}

#[test]
fn sign_in_is_off_without_an_oidc_table() {
    assert_eq!(
        load(&format!("{BASE}insecure_http = true\n")).unwrap().oidc,
        None
    );
}

#[test]
fn reads_an_oidc_table_with_its_map_in_order() {
    let config = load_oidc(&format!(
        "{OIDC}groups_claim = \"groups\"\n\
         [[oidc.map]]\nprovider_group = \"iof-admins\"\nrole = \"project_admin\"\n\
         [[oidc.map]]\nprovider_group = \"lab-team\"\nrole = \"editor\"\nproject = \"lab\"\n"
    ))
    .unwrap();

    assert_eq!(
        config.oidc,
        Some(Oidc {
            issuer: "https://id.example".to_owned(),
            client_id: "iof-ui".to_owned(),
            client_secret_file: PathBuf::from("/etc/iof/oidc-secret"),
            redirect_url: "https://iof.example/callback".to_owned(),
            session_seconds: NonZeroU64::new(28800).unwrap(),
            groups_claim: Some("groups".to_owned()),
            map: vec![
                Mapping {
                    provider_group: "iof-admins".to_owned(),
                    role: Role::ProjectAdmin,
                    project: None,
                },
                Mapping {
                    provider_group: "lab-team".to_owned(),
                    role: Role::Editor,
                    project: Some("lab".to_owned()),
                },
            ],
        })
    );
}

#[test]
fn refuses_an_oidc_table_it_could_not_sign_in_with_safely() {
    let https = OIDC.replace("https://id.example", "http://id.example");
    let redirect = OIDC.replace("https://iof.example", "http://iof.example");
    let cases = [
        (
            https.clone(),
            "the OIDC issuer http://id.example must start with https://",
        ),
        (
            redirect.clone(),
            "the OIDC redirect_url http://iof.example/callback must start with https://",
        ),
        (
            OIDC.replace("session_seconds = 28800", "session_seconds = 0"),
            "session_seconds",
        ),
        (
            OIDC.replace("session_seconds = 28800\n", ""),
            "missing field `session_seconds`",
        ),
        (
            format!("{OIDC}[[oidc.map]]\nprovider_group = \"x\"\nrole = \"viewer\"\n"),
            "[[oidc.map]] needs groups_claim",
        ),
        (
            format!(
                "{OIDC}groups_claim = \"groups\"\n[[oidc.map]]\nprovider_group = \"x\"\n\
                 role = \"project_admin\"\ngroups = [\"lab\"]\n"
            ),
            "unknown field `groups`",
        ),
        (
            format!(
                "{OIDC}groups_claim = \"groups\"\n[[oidc.map]]\nprovider_group = \"x\"\n\
                 level = \"viewer\"\n"
            ),
            "unknown field `level`",
        ),
        (
            format!(
                "{OIDC}groups_claim = \"groups\"\n[[oidc.map]]\nprovider_group = \"x\"\n\
                 role = \"admin\"\n"
            ),
            "unknown variant `admin`",
        ),
        (
            format!(
                "{OIDC}groups_claim = \"groups\"\n[[oidc.map]]\nprovider_group = \"x\"\n\
                 role = \"member\"\n"
            ),
            "unknown variant `member`",
        ),
        (
            format!(
                "{OIDC}groups_claim = \"groups\"\n[[oidc.map]]\nprovider_group = \"x\"\n\
                 role = \"operator\"\n"
            ),
            "unknown variant `operator`",
        ),
        (
            format!("{OIDC}client_secret = \"s\"\n"),
            "unknown field `client_secret`",
        ),
    ];

    for (oidc, why) in cases {
        let refused = load_oidc(&oidc).unwrap_err();
        assert!(refused.contains(why), "{oidc}: {refused}");
    }
}

/// A demo install (the demo image) signs in through a provider on the same machine,
/// over plain HTTP: only on loopback, and only on a server that serves plain HTTP itself.
#[test]
fn a_plain_http_issuer_is_allowed_only_on_loopback_and_with_insecure_http() {
    let http = |issuer: &str| {
        OIDC.replace("https://id.example", issuer)
            .replace("https://iof.example", "http://localhost:8080")
    };
    for issuer in [
        "http://127.0.0.1:5556/dex",
        "http://localhost:5556/dex",
        "http://[::1]:5556",
        "http://127.0.0.2",
    ] {
        let config = load_file(&format!(
            "{BASE}insecure_http = true\n{SIGNER}{}",
            http(issuer)
        ));
        assert_eq!(config.unwrap().oidc.unwrap().issuer, issuer);
    }

    for issuer in [
        "http://id.example",
        "http://10.0.0.1:5556",
        "http://localhost.example",
        "http://127.0.0.1.example",
        "http://user@id.example",
        "http://",
    ] {
        let refused = load_file(&format!(
            "{BASE}insecure_http = true\n{SIGNER}{}",
            http(issuer)
        ))
        .unwrap_err();
        assert!(
            refused.contains(&format!(
                "the OIDC issuer {issuer} must start with https://, or be http:// on a loopback \
                 address on a server that sets insecure_http = true"
            )),
            "{issuer}: {refused}"
        );
    }

    let without = load_oidc(&OIDC.replace("https://id.example", "http://127.0.0.1:5556"));
    assert!(
        without
            .unwrap_err()
            .contains("the OIDC issuer http://127.0.0.1:5556 must start with https://"),
    );
}

#[test]
fn not_for_production_is_off_unless_the_file_sets_it() {
    let plain = load(&format!("{BASE}insecure_http = true\n")).unwrap();
    let marked = load(&format!(
        "{BASE}insecure_http = true\nnot_for_production = true\n"
    ))
    .unwrap();

    assert!(!plain.not_for_production);
    assert!(marked.not_for_production);
}

#[test]
fn a_plain_http_redirect_url_is_allowed_only_when_the_server_serves_plain_http() {
    let redirect = OIDC.replace("https://iof.example", "http://localhost:8080");

    let config = load_file(&format!("{BASE}insecure_http = true\n{SIGNER}{redirect}"));

    assert!(config.unwrap().oidc.is_some());
}

// Projects: IOF-190, IOF-193. See design/projects.md.

#[test]
fn each_project_but_the_default_one_has_its_own_signer_table() {
    let config = load_signer(&format!(
        "{SIGNER}[projects.lab.signer]\nkind = \"file\"\npath = \"lab.pem\"\nkey_id = 1\n"
    ))
    .unwrap();

    let lab = SignerConfig::File {
        path: PathBuf::from("lab.pem"),
        key_id: 1,
    };
    assert_eq!(
        config.project_signers.into_iter().collect::<Vec<_>>(),
        [("lab".to_owned(), lab)]
    );
}

#[test]
fn a_project_signer_with_a_bad_name_is_refused() {
    let table = "kind = \"file\"\npath = \"x.pem\"\nkey_id = 1\n";

    let spaced = load_signer(&format!("{SIGNER}[projects.\"a b\".signer]\n{table}"));
    let empty = load_signer(&format!("{SIGNER}[projects.lab]\n"));

    assert_eq!(
        spaced.unwrap_err(),
        "FILE: \"a b\" cannot name a project: use ASCII letters, digits, \"-\" and \"_\""
    );
    assert!(empty.unwrap_err().contains("missing field `signer`"));
}

#[test]
fn an_oidc_map_entry_for_a_name_no_project_can_have_is_refused() {
    let refused = load_signer(&format!(
        "{SIGNER}[oidc]\nissuer = \"https://id.example\"\nclient_id = \"iof\"\n\
         client_secret_file = \"secret\"\nredirect_url = \"https://iof.example/callback\"\n\
         session_seconds = 60\ngroups_claim = \"groups\"\n\
         [[oidc.map]]\nprovider_group = \"g\"\nrole = \"viewer\"\nproject = \"a b\"\n"
    ));

    assert_eq!(
        refused.unwrap_err(),
        "FILE: an [[oidc.map]] entry: \"a b\" cannot name a project: use ASCII letters, digits, \
         \"-\" and \"_\""
    );
}

const WEBHOOKS: [&str; 4] = [
    "timeout_seconds = 10\n",
    "attempts = 8\n",
    "first_retry_seconds = 30\n",
    "keep_seconds = 604800\n",
];

#[test]
fn the_webhooks_table_sets_how_deliveries_are_made_and_allows_no_http_unless_it_says() {
    let table = format!("[webhooks]\n{}", WEBHOOKS.concat());
    let default = load_signer(&format!("{table}{SIGNER}")).unwrap();
    let http = load_signer(&format!("{table}allow_http = true\n{SIGNER}")).unwrap();

    let expected = Webhooks {
        timeout: Duration::from_secs(10),
        attempts: 8,
        first_retry: Duration::from_secs(30),
        keep: Duration::from_secs(604800),
        allow_http: false,
    };
    assert_eq!(default.webhooks, Some(expected));
    assert_eq!(
        http.webhooks,
        Some(Webhooks {
            allow_http: true,
            ..expected
        })
    );
}

#[test]
fn no_value_of_the_webhooks_table_but_allow_http_has_a_default_or_may_be_zero() {
    for (index, line) in WEBHOOKS.iter().enumerate() {
        let key = line.split(' ').next().unwrap();
        let mut lines = WEBHOOKS.to_vec();
        lines.remove(index);
        let without = lines.concat();

        let missing = load_signer(&format!("[webhooks]\n{without}{SIGNER}")).unwrap_err();
        let zero = load_signer(&format!("[webhooks]\n{without}{key} = 0\n{SIGNER}")).unwrap_err();

        assert!(
            missing.contains(&format!("missing field `{key}`")),
            "{missing}"
        );
        assert!(zero.contains("nonzero"), "{zero}");
    }
}

#[test]
fn a_decision_hook_may_be_http_only_where_the_configuration_says() {
    let load = |table: &str| load_signer(&format!("{table}{SIGNER}"));

    assert!(!load("").unwrap().decision_hooks_allow_http);
    assert!(
        !load("[decision_hooks]\n")
            .unwrap()
            .decision_hooks_allow_http
    );
    let allowed = load("[decision_hooks]\nallow_http = true\n").unwrap();
    assert!(allowed.decision_hooks_allow_http);
    let unknown = load("[decision_hooks]\ntimeout_ms = 5\n").unwrap_err();
    assert!(unknown.contains("unknown field"), "{unknown}");
}

#[test]
fn each_plugins_entry_names_a_file_and_may_override_both_limits() {
    let entry = "[[plugins]]\nname = \"watch\"\nfile = \"watch.wasm\"\n\
                 memory_bytes = 1048576\ncall_timeout_ms = 500\n";
    let load = |plugins: &str| load_file(&format!("{BASE}insecure_http = true\n{SIGNER}{plugins}"));
    let watch = Configured {
        name: Some("watch".to_owned()),
        file: Some(PathBuf::from("watch.wasm")),
        memory_bytes: Some(1_048_576),
        call_timeout_ms: Some(500),
        enabled: None,
        ..Configured::default()
    };

    assert_eq!(load("").unwrap().plugins, []);
    assert_eq!(load(entry).unwrap().plugins, std::slice::from_ref(&watch));
    assert_eq!(
        load(&format!("{entry}enabled = true\n")).unwrap().plugins,
        [Configured {
            enabled: Some(true),
            ..watch.clone()
        }]
    );
    let without: String = entry
        .lines()
        .filter(|line| !line.starts_with("file"))
        .map(|line| format!("{line}\n"))
        .collect();
    let error = load(&without).unwrap_err();
    assert!(
        error.contains("a [[plugins]] entry: it has neither file nor source"),
        "{error}"
    );
    // A name is for installing under another name than the plugin declares.
    let nameless = "[[plugins]]\nfile = \"watch.wasm\"\n";
    let configured = load(nameless).unwrap().plugins;
    assert_eq!(configured[0].name, None);
    // A limit left out is what the plugin declares, and one given is above 0.
    let no_limits = "[[plugins]]\nname = \"watch\"\nfile = \"watch.wasm\"\n";
    assert_eq!(
        load(no_limits).unwrap().plugins,
        [Configured {
            memory_bytes: None,
            call_timeout_ms: None,
            ..watch.clone()
        }]
    );
    // What a plugin is granted is not written in the file.
    let error = load(&format!("{entry}projects = [\"default\"]\n")).unwrap_err();
    assert!(error.contains("unknown field `projects`"), "{error}");
    assert_eq!(
        load(&format!("{entry}{entry}")),
        Err("FILE has two [[plugins]] entries named \"watch\"".to_owned())
    );
}

#[test]
fn a_plugins_entry_may_name_a_source_and_publishers_may_be_trusted() {
    use iof_server::plugins::publishers::Entry;
    let load = |table: &str| load_file(&format!("{BASE}insecure_http = true\n{SIGNER}{table}"));

    let configured = load(
        "[[plugins]]\nsource = \"https://example.com/a.wasm\"\nsha256 = \"ab\"\n\
         [[plugins]]\nfile = \"b.wasm\"\nsignature = \"b.wasm.minisig\"\n",
    )
    .unwrap()
    .plugins;
    assert_eq!(
        configured,
        [
            Configured {
                source: Some("https://example.com/a.wasm".to_owned()),
                sha256: Some("ab".to_owned()),
                ..Configured::default()
            },
            Configured {
                file: Some(PathBuf::from("b.wasm")),
                signature: Some(PathBuf::from("b.wasm.minisig")),
                ..Configured::default()
            },
        ]
    );

    assert!(!load("").unwrap().require_plugin_signatures);
    // A key of the top table comes before the first table of the file.
    let required = load_file(&format!(
        "{BASE}insecure_http = true\nrequire_plugin_signatures = true\n{SIGNER}"
    ));
    assert!(required.unwrap().require_plugin_signatures);

    let publishers = load("[[publishers]]\nname = \"acme\"\nkey = \"RW\"\nfingerprint = \"ab\"\n")
        .unwrap()
        .publishers;
    assert_eq!(
        publishers,
        [Entry {
            name: "acme".to_owned(),
            key: "RW".to_owned(),
            fingerprint: "ab".to_owned(),
        }]
    );
    let error = load("[[publishers]]\nname = \"acme\"\nkey = \"RW\"\n").unwrap_err();
    assert!(error.contains("missing field `fingerprint`"), "{error}");
}

#[test]
fn the_plugin_maximum_is_set_only_when_the_file_sets_it() {
    use iof_server::plugins::Maximum;
    let load = |table: &str| load_file(&format!("{BASE}insecure_http = true\n{SIGNER}{table}"));

    assert_eq!(load("").unwrap().plugin_maximum, Maximum::default());
    assert_eq!(
        load("[plugin_maximum]\nmemory_bytes = 134217728\n")
            .unwrap()
            .plugin_maximum,
        Maximum {
            memory_bytes: Some(134_217_728),
            call_timeout_ms: None,
        }
    );
    assert_eq!(
        load("[plugin_maximum]\ncall_timeout_ms = 2000\n")
            .unwrap()
            .plugin_maximum,
        Maximum {
            memory_bytes: None,
            call_timeout_ms: Some(2000),
        }
    );
    let zero = load("[plugin_maximum]\nmemory_bytes = 0\n").unwrap_err();
    assert!(zero.contains("invalid value"), "{zero}");
    let unknown = load("[plugin_maximum]\nseconds = 1\n").unwrap_err();
    assert!(unknown.contains("unknown field"), "{unknown}");
}

/// A file choosing PostgreSQL, its URL file holding `url` with permissions `mode`.
fn load_postgres(url: &str, mode: u32) -> Result<Config, String> {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("postgres-url");
    std::fs::write(&path, url).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    load(&format!(
        "{}insecure_http = true\n[postgres]\nurl_file = \"{}\"\nconnections = 2\n\
         stop_notice_seconds = 15\n",
        BASE.replace("database = \"iof.db\"\n", ""),
        path.display()
    ))
}

#[test]
fn reads_the_postgresql_url_from_its_file_and_never_shows_it() {
    let url = "postgres://iof:hunter2@db.example/iof";

    let config = load_postgres(&format!("{url}\n"), 0o600).unwrap();

    assert_eq!(
        config.database,
        iof_server::database::Location::Postgres(url.into())
    );
    assert!(!format!("{config:?} {}", config.database).contains("hunter2"));
}

#[test]
fn refuses_a_postgresql_url_file_that_others_can_read_or_that_holds_no_url() {
    let readable = load_postgres("postgres://db.example/iof", 0o644).unwrap_err();
    let other = load_postgres("mysql://iof:hunter2@db.example/iof", 0o600).unwrap_err();

    assert!(readable.contains("can be read by others"), "{readable}");
    assert!(
        other.ends_with("does not hold a postgres:// URL"),
        "{other}"
    );
    assert!(!other.contains("hunter2"), "{other}");
}

/// A copy that closed before its load balancer had asked would lose requests, so how long
/// it says so first is the operator's to say. On SQLite there is no other copy.
#[test]
fn a_copy_on_postgresql_is_told_how_long_to_go_on_once_stopped() {
    let sqlite = load(&format!("{BASE}insecure_http = true\n")).unwrap();
    let postgres = load_postgres("postgres://db.example/iof", 0o600).unwrap();
    let silent = load(&format!(
        "{}insecure_http = true\n[postgres]\nurl_file = \"url\"\nconnections = 2\n",
        BASE.replace("database = \"iof.db\"\n", "")
    ))
    .unwrap_err();

    assert_eq!(sqlite.stop_notice, Duration::ZERO);
    assert_eq!(postgres.stop_notice, Duration::from_secs(15));
    assert!(
        silent.contains("missing field `stop_notice_seconds`"),
        "{silent}"
    );
}

/// Left out, no request under way is cut off, as none outlasts the request timeout.
#[test]
fn the_time_to_finish_is_the_request_timeout_unless_the_file_sets_it() {
    let left_out = load(&format!("{BASE}insecure_http = true\n")).unwrap();
    let set = load(&format!(
        "{BASE}insecure_http = true\nstop_timeout_seconds = 7\n"
    ))
    .unwrap();
    let zero = load(&format!(
        "{BASE}insecure_http = true\nstop_timeout_seconds = 0\n"
    ))
    .unwrap_err();

    assert_eq!(left_out.stop_timeout, left_out.request_timeout);
    assert_eq!(set.stop_timeout, Duration::from_secs(7));
    assert!(zero.contains("expected a nonzero u64"), "{zero}");
}

#[test]
fn a_database_is_chosen_once() {
    let both = load(&format!(
        "{BASE}insecure_http = true\n[postgres]\nurl_file = \"url\"\nconnections = 2\n\
         stop_notice_seconds = 15\n"
    ))
    .unwrap_err();
    let neither = load(&format!(
        "{}insecure_http = true\n",
        BASE.replace("database = \"iof.db\"\n", "")
    ))
    .unwrap_err();

    assert!(both.contains("sets both database and [postgres]"), "{both}");
    assert!(neither.contains("has no database"), "{neither}");
}
