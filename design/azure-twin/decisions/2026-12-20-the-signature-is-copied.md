# Azure IoT Hub device twins: the shared access signature is copied from iof-cli

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-20 |
| Author | Noah Grant |
| Design | [Azure IoT Hub device twin design](../../azure-twin.md#the-connector) |
| Requirements | IOF-140 |

## Decision

`connectors/azure-twin/src/hub.rs` is a copy of `Hub::parse` and `Hub::signature` from `server/iof-cli/src/convert/sources/azure_twin/mod.rs`, with a device token added. Both copies' tests check the same two literal signatures, computed by Python's `hmac`, `base64` and `urllib.parse.quote`, the second with a policy name that needs percent-encoding. They pin the signing for those inputs only, not every input, so a change to one copy's signing belongs in both. The two `parse` functions' errors differ on purpose: each names the permission its own program needs, ServiceConnect for the connector and registry read for `iof convert azure-twin`, and the connector's also refuses a device's connection string. No error of either quotes the string.

## Context

The connectors share no code with `server/`: they build alone, on their own lockfiles, and `iof-cli` is published on its own. A dependency on `iof-cli` would pull the whole CLI into the connector for forty lines, and a crate split out for them would be a published package for one function.

## Alternatives

- **A path dependency on `iof-cli`.** It brings the CLI's dependencies and ties the connector's release to the server's.
- **A new shared crate.** A third published package to keep for forty lines that do not change.
