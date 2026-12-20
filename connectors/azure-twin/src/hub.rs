//! A hub's connection string and the shared access signature its REST API takes. The same
//! code as `iof convert azure-twin`'s, in server/iof-cli, copied: the connector shares no
//! code with server/ (design/azure-twin/decisions/2026-12-20-the-signature-is-copied.md).
//! Both copies' tests check the same two literal signatures, one with a policy name that
//! needs percent-encoding. That pins the signing for those inputs only, so a change to one
//! copy's signing belongs in both. Their `parse` errors differ on purpose: each names the
//! permission its own program needs.

use std::collections::BTreeMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use hmac::{Hmac, KeyInit, Mac};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use sha2::Sha256;

/// What the connection string is called in errors.
const WHAT: &str = "IoT Hub connection string";

/// What `encodeURIComponent` leaves as it is, as IoT Hub's signatures expect.
const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

/// A hub's connection string, as its shared access policy gives it.
#[derive(Clone)]
pub struct Hub {
    host: String,
    key_name: String,
    key: Vec<u8>,
}

impl std::fmt::Debug for Hub {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "Hub({})", self.host)
    }
}

impl Hub {
    /// Reads `HostName=...;SharedAccessKeyName=...;SharedAccessKey=...`. Its errors never
    /// quote it.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut parts: BTreeMap<&str, &str> = BTreeMap::new();
        for part in text.trim().split(';').filter(|part| !part.is_empty()) {
            let (name, value) = part
                .split_once('=')
                .ok_or_else(|| format!("the {WHAT} is not name=value parts with ; between"))?;
            parts.insert(name.trim(), value.trim());
        }
        if parts.contains_key("DeviceId") {
            return Err(format!(
                "the {WHAT} is a device's: give the hub's, of a shared access policy with ServiceConnect, such as service"
            ));
        }
        let part = |name: &str| {
            parts
                .get(name)
                .filter(|value| !value.is_empty())
                .map(|value| (*value).to_owned())
                .ok_or_else(|| format!("the {WHAT} has no {name}"))
        };
        let host = part("HostName")?;
        let key_name = part("SharedAccessKeyName")?;
        let key = STANDARD
            .decode(part("SharedAccessKey")?)
            .map_err(|_| format!("the {WHAT}'s SharedAccessKey is not base64"))?;
        Ok(Self {
            host,
            key_name,
            key,
        })
    }

    /// The hub's host name, such as `contoso-fleet.azure-devices.net`.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The shared access signature for the hub that is good until `expiry`, in Unix
    /// seconds: the hub's name and the expiry, signed with the key by HMAC-SHA256.
    pub fn signature(&self, expiry: u64) -> String {
        let resource = utf8_percent_encode(&self.host.to_ascii_lowercase(), COMPONENT).to_string();
        format!(
            "{}&skn={}",
            sign(&resource, &self.key, expiry),
            utf8_percent_encode(&self.key_name, COMPONENT)
        )
    }

    /// The signature a device connects with, signed with the policy's key, as a token
    /// service gives it: the policy needs DeviceConnect, and the device must be in the hub's
    /// registry. The conformance adapter's devices on a real hub connect with it.
    pub fn device_signature(&self, device_id: &str, expiry: u64) -> String {
        let resource = format!(
            "{}%2Fdevices%2F{}",
            utf8_percent_encode(&self.host.to_ascii_lowercase(), COMPONENT),
            utf8_percent_encode(device_id, COMPONENT)
        );
        format!(
            "{}&skn={}",
            sign(&resource, &self.key, expiry),
            utf8_percent_encode(&self.key_name, COMPONENT)
        )
    }
}

