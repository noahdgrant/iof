//! One connection to the broker: the MQTT transport (iof-mqtt-link) on rust-mqtt, over any
//! stream the firmware has connected. The firmware calls [`run`] again after it ends. It
//! knows no chip and no network stack, so the computer's end-to-end test runs it too
//! (agent/rust/mqtt-link/examples).

use core::num::NonZero;
use core::sync::atomic::{AtomicBool, Ordering};

use embassy_futures::select::{Either, select};
use embassy_time::{Duration, Instant, Timer, with_timeout};
use embedded_io_async::{Read, Write};
use iof_mqtt_link::{Link, Message};
use rust_mqtt::Bytes;
use rust_mqtt::buffer::BumpBuffer;
use rust_mqtt::client::Client;
use rust_mqtt::client::event::Event;
use rust_mqtt::client::options::{
    ConnectOptions, PublicationOptions, SubscriptionOptions, TopicReference,
};
use rust_mqtt::config::KeepAlive;
use rust_mqtt::types::{MqttString, PacketIdentifier, TopicFilter, TopicName};

/// How often the session looks for something to send.
const LOOP_MS: u64 = 100;

/// What the firmware decides about when the device talks (IOF-101).
#[derive(Clone, Copy)]
pub struct Timing {
    /// A check-in with nothing to report goes this often: the longest a flag change waits
    /// to reach the device.
    pub checkin_period: Duration,
    /// A report that was not delivered is sent again this often.
    pub report_retry: Duration,
    /// How long the broker has to answer: to connect and subscribe, and to take and
    /// acknowledge a check-in.
    pub answer_timeout: Duration,
}

/// The client: two subscriptions, and one publication at a time each way.
type Mqtt<'a, 'c, T> = Client<'a, 'c, T, BumpBuffer<'c>, 2, 1, 1, 0, 0, 0, 0>;

/// Why a session ended.
#[derive(Clone, Copy, Debug)]
pub enum Ended {
    /// The connection or the protocol failed.
    Connection,
    /// The broker did not answer in time.
    NoAnswer,
    /// The broker refused a subscription.
    NotSubscribed,
}

/// Connects as `client_id` over `stream`, subscribes, checks in, and then checks in each
/// period and sends each report, until the connection fails. `buffer` holds one received
/// message: the largest flag set and its topic. `report_ready` is what
/// [`iof_agent::App::report_ready`] sets.
pub async fn run<T: Read + Write>(
    stream: T,
    client_id: &str,
    link: &mut Link<'_>,
    buffer: &mut [u8],
    report_ready: &AtomicBool,
    timing: Timing,
) -> Ended {
    let largest = NonZero::new(buffer.len() as u32).unwrap_or(NonZero::<u32>::MIN);
    let mut buffer = BumpBuffer::new(buffer);
    let mut client = Mqtt::<T>::new(&mut buffer);
    let ended = match with_timeout(
        timing.answer_timeout,
        connect(&mut client, stream, client_id, largest, link, timing),
    )
    .await
    {
        Ok(Ok(())) => exchange(&mut client, link, report_ready, timing).await,
        Ok(Err(ended)) => ended,
        Err(_) => Ended::NoAnswer,
    };
    // A check-in still waiting went with the connection, so its report is sent again.
    link.gave_up();
    ended
}

async fn connect<'c, T: Read + Write>(
    client: &mut Mqtt<'_, 'c, T>,
    stream: T,
    client_id: &str,
    largest: NonZero<u32>,
    link: &mut Link<'_>,
    timing: Timing,
) -> Result<(), Ended> {
    // The check-ins keep the connection alive: the broker waits for two periods.
    let keep_alive =
        u16::try_from(timing.checkin_period.as_secs().saturating_mul(2)).unwrap_or(u16::MAX);
    let keep_alive = NonZero::new(keep_alive).unwrap_or(NonZero::<u16>::MIN);
    let options = ConnectOptions::new()
        .clean_start()
        .keep_alive(KeepAlive::Seconds(keep_alive))
        .maximum_packet_size(largest);
    let client_id = MqttString::from_str(client_id).map_err(|_| Ended::Connection)?;
    client
        .connect(stream, &options, Some(client_id))
        .await
        .map_err(|_| Ended::Connection)?;
    let options = SubscriptionOptions::new().at_least_once();
    for topic in [link.flag_set_topic(), link.refusal_topic()] {
        let topic = MqttString::from_str(topic).map_err(|_| Ended::Connection)?;
        let filter = TopicFilter::new(topic).ok_or(Ended::Connection)?;
        client
            .subscribe(filter, &options)
            .await
            .map_err(|_| Ended::Connection)?;
    }
    let mut subscribed = 0;
    while subscribed < 2 {
        match client.poll().await.map_err(|_| Ended::Connection)? {
            Event::Suback(suback) if suback.reason_code.is_success() => subscribed += 1,
            Event::Suback(_) => return Err(Ended::NotSubscribed),
            Event::Publish(publish) => received(link, &publish),
            _ => {}
        }
        // SAFETY: the event, which alone pointed into the buffer, is gone.
        unsafe { client.buffer_mut().reset() };
    }
    Ok(())
}

