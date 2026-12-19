# Plugins: one crate owns what an action's and an attachment's description is

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-18 |
| Author | Claude, for Noah Grant |
| Design | [plugins design](../../plugins.md#actions) |
| Requirements | IOF-393, IOF-403, IOF-44, IOF-227 |

## Decision

A crate of its own, `iof-plugin-actions` under `server/`, holds what a plugin's action and attachment descriptions are: `Action` and `Attachment` with what they need and where they are offered, the schema subset and its format names, the check the server makes at install, which a body is matched against, and the reading of a string's choices from a reading action's answer. The server, `iof-mcp`, `iof-cli` and `iof-plugin` each use it, and `iof-cli` no longer reads choices through `iof-mcp`.

A Rust plugin writes its schemas with the crate's types: `Schema::object().required("flag", Schema::flag())`, each kind with only the keywords the subset gives it, so a misspelt keyword or format, `items` on an object or `iof-choices` beside an `enum` does not compile. What a type cannot hold, such as a `default` outside an `enum` or an option name `iof` keeps, the check at install still refuses. `iof-plugin`'s `Description` holds the crate's `Action` and `Attachment`, and turns them into the interface's records.

The JSON is unchanged: the interface carries each schema as text, and `GET /v1/plugin-actions` lists what it did, so the interface stays at 0.5.0. The web UI still reads choices in TypeScript.

## Alternatives

**Each keeps its own reading, as before.** The server's check, the MCP server's tools, `iof`'s options and each plugin's raw JSON each knew the subset on its own, so a keyword added in one was missed in another, and a plugin's misspelt keyword was found only when it was installed.

**Leave the reading of choices in `iof-mcp`.** `iof` would keep depending on the MCP server for something that is not about MCP.

**One core crate for everything the server, `iof` and plugins share.** It would grow to hold whatever two of them use. Only the action description moves.
