# shellcheck shell=bash
# What scripts/check.sh, scripts/changed-parts.sh and the parts' run scripts share.
#
# Each part of the checks is a directory of this one, named for the part, which declares it:
#
#   description  what it checks and what it needs, one line, which check.sh --list prints
#   order        a number: parts run, and are listed, from the lowest up, equal ones by name
#   paths        the files it reads: one extended regular expression a line, matched against
#                a changed file's path from the repository's root; # starts a comment line,
#                and ! starts a pattern of files it does not read, which leaves them out of
#                it whatever its other patterns match, such as the tests of a package it
#                builds but does not test. scripts/check-path-edges.py checks the patterns
#                against what the code shows the part reads.
#   how-to-run.md
#                what it needs on the machine (tools, versions, environment variables) and
#                how to run it alone; docs/agents/how-to-run.md says what holds for every part
#   run          what it runs: a bash script, run from the repository's root. A part with
#                none is another workflow's, which check.sh does not have.
#   reads        optional: what else can decide its result, as patterns like those of paths, for
#                the files that a change to does not choose it for in CI, as another part
#                checks them there. A pass does not count any more when one of them changes
#                (scripts/check.sh, and scripts/ci-passes.py in CI), and they win over its ! patterns.
#   state        optional: a bash script, run from the repository's root, that prints what
#                decides its result and is not a file of the working tree, such as the Zephyr
#                workspace or the repository's tags. When it fails, the part always runs.
#   state-in-ci  with a state: one line that says how the part's own files, such as its job's
#                workflow, tell in CI what state prints. Without it CI keeps no record of the
#                part's passes, and runs it every time it is chosen (scripts/ci-passes.py).
#   job          the id, in its workflow, of the CI job that runs it, which CI skips when
#                none of its parts is to run. Parts that build the same Rust workspace
#                share a job, so that it builds once.
#
# A sample declares which parts read it in a file of its own,
# samples/<platform>/<name>/check-paths, so that adding a sample edits no part: one part and
# one extended regular expression a line, matched against a changed file's path from the
# sample's directory, and with ! first one that leaves files of the sample out of the part;
# # starts a comment line.
#
# Each platform the agent runs on has parts of its own, in a job of its own: one named for the
# platform, which runs its tests on Linux, builds its firmware and measures its footprint, and
# <platform>-sample, which runs it against iof-server. A platform's own folders, under
# agent/ports/, samples/ and tests/, run its parts and no other platform's. What several
# platforms build is in a folder of its own (scripts/check-platform-folders.py), runs each
# platform that builds it, and has its own tests in the core part.
#
# A pattern reaches a Markdown file only when it names one, with `\.md` in it, so that a
# change to a README no build reads runs no more than the documents' parts. A part whose
# build or tests read a Markdown file, such as a README a package holds, names it so.
#
# A paths or check-paths file holds its comments at the top, then its lines in byte order
# (scripts/check-sorted-lists.sh --paths).

# A part's run script, and any script it calls, calls pass_not_kept where it passes without
# doing all its work, for want of a tool or for any other reason, and where its result depends
# on something that changes by itself, such as packages installed with no version. Then the
# pass does not count for the next run (scripts/check.sh), in CI either.

# pass_not_kept <why>: prints why, and keeps check.sh from recording the running part's pass.
# It does so through the file IOF_CHECK_NOT_KEPT names, which a program that is not bash adds
# a line to itself. A test that runs such a script in a scratch tree unsets the variable, as
# what is left out there is not left out of the part.
pass_not_kept() {
  echo "$1"
  [ -z "${IOF_CHECK_NOT_KEPT:-}" ] || printf '%s\n' "$1" >>"$IOF_CHECK_NOT_KEPT"
}

# parts_in <checks directory>: every part declared there, one per line, in order. Returns 2,
# saying why, when a directory does not declare its part.
parts_in() {
  local dir name file order numbered=""
  for dir in "$1"/*/; do
    dir=${dir%/}
    name=${dir##*/}
    for file in description how-to-run.md order paths; do
      if [ ! -f "$dir/$file" ]; then
        echo "scripts/checks/$name: no $file file" >&2
        return 2
      fi
    done
    if [ "$(grep -c '' "$dir/description")" != 1 ] || ! grep -q . "$dir/description"; then
      echo "scripts/checks/$name: description must be one line" >&2
      return 2
    fi
    if ! grep -q '[^[:space:]]' "$dir/how-to-run.md"; then
      echo "scripts/checks/$name: how-to-run.md is empty" >&2
      return 2
    fi
    order="$(cat "$dir/order")"
    if [[ ! $order =~ ^[0-9]+$ ]]; then
      echo "scripts/checks/$name: order must be a number" >&2
      return 2
    fi
    numbered+="$order $name"$'\n'
  done
  printf '%s' "$numbered" | LC_ALL=C sort -k1,1n -k2,2 | cut -d' ' -f2
}

