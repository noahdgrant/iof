#!/usr/bin/env bash
# What the quickstart's container runs (docs/quickstart.md): iof-server, the Linux sample
# as a simulated device and the serial connector between them. Every start makes
# new keys, a new database and a new device: for trying IoF only.
#
# The container's output is the device's and the connector's; the server's log is
# /tmp/iof/server.log. It ends when any of the three does.
set -euo pipefail
# shellcheck source=samples/quickstart/simulated.sh
. /usr/local/lib/iof/simulated.sh

make_signing_key
# Plain HTTP, on the container's own loopback address.
write_config 127.0.0.1:8080
start_server http://127.0.0.1:8080
start_device linux-1 "$(connector_key)"
touch "$dir/ready"
wait_for_an_end quickstart
