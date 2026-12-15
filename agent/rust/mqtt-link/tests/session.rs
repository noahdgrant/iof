//! The Embassy sample's MQTT session against brokers that misbehave, which the end-to-end
//! test's broker never does: one that stops acknowledging, one that acknowledges another
//! publish, one that rejects a publish and one that refuses a subscription.

// The sample's session, built here so a computer runs what the board runs.
#[path = "../../../../samples/embassy/mqtt/src/session.rs"]
mod session;

use core::convert::Infallible;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use embassy_time::Duration;
use embedded_io_async::{ErrorType, Read, Write};
use iof_agent_test_support::{Device, Firmware, serial};
use iof_mqtt_link::{Buffers, Link, Settings, topics_len};
use session::{Ended, Timing};

iof_agent::app!(Firmware);

/// The broker's answer to its first PUBLISH, from that PUBLISH's packet identifier.
type Reply = fn(u16) -> Vec<u8>;

/// An MQTT 5 broker that sends `answers` (a CONNACK and the SUBACKs of the two
/// subscriptions), answers the first PUBLISH with `reply` if it has one, and otherwise
/// says nothing and acknowledges no TCP data: as embassy-net's does, a flush after a
/// PUBLISH never ends.
struct ScriptedBroker {
    answers: Vec<u8>,
    reply: Option<Reply>,
    publishes: Arc<AtomicUsize>,
    capture: Option<Vec<u8>>,
    stalled: bool,
}

impl ScriptedBroker {
    fn new(answers: &[u8], reply: Option<Reply>, publishes: Arc<AtomicUsize>) -> Self {
        Self {
            answers: answers.to_vec(),
            reply,
            publishes,
            capture: None,
            stalled: false,
        }
    }

    /// Counts a whole PUBLISH once its bytes are in, and answers or stalls.
    fn published(&mut self, packet: &[u8]) {
        let mut at = 1;
        let mut length = 0;
        let mut shift = 0;
        loop {
            let byte = packet[at];
            at += 1;
            length |= usize::from(byte & 0x7f) << shift;
            shift += 7;
            if byte & 0x80 == 0 {
                break;
            }
        }
        let topic = usize::from(u16::from_be_bytes([packet[at], packet[at + 1]]));
        let id_at = at + 2 + topic;
        let id = u16::from_be_bytes([packet[id_at], packet[id_at + 1]]);
        assert_eq!(packet.len(), at + length);
        let count = self.publishes.fetch_add(1, Ordering::SeqCst) + 1;
        match self.reply {
            Some(reply) if count == 1 => self.answers.extend(reply(id)),
            _ => self.stalled = true,
        }
    }
}

impl ErrorType for ScriptedBroker {
    type Error = Infallible;
}

impl Read for ScriptedBroker {
    async fn read(&mut self, buffer: &mut [u8]) -> Result<usize, Infallible> {
        if self.answers.is_empty() {
            std::future::pending::<()>().await;
        }
        let length = buffer.len().min(self.answers.len());
        buffer[..length].copy_from_slice(&self.answers[..length]);
        self.answers.drain(..length);
        Ok(length)
    }
}

impl Write for ScriptedBroker {
    async fn write(&mut self, buffer: &[u8]) -> Result<usize, Infallible> {
        // PUBLISH is packet type 3.
        if self.capture.is_none() && buffer.first().is_some_and(|first| first >> 4 == 3) {
            self.capture = Some(Vec::new());
        }
        if let Some(mut packet) = self.capture.take() {
            packet.extend_from_slice(buffer);
            match complete(&packet) {
                true => self.published(&packet),
                false => self.capture = Some(packet),
            }
        }
        Ok(buffer.len())
    }

    async fn flush(&mut self) -> Result<(), Infallible> {
        if self.stalled {
            std::future::pending::<()>().await;
        }
        Ok(())
    }
}

/// Whether `packet` holds all of the packet its header describes.
fn complete(packet: &[u8]) -> bool {
    let mut at = 1;
    let mut length = 0;
    let mut shift = 0;
    loop {
        let Some(&byte) = packet.get(at) else {
            return false;
        };
        at += 1;
        length |= usize::from(byte & 0x7f) << shift;
        shift += 7;
        if byte & 0x80 == 0 {
            return packet.len() >= at + length;
        }
    }
}

