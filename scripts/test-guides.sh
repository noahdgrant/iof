#!/usr/bin/env bash
# Follows docs/install.md and then docs/connector.md on a clean machine: a Debian
# container holding only what the install guide's "What you need" lists. It runs every
# ```sh block of the two guides in order, in one shell, as their reader would, so a step
# that fails or a guide that leaves a step out fails the test (IOF-56).
#
# Two things the reader gets from elsewhere have stand-ins, made before the guides run:
# the release archive, which scripts/release-build.sh builds instead of a download, and a
# TLS certificate for iof.example.net from a throwaway CA the container trusts.
# scripts/guide-blocks.py writes the blocks as one script, and says how a
# `<!-- guide-test: ... -->` marker changes the block after it. Needs Docker.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
guides=(docs/install.md docs/connector.md)
image=iof-guide-test:check
# A version no release uses, so the test never overwrites a real archive in dist/.
version=0.0.0-guide
name="iof-$version-$(uname -m)-unknown-linux-musl"
work="$(mktemp -d)"
trap 'rm -rf "$work" "dist/$name.tar.gz" "dist/$name.tar.gz.sha256"' EXIT
fail() { echo "test-guides: $1" >&2; exit 1; }

# The clean machine. Its base image is downloaded, so the build is tried again as
# scripts/retry.sh says.
cat >"$work/Dockerfile" <<'EOF'
FROM debian:12-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e
COPY --chmod=755 apt-install.sh /usr/local/bin/
RUN apt-install.sh ca-certificates curl openssl sudo \
    && rm -rf /var/lib/apt/lists/* /usr/local/bin/apt-install.sh
EOF
scripts/retry.sh docker build -q -t "$image" -f "$work/Dockerfile" scripts >/dev/null

# The stand-ins, in the directory the reader works in.
home="$work/home"
mkdir "$home"
archive="$(scripts/release-build.sh "$version")"
cp "$archive" "$archive.sha256" "$home/"
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 1 \
  -subj /CN=iof-guide-test-ca -keyout "$work/ca-key.pem" -out "$home/ca.pem" 2>/dev/null
openssl req -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes \
  -subj /CN=iof.example.net -keyout "$home/privkey.pem" -out "$work/server.csr" 2>/dev/null
openssl x509 -req -in "$work/server.csr" -CA "$home/ca.pem" -CAkey "$work/ca-key.pem" \
  -CAcreateserial -days 1 -extfile <(printf 'subjectAltName=DNS:iof.example.net\n') \
  -out "$home/fullchain.pem" 2>/dev/null
chmod -R a+rX "$home"

# The guides' blocks, as one script, after the commands that put the stand-ins where the
# reader has them.
{
  echo 'set -euo pipefail'
  echo 'cd ~ && cp /stand-ins/*.tar.gz /stand-ins/*.sha256 /stand-ins/*.pem .'
  echo 'cp ca.pem /usr/local/share/ca-certificates/iof-guide-test-ca.crt'
  echo 'update-ca-certificates >/dev/null'
  scripts/guide-blocks.py "${guides[@]}"
} >"$home/guides.sh"

# What the reader has at the end: a server that knows the device the connector guide
# checked in, with a flag set built and signed for it.
cat >>"$home/guides.sh" <<'EOF'
echo "--- the result"
iof device show sensor-17 | grep -q '"id": "sensor-17"'
EOF

docker run --rm --add-host iof.example.net:127.0.0.1 -v "$home:/stand-ins:ro" "$image" \
  bash /stand-ins/guides.sh >"$work/log" 2>&1 || {
  cat "$work/log" >&2
  fail "a step of the guides failed (the last --- line names its block)"
}
echo "guides: docs/install.md and docs/connector.md run on a clean Debian machine"
