#!/usr/bin/env bash
# Tests scripts/docker-build-cache.sh against Docker, in the cache mounts of names of its own,
# so that it leaves the machine's builds alone: what a build wrote is saved, and restored once
# Docker has dropped it, with each file's time, which cargo reads; with nothing saved, a
# restore does nothing; and an empty cache mount is not saved.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
fail() { echo "test-docker-build-cache: $1" >&2; exit 1; }
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir "$work/repo" "$work/repo/scripts"
cp scripts/docker-build-cache.sh scripts/retry.sh "$work/repo/scripts/"
git -C "$work/repo" init -q
root="/src/test-$$-$RANDOM"
sed -i "s|/src/server/|$root/server/|g; s|\${1#/src/}|\${1#$root/}|" "$work/repo/scripts/docker-build-cache.sh"
image="$(sed -n 's/^FROM \(rust:[^ ]*\) AS sources$/\1/p' Dockerfile)"
# in_mounts <command> [--no-cache]: runs it with both cache mounts, as a build does.
in_mounts() {
  cat >"$work/repo/Dockerfile" <<EOF
FROM $image AS sources
ARG RUN
RUN --mount=type=cache,target=$root/server/target,sharing=locked \
    --mount=type=cache,target=$root/server/plugins/target,sharing=locked \
    $1
EOF
  docker build --progress=plain --build-arg RUN="$RANDOM$RANDOM" "${@:2}" - <"$work/repo/Dockerfile" >"$work/out" 2>&1 ||
    { cat "$work/out" >&2; return 1; }
}
tool() { (cd "$work/repo" && scripts/docker-build-cache.sh "$@"); }

in_mounts "true"
if tool save "$work/empty" 2>/dev/null; then fail "an empty cache mount was saved"; fi
tool restore "$work/none" >/dev/null || fail "a restore with nothing saved failed"

in_mounts "echo one >$root/server/target/a && touch -d '2020-01-02 03:04:05' $root/server/target/a && echo two >$root/server/plugins/target/b"
tool save "$work/saved"
# Docker drops the mounts' content for a build with no cache.
in_mounts "[ ! -e $root/server/target/a ]" --no-cache || fail "the cache mounts were not emptied"
tool restore "$work/saved"
in_mounts "[ \"\$(cat $root/server/target/a)\" = one ] && [ \"\$(cat $root/server/plugins/target/b)\" = two ] && [ \"\$(date -r $root/server/target/a +%Y-%m-%d)\" = 2020-01-02 ]" ||
  fail "what was saved did not come back"
echo "test-docker-build-cache: passed"
