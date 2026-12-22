# Plugins

<!-- group: Extend IoF -->

Build, install and grant a plugin, a [WebAssembly component](https://component-model.bytecodealliance.org/) that adds to what an IoF server does. The server runs it in a sandbox. This guide says what a plugin may do, then builds, installs and grants the example in [`server/plugins/example`](../server/plugins/example). The [plugins design](../design/plugins.md) has the whole behaviour.

## What a plugin may do

Only what a system admin grants it. A new plugin is off and has nothing.

| Grant | The plugin can then |
|---|---|
| Projects | act in them |
| A level: viewer, member or project admin | call the operator API in those projects, as a key with that level would, except that no plugin manages keys, people, teams, webhooks or decision hooks, whatever its level |
| Events | be told of them, as a [webhook](webhooks.md) is |
| Storage, with a size | keep keys and values, in each of its projects and across the install |
| Clock | read the time and set timers |
| Hosts | send HTTP requests to them |
| Decision hook, with `allow` or `deny` | be asked before a change turns a flag on, as a [decision hook](decision-hooks.md) is |
| Field source, with `timeout_ms` and `max_concurrent` | be asked at each check-in of its projects for the values of the device fields a plugin sets ([below](#a-field-source)) |

It has no files, environment variables or sockets of the machine. What it changes goes through the same checks and decision hooks as anyone's change, and the change log names it.

The plugin itself says how much memory and how much time a call needs, and you install it with no numbers. You may give others, and set a maximum for the whole install. A plugin that passes a limit, crashes or returns an error is **stopped and shown as failed**, and says which limit and by how much. Check-ins go on. It stays stopped until you turn it on again, or change its grant, limits or settings. While a plugin that is a decision hook has failed, the `allow` or `deny` you chose applies to every change it would have been asked about.

The server makes a new instance for each call, so a plugin keeps nothing in memory from one call to the next.

Keep what is about one project in that project's keys: give the storage functions the project, as `host::storage_set(Some(&event.project), "last", ...)` does below, and never put a project's name in a key. A project's keys go with it when a system admin renames it, and the plugin carries on under the new name with nothing to do. A key with no project, `None`, is the plugin's across the install. The storage size counts the install-wide keys and those of the projects the plugin is granted now. A project's keys are kept when its grant is taken away, without counting, and are there again if the project is granted again. They count again then, so granting a project again can put a plugin over its size: every `storage-set` is refused until it deletes keys or a system admin raises `storage_bytes`.

## 1. Build

You need Rust with the `wasm32-wasip2` target.

```sh
rustup target add wasm32-wasip2
cd server/plugins
cargo build --release --target wasm32-wasip2 --locked
```

The component is `target/wasm32-wasip2/release/iof_plugin_example.wasm`.

## 2. Install

You need a system admin key or sign-in.

```sh
iof plugin install target/wasm32-wasip2/release/iof_plugin_example.wasm
```

The plugin declares its name, so it is installed as `example` here, and the memory a call holds and the time a call runs, and the server holds it to them. The answer shows them under `declared`, and the plugin's page in the web UI shows them as what it asks for. A component that declares no name or no needs is refused, with how to declare.

To install it under another name, such as a second copy with other grants or settings, give `--as watch`. A name already installed is refused, with the plugin there and this suggestion.

To hold a plugin to other limits, give `--memory` in bytes or `--call-timeout` in milliseconds. `iof plugin limit watch --memory 33554432` changes them later, and a limit it leaves out goes back to what the plugin declares.

### A maximum for every plugin

IoF sets no maximum. To set one, add a table to the server's configuration file:

```toml
[plugin_maximum]
memory_bytes = 134217728
call_timeout_ms = 2000
```

Either key may be left out. A plugin whose declared need, or whose limit you give, is over a maximum is refused when you install it or change its limits, and the answer names the limit and both values. A plugin installed before you lowered the maximum keeps its limits until you change them. The install's change log records a change of the maximum. On PostgreSQL, you change the maximum with `iof-server apply-plugin-settings`, as [Run several copies](install.md#run-several-copies) says.

The file travels in the request, a third larger than it is on disk, so the server's `max_body_bytes` must be above that. The web UI's Plugins page installs from a file too, under the same limit.

You can install from the server's configuration file instead, which no request limit bounds:

```toml
[[plugins]]
file = "/etc/iof/plugins/watch.wasm"
enabled = true
```

At each start the server installs it under the name the plugin declares, or under `name` when you add one, or takes up a new file or new limits. Add `memory_bytes` or `call_timeout_ms` to hold it to limits other than what it declares; leave them out and it returns to what it declares. Leave `enabled` out to turn it on and off yourself; a new plugin is then off. Removing the entry leaves the plugin installed.

### Install from a URL

The server can download the component itself, over `https`:

```sh
iof plugin install https://example.com/plugins/iof-plugin-watch-1.2.0.wasm
```

The web UI's Plugins page has a URL field for the same. The publisher puts two files beside the component, at its URL plus `.sha256` (as `sha256sum` writes it) and plus `.minisig` (its signature). The server installs it only if the checksum matches and a [publisher you trust](#publishers) signed it, and a refusal says which failed: unreachable, missing checksum, checksum mismatch, missing signature, untrusted key or bad signature. `--sha256` holds it to one component. A component or file larger than `max_body_bytes` is refused, and the download is bounded by the request timeout.

In the configuration file, give `source` in place of `file`, and `sha256` if you want to pin it:

```toml
[[plugins]]
source = "https://example.com/plugins/iof-plugin-watch-1.2.0.wasm"
```

The server downloads an entry's component when it first applies it and when you change the entry, and not at other starts. What a URL serves may change without the server noticing: change the entry's `source` or `sha256` to take it up. With no `name` in the entry, a component that declares another name is installed as a new plugin, with no grant, and the old one stays. An entry that can't be applied stops the server from starting, an unreachable source included.

### Install from a repository's release

A plugin published as release assets of a GitHub repository is installed by naming the release:

```sh
iof plugin install github:acme/watch@1.2.0
```

The release is the one tagged `v1.2.0` or `1.2.0`, and it holds `iof-plugin-<name>-1.2.0.wasm` with a `.sha256` and a `.minisig` beside it under the same name, as IoF's own releases do. The checks are those of a URL install, the signature has to state the release's version, and a release that lacks any of the three files is refused. When a release holds more than one plugin, name one: `github:acme/watch/<name>@1.2.0`. Drafts and pre-releases are not seen. The server asks GitHub with no credentials, so the repository must be public. The same source goes in a `[[plugins]]` entry and in the web UI's URL field.

To move to the newest release:

```sh
iof plugin upgrade watch
```

The web UI has an Upgrade button on the plugin's page. The newest release is the one with the highest version. It passes every check of an install, declares the same name, has a higher version and is signed by the same publisher. A publisher that changed its key is followed only when you trust the new one and name it with `--publisher <fingerprint>`. The plugin's grant, whether it is on, its storage, the settings the new version still describes and the limits you gave are kept. A refused upgrade changes nothing, and nothing is upgraded unless you ask. A configuration entry that names the older release leaves the upgrade in place until you change the entry.

### Publishers

A publisher is a [minisign](https://jedisct1.github.io/minisign/) key. A new install trusts IoF's own key, once a release carries it, and no other. To trust another, run this with the second line of the publisher's `minisign.pub`:

```sh
iof publisher add acme RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3
```

It prints the key's fingerprint and changes nothing. Check the fingerprint with the publisher, then run it again with `--fingerprint`. In the configuration file:

```toml
[[publishers]]
name = "acme"
key = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3"
fingerprint = "…"
```

`iof publisher remove acme --yes` stops trusting it. Its plugins stay installed, and on or off as they were; the answer names them, and they show as signed by a key that is no longer trusted. The removal outlasts the configuration file: an entry with that key is skipped until you add the key again with `iof` or the web UI.

### Signing a plugin

A publisher signs a component with minisign, naming the plugin as it declares itself and its version in the trusted comment:

```sh
sha256sum iof-plugin-watch-1.2.0.wasm > iof-plugin-watch-1.2.0.wasm.sha256
minisign -S -s publisher.key -m iof-plugin-watch-1.2.0.wasm \
  -x iof-plugin-watch-1.2.0.wasm.minisig -t "iof-plugin name:watch version:1.2.0"
```

A file you install yourself may be unsigned, and shows as unsigned. Give `--signature <file>` (a second field in the web UI, `signature` in a `[[plugins]]` entry) to have it checked; one given is never ignored. To refuse unsigned files too, set `require_plugin_signatures = true` at the top of the configuration file. It stops nothing already installed. On PostgreSQL, you change it with `iof-server apply-plugin-settings`, as [Run several copies](install.md#run-several-copies) says.

## 3. Grant, set and turn on

```sh
iof plugin grant watch --in-project default --level project-admin \
  --event flag.disabled --event flag.setting_set --storage-bytes 65536
iof plugin set watch group=beta
iof plugin enable watch
iof plugin show watch
```

`grant` replaces the whole grant, so name everything the plugin is to have. `set` replaces its settings; `show` lists the ones it takes, with its status and, if it failed, why.

This one counts the events it receives, and when a flag is disabled asks each device of the group `beta` for a full report. To use it as a decision hook that refuses every change while you say so, add `--hook deny` to the grant and set `freeze=true`. A hook's time limit must be under the server's `request_timeout_seconds`.

`iof plugin disable watch` stops it, and `iof plugin delete watch --yes` removes it with its storage. The change log of the install, `iof install-log show`, records each of these.

## Rollout schedules

IoF ships two plugins: `rollout-schedules`, here, and `lookup`, which asks a service of yours about each device at its check-in, as its [guide](lookup.md) says. The rollout schedules plugin gives a flag's [percentage rollout](../design/percentage.md) ordered steps, each a percentage and a wait. It sets the first step when you start the schedule. It sets each next step once the step's wait is over and the share of its devices you named have confirmed the flag. A schedule can also pause when more devices than a limit you set have reverted the flag. The [design](../design/rollout-schedules.md) has the whole behaviour.

It is off until a system admin installs, grants and enables it, under the name `rollout-schedules`; until then nothing about schedules appears in the web UI, the API or `iof`. Each release has the component, `iof-plugin-rollout-schedules-<version>.wasm`, with its checksum and its signature as release assets, so a release signed with IoF's publisher key installs with `iof plugin install github:noahdgrant/iof/rollout-schedules@<version>`. To build it yourself:

```sh
cd server/plugins
cargo build --release --target wasm32-wasip2 -p iof-plugin-rollout-schedules
```

Install it, then grant it a level that may set the flags it will change, project admin since it sets flags whoever owns them, the events it listens for, some storage and the clock:

```sh
iof plugin install iof-plugin-rollout-schedules.wasm
iof plugin grant rollout-schedules --in-project default --level project-admin \
    --event flag.setting_set --event flag.limits_set --event flag.disabled \
    --event flag.enabled --event flag.deleted --event flag.state_set \
    --event flag.frozen \
    --storage-bytes <bytes> --clock
iof plugin enable rollout-schedules
```

Anyone who may set the flag can then create a schedule, with the level they have: a member on a flag they own, a project admin on any:

```sh
iof schedule create new-radio --step 10:3600 --step 50:3600 --step 100:0 --confirmed 90
iof schedule list
iof schedule edit new-radio 2 --wait 1800 --step 100:0
iof schedule pause new-radio
iof schedule resume new-radio
iof schedule stop new-radio
```

A step is `PERCENT:WAIT_SECONDS`. `--confirmed` is the percentage of a step's devices that must have confirmed before the next step; it has no default. `--revert-limit` pauses the schedule when more than that many devices have reverted the flag; without it a schedule never pauses on reverts. `--group` schedules the percentage for a group. `iof schedule list` says each schedule's step and why it waits. `iof schedule edit` changes a running or paused schedule from the step you name, the one `list` shows it at, and is refused once the schedule has moved on: `--step` gives the steps after the current one, `--wait` the current step's wait, counting the time it has waited, `--no-later-steps` ends the schedule at the current step, and `--confirmed`, `--revert-limit` and `--no-revert-limit` change the share and the limit. What you don't give stays. The steps taken and the current step's percent never change, so an edit sets nothing at once, and `edit new-radio 2 --schedule-template standard` takes a schedule template's share, limit and steps above the current percent. The web UI has the same under Schedules. Disabling a flag, a change to the flag by anyone else, or a refused step stops or pauses the schedule, and it never turns a step back that a rollback has undone.

A schedule template keeps a project's standard steps, share and revert limit under a name. A project admin manages them, and a new schedule copies one:

```sh
iof schedule template create standard --step 10:86400 --step 50:86400 --step 100:0 --confirmed 90 --revert-limit 20
iof schedule create new-radio --schedule-template standard
```

A schedule keeps what it copied when the schedule template is edited (`iof schedule template edit`). To give each flag its own schedule template, give the flag its **rollout**, the plugin's attachment: `iof flag attach new-radio rollout-schedules rollout --schedule-template standard`, or `iof template attach` on a [flag template](../design/templates.md) so each flag made from it has one. The plugin refuses a rollout that names no schedule template. The web UI's Create a schedule picks it for the flag, and shows it in a closed flag's Rollout section and the template's form. `iof schedule create new-radio`, with neither steps nor a schedule template, then uses the flag's. `iof schedule template for new-radio` says which schedule template that is, or why there is none, and the web UI's form to create a schedule picks it when you choose the flag. The web UI manages schedule templates on the Schedule templates page of Rollout schedules. To hold every flag to a schedule, register the [example decision hook](decision-hooks.md#4-example-every-flag-reaches-all-devices-through-a-rollout-schedule).

## Write your own

The interface is [`plugin.wit`](../server/iof-plugin/wit/plugin.wit), the package `iof:plugin`. The server runs only components built for the version of the interface it has, so a release that changes it needs your plugin built again. A plugin in any language that builds to a component can implement it.

In Rust, the [`iof-plugin`](../server/iof-plugin) crate does the binding:

```toml
[lib]
crate-type = ["cdylib"]

[dependencies]
iof-plugin = "0.1"
```

`export!` names your type and declares the plugin's name, which is what it is installed under, and what a call of it needs: the most memory it holds, in bytes, and the longest it runs, in milliseconds, which does not count what the server's operations take. The name is a string literal and both limits are number literals. Declare what your plugin needs when it works hard, not a guess with room to spare: it is stopped when it passes either. `iof plugin show` says what its calls have used, as `used`, so you can tune them.

```rust,ignore
use iof_plugin::{Description, Event, Plugin, StatusLine, host, line};

struct Mine;

impl Plugin for Mine {
    fn describe() -> Description {
        Description {
            summary: "Remembers the last flag disabled".into(),
            settings: Vec::new(),
            actions: Vec::new(),
            guide: Some(include_str!("../GUIDE.md").into()),
            attachments: Vec::new(),
        }
    }

    fn on_event(event: Event) -> Result<(), String> {
        if event.event_type == "flag.disabled" {
            let flag = event.data["flag"].to_string();
            host::storage_set(Some(&event.project), "last", flag.as_bytes())
                .map_err(|error| format!("{error:?}"))?;
        }
        Ok(())
    }

    fn status() -> Vec<StatusLine> {
        host::projects()
            .into_iter()
            .map(|project| {
                let last = host::storage_get(Some(&project), "last")
                    .ok()
                    .flatten()
                    .unwrap_or_default();
                line(&format!("last disabled in {project}"), String::from_utf8_lossy(&last))
            })
            .collect()
    }
}

iof_plugin::export!(Mine, name = "mine", memory_bytes = 67108864, call_timeout_ms = 500);
```

A plugin may also offer **actions**: things operators of a project ask of it, such as starting a schedule. List them in `Description.actions`, each made with `Action::new(name, description, needs, input)`, which `on_a_flag`, `answers` and `changes_nothing` add to. In Rust you write each schema with the types of `Schema`, such as `Schema::object().required("flag", Schema::flag())`, `Schema::one_of(["slow", "fast"])`, `Schema::integer().one_of([1, 2])` and `.title`, `.description` and `.default` on each, which have only the keywords below, so a schema outside them does not compile; the interface carries it as JSON text, which a plugin in another language writes itself. An action has:

- `name` and `description`, which `iof`, the web UI and the MCP server show. The name is ASCII letters, digits, `-` and `_`, with no `_` at either end and no `__`, as your plugin's is.
- `needs`: `Access::Reading` (the caller holds `devices.read`), `Access::SettingAFlag` (the caller may set the flag in the request's `flag` and optional `group`, a member only on a flag it owns, or, with no `flag`, any flag for all devices) or `Access::ManagingGroups` (the caller is a project admin, who holds `groups.manage`, for an action whose result decides which devices a group holds).
- `input`: a JSON Schema of the body it takes, with `"type": "object"` at the top: `Schema::object()`. It may use `type` (`object`, `string`, `integer`, `number`, `boolean`, `array`), `enum` of text or numbers, `properties`, `required`, `items`, `title`, `description`, `default`, and `format` `iof-flag` or `iof-group` on a string, which the web UI offers as a flag or group picker. A string that names something your plugin holds can take its choices from one of your own actions with `"iof-choices": {"action": "schedule-template-list", "list": "schedule_templates", "value": "name", "label": "name"}`, which `Schema::text().choices_from(Listed { .. })` writes: the action, which needs `reading`, changes nothing and requires no input, answers an object whose `list` array holds the choices, each with its `value` and `label`. The web UI offers them as a picker, `iof plugin act` lists them in its help, and the MCP server as the property's `enum`. Your `act` still gets any value, so refuse one you do not hold. `{}` is any JSON. The server refuses to install a plugin whose schema uses anything else, and refuses a body that does not match before it calls you. A property that is not required may come as null, one you did not name comes through, and an `integer` may come as `2.0`: refuse what you do not take. The top object's properties are `iof plugin act`'s options, so name each with ASCII letters, digits, `-` and `_`, not starting with `-` or `_`, not `help`, `project` or `server`, which are `iof`'s own options, and no two alike once `_` is `-`.
- `result`: a JSON Schema of what it answers, in the same subset, given with `answers`, so the web UI shows it as a table or facts rather than JSON. `{}` is any JSON.
- `applies_to`: `Placement::Project`, offered on your plugin's page, or `Placement::Flag` with `on_a_flag`, offered on a flag's page with that flag filled in. An action for a flag requires a `flag` property of the format `iof-flag`.
- `changes`: `false`, with `changes_nothing`, for an action that only reads. The web UI runs it with no confirmation and the MCP server marks it read-only. While it runs, the server refuses `host::call` with any method but GET, `host::fetch` with any method but GET or HEAD, writes to storage, `host::emit` and timers, and then refuses the action itself, so don't write in it, not even a cache, and don't send anything another service would act on.

```rust
Action::new(
    "pause",
    "Pauses a flag's schedule",
    Access::SettingAFlag,
    Schema::object()
        .required("flag", Schema::flag().title("Flag"))
        .property("group", Schema::group().title("Group")),
)
.on_a_flag()
.answers(Schema::object().property(
    "state",
    Schema::one_of(["running", "paused"]).title("State"),
))
```

Implement `Plugin::act`, which gets a `Request` with the action, project, caller and the caller's JSON body and answers with JSON or a refusal. With nothing more, operators call it in the web UI from your plugin's own page, under Release in the rail and named by your guide's `#` title, or from the flag's page, with `iof plugin act <name> <action> --flag dark-mode` (`--help` lists its options, and one JSON object is the body as it is), as an MCP tool named `<name>__<action>`, or with `POST /v1/plugins/{name}/actions/{action}`; `iof plugin actions` and `GET /v1/plugin-actions` list them. The server checks the body against `input` and the caller's access before it calls you and logs the call, but you check what the body means, and treat it as untrusted.

A plugin may also declare **attachments**: a value of its own that each flag and flag template can hold, such as the schedule template of a flag's rollout. List them in `Description.attachments`, each made with `Attachment::new(name, title, schema)`: a name as an action's, the title the web UI heads its section with, and a schema of an object in the subset of an action's input, `choices_from` included. The server holds a value to the schema, then asks your `Plugin::check_attachment`, which may only read and refuses a value with an error. Operators set one with `iof flag attach <flag> <plugin> <attachment>` or `iof template attach`, in the flag's page and the template's form, or with the MCP tools `<plugin>__<attachment>__flag` and `<plugin>__<attachment>__template`.

```rust
Attachment::new(
    "rollout",
    "Rollout",
    Schema::object().required(
        "schedule_template",
        Schema::text().title("Schedule template").choices_from(Listed {
            action: "schedule-template-list",
            list: "schedule_templates",
            value: "name",
            label: "name",
        }),
    ),
)
```

A plugin may also be a project's **field source**: it is asked at each check-in for a device's values of the fields defined as set by a plugin (`iof field create device tier --plugin --must-be-known`), and that check-in's flag set follows the answer. See [a field source](#a-field-source).

A plugin may ship a **guide**: Markdown in `Description.guide`, starting with a `#` title, that says how to use it. It is listed beside IoF's guides, marked as your plugin's, in the web UI's Docs page, with `iof docs` and through the MCP server, in each project the plugin is granted, whether it is on there or not. It is shown as text: HTML in it is shown as written and a picture as a link to it, so it loads nothing. A link to `<name>.md`, such as `[flags](firmware.md)`, goes to IoF's guide of that name.

A plugin in another language declares the same in a custom section of the component named `iof:plugin-needs`, which holds JSON such as `{"name":"watch","interface":"0.6.0","memory_bytes":67108864,"call_timeout_ms":500}`, with a name of ASCII letters, digits, `-` and `_`, with no `_` at either end and no `__`, the version of the interface in `plugin.wit` you built it for, and both numbers above 0. Add it in your build, as a custom section at the top of the component or in its core module; the server reads it before it runs anything.

Things to know:

- `host::call(project, method, path, body)` is the operator API (`iof api show`). A refusal is an answer with its status, such as 403, not an error. Percent-encode a name you put in a path.
- Returning an error from `start`, `on_event`, `on_timer` or `decide` stops your plugin. Return one only for what you can't go on from.
- An event may be sent again after the server restarts, with the same `id`.
- Your plugin is not told of the events it caused. `host::emit` sends events of your own, which webhooks and other plugins receive as `plugin.<your name>.<event>`.
- `decide` may only read, and a plugin that is a decision hook declares a call time under the server's `request_timeout_seconds`.
- `host::fetch` takes a `timeout_ms`: give one to give up on a slow service yourself, and remember that you did, before the server stops waiting for you. A request gives up anyway once only a tenth of your call's time limit is left, so a service that hangs fails the request and does not stop your plugin. What an operator API call waits for, such as a decision hook, is not counted against the limit, and what storage, `emit`, the clock and timers wait for on the server is not counted up to as long again as the limit, so that tenth is left for your own code. A plugin that loops on them is still stopped.
- Neither settings nor status is hidden from system admins. Put no secret in your status.

## A field source

A system admin makes a plugin the field source of the projects it is granted, each of which has one:

```sh
iof plugin grant lookup --in-project default --level viewer --storage-bytes 1048576 \
  --clock --host directory.example.net --field-source-timeout 800 --field-source-max-concurrent 8
```

`--field-source-timeout` is how long a check-in waits for the answer, the wait for a turn included, and is under the server's `request_timeout_seconds`. `--field-source-max-concurrent` is how many of these calls one server copy runs at once. Neither has a default.

At a check-in of a project that has fields a plugin sets, the server applies the device's report, lets its database go and calls `Plugin::supply` with a `Question`: the project, the device, its firmware version and hardware revision when it reported them, the names of those fields and `supplied_at`, when you last answered values for it, or `None`. Answer `Supplied::Values` with every value you set for the device, which replace the ones it had, or `Supplied::Unchanged` to keep them; one that does not write `supply` answers `Unchanged`. A name that is not such a field is ignored, and a value with a control character, or a name given twice, takes none of them. An answer about a device removed meanwhile is dropped, as is one given after a system admin changed the plugin, and of two answers for one device, the one whose call began later is kept.

```rust,ignore
fn supply(question: Question) -> Result<Supplied, String> {
    if question.supplied_at.is_some() {
        return Ok(Supplied::Unchanged);
    }
    Ok(Supplied::Values(vec![("tier".into(), "standard".into())]))
}
```

No answer in time is not a failure: the check-in goes on with the values the device has, and your plugin is not stopped, though the call goes on until it ends. An error, a crash or a passed limit stops it, as from any call, and check-ins go on; while it is stopped or off nothing is asked and devices keep their values. Calls for different devices run side by side, each in an instance of its own and beside your plugin's other calls, so keep what is about one device under a key of its own. `supply` may read the operator API (`GET` only), use its storage, the clock, its settings, `fetch` and the log; it sets no timer, emits no event and changes nothing else. `status` is not asked after it.

