#!/usr/bin/env bash
# What the quickstart's container runs (docs/quickstart.md): iof-server with the rollout
# schedules plugin, the Linux sample as three simulated devices, and the serial connector
# between each and the server. Every start makes new keys, a new database and new devices:
# for trying IoF only.
#
# The container's output is linux-1's and its connector's; linux-2's and linux-3's is in
# /tmp/iof/<device>.log, and the server's in /tmp/iof/server.log. It ends when any of its
# programs does.
set -euo pipefail
# shellcheck source=samples/quickstart/simulated.sh
. /usr/local/lib/iof/simulated.sh

make_signing_key
# Plain HTTP, on the container's own loopback address. The server installs the plugin the
# image built, and turns it on, at its start.
write_config 127.0.0.1:8080 '[[plugins]]
file = "/usr/local/lib/iof/iof-plugin-rollout-schedules.wasm"
enabled = true
'
start_server http://127.0.0.1:8080
# The grant docs/plugins.md gives it, by the first key, a system admin's.
iof plugin grant rollout-schedules --in-project default --level project-admin \
  --event flag.setting_set --event flag.limits_set --event flag.disabled \
  --event flag.enabled --event flag.deleted --event flag.state_set \
  --event flag.frozen \
  --storage-bytes 65536 --clock >/dev/null
key="$(connector_key)"
start_device linux-1 "$key"
# Two more devices, so a percentage rollout has devices to move through.
for device in linux-2 linux-3; do
  start_device "$device" "$key" >"$dir/$device.log" 2>&1
done
touch "$dir/ready"
wait_for_an_end quickstart
