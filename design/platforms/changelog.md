# IoF platforms design: changelog

Newest first. Each entry names the version it changed.

| Date | Version | Change | By |
|---|---|---|---|
| 2026-12-09 | 1.3 | Approved by Noah Grant. | Noah Grant |
| 2026-12-09 | 1.2 | Approved by Noah Grant. | Noah Grant |
| 2026-12-09 | 1.1 | Approved by Noah Grant. | Noah Grant |
| 2026-12-07 | 1.3 | Adds the bare metal layer: no lock, a poll from the main loop, delivery from an interrupt and a fatal error call made with interrupts off, with the board tests run on it. Draft, awaiting approval, with 1.1 and 1.2. | Noah Grant |
| 2026-12-07 | 1.2 | Adds the ThreadX layer and transport, and where they differ from FreeRTOS's, with the board tests run on it. Draft, awaiting approval, with 1.1. | Noah Grant |
| 2026-12-06 | 1.1 | The STM32L476 example is written and its board tests have run, so the design no longer calls it unwritten. Its record store is tested on the host. Draft, awaiting approval. Version 1 stays the approved one until then. | Noah Grant |
| 2026-12-06 | 1 | Approved by Noah Grant, from the 2026-12-04 interview. | Noah Grant |
| 2026-12-06 | 1 | Created: the one C struct a firmware developer fills in for a chip, the layer that turns it into the core's platform interface, and the FreeRTOS layer and transport built on it. | Noah Grant |
