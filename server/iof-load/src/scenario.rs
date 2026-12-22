//! The scenario the operator gives (IOF-248): the fleet's size and its check-in pattern, read
//! from a TOML file and echoed whole in the results.

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// A fleet and how it checks in. Every field is the operator's: the harness sets no default.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    /// A name for the results.
    pub name: String,
    /// How many simulated devices check in.
    pub devices: usize,
    /// How many flags each device's firmware declares. The harness turns the first on for
    /// every device and disables it during the run, and turns the second on for the share
    /// that changes.
    pub flags: usize,
    /// Each device checks in once in each interval, the fleet spread evenly over it.
    pub interval_seconds: u64,
    /// The share of devices, from 0 to 1, that have a flag turned on when the run starts.
    pub changing_share: f64,
    /// The share of devices, from 0 to 1, that go quiet when the run starts and all come
    /// back together after the gap, each with a full report, as after an outage.
    pub reconnecting_share: f64,
    pub gap_seconds: u64,
    /// When in the run the first flag is disabled.
    pub disable_after_seconds: u64,
    /// How long the measured run lasts.
    pub duration_seconds: u64,
    /// Whether the scenario offers more check-ins than the servers serve, to find their
    /// ceiling (IOF-408). Then a check-in refused with 503 is expected, the disable is tried
    /// again while it is refused, and a device may end the run without the set that disables
    /// the flag; otherwise any of them fails the run.
    pub overload: bool,
    /// Whether a webhook endpoint the harness serves and a plugin the servers run receive
    /// the fleet's check-in events (IOF-408). The run then needs the plugin's name.
    pub receivers: bool,
}

impl Scenario {
    /// Reads and checks a scenario file's text.
    pub fn parse(text: &str) -> Result<Self, String> {
        let scenario: Self = toml::from_str(text).map_err(|error| error.to_string())?;
        scenario.check()?;
        Ok(scenario)
    }

    /// Refuses a scenario the harness cannot run, or one whose run ends before every device
    /// could get the set that disables the flag.
    fn check(&self) -> Result<(), String> {
        if self.devices == 0 {
            return Err("devices must be above 0".into());
        }
        if self.interval_seconds == 0 {
            return Err("interval_seconds must be above 0".into());
        }
        for (name, share) in [
            ("changing_share", self.changing_share),
            ("reconnecting_share", self.reconnecting_share),
        ] {
            if !(0.0..=1.0).contains(&share) {
                return Err(format!("{name} must be from 0 to 1"));
            }
        }
        let needed = if self.changing_share > 0.0 { 2 } else { 1 };
        if self.flags < needed {
            return Err(format!(
                "flags must be at least {needed}: the first is disabled during the run, and the second turned on for the share that changes"
            ));
        }
        let last = self.disable_after_seconds.max(self.gap_seconds) + 2 * self.interval_seconds;
        if self.duration_seconds < last {
            return Err(format!(
                "duration_seconds must be at least {last}: two intervals after the later of disable_after_seconds and gap_seconds, so every device can get the set that disables the flag"
            ));
        }
        Ok(())
    }

    pub fn interval(&self) -> Duration {
        Duration::from_secs(self.interval_seconds)
    }

    pub fn gap(&self) -> Duration {
        Duration::from_secs(self.gap_seconds)
    }

    pub fn disable_after(&self) -> Duration {
        Duration::from_secs(self.disable_after_seconds)
    }

    pub fn duration(&self) -> Duration {
        Duration::from_secs(self.duration_seconds)
    }

    /// The ID of the device at `index`.
    pub fn device_id(&self, index: usize) -> String {
        let width = (self.devices - 1).to_string().len();
        format!("load-{index:0width$}")
    }

    /// The flags' names, in order.
    pub fn flag_names(&self) -> Vec<String> {
        (0..self.flags).map(|n| format!("load-{n}")).collect()
    }

    /// Whether the device at `index` is among those that have a flag turned on. They are
    /// spread evenly over the fleet.
    pub fn changes(&self, index: usize) -> bool {
        picked(index, self.changing_share)
    }