const CONNACK: [u8; 5] = [0x20, 0x03, 0x00, 0x00, 0x00];
const SUBACKS: [u8; 12] = [
    0x90, 0x04, 0x00, 0x01, 0x00, 0x01, // SUBACK of packet 1
    0x90, 0x04, 0x00, 0x02, 0x00, 0x01, // SUBACK of packet 2
];

/// Runs the sample's session against a broker that sends `answers`, and returns how it
/// ended (`None` if it did not in 30 s) and how many PUBLISHes the broker got.
async fn run(
    answers: &[u8],
    reply: Option<Reply>,
    checkin_period: Duration,
) -> (Option<Ended>, usize) {
    let device = Device::new();
    device.start().unwrap();
    let mut report = [0; 256];
    let mut topics = [0; topics_len(3, 5)];
    let mut link = Link::new(
        Settings {
            root: c"iof",
            device_id: c"dev-1",
        },
        Buffers {
            report: &mut report,
            topics: &mut topics,
        },
    )
    .unwrap();
    let publishes = Arc::new(AtomicUsize::new(0));
    let broker = ScriptedBroker::new(answers, reply, publishes.clone());
    let timing = Timing {
        checkin_period,
        report_retry: Duration::from_secs(3600),
        answer_timeout: Duration::from_secs(1),
    };
    let mut message = [0; 1024];
    let ready = AtomicBool::new(false);

    let session = session::run(broker, "dev-1", &mut link, &mut message, &ready, timing);
    let ended = tokio::time::timeout(std::time::Duration::from_secs(30), session)
        .await
        .ok();
    (ended, publishes.load(Ordering::SeqCst))
}

/// Runs a future to its end. The guard of `serial()` stays outside it, so no lock is held across an await.
fn block_on<T>(future: impl core::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

fn all_answers() -> Vec<u8> {
    [CONNACK.as_slice(), SUBACKS.as_slice()].concat()
}

#[test]
fn a_publish_the_broker_never_takes_ends_the_session() {
    let _serial = serial();
    block_on(async {
        let (ended, publishes) = run(&all_answers(), None, Duration::from_secs(3600)).await;

        assert!(matches!(ended, Some(Ended::NoAnswer)), "{ended:?}");
        assert_eq!(publishes, 1);
    });
}

#[test]
fn a_puback_for_another_publish_is_not_the_answer() {
    let _serial = serial();
    block_on(async {
        // Not the identifier of the check-in: it must not count as delivered, so the session
        // goes on waiting and gives up.
        let wrong: Reply = |id| {
            let id = id.wrapping_add(1).to_be_bytes();
            vec![0x40, 0x04, id[0], id[1], 0x00, 0x00]
        };
        let (ended, publishes) = run(&all_answers(), Some(wrong), Duration::from_secs(3600)).await;

        assert!(matches!(ended, Some(Ended::NoAnswer)), "{ended:?}");
        assert_eq!(publishes, 1);
    });
}

#[test]
fn a_publish_the_broker_rejects_is_sent_again_at_the_next_check_in() {
    let _serial = serial();
    block_on(async {
        // Reason code 0x80, unspecified error. The session stops waiting for the check-in and
        // makes the next one a period later, which the broker then leaves unanswered.
        let reject: Reply = |id| {
            let id = id.to_be_bytes();
            vec![0x40, 0x04, id[0], id[1], 0x80, 0x00]
        };
        let (ended, publishes) = run(&all_answers(), Some(reject), Duration::from_secs(1)).await;

        assert!(matches!(ended, Some(Ended::NoAnswer)), "{ended:?}");
        assert_eq!(publishes, 2);
    });
}

#[test]
fn a_refused_subscription_ends_the_session() {
    let _serial = serial();
    block_on(async {
        let answers = [
            CONNACK.as_slice(),
            &[0x90, 0x04, 0x00, 0x01, 0x00, 0x80], // SUBACK of packet 1: unspecified error
            &[0x90, 0x04, 0x00, 0x02, 0x00, 0x01],
        ]
        .concat();
        let (ended, publishes) = run(&answers, None, Duration::from_secs(3600)).await;

        assert!(matches!(ended, Some(Ended::NotSubscribed)), "{ended:?}");
        assert_eq!(publishes, 0);
    });
}
