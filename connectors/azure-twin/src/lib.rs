//! An IoF connector that carries flag sets and reports through Azure IoT Hub device twins
//! (design/azure-twin.md). It takes each device's report from the twin change events IoT Hub
//! routes to Event Hubs, calls IoF's check-in call through the MQTT connector's library, and
//! writes IoF's answer into the twin's desired properties through IoT Hub's REST API.

#[doc(hidden)]
pub mod cli;
mod device_server;
pub mod document;
pub mod event_hubs;
pub mod feed;
mod fields;
pub mod hub;
pub mod stand_in;
pub mod twins;

pub use device_server::{DeviceServer, Documents, serve};
pub use fields::device_fields;
