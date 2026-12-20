//! The twin properties IoF's messages travel in (design/azure-twin.md, The document): a set
//! in `properties.desired.<key>`, a base64 string with `""` for a refusal, and a report in
//! `properties.reported.<key>` as `{"report":"<base64>","token":"<rid>"}`, with `""` for a
//! check-in with nothing to report. The token makes every check-in change the twin.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use iof_mqtt_connector::Answer;
use serde_json::{Value, json};

/// The twin property IoF's messages go under, the same for the devices and the connector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key(String);

impl Key {
    /// `text` as the key: not empty, with no `"`, `\` or control character, which the agent's
    /// transport does not take, and no `.`, `$` or space, which IoT Hub refuses in a
    /// property's name.
    pub fn new(text: &str) -> Result<Key, String> {
        if text.is_empty()
            || text
                .chars()
                .any(|c| matches!(c, '"' | '\\' | '.' | '$' | ' ') || c.is_control())
        {
            return Err(format!(
                "{text:?} is not a twin key: it needs at least one character, and no \", \\, ., $, space or control character"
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

/// The check-in in a twin change event's body, `{"version":n,"properties":{"reported":{...}}}`:
/// `Ok(None)` when the change holds none, as a change of the desired properties does not,
/// and `Err` with the reason when it holds one that cannot be read.
pub fn check_in(body: &[u8], key: &Key) -> Result<Option<CheckIn>, String> {
    let document: Value =
        serde_json::from_slice(body).map_err(|error| format!("it is not JSON ({error})"))?;
    match document.pointer(&format!("/properties/reported/{}", pointer(key.as_str()))) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(value)) => match value.get("report") {
            Some(report) => message(report).map(Some),
            None => Err("its value has no report".to_owned()),
        },
        Some(value) => Err(format!(
            "its value is {value}, not {{\"report\":\"<base64>\",\"token\":\"<rid>\"}}"
        )),
    }
}

/// A key as one step of a JSON pointer.
fn pointer(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

/// The message in a desired-properties patch a device takes, `{"<key>":"...","$version":n}`:
/// `Ok(None)` when it holds none for `key`, `Ok(Some(None))` for a refusal.
pub fn desired_patch(body: &[u8], key: &Key) -> Result<Option<CheckIn>, String> {
    at(body, &[key.as_str()])
}

/// The message in the full twin IoT Hub gives a device that asks for it,
/// `{"desired":{...},"reported":{...}}`, as `desired_patch` says.
pub fn twin_desired(body: &[u8], key: &Key) -> Result<Option<CheckIn>, String> {
    at(body, &["desired", key.as_str()])
}

/// The message at `path`: `None` when nothing is there or it is `null`, which a twin's
/// property removed is.
fn at(body: &[u8], path: &[&str]) -> Result<Option<CheckIn>, String> {
    let document: Value =
        serde_json::from_slice(body).map_err(|error| format!("it is not JSON ({error})"))?;
    let mut value = &document;
    for name in path {
        match value.get(name) {
            Some(next) => value = next,
            None => return Ok(None),
        }
    }
    if value.is_null() {
        return Ok(None);
    }
    message(value).map(Some)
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

/// The body of the REST call that writes IoF's `answer` into the twin's desired properties.
pub fn desired(key: &Key, answer: &Answer) -> Vec<u8> {
    let value = match answer {
        Answer::Set(set) => STANDARD.encode(set),
        Answer::Refusal => String::new(),
    };
    json!({"properties": {"desired": {key.as_str(): value}}})
        .to_string()
        .into_bytes()
}

/// The reported-properties patch a device sends to check in, with its report or with nothing
/// to report, and the `$rid` it sends it under as its token.
pub fn reported(key: &Key, report: Option<&[u8]>, token: &str) -> Vec<u8> {
    let value = report
        .map(|report| STANDARD.encode(report))
        .unwrap_or_default();
    json!({key.as_str(): {"report": value, "token": token}})
        .to_string()
        .into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> Key {
        Key::new("iof").unwrap()
    }

    #[test]
    fn a_report_is_base64_in_the_reported_properties() {
        let body = br#"{"version":4,"properties":{"reported":{"iof":{"report":"AQID","token":"iof-0000002a"},"$metadata":{"iof":{"$lastUpdated":"2026-12-20T00:00:00Z"}},"$version":3}}}"#;
        assert_eq!(check_in(body, &key()), Ok(Some(Some(vec![1, 2, 3]))));
    }

    #[test]
    fn an_empty_string_is_a_check_in_with_nothing_to_report() {
        let body = br#"{"version":4,"properties":{"reported":{"iof":{"report":"","token":"iof-0000002b"}}}}"#;
        assert_eq!(check_in(body, &key()), Ok(Some(None)));
    }

    #[test]
    fn a_change_without_the_key_in_reported_is_no_check_in() {
        for body in [
            &br#"{"version":5,"properties":{"desired":{"iof":"AQID","$version":2}}}"#[..],
            br#"{"version":5,"properties":{"reported":{"led":"on"}}}"#,
            br#"{"version":5,"properties":{"reported":{"iof":null}}}"#,
            br#"{"version":5,"tags":{"site":"oslo"}}"#,
            br#"{}"#,
        ] {
            assert_eq!(check_in(body, &key()), Ok(None));
        }
    }

    #[test]
    fn a_check_in_that_cannot_be_read_says_why() {
        assert_eq!(
            check_in(br#"{"properties":{"reported":{"iof":"AQID"}}}"#, &key()),
            Err(r#"its value is "AQID", not {"report":"<base64>","token":"<rid>"}"#.to_owned())
        );
        assert_eq!(
            check_in(
                br#"{"properties":{"reported":{"iof":{"token":"t"}}}}"#,
                &key()
            ),
            Err("its value has no report".to_owned())
        );
        assert_eq!(
            check_in(
                br#"{"properties":{"reported":{"iof":{"report":7}}}}"#,
                &key()
            ),
            Err("its value is 7, not a string".to_owned())
        );
        assert!(
            check_in(
                br#"{"properties":{"reported":{"iof":{"report":"A"}}}}"#,
                &key()
            )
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
    fn a_set_goes_in_the_desired_properties_and_a_refusal_is_empty() {
        assert_eq!(
            String::from_utf8(desired(&key(), &Answer::Set(vec![1, 2, 3]))).unwrap(),
            r#"{"properties":{"desired":{"iof":"AQID"}}}"#
        );
        assert_eq!(
            String::from_utf8(desired(&key(), &Answer::Refusal)).unwrap(),
            r#"{"properties":{"desired":{"iof":""}}}"#
        );
    }

    #[test]
    fn a_device_s_patch_is_its_report_and_its_token() {
        assert_eq!(
            String::from_utf8(reported(&key(), Some(&[1]), "iof-0000002a")).unwrap(),
            r#"{"iof":{"report":"AQ==","token":"iof-0000002a"}}"#
        );
        assert_eq!(
            String::from_utf8(reported(&key(), None, "iof-0000002b")).unwrap(),
            r#"{"iof":{"report":"","token":"iof-0000002b"}}"#
        );
    }

    #[test]
    fn a_device_takes_the_set_from_a_patch_or_the_full_twin() {
        let patch = br#"{"iof":"AQID","led":"on","$version":7}"#;
        assert_eq!(desired_patch(patch, &key()), Ok(Some(Some(vec![1, 2, 3]))));
        assert_eq!(
            desired_patch(br#"{"iof":"","$version":8}"#, &key()),
            Ok(Some(None))
        );
        assert_eq!(desired_patch(br#"{"led":"on"}"#, &key()), Ok(None));
        let twin = br#"{"desired":{"iof":"AQ==","$version":7},"reported":{"iof":"Ag=="}}"#;
        assert_eq!(twin_desired(twin, &key()), Ok(Some(Some(vec![1]))));
    }

    #[test]
    fn a_key_has_no_character_the_agent_or_iot_hub_refuses() {
        for text in ["", "a\"b", "a\\b", "a\nb", "a.b", "$iof", "a b"] {
            assert!(Key::new(text).is_err(), "{text:?}");
        }
        assert_eq!(Key::new("iof-v1").unwrap().as_str(), "iof-v1");
    }
}
