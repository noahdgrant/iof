//! The `[signer]` table of the configuration file.

use std::path::PathBuf;

use iof_server::config::{Config, SignerConfig};

fn load(body: &str) -> Result<Config, String> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("iof.toml");
    std::fs::write(
        &path,
        format!("database = \"iof.db\"\nmax_body_bytes = 65536\n{body}"),
    )
    .unwrap();
    Config::load(&path)
}

#[test]
fn reads_a_file_signer() {
    let config = load("[signer]\nkind = \"file\"\npath = \"/etc/iof/signing.pem\"\nkey_id = 2\n");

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
    let config = load(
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
    let error = load(
        "[signer]\nkind = \"service\"\nurl = \"https://signer.example\"\n\
         credential = \"secret\"\ntimeout_ms = 5000\n",
    )
    .unwrap_err();

    assert!(error.contains("unknown field `credential`"), "{error}");
}

#[test]
fn refuses_a_service_signer_without_a_timeout() {
    let error = load(
        "[signer]\nkind = \"service\"\nurl = \"https://signer.example\"\n\
         credential_file = \"c\"\n",
    )
    .unwrap_err();

    assert!(error.contains("missing field `timeout_ms`"), "{error}");
}

#[test]
fn refuses_a_configuration_without_a_signer() {
    let error = load("").unwrap_err();

    assert!(error.contains("missing field `signer`"), "{error}");
}

#[test]
fn refuses_an_unknown_kind_of_signer() {
    let error = load("[signer]\nkind = \"vault\"\n").unwrap_err();

    assert!(error.contains("unknown variant `vault`"), "{error}");
}

#[test]
fn refuses_an_unknown_key_in_the_signer() {
    let error =
        load("[signer]\nkind = \"file\"\npath = \"k.pem\"\nkey_id = 2\nkeyid = 3\n").unwrap_err();

    assert!(error.contains("unknown field `keyid`"), "{error}");
}