    /// Whether the device at `index` is among those that reconnect after the gap. They are
    /// picked from the other end of the fleet, so the two shares overlap as little as they
    /// can.
    pub fn reconnects(&self, index: usize) -> bool {
        picked(self.devices - 1 - index, self.reconnecting_share)
    }

    /// When in each interval the device at `index` checks in.
    pub fn offset(&self, index: usize) -> Duration {
        self.interval().mul_f64(index as f64 / self.devices as f64)
    }
}

/// Whether `index` is picked when a share of every index is, spread evenly: exactly
/// `floor(n × share)` of the first `n` are.
fn picked(index: usize, share: f64) -> bool {
    ((index + 1) as f64 * share).floor() > (index as f64 * share).floor()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(devices: usize, changing: f64) -> String {
        format!(
            "name = \"t\"\ndevices = {devices}\nflags = 3\ninterval_seconds = 10\n\
             changing_share = {changing}\nreconnecting_share = 0.25\ngap_seconds = 30\n\
             disable_after_seconds = 20\nduration_seconds = 50\noverload = false\n\
             receivers = false\n"
        )
    }

    #[test]
    fn reads_every_field() {
        let scenario = Scenario::parse(&text(100, 0.1)).unwrap();
        assert_eq!(scenario.devices, 100);
        assert_eq!(scenario.flags, 3);
        assert_eq!(scenario.interval(), Duration::from_secs(10));
        assert_eq!(scenario.gap(), Duration::from_secs(30));
        assert_eq!(scenario.disable_after(), Duration::from_secs(20));
        assert_eq!(scenario.duration(), Duration::from_secs(50));
    }

    #[test]
    fn has_no_defaults_and_no_unknown_fields() {
        let short = text(100, 0.1).replace("gap_seconds = 30\n", "");
        assert!(Scenario::parse(&short).unwrap_err().contains("gap_seconds"));
        let more = format!("{}extra = 1\n", text(100, 0.1));
        assert!(Scenario::parse(&more).unwrap_err().contains("extra"));
    }

    #[test]
    fn refuses_what_it_cannot_run() {
        for (from, to, says) in [
            ("devices = 100", "devices = 0", "devices"),
            (
                "interval_seconds = 10",
                "interval_seconds = 0",
                "interval_seconds",
            ),
            (
                "changing_share = 0.1",
                "changing_share = 1.5",
                "changing_share",
            ),
            (
                "reconnecting_share = 0.25",
                "reconnecting_share = -0.1",
                "reconnecting_share",
            ),
            ("flags = 3", "flags = 1", "flags"),
            (
                "duration_seconds = 50",
                "duration_seconds = 49",
                "duration_seconds",
            ),
        ] {
            let error = Scenario::parse(&text(100, 0.1).replace(from, to)).unwrap_err();
            assert!(error.contains(says), "{to}: {error}");
        }
        // With no share changing, one flag is enough.
        let one = text(100, 0.0).replace("flags = 3", "flags = 1");
        Scenario::parse(&one).unwrap();
    }

    #[test]
    fn picks_each_share_evenly() {
        let scenario = Scenario::parse(&text(1000, 0.1)).unwrap();
        let changing: Vec<usize> = (0..1000).filter(|&n| scenario.changes(n)).collect();
        assert_eq!(changing.len(), 100);
        assert!(changing.windows(2).all(|pair| pair[1] - pair[0] == 10));
        assert_eq!((0..1000).filter(|&n| scenario.reconnects(n)).count(), 250);
        let none = Scenario::parse(&text(10, 0.0)).unwrap();
        assert!((0..10).all(|n| !none.changes(n)));
    }

    #[test]
    fn spreads_the_fleet_over_the_interval_and_names_each_device() {
        let scenario = Scenario::parse(&text(100, 0.1)).unwrap();
        assert_eq!(scenario.offset(0), Duration::ZERO);
        assert_eq!(scenario.offset(50), Duration::from_secs(5));
        assert_eq!(scenario.device_id(7), "load-07");
        assert_eq!(scenario.flag_names(), ["load-0", "load-1", "load-2"]);
    }
}
