//! Devices over a link that delays, reorders, duplicates and drops messages, and that
//! sleep between check-ins (IOF-279 to IOF-281; design/protocol.md, Over a poor link).
//!
//! The device is the C agent core and the server is an iof-server program. The test is
//! the link between them: each message waits in the air until the test delivers, copies
//! or drops it, so nothing here depends on time. A report is confirmed to the device
//! only when a copy reaches IoF, as the connector interface requires of a transport.
//!
//! `IOF_SERVER_BIN_DIR` names the folder holding `iof-server` and `iof`.

#[path = "../../../../agent/rust/iof-agent/tests/support/mod.rs"]
mod support;

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::MutexGuard;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use iof_agent::flags::FAST_BOOT;
use serde_json::{Value, json};
use support::{Device, Firmware, serial};

iof_agent::app!(Firmware);

fn bin(name: &str) -> PathBuf {
    let dir = std::env::var_os("IOF_SERVER_BIN_DIR")
        .expect("IOF_SERVER_BIN_DIR, the folder of iof-server and iof, is not set");
    Path::new(&dir).join(name)
}

fn vectors(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../protocol/vectors")
        .join(name)
}

struct Server {
    process: Child,
    url: String,
    operator: String,
    connector: String,
    _dir: tempfile::TempDir,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

impl Server {
    /// An iof-server on a port of its own that signs with the shared test key 1.
    fn start() -> Self {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let key = dir.path().join("signing-key.pem");
        std::fs::copy(vectors("keys/key-1-private.pem"), &key).unwrap();
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
        let config = dir.path().join("iof.toml");
        std::fs::write(
            &config,
            format!(
                "listen = \"127.0.0.1:0\"\ndatabase = \"{}\"\ninsecure_http = true\n\
                 max_body_bytes = 65536\nrequest_timeout_seconds = 30\n\
                 rate_limit_requests = 100000\nrate_limit_window_seconds = 60\n\n\
                 [signer]\nkind = \"file\"\npath = \"{}\"\nkey_id = 1\n",
                dir.path().join("iof.db").display(),
                key.display(),
            ),
        )
        .unwrap();
        let init = Command::new(bin("iof-server"))
            .arg("init")
            .arg(&config)
            .arg("test")
            .stderr(Stdio::null())
            .output()
            .unwrap();
        assert!(init.status.success());
        let operator = String::from_utf8(init.stdout).unwrap().trim().to_owned();
        let mut process = Command::new(bin("iof-server"))
            .arg("serve")
            .arg(&config)
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(process.stderr.take().unwrap()).lines();
        let url = loop {
            let line = lines
                .next()
                .expect("iof-server stopped before serving")
                .unwrap();
            eprintln!("{line}");
            if let Some(url) = line.strip_prefix("iof-server: serving ") {
                break url.to_owned();
            }
        };
        // The rest is read, so the server never blocks on a full pipe.
        std::thread::spawn(move || {
            for line in lines.map_while(Result::ok) {
                // Every request is logged; a passing one says nothing here.
                if !line.ends_with(" 200") && !line.ends_with(" 201") && !line.ends_with(" 204") {
                    eprintln!("{line}");
                }
            }
        });
        let mut server = Server {
            process,
            url,
            operator,
            connector: String::new(),
            _dir: dir,
        };
        let key = server.iof(&["key", "new", "link", "connector"]);
        server.connector = serde_json::from_str::<Value>(&key).unwrap()["key"]
            .as_str()
            .unwrap()
            .to_owned();
        server
    }

    /// Runs the `iof` tool as the operator, and gives what it printed.
    fn iof(&self, args: &[&str]) -> String {
        let output = Command::new(bin("iof"))
            .args(args)
            .env("IOF_SERVER", &self.url)
            .env("IOF_KEY", &self.operator)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "iof {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    fn get(&self, path: &str) -> Value {
        let mut answer = ureq::get(format!("{}{path}", self.url))
            .header("Authorization", format!("Bearer {}", self.operator))
            .call()
            .unwrap();
        serde_json::from_str(&answer.body_mut().read_to_string().unwrap()).unwrap()
    }

