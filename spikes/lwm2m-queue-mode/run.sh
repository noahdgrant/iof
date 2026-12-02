#!/usr/bin/env bash
# Spike: write a flag set to a private object on a Zephyr Queue Mode client
# through Leshan, and read back its report.
#
#   run.sh VERSION DELAY [FLAG_SET_BYTES]
#
# VERSION is 1.0 or 1.1, the client's LwM2M version. DELAY is the seconds the
# client waits between a complete write and its report: 0 reports inside the
# Queue Mode listening window, 6 after the client has stopped listening.
#
# Needs a Zephyr 4.3 workspace and SDK (docs/agents/how-to-run.md, "Zephyr
# workspace"): either `west` on PATH with ZEPHYR_BASE and ZEPHYR_SDK_INSTALL_DIR
# set, or an ~/zephyr-iof/env.sh that sets them up, which the script sources.
# Also needs Maven on a JDK of 17 or later (set JAVA_HOME if `mvn -v` shows an
# older one); the first run downloads Leshan and the Maven plugins.
# Logs go to $OUT (default /tmp/iof-lwm2m-spike).
# Exits 0 when Leshan got the expected report and the client saw it acknowledged.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
version="$1"
delay="$2"
size="${3:-2000}"
object_id=32769
out="${OUT:-/tmp/iof-lwm2m-spike}"
mkdir -p "$out"
tag="v${version}-d${delay}-s${size}"

port="$(python3 -c 'import socket; s=socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')"

overlay=()
if [ "$version" = 1.1 ]; then
  overlay=(-DEXTRA_CONF_FILE=overlay-1.1.conf)
fi
(
  if [ -f "$HOME/zephyr-iof/env.sh" ]; then
    . "$HOME/zephyr-iof/env.sh"
  fi
  west build -p always -b native_sim -d "$out/build-$tag" "$here/client" -- \
    "${overlay[@]}" \
    -DCONFIG_SPIKE_SERVER_URI="\"coap://127.0.0.1:$port\"" \
    -DCONFIG_SPIKE_OBJECT_ID="$object_id" \
    -DCONFIG_SPIKE_REPORT_DELAY_S="$delay"
) >"$out/build-$tag.log" 2>&1

(cd "$here/leshan" && mvn -q compile)
classpath="$here/leshan/target/classes:$(cd "$here/leshan" && mvn -q dependency:build-classpath -Dmdep.outputFile=/dev/stdout)"

java -cp "$classpath" spike.RoundTrip "$port" "$object_id" "$size" 90 >"$out/leshan-$tag.log" 2>&1 &
leshan=$!
# Leshan binds before it logs "listening"; wait on that line, not on time.
until grep -q listening "$out/leshan-$tag.log"; do
  kill -0 "$leshan" 2>/dev/null || { cat "$out/leshan-$tag.log"; exit 1; }
  sleep 0.2
done

"$out/build-$tag/zephyr/zephyr.exe" >"$out/client-$tag.log" 2>&1 &
client=$!
status=0
wait "$leshan" || status=$?
kill "$client" 2>/dev/null || true
wait "$client" 2>/dev/null || true

grep '^\[leshan\]' "$out/leshan-$tag.log"
grep -E 'SPIKE|flag set|report ready' "$out/client-$tag.log" | sed 's/^/[client] /'
if ! grep -q 'SPIKE report delivered' "$out/client-$tag.log"; then
  echo "FAIL: the client never saw its report acknowledged"
  status=1
fi
echo "$tag: $([ "$status" = 0 ] && echo PASS || echo FAIL)"
exit "$status"
