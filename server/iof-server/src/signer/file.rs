//! The file signer: a P-256 private key in a PEM file on the server (IOF-39).

use std::path::Path;

use p256::ecdsa::signature::Signer as _;
use p256::ecdsa::{Signature, SigningKey};
use p256::pkcs8::DecodePrivateKey;

use super::read_private_file;

pub struct FileSigner {
    key: SigningKey,
    key_id: u64,
}

impl FileSigner {
    /// Reads the key at `path`, in PKCS#8 or SEC1 PEM. A file others than its owner can
    /// read is refused, since anyone who reads it can sign flag sets.
    pub fn open(path: &Path, key_id: u64) -> Result<Self, String> {
        let pem = read_private_file("key file", path)?;
        let key = SigningKey::from_pkcs8_pem(&pem)
            .or_else(|_| p256::SecretKey::from_sec1_pem(&pem).map(SigningKey::from))
            .map_err(|_| {
                format!(
                    "the key file {} holds no P-256 private key in PEM",
                    path.display()
                )
            })?;
        Ok(Self { key, key_id })
    }

    /// Whether both sign with one private key, whatever IDs they give it.
    pub fn same_key(&self, other: &Self) -> bool {
        self.key.verifying_key() == other.key.verifying_key()
    }

    /// The public half of the key, as SEC1 bytes.
    pub(super) fn public_key(&self) -> Vec<u8> {
        self.key
            .verifying_key()
            .to_encoded_point(true)
            .as_bytes()
            .to_vec()
    }

    /// The public half of the key, as the 65 bytes of an uncompressed point.
    pub(crate) fn point(&self) -> [u8; 65] {
        super::uncompressed(self.key.verifying_key())
    }

    pub fn keys(&self) -> Vec<u64> {
        vec![self.key_id]
    }

    pub fn sign(&self, key_id: u64, bytes: &[u8]) -> Result<[u8; 64], String> {
        if key_id != self.key_id {
            return Err(format!("the signer has no key {key_id}"));
        }
        let signature: Signature = self.key.sign(bytes);
        Ok(signature.to_bytes().into())
    }
}