    /// The connector's check-in call: the flag set IoF answers with, if any.
    fn check_in(&self, report: Option<&[u8]>) -> Option<Vec<u8>> {
        let body = match report {
            Some(report) => json!({"report": BASE64.encode(report)}),
            None => json!({}),
        };
        let mut answer = ureq::post(format!("{}/connector/v1/devices/dev-1/check-ins", self.url))
            .header("Authorization", format!("Bearer {}", self.connector))
            .header("Content-Type", "application/json")
            .send(body.to_string())
            .unwrap();
        let answer: Value =
            serde_json::from_str(&answer.body_mut().read_to_string().unwrap()).unwrap();
        answer["flag_set"]
            .as_str()
            .map(|set| BASE64.decode(set).unwrap())
    }
}

/// A report in the air: its bytes and the sequence number the device took it under.
#[derive(Clone)]
struct Report {
    bytes: Vec<u8>,
    sequence: u32,
}

struct Link {
    server: Server,
    device: Device,
    /// Flag sets on their way to the device.
    down: Vec<Vec<u8>>,
    /// Reports on their way to IoF.
    up: Vec<Report>,
    /// How often IoF started asking the device for a full report, after its first.
    asked: usize,
    asking: bool,
    _serial: MutexGuard<'static, ()>,
}

impl Link {
    /// A server with the flag `fast-boot`, off, and a device that has not checked in.
    fn new() -> Self {
        let serial = serial();
        let server = Server::start();
        server.iof(&["flag", "new", "fast-boot"]);
        server.iof(&["flag", "set", "fast-boot", "off"]);
        let device = Device::new();
        device.start().unwrap();
        Link {
            server,
            device,
            down: Vec::new(),
            up: Vec::new(),
            asked: 0,
            asking: false,
            _serial: serial,
        }
    }

    /// The same, with the device settled: IoF holds its full report and it holds the
    /// set IoF last issued.
    fn settled() -> Self {
        let mut link = Self::new();
        link.settle();
        link.asked = 0;
        link
    }

    fn set(&self, value: &str) {
        self.server.iof(&["flag", "set", "fast-boot", value]);
    }

    /// The device wakes and checks in, with no report. The answer is in the air.
    fn check_in(&mut self) {
        let set = self.server.check_in(None);
        self.answered(set);
    }

    fn answered(&mut self, set: Option<Vec<u8>>) {
        self.down.extend(set);
        let asking = self.record()["full_report_requested"] == true;
        self.asked += usize::from(asking && !self.asking);
        self.asking = asking;
    }

    /// The device sends what it has to report, if anything.
    fn send(&mut self) -> Option<Report> {
        let mut buf = [0; 1024];
        let report = match iof_agent::take_report(&mut buf) {
            Ok(taken) => Report {
                bytes: buf[..taken.len].to_vec(),
                sequence: taken.sequence,
            },
            Err(iof_agent::Error::NoReport) => return None,
            Err(error) => panic!("no report: {error:?}"),
        };
        self.up.push(report.clone());
        Some(report)
    }

    /// A copy of `report` reaches IoF, with no word of it to the device.
    fn arrive(&mut self, report: &Report) {
        let set = self.server.check_in(Some(&report.bytes));
        self.answered(set);
    }

    /// A copy of `report` reaches IoF and the device hears it did.
    fn deliver(&mut self, report: &Report) {
        self.arrive(report);
        iof_agent::report_delivered(report.sequence);
    }

    /// A copy of `set` reaches the device, which may refuse it.
    fn receive(&mut self, set: &[u8]) {
        let _ = iof_agent::receive(set);
        iof_agent::contact();
    }

    /// The link works again: check-ins until neither side has anything to send.
    fn settle(&mut self) {
        for _ in 0..10 {
            self.check_in();
            let down = std::mem::take(&mut self.down);
            let quiet = down.is_empty();
            for set in down {
                self.receive(&set);
            }
            self.up.clear();
            match self.send() {
                Some(report) => self.deliver(&report),
                None if quiet => {
                    self.up.clear();
                    return;
                }
                None => {}
            }
            self.up.clear();
        }
        panic!("the device and IoF did not settle in 10 check-ins");
    }

    fn record(&self) -> Value {
        self.server.get("/v1/devices/dev-1")
    }

