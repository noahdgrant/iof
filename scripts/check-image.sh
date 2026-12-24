#!/usr/bin/env bash
# Builds the server image from the Dockerfile and runs it the way an operator does: the
# configuration and key mounted read-only, the database in /var/lib/iof. It checks the
# image's user is not root and its binary is static, writes the configuration and signing
# key with `iof-server configure`, creates the first operator key with `iof-server init`, serves, answers an operator API call with that key and serves the web
# application.
#
# CARGO_PROFILE_RELEASE_OPT_LEVEL, when set, builds the programs at that level, sooner: the
# Dockerfile's build argument, which every script that builds from it passes on.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
image=iof-server:check
work="$(mktemp -d)"
container=""
volume=""
cleanup() {
  if [ -n "$container" ]; then docker rm -f "$container" >/dev/null; fi
  if [ -n "$volume" ]; then docker volume rm "$volume" >/dev/null; fi
  rm -rf "$work"
}
trap cleanup EXIT
fail() { echo "check-image: $1" >&2; exit 1; }

# Its base images and crates are downloaded, so it is tried again as scripts/retry.sh says.
scripts/retry.sh docker build -q --build-arg CARGO_PROFILE_RELEASE_OPT_LEVEL -t "$image" . >/dev/null

user="$(docker image inspect -f '{{.Config.User}}' "$image")"
[ "$user" = "65532:65532" ] || fail "the image runs as \"$user\", not 65532:65532"

# A static binary runs in an empty image, with no C library to load.
mkdir "$work/binaries"
scripts/retry.sh docker build -q --build-arg CARGO_PROFILE_RELEASE_OPT_LEVEL --target binaries --output "type=local,dest=$work/binaries" . >/dev/null
file "$work/binaries/iof-server" | grep -Eq "static(ally|-pie) linked" ||
  fail "iof-server is not statically linked: $(file "$work/binaries/iof-server")"

# The operator's files, written by the image's `iof-server configure` and owned by whoever
# runs this check, so the container runs as them.
mkdir "$work/etc" "$work/data"
chmod 755 "$work" "$work/etc"
docker run --rm --user "$(id -u):$(id -g)" -v "$work/etc:/etc/iof" "$image" \
  configure /etc/iof/iof.toml --listen 0.0.0.0:8080 --database /var/lib/iof/iof.db \
  --insecure-http --max-body-bytes 65536 --request-timeout-seconds 10 --database-wait-ms 3000 \
  --rate-limit-requests 100 --rate-limit-window-seconds 1 --key-id 1 \
  >"$work/public-key" 2>"$work/configure" ||
  fail "iof-server configure failed in the image: $(cat "$work/configure")"
grep -q "struct iof_key" "$work/public-key" ||
  fail "iof-server configure printed no public key: $(cat "$work/public-key")"
chmod 644 "$work/etc/iof.toml"

# As the image's own user, a fresh volume at /var/lib/iof is writable. Init opens no
# signer, so the key file, which that user cannot read, does not matter here.
volume="$(docker volume create)"
docker run --rm -v "$work/etc:/etc/iof:ro" -v "$volume:/var/lib/iof" "$image" \
  init /etc/iof/iof.toml check >/dev/null 2>"$work/init" ||
  fail "init as user 65532 cannot use the data volume: $(cat "$work/init")"

run=(--user "$(id -u):$(id -g)" -v "$work/etc:/etc/iof:ro" -v "$work/data:/var/lib/iof")

token="$(docker run --rm "${run[@]}" "$image" init /etc/iof/iof.toml check 2>/dev/null)" ||
  fail "iof-server init failed in the image"
[ -n "$token" ] || fail "iof-server init printed no key"

container="$(docker run -d "${run[@]}" -p 127.0.0.1::8080 "$image")"
# Wait for the line the server prints once it listens, or for the container to stop.
# grep reads through process substitution, so the script goes on as soon as it matches.
grep -q -m1 "iof-server: serving" < <(docker logs -f "$container" 2>&1) ||
  fail "the server stopped before serving: $(docker logs "$container" 2>&1)"
address="$(docker port "$container" 8080/tcp | head -n1)"

status="$(curl -s -o "$work/devices" -w '%{http_code}' -H "Authorization: Bearer $token" \
  "http://$address/v1/devices")"
[ "$status" = 200 ] || fail "GET /v1/devices answered $status: $(cat "$work/devices")"
[ -f "$work/data/iof.db" ] || fail "the database is not in the data volume"
# The image's server holds the web application, built in the image (IOF-166).
status="$(curl -s -o "$work/page" -w '%{http_code}' "http://$address/flags")"
[ "$status" = 200 ] && grep -q '<div id="root">' "$work/page" ||
  fail "GET /flags answered $status with no web application: $(cat "$work/page")"
echo "image: builds, runs as 65532, serves from the mounted configuration"
