#!/usr/bin/env bash
# Tests scripts/check-verbs.py: in a repository with a web application and documents, it passes
# when every label and command is on the verbs of design/ui.md, "One set of verbs", and fails
# naming the file, the line and the word on a label that starts with New, Change, Update or
# Start, in each place a label is read (label=, offer=, aria-label=, title=, an expression in
# them, an object's label: and a button's own text), on Remove of a thing with a page of its
# own and Delete of what a list holds, on a button a document names that way, and on a command
# iof no longer has. A noun such as "Change log", a bare Remove, a value it cannot read, a test,
# a decision, a form field's label, a thing followed by another noun, Java's `iof = new` and the
# documents of the BLE example app, which has buttons of its own, pass, but a control that
# says both Remove and Delete fails.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
here="$PWD"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failures=0

# file <path> <content>
file() { mkdir -p "$(dirname "$work/$1")"; printf '%s\n' "$2" >"$work/$1"; }
# check <case> <want exit code> <text the output must contain>
check() {
  local out code=0
  out="$(python3 "$here/scripts/check-verbs.py" "$work" 2>&1)" || code=$?
  if [ "$code" != "$2" ] || [[ "$out" != *"$3"* ]]; then
    printf 'FAIL %s: exit %s (want %s, with "%s"), output:\n%s\n' "$1" "$code" "$2" "$3" "$out"
    failures=$((failures + 1))
  fi
}
# fails <case> <path> <content> <text the output must contain>: the tree with this file fails.
fails() {
  file "$2" "$3"
  check "$1" 1 "$4"
  rm "$work/$2"
}

file web/src/flags/FlagsPage.tsx 'export function Page() {
  return (
    <div>
      <ChangeButton offer="Create flag" onClick={() => go()}>Create</ChangeButton>
      <ChangeButton offer="Edit rollout of" of={name} aria-label={`Edit ${name}`}>Edit</ChangeButton>
      <ChangeButton offer={frozen ? "Unfreeze" : "Freeze"}>Freeze</ChangeButton>
      <Confirm title={`Remove ${owner}`} label="Remove" />
      <button aria-label="Remove group setting 1" title="Remove" />
      <ChangeButton offer="Remove a group'"'"'s devices">Remove devices</ChangeButton>
      <ChangeButton offer="Remove flag owner">Remove</ChangeButton>
      <ChangeButton offer="Remove device fields">Remove</ChangeButton>
      <Labelled label="New name"><input /></Labelled>
      <PageHeader title="Change log" />
      <Button onClick={() => (a > b ? x : y)}>Save</Button>
      <p>New flags can then be created without a template.</p>
    </div>
  );
}'
file web/src/flags/FlagsPage.test.tsx 'it("was", () => screen.getByRole("button", { name: "New preset" }));'
file docs/guide.md 'Press **Create**, then the Edit button. Run `iof flag create dark-mode`.
**New entry point:** a heading in bold is not a button.'
file design/ui/decisions/2026-12-01-old.md 'Press **New preset** to make one.'
file connectors/ble-android/README.md 'Press **Start** in the app.'
file connectors/lwm2m-leshan/README.md 'Make one with `IofClient iof = new IofClient(url)`.'
check 'labels and commands on the verbs' 0 'every label and command is on the verbs'

fails 'an offer that starts with Change' web/src/flags/rollout.tsx \
  '<ChangeButton plain offer="Change rollout of" of={name} />' \
  'web/src/flags/rollout.tsx:1: "Change rollout of" starts with "Change"'
fails 'a button that starts with New' web/src/schedules/PresetsPage.tsx \
  'const page = (
  <ChangeButton offer="Create preset">
    New preset
  </ChangeButton>
);' \
  'web/src/schedules/PresetsPage.tsx:2: "New preset" starts with "New"'
fails 'a label that starts with Update' web/src/plugins/dialogs.tsx \
  '<Confirm label="Update" />' 'web/src/plugins/dialogs.tsx:1: "Update" starts with "Update"'
fails 'an aria-label in a template that starts with Change' web/src/components/row-menu.tsx \
  '<Trigger aria-label={`Change ${of}`} />' 'web/src/components/row-menu.tsx:1: "Change" starts with "Change"'
