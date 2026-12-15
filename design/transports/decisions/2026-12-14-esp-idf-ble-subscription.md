# Transports: with encryption required, ESP-IDF BLE holds the report until the link is encrypted

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-14 |
| Author | Noah Grant |
| Design | [transports design](../../transports.md) |
| Requirements | IOF-329 |

## Decision

When `CONFIG_IOF_BLE_REQUIRE_ENCRYPTION` is set, a gateway may subscribe to Report over an unencrypted link, and the ESP-IDF transport notifies nothing until the link is encrypted. Device ID, Flag Set and Control need an encrypted link as the [BLE design](../../ble.md) says.

## Context

NimBLE, as ESP-IDF 5.4 includes it, has no characteristic flag that makes a subscription need an encrypted link: it adds the client configuration descriptor of a notifying characteristic itself. The Zephyr transport refuses the write. A report names the device's flags and their states, so it must not go to a gateway that has not paired.

## Alternatives

**A descriptor of the transport's own.** NimBLE adds its own descriptor to a notifying characteristic, so there would be two.

**Start security from the transport when a gateway connects.** The application owns the NimBLE host and its security settings.