# glob_dirs <patterns>: each directory that the glob patterns, separated by colons, match,
# one a line, in the patterns' order. A caller that may stop reading before the end takes the
# whole list first, as `found="$(glob_dirs ...)"`: one that returns from inside
# `while read ... done < <(glob_dirs ...)` closes the pipe while glob_dirs may still be
# writing, and its printf then says "Broken pipe" on stderr, or not, as the timing falls.
glob_dirs() {
  local pattern dir patterns
  IFS=: read -r -a patterns <<<"$1"
  for pattern in "${patterns[@]}"; do
    [ -n "$pattern" ] || continue
    while IFS= read -r dir; do
      if [ -d "$dir" ]; then printf '%s\n' "$dir"; fi
    # compgen lists in the order the directory holds them; sorted, the first match is the same
    # on every machine.
    done < <({ compgen -G "$pattern" || true; } | LC_ALL=C sort)
  done
}

# jdk_search_default: the places JDKs are usually installed, as glob patterns separated by
# colons: the Linux packages', /opt, SDKMAN!'s, mise's, asdf's, IntelliJ's and macOS's.
# IOF_JDK_SEARCH replaces them, as the tests of this file do.
jdk_search_default() {
  local home=${HOME:-/nonexistent}
  printf '%s' "/usr/lib/jvm/*:/usr/java/*:/opt/*jdk*:$home/.sdkman/candidates/java/*"
  printf '%s' ":$home/.local/share/mise/installs/java/*:$home/.asdf/installs/java/*:$home/.jdks/*"
  printf '%s' ":/Library/Java/JavaVirtualMachines/*/Contents/Home"
}

# jdk_release <JDK folder>: the release of the JDK there, from JAVA_VERSION in its release
# file, or else from what its java says; nothing when it has neither.
jdk_release() {
  local release=""
  if [ -f "$1/release" ]; then
    release="$(sed -n '/^JAVA_VERSION=/{s/^JAVA_VERSION="\{0,1\}\([^"]*\)"\{0,1\}[[:space:]]*$/\1/p;q;}' "$1/release")"
  fi
  if [ -z "$release" ] && [ -x "$1/bin/java" ]; then
    release="$(java_release "$1/bin/java")"
  fi
  printf '%s\n' "$release"
}

# java_release <java>: the release that java says it is; nothing when it says none.
java_release() {
  local release
  release="$("$1" -XshowSettings:properties -version 2>&1 |
    sed -n '/^ *java\.version = /{s///p;q;}')" || true
  printf '%s\n' "$release"
}

# jdk_matches <release> <wanted release>: the release is the wanted one, or a later build of it.
jdk_matches() {
  case "$1" in
    "$2" | "$2".*) return 0 ;;
  esac
  return 1
}

# use_jdk <directory>: makes the JDK of the release <directory>/.java-version pins the one that
# runs, and says which it is, on stderr. A JAVA_HOME of that release wins; with none set, a java
# on PATH of that release; otherwise the first JDK of that release in the places
# jdk_search_default names, which it exports as JAVA_HOME, its bin first on PATH. Returns 1,
# naming the release and where it looked, when there is none.
use_jdk() {
  local want have home homes java search
  want="$(sed 's/+.*//' "$1/.java-version")"
  if [ -n "${JAVA_HOME:-}" ]; then
    have="$(jdk_release "$JAVA_HOME")"
    if jdk_matches "$have" "$want"; then
      export PATH="$JAVA_HOME/bin:$PATH"
      echo "$1: JDK $have, from JAVA_HOME ($JAVA_HOME)" >&2
      return 0
    fi
    echo "$1: JAVA_HOME ($JAVA_HOME) is JDK ${have:-unknown}, but .java-version pins $want; looking for one" >&2
  elif java="$(command -v java)"; then
    have="$(java_release "$java")"
    if jdk_matches "$have" "$want"; then
      echo "$1: JDK $have, from PATH ($java)" >&2
      return 0
    fi
  fi
  search="${IOF_JDK_SEARCH:-$(jdk_search_default)}"
  homes="$(glob_dirs "$search")"
  while IFS= read -r home; do
    [ -n "$home" ] || continue
    [ -x "$home/bin/java" ] && [ -x "$home/bin/javac" ] || continue
    have="$(jdk_release "$home")"
    if jdk_matches "$have" "$want"; then
      export JAVA_HOME="$home"
      export PATH="$home/bin:$PATH"
      echo "$1: JDK $have, found at $home" >&2
      return 0
    fi
  done <<<"$homes"
  echo "$1: no JDK $want, the release .java-version pins, in JAVA_HOME, on PATH or in ${search//:/ }; install one there, from any vendor, or set JAVA_HOME to one" >&2
  return 1
}