fails 'a title in an expression that starts with Start' web/src/schedules/dialogs.tsx \
  '<Dialog title={paused ? "Resume" : "Start schedule"} />' '"Start schedule" starts with "Start"'
fails 'an object label that starts with New' web/src/groups/GroupPage.tsx \
  'const changes = [{ label: "New group", onSelect }];' 'web/src/groups/GroupPage.tsx:1: "New group" starts with "New"'
fails 'a menu item that starts with Change' web/src/teams/TeamPage.tsx \
  '<DropdownMenuItem onSelect={() => go()}>Change members</DropdownMenuItem>' '"Change members" starts with "Change"'
fails 'Remove of a thing with a page' web/src/webhooks/dialogs.tsx \
  '<Confirm title="Remove the webhook" label="Remove" />' '"Remove the webhook" starts with "Remove" of webhook'
fails 'Remove of a schedule template' web/src/schedules/ScheduleTemplatesPage.tsx \
  '<ChangeButton offer="Remove schedule template" />' '"Remove" of schedule template'
fails 'Delete of what a list holds' web/src/flags/owners.tsx \
  '<ChangeButton offer="Delete owner" />' '"Delete owner" starts with "Delete" of owner'
fails 'a dialog titled Delete whose button says Remove' web/src/webhooks/dialogs.tsx \
  '<ChangeDialog
  title="Delete the webhook"
  label="Remove"
/>' 'web/src/webhooks/dialogs.tsx:1: one control says both Remove and Delete'
fails 'a button that offers Delete and says Remove' web/src/devices/DevicePage.tsx \
  '<ChangeButton offer="Delete" onClick={() => go("remove")}>
  Remove
</ChangeButton>' 'web/src/devices/DevicePage.tsx:1: one control says both Remove and Delete'
fails 'a document that presses a button that starts with New' docs/presets.md \
  'Press **New preset** to make one.' 'docs/presets.md:1: the button "New preset" starts with "New"'
fails 'a document that names a button that starts with Update' docs/plugins.md \
  'The web UI has an Update button on the plugin'"'"'s page.' 'docs/plugins.md:1: the button "Update" starts with "Update"'
fails 'a document with a command iof no longer has' docs/flags.md \
  'Run `iof flag new dark-mode` to make one.' 'docs/flags.md:1: `iof flag new` is a command iof no longer has'
fails 'a block of commands with one iof no longer has' docs/plugins.md \
  '```sh
iof plugin install watch.wasm
iof --project lab template remove radio --yes
```' 'docs/plugins.md:3: `iof template remove` is a command iof no longer has'
fails 'Delete of what a list holds, many of them' web/src/schedules/dialogs.tsx \
  '<ChangeButton offer="Delete steps" />' '"Delete steps" starts with "Delete" of step'
fails 'Delete of owners' web/src/flags/owners.tsx \
  '<Confirm title="Delete owners" />' '"Delete owners" starts with "Delete" of owner'
fails 'a placeholder that starts with New' web/src/flags/dialogs.tsx \
  '<input placeholder="New flag name" />' '"New flag name" starts with "New"'
fails 'a dialog title that starts with Change' web/src/teams/dialogs.tsx \
  '<DialogTitle>Change members</DialogTitle>' '"Change members" starts with "Change"'
fails 'a label of a control that is no field' web/src/flags/rules.tsx \
  '<Toggle label="New rule" />' '"New rule" starts with "New"'
fails 'a command with new that no list names' docs/groups.md \
  'Run `iof --project lab widget new w` first.' '`iof widget new` is a command iof no longer has'
fails 'a command with update that no list names' docs/hooks.md \
  'Run `iof decision-hook update 1`.' '`iof decision-hook update` is a command iof no longer has'
fails 'a sample that names a button of the web UI' samples/linux/serial/README.md \
  'In the web UI, press **New flag**.' 'samples/linux/serial/README.md:1: the button "New flag" starts with "New"'
fails 'a design that names Remove of a group as a button' design/groups.md \
  'Choose **Remove the group** in its menu.' '"Remove" of group'

if [ "$failures" -gt 0 ]; then
  echo "test-check-verbs: $failures case(s) failed" >&2
  exit 1
fi
echo "check-verbs: every case passes"
