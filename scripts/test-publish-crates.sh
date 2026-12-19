#!/usr/bin/env bash
# Tests scripts/publish-crates.sh, which publishes the Rust packages to crates.io in the
# release workflow. A stand-in cargo on PATH records each call instead of publishing, and
# a directory stands in for the crates.io index.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
status=0

mkdir -p "$work/bin"
cat >"$work/bin/cargo" <<'EOF'
#!/usr/bin/env bash
echo "$(basename "$PWD") cargo $* token=${CARGO_REGISTRY_TOKEN:-}${IOF_REQUIRE_UI:+ require-ui}" >>"$CALLS"
[ -z "${FAIL_ON:-}" ] || [[ "$* " != *"-p $FAIL_ON "* ]]
EOF
chmod +x "$work/bin/cargo"

# index: an index that holds iof-protocol 0.1.0 and each "<name> <version>" given.
index() {
  rm -rf "$work/index"
  mkdir -p "$work/index/io/f-"
  printf '{"name":"iof-protocol","vers":"0.1.0","deps":[]}\n' >"$work/index/io/f-/iof-protocol"
  local name version
  for entry in "$@"; do
    read -r name version <<<"$entry"
    printf '{"name":"%s","vers":"%s","deps":[]}\n' "$name" "$version" >>"$work/index/io/f-/$name"
  done
}

# expect "<case>" "<exit>" "<cargo calls>" "<text stdout must hold, or empty>" <version> NAME=value...
expect() {
  local case="$1" want_exit="$2" want="$3" text="$4" version="$5" exit=0
  shift 5
  : >"$work/calls"
  env -i PATH="$work/bin:$PATH" CALLS="$work/calls" IOF_CRATES_INDEX="file://$work/index" "$@" \
    scripts/publish-crates.sh "$version" >"$work/out" 2>&1 || exit=$?
  if [ "$exit" != "$want_exit" ] || [ "$(cat "$work/calls")" != "$want" ]; then
    printf 'publish-crates: %s: expected exit %s and calls\n%s\ngot exit %s and calls\n%s\noutput:\n%s\n' \
      "$case" "$want_exit" "$want" "$exit" "$(cat "$work/calls")" "$(cat "$work/out")" >&2
    status=1
  elif [ -n "$text" ] && ! grep -qF -- "$text" "$work/out"; then
    printf 'publish-crates: %s: output lacks %s:\n%s\n' "$case" "$text" "$(cat "$work/out")" >&2
    status=1
  fi
}

all="server cargo publish --locked -p iof-protocol token=t
server cargo publish --locked -p iof-guides token=t
server cargo publish --locked -p iof-plugin-actions token=t
server cargo publish --locked -p iof-mcp token=t
server cargo publish --locked -p iof-plugin token=t
server cargo publish --locked --allow-dirty -p iof-server token=t require-ui
server cargo publish --locked -p iof-client token=t
server cargo publish --locked -p iof-cli token=t
conformance cargo publish --locked -p iof-conformance token=t
rust cargo publish --locked -p iof-agent-sys token=t
rust cargo publish --locked -p iof-agent token=t"

index
expect "with no token it publishes nothing, says so, and passes" 0 "" \
  "::notice title=crates.io::CARGO_REGISTRY_TOKEN is not set" 0.2.0
expect "an empty token is no token" 0 "" "::notice" 0.2.0 CARGO_REGISTRY_TOKEN=
expect "it publishes every package, dependencies first" 0 "$all" "" 0.2.0 CARGO_REGISTRY_TOKEN=t

index "iof-guides 0.1.0" "iof-plugin-actions 0.1.0" "iof-mcp 0.1.0" "iof-plugin 0.1.0" "iof-server 0.1.0" "iof-cli 0.2.0"
expect "it skips a package whose version crates.io has, as when a run is repeated" 0 \
  "server cargo publish --locked -p iof-client token=t
server cargo publish --locked -p iof-cli token=t
conformance cargo publish --locked -p iof-conformance token=t
rust cargo publish --locked -p iof-agent-sys token=t
rust cargo publish --locked -p iof-agent token=t" \
  "iof-protocol 0.1.0 is on crates.io already" 0.1.0 CARGO_REGISTRY_TOKEN=t

rm -rf "$work/index"
mkdir "$work/index"
expect "a package crates.io has never seen is published" 0 "$all" "" 0.2.0 CARGO_REGISTRY_TOKEN=t

index
expect "it stops at the first package that fails" 1 \
  "server cargo publish --locked -p iof-protocol token=t
server cargo publish --locked -p iof-guides token=t
server cargo publish --locked -p iof-plugin-actions token=t
server cargo publish --locked -p iof-mcp token=t
server cargo publish --locked -p iof-plugin token=t
server cargo publish --locked --allow-dirty -p iof-server token=t require-ui" "" 0.2.0 CARGO_REGISTRY_TOKEN=t FAIL_ON=iof-server
expect "with no version it publishes nothing" 2 "" "" "" CARGO_REGISTRY_TOKEN=t

[ "$status" = 0 ] && echo "publish crates: each package once, in order, and nothing without a token"
exit "$status"
