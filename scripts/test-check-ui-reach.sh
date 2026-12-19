#!/usr/bin/env bash
# Tests scripts/check-ui-reach.py: in a repository with an API document, a web application and
# two plugins, it passes when the web application calls every operation and plugin action or
# the list of exceptions names it with a reason, and fails naming the cause on a new operation
# or plugin action the web application does not call, an entry with no reason, an entry for
# what the web application calls, an entry for nothing, an entry for a plugin with no actions,
# and a list out of order. An action named only in words, only in a test, only in the type of
# the function that calls the plugin, or in a file that calls that function but not with it, is
# not called, and a call that gives the action in a variable fails naming its file and line. It
# reads actions only from describe() outside tests and comments, and cannot read a describe()
# whose actions it cannot name each of, or that changes them after it builds them.
# A generic form that lists every action and runs one taking the plugin and the action from the
# list, in one file, reaches them all; without the list in the same file such a call fails as
# any other variable action.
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
            actions: vec![action("create"), action("schedule-template-create")],
        }
    }'
file server/plugins/probe/src/lib.rs 'fn describe() -> Description { Description { actions: vec![
    Action {
        name: "look".to_owned(),
        description: "Says, then [lists], name: \"not-an-action\"".to_owned(),
        inputs: vec![Input { name: "flag".to_owned() }],
        needs: Access::Reading,
    },
] } }'
file server/plugins/example/src/lib.rs 'fn describe() -> Description { Description { settings: vec![], actions: Vec::new() } }'
file web/src/flags/page.tsx 'operator(project).GET("/v1/flags", { params: {} });'
file web/src/schedules/schedule.ts 'export const STATES = { running: "pause" };
export const act = <Answer = unknown>(action: "create" | "schedule-template-create" | "pause") =>
  operator(project).POST("/v1/plugins/{name}/actions/{action}", { params: { path: { name: "schedules", action } } });'
file web/src/schedules/dialogs.tsx 'import { STATES, act as run } from "./schedule.ts";
run<{ ok: boolean }>("create");
const asked = "pause";'
file web/src/change-log/words.ts 'const SCHEDULE_TEMPLATE = { "schedules": 1, "schedule-template-create": "created" };'
file web/src/schedules/dialogs.test.tsx 'import { act } from "./schedule.ts";
act("schedule-template-create");'
file "$list" '# The exceptions.
action schedules/schedule-template-create: not yet
operation getOpenApi: the document itself
plugin probe: only the tests install it'
check "all reached or listed" 0 "but the 3 $list names"
file "$list" '# The exceptions.
action schedules/schedule-template-create: not yet
operation getOpenApi: the document itself
plugin example: it has no actions
plugin probe: only the tests install it'
check "an entry for a plugin with no actions" 1 "$list:4: plugin example has no actions: the entry excuses nothing"
file "$list" '# The exceptions.
action schedules/schedule-template-create: not yet
operation getOpenApi: the document itself
plugin probe: only the tests install it'

api 'GET /v1/flags listFlags' 'POST /v1/plugins/{name}/actions/{action} actPlugin' 'GET /v1/openapi.json getOpenApi' \
  'DELETE /v1/flags/{name} deleteFlag'
check "a new operation" 1 "the web UI does not call operation deleteFlag"
file web/src/flags/remove.tsx 'operator(project).DELETE(
  "/v1/flags/{name}", { params: { path: { name } } });'
check "the new operation called" 0 ""
api 'GET /v1/flags listFlags' 'POST /v1/plugins/{name}/actions/{action} actPlugin' 'GET /v1/openapi.json getOpenApi'
rm "$work/web/src/flags/remove.tsx"

sed -i 's/action("schedule-template-create")/action("schedule-template-create"), action("pause")/' "$work/server/plugins/schedules/src/lib.rs"
check "a new plugin action named only in the type and other strings" 1 "the web UI does not call action schedules/pause"
file web/src/schedules/move.tsx 'import { act } from "./schedule";
export const Move = ({ move }: { move: string }) => (move === "pause" ? setAsked("pause") : act("create"));'
check "a new plugin action compared and set as state" 1 "the web UI does not call action schedules/pause"
file web/src/schedules/move.tsx 'import { act } from "./schedule";
const asked = "pause";
export const Move = ({ move }: { move: string }) =>
  act(move);'
