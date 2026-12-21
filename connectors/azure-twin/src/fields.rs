//! The place to give IoF what your systems know about a device and the device does not,
//! such as a customer's tier: the values of the project's device fields defined as set by
//! the connector, which IoF's check-in call takes as `fields` (docs/connector.md). The
//! MQTT connector's `DeviceFields` carries it; its `device_fields` says what to return.

use iof_mqtt_connector::Fields;

/// Returns the fields of the device `device_id`, the twin's device ID. Write it here, or give
/// the connector your own with `DeviceFields::new`. Return every value you know each
/// time, and `None` when you can't find them out, as the MQTT connector's
/// `device_fields` says. Until you write it, it returns `None`, and the connector sends
/// no fields.
pub fn device_fields(_device_id: &str) -> Option<Fields> {
    None
}
