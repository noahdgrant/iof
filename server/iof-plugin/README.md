# iof-plugin

Write a plugin of an [IoF](https://github.com/noahdgrant/iof) server in Rust. The plugin guide, `docs/plugins.md` in the repository, says what a plugin is and may do, and how to build, install and grant one.

A plugin implements `Plugin` and names itself with `export!`:

```rust,ignore
struct Mine;

impl iof_plugin::Plugin for Mine {
    fn describe() -> iof_plugin::Description {
        iof_plugin::Description { summary: "Does one thing".into(), settings: Vec::new() }
    }
}

iof_plugin::export!(Mine);
```

Build it with `cargo build --release --target wasm32-wasip2` as a `cdylib`.

A plugin may offer actions that operators call: list them in `Description::actions` and implement `Plugin::act`. The plugin guide says how.

The interface itself is `wit/plugin.wit`, which a plugin in any language that builds to a WebAssembly component can use.