# zephyr_version: the Zephyr release the checks build with, which scripts/zephyr-workspace.sh
# checks out.
zephyr_version() {
  echo 4.3.0
}

# zephyr_workspace_dir: where scripts/zephyr-workspace.sh makes the Zephyr workspace when it is
# given no folder, named for the release, so that a new release makes a new one.
zephyr_workspace_dir() {
  echo "${XDG_DATA_HOME:-${HOME:-/nonexistent}/.local/share}/iof/zephyr-$(zephyr_version)"
}

# zephyr_workspace_hint: what to do when there is no Zephyr workspace.
zephyr_workspace_hint() {
  echo "ZEPHYR_BASE is not set and there is no Zephyr workspace at $(zephyr_workspace_dir): make one with scripts/zephyr-workspace.sh, or set ZEPHYR_BASE to the zephyr folder of a Zephyr $(zephyr_version) workspace"
}

# use_zephyr_workspace: with ZEPHYR_BASE unset, uses the workspace at zephyr_workspace_dir:
# exports ZEPHYR_BASE as its zephyr folder, puts the bin folder of its Python environment, .venv,
# first on PATH, and says so on stderr. A ZEPHYR_BASE that is set wins, and is left as it is.
# Returns 1, changing nothing, when ZEPHYR_BASE is unset and there is no workspace.
use_zephyr_workspace() {
  local ws
  [ -z "${ZEPHYR_BASE:-}" ] || return 0
  ws="$(zephyr_workspace_dir)"
  [ -d "$ws/.west" ] && [ -f "$ws/zephyr/VERSION" ] || return 1
  export ZEPHYR_BASE="$ws/zephyr"
  if [ -x "$ws/.venv/bin/python" ]; then
    export VIRTUAL_ENV="$ws/.venv"
    export PATH="$ws/.venv/bin:$PATH"
  fi
  echo "Zephyr workspace: $ws" >&2
}

