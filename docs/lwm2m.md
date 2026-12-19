# Connect devices over LwM2M

<!-- group: Firmware -->

A device that already speaks LwM2M 1.0 or 1.1 to an Eclipse Leshan server takes its flag sets through that server.

## On the device

The agent has an LwM2M transport on [Zephyr](zephyr.md#5-connect-it-to-the-lwm2m-client) only.

## At the device server

The [Leshan connector](../connectors/lwm2m-leshan/README.md) runs in your Eclipse Leshan server.

## How far it's taken

An example to copy or adapt. The connector has its own tests, not the conformance suite, and an end-to-end test on `native_sim`. It [has passed](../research/2026-12-04-signing-cost-spike.md) on the STM32L476 Discovery kit with LwM2M 1.1.
