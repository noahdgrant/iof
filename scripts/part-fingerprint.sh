#!/usr/bin/env bash
# Prints what decides the result of a part of the checks on this machine, one thing a line, so
# that scripts/check.sh does not run the part again while nothing of it has changed:
#
# - each file of the working tree the part can read (scripts/changed-parts.sh --reads), with
#   its content's hash and whether it can be executed;
# - what the part's own state script prints, when it has one (scripts/checks/lib.sh);
# - the system's packages, the tools the parts run and the Python packages;
# - the environment variables that change what a build or a test does, their values hashed,
#   as one can be a secret.
#
# To see why a part ran again, compare two outputs.
#
# It leaves out what decides only where a download comes from or where a file is put, such as
# npm's and Maven's settings and TMPDIR, and files git ignores, which the parts make themselves.
#
#   scripts/part-fingerprint.sh <part>
#
# Exits 0 when it printed all of it, 2 for a part that is not declared, and otherwise 1 or as
# the command that failed: then nothing is known of the part, and it must run.
set -euo pipefail
part="${1:?usage: scripts/part-fingerprint.sh <part>}"
cd "$(git rev-parse --show-toplevel)"
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
# shellcheck source=scripts/checks/lib.sh
. scripts/checks/lib.sh

# The parts' tests then use a database server of the user's, which can change by itself.
if [ -n "${IOF_TEST_POSTGRES:-}" ]; then
  echo "scripts/part-fingerprint.sh: IOF_TEST_POSTGRES names a server whose state it cannot tell" >&2
  exit 1
fi

echo "part $part"
{
  scripts/changed-parts.sh --reads "$part"
  printf '%s\0' scripts/part-fingerprint.sh
} | python3 -I -c '
import hashlib, os, stat, sys
# Sorted, as git lists the files it does not track apart from those it does.
for path in sorted(sys.stdin.buffer.read().split(b"\0")[:-1]):
    mode = os.lstat(path).st_mode
    if stat.S_ISLNK(mode):
        kind, content = "link", os.readlink(path)
    elif stat.S_ISREG(mode):
        with open(path, "rb") as file:
            content = file.read()
        kind = "program" if mode & stat.S_IXUSR else "file"
    else:
        sys.exit("not a file: " + os.fsdecode(path))
    print("file", kind, hashlib.sha256(content).hexdigest(), repr(path))
'

if [ -f "scripts/checks/$part/state" ]; then
  echo "state"
  bash -euo pipefail "scripts/checks/$part/state"
fi

# The compilers and libraries a package manager installed. Where it finds none that it knows,
# a library can change unseen.
echo "system $(uname -sm)"
if [ -f /var/lib/dpkg/status ]; then
  sha256sum /var/lib/dpkg/status
elif command -v rpm >/dev/null; then
  rpm -qa | LC_ALL=C sort | sha256sum
elif command -v pacman >/dev/null; then
  pacman -Q | sha256sum
else
  echo "scripts/part-fingerprint.sh: no package manager it knows" >&2
  exit 1
fi

# Those of the tools that came some other way: where each is, and its size and time, which a
# new version changes. Rust's version is each workspace's rust-toolchain.toml's.
for tool in arm-none-eabi-gcc bash c++ cargo cargo-clippy cargo-deny cargo-fmt cc cddl clang \
  cmake ctest curl docker g++ gcc git java javac ld make mosquitto ninja openssl pip3 \
  pkg-config python3 qemu-system-arm qemu-system-xtensa rustc rustup sccache tar unzip west; do
  at="$(type -P "$tool" || true)"
  [ -z "$at" ] || at="$(realpath "$at")"
  echo "tool $tool ${at:-none}${at:+ $(stat -c '%s %Y' "$at")}"
done
# The JDKs use_jdk chooses from.
while IFS= read -r home; do
  echo "jdk $home $(jdk_release "$home")"
done < <(glob_dirs "${JAVA_HOME:+$JAVA_HOME:}${IOF_JDK_SEARCH:-$(jdk_search_default)}")
files_state "${CARGO_HOME:-$HOME/.cargo}/config.toml" "${CARGO_HOME:-$HOME/.cargo}/config" \
  "${RUSTUP_HOME:-$HOME/.rustup}/settings.toml"
python_packages

# Not those that say how a run goes and not what a part does: check.sh's own, and the
# hardware tests' IOF_RIG, which no part reads.
names='^(IOF_.*|CARGO.*|RUST.*|SCCACHE.*|CCACHE.*|CC|CXX|CPP|AR|AS|LD|NM|[A-Z_]*FLAGS|LD_.*|LIBRARY_PATH'
names+='|C_INCLUDE_PATH|CPLUS_INCLUDE_PATH|CPATH|PKG_CONFIG.*|OPENSSL.*|SSL_CERT.*|LIBCLANG.*|BINDGEN.*|LLVM.*'
names+='|CMAKE.*|CTEST.*|NINJA.*|MAKE.*|ZEPHYR.*|BSIM.*|WEST.*|IDF.*|ESP.*|ANDROID.*|JAVA.*|JDK.*|_JAVA_.*'
names+='|MAVEN.*|MVN.*|NODE.*|NPM.*|npm_.*|PLAYWRIGHT.*|PYTHON.*|PIP_.*|PYTEST.*|VIRTUAL_ENV|DOCKER.*|COMPOSE.*'
names+='|BUILDKIT.*|GIT_(CONFIG.*|DIR|WORK_TREE|INDEX_FILE)|GITHUB_BASE_REF|LANG|LANGUAGE|LC_.*|TZ)$'
while IFS= read -r name; do
  case $name in IOF_CHECK_* | IOF_RIG) continue ;; esac
  [[ ! $name =~ $names ]] || echo "variable $name $(printf '%s' "${!name}" | sha256sum)"
done < <(compgen -e | LC_ALL=C sort)
