//! The documents IoF's messages travel in (design/aws-shadow.md, The document): a set in
//! `state.desired.<key>` and a report in `state.reported.<key>`, each a base64 string,
//! with `""` for a refusal and for a check-in with nothing to report.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use iof_mqtt_connector::Answer;
use serde_json::{Value, json};

/// The `clientToken` of every update the connector makes, so that it knows its own
/// rejections.
pub const CONNECTOR_TOKEN: &str = "iof-connector";

/// The document key IoF's messages go under, the same for the devices and the connector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key(String);

impl Key {
    /// `text` as the key: not empty, and with no `"`, `\` or control character, which the
    /// agent's transport does not take.
    pub fn new(text: &str) -> Result<Key, String> {
        if text.is_empty()
            || text
                .chars()
                .any(|c| c == '"' || c == '\\' || c.is_control())
        {
            return Err(format!(
                "{text:?} is not a document key: it needs at least one character, and no \", \\ or control character"
            ));
        }
        Ok(Key(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// What a check-in carries: a report, or `None` for nothing to report.
pub type CheckIn = Option<Vec<u8>>;

/// The check-in in an accepted document: `Ok(None)` when it is not one, as the echo of the
/// connector's own write is not, and `Err` with the reason when it is but cannot be read.
pub fn check_in(document: &[u8], key: &Key) -> Result<Option<CheckIn>, String> {
    let document: Value =
        serde_json::from_slice(document).map_err(|error| format!("it is not JSON ({error})"))?;
    match document.pointer(&pointer(&["state", "reported", key.as_str()])) {
        None => Ok(None),
        Some(value) => message(value).map(Some),
    }
}

/// The message in a delta document: `Ok(None)` when it has none for `key`, `Ok(Some(None))`
/// for a refusal, and `Err` with the reason when it cannot be read.
pub fn delta(document: &[u8], key: &Key) -> Result<Option<CheckIn>, String> {
    let document: Value =
        serde_json::from_slice(document).map_err(|error| format!("it is not JSON ({error})"))?;
    match document.pointer(&pointer(&["state", key.as_str()])) {
        None => Ok(None),
        Some(value) => message(value).map(Some),
    }
}

/// A base64 string as bytes, `""` as `None`.
fn message(value: &Value) -> Result<CheckIn, String> {
    let text = value
        .as_str()
        .ok_or_else(|| format!("its value is {value}, not a string"))?;
    if text.is_empty() {
        return Ok(None);
    }
    STANDARD
        .decode(text)
        .map(Some)
        .map_err(|error| format!("its value is not base64 ({error})"))
}

/// The update that writes IoF's `answer` into the shadow's desired state.
pub fn desired(key: &Key, answer: &Answer) -> Vec<u8> {
    let value = match answer {
        Answer::Set(set) => STANDARD.encode(set),
        Answer::Refusal => String::new(),
    };
    json!({"state": {"desired": {key.as_str(): value}}, "clientToken": CONNECTOR_TOKEN})
        .to_string()
        .into_bytes()
}

/// The update a device makes to check in, with its report or with nothing to report.
pub fn reported(key: &Key, report: Option<&[u8]>, token: &str) -> Vec<u8> {
    let value = report
        .map(|report| STANDARD.encode(report))
        .unwrap_or_default();
    json!({"state": {"reported": {key.as_str(): value}}, "clientToken": token})
        .to_string()
        .into_bytes()
}

/// A document's `clientToken`, if it has one.
pub fn token(document: &[u8]) -> Option<String> {
    let document: Value = serde_json::from_slice(document).ok()?;
    Some(document.get("clientToken")?.as_str()?.to_owned())
}

/// What a rejected document says: the service's code and message.
pub fn rejection(document: &[u8]) -> String {
    let document: Value = serde_json::from_slice(document).unwrap_or(Value::Null);
    format!(
        "{} {}",
        document.get("code").unwrap_or(&Value::Null),
        document.get("message").unwrap_or(&Value::Null)
    )
}

/// A JSON pointer to `keys`, each escaped as RFC 6901 says.
fn pointer(keys: &[&str]) -> String {
    keys.iter()
        .map(|key| format!("/{}", key.replace('~', "~0").replace('/', "~1")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> Key {
        Key::new("iof").unwrap()
    }

    #[test]
    fn a_report_is_base64_in_reported() {
        let document =
            br#"{"state":{"reported":{"iof":"AQID","other":1}},"clientToken":"t","version":3}"#;
        assert_eq!(check_in(document, &key()), Ok(Some(Some(vec![1, 2, 3]))));
    }

    #[test]
    fn an_empty_string_is_a_check_in_with_nothing_to_report() {
        let document = br#"{"state":{"reported":{"iof":""}}}"#;
        assert_eq!(check_in(document, &key()), Ok(Some(None)));
    }

    #[test]
    fn a_document_without_the_key_in_reported_is_no_check_in() {
        for document in [
            &br#"{"state":{"desired":{"iof":"AQID"}},"clientToken":"iof-connector"}"#[..],
            br#"{"state":{"reported":{"other":"AQID"}}}"#,
            br#"{"state":{}}"#,
            br#"{}"#,
        ] {
            assert_eq!(check_in(document, &key()), Ok(None));
        }
    }

    #[test]
    fn a_check_in_that_cannot_be_read_says_why() {
        assert_eq!(
            check_in(br#"{"state":{"reported":{"iof":7}}}"#, &key()),
            Err("its value is 7, not a string".to_owned())
        );
        assert!(
            check_in(br#"{"state":{"reported":{"iof":"A"}}}"#, &key())
                .unwrap_err()
                .starts_with("its value is not base64")
        );
        assert!(
            check_in(b"{", &key())
                .unwrap_err()
                .starts_with("it is not JSON")
        );
    }

    #[test]
    fn a_key_with_a_slash_is_one_key() {
        let key = Key::new("iof/v1").unwrap();
        let document = br#"{"state":{"reported":{"iof/v1":"AQ=="}}}"#;
        assert_eq!(check_in(document, &key), Ok(Some(Some(vec![1]))));
    }

    #[test]
    fn a_set_goes_in_desired_and_a_refusal_is_empty() {
        assert_eq!(
            String::from_utf8(desired(&key(), &Answer::Set(vec![1, 2, 3]))).unwrap(),
            r#"{"clientToken":"iof-connector","state":{"desired":{"iof":"AQID"}}}"#
        );
        assert_eq!(
            String::from_utf8(desired(&key(), &Answer::Refusal)).unwrap(),
            r#"{"clientToken":"iof-connector","state":{"desired":{"iof":""}}}"#
        );
    }

    #[test]
    fn a_device_s_update_carries_its_token() {
        assert_eq!(
            String::from_utf8(reported(&key(), Some(&[1]), "dev-1-7")).unwrap(),
            r#"{"clientToken":"dev-1-7","state":{"reported":{"iof":"AQ=="}}}"#
        );
        assert_eq!(
            String::from_utf8(reported(&key(), None, "t")).unwrap(),
            r#"{"clientToken":"t","state":{"reported":{"iof":""}}}"#
        );
        assert_eq!(token(br#"{"clientToken":"t"}"#), Some("t".to_owned()));
        assert_eq!(token(br#"{"version":1}"#), None);
    }

    #[test]
    fn a_delta_carries_the_set_under_state() {
        let document = br#"{"state":{"iof":"AQID"},"metadata":{},"version":4}"#;
        assert_eq!(delta(document, &key()), Ok(Some(Some(vec![1, 2, 3]))));
        assert_eq!(delta(br#"{"state":{"iof":""}}"#, &key()), Ok(Some(None)));
        assert_eq!(delta(br#"{"state":{"led":"on"}}"#, &key()), Ok(None));
    }

    #[test]
    fn a_rejection_gives_the_code_and_message() {
        assert_eq!(
            rejection(
                br#"{"code":413,"message":"Payload too large","clientToken":"iof-connector"}"#
            ),
            r#"413 "Payload too large""#
        );
    }

    #[test]
    fn a_key_has_no_character_the_agent_cannot_match() {
        for text in ["", "a\"b", "a\\b", "a\nb"] {
            assert!(Key::new(text).is_err(), "{text:?}");
        }
    }
}