# zephyr_sdk_search_default: the places Zephyr's CMake package looks for the Zephyr SDK, as glob
# patterns separated by colons: the SDKs registered in CMake's user package registry, then the
# folders it searches, then the one Zephyr's CI image keeps it in. IOF_ZEPHYR_SDK_SEARCH
# replaces them, as the tests of this file do.
zephyr_sdk_search_default() {
  local home=${HOME:-/nonexistent} entry path
  for entry in "$home/.cmake/packages/Zephyr-sdk"/*; do
    [ -f "$entry" ] || continue
    path=""
    IFS= read -r path <"$entry" || true
    [ -n "$path" ] || continue
    printf '%s:' "${path%/cmake}"
  done
  printf '%s' "$home/zephyr-sdk-*:$home/.local/zephyr-sdk-*:$home/.local/opt/zephyr-sdk-*"
  printf '%s' ":$home/bin/zephyr-sdk-*:/opt/zephyr-sdk-*:/usr/zephyr-sdk-*:/usr/local/zephyr-sdk-*"
  printf '%s' ":/opt/toolchains/zephyr-sdk-*"
}

# use_zephyr_sdk: with ZEPHYR_SDK_INSTALL_DIR unset, exports it as the Zephyr SDK of the release
# $ZEPHYR_BASE/SDK_VERSION names, or else the latest installed, from the places
# zephyr_sdk_search_default names, and says so on stderr. Zephyr's own builds find the SDK
# themselves; the builds of other systems that take its compiler need the variable. A
# ZEPHYR_SDK_INSTALL_DIR that is set wins. Changes nothing when there is none.
use_zephyr_sdk() {
  local want="" dir have best="" best_release="" found
  [ -z "${ZEPHYR_SDK_INSTALL_DIR:-}" ] || return 0
  if [ -n "${ZEPHYR_BASE:-}" ] && [ -f "$ZEPHYR_BASE/SDK_VERSION" ]; then
    want="$(cat "$ZEPHYR_BASE/SDK_VERSION")"
  fi
  found="$(glob_dirs "${IOF_ZEPHYR_SDK_SEARCH:-$(zephyr_sdk_search_default)}")"
  while IFS= read -r dir; do
    [ -n "$dir" ] || continue
    [ -f "$dir/sdk_version" ] || continue
    have="$(cat "$dir/sdk_version")"
    if [ -n "$want" ] && [ "$have" = "$want" ]; then
      best=$dir best_release=$have
      break
    fi
    if [ -z "$best" ] || { [ "$have" != "$best_release" ] &&
      [ "$(printf '%s\n%s\n' "$best_release" "$have" | sort -V | tail -n 1)" = "$have" ]; }; then
      best=$dir best_release=$have
    fi
  done <<<"$found"
  [ -n "$best" ] || return 0
  export ZEPHYR_SDK_INSTALL_DIR="$best"
  echo "Zephyr SDK: $best_release, found at $best${want:+ (Zephyr names $want)}" >&2
}

# use_chip_compiler: what the part of a system that is not Zephyr needs to build firmware for a
# chip as the published footprint is measured: the Zephyr SDK's Arm compiler and QEMU
# (use_zephyr_sdk). Returns 1, saying so with pass_not_kept, when there is none. In CI, where
# the job gets them with scripts/fetch-zephyr-sdk.sh, it exits 1 instead.
use_chip_compiler() {
  use_zephyr_workspace || true
  use_zephyr_sdk
  [ ! -x "${ZEPHYR_SDK_INSTALL_DIR:-}/arm-zephyr-eabi/bin/arm-zephyr-eabi-gcc" ] || return 0
  local none="firmware not built and footprint not measured: no Zephyr SDK with an Arm compiler (scripts/fetch-zephyr-sdk.sh gets one, and ZEPHYR_SDK_INSTALL_DIR names it)"
  if [ -n "${CI:-}" ]; then echo "$none" >&2; exit 1; fi
  pass_not_kept "$none"
  return 1
}

# What the parts' state scripts share.

# git_state <checkout>: its commit, and a hash of what is changed in it and not committed.
# Fails when it is not a checkout of its own.
git_state() {
  [ -e "$1/.git" ] || return 1
  printf '%s %s ' "$1" "$(git -C "$1" rev-parse HEAD)" &&
    GIT_OPTIONAL_LOCKS=0 git -C "$1" diff HEAD | sha256sum
}

# python_packages [python]: the packages that python, python3 on PATH when not given, has.
python_packages() {
  "${1:-python3}" -c 'import importlib.metadata, sys
print(sys.version.replace("\n", " "))
for line in sorted({f"{d.name} {d.version}" for d in importlib.metadata.distributions()}): print(line)'
}

# files_state <file or directory>...: the path, size and time of each file there; a path that
# is not there prints nothing.
files_state() {
  local path
  for path; do
    if [ -e "$path" ]; then find -L "$path" -type f -printf '%p %s %T@\n'; fi
  done | LC_ALL=C sort
}

# zephyr_state: the Zephyr workspace and SDK the builds use: every checkout in the workspace,
# the BabbleSim built there and the Python packages.
zephyr_state() {
  local top checkout checkouts
  use_zephyr_workspace 2>/dev/null || { echo "no Zephyr workspace"; return 0; }
  use_zephyr_sdk 2>/dev/null
  echo "ZEPHYR_BASE $ZEPHYR_BASE, SDK ${ZEPHYR_SDK_INSTALL_DIR:-none}"
  files_state "${ZEPHYR_SDK_INSTALL_DIR:-/nonexistent}/sdk_version"
  top="$(cd "$ZEPHYR_BASE/.." && pwd)" || return 1
  [ -d "$top/.west" ] || return 1
  cat "$top/.west/config"
  checkouts="$(find "$top" -maxdepth 6 -name .git -prune | LC_ALL=C sort)"
  while IFS= read -r checkout; do
    git_state "${checkout%/.git}" || return 1
  done <<<"$checkouts"
  files_state "$top/tools/bsim/bin" "$top/tools/bsim/lib"
  python_packages
}

# chip_compiler_state: the Zephyr SDK use_chip_compiler finds.
chip_compiler_state() {
  use_zephyr_workspace 2>/dev/null || true
  use_zephyr_sdk 2>/dev/null
  echo "SDK ${ZEPHYR_SDK_INSTALL_DIR:-none}"
  files_state "${ZEPHYR_SDK_INSTALL_DIR:-/nonexistent}/sdk_version"
}

# esp_idf_state: the ESP-IDF that IDF_PATH names, and the tools and Python packages installed
# for it.
esp_idf_state() {
  local tools="${IDF_TOOLS_PATH:-${HOME:-/nonexistent}/.espressif}" python pythons
  [ -n "${IDF_PATH:-}" ] || { echo "no ESP-IDF"; return 0; }
  git_state "$IDF_PATH" && git -C "$IDF_PATH" submodule status --recursive || return 1
  glob_dirs "$tools/tools/*/*"
  pythons="$(glob_dirs "$tools/python_env/*")"
  while IFS= read -r python; do
    [ -n "$python" ] || continue
    python_packages "$python/bin/python" || return 1
  done <<<"$pythons"
}

# untracked <path>...: the files there that git does not track, for a part that takes only
# those it does.
untracked() { git ls-files --others --exclude-standard -- "$@"; }
