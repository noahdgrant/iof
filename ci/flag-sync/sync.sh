#!/usr/bin/env bash
# Runs `iof flag sync` for a firmware repository's CI (IOF-377), as the GitHub Action in this
# folder and the GitLab CI template beside it do. docs/ci.md says how to use them.
#
#   sync.sh dry-run   on a change request: says what the sync would do, and creates nothing
#   sync.sh sync      on the default branch: creates the new flags, then runs `iof flag check`
#
# It reads:
#   IOF_SERVER, IOF_KEY, IOF_PROJECT   as iof reads them
#   IOF                  the iof command, `iof` when unset
#   IOF_FLAGS_FOLDER     the firmware's folder of flag files
#   IOF_TEMPLATE         optional: the flag template each new flag starts from
#   IOF_MIN_FIRMWARE     optional: the firmware version being built, each new flag's first
#   IOF_SYNC_REPORT      the Markdown file it writes what it found to, for a comment
#
# It needs jq. It exits as iof does: 1 when the server refused, 2 when iof could not run.
set -euo pipefail

mode=${1:-}
case "$mode" in
  dry-run | sync) ;;
  *)
    echo "usage: sync.sh dry-run|sync" >&2
    exit 2
    ;;
esac
iof=${IOF:-iof}
folder=${IOF_FLAGS_FOLDER:?set IOF_FLAGS_FOLDER to the folder of flag files}
report=${IOF_SYNC_REPORT:?set IOF_SYNC_REPORT to the file to write the report to}

args=(flag sync "$folder")
[ -z "${IOF_TEMPLATE:-}" ] || args+=(--template "$IOF_TEMPLATE")
[ -z "${IOF_MIN_FIRMWARE:-}" ] || args+=(--min-firmware "$IOF_MIN_FIRMWARE")
[ "$mode" = sync ] || args+=(--dry-run)

answer=$(mktemp)
trap 'rm -f "$answer"' EXIT
# iof's warnings and notes go to the log as they are.
"$iof" "${args[@]}" >"$answer"

# The Markdown a person reads on the change request, and in the job's summary.
jq -r --arg folder "$folder" '
  def names(list): list | map("- `\(.)`") | join("\n");
  "<!-- iof flag sync -->",
  (if .dry_run then "### IoF flags: what merging this creates" else "### IoF flags: synced" end),
  "",
  (if (.new | length) == 0 then
     "No flag in `\($folder)` is new to the project."
   else
     (if .dry_run then "Created off once this merges and the default branch builds:" else "Created off:" end),
     "",
     (.new | map("- `\(.name)`" + (if .description == "" then " (no description: give its flag file a first `#` line)" else ": \(.description)" end)) | join("\n"))
   end),
  (if (.closed | length) > 0 then
     "", "Declared, and closed:", "",
     (.closed | map("- `\(.name)`: closed as \(.state): remove its check and \(if .state == "kept" then "keep" else "delete" end) the behaviour") | join("\n"))
   else empty end),
  (if (.undeclared | length) > 0 then
     "", "Active, and no longer declared here. Nothing changes them; close each once no firmware declares it:", "",
     names(.undeclared)
   else empty end)
' "$answer" >"$report"
cat "$report"

if [ "$mode" = sync ]; then
  # Every flag declared is now on the server, so this fails only on one that is not.
  "$iof" flag check "$folder" >/dev/null
fi
