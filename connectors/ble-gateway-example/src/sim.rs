//! Simulated devices: the device's side of the IoF GATT service in memory, speaking the
//! chunks and opcodes of design/ble/v1.md, and a radio that connects them to a gateway.
//! The conformance adapter and the tests use them; the framing is the real framing.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::mpsc;

use crate::frame::{Control, Reassembler, chunks};
use crate::gateway::{LinkError, Peripheral, Radio};

/// What a simulated device was sent.
#[derive(Debug, PartialEq, Eq)]
pub enum Received {
    /// A flag set, as the device reassembled it.
    Set(Vec<u8>),
    /// The gateway wrote Refused.
    Refusal,
}

enum ToDevice {
    FlagSetChunk(Vec<u8>),
    Control(Vec<u8>),
}

/// The gateway's view of one simulated device.
pub struct SimPeripheral {
    id: String,
    payload: usize,
    reports: Reassembler,
    notifications: mpsc::UnboundedReceiver<Vec<u8>>,
    to_device: mpsc::UnboundedSender<ToDevice>,
}

impl Peripheral for SimPeripheral {
    async fn device_id(&mut self) -> Result<String, LinkError> {
        Ok(self.id.clone())
    }

    async fn next_report(&mut self) -> Result<Option<Vec<u8>>, LinkError> {
        while let Some(chunk) = self.notifications.recv().await {
            // A chunk the reader drops is dropped with its message, as on a real link.
            if let Ok(Some(message)) = self.reports.push(&chunk) {
                return Ok(Some(message));
            }
        }
        Ok(None)
    }

    async fn write_flag_set(&mut self, set: &[u8]) -> Result<(), LinkError> {
        for chunk in chunks(set, self.payload) {
            self.to_device
                .send(ToDevice::FlagSetChunk(chunk))
                .map_err(|_| LinkError("the device has gone".into()))?;
        }
        Ok(())
    }

    async fn control(&mut self, opcode: Control) -> Result<(), LinkError> {
        self.to_device
            .send(ToDevice::Control(vec![opcode as u8]))
            .map_err(|_| LinkError("the device has gone".into()))
    }

    async fn disconnect(&mut self) {
        self.notifications.close();
    }
}

/// Connects simulated devices to a gateway, and says what each was sent.
pub struct SimNetwork {
    payload: usize,
    limit: usize,
    connections: mpsc::UnboundedSender<SimPeripheral>,
    received: Mutex<HashMap<String, Inbox>>,
    controls: Arc<Mutex<HashMap<String, Vec<Control>>>>,
}

/// What the simulated devices with one ID were sent, across their connections.
struct Inbox {
    sender: mpsc::UnboundedSender<Received>,
    receiver: Arc<tokio::sync::Mutex<mpsc::UnboundedReceiver<Received>>>,
}

/// The gateway's end of a [`SimNetwork`].
pub struct SimRadio {
    connections: mpsc::UnboundedReceiver<SimPeripheral>,
}

impl Radio for SimRadio {
    type Device = SimPeripheral;

    async fn accept(&mut self) -> Result<Option<SimPeripheral>, LinkError> {
        Ok(self.connections.recv().await)
    }
}

/// A connected simulated device, which can notify more messages on its connection.
pub struct SimDevice {
    notify: mpsc::UnboundedSender<Vec<u8>>,
    payload: usize,
}

impl SimDevice {
    /// Notifies `message` on Report, as the device does when the firmware sends a report.
    pub fn notify(&self, message: &[u8]) {
        for chunk in chunks(message, self.payload) {
            let _ = self.notify.send(chunk);
        }
    }
}

impl SimNetwork {
    /// A network whose chunks carry `payload` bytes of message at most, and whose devices
    /// drop a flag set longer than `limit` bytes, as a device does past its buffer.
    pub fn new(payload: usize, limit: usize) -> (SimNetwork, SimRadio) {
        let (connections, accepted) = mpsc::unbounded_channel();
        (
            SimNetwork {
                payload,
                limit,
                connections,
                received: Mutex::new(HashMap::new()),
                controls: Arc::default(),
            },
            SimRadio {
                connections: accepted,
            },
        )
    }

    /// A device with `id` connects. As the transport does when the gateway subscribes, it
    /// notifies its first message: `report`, or no bytes for a check-in with nothing to
    /// report.
    pub fn connect(&self, id: &str, report: Option<&[u8]>) -> SimDevice {
        let (notify, notifications) = mpsc::unbounded_channel();
        let (to_device, mut from_gateway) = mpsc::unbounded_channel();
        let device = SimDevice {
            notify,
            payload: self.payload,
        };
        device.notify(report.unwrap_or_default());
        let sender = self
            .received
            .lock()
            .unwrap()
            .entry(id.to_owned())
            .or_insert_with(|| {
                let (sender, receiver) = mpsc::unbounded_channel();
                Inbox {
                    sender,
                    receiver: Arc::new(tokio::sync::Mutex::new(receiver)),
                }
            })
            .sender
            .clone();
        let mut sets = Reassembler::new(self.limit);
        let controls = self.controls.clone();
        let id_for_controls = id.to_owned();
        tokio::spawn(async move {
            while let Some(written) = from_gateway.recv().await {
                match written {
                    ToDevice::FlagSetChunk(chunk) => {
                        if let Ok(Some(set)) = sets.push(&chunk) {
                            let _ = sender.send(Received::Set(set));
                        }
                    }
                    ToDevice::Control(bytes) => {
                        let opcode = match bytes.as_slice() {
                            [byte] => Control::from_byte(*byte),
                            _ => None,
                        };
                        let Some(opcode) = opcode else { continue };
                        controls
                            .lock()
                            .unwrap()
                            .entry(id_for_controls.clone())
                            .or_default()
                            .push(opcode);
                        if opcode == Control::Refused {
                            let _ = sender.send(Received::Refusal);
                        }
                    }
                }
            }
        });
        let _ = self.connections.send(SimPeripheral {
            id: id.to_owned(),
            payload: self.payload,
            reports: Reassembler::new(usize::MAX),
            notifications,
            to_device,
        });
        device
    }

    /// The opcodes the devices with `id` were written, in order.
    pub fn controls(&self, id: &str) -> Vec<Control> {
        self.controls
            .lock()
            .unwrap()
            .get(id)
            .cloned()
            .unwrap_or_default()
    }

    /// The next thing the devices with `id` were sent, waiting at most `timeout`.
    pub async fn receive(&self, id: &str, timeout: Duration) -> Option<Received> {
        let receiver = self
            .received
            .lock()
            .unwrap()
            .get(id)
            .map(|received| received.receiver.clone())?;
        let mut receiver = receiver.lock().await;
        tokio::time::timeout(timeout, receiver.recv())
            .await
            .ok()
            .flatten()
    }
}
