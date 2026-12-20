#!/usr/bin/env bash
# Runs the connector conformance suite against a real AWS IoT account, for a person who has a
# test account of their own; nothing in CI runs it, and no test touches AWS (design/aws-shadow.md,
# Validation). The adapter runs the connector and simulates each device as an MQTT client of
# AWS IoT, with the shadow service AWS's own, on a named shadow of each run's own.
#
# It needs a certificate that AWS IoT accepts, attached to a policy that lets its client IDs
# (iof-connector-*, iof-device-*) connect, and lets them publish to, subscribe to and receive
# every thing's $aws/things/*/shadow/name/* topics: the conformance devices' things are named
# conformance-a and conformance-b. The README's "Run it against AWS IoT" says more. It builds
# iof-server and the suite as the conformance test does, and leaves the shadows it wrote in
# the account.
#
# Usage: connectors/aws-shadow/scripts/try-against-aws.sh ENDPOINT CA_FILE CERT_FILE KEY_FILE
#   ENDPOINT   the account's data endpoint, such as abc123-ats.iot.eu-west-1.amazonaws.com
#   CA_FILE    the CA that signed AWS IoT's certificate, such as AmazonRootCA1.pem
#   CERT_FILE  the certificate, and KEY_FILE its private key, both PEM files
set -euo pipefail
[ $# -eq 4 ] || { sed -n 's/^# \{0,1\}//; /^Usage:/,$p' "$0" | sed -n '1,4p' >&2; exit 2; }
endpoint=$1 ca=$(realpath "$2") cert=$(realpath "$3") key=$(realpath "$4")
cd "$(dirname "${BASH_SOURCE[0]}")/.."
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
cargo build --locked --release --bin iof-aws-shadow-adapter
(cd ../../server && cargo build --locked --release --bin iof-server)
(cd ../../tests/conformance && cargo build --locked --release --bin iof-conformance)
../../tests/conformance/target/release/iof-conformance connector check \
  ../../server/target/release/iof-server --time-limit-ms 20000 -- \
  target/release/iof-aws-shadow-adapter --broker "$endpoint:8883" --no-stand-in \
  --ca-file "$ca" --cert-file "$cert" --key-file "$key"
