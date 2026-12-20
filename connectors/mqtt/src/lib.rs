//! An example IoF connector for devices that speak MQTT through a broker. The broker and
//! the connector together are the device server: devices publish check-ins to the broker,
//! the connector calls IoF for each, and publishes IoF's answer back to the device.

mod connector;
mod device_server;
mod fields;
#[cfg(feature = "test-support")]
pub mod test_support;
mod topic;

pub use connector::{Answer, Connector, ConnectorKey, IofUrl, Refused, Settings};
pub use device_server::{Broker, DeviceServer, serve};
pub use fields::{DeviceFields, Fields, device_fields};
pub use topic::{DeviceId, Topics};
