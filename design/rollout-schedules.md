# Rollout schedules: a percentage rollout that moves itself through steps

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all what pauses a schedule and what a resume does |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | [`rollout-schedules`](../server/plugins/rollout-schedules), [`api/plugins.rs`](../server/iof-server/src/api/plugins.rs), [`web/src/schedules`](../web/src/schedules) |
| Related | [Schedule templates decision](rollout-schedules/decisions/2026-12-17-presets.md); [schedule templates in the web UI decision](rollout-schedules/decisions/2026-12-17-presets-in-the-web-ui.md); [create, schedule template and edit decision](rollout-schedules/decisions/2026-12-18-schedule-template-create-edit.md); [a flag's rollout decision](rollout-schedules/decisions/2026-12-18-a-flags-rollout.md); [edit a schedule decision](rollout-schedules/decisions/2026-12-21-edit-a-schedule.md); [Plugins design](plugins.md); [percentage rollout design](percentage.md); [decision hooks design](decision-hooks.md); [webhooks design](webhooks.md); [access levels design](roles.md); [web UI design](ui.md); [plugin guide](../docs/plugins.md) |

Approved by Noah Grant's decisions of 2026-12-08. Schedule templates are [proposed](rollout-schedules/decisions/2026-12-17-presets.md) on 2026-12-17, and `schedule-template-for` and the schedule templates page [on the same day](rollout-schedules/decisions/2026-12-17-presets-in-the-web-ui.md), under another name. The words create, schedule template and edit are [proposed](rollout-schedules/decisions/2026-12-18-schedule-template-create-edit.md) on 2026-12-18. Editing a schedule is [proposed](rollout-schedules/decisions/2026-12-21-edit-a-schedule.md) on 2026-12-21.

## Summary

Rollout schedules are a first-party [plugin](plugins.md) that ships with `iof-server` and is off until a system admin turns it on. An operator gives a flag's [percentage rollout](percentage.md) a schedule: ordered steps, each a percentage and a wait. The plugin sets the first step now. It sets each next one once the step's wait is over and an operator-set share of the step's devices have confirmed the flag. It pauses when more devices than an operator-set limit have reverted the flag, and when anyone else changes the flag. Disabling a flag stops it. Each step is an ordinary percentage change, made with the plugin's level, put to decision hooks and logged under the plugin's name.

## Problem

A percentage can be raised by hand (IOF-57), which asks an operator to come back at the right time and read each device's state. The requirements ask for the raising to follow a schedule (IOF-210), held back by what devices report (IOF-211, IOF-212) and by the operator (IOF-213), and for nothing a schedule does to outlast a change of mind (IOF-214, IOF-235). It also asks that this be a plugin (IOF-197, IOF-209), so the schedule is the first thing the plugin interface is proven on.

## Requirements

### Goals

- IOF-209, IOF-208: a plugin shipped with the server, off until turned on; with it off nothing about schedules appears or runs.
- IOF-210: a schedule of ordered steps, each a percentage and a wait, for all devices or one group.
- IOF-211: a step moves on only after its wait and only once an operator-set share of its devices have confirmed.
- IOF-212: an optional operator-set revert limit, with no default; a schedule with none never pauses itself on reverts.
- IOF-410: editing a running or paused schedule from its current step on, which sets nothing.
- IOF-213, IOF-214, IOF-235: pause, resume and stop; disabling a flag stops a schedule; any change the schedule did not make pauses it.
- IOF-215: each step is an ordinary change, logged under the plugin and put to decision hooks (IOF-205, IOF-221).
- IOF-236: managing a schedule needs what setting its flag needs, with the same limits.
- IOF-216: steps and pauses reach webhooks as plugin events.
- IOF-387: named schedule templates of steps, share and revert limit, which a new schedule copies, managed by whoever may set any flag for all devices.
- IOF-388, IOF-403: a flag's rollout, the plugin's attachment, names the schedule template of a create that gives neither.
- IOF-404: the flag templates that choose each schedule template, as the plugin answers it.
- IOF-59, IOF-230: in the API, `iof` and the web UI.

### Non-goals

- **Health gates** on any other signal than a device's own revert (IOF-58). The revert limit is a narrow rule of this plugin.
- **Steps at a time of day.** A step waits a time after the one before it.
- **Values other than a percentage**, and a schedule for one device: a percentage is for all devices or a group (percentage design).
- **A schedule that undoes a rollback.** Nothing it does is a rollback.

## Constraints

- The plugin uses only what a plugin may: its grant, events, its own storage and timers. What it needs and the interface did not offer is the [actions](plugins.md#actions) feature, which any plugin can use.
- No default where a wrong one is unsafe: the share that must confirm has none, and neither has the revert limit.
- The server runs one call of a plugin at a time (plugins design), so a call reads what no other is writing.

## Design

### The plugin

The source is `server/plugins/rollout-schedules`, in the workspace of the plugins that build for WebAssembly, and CI builds it with the others. A release ships the component beside the server: as a release asset, `iof-plugin-rollout-schedules-<version>.wasm` with its checksum, that a system admin downloads and installs. It is installed under the name `rollout-schedules`, which `iof` and the web UI look for, and a system admin installs it, grants it and turns it on like any plugin.

Its grant needs: the projects it works in; a level that may set every flag of the project and read devices, `project_admin`, since a member sets only the flags it owns; storage; the clock; and the events `flag.setting_set`, `flag.limits_set`, `flag.disabled`, `flag.enabled`, `flag.deleted`, `flag.state_set` and `flag.frozen`. The level is the plugin's own: it limits what a step can do, as a key's level does. The caller's access is checked apart (below).

A new or upgraded install runs no schedule, since it has no plugin on (IOF-208).

### A schedule

| Part | Meaning |
|---|---|
| Flag, and group | What the percentage is for: the flag at all devices, or at one group. A flag can have one schedule for all devices and one for each group |
| Steps | In order. Each is a `percent` from 0 to 100 and `wait_seconds` |
| `confirmed_percent` | The share, from 0 to 100, of a step's devices that must have confirmed the flag. Asked for; it has no default |
| `revert_limit` | Optional. The schedule pauses when more devices than this have reverted the flag. None means it never pauses on reverts |
| State | `running`, `paused`, `stopped` or `done`, with the reason for the last three |

A schedule also holds the name of the [schedule template](#schedule-templates) its plan last came from: the one it was created from or an [edit](#editing-a-schedule) copied, and none after an edit by hand. One schedule is live for a target at a time. A stopped or finished one is replaced by creating another. Each is kept as one key in its project's keys of the plugin's storage, named by its flag and group and not by the project, so it survives a restart of the server and goes with the project when it is renamed (IOF-386).

### What the step's devices are

For all devices, every device of the project; for a group, its members. Of them, the devices that count are those the flag resolves to on by a group or all-devices setting, and those that reverted it. A device that is on by its own setting, unsupported, or outside the flag's limits does not count: the rollout did not put it there. A device has confirmed the flag when it last reported it confirmed.

The share is `confirmed × 100 ≥ confirmed_percent × counted`. A reverted device counts and has not confirmed, so reverts hold a schedule back even where it has no limit. A step with no counted device is met.

### Looking at a schedule

A timer wakes the plugin, and a running schedule is looked at in this order. The first that applies decides.

1. The flag is gone, [closed](lifecycle.md#a-closed-flag) or disabled: **stop**.
2. The flag is frozen, or its settings or limits are not as the schedule left them: **pause**.
3. More devices have reverted the flag than the limit: **pause**.
4. The step's wait is not over: wait.
5. The share has not confirmed: wait, and say how many have.
6. It is the last step: **done**.
7. Otherwise set the next step, as below.

The timer is set for the end of the wait, and no later than a short fixed interval from now, so a revert is seen soon after it is reported. After a wait that is over it is the same interval. A schedule that is waiting says why in its status and in the answer to `list` (IOF-210).

### Taking a step

A step is `PUT /v1/flags/{flag}/settings/all` or `.../groups/{group}` with `value` set to the percentage, called through `host.call` with the plugin's level. It is therefore an ordinary change: the level is checked, the project's decision hooks are asked, and the change log records `set_setting` by the plugin with `by_kind` `plugin` (IOF-204, IOF-215). A step that raises the percentage is a change a hook may deny (IOF-221); one that lowers it is not sent to a hook (IOF-224).

A refusal of the first step, at the create, refuses the create and leaves no schedule. A refusal of a later step pauses the schedule, with the API's sentence, the hook's reason included, as the reason. It retries only if an operator resumes it.

### A change the schedule did not make (IOF-235)

A schedule pauses on any change to its flag that it did not make, by whoever made it: a person, any key, another plugin or the MCP server. Two things catch it, so neither alone is relied on:

- **Events.** The plugin hears of `flag.setting_set`, `flag.limits_set`, `flag.enabled` and `flag.frozen` for its flag and pauses. It is not sent the events it caused (plugins design), so what it hears is someone else's. `flag.disabled`, `flag.deleted` and a `flag.state_set` that closes it stop it.
- **A fingerprint** of the flag's settings, limits and whether it is disabled, which the plugin stores each time it leaves the flag as it should be, and compares at each look. It catches a change made while the plugin was off or a missed event. It is a change detector and defends against no one. When one schedule is created or steps, every other running schedule of the flag that was in step with the flag before it takes the new fingerprint, so two schedules on one flag never take each other's steps for someone else's; one already out of step stays so and pauses.

A pause holds the percentage, not the set of devices: a device that newly falls within it or joins the group still gets the flag. To give it to no other device, an operator [freezes](freezing.md) it, which pauses the schedule. While a flag is frozen, `create` and `resume` are refused (IOF-272), and unfreezing it resumes nothing. A flag frozen and unfrozen again while the plugin was off is not noticed: the flag is then as the schedule left it.

Only an explicit resume continues a paused schedule. A resume sets nothing: it takes the flag as it is now, so a rollback stays rolled back, and it waits the step's time again from that moment. A schedule never undoes a rollback, because it never writes anything but its own next step.

A resume while reverts are still past the limit pauses again at the next look. Retry the reverted devices (`iof flag retry`) first, or stop the schedule.

### Schedule templates

A schedule template is a name, steps, `confirmed_percent` and an optional `revert_limit`, kept as one key of its project's keys in the plugin's storage, beside the schedules, under `schedule-template:` and its name. It is never called a template alone, so that it is not taken for a [flag template](templates.md). A name is ASCII letters, digits, `-` and `_`, and the steps and share are checked as a create's are. `schedule-template-create` creates one and is refused for a name already there, `schedule-template-edit` replaces one that is there, `schedule-template-delete` removes one, and `schedule-template-list` lists the project's (IOF-387), each with `chosen_in`, the names of the flag templates whose rollout names it, which the plugin reads with `GET /v1/flag-templates` and its own attachment, and, where a rollout names a schedule template deleted since, `missing`, each such name with the flag templates whose rollout names it, left out where there is none. That is how the [Standards page](ui.md#standards) shows which flag templates choose each schedule template, and the schedule template of each flag template, without reading the attachment (IOF-404). The `schedule_template` of `create` and the `name` of `schedule-template-edit` and `schedule-template-delete` take their choices from `schedule-template-list` ([plugins design](plugins.md#actions)), so `iof plugin act` and the MCP server offer the project's schedule templates; `schedule-template-create`'s `name` is a new one, and free. The plugin still refuses a name it does not hold, since the server does not check it.

`create` takes one of three things beside `flag` and `group`:

- **Its own steps**, with `confirmed_percent` and optionally `revert_limit`.
- **`schedule_template`**, a schedule template's name, and none of the above: a create that names a schedule template and gives any of them is refused, so a schedule template is all or nothing.
- **Neither.** The schedule template is the one the flag's **rollout** names: the plugin's [attachment](plugins.md#attachments) `rollout`, titled Rollout, whose `schedule_template` takes its choices from `schedule-template-list`. With no rollout, or one whose schedule template has been removed since, the create is refused and says which. The plugin checks a rollout when it is saved and refuses one that names no schedule template of the project, so a misspelt name is found then. A [flag template](templates.md) with a rollout gives a copy to each new flag (IOF-388, IOF-403, [decision](rollout-schedules/decisions/2026-12-18-a-flags-rollout.md)).

The schedule copies the schedule template's steps, share and limit when it is created, so editing or removing the schedule template later changes no schedule (IOF-387).

`schedule-template-for` takes `flag` and answers with the schedule template a create of it with neither would use: `schedule_template`, the schedule template or null, and `reason`, why there is none or null. It changes nothing, and `create` finds the schedule template in the same code, so the two never disagree (IOF-388). It is how the web UI learns the flag's schedule template without reading the plugin's settings.

What makes every flag reach all devices on a schedule is policy: a decision hook that refuses each setting for all devices whose `by_kind` is not `plugin` with `by` the plugin's name. The [decision hooks guide](../docs/decision-hooks.md#4-example-every-flag-reaches-all-devices-through-a-rollout-schedule) has it, tested against a server.

### Editing a schedule

`edit` changes the plan of a running or paused schedule from its current step on (IOF-410). It takes `flag`, optionally `group`, `step`, the step the schedule was at when the edit was made, counting from 1 as `list` shows it, and either `steps`, `confirmed_percent` and optionally `revert_limit`, as `create` takes them, or `schedule_template` alone. `steps` is every step, those taken and the current one included, so a client sends back what `list` answered, changed.

- **What it changes:** the steps not yet taken, the current step's wait, the share that must confirm and the revert limit, which an edit by hand without `revert_limit` removes. The steps taken and the current step's percent stay, so an edit sets nothing, and the schedule keeps its state: a running one runs and a paused one stays paused. A later step may set less than the current one, as at create.
- **The wait:** the current step's wait counts from when the step was applied or the schedule resumed, as before, so the time already waited counts toward a new wait. A wait shortened below it lets the step move on at the next look, which the timer, armed again after the edit, sets for no later than the short fixed interval.
- **A schedule template:** an edit that names one copies its share and revert limit, and its steps whose percent is above the current step's, which replace the later steps. The current step keeps its wait. A schedule template with no step above the current percent gives nothing to take and is refused.
- **The schedule template's name:** an edit that copies a schedule template sets its name on the schedule, and an edit by hand clears it.

An edit is refused, with the schedule as it was, for a schedule that is stopped or done or not there; for a `step` that is not the step the schedule is at, saying which it is at, so the person sees the new state before editing again; for steps that change a step taken or the current step's percent, or that leave out the current step; for steps and a share a create would refuse; and for a schedule template that is not there or has no step above the current percent, or one given with steps, share or limit.

### Disabling a flag (IOF-214)

Disabling a flag stops the schedule for good: no step runs after it, and enabling it does not create it again. A flag disabled while the plugin was off is found at its next look, since a disabled flag stops a schedule.

### Operators' access (IOF-236)

Creating, editing, pausing, resuming and stopping are actions of the plugin, called through the [action route](plugins.md#actions). The server holds the caller to the access the action declares before the plugin sees the request: setting a flag, at the group the request names or at all devices, as `PUT /v1/flags/{flag}/settings/...` needs it (`flags.set`, or `flags.set-all`), and for a member the flag among those it owns (IOF-184, IOF-173). `list`, `schedule-template-list` and `schedule-template-for` need `devices.read`. `schedule-template-create`, `schedule-template-edit` and `schedule-template-delete` name no flag, so the route holds them to setting any flag for all devices: a project admin ([plugins design](plugins.md#actions)). A schedule template decides how every flag scheduled from it reaches devices, so it is worth that permission (IOF-387). A connector's key has no level and is refused. The plugin's own level then limits the step it makes, apart from the caller's.

The change log records each of the five with `plugin_action`, the operator's name and the flag and group, beside the plugin's own `set_setting`, and each create, edit and removal of a schedule template with `plugin_action` and no flag or group.

### Events

The plugin tells `plugin.rollout-schedules.created`, `.edited`, `.step`, `.paused`, `.resumed`, `.stopped` and `.done`, each with the flag, group, step, steps, percent, reason and who. `.edited` also has `old` and `new`, each the plan's `steps`, `confirmed_percent`, `revert_limit` and `schedule_template`. Webhooks that chose `plugin` receive them (IOF-216).

### Settings and status

It takes no settings. Its status has a line of counts and a line for each schedule, in the plugin's page of `iof plugin show` and the web UI, with its step and why it waits or stopped (IOF-207).

### Operator API, `iof` and the web UI

The API is the actions: `POST /v1/plugins/rollout-schedules/actions/{create,edit,pause,resume,stop,list,schedule-template-create,schedule-template-edit,schedule-template-delete,schedule-template-list,schedule-template-for}`, in the project the `IoF-Project` header names. `create` takes `flag`, optionally `group`, and `steps`, `confirmed_percent` and optionally `revert_limit`, or `schedule_template`, or neither ([schedule templates](#schedule-templates)); `edit` takes what [editing a schedule](#editing-a-schedule) says; `pause`, `resume` and `stop` take `flag` and optionally `group`. `schedule-template-create` and `schedule-template-edit` take `name`, `steps`, `confirmed_percent` and optionally `revert_limit`, and `schedule-template-delete` takes `name`. `schedule-template-for` takes `flag`. Each action describes what it takes and answers as the [plugins design](plugins.md#actions) says: `create`, `edit`, `pause`, `resume`, `stop` and `schedule-template-for` are offered on a flag's page, the others on the plugin's, and `list`, `schedule-template-list` and `schedule-template-for` say they change nothing. So `iof plugin act` and the MCP server offer every one, the schedule template actions included, with no code for this plugin. The web UI gives the plugin no generic forms: its schedules pages, and a flag's reach bar and Schedules section ([web UI design](ui.md#a-flags-page)), offer what the actions do; `iof schedule` stays.

`iof schedule` has `list`, `create`, `edit`, `pause`, `resume`, `stop` and `template list|create|edit|remove|for`; `create` takes `--step PERCENT:WAIT_SECONDS` once for each step, `--confirmed`, `--revert-limit` and `--group`, and is refused with steps and without `--confirmed`. `create --schedule-template <name>` takes none of the three, and `create` with neither takes the flag's schedule template. `edit <flag> <step>` names the step `list` shows the schedule at and sends the whole plan, keeping from the schedule what it does not give: `--step` gives the steps after the current one, `--wait` the current step's wait, `--no-later-steps` ends the schedule at the current step, and `--confirmed`, `--revert-limit` and `--no-revert-limit` the share and the limit; `edit --schedule-template <name>` takes none of them. `template create` and `template edit` take a name and the same three as a `create`, and `template for <flag>` says which schedule template a bare create of the flag takes, or why none. `template` stands alone only after `schedule`, which names what kind it is.

The web UI has `/schedules`, offered in the navigation only where the plugin is on and granted the project: each schedule with its state, its steps and the one it is at, why it waits, and Pause or Resume as a button and Edit schedule, then Stop schedule, marked as a change that ends something, in the row's menu, with no Resume while the flag is frozen, disabled or closed, which the plugin refuses, and Create for another. A flag's page has a Schedules section below its settings: the flag's own running and paused schedules, listed the same way with the same controls, and Create ([web UI design](ui.md#a-flags-page)). The form to create one, titled Create a schedule, gives each wait in seconds, minutes, hours or days, and fills in neither the share that must confirm nor the revert limit. It says what the flag is set to now where the schedule is created, what the first step sets and, to a person who may read devices, how many it reaches, and warns when that lowers the share. It says how later steps are taken, and that with no revert limit the schedule never pauses itself on reverts. Where the project has schedule templates and the person may read devices, it first asks whether the schedule starts from a schedule template or is custom, as two cards. From a schedule template lists them as cards, each with its steps, share and limit, the flag's own first and marked as the flag's, in place of the boxes for them, and the create names the one chosen; Custom gives the boxes. Choosing a flag asks `schedule-template-for` and picks the schedule template it answers, saying it comes from the flag's rollout, or giving the plugin's reason for none; the person may choose another or Custom. While From a schedule template has none chosen, the form asks for one and previews nothing. The form never reads the flag's rollout itself: only the plugin knows its own attachment, under whatever name it is installed. Create waits for the schedule templates to be read and for the plugin's answer about the flag chosen, and neither card can be chosen by hand until that answer is in, so that it never overwrites a choice made after the flag is chosen. The form asks even where the project had no schedule templates when it opened, and reads them again when the answer names one it hasn't read. Another flag takes back at once the schedule template the last one's rollout picked. An answer that fails is shown, and the person may still create the schedule on a schedule template or steps of their own: the form sends what it shows. It can't be confirmed before the preview of the first step is there, nor for a flag that is closed or disabled. A person who may not set flags is shown the page and no control. Each change is confirmed first, with what it does, as every UI change is. The confirmation of a pause says that devices newly within the percentage or the group still get the flag.

Edit opens Edit the schedule of the flag. It shows the steps taken and the current step's percent, read only, and the current step's wait, the later steps, the share and the revert limit to change, each wait in seconds, minutes, hours or days, and says that the time waited counts toward the wait. Where the project has schedule templates and the person may read devices, it asks, as the form to create one does, whether the later steps come from a schedule template or are custom, starting at Custom, the schedule's own plan. From a schedule template lists them as cards, each with the later steps it would give, its share and its limit; one with no step above the current one says so, and can't be saved. It warns of each later step that sets less than the current one. It sends the step the schedule was at when it opened, and while it is open it reads the schedule again: where the plan or the step changed, it says so and holds Save until the person reloads it.

`/schedules/templates`, Schedule templates, linked from `/schedules` and back, lists the project's schedule templates with each one's steps, share and revert limit, to whoever may read devices. To a project admin, who may set any flag for all devices, it offers Create for a new one, and Edit and Remove for each, each confirmed first with what it does: an edit or removal touches no schedule created from it. Anyone else is shown the list and no control.

### State

Nothing in the database but the plugin's storage and timer, which the plugins design has.

## Alternatives considered

- **Do nothing: raise the percentage by hand.** No code, and an operator keeps watch and remembers.
- **Schedules in the core.** Simpler to reach the database, and then every install carries them. IOF-197 asks for a small core, and a first plugin shows plugin authors the way.
- **Pause only on events.** Smaller, and a change made while the plugin was off, or an event dropped when it was turned off, would be missed. The fingerprint costs one read a look.
- **Count confirmations from events** rather than the device list. Cheaper per look, and wrong after a restart or a missed event. The list is the truth.
- **A resume that sets the step again.** It would undo a rollback that paused the schedule, which IOF-235 forbids.
- **Check the caller in the plugin.** A plugin can't see the caller's level and what it owns; the server can, so the access check is the server's and an action says what it needs.

## Failure modes and risks

| Failure | Effect | Handling |
|---|---|---|
| The plugin can't read the flag or devices | The schedule stays as it is and says so | Looked at again next time |
| A step is refused, by a hook or the plugin's level | The schedule pauses with the reason | An operator resumes, or stops |
| The plugin traps, runs too long or fails | It is stopped and shown failed (plugins design). No step is taken | A system admin turns it on again. Schedules resume from storage, and a change made meanwhile is found |
| The plugin's storage is full | The change that needed it fails | Grant more storage |
| A very large fleet | Each look reads every device | Bounded by the plugin's memory limit, which the operator sets |
| A device on by its own setting | Not counted | Described above |
| The server's clock moves back | A step waits longer | None needed |

## Security

The plugin holds only its grant, and a step is an operation the API would allow its level. An operator can create a schedule only for a flag and target they could set (IOF-236), and the plugin's level is checked again for the step. A schedule can't raise a percentage against a hook's denial or of a disabled flag. Names an operator gives are put in paths percent-encoded. What a plugin returns is shown with control characters removed, and the pages escape it.

## Validation

`server/iof-server/tests/rollout_schedules.rs` runs the plugin against a server whose clock each test sets, with devices reporting as a connector's check-in would:

- A schedule through its steps, with the wait alone and the share alone each moving nothing, and the shares at and below the needed one (IOF-210, IOF-211).
- Pausing at and past the revert limit, and never with no limit (IOF-212).
- Pause, resume and stop, and what each refuses (IOF-213).
- An edit with a simulated clock: a wait kept, one longer and one shortened below the time waited; a paused schedule staying paused; an edit made at a step the schedule has left; a schedule template copied part way through, one with no step above the current one and one not there; each refusal; who may edit; the change log and the `.edited` event (IOF-410).
- A flag disabled, a flag disabled while the plugin was off, and a deleted flag (IOF-214).
- Each kind of change by someone else, by a person, a key and another plugin, with and without events; no step until a resume; a resume that undoes no rollback (IOF-235).
- A restart of the server and a plugin turned off and on mid-schedule.
- A step denied by a decision hook, at the create and later (IOF-215).
- Permissions and limits of each action, and the change log (IOF-236).
- Webhook events, and that with no plugin nothing is there.
- `schedule-template-for` with a flag that has no rollout, a rollout whose schedule template is gone and one that names a schedule template, as a reader, and logged nowhere.
- Schedule templates created, listed, edited and removed; a create from one, from the flag's rollout, from a rollout a flag template gave, with neither and no rollout, and with a schedule template and steps; a rollout naming no schedule template refused when it is saved; the plugin's attachment and no flag field read; a schedule template edited under a running schedule; and who may manage them (IOF-387, IOF-388); the list naming the flag templates whose rollout chooses each (IOF-404).
- The actions offered are `create`, `edit`, `pause`, `resume`, `stop`, `list` and the `schedule-template-*` actions, and the names they replace are no actions of the plugin. The MCP server makes a tool of each, and `tests/mcp.rs` edits, pauses, resumes and lists a schedule through them.

The example hook of the decision hooks guide runs against a server in `tests/ui/test_decision_hook_example.py`.

The `iof` and web UI tests create, edit, pause, resume and stop a schedule, create one from a schedule template, and ask `schedule-template-for`; the web UI's pick the flag's schedule template in the Create form, create, edit and delete schedule templates, and show the schedule templates page to a reader with no control, and the web UI's tests of its routes cover this one. `tests/rollout_schedules.rs` shows the inputs that name a schedule template taking their choices from `schedule-template-list` and a create from a schedule template that is not there still refused, `iof`'s tests list the schedule templates in `create`'s help and refuse another before it is sent, and refuse the commands these replace as unknown. The web UI's test of a flag's page sees its schedules in its Schedules section with their controls, and no generic form for the plugin. The tests of actions in `tests/plugins.rs` cover the general feature. The web UI's test of a flag's rollout gives one to a flag template, sees a save refused for a schedule template deleted meanwhile, sees Create on a flag made from it pick the rollout's schedule template, and edits and detaches the rollout once the flag is closed.

## Rollout and back-out

Install the component, grant it, turn it on. The upgrade has no migration beyond the plugins design's. A server whose plugin interface changed stops the plugin until a version built for it is installed ([plugins design](plugins.md)). If the names a fingerprint is made from changed too, as with interface 0.3.0, each schedule pauses at its next step, until an operator resumes it. With interface 0.4.0 a schedule or schedule template kept before is an install-wide key the plugin no longer reads, so each is created again. A schedule template kept before the words of the [create, schedule template and edit decision](rollout-schedules/decisions/2026-12-18-schedule-template-create-edit.md) is under a key the plugin no longer reads, so each is created again; a schedule kept before then goes on, and shows no schedule template's name. Turning the plugin off stops every schedule where it is; what steps already took stays. Removing it removes its schedules with its storage.

## Open questions

None.

## References

- [IoF requirements](../requirements/iof.md)
- [Plugins design](plugins.md)
- [Percentage rollout design](percentage.md)
