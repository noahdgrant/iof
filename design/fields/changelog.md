# IoF custom fields design: changelog

Newest first. Each entry names the version it changed.

| Date | Version | Change | By |
|---|---|---|---|
| 2026-12-10 | 3 | A device field can be marked as reported by devices: the firmware sets its values, a report carries them, only a connector delivers them, no operator sets them, and each value shows its source and time. Draft, awaiting approval. | Noah Grant |
| 2026-12-09 | 2 | A group's conditions can be not equal, in or not in a list, or a semantic version comparison on the firmware version or a field marked as a version; it holds the devices that meet all of them or any, and one with no value meets none on that field. Draft, awaiting approval. | Noah Grant |
| 2026-12-08 | 1 | Created and approved by Noah Grant's decisions of 2026-12-08: field definitions, values on devices and flags, groups defined by fields, and how the API, `iof` and the web UI set and show them. | Noah Grant |