check "a call of the wrapper with a variable action" 1 "schedules/move.tsx:4: act is called with the action in a variable: pass the action as a string"
file web/src/schedules/move.tsx 'const action = pick();
operator(project).POST("/v1/plugins/{name}/actions/{action}", { params: { path: { name: "schedules", action } } });'
check "a call of the operation with a variable action" 1 "schedules/move.tsx:2: the action of /v1/plugins/{name}/actions/{action} is in a variable: pass the action as a string"
rm "$work/web/src/schedules/move.tsx"
file web/src/schedules/pause.tsx 'import { act } from "./schedule";
act("pause");'
check "the new action called" 0 ""

# unreadable <case> <describe()>: the check cannot read the actions of this plugin.
unreadable() {
  local before
  before="$(cat "$work/server/plugins/probe/src/lib.rs")"
  file server/plugins/probe/src/lib.rs "$2"
  check "$1" 2 "cannot read the actions of plugin probe"
  file server/plugins/probe/src/lib.rs "$before"
}
# reads <case> <file>: the check reads the actions of the schedules plugin from describe() alone.
reads() {
  file server/plugins/schedules/src/other.rs "$2"
  check "$1" 0 "but the 3 $list names"
  rm "$work/server/plugins/schedules/src/other.rs"
}
reads "actions in a doc comment" '/// Every one of its actions: create, stop
//! Its actions: all of them'
reads "actions as a field and a parameter" 'struct Asked { actions: Vec<String> }
fn count(actions: &[Action]) -> usize { actions.len() }'
reads "actions in a test" '#[cfg(test)]
mod tests {
    fn describe() -> Description { Description { actions: vec![Action { name: "ghost".to_owned() }] } }
}'
reads "actions in another function" 'fn others() -> Description { Description { actions: vec![action("ghost")] } }'
reads "actions in a comment of describe()" 'fn describe() -> Description {
    /* actions: vec![action("ghost")] */
    // actions: vec![action("ghost")]
    Description { actions: Vec::new() }
}'
reads "actions in the words of describe()" 'fn describe() -> Description {
    Description { summary: "Pauses, as its other actions, do. actions are kept: actions: flag".into(), actions: Vec::new() }
}'
# built <case> <describe()>: the check reads the actions of the probe plugin as built.
built() {
  local before
  before="$(cat "$work/server/plugins/probe/src/lib.rs")"
  file server/plugins/probe/src/lib.rs "$2"
  check "$1" 0 "the web UI reaches every operation and plugin action but"
  file server/plugins/probe/src/lib.rs "$before"
}
built "actions built with Action::new and its methods" 'fn describe() -> Description { Description { actions: vec![
    Action::new("look", "Says, (then) [lists]", Access::Reading, Schema::object())
        .answers(Schema::object().property("a", Schema::text()))
        .changes_nothing(),
    Action::new("tune", "Tunes", Access::SettingAFlag, Schema::object()).on_a_flag(),
] } }'
unreadable "an action built and then more" 'fn describe() -> Description { Description { actions: vec![Action::new("look", "x").answers(a()) + more()] } }'
unreadable "an action built from a name in a variable" 'fn describe() -> Description { Description { actions: vec![Action::new(name, "x")] } }'
unreadable "actions changed after they are built" 'fn describe() -> Description { let mut d = Description { actions: Vec::new() }; d.actions.push(action("look")); d }'
unreadable "actions from a const" 'fn describe() -> Description { Description { actions: ACTIONS.to_vec() } }'
unreadable "actions from a helper" 'fn describe() -> Description { Description { actions: vec![action("look"), change()] } }'
unreadable "actions from an iterator" 'fn describe() -> Description { Description { actions: NAMES.iter().map(|name| action(name)).collect() } }'
unreadable "actions by shorthand" 'fn describe() -> Description { let actions = all(); Description { actions } }'
unreadable "an action with no name of its own" 'fn describe() -> Description { Description { actions: vec![Action { needs: Access::Reading, inputs: vec![Input { name: "flag" }] }] } }'

