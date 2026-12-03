//! The topics devices and the connector use, as README.md's "The topics" says. Every topic
//! is under a root the operator chooses, and the device ID is one topic level.

/// A device ID the connector can put in a topic and in IoF's URL: one topic level, neither
/// empty nor `.` or `..`. A URL drops a `.` or `..` path segment, even percent-encoded, so
/// such an ID would make the connector call a path IoF does not have.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DeviceId(String);

impl DeviceId {
    /// `text` as a device ID, or `None` when it cannot be one.
    pub fn new(text: &str) -> Option<DeviceId> {
        (!matches!(text, "" | "." | "..") && !text.contains('/')).then(|| DeviceId(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The topics under one root, such as `iof`.
#[derive(Clone, Debug)]
pub struct Topics {
    root: String,
}

impl Topics {
    /// The topics under `root`, which is one or more topic levels with no wildcard.
    pub fn new(root: &str) -> Result<Topics, String> {
        if root.is_empty() || root.split('/').any(str::is_empty) || root.contains(['+', '#', '\0'])
        {
            return Err(format!(
                "{root:?} is not a topic root: it needs one or more non-empty levels, with no + or #"
            ));
        }
        Ok(Topics {
            root: root.to_owned(),
        })
    }

    /// The filter the connector subscribes to: every device's check-ins.
    pub fn check_ins(&self) -> String {
        format!("{}/+/check-in", self.root)
    }

    /// Where `device_id` publishes its check-ins.
    pub fn check_in(&self, device_id: &str) -> String {
        format!("{}/{device_id}/check-in", self.root)
    }

    /// Where the connector publishes `device_id`'s flag sets.
    pub fn flag_set(&self, device_id: &str) -> String {
        format!("{}/{device_id}/flag-set", self.root)
    }

    /// Where the connector tells `device_id` that IoF refused its report.
    pub fn refusal(&self, device_id: &str) -> String {
        format!("{}/{device_id}/refusal", self.root)
    }

    /// The device's level in a check-in topic, or `None` when `topic` is not one.
    /// `DeviceId::new` says whether the level can be a device ID.
    pub fn check_in_level<'a>(&self, topic: &'a str) -> Option<&'a str> {
        topic
            .strip_prefix(self.root.as_str())?
            .strip_prefix('/')?
            .strip_suffix("/check-in")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn topics() -> Topics {
        Topics::new("fleet/iof").unwrap()
    }

    #[test]
    fn check_in_topic_names_its_device() {
        let topics = topics();
        assert_eq!(topics.check_ins(), "fleet/iof/+/check-in");
        assert_eq!(
            topics.check_in_level("fleet/iof/sensor-7/check-in"),
            Some("sensor-7")
        );
        assert_eq!(topics.check_in_level(&topics.check_in("a b")), Some("a b"));
        assert_eq!(topics.check_in_level("fleet/iof/../check-in"), Some(".."));
        assert_eq!(topics.check_in_level("fleet/iof//check-in"), Some(""));
    }

    #[test]
    fn other_topics_name_no_device() {
        let topics = topics();
        assert_eq!(topics.check_in_level("fleet/iof/a/flag-set"), None);
        assert_eq!(topics.check_in_level("fleet/iofx/a/check-in"), None);
        assert_eq!(topics.check_in_level("other/a/check-in"), None);
    }

    #[test]
    fn device_id_is_one_level_that_a_url_keeps() {
        for text in ["", ".", "..", "a/b", "/"] {
            assert_eq!(DeviceId::new(text), None, "{text:?}");
        }
        assert_eq!(DeviceId::new(".a").unwrap().as_str(), ".a");
        assert_eq!(DeviceId::new("...").unwrap().as_str(), "...");
    }

    #[test]
    fn answer_topics_are_under_the_device() {
        assert_eq!(topics().flag_set("sensor-7"), "fleet/iof/sensor-7/flag-set");
        assert_eq!(topics().refusal("sensor-7"), "fleet/iof/sensor-7/refusal");
    }

    #[test]
    fn root_is_levels_without_wildcards() {
        for root in ["", "/iof", "iof/", "a//b", "iof/+", "iof/#", "io\0f"] {
            assert!(Topics::new(root).is_err(), "{root:?}");
        }
        assert!(Topics::new("iof").is_ok());
    }
}
