//! What the connector's programs share on their command lines and in their environment.

/// `HOST:PORT`.
pub fn address(text: &str) -> Result<(String, u16), String> {
    text.rsplit_once(':')
        .filter(|(host, _)| !host.is_empty())
        .and_then(|(host, port)| Some((host.to_owned(), port.parse().ok()?)))
        .ok_or_else(|| format!("{text:?} is not HOST:PORT"))
}

/// The environment variable that holds the hub's connection string.
pub const HUB_CONNECTION_STRING: &str = "IOTHUB_CONNECTION_STRING";

/// The environment variable that holds the Event Hubs connection string.
pub const EVENTS_CONNECTION_STRING: &str = "EVENTHUB_CONNECTION_STRING";

/// The value of the environment variable `name`, or why there is none.
pub fn secret(name: &str) -> Result<String, String> {
    match std::env::var(name) {
        Ok(value) if !value.trim().is_empty() => Ok(value),
        _ => Err(format!("{name} is not set")),
    }
}
