# Plugins

A plugin adds to what an IoF server does. It is a [WebAssembly component](https://component-model.bytecodealliance.org/) the server runs in a sandbox. This guide says what a plugin may do, then builds, installs and grants the example in [`server/plugins/example`](../server/plugins/example). The [plugins design](../design/plugins/v1.md) has the whole behaviour.

## What a plugin may do

Only what an install admin grants it. A new plugin is off and has nothing.

| Grant | The plugin can then |
|---|---|
| Projects | act in them |
| A role, and optionally groups and "own flags only" | call the operator API in those projects, as a key with that access would |
| Events | be told of them, as a [webhook](webhooks.md) is |
| Storage, with a size | keep keys and values |
| Clock | read the time and set timers |
| Hosts | send HTTP requests to them |
| Decision hook, with `allow` or `deny` | be asked before a change turns a flag on, as a [decision hook](decision-hooks.md) is |

It has no files, environment variables or sockets of the machine. What it changes goes through the same checks and decision hooks as anyone's change, and the change log names it.

You also set two limits, neither of which has a default: the memory a call may hold, and how long a call may run. A plugin that passes one, crashes or returns an error is **stopped and shown as failed**. Check-ins go on. It stays stopped until you turn it on again, or change its grant, limits or settings. While a plugin that is a decision hook has failed, the `allow` or `deny` you chose applies to every change it would have been asked about.

The server makes a new instance for each call, so a plugin keeps nothing in memory from one call to the next.

## 1. Build

You need Rust with the `wasm32-wasip2` target.

```sh
rustup target add wasm32-wasip2
cd server/plugins
cargo build --release --target wasm32-wasip2 --locked
```

The component is `target/wasm32-wasip2/release/iof_plugin_example.wasm`.

## 2. Install

You need an install admin key or sign-in.

```sh
iof plugin install watch target/wasm32-wasip2/release/iof_plugin_example.wasm 33554432 2000
```

The two numbers are the memory limit in bytes and the time limit of a call in milliseconds. Choose them for your plugin: here, 32 MiB and 2 seconds. `iof plugin limit` changes them.

The file travels in the request, a third larger than it is on disk, so the server's `max_body_bytes` must be above that. The web UI's Plugins page installs from a file too, under the same limit.

You can install from the server's configuration file instead, which no request limit bounds:

```toml
[[plugins]]
name = "watch"
file = "/etc/iof/plugins/watch.wasm"
memory_bytes = 33554432
call_timeout_ms = 2000
enabled = true
```

At each start the server installs it, or takes up a new file or new limits. Leave `enabled` out to turn it on and off yourself; a new plugin is then off. Removing the entry leaves the plugin installed.

## 3. Grant, set and turn on

```sh
iof plugin grant watch --in-project default --role operator \
  --event flag.killed --event flag.setting_set --storage-bytes 65536
iof plugin set watch group=beta
iof plugin enable watch
iof plugin show watch
```

`grant` replaces the whole grant, so name everything the plugin is to have. `set` replaces its settings; `show` lists the ones it takes, with its status and, if it failed, why.

This one counts the events it receives, and after a kill asks each device of the group `beta` for a full report. To use it as a decision hook that refuses every change while you say so, add `--hook deny` to the grant and set `freeze=true`. A hook's time limit must be under the server's `request_timeout_seconds`.

`iof plugin disable watch` stops it, and `iof plugin remove watch --yes` removes it with its storage. The change log of the install, `iof install-log show`, records each of these.

## Write your own

The interface is [`plugin.wit`](../server/iof-plugin/wit/plugin.wit), the package `iof:plugin`. A plugin in any language that builds to a component can implement it.

In Rust, the [`iof-plugin`](../server/iof-plugin) crate does the binding:

```toml
[lib]
crate-type = ["cdylib"]

[dependencies]
iof-plugin = "0.1"
```

```rust,ignore
use iof_plugin::{Description, Event, Plugin, StatusLine, host, line};

struct Mine;

impl Plugin for Mine {
    fn describe() -> Description {
        Description { summary: "Remembers the last kill".into(), settings: Vec::new() }
    }

    fn on_event(event: Event) -> Result<(), String> {
        if event.event_type == "flag.killed" {
            host::storage_set("last", event.data["flag"].to_string().as_bytes())
                .map_err(|error| format!("{error:?}"))?;
        }
        Ok(())
    }

    fn status() -> Vec<StatusLine> {
        let last = host::storage_get("last").ok().flatten().unwrap_or_default();
        vec![line("last kill", String::from_utf8_lossy(&last))]
    }
}

iof_plugin::export!(Mine);
```

Things to know:

- `host::call(project, method, path, body)` is the operator API (`iof api show`). A refusal is an answer with its status, such as 403, not an error. Percent-encode a name you put in a path.
- Returning an error from `start`, `on_event`, `on_timer` or `decide` stops your plugin. Return one only for what you can't go on from.
- An event may be sent again after the server restarts, with the same `id`.
- Your plugin is not told of the events it caused. `host::emit` sends events of your own, which webhooks and other plugins receive as `plugin.<your name>.<event>`.
- `decide` may only read.
- Neither settings nor status is hidden from install admins. Put no secret in your status.