/// Passes a message to the link. A flag set the core refuses is reported by the core, and
/// one it could not store is offered again at the next check-in.
fn received(link: &mut Link<'_>, publish: &rust_mqtt::client::event::Publish<'_, 0, 0>) {
    if let TopicReference::Name(topic) = &publish.topic {
        let _ = link.receive(topic.as_ref().as_str(), publish.message.as_ref());
    }
}

/// The check-in that waits for its PUBACK.
struct Waiting {
    packet: PacketIdentifier,
    since: Instant,
}

async fn exchange<T: Read + Write>(
    client: &mut Mqtt<'_, '_, T>,
    link: &mut Link<'_>,
    report_ready: &AtomicBool,
    timing: Timing,
) -> Ended {
    // The first check-in goes at once.
    let mut waiting = None;
    let mut checked_in: Option<Instant> = None;
    let mut reported = Instant::now();
    loop {
        if let Some(Waiting { since, .. }) = waiting {
            if since.elapsed() >= timing.answer_timeout {
                return Ended::NoAnswer;
            }
        } else {
            let report_due = report_ready.swap(false, Ordering::Relaxed)
                || reported.elapsed() >= timing.report_retry;
            let check_in_due = checked_in.is_none_or(|at| at.elapsed() >= timing.checkin_period);
            let mut message = None;
            if report_due {
                reported = Instant::now();
                // With no report, the check-in below says why when the core fails.
                message = link.report_send().ok();
            }
            // A report is a check-in too.
            let report = message.is_some();
            if !report && check_in_due {
                message = link.check_in().ok();
            }
            if report || check_in_due {
                checked_in = Some(Instant::now());
            }
            if let Some(message) = message {
                // A publish ends when the broker's end has the bytes, which a dead
                // connection never does.
                match with_timeout(timing.answer_timeout, publish(client, message)).await {
                    Ok(Some(packet)) => {
                        waiting = Some(Waiting {
                            packet,
                            since: Instant::now(),
                        });
                    }
                    Ok(None) => return Ended::Connection,
                    Err(_) => return Ended::NoAnswer,
                }
            }
        }
        // Only the wait for a packet's first bytes is cut short by the timer.
        let header = match select(client.poll_header(), Timer::after_millis(LOOP_MS)).await {
            Either::First(Ok(header)) => header,
            Either::First(Err(_)) => return Ended::Connection,
            Either::Second(()) => continue,
        };
        match with_timeout(timing.answer_timeout, client.poll_body(header)).await {
            Ok(Ok(Event::Publish(publish))) => received(link, &publish),
            Ok(Ok(Event::PublishAcknowledged(puback))) => {
                if waiting.as_ref().map(|w| w.packet) == Some(puback.packet_identifier) {
                    waiting = None;
                    link.published();
                }
            }
            // An MQTT 5 PUBACK of 0x80 or more.
            Ok(Ok(Event::PublishRejected(rejected))) => {
                if waiting.as_ref().map(|w| w.packet) == Some(rejected.packet_identifier) {
                    waiting = None;
                    link.gave_up();
                }
            }
            Ok(Ok(_)) => {}
            Ok(Err(_)) => return Ended::Connection,
            Err(_) => return Ended::NoAnswer,
        }
        // SAFETY: the event, which alone pointed into the buffer, is gone.
        unsafe { client.buffer_mut().reset() };
    }
}

/// Publishes a check-in at QoS 1, and returns its packet identifier.
async fn publish<T: Read + Write>(
    client: &mut Mqtt<'_, '_, T>,
    message: Message<'_>,
) -> Option<PacketIdentifier> {
    let topic = TopicName::new(MqttString::from_str(message.topic).ok()?)?;
    let options = PublicationOptions::new(TopicReference::Name(topic)).at_least_once();
    client
        .publish(&options, Bytes::from(message.payload))
        .await
        .ok()?
}
