//! An IoF connector that carries flag sets and reports through AWS IoT Device Shadow
//! (design/aws-shadow.md). It takes each device's report from its shadow's
//! `update/accepted`, calls IoF's check-in call through the MQTT connector's library, and
//! writes IoF's answer into the shadow's desired state.

#[doc(hidden)]
pub mod cli;
mod device_server;
pub mod document;
mod fields;
pub mod shadow;
pub mod stand_in;
mod tls;

pub use device_server::{Broker, DeviceServer, Documents, serve};
pub use fields::device_fields;
pub use tls::Tls;