/// `SharedAccessSignature sr=<resource>&sig=<signature>&se=<expiry>` for a resource already
/// encoded.
fn sign(resource: &str, key: &[u8], expiry: u64) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC takes a key of any length");
    mac.update(format!("{resource}\n{expiry}").as_bytes());
    let signature = STANDARD.encode(mac.finalize().into_bytes());
    format!(
        "SharedAccessSignature sr={resource}&sig={}&se={expiry}",
        utf8_percent_encode(&signature, COMPONENT)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The vector of `iof convert azure-twin`'s test: a key and an expiry signed by an
    /// implementation of its own, Python's `hmac`, `base64` and `urllib.parse.quote`.
    #[test]
    fn a_signature_is_the_hub_and_the_expiry_signed_with_the_key() {
        let hub = Hub::parse(
            "HostName=Contoso-Fleet.azure-devices.net;SharedAccessKeyName=registryRead;\
             SharedAccessKey=c2VjcmV0LWtleS1mb3ItdGhlLXRlc3QtMDEyMzQ1Njc4OQ==",
        )
        .unwrap();
        assert_eq!(
            hub.signature(1_767_225_600),
            "SharedAccessSignature sr=contoso-fleet.azure-devices.net\
             &sig=kgPuUUhqNC3kuJdTZblJecIFe3Dzj4HYSVycP7niSOg%3D&se=1767225600&skn=registryRead"
        );
        assert_eq!(hub.host(), "Contoso-Fleet.azure-devices.net");
    }

    /// The second vector both copies check: a policy name that needs percent-encoding.
    #[test]
    fn a_policy_name_is_percent_encoded_in_the_signature() {
        let hub = Hub::parse(
            "HostName=fleet-2.azure-devices.net;SharedAccessKeyName=read & write/1;\
         SharedAccessKey=c2VjcmV0LWtleS1mb3ItdGhlLXRlc3QtMDEyMzQ1Njc4OQ==",
        )
        .unwrap();
        assert_eq!(
            hub.signature(1_798_761_600),
            "SharedAccessSignature sr=fleet-2.azure-devices.net\
             &sig=YZqe4cKqvsarxCNS1PaK4HYGN7P%2FmbZBYqjmB99c%2BBk%3D&se=1798761600\
             &skn=read%20%26%20write%2F1"
        );
    }

    /// Signed by Python's `hmac`, `base64` and `urllib.parse.quote`, over
    /// `contoso-fleet.azure-devices.net%2Fdevices%2Fdev-1` and the expiry.
    #[test]
    fn a_device_s_signature_names_the_device_and_the_policy() {
        let hub = Hub::parse(
            "HostName=Contoso-Fleet.azure-devices.net;SharedAccessKeyName=iothubowner;\
             SharedAccessKey=c2VjcmV0LWtleS1mb3ItdGhlLXRlc3QtMDEyMzQ1Njc4OQ==",
        )
        .unwrap();
        assert_eq!(
            hub.device_signature("dev-1", 1_767_225_600),
            "SharedAccessSignature sr=contoso-fleet.azure-devices.net%2Fdevices%2Fdev-1\
             &sig=kNHCAK3IQNPp7%2FQcMSnjQ8uV%2BqfqpzGbrT%2Bhn5oqpN8%3D&se=1767225600&skn=iothubowner"
        );
    }

    #[test]
    fn a_connection_string_that_is_not_a_hubs_is_refused_without_quoting_it() {
        let refused = |text: &str| Hub::parse(text).err().unwrap();
        assert_eq!(
            refused("HostName=h.azure-devices.net;DeviceId=d1;SharedAccessKey=c2VjcmV0"),
            "the IoT Hub connection string is a device's: give the hub's, of a shared access \
             policy with ServiceConnect, such as service"
        );
        assert_eq!(
            refused("HostName=h.azure-devices.net;SharedAccessKey=c2VjcmV0"),
            "the IoT Hub connection string has no SharedAccessKeyName"
        );
        assert_eq!(
            refused("SharedAccessKeyName=n;SharedAccessKey=c2VjcmV0"),
            "the IoT Hub connection string has no HostName"
        );
        assert_eq!(
            refused("HostName=h;SharedAccessKeyName=n;SharedAccessKey=not*base64"),
            "the IoT Hub connection string's SharedAccessKey is not base64"
        );
        let error = refused("secret-without-parts");
        assert_eq!(
            error,
            "the IoT Hub connection string is not name=value parts with ; between"
        );
        assert!(!error.contains("secret"));
        assert!(
            !format!(
                "{:?}",
                Hub::parse("HostName=h;SharedAccessKeyName=n;SharedAccessKey=c2VjcmV0").unwrap()
            )
            .contains("c2VjcmV0")
        );
    }
}