file "$list" 'action schedules/schedule-template-create:
operation getOpenApi: the document itself
plugin probe: only the tests install it'
check "an entry with no reason" 1 "$list:1: action schedules/schedule-template-create gives no reason"
file "$list" 'action schedules/schedule-template-create
operation getOpenApi: the document itself
plugin probe: only the tests install it'
check "an entry with no colon" 1 "$list:1: action schedules/schedule-template-create gives no reason"
file "$list" 'action schedules/create: not yet
action schedules/schedule-template-create: not yet
operation getOpenApi: the document itself
plugin probe: only the tests install it'
check "an entry for an action the web UI calls" 1 "$list:1: the web UI calls action schedules/create: take it off the list"
file "$list" 'action schedules/schedule-template-create: not yet
operation getOpenApi: the document itself
operation listFlags: not yet
plugin probe: only the tests install it'
check "an entry for an operation the web UI calls" 1 "$list:3: the web UI calls operation listFlags: take it off the list"
file "$list" 'action schedules/schedule-template-create: not yet
action schedules/schedule-template-old: gone
operation getOpenApi: the document itself
plugin probe: only the tests install it'
check "an entry for nothing" 1 "$list:2: there is no action schedules/schedule-template-old"
file "$list" 'action schedules/schedule-template-create: not yet
operation getOpenApi: the document itself
plugin gone: only the tests install it'
check "a plugin that is not there" 1 "$list:3: there is no plugin gone under server/plugins/"
file web/src/probe.ts 'operator(project).POST("/v1/plugins/{name}/actions/{action}", { params: { path: { name: "probe", action: "look" } } });'
file "$list" 'action schedules/schedule-template-create: not yet
operation getOpenApi: the document itself
plugin probe: only the tests install it'
check "a plugin whose every action the web UI calls" 1 "$list:3: the web UI calls every action of probe"
rm "$work/web/src/probe.ts"
file "$list" 'operation getOpenApi: the document itself
action schedules/schedule-template-create: not yet
plugin probe: only the tests install it'
check "a list out of order" 1 "$list:2: \"action schedules/schedule-template-create\" comes before \"operation getOpenApi\""
file "$list" 'what is this
action schedules/schedule-template-create: not yet
operation getOpenApi: the document itself
plugin probe: only the tests install it'
check "a line that is no entry" 1 "$list:1: \"what is this\" is not"
api 'GET /v1/flags listFlags' 'POST /v1/plugins/{name}/actions/{action} actPlugin' 'GET /v1/openapi.json getOpenApi' \
  'GET /v1/plugin-actions listPluginActions'
file web/src/actions/list.ts 'export const listed = () => operator(project).GET("/v1/plugin-actions", {});'
file "$list" 'action schedules/schedule-template-create: not yet
operation getOpenApi: the document itself
plugin probe: only the tests install it'
check "a list of actions with nothing to run them reaches none" 0 "but the 3 $list names"
file web/src/actions/run.ts 'export const listed = () => operator(project).GET("/v1/plugin-actions", {});
export const run = (action: Listed) =>
  operator(project).POST("/v1/plugins/{name}/actions/{action}", { params: { path: { name: action.plugin, action: action.name } } });'
check "a generic form reaches every action" 1 "$list:3: the web UI calls every action of probe"
file "$list" 'operation getOpenApi: the document itself'
check "a generic form, and the list without its actions" 0 "but the 1 $list names"
rm "$work/web/src/actions/list.ts"
file web/src/actions/run.ts 'export const run = (action: Listed) =>
  operator(project).POST("/v1/plugins/{name}/actions/{action}", { params: { path: { name: action.plugin, action: action.name } } });'
check "a generic form with no list of actions" 1 "actions/run.ts:2: the plugin and the action of /v1/plugins/{name}/actions/{action} are in variables"
file web/src/actions/list.ts 'export const listed = () => operator(project).GET("/v1/plugin-actions", {});'
check "a generic form with the list of actions in another file" 1 "actions/run.ts:2: the plugin and the action of /v1/plugins/{name}/actions/{action} are in variables, and this file does not call GET /v1/plugin-actions to take them from: pass the action as a string"
file web/src/actions/named.ts 'export const listed = () => operator(project).GET("/v1/plugin-actions", {});
export const run = (action: Listed) =>
  operator(project).POST("/v1/plugins/{name}/actions/{action}", { params: { path: { name: action.plugin, action: action.name } } }, "probe");'
check "a generic form in a file that names a plugin" 1 "actions/named.ts:3: the plugin and the action"
rm "$work/web/src/actions/named.ts"
check "a form for one plugin is not generic" 1 "the web UI does not call action schedules/schedule-template-create"
rm -r "$work/web/src/actions"

rm "$work/$list"
check "no list" 2 "cannot read $list"

if [ "$failures" -ne 0 ]; then
  echo "test-check-ui-reach: $failures case(s) failed" >&2
  exit 1
fi
echo "check-ui-reach: every case passes"
