# IoF BLE design: changelog

Newest first. Each entry names the version it changed.

| Date | Version | Change | By |
|---|---|---|---|
| 2026-12-10 | 1.2 | The agent's BLE transport is in `agent/ports/zephyr/src/ble.c`, with the Zephyr package. Version 1.1 still holds otherwise. | Noah Grant |
| 2026-12-07 | 1.1 | The phone gateway: an Android library in Java that holds a report until the phone can reach IoF and IoF's answer until the device is in range, with the age the app allows. Approved from the interview of 2026-12-04. | Noah Grant |
| 2026-12-06 | 1 | Approved by Noah Grant, from the interview of 2026-12-04. | Noah Grant |
| 2026-12-06 | 1 | Created: the GATT service that carries flag sets and reports, the device's transport, and the Linux, Zephyr and phone gateways. | Noah Grant |
