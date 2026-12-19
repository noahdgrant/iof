# Connect devices over TCP

<!-- group: Firmware -->

A device that opens a TCP connection sends IoF's messages one to a line.

## On the device

The agent has no TCP transport. Write one as the [custom protocol guide](custom-protocol.md) says.

## At the device server

The [TCP connector](../connectors/tcp/README.md) is itself the device server. It is an example, not one to put in front of a fleet: its line protocol has no device authentication and no encryption.

## How far it's taken

An example to copy or adapt. It has the conformance suite and unit tests, but no end-to-end test with the agent and no run on hardware.