    /// What IoF shows of the device, without the times of its check-ins.
    fn shown(&self) -> Value {
        let mut record = self.record();
        let fields = record.as_object_mut().unwrap();
        fields.remove("first_check_in");
        fields.remove("last_check_in");
        record
    }

    fn change_log(&self) -> Value {
        self.server.get("/v1/change-log")
    }

    /// The state IoF shows the device reported for `fast-boot`.
    fn reported(&self) -> String {
        let record = self.record();
        record["flags"]
            .as_array()
            .unwrap()
            .iter()
            .find(|flag| flag["name"] == "fast-boot")
            .and_then(|flag| flag["state"].as_str())
            .unwrap_or("nothing")
            .to_owned()
    }

    /// The device runs `on`, IoF shows it so and holds no change as pending.
    fn assert_ends(&self, on: bool) {
        assert_eq!(iof_agent::is_on(FAST_BOOT), on);
        assert_eq!(self.reported(), if on { "on_trial" } else { "off" });
        let record = self.record();
        for flag in record["flags"].as_array().unwrap() {
            assert_eq!(flag["pending"], false, "{record}");
        }
        assert_eq!(record["full_report_requested"], false);
    }
}

/// IOF-279: sets that are lost, and a device that sleeps through many changes.
#[test]
fn a_device_ends_on_the_last_set_after_long_sleeps_and_losses() {
    let mut link = Link::settled();

    // Three changes while the device sleeps, then a set lost at each of three check-ins.
    link.set("on");
    link.set("off");
    link.set("on");
    for _ in 0..3 {
        link.check_in();
        assert_eq!(link.down.len(), 1);
        link.down.clear();
    }
    link.settle();

    link.assert_ends(true);
    assert_eq!(link.asked, 0);
}

/// IOF-279, IOF-280: old and repeated sets reach the device after newer ones.
#[test]
fn old_and_repeated_sets_do_not_take_the_device_back() {
    let mut link = Link::settled();
    let mut sets = Vec::new();
    for value in ["on", "off", "on"] {
        link.set(value);
        link.check_in();
        sets.push(link.down.pop().unwrap());
    }

    // Newest first, then the others late, each twice.
    for set in [&sets[2], &sets[0], &sets[1], &sets[2], &sets[0]] {
        link.receive(set);
        assert!(iof_agent::is_on(FAST_BOOT));
    }
    link.settle();

    link.assert_ends(true);
    assert_eq!(link.asked, 0);
}

/// IOF-280, IOF-281: copies of changes-only reports that arrive late, out of order or
/// twice change nothing and ask for nothing.
#[test]
fn late_and_repeated_reports_change_nothing_and_ask_for_nothing() {
    let mut link = Link::settled();
    let mut sent = Vec::new();
    for value in ["on", "off", "on"] {
        link.set(value);
        link.check_in();
        let set = link.down.pop().unwrap();
        link.receive(&set);
        // The first copy gets no confirmation, so the device sends it again.
        sent.push(link.send().unwrap());
        let again = link.send().unwrap();
        link.deliver(&again);
    }
    let shown = link.shown();
    let log = link.change_log();

    for report in [2, 0, 1, 1, 2, 0] {
        let report = sent[report].clone();
        link.arrive(&report);
        assert_eq!(link.shown(), shown);
    }

    assert_eq!(link.change_log(), log);
    assert_eq!(link.asked, 0);
    link.settle();
    link.assert_ends(true);
}

/// IOF-280: of two takes of one report, the older can arrive last. It changes nothing.
#[test]
fn an_older_take_arriving_after_a_newer_one_changes_nothing() {
    let mut link = Link::settled();
    link.set("on");
    link.check_in();
    let set = link.down.pop().unwrap();
    link.receive(&set);
    let older = link.send().unwrap();
    iof_agent::confirm(FAST_BOOT);
    let newer = link.send().unwrap();
    assert_eq!(older.sequence, newer.sequence);
    link.arrive(&newer);
    let shown = link.shown();

    link.arrive(&older);

    assert_eq!(link.shown(), shown);
    assert_eq!(link.reported(), "confirmed");
    assert_eq!(link.asked, 0);
}

/// IOF-280: the same, with a restart between the two takes, after which the device
/// itself no longer knows what the older one said.
#[test]
fn an_older_take_from_before_a_restart_changes_nothing() {
    let mut link = Link::settled();
    link.set("on");
    link.check_in();
    let set = link.down.pop().unwrap();
    link.receive(&set);
    let older = link.send().unwrap();
    iof_agent::confirm(FAST_BOOT);
    link.device.restart(false).unwrap();
    let newer = link.send().unwrap();
    assert_eq!(older.sequence, newer.sequence);
    link.deliver(&newer);
    let shown = link.shown();

    link.arrive(&older);

    assert_eq!(link.shown(), shown);
    assert_eq!(link.reported(), "confirmed");
    assert_eq!(link.asked, 0);
}

/// IOF-280, IOF-126: a repeat of the full report IoF has already recorded does not
/// answer a request made since.
#[test]
fn a_repeated_full_report_does_not_cancel_a_request() {
    let mut link = Link::new();
    link.check_in();
    let set = link.down.pop().unwrap();
    link.receive(&set);
    let full = link.send().unwrap();
    link.deliver(&full);
    link.server.iof(&["device", "report", "dev-1"]);

    link.arrive(&full);

    assert_eq!(link.record()["full_report_requested"], true);
    assert_eq!(link.down.len(), 1, "the set carrying the request");
}

/// IOF-280, IOF-22: a copy taken before a crash arrives after the report of the revert,
/// under the same sequence number. The flag stays shown as reverted.
#[test]
fn a_report_from_before_a_crash_does_not_undo_a_revert() {
    let mut link = Link::settled();
    link.set("on");
    link.check_in();
    let set = link.down.pop().unwrap();
    link.receive(&set);
    let before = link.send().unwrap();
    assert!(iof_agent::is_on(FAST_BOOT));
    link.device.restart(true).unwrap();
    let after = link.send().unwrap();
    assert_eq!(before.sequence, after.sequence);
    link.deliver(&after);
    assert_eq!(link.reported(), "reverted");

    link.arrive(&before);

    assert_eq!(link.reported(), "reverted");
    assert_eq!(link.asked, 0);
}

/// IOF-280, IOF-281: a late copy of an old full report neither replaces what IoF has
/// since heard nor makes IoF ask for another.
#[test]
fn a_late_full_report_changes_nothing_and_asks_for_nothing() {
    let mut link = Link::settled();
    link.server.iof(&["device", "report", "dev-1"]);
    link.check_in();
    let set = link.down.pop().unwrap();
    link.receive(&set);
    let full = link.send().unwrap();
    assert!(full.sequence > 0);
    link.deliver(&full);
    link.set("on");
    link.settle();
    link.asked = 0;
    let shown = link.shown();

    link.arrive(&full);

    assert_eq!(link.shown(), shown);
    assert_eq!(link.asked, 0);
    link.settle();
    link.assert_ends(true);
}

/// IOF-280, IOF-281: a late copy of the device's first report reads as a restarted
/// device would, so IoF keeps its record and asks once.
#[test]
fn a_late_first_report_changes_nothing_and_is_asked_after_once() {
    let mut link = Link::new();
    link.check_in();
    let set = link.down.pop().unwrap();
    link.receive(&set);
    let first = link.send().unwrap();
    assert_eq!(first.sequence, 0);
    link.deliver(&first);
    link.set("on");
    link.settle();
    link.asked = 0;
    let flags = link.record()["flags"].clone();

    link.arrive(&first);
    link.arrive(&first);

    assert_eq!(link.record()["flags"], flags);
    assert_eq!(link.asked, 1);
    link.settle();
    link.assert_ends(true);
}

/// IOF-280, IOF-112: a late copy of an old signature refusal, which names no set, does
/// not mark a set the device never received.
#[test]
fn a_late_copy_of_a_signature_refusal_marks_no_later_set() {
    let mut link = Link::new();
    link.check_in();
    let mut corrupted = link.down.pop().unwrap();
    *corrupted.last_mut().unwrap() ^= 1;
    link.receive(&corrupted);
    let refusal = link.send().unwrap();
    link.deliver(&refusal);
    assert_eq!(link.record()["refusal"]["reason"], "signature");
    link.settle();
    assert_eq!(link.record()["refusal"], Value::Null);
    link.server.iof(&["device", "report", "dev-1"]);
    link.set("on");
    // The set that carries both is lost.
    link.check_in();
    link.down.clear();
    let shown = link.shown();

    link.arrive(&refusal);

    assert_eq!(link.shown(), shown);
}

/// IOF-281: a report the device was told had arrived, and IoF never had, is a real gap.
#[test]
fn a_lost_report_is_a_gap_that_brings_a_full_report() {
    let mut link = Link::settled();
    link.set("on");
    link.check_in();
    let set = link.down.pop().unwrap();
    link.receive(&set);
    // A transport that breaks its promise: it confirms a report that never arrived.
    let lost = link.send().unwrap();
    iof_agent::report_delivered(lost.sequence);
    assert_eq!(link.asked, 0);

    iof_agent::confirm(FAST_BOOT);
    let next = link.send().unwrap();
    link.deliver(&next);

    assert_eq!(link.asked, 1);
    link.settle();
    assert_eq!(link.reported(), "confirmed");
    assert_eq!(link.record()["full_report_requested"], false);
}

/// IOF-280: a device that lost its store starts its sequence again, and IoF hears it.
#[test]
fn a_factory_reset_device_is_heard_again() {
    let mut link = Link::settled();
    link.set("on");
    link.settle();
    link.set("off");
    link.settle();
    link.set("on");
    link.settle();

    link.device = Device::new();
    link.device.start().unwrap();
    link.settle();

    link.assert_ends(true);
}

/// IOF-19, IOF-280: a check-in with no change sends nothing and writes nothing.
#[test]
fn check_ins_with_no_change_write_nothing() {
    let mut link = Link::settled();
    let shown = link.shown();
    let log = link.change_log();

    for _ in 0..20 {
        link.check_in();
        assert!(link.down.is_empty());
        assert!(link.send().is_none());
    }

    assert_eq!(link.shown(), shown);
    assert_eq!(link.change_log(), log);
}

/// A pseudo-random sequence that is the same on every run (xorshift64).
struct Dice(u64);

impl Dice {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as usize
    }
}

