# AWS IoT Device Shadow: the document's shape

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-20 |
| Author | Noah Grant |
| Design | [AWS IoT Device Shadow design](../../aws-shadow.md#the-document) |
| Requirements | IOF-82, IOF-138, IOF-139 |

## Decision

- The set goes in `state.desired.<key>` and the report in `state.reported.<key>`, each a JSON string of standard base64 with padding. The key is one the firmware developer and the operator choose; IoF sets no default.
- A check-in with nothing to report is `""` in `reported`. A refusal of the report is `""` in `desired`: a set is never empty, so neither marker can be mistaken for a message. The device does nothing with a refusal, as on the plain topics.
- The device ID is the thing name.
- A device's update carries a `clientToken` of its own, new for each check-in; the connector's carries `iof-connector`.

## Context

A shadow holds JSON, and the agent checks a set's signature over its bytes, so the set cannot be rewritten as JSON. A `null` would remove the key from the shadow rather than say something, so the markers are strings.

## Alternatives

- **The set as JSON flags.** IoF's signature covers bytes, and the device would have to trust the shadow service with the content.
- **A marker object, such as `{"refused": true}`.** The device would parse two shapes for one key.
- **Separate keys for the set and the refusal.** The delta would carry the one that changed, and the device would need both to know which came last.
