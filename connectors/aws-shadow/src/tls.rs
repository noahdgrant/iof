//! Mutual TLS, as AWS IoT needs it: the CA that signed the broker's certificate, and the
//! connector's own certificate and private key, each a PEM file.

use std::path::Path;

use rumqttc::Transport;

/// The connector's TLS files, read when it starts, so that a wrong path is the operator's
/// error at once and never a failed connection later.
#[derive(Clone)]
pub struct Tls {
    ca: Vec<u8>,
    cert: Vec<u8>,
    key: Vec<u8>,
}

impl Tls {
    /// Reads the three PEM files. The error names the file, and never holds the key.
    pub fn from_files(ca: &Path, cert: &Path, key: &Path) -> Result<Tls, String> {
        Ok(Tls {
            ca: pem(ca, "CERTIFICATE")?,
            cert: pem(cert, "CERTIFICATE")?,
            key: pem(key, "PRIVATE KEY")?,
        })
    }

    /// The client transport that presents these files.
    pub fn transport(&self) -> Transport {
        Transport::tls(
            self.ca.clone(),
            Some((self.cert.clone(), self.key.clone())),
            None,
        )
    }
}

impl std::fmt::Debug for Tls {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Tls(..)")
    }
}

/// The bytes of a PEM file holding a block whose label ends with `label`.
fn pem(path: &Path, label: &str) -> Result<Vec<u8>, String> {
    let bytes =
        std::fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let text = String::from_utf8_lossy(&bytes);
    let found = text.lines().any(|line| {
        line.strip_prefix("-----BEGIN ")
            .and_then(|rest| rest.strip_suffix("-----"))
            .is_some_and(|name| name.ends_with(label))
    });
    if !found {
        return Err(format!("{} holds no PEM {label}", path.display()));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_file_must_hold_its_pem_block() {
        let dir = std::env::temp_dir().join(format!("iof-aws-shadow-tls-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cert = dir.join("cert.pem");
        let key = dir.join("key.pem");
        std::fs::write(
            &cert,
            "-----BEGIN CERTIFICATE-----\nAA==\n-----END CERTIFICATE-----\n",
        )
        .unwrap();
        std::fs::write(
            &key,
            "-----BEGIN EC PRIVATE KEY-----\nAA==\n-----END EC PRIVATE KEY-----\n",
        )
        .unwrap();
        assert!(Tls::from_files(&cert, &cert, &key).is_ok());
        assert_eq!(
            Tls::from_files(&cert, &key, &key).unwrap_err(),
            format!("{} holds no PEM CERTIFICATE", key.display())
        );
        assert_eq!(
            Tls::from_files(&cert, &cert, &cert).unwrap_err(),
            format!("{} holds no PEM PRIVATE KEY", cert.display())
        );
        let missing = dir.join("missing.pem");
        assert!(
            Tls::from_files(&missing, &cert, &key)
                .unwrap_err()
                .starts_with(&format!("cannot read {}", missing.display()))
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
