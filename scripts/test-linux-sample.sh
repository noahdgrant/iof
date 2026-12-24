#!/usr/bin/env bash
# Builds and tests the Linux sample (samples/linux/serial; IOF-146, IOF-151, IOF-331): the
# program, with the POSIX port's serial transport and no hardware, over a pseudo terminal to
# the serial connector and iof-server.
#
# End to end, an operator turns the flag new-greeting on and then off: the program's
# greeting changes each time, and IoF shows the flag confirmed, then off, with nothing
# pending. A percentage lowered past the device turns the flag off, and one raised past it
# turns it on again. Stopped by SIGTERM and started again with no connector, the program
# still runs the flag on. Checking in to a project that signs with another key, it refuses
# the set (IOF-193). Then the program's other ways to run: on a port it is given, which it
# keeps running without once the port is gone; with a state directory it can't use, where
# every flag reads off; with a clean stop it can't record; and with arguments or a port it
# can't run with.
#
# Needs cargo, cmake, a C compiler, OpenSSL 3's headers and python3. The first build
# downloads zcbor. Usage: scripts/test-linux-sample.sh
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
# How long one step may take to pass, in seconds.
step_limit=60
out="$(mktemp -d)"
pids=()
stop_all() {
  for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
  for pid in "${pids[@]}"; do wait "$pid" 2>/dev/null || true; done
  pids=()
}
trap 'stop_all; rm -rf "$out"' EXIT
fail() {
  echo "test-linux-sample: $1" >&2
  for log in "$out"/*.log "$out"/run/*.log; do
    [ -f "$log" ] || continue
    echo "--- ${log##*/}" >&2
    tail -n 20 "$log" >&2
  done
  exit 1
}
# shellcheck source=scripts/end-to-end-lib.sh
. scripts/end-to-end-lib.sh

# The sample, with the repository's key, the public half of the key start_server signs with.
cmake -S samples/linux/serial -B "$out/build" >"$out/build.log" 2>&1 &&
  cmake --build "$out/build" >>"$out/build.log" 2>&1 || fail "the sample did not build"
sample="$out/build/iof-linux-sample"
(cd server && cargo build --locked --quiet --bins)
iof_server=server/target/debug/iof-server
iof=server/target/debug/iof

old="greeting: hello"
new="greeting: hello, this is the new greeting"
# greets <log> <line>: whether the program's last greeting is that line.
greets() { [ "$(grep '^greeting: ' "$1" 2>/dev/null | tail -n 1)" = "$2" ]; }
# iof_shows <off|confirmed>: whether IoF holds a report of the device that runs the flag
# in that state, with no set refused and nothing pending.
iof_shows() {
  "$iof" device show linux-1 2>/dev/null | report_holds new-greeting "$1"
}
# stop_recorded <state-dir>: whether the platform's run record says the program stopped on
# purpose. The record's text follows a 12 byte header.
stop_recorded() { [[ "$(tail -c +13 "$1/run.rec" | tr -d '\0')" == "clean "* ]]; }
step() { # step <what> <command...>
  local what=$1
  shift
  until_by "$((SECONDS + step_limit))" "$@" || fail "$what, not within ${step_limit}s"
}
# stop <pid> <want exit code>: sends SIGTERM and takes the exit code.
stop() {
  local code=0
  kill -TERM "$1"
  wait "$1" || code=$?
  [ "$code" = "$2" ] || fail "the program exited $code on SIGTERM, not $2"
}

run="$out/run"
mkdir "$run"
start_server "$run"
"$iof" flag create new-greeting >/dev/null
# A link a run that was killed left behind is replaced.
ln -s /nowhere "$run/tty"
start_sample() { # start_sample <log name> [<option>...]
  local log=$1
  shift
  "$sample" --pty "$@" linux-1 "$run/state" "$run/retained" "$run/tty" >"$run/$log.log" 2>&1 &
  sample_pid=$!
  pids+=("$sample_pid")
  wait_for "$run/$log.log" 'the link is ready' "$sample_pid"
}
# Started as another firmware on another board than it reports by default.
start_sample sample --firmware 2.1.0 --hardware r3
IOF_CONNECTOR_KEY="$connector_key" python3 connectors/serial/serial_connector.py \
  --port "$run/tty" --baud 115200 --iof-url "$IOF_SERVER" --retry-ms 100 \
  --retry-max-ms 1000 --timeout-ms 5000 --max-payload-bytes 512 >"$run/connector.log" 2>&1 &
pids+=($!)

step "IoF did not show the device's first report" iof_shows off
"$iof" device show linux-1 | python3 -I -c '
import json, sys
device = json.load(sys.stdin)
sys.exit(0 if (device["firmware_version"], device["hardware_revision"]) == ("2.1.0", "r3") else 1)' ||
  fail "IoF does not show the firmware and hardware the program was given"
