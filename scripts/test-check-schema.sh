#!/usr/bin/env bash
# Tests scripts/check-schema.sh: it passes on the committed vectors and fails
# when any vector is wrong. Each case runs the script on a copy of the vectors.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
failures=0
# Holds every case's directory, so one left by a case that stops the script goes too.
cases="$(mktemp -d)"
trap 'rm -rf "$cases"' EXIT

# check <case> <want pass|fail> <shell command that changes the copy> [text the output must contain]
check() {
  local name=$1 want=$2 change=$3 text=${4:-} work got
  work=$(mktemp -d -p "$cases")
  cp -r protocol scripts "$work"
  (cd "$work" && git init -q && eval "$change")
  if (cd "$work" && scripts/check-schema.sh >"$work/output" 2>&1); then got=pass; else got=fail; fi
  if [ "$got" != "$want" ]; then
    echo "$name: expected $want, got $got"; cat "$work/output"
    failures=$((failures + 1))
  elif [ -n "$text" ] && ! grep -qF "$text" "$work/output"; then
    echo "$name: output lacks \"$text\""; cat "$work/output"
    failures=$((failures + 1))
  fi
  rm -rf "$work"
}

signed=protocol/vectors/signed-flag-set
# append_and_resign <protected|payload> <hex> <vector>: appends the bytes inside
# that field of a key-1 vector and signs it again, so only those bytes are wrong.
append_and_resign() {
  python3 - "$1" "$2" "$3" <<'PY'
import importlib.util, sys
import cbor2
spec = importlib.util.spec_from_file_location("signed_vectors", "scripts/signed-vectors.py")
sv = importlib.util.module_from_spec(spec); spec.loader.exec_module(sv)
field, extra, path = sys.argv[1], bytes.fromhex(sys.argv[2]), sv.pathlib.Path(sys.argv[3])
comments = [line[2:] for line in path.read_text().splitlines() if line.startswith("# ")]
protected, _, payload, _ = cbor2.loads(sv.read_hex(path)[1]).value
if field == "protected":
    protected += extra
else:
    payload += extra
sv.write_hex(path, comments, sv.envelope(protected, payload, sv.sign(protected, payload, 1)))
PY
}
flip_last_digit() { python3 -c 'import sys; p=sys.argv[1]; t=open(p).read().rstrip(); open(p,"w").write(t[:-1]+("0" if t[-1]!="0" else "1")+"\n")' "$1"; }

check "committed vectors" pass ":"
check "unsigned flag set that breaks the schema named ok" fail \
  "mv protocol/vectors/flag-set/bad-missing-device.hex protocol/vectors/flag-set/ok-missing-device.hex"
check "signed payload that breaks the schema expected to apply" fail \
  "sed -i 's/^# expect: refuse 6$/# expect: accept/' $signed/refuse-malformed.hex"
check "signed vector with a wrong expected reason" fail \
  "sed -i 's/^# expect: refuse 2$/# expect: refuse 3/' $signed/refuse-device.hex"
check "signed vector whose signature no longer verifies" fail \
  "$(declare -f flip_last_digit); flip_last_digit $signed/ok-flags.hex"
check "signed vector without an expected outcome" fail \
  "sed -i '/^# expect:/d' $signed/ok-flags.hex"
check "public key that does not match its private key" fail \
  "cp protocol/vectors/keys/key-2-public.hex protocol/vectors/keys/key-1-public.hex"
check "missing reason: no vector for a refusal reason" fail \
  "rm $signed/refuse-version.hex"
check "missing reason: a reason-* rule with no vector" fail \
  "sed -i 's/^reason-malformed = 6$/&\\nreason-other = 7/' protocol/iof.cddl"
check "equal number: set number equal to the held one" fail \
  "sed -i 's/^# held: .*/# held: 1764547200000/' $signed/ok-new-device.hex"
check "envelope-only too large: storage between payload and message length" fail \
  "sed -i 's/^# storage: 16$/# storage: 50/' $signed/refuse-too-large.hex"
check "envelope shape: no COSE_Sign1 tag" fail \
  "sed -i '0,/^d2 /s/^d2 //' $signed/ok-flags.hex"
check "unknown directory under protocol/vectors" fail \
  "mkdir protocol/vectors/other && cp protocol/vectors/report/ok-full.hex protocol/vectors/other/"
check "missing vector directory: signed-flag-set" fail "rm -r $signed"
check "missing vector directory: flag-set" fail "rm -r protocol/vectors/flag-set"
check "trailing byte after the envelope" fail "sed -i '\$s/\$/ 00/' $signed/ok-flags.hex" \
  "bytes after the CBOR item"
check "vector re-signed with nothing appended" pass \
  "$(declare -f append_and_resign); append_and_resign payload '' $signed/ok-flags.hex"
check "trailing byte after the protected header" fail \
  "$(declare -f append_and_resign); append_and_resign protected 00 $signed/ok-flags.hex" "bytes after the CBOR item"
check "trailing byte after the payload" fail \
  "$(declare -f append_and_resign); append_and_resign payload 00 $signed/ok-flags.hex" "bytes after the CBOR item"

[ "$failures" -eq 0 ] || exit 1
echo "schema check tested: it fails on each wrong vector"
