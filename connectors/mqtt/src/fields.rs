//! The place to give IoF what your systems know about a device and the device does not,
//! such as a customer's tier: the values of the project's device fields defined as set by
//! the connector, which IoF's check-in call takes as `fields` (docs/connector.md).

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::connector::log;

/// A device's fields: each field's name and its value, which is text.
pub type Fields = BTreeMap<String, String>;

/// Returns the fields of the device `device_id`. Write it here, or give the connector your
/// own with [`DeviceFields::new`].
///
/// The connector asks before each call to IoF for the device, so return every value you
/// know each time: IoF replaces what it had with them, and an empty map clears them. Return
/// `None` when you can't find them out, such as when your database is down: the call then
/// leaves `fields` out and the device keeps the values it has. Until you write it, it
/// returns `None`, and the connector sends no fields. It may block: it runs on a thread of
/// its own.
pub fn device_fields(_device_id: &str) -> Option<Fields> {
    None
}

type Lookup = dyn Fn(&str) -> Option<Fields> + Send + Sync;

/// How the connector finds out a device's fields, as [`device_fields`] says.
#[derive(Clone)]
pub struct DeviceFields(Arc<Lookup>);

impl DeviceFields {
    pub fn new(lookup: impl Fn(&str) -> Option<Fields> + Send + Sync + 'static) -> DeviceFields {
        DeviceFields(Arc::new(lookup))
    }

    /// The device's fields, or `None` when the lookup can't find them out or panics.
    pub(crate) async fn of(&self, device_id: &str) -> Option<Fields> {
        let lookup = self.0.clone();
        let id = device_id.to_owned();
        match tokio::task::spawn_blocking(move || lookup(&id)).await {
            Ok(fields) => fields,
            Err(error) => {
                log(&format!(
                    "device {device_id:?}: could not find out its fields, so they are left out ({error})"
                ));
                None
            }
        }
    }
}

impl std::fmt::Debug for DeviceFields {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("DeviceFields(..)")
    }
}