greets "$run/sample.log" "$old" || fail "the program did not start on the old greeting"
"$iof" flag set new-greeting on >/dev/null
step "the greeting did not change with the flag on" greets "$run/sample.log" "$new"
step "IoF did not show the flag confirmed" iof_shows confirmed
"$iof" flag set new-greeting off >/dev/null
step "the greeting did not change back with the flag off" greets "$run/sample.log" "$old"
step "IoF did not show the flag off" iof_shows off
"$iof" flag set new-greeting on >/dev/null
step "the greeting did not change with the flag on again" greets "$run/sample.log" "$new"
step "IoF did not show the flag confirmed again" iof_shows confirmed
echo "PASS end to end: the flag changes the greeting, and IoF shows its report"

# A percentage (IOF-182, IOF-183): linux-1 has place 83 for new-greeting, so 83% drops it
# and 84% takes it in, and the agent sees only off and on.
"$iof" flag set new-greeting 83% >/dev/null
step "the greeting did not change back when the percentage dropped the device" \
  greets "$run/sample.log" "$old"
step "IoF did not show the flag off below the percentage" iof_shows off
"$iof" flag set new-greeting 84% >/dev/null
step "the greeting did not change when the percentage took the device in" \
  greets "$run/sample.log" "$new"
step "IoF did not show the flag confirmed at the percentage" iof_shows confirmed
echo "PASS percentage: lowering it past the device turns the flag off, raising it back on"

stop "$sample_pid" 0
[ ! -L "$run/tty" ] || fail "the program left its link behind"
stop_recorded "$run/state" || fail "SIGTERM was not recorded as a clean stop"
stop_all
start_sample restarted --firmware 2.1.0 --hardware r3
step "the flag did not stay on across a restart" greets "$run/restarted.log" "$new"
stop "$sample_pid" 0
echo "PASS restart: stopped by SIGTERM, the program starts again with the flag on"

# A set signed with another project's key (IOF-193). The program holds the default
# project's key, and the project lab signs with a key of its own, so a program that checks
# in to lab refuses what IoF sends it.
stop_all
other="$out/run/other-project"
mkdir "$other"
start_server "$other"
stop_all
cp protocol/vectors/keys/key-2-private.pem "$other/lab-signing-key.pem"
chmod 600 "$other/lab-signing-key.pem"
cat >>"$other/iof.toml" <<EOF

[projects.lab.signer]
kind = "file"
path = "$other/lab-signing-key.pem"
key_id = 1
EOF
"$iof_server" serve "$other/iof.toml" >/dev/null 2>"$other/iof-server.log" &
pids+=($!)
wait_for "$other/iof-server.log" serving "$!"
# The key `iof-server init` made is a system admin's, so it works in every project.
"$iof" project create lab >/dev/null
lab_key="$("$iof" --project lab key create serial connector |
  python3 -I -c 'import json, sys; print(json.load(sys.stdin)["key"])')"
"$iof" --project lab flag create new-greeting >/dev/null
"$iof" --project lab flag set new-greeting on >/dev/null
"$sample" --pty linux-1 "$other/state" "$other/retained" "$other/tty" >"$other/sample.log" 2>&1 &
sample_pid=$!
pids+=("$sample_pid")
wait_for "$other/sample.log" 'the link is ready' "$sample_pid"
IOF_CONNECTOR_KEY="$lab_key" python3 connectors/serial/serial_connector.py \
  --port "$other/tty" --baud 115200 --iof-url "$IOF_SERVER" --retry-ms 100 \
  --retry-max-ms 1000 --timeout-ms 5000 --max-payload-bytes 512 >"$other/connector.log" 2>&1 &
pids+=($!)
# refused_signature: whether IoF holds a report that refused a set for its signature.
refused_signature() {
  "$iof" --project lab device show linux-1 2>/dev/null | python3 -I -c '
import json, sys
text = sys.stdin.read()
refusal = json.loads(text)["refusal"] if text else None
sys.exit(0 if refusal and refusal["reason"] == "signature" else 1)'
}
step "the device did not refuse a set signed with another project's key" refused_signature
greets "$other/sample.log" "$old" || fail "a set signed with another project's key was applied"
stop "$sample_pid" 0
echo "PASS projects: a device refuses a set signed with another project's key"

# A port the program is given: a pseudo terminal this reads the first frame of, then closes.
python3 -I - "$sample" "$out" <<'PY' || fail "the program did not run on a port it was given"
import atexit, os, pty, select, signal, subprocess, sys, time

sample, out = sys.argv[1], sys.argv[2]
sys.path.append(os.path.join(os.getcwd(), "connectors", "serial"))
sys.path.append(os.path.join(os.getcwd(), "connectors", "tcp"))
import serial_connector as sc

