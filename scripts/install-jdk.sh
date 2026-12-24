#!/usr/bin/env bash
# Installs the JDK CI builds the Java connectors on: Ubuntu 24.04's own OpenJDK packages, of
# the release connectors/lwm2m-leshan/.java-version names.
#
#   scripts/install-jdk.sh
#
# The two packages are pinned here by version and checksum (scripts/fetch-pinned.py). They
# come from Ubuntu's archive, or from Launchpad, which keeps a version after the archive has
# dropped it for a newer one. scripts/apt-install.sh installs them, with what they depend on.
# Prints the JDK's directory on stdout and all else on stderr. In a GitHub Actions job it also
# makes that JDK the later steps' JAVA_HOME and the first on their PATH, before any the
# runner came with. For Ubuntu 24.04 on x86-64 only. Exits 0 with the JDK installed, 2 on
# another system, 1 when the packages are not of the release .java-version names, and
# otherwise as the script that failed did.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# shellcheck source=scripts/checks/lib.sh
. "$root/scripts/checks/lib.sh"

# Change .java-version, this version and its checksums together. The checksums are those in
# Ubuntu's package index: apt-cache show openjdk-11-jdk-headless openjdk-11-jre-headless
version=11.0.33.1+1-1ubuntu1~24.04.1
jdk_sha256=f67905e9ab391681d72e308baf1c2ed32a7c65911e86bdefdef8c5cb28a17d6f
jre_sha256=86d8b1cf8200f8386ca0b109c2836703097fc2ba36ae6e43d989ce805a7c5dde
home=/usr/lib/jvm/java-11-openjdk-amd64

# shellcheck source=/dev/null
. /etc/os-release
if [ "$ID $VERSION_ID $(uname -m)" != "ubuntu 24.04 x86_64" ]; then
  echo "install-jdk: it installs Ubuntu 24.04's packages for x86-64, and this is $ID ${VERSION_ID:-} on $(uname -m)" >&2
  exit 2
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
chmod 755 "$work"
for package in "jdk $jdk_sha256" "jre $jre_sha256"; do
  read -r kind sha256 <<<"$package"
  file="openjdk-11-$kind-headless_${version}_amd64.deb"
  "$root/scripts/fetch-pinned.py" \
    "http://archive.ubuntu.com/ubuntu/pool/universe/o/openjdk-lts/$file" "$sha256" "$work/$kind.deb" \
    "https://launchpad.net/ubuntu/+archive/primary/+files/$file" >&2
done
"$root/scripts/apt-install.sh" "$work/jre.deb" "$work/jdk.deb" >&2

want="$(sed 's/+.*//' "$root/connectors/lwm2m-leshan/.java-version")"
have="$(jdk_release "$home")"
if ! jdk_matches "$have" "$want"; then
  echo "install-jdk: installed JDK ${have:-unknown}, but connectors/lwm2m-leshan/.java-version names $want" >&2
  exit 1
fi
if [ -n "${GITHUB_ENV:-}" ] && [ -n "${GITHUB_PATH:-}" ]; then
  echo "JAVA_HOME=$home" >>"$GITHUB_ENV"
  echo "$home/bin" >>"$GITHUB_PATH"
fi
echo "$home"
