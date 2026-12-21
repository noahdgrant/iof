#!/usr/bin/env bash
# Runs the connector conformance suite against a real Azure IoT Hub, for a person who has a
# test hub of their own; nothing in CI runs it, and no test touches Azure (IOF-141;
# design/azure-twin.md, Validation). The adapter runs the connector against the hub's twin
# REST API and the Event Hubs-compatible endpoint its twin change events are routed to, and
# simulates each device as an MQTT client of the hub, under a twin property of each run's
# own. The suite runs one check at a time, since IoT Hub takes one connection for each device.
#
# It needs the devices conformance-a and conformance-b in the hub's registry, a route of
# twin change events to the endpoint, and a consumer group of the endpoint's for it alone.
# IOTHUB_CONNECTION_STRING is a shared access policy's with ServiceConnect and DeviceConnect,
# such as iothubowner, and EVENTHUB_CONNECTION_STRING the endpoint's, with its EntityPath.
# The README's "Run it against IoT Hub" says more. It builds iof-server and the suite as the
# conformance test does, and leaves the twin properties it wrote in the hub.
#
# Usage: connectors/azure-twin/scripts/try-against-azure.sh CONSUMER_GROUP
#   CONSUMER_GROUP  the endpoint's consumer group the connector reads in
set -euo pipefail
[ $# -eq 1 ] || { sed -n 's/^# \{0,1\}//; /^Usage:/,$p' "$0" | sed -n '1,2p' >&2; exit 2; }
: "${IOTHUB_CONNECTION_STRING:?give the connection string of a policy of the hub}"
: "${EVENTHUB_CONNECTION_STRING:?give the connection string of the endpoint}"
cd "$(dirname "${BASH_SOURCE[0]}")/.."
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
cargo build --locked --release --bin iof-azure-twin-adapter
(cd ../../server && cargo build --locked --release --bin iof-server)
(cd ../../tests/conformance && cargo build --locked --release --bin iof-conformance)
../../tests/conformance/target/release/iof-conformance connector check --one-at-a-time \
  ../../server/target/release/iof-server --time-limit-ms 30000 -- \
  target/release/iof-azure-twin-adapter --hub --consumer-group "$1"