master, slave = pty.openpty()
log = os.path.join(out, "port.log")
with open(log, "wb") as stdout:
    program = subprocess.Popen(
        [sample, "port-1", out + "/port-state", out + "/port-retained", os.ttyname(slave)],
        stdout=stdout, stderr=stdout)
# However this ends, the program does not outlive it.
atexit.register(program.kill)

def wait_until(what, done):
    deadline = time.monotonic() + 60
    while not done():
        if time.monotonic() > deadline or program.poll() is not None:
            sys.exit(what)
        # pause: some of what it waits for is a file, which tells nobody.
        time.sleep(0.05)

decoder, frames = sc.Decoder(512), []
def hello():
    if select.select([master], [], [], 0)[0]:
        frames.extend(decoder.feed(os.read(master, 4096)))
    return bool(frames)
wait_until("no frame came", hello)
if (frames[0][0], frames[0][2]) != (sc.HELLO, b"port-1"):
    sys.exit(f"the first frame was {frames[0]!r}, not HELLO")
# The program has the port open by now, so closing this end takes the port from it.
os.close(slave)
os.close(master)
text = lambda: open(log).read()
wait_until("the program did not say the link is gone", lambda: "the link is gone" in text())
seen = text().count("greeting: ")
wait_until("the program stopped greeting", lambda: text().count("greeting: ") > seen)
program.send_signal(signal.SIGINT)
if program.wait(timeout=60) != 0:
    sys.exit(f"the program exited {program.returncode} on SIGINT")
PY
echo "PASS port: HELLO on a given port, and the program runs on once the port is gone"

# A state directory that is a file: no agent, so every flag reads off.
: >"$out/not-a-directory"
"$sample" --pty linux-1 "$out/not-a-directory" "$out/retained" "$out/tty" >"$out/off.log" 2>&1 &
pids+=($!)
step "the program did not greet with no agent" greets "$out/off.log" "$old"
grep -q 'every flag reads off' "$out/off.log" || fail "the program did not say the agent is off"
stop "${pids[-1]}" 0
# A device ID the link can't send: the agent starts and the link does not.
"$sample" --pty "$(printf 'x%.0s' {1..600})" "$out/long-state" "$out/long-retained" \
  "$out/tty" >"$out/long.log" 2>&1 &
pids+=($!)
step "the program did not greet with no link" greets "$out/long.log" "$old"
grep -q 'the link did not start' "$out/long.log" || fail "the program did not say the link failed"
stop "${pids[-1]}" 0
# Records the agent can't read, each a directory here: the platform opens and the agent
# does not start.
# The records are those the end-to-end run left, but for run.rec, the platform's own.
for record in "$run"/state/r0*.rec; do rm "$record" && mkdir "$record"; done
"$sample" --pty linux-1 "$run/state" "$run/retained" "$out/tty" >"$out/store.log" 2>&1 &
pids+=($!)
step "the program did not greet with a store it can't read" greets "$out/store.log" "$old"
grep -q 'the agent did not start' "$out/store.log" || fail "the program did not say the agent failed"
stop "${pids[-1]}" 0
# It handled no earlier crash, so it must not record a clean stop over one.
! stop_recorded "$run/state" || fail "a run whose agent did not start recorded a clean stop"
echo "PASS no agent, no link: the program greets the old way"

# A state directory that is gone by the time the program stops.
"$sample" --pty linux-1 "$out/gone-state" "$out/gone-retained" "$out/tty" >"$out/gone.log" 2>&1 &
pids+=($!)
step "the program did not greet" greets "$out/gone.log" "$old"
rm -rf "$out/gone-state"
stop "${pids[-1]}" 1
grep -q 'the clean stop was not recorded' "$out/gone.log" || fail "the program did not say why"
echo "PASS stop: a clean stop that can't be recorded exits 1"

# refuses <what> <text of the message> <argument...>: exit 2, saying why.
refuses() {
  local what=$1 text=$2 code=0
  shift 2
  "$sample" "$@" >"$out/refuses.log" 2>&1 || code=$?
  [ "$code" = 2 ] && grep -qF -- "$text" "$out/refuses.log" ||
    fail "$what: exit $code, not 2 saying '$text'"
}
refuses "no arguments" "usage:"
refuses "an argument too many" "usage:" a b c d e
refuses "an unknown flag" "usage:" --ptty a b c d
refuses "a port that is not there" "cannot open" d "$out/s" "$out/r" "$out/no-such-port"
refuses "a port that is not a terminal" "cannot open" d "$out/s" "$out/r" "$out/not-a-directory"
refuses "a link path that is a file" "cannot open" --pty d "$out/s" "$out/r" "$out/not-a-directory"
[ -f "$out/not-a-directory" ] || fail "the program removed a file that was not a link"
"$sample" --help >"$out/help.log" || fail "--help did not exit 0"
grep -q '^usage:' "$out/help.log" || fail "--help did not print the usage"
echo "PASS arguments: what the program can't run with, it refuses"
