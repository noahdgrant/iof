#!/usr/bin/env bash
# Tests scripts/release-plugins.sh, which the release workflow runs on a version tag: it
# needs a version, it leaves a WebAssembly component for each plugin that ships, whose
# .sha256 verifies, and with a secret key it signs each, checked with the public key as the
# server checks it. No build
# sees the secret key or its password. Needs Rust with the wasm32-wasip2 target, as the
# packages part does.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
fail() { echo "test-release-plugins: $1" >&2; exit 1; }
# The caller's own key and settings are no part of the test.
unset IOF_PUBLISHER_SECRET_KEY IOF_PUBLISHER_PASSWORD IOF_PUBLISHER_PUB IOF_REQUIRE_SIGNATURE

status=0
scripts/release-plugins.sh >/dev/null 2>&1 || status=$?
[ "$status" = 2 ] || fail "with no version it exited $status, not 2"

# A version no release uses, so the test never overwrites a real file in dist/.
version=0.0.0-check
mapfile -t plugins < <(scripts/release-plugins.sh --list)
# The two the guides say ship, and so a list that is read at all.
[ "$(printf '%s\n' "${plugins[@]}")" = "$(printf 'lookup\nrollout-schedules')" ] ||
  fail "it lists \"${plugins[*]}\" as the plugins that ship, not lookup and rollout-schedules"
files=()
for plugin in "${plugins[@]}"; do
  files+=("dist/iof-plugin-$plugin-$version.wasm")
done
work="$(mktemp -d)"
cleanup() {
  local file
  rm -rf "$work"
  for file in "${files[@]}"; do
    rm -f "$file" "$file.sha256" "$file.minisig"
  done
}
trap cleanup EXIT
empty="$work/empty.pub"
: >"$empty"

# Key pairs that sign nothing but this test's build, one with a password, as the owner's
# has (docs/release.md).
key=server/iof-server/tests/support/publisher-test.key
public=server/iof-server/tests/support/publisher-test.pub
locked_key=server/iof-server/tests/support/publisher-test-password.key
locked_public=server/iof-server/tests/support/publisher-test-password.pub

# A cargo that stands before the real one: it notes each call that can see a secret, and
# each call at all while STUB_NO_CARGO is set.
export REAL_CARGO STUB_LOG="$work/cargo.log"
REAL_CARGO="$(command -v cargo)"
mkdir "$work/bin"
cat >"$work/bin/cargo" <<'STUB'
#!/usr/bin/env bash
if [ -n "${IOF_PUBLISHER_SECRET_KEY+x}${IOF_PUBLISHER_PASSWORD+x}${STUB_NO_CARGO+x}" ]; then
  echo "cargo $*" >>"$STUB_LOG"
  exit 1
fi
exec "$REAL_CARGO" "$@"
STUB
chmod +x "$work/bin/cargo"
export PATH="$work/bin:$PATH"

for secret in IOF_PUBLISHER_SECRET_KEY IOF_PUBLISHER_PASSWORD; do
  if env "$secret=secret" scripts/release-plugins.sh "$version" >/dev/null 2>&1; then
    fail "it built with $secret set"
  fi
done
printed="$(scripts/release-plugins.sh "$version")"
[ ! -s "$STUB_LOG" ] || fail "a build saw a secret: $(cat "$STUB_LOG")"
[ "$printed" = "$(printf '%s\n' "${files[@]}")" ] || fail "it printed \"$printed\", not ${files[*]}"
for file in "${files[@]}"; do
  (cd dist && sha256sum -c --quiet "${file#dist/}.sha256") || fail "the .sha256 of $file does not verify"
  # A component begins with the WebAssembly magic number and the component layer's version.
  header="$(head -c 8 "$file" | od -An -tx1 | tr -d ' \n')"
  [ "$header" = "0061736d0d000100" ] || fail "$file is not a WebAssembly component: $header"
done

# Signing builds nothing.
export STUB_NO_CARGO=1
sign() { scripts/release-plugins.sh --sign "$version"; }

IOF_PUBLISHER_PUB="$empty" IOF_REQUIRE_SIGNATURE=1 sign >/dev/null 2>&1 ||
  fail "it failed with no key built in and none to sign with"
for file in "${files[@]}"; do
  [ ! -e "$file.minisig" ] || fail "with no secret key it left a signature of $file"
done

# The tool verifies what it signs with the public key it is given.
signed() {
  local plugin
  for plugin in "${plugins[@]}"; do
    grep -qx "trusted comment: iof-plugin name:$plugin version:$version" \
      "dist/iof-plugin-$plugin-$version.wasm.minisig" ||
      fail "the signature of $plugin does not name the plugin and its version"
  done
}
IOF_PUBLISHER_SECRET_KEY="$(cat "$key")" IOF_PUBLISHER_PUB="$public" sign >/dev/null
signed
for file in "${files[@]}"; do
  rm "$file.minisig"
done
IOF_PUBLISHER_SECRET_KEY="$(cat "$locked_key")" IOF_PUBLISHER_PASSWORD=test-password \
  IOF_PUBLISHER_PUB="$locked_public" sign >/dev/null
signed
if IOF_PUBLISHER_SECRET_KEY="$(cat "$locked_key")" IOF_PUBLISHER_PASSWORD=wrong \
  IOF_PUBLISHER_PUB="$locked_public" sign >/dev/null 2>&1; then
  fail "it signed with a wrong password"
fi

if IOF_PUBLISHER_PUB="$public" IOF_REQUIRE_SIGNATURE=1 sign >/dev/null 2>&1; then
  fail "it passed with a key built in and no secret key to sign with"
fi
if IOF_PUBLISHER_SECRET_KEY="$(cat "$key")" IOF_PUBLISHER_PUB="$empty" sign >/dev/null 2>&1; then
  fail "it signed with no public key to check the signature with"
fi
[ ! -s "$STUB_LOG" ] || fail "signing ran cargo: $(cat "$STUB_LOG")"
echo "release-plugins: each component builds apart from the secret key, its .sha256 verifies and it is signed"
