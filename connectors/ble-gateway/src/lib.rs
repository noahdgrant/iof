//! An IoF connector for devices that reach it over Bluetooth Low Energy through a
//! gateway. The gateway finds devices that advertise the IoF GATT service, connects to
//! each, calls IoF's check-in call for what the device sends, and writes IoF's answer to
//! the device. design/ble.md says how.

pub mod fields;
pub mod frame;
pub mod gateway;
pub mod iof;
pub mod sim;
pub mod stream;

#[cfg(feature = "bluez")]
pub mod bluez;
