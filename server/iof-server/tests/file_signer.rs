//! The file signer: a P-256 key in a PEM file the operator supplies (IOF-39).

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use iof_server::config::SignerConfig;
use iof_server::signer::Signer;
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, SigningKey, VerifyingKey};
use p256::pkcs8::{EncodePrivateKey, LineEnding};

/// A fixed key, so every run signs with the same one.
fn key() -> SigningKey {
    SigningKey::from_slice(&[0x11; 32]).unwrap()
}

fn pkcs8_pem() -> String {
    key().to_pkcs8_pem(LineEnding::LF).unwrap().to_string()
}

fn sec1_pem() -> String {
    p256::SecretKey::from_slice(&[0x11; 32])
        .unwrap()
        .to_sec1_pem(LineEnding::LF)
        .unwrap()
        .to_string()
}

/// Writes `pem` to a key file with permission bits `mode`.
fn key_file(dir: &tempfile::TempDir, pem: &str, mode: u32) -> PathBuf {
    let path = dir.path().join("signing.pem");
    std::fs::write(&path, pem).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    path
}

fn open(path: PathBuf, key_id: u64) -> Result<Signer, String> {
    Signer::open(&SignerConfig::File { path, key_id })
}

fn verifies(bytes: &[u8], signature: &[u8; 64]) -> bool {
    let signature = Signature::from_slice(signature).unwrap();
    VerifyingKey::from(&key()).verify(bytes, &signature).is_ok()
}

#[tokio::test]
async fn offers_the_configured_key_id() {
    let dir = tempfile::tempdir().unwrap();
    let signer = open(key_file(&dir, &pkcs8_pem(), 0o600), 7).unwrap();

    assert_eq!(signer.keys().await.unwrap(), [7]);
}

#[tokio::test]
async fn signs_with_a_pkcs8_key() {
    let dir = tempfile::tempdir().unwrap();
    let signer = open(key_file(&dir, &pkcs8_pem(), 0o600), 7).unwrap();

    let signature = signer.sign(7, b"flag set").await.unwrap();

    assert!(verifies(b"flag set", &signature));
    assert!(!verifies(b"another set", &signature));
}

#[tokio::test]
async fn signs_with_a_sec1_key() {
    let dir = tempfile::tempdir().unwrap();
    let signer = open(key_file(&dir, &sec1_pem(), 0o400), 7).unwrap();

    let signature = signer.sign(7, b"flag set").await.unwrap();

    assert!(verifies(b"flag set", &signature));
}

#[tokio::test]
async fn refuses_to_sign_with_a_key_it_does_not_hold() {
    let dir = tempfile::tempdir().unwrap();
    let signer = open(key_file(&dir, &pkcs8_pem(), 0o600), 7).unwrap();

    assert_eq!(
        signer.sign(8, b"flag set").await.unwrap_err(),
        "the signer has no key 8"
    );
}

#[test]
fn refuses_a_key_file_its_group_can_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = key_file(&dir, &pkcs8_pem(), 0o640);

    let error = open(path.clone(), 7).err().unwrap();

    assert_eq!(
        error,
        format!(
            "the key file {} can be read by others than its owner; run chmod 600 on it",
            path.display()
        )
    );
}

#[test]
fn refuses_a_key_file_anyone_can_read() {
    let dir = tempfile::tempdir().unwrap();
    let error = open(key_file(&dir, &pkcs8_pem(), 0o604), 7).err().unwrap();

    assert!(error.contains("can be read by others"), "{error}");
}

#[test]
fn refuses_a_file_that_is_not_a_p256_key() {
    let dir = tempfile::tempdir().unwrap();
    let path = key_file(&dir, "not a key\n", 0o600);

    let error = open(path.clone(), 7).err().unwrap();

    assert_eq!(
        error,
        format!(
            "the key file {} holds no P-256 private key in PEM",
            path.display()
        )
    );
}

#[test]
fn refuses_a_key_file_that_is_not_there() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("absent.pem");

    let error = open(path.clone(), 7).err().unwrap();

    assert!(
        error.starts_with(&format!("cannot read the key file {}:", path.display())),
        "{error}"
    );
}
