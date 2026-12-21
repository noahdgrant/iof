# Azure IoT Hub device twins: the shape of the twin's documents

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-20 |
| Author | Noah Grant |
| Design | [Azure IoT Hub device twin design](../../azure-twin.md#the-document) |
| Requirements | IOF-138, IOF-140 |

## Decision

IoF's messages live under one key the developer and the operator choose, in base64: the set as the string at `properties.desired.<key>`, and the report as the string at `properties.reported.<key>.report`, beside a `token` that repeats the patch's `$rid`. `""` is a check-in with nothing to report and a refusal. The device's patch is `{"<key>":{"report":"<report>","token":"<rid>"}}`; the connector's REST body is `{"properties":{"desired":{"<key>":"<set>"}}}`. The key may not hold `"`, `\`, `.`, `$`, a space or a control character.

## Context

IoF's signature covers bytes, and the agent checks it, so the set must arrive as IoF signed it: a string of base64 carries it exactly.

The connector sees a check-in only as a twin change event, and Microsoft's documentation does not say that a patch which changes no value raises one. Without the token, every check-in with nothing to report, and every report sent again while it is pending, would be the same patch as the last, and might never reach IoF. The token, new for each check-in, makes every patch change the twin. The stand-in raises no event for a patch that changes nothing, so the tests hold the design to that reading. A change event carries the patch as the device wrote it, so it holds the report beside the token. One key leaves the rest of the twin to the application. IoT Hub refuses keys with `.`, `$` or a space, and the transport refuses `"` and `\` so it never escapes a key.

## Alternatives

- **The flags as a JSON object.** The device would trust IoT Hub with the content, and the signature would not cover it.
- **The same shape as the shadow's.** The shadow's `state` means nothing to a twin.
- **The report alone, `{"<key>":"<report>"}`.** A repeated patch would change nothing, as above.
- **The token in a property of its own beside the key.** The application's properties and IoF's would share a level, and the key would claim two names.
