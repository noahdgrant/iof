#!/usr/bin/env bash
# Tests scripts/check-ui-reach.py: in a repository with an API document, a web application and
# two plugins, it passes when the web application calls every operation and plugin action or
# the list of exceptions names it with a reason, and fails naming the cause on a new operation
# or plugin action the web application does not call, an entry with no reason, an entry for
# what the web application calls, an entry for nothing, and a list out of order. An action
# named only in words, or only in a test, is not called.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
here="$PWD"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failures=0
list=scripts/checks/ui-reach/unreached.txt

# file <path> <content>
file() { mkdir -p "$(dirname "$work/$1")"; printf '%s\n' "$2" >"$work/$1"; }
# check <case> <want exit code> <text the output must contain>
check() {
  local out code=0
  out="$(python3 "$here/scripts/check-ui-reach.py" "$work" 2>&1)" || code=$?
  if [ "$code" != "$2" ] || [[ "$out" != *"$3"* ]]; then
    printf 'FAIL %s: exit %s (want %s, with "%s"), output:\n%s\n' "$1" "$code" "$2" "$3" "$out"
    failures=$((failures + 1))
  fi
}
# api <operation>...: an API document of these operations, each `METHOD path id`.
api() {
  local each method path id items=""
  for each in "$@"; do
    read -r method path id <<<"$each"
    items+="\"$path\": {\"${method,,}\": {\"operationId\": \"$id\"}},"
  done
  file server/iof-server/openapi.json "{\"paths\": {${items%,}}}"
}

api 'GET /v1/flags listFlags' 'POST /v1/plugins/{name}/actions/{action} actPlugin' 'GET /v1/openapi.json getOpenApi'
file server/plugins/schedules/src/lib.rs '    fn describe() -> Description {
        let action = |name: &str| Action { name: name.to_owned() };
        Description {
            settings: vec![Setting { name: "a-setting".to_owned() }],
            actions: vec![action("start"), action("preset-new")],
        }
    }'
file server/plugins/probe/src/lib.rs 'actions: vec![
    Action { name: "look".to_owned(), needs: Access::Reading },
]'
file web/src/flags/page.tsx 'operator(project).GET("/v1/flags", { params: {} });'
file web/src/schedules/schedule.ts 'export const act = (action: string) =>
  operator(project).POST("/v1/plugins/{name}/actions/{action}", { params: { path: { name: "schedules", action } } });'
file web/src/schedules/dialogs.tsx 'import { act } from "./schedule.ts";
act("start");'
file web/src/change-log/words.ts 'const PRESET = { "schedules": 1, "preset-new": "made" };'
file web/src/schedules/dialogs.test.tsx 'import { act } from "./schedule.ts";
act("preset-new");'
file "$list" '# The exceptions.
action schedules/preset-new: not yet
operation getOpenApi: the document itself
plugin probe: only the tests install it'
check "all reached or listed" 0 "but the 3 $list names"

api 'GET /v1/flags listFlags' 'POST /v1/plugins/{name}/actions/{action} actPlugin' 'GET /v1/openapi.json getOpenApi' \
  'DELETE /v1/flags/{name} deleteFlag'
check "a new operation" 1 "the web UI does not call operation deleteFlag"
file web/src/flags/remove.tsx 'operator(project).DELETE(
  "/v1/flags/{name}", { params: { path: { name } } });'
check "the new operation called" 0 ""
api 'GET /v1/flags listFlags' 'POST /v1/plugins/{name}/actions/{action} actPlugin' 'GET /v1/openapi.json getOpenApi'
rm "$work/web/src/flags/remove.tsx"

sed -i 's/action("preset-new")/action("preset-new"), action("pause")/' "$work/server/plugins/schedules/src/lib.rs"
check "a new plugin action" 1 "the web UI does not call action schedules/pause"
file web/src/schedules/pause.tsx 'import { act } from "./schedule";
act("pause");'
check "the new action called" 0 ""

file "$list" 'action schedules/preset-new:
operation getOpenApi: the document itself
plugin probe: only the tests install it'
check "an entry with no reason" 1 "$list:1: action schedules/preset-new gives no reason"
file "$list" 'action schedules/preset-new
operation getOpenApi: the document itself
plugin probe: only the tests install it'
check "an entry with no colon" 1 "$list:1: action schedules/preset-new gives no reason"
file "$list" 'action schedules/preset-new: not yet
action schedules/start: not yet
operation getOpenApi: the document itself
plugin probe: only the tests install it'
check "an entry for an action the web UI calls" 1 "$list:2: the web UI calls action schedules/start: take it off the list"
file "$list" 'action schedules/preset-new: not yet
operation getOpenApi: the document itself
operation listFlags: not yet
plugin probe: only the tests install it'
check "an entry for an operation the web UI calls" 1 "$list:3: the web UI calls operation listFlags: take it off the list"
file "$list" 'action schedules/preset-new: not yet
action schedules/preset-old: gone
operation getOpenApi: the document itself
plugin probe: only the tests install it'
check "an entry for nothing" 1 "$list:2: there is no action schedules/preset-old"
file "$list" 'action schedules/preset-new: not yet
operation getOpenApi: the document itself
plugin gone: only the tests install it'
check "a plugin that is not there" 1 "$list:3: there is no plugin gone under server/plugins/"
file web/src/probe.ts 'operator(project).POST("/v1/plugins/{name}/actions/{action}", { params: { path: { name: "probe", action: "look" } } });'
file "$list" 'action schedules/preset-new: not yet
operation getOpenApi: the document itself
plugin probe: only the tests install it'
check "a plugin whose every action the web UI calls" 1 "$list:3: the web UI calls every action of probe"
rm "$work/web/src/probe.ts"
file "$list" 'operation getOpenApi: the document itself
action schedules/preset-new: not yet
plugin probe: only the tests install it'
check "a list out of order" 1 "$list:2: \"action schedules/preset-new\" comes before \"operation getOpenApi\""
file "$list" 'what is this
action schedules/preset-new: not yet
operation getOpenApi: the document itself
plugin probe: only the tests install it'
check "a line that is no entry" 1 "$list:1: \"what is this\" is not"
rm "$work/$list"
check "no list" 2 "cannot read $list"

if [ "$failures" -ne 0 ]; then
  echo "test-check-ui-reach: $failures case(s) failed" >&2
  exit 1
fi
echo "check-ui-reach: every case passes"
