//! The shadow's topics, as AWS IoT Device Shadow names them (design/aws-shadow.md,
//! Constraints): `$aws/things/<thing>/shadow/` for the classic shadow and
//! `$aws/things/<thing>/shadow/name/<shadow>/` for a named one, then `update`,
//! `update/accepted`, `update/rejected` or `update/delta`.

const THINGS: &str = "$aws/things/";

/// Which of a thing's shadows IoF's messages go through.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Shadow {
    /// The thing's classic shadow, which has no name.
    Classic,
    /// The thing's shadow of this name.
    Named(String),
}

impl Shadow {
    /// The shadow named `name`: one topic level, with no wildcard.
    pub fn named(name: &str) -> Result<Shadow, String> {
        if name.is_empty() || name.contains(['/', '+', '#', '\0']) {
            return Err(format!(
                "{name:?} is not a shadow name: it needs one topic level, with no / + or #"
            ));
        }
        Ok(Shadow::Named(name.to_owned()))
    }

    /// The topic of `thing`'s shadow that ends with `suffix`, such as `update`.
    pub fn topic(&self, thing: &str, suffix: &str) -> String {
        match self {
            Shadow::Classic => format!("{THINGS}{thing}/shadow/{suffix}"),
            Shadow::Named(name) => format!("{THINGS}{thing}/shadow/name/{name}/{suffix}"),
        }
    }

    /// The filter of every thing's topic of this shadow that ends with `suffix`. It names
    /// `$aws` in full: a filter whose first level is `+` matches no `$` topic.
    pub fn filter(&self, suffix: &str) -> String {
        self.topic("+", suffix)
    }

    /// The thing a topic of this shadow names, and what follows the shadow's part, or
    /// `None` when `topic` is not one of this shadow's.
    pub fn parse<'a>(&self, topic: &'a str) -> Option<(&'a str, &'a str)> {
        let (thing, shadow, suffix) = split(topic)?;
        (shadow == *self).then_some((thing, suffix))
    }
}

/// The thing, the shadow and the rest of a shadow topic, or `None` when `topic` is not one.
pub fn split(topic: &str) -> Option<(&str, Shadow, &str)> {
    let (thing, rest) = topic.strip_prefix(THINGS)?.split_once('/')?;
    let rest = rest.strip_prefix("shadow/")?;
    let (shadow, suffix) = match rest.strip_prefix("name/") {
        Some(named) => {
            let (name, suffix) = named.split_once('/')?;
            (Shadow::named(name).ok()?, suffix)
        }
        None => (Shadow::Classic, rest),
    };
    (!suffix.is_empty()).then_some((thing, shadow, suffix))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named() -> Shadow {
        Shadow::named("iof").unwrap()
    }

    #[test]
    fn topics_are_aws_s() {
        assert_eq!(
            Shadow::Classic.topic("sensor-7", "update"),
            "$aws/things/sensor-7/shadow/update"
        );
        assert_eq!(
            named().topic("sensor-7", "update/delta"),
            "$aws/things/sensor-7/shadow/name/iof/update/delta"
        );
    }

    #[test]
    fn filters_name_aws_in_full() {
        assert_eq!(
            Shadow::Classic.filter("update/accepted"),
            "$aws/things/+/shadow/update/accepted"
        );
        assert_eq!(
            named().filter("update/rejected"),
            "$aws/things/+/shadow/name/iof/update/rejected"
        );
    }

    #[test]
    fn a_topic_names_its_thing_and_shadow() {
        assert_eq!(
            Shadow::Classic.parse("$aws/things/a b/shadow/update/accepted"),
            Some(("a b", "update/accepted"))
        );
        assert_eq!(
            named().parse("$aws/things/a/shadow/name/iof/update/rejected"),
            Some(("a", "update/rejected"))
        );
        assert_eq!(
            split("$aws/things/a/shadow/name/other/update"),
            Some(("a", Shadow::named("other").unwrap(), "update"))
        );
    }

    #[test]
    fn another_shadow_s_topic_is_not_this_one_s() {
        assert_eq!(
            Shadow::Classic.parse("$aws/things/a/shadow/name/iof/update/accepted"),
            None
        );
        assert_eq!(named().parse("$aws/things/a/shadow/update/accepted"), None);
        assert_eq!(
            named().parse("$aws/things/a/shadow/name/iofx/update/accepted"),
            None
        );
        for topic in [
            "iof/a/check-in",
            "$aws/things/a",
            "$aws/things/a/jobs/notify",
            "$aws/things/a/shadow/",
            "$aws/things/a/shadow/name/iof",
        ] {
            assert_eq!(split(topic), None, "{topic:?}");
        }
    }

    #[test]
    fn a_shadow_name_is_one_level_without_wildcards() {
        for name in ["", "a/b", "+", "#", "a\0"] {
            assert!(Shadow::named(name).is_err(), "{name:?}");
        }
    }
}
