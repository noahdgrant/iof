#!/usr/bin/env bash
# Publishes the Leshan connector to Maven Central at the release's version: its jar,
# sources and javadoc, signed, under the group ID io.github.noahdgrant. The release
# workflow runs it from the tagged tree, after every other release step and before the
# release is published (docs/release.md).
#
#   scripts/publish-maven.sh <version>    such as 0.2.0
#
# It needs four secrets in the environment: MAVEN_CENTRAL_USERNAME and
# MAVEN_CENTRAL_PASSWORD, a Central Portal publishing token, and MAVEN_GPG_PRIVATE_KEY (an
# armored private key) and MAVEN_GPG_PASSPHRASE. With any of them unset it publishes
# nothing, prints a notice for the workflow's summary and passes, so the release still
# goes out. A version Maven Central has already is skipped, so a repeated run is safe.
#
# It downloads nothing while it holds the secrets: scripts/prefetch-maven.sh --release must run
# before it, without them. Every file Maven then uses must have its recorded checksum
# (scripts/maven-from-sources.sh --fetched), or nothing is signed or uploaded.
#
# IOF_MAVEN_REPOSITORY names the repository to ask (default: Maven Central) and IOF_MAVEN
# the Maven command to run, from connectors/lwm2m-leshan (default: that one).
# Exits 2 with no version, otherwise as the first command that fails.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
version="${1:-}"
if [ -z "$version" ]; then
  echo "publish-maven: name the version to publish, such as 0.2.0" >&2
  exit 2
fi
for secret in MAVEN_CENTRAL_USERNAME MAVEN_CENTRAL_PASSWORD MAVEN_GPG_PRIVATE_KEY MAVEN_GPG_PASSPHRASE; do
  if [ -z "${!secret:-}" ]; then
    echo "::notice title=Maven Central::$secret is not set, so the Leshan connector was not published to Maven Central (docs/release.md)"
    exit 0
  fi
done
repository="${IOF_MAVEN_REPOSITORY:-https://repo1.maven.org/maven2}"
artifact="io/github/noahdgrant/iof-connector-leshan/$version/iof-connector-leshan-$version.pom"
if curl -fsS --retry 4 --retry-connrefused -o /dev/null "$repository/$artifact" 2>/dev/null; then
  echo "iof-connector-leshan $version is on Maven Central already"
  exit 0
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
export GNUPGHOME="$work/gnupg"
mkdir -m 700 "$GNUPGHOME"
printf '%s\n' "$MAVEN_GPG_PRIVATE_KEY" | gpg --batch --quiet --import
# The server's credentials are read from the environment, so no secret is written here.
cat >"$work/settings.xml" <<'XML'
<settings>
  <servers>
    <server>
      <id>central</id>
      <username>${env.MAVEN_CENTRAL_USERNAME}</username>
      <password>${env.MAVEN_CENTRAL_PASSWORD}</password>
    </server>
  </servers>
</settings>
XML
mvn=("$PWD/scripts/maven-from-sources.sh" --fetched)
if [ -n "${IOF_MAVEN:-}" ]; then
  mvn=("$IOF_MAVEN")
fi
cd connectors/lwm2m-leshan
"${mvn[@]}" --settings "$work/settings.xml" -P release -Dmaven.install.skip=true \
  -Dmaven.test.skip=true deploy
