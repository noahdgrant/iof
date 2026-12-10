# iof-client

A Rust client for the operator API of an [IoF](https://github.com/noahdgrant/iof) server: flags, groups, devices, keys and the change log. It is what the `iof` command uses.

```rust
use std::time::Duration;
use iof_client::{Client, Scope, Setting};

let client = Client::new(
    "https://iof.example.net",
    &std::env::var("IOF_KEY")?,
    Duration::from_secs(1),  // wait before the first retry
    Duration::from_secs(30), // how long one attempt waits
)?;
client.set_flag("dark-mode", Scope::Group("beta"), Setting::On).await?;
```

Each method is one route of the API. It answers with the route's answer as a Rust type, or an `iof_client::Error` that names the API's error, such as `NotFound` or `Conflict`. A call that fails for a reason that can pass is made again only when that is safe: a GET after any such failure, a PUT or DELETE only when the server cannot have applied it, a POST never.

The design is in [`design/rust-client.md`](../../design/rust-client.md).

Licensed under Apache-2.0.
