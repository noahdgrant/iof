#!/usr/bin/env bash
# SessionStart hook (startup, resume, clear and compact). Tells the session where the units stand,
# so a session that supervises ns starts from the facts and not from a memory of them.
set -u
command -v ns >/dev/null 2>&1 || exit 0
status=$(ns status 2>/dev/null) || exit 0
lines=$(jq -r '.units[] | select(.status != null and .status != "status:done")
  | "- #\(.unit) \(.title): \(.status | sub("^status:"; ""))"
    + (if .state then ", state \(.state)" else "" end)
    + (if .change_request and .change_request.state == "open" then ", change request \(.change_request.url) (\(.change_request.base))" else "" end)' <<<"$status" 2>/dev/null)
[ -n "$lines" ] || exit 0
cat <<MSG
Units of this repository that are not done (from \`ns status\`):
$lines

When you start, resume or check on units with \`ns\`, load the ns-supervise skill first and follow it.
MSG