/// IOF-279 to IOF-281: every fault at once. Messages stay in the air for any number of
/// steps, arrive in any order, any number of times or never, while the operator changes
/// the flag and the device sleeps.
#[test]
fn every_fault_at_once_ends_on_the_last_set_with_a_clean_log() {
    for seed in [1, 2, 3, 4, 5, 6, 7, 8] {
        let mut dice = Dice(seed);
        let mut link = Link::settled();
        let mut sets: Vec<Vec<u8>> = Vec::new();
        let mut reports: Vec<Report> = Vec::new();
        let log_before = link.change_log()["entries"].as_array().unwrap().len();
        let (mut value, mut changes) = (false, 0);

        for _ in 0..200 {
            match dice.below(8) {
                0 => {
                    value = !value;
                    changes += 1;
                    link.set(if value { "on" } else { "off" });
                }
                1 => link.check_in(),
                2 => {
                    link.send();
                }
                // A copy reaches the device, perhaps not for the first time.
                3 if !sets.is_empty() => {
                    let set = sets[dice.below(sets.len())].clone();
                    link.receive(&set);
                }
                // A copy reaches IoF, and the device may hear of it.
                4 if !reports.is_empty() => {
                    let report = reports[dice.below(reports.len())].clone();
                    if dice.below(2) == 0 {
                        link.deliver(&report);
                    } else {
                        link.arrive(&report);
                    }
                }
                // A message is lost for good.
                5 if !sets.is_empty() => {
                    sets.swap_remove(dice.below(sets.len()));
                }
                6 if !reports.is_empty() => {
                    reports.swap_remove(dice.below(reports.len()));
                }
                _ => {}
            }
            sets.append(&mut link.down);
            reports.append(&mut link.up);
        }
        value = !value;
        changes += 1;
        link.set(if value { "on" } else { "off" });
        link.settle();

        link.assert_ends(value);
        // Every report was confirmed only after it arrived, so there was no gap. The
        // one thing that may be asked after is a late copy of the first report.
        assert!(link.asked <= 1, "seed {seed}: asked {} times", link.asked);
        let log = link.change_log()["entries"].as_array().unwrap().len();
        assert_eq!(log - log_before, changes, "seed {seed}");
    }
}
