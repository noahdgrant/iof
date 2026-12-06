//! A contact between a gateway and a device, and the loop that runs one for each device
//! the radio connects, as "One contact" in design/ble/v1.md says.

use std::collections::HashSet;
use std::fmt;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::frame::Control;
use crate::iof::{Answer, Failed, Iof, log};

/// A link that failed: the device left, or the radio refused.
#[derive(Debug)]
pub struct LinkError(pub String);

impl fmt::Display for LinkError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// A device the gateway is connected to, as a GATT client sees it.
pub trait Peripheral: Send {
    /// Reads the Device ID characteristic.
    fn device_id(&mut self) -> impl Future<Output = Result<String, LinkError>> + Send;

    /// Waits for the next whole message notified on Report: the device's report, or no
    /// bytes for a check-in with nothing to report. `None` once the device has gone.
    fn next_report(&mut self) -> impl Future<Output = Result<Option<Vec<u8>>, LinkError>> + Send;

    /// Writes a flag set to Flag Set, in chunks, waiting for each to be taken.
    fn write_flag_set(&mut self, set: &[u8]) -> impl Future<Output = Result<(), LinkError>> + Send;

    /// Writes an opcode to Control.
    fn control(&mut self, opcode: Control) -> impl Future<Output = Result<(), LinkError>> + Send;

    /// Ends the connection.
    fn disconnect(&mut self) -> impl Future<Output = ()> + Send;
}

/// Where connected devices come from: a radio finding devices that advertise the service.
pub trait Radio: Send {
    type Device: Peripheral + 'static;

    /// The next device, connected. `None` when the radio is closed.
    fn accept(&mut self) -> impl Future<Output = Result<Option<Self::Device>, LinkError>> + Send;
}

/// Runs one contact on a connected `device`: for each message the device notifies, makes
/// the check-in call and tells the device the result. Ends after `linger` with no message,
/// when the device goes, or when a call to IoF fails; a report the device did not get
/// Delivered for stays pending on it.
pub async fn contact<P: Peripheral>(
    device: &mut P,
    id: &str,
    iof: &Iof,
    linger: Duration,
) -> Result<(), String> {
    loop {
        let message = match tokio::time::timeout(linger, device.next_report()).await {
            Err(_) => return Ok(()),
            Ok(Err(error)) => return Err(error.to_string()),
            Ok(Ok(None)) => return Ok(()),
            Ok(Ok(Some(message))) => message,
        };
        let report = (!message.is_empty()).then_some(message);
        let answer = iof
            .check_in(id, report.as_deref())
            .await
            .map_err(|failed| match failed {
                Failed::Halted(why) | Failed::GaveUp(why) => why,
            })?;
        let sent = report.is_some();
        match answer {
            Answer::Refusal => device.control(Control::Refused).await,
            Answer::Nothing => {
                device
                    .control(if sent {
                        Control::Delivered
                    } else {
                        Control::Contact
                    })
                    .await
            }
            Answer::Set(set) => {
                if sent && let Err(error) = device.control(Control::Delivered).await {
                    return Err(error.to_string());
                }
                device.write_flag_set(&set).await
            }
        }
        .map_err(|error| error.to_string())?;
    }
}

/// Runs a contact for each device `radio` connects, several at a time, until the radio
/// closes. A device that connects while a contact with the same ID runs is disconnected, so
/// one device's calls to IoF stay in order and one at a time.
pub async fn run<R: Radio>(mut radio: R, iof: Arc<Iof>, linger: Duration) {
    let active = Arc::new(Mutex::new(HashSet::<String>::new()));
    loop {
        let mut device = match radio.accept().await {
            Ok(Some(device)) => device,
            Ok(None) => return,
            Err(error) => {
                log(&format!("the radio failed: {error}"));
                return;
            }
        };
        let (iof, active) = (iof.clone(), active.clone());
        tokio::spawn(async move {
            let id = match tokio::time::timeout(linger, device.device_id()).await {
                Ok(Ok(id)) => id,
                Ok(Err(error)) => {
                    log(&format!("cannot read the device ID: {error}"));
                    return device.disconnect().await;
                }
                Err(_) => {
                    log("the device did not give its ID in time");
                    return device.disconnect().await;
                }
            };
            if !active.lock().unwrap().insert(id.clone()) {
                log(&format!("device {id:?} is already in contact"));
                return device.disconnect().await;
            }
            if let Err(why) = contact(&mut device, &id, &iof, linger).await {
                log(&format!("device {id:?}: {why}"));
            }
            active.lock().unwrap().remove(&id);
            device.disconnect().await;
        });
    }
}
