//! The radio of a Linux computer with BlueZ: it connects to each device that advertises the
//! IoF service, as a GATT client over BlueZ's D-Bus service. It needs a Bluetooth adapter
//! that supports LE, and `bluetoothd` running. Nothing here runs without them, so the tests
//! drive the gateway through `sim` and `stream`, and this module is built in CI and tried
//! on hardware.

use std::time::Duration;

use bluer::gatt::remote::Characteristic;
use bluer::{
    AdapterEvent, Address, Device, DeviceEvent, DeviceProperty, DiscoveryFilter,
    DiscoveryTransport, Uuid,
};
use futures::{Stream, StreamExt, pin_mut};
use tokio::sync::mpsc;

use crate::frame::{Control, Reassembler, chunks, payload_for_mtu};
use crate::gateway::{LinkError, Peripheral, Radio};
use crate::iof::log;

/// The IoF service and its characteristics (design/ble/v1.md, "The service").
pub const SERVICE: Uuid = Uuid::from_u128(0x6f1f0001_5a3c_4c1e_9b7a_2d4e8c0a1f00);
const DEVICE_ID: Uuid = Uuid::from_u128(0x6f1f0002_5a3c_4c1e_9b7a_2d4e8c0a1f00);
const FLAG_SET: Uuid = Uuid::from_u128(0x6f1f0003_5a3c_4c1e_9b7a_2d4e8c0a1f00);
const REPORT: Uuid = Uuid::from_u128(0x6f1f0004_5a3c_4c1e_9b7a_2d4e8c0a1f00);
const CONTROL: Uuid = Uuid::from_u128(0x6f1f0005_5a3c_4c1e_9b7a_2d4e8c0a1f00);

fn link(error: impl std::fmt::Display) -> LinkError {
    LinkError(error.to_string())
}

/// A device connected through BlueZ.
pub struct BluezPeripheral {
    device: Device,
    device_id: Characteristic,
    flag_set: Characteristic,
    control: Characteristic,
    notifications: std::pin::Pin<Box<dyn Stream<Item = Vec<u8>> + Send>>,
    reports: Reassembler,
    payload: usize,
}

impl Peripheral for BluezPeripheral {
    async fn device_id(&mut self) -> Result<String, LinkError> {
        let bytes = self.device_id.read().await.map_err(link)?;
        String::from_utf8(bytes).map_err(|_| LinkError("the device ID is not UTF-8".into()))
    }

    async fn next_report(&mut self) -> Result<Option<Vec<u8>>, LinkError> {
        while let Some(chunk) = self.notifications.next().await {
            if let Ok(Some(message)) = self.reports.push(&chunk) {
                return Ok(Some(message));
            }
        }
        Ok(None)
    }

    async fn write_flag_set(&mut self, set: &[u8]) -> Result<(), LinkError> {
        for chunk in chunks(set, self.payload) {
            self.flag_set.write(&chunk).await.map_err(link)?;
        }
        Ok(())
    }

    async fn control(&mut self, opcode: Control) -> Result<(), LinkError> {
        self.control.write(&[opcode as u8]).await.map_err(link)
    }

    async fn disconnect(&mut self) {
        let _ = self.device.disconnect().await;
    }
}

/// Finds devices advertising the service and connects to each.
pub struct BluezRadio {
    connected: mpsc::UnboundedReceiver<BluezPeripheral>,
}

impl Radio for BluezRadio {
    type Device = BluezPeripheral;

    async fn accept(&mut self) -> Result<Option<BluezPeripheral>, LinkError> {
        Ok(self.connected.recv().await)
    }
}

/// Starts scanning on the default adapter. A device that advertises the service is
/// connected to each time it advertises and is not connected; after a failed connection
/// the radio waits `pause` before it tries that device again. A report longer than
/// `report_limit` bytes is dropped.
pub async fn radio(pause: Duration, report_limit: usize) -> Result<BluezRadio, LinkError> {
    let session = bluer::Session::new().await.map_err(link)?;
    let adapter = session.default_adapter().await.map_err(link)?;
    adapter.set_powered(true).await.map_err(link)?;
    adapter
        .set_discovery_filter(DiscoveryFilter {
            uuids: [SERVICE].into(),
            transport: DiscoveryTransport::Le,
            duplicate_data: true,
            ..Default::default()
        })
        .await
        .map_err(link)?;
    let events = adapter.discover_devices().await.map_err(link)?;
    let (connected, accepted) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        // Keeps the session and the scan alive for as long as the radio is.
        let _session = session;
        pin_mut!(events);
        while let Some(event) = events.next().await {
            if let AdapterEvent::DeviceAdded(address) = event {
                match adapter.device(address) {
                    Ok(device) => {
                        tokio::spawn(watch(
                            device,
                            address,
                            connected.clone(),
                            pause,
                            report_limit,
                        ));
                    }
                    Err(error) => log(&format!("{address}: {error}")),
                }
            }
        }
    });
    Ok(BluezRadio {
        connected: accepted,
    })
}

/// Connects to one device each time it advertises the service and is not connected. After a
/// contact the device must advertise again (BlueZ reports each advertisement as a change of
/// the signal strength) before the gateway connects again, so the firmware decides when it
/// reaches IoF.
async fn watch(
    device: Device,
    address: Address,
    connected: mpsc::UnboundedSender<BluezPeripheral>,
    pause: Duration,
    report_limit: usize,
) {
    let Ok(mut events) = device.events().await else {
        return;
    };
    // The advertisement that made BlueZ report the device is the first one.
    let mut advertised = true;
    loop {
        let advertises = device
            .uuids()
            .await
            .ok()
            .flatten()
            .is_some_and(|uuids| uuids.contains(&SERVICE));
        if advertised && advertises && !device.is_connected().await.unwrap_or(true) {
            match open(&device, report_limit).await {
                Ok(peripheral) => {
                    advertised = false;
                    if connected.send(peripheral).is_err() {
                        return;
                    }
                }
                Err(error) => {
                    log(&format!("{address}: cannot connect: {error}"));
                    let _ = device.disconnect().await;
                    tokio::time::sleep(pause).await;
                }
            }
        }
        match events.next().await {
            None => return,
            Some(DeviceEvent::PropertyChanged(DeviceProperty::Rssi(_))) => advertised = true,
            Some(_) => {}
        }
    }
}

/// Connects, finds the service's characteristics and subscribes to Report.
async fn open(device: &Device, report_limit: usize) -> Result<BluezPeripheral, LinkError> {
    device.connect().await.map_err(link)?;
    let mut found = [None, None, None, None];
    for service in device.services().await.map_err(link)? {
        if service.uuid().await.map_err(link)? != SERVICE {
            continue;
        }
        for characteristic in service.characteristics().await.map_err(link)? {
            let uuid = characteristic.uuid().await.map_err(link)?;
            for (slot, wanted) in found.iter_mut().zip([DEVICE_ID, FLAG_SET, REPORT, CONTROL]) {
                if uuid == wanted {
                    *slot = Some(characteristic.clone());
                }
            }
        }
    }
    let [Some(device_id), Some(flag_set), Some(report), Some(control)] = found else {
        return Err(LinkError(
            "the device lacks a characteristic of the service".into(),
        ));
    };
    let payload = payload_for_mtu(flag_set.mtu().await.map_err(link)?);
    let notifications = report.notify().await.map_err(link)?;
    Ok(BluezPeripheral {
        device: device.clone(),
        device_id,
        flag_set,
        control,
        notifications: Box::pin(notifications),
        reports: Reassembler::new(report_limit),
        payload,
    })
}
