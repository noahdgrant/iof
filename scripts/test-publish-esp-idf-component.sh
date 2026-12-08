#!/usr/bin/env bash
# Tests scripts/publish-esp-idf-component.sh, which uploads the ESP-IDF component to the
# ESP Component Registry in the release workflow. A stand-in compote on PATH records each
# call and, for `pack`, leaves an archive of the version it is told, so this needs no
# ESP-IDF. What the package holds is checked by building it (scripts/check-esp-idf.sh).
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
status=0

mkdir -p "$work/bin"
cat >"$work/bin/compote" <<'END'
#!/usr/bin/env bash
case "$2" in
  pack)
    while [ "$1" != --dest-dir ]; do shift; done
    : >"$2/iof_$PACKS.tgz"
    echo "pack" >>"$CALLS"
    ;;
  upload)
    # The archive's folder is a temporary one, so only its name is recorded.
    echo "$*" | sed 's|--archive [^ ]*/|--archive |; s|$| token='"${IDF_COMPONENT_API_TOKEN:-}"'|' >>"$CALLS"
    exit "${UPLOAD_EXIT:-0}"
    ;;
esac
END
chmod +x "$work/bin/compote"

# expect "<case>" "<exit>" "<compote calls>" "<text the output must hold, or empty>" <version> NAME=value...
expect() {
  local case="$1" want_exit="$2" want="$3" text="$4" version="$5" exit=0
  shift 5
  : >"$work/calls"
  env -i PATH="$work/bin:$PATH" HOME="$work" CALLS="$work/calls" PACKS=0.2.0 "$@" \
    scripts/publish-esp-idf-component.sh "$version" >"$work/out" 2>&1 || exit=$?
  if [ "$exit" != "$want_exit" ] || [ "$(cat "$work/calls")" != "$want" ]; then
    printf 'publish-esp-idf-component: %s: expected exit %s and calls\n%s\ngot exit %s and calls\n%s\noutput:\n%s\n' \
      "$case" "$want_exit" "$want" "$exit" "$(cat "$work/calls")" "$(cat "$work/out")" >&2
    status=1
  elif [ -n "$text" ] && ! grep -qF -- "$text" "$work/out"; then
    printf 'publish-esp-idf-component: %s: output lacks %s:\n%s\n' "$case" "$text" "$(cat "$work/out")" >&2
    status=1
  fi
}

upload="component upload --namespace noahdgrant --name iof --archive iof_0.2.0.tgz --allow-existing token=t"

expect "with no token it uploads nothing, says so, and passes" 0 "" \
  "::notice title=ESP Component Registry::IDF_COMPONENT_API_TOKEN is not set" 0.2.0
expect "an empty token is no token" 0 "" "::notice" 0.2.0 IDF_COMPONENT_API_TOKEN=
expect "it packs the component and uploads that package" 0 "pack
$upload" "" 0.2.0 IDF_COMPONENT_API_TOKEN=t
expect "an upload that fails fails the step" 1 "pack
$upload" "" 0.2.0 IDF_COMPONENT_API_TOKEN=t UPLOAD_EXIT=1
expect "a package of another version is not uploaded" 1 "pack" \
  "does not carry version 0.3.0" 0.3.0 IDF_COMPONENT_API_TOKEN=t
expect "with no version it uploads nothing" 2 "" "name the version" "" IDF_COMPONENT_API_TOKEN=t

[ "$status" = 0 ] && echo "publish ESP-IDF component: the packed release, and nothing without a token"
exit "$status"
