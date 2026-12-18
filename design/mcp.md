# MCP server: let AI agents read and operate IoF

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all what an agent can do with a key and how the tools are made |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | [`server/iof-mcp`](../server/iof-mcp), [`mcp.rs`](../server/iof-server/src/mcp.rs), [`iof-cli/src/mcp.rs`](../server/iof-cli/src/mcp.rs) |
| Related | [Server design](server.md); [roles design](roles.md); [projects design](projects.md); [Rust design](rust-client.md); [MCP guide](../docs/mcp.md) |

Approved by Noah Grant's decisions of 2026-12-08.

## Summary

IoF is an [MCP](https://modelcontextprotocol.io) server: each operation of the operator API is a tool, made from the API's OpenAPI document, so a new route is a new tool with no other change. A tool call is one call of that route with the API key the agent was given, so the key's role and limits apply, a refusal is the API's own, and a change is in the change log under the key's name. It is served two ways: `iof mcp` on stdin and stdout, and `iof-server` at `/mcp` over Streamable HTTP. It adds no permission, no state and no configuration. What it costs is that whatever an agent can read, secrets of new keys included, enters that agent's conversation.

## Problem

An AI agent can only operate IoF by running `iof` or writing HTTP calls. The requirements ask for an MCP server (IOF-227 to IOF-229).

## Requirements

### Goals

- IOF-227: a tool for each action of the API.
- IOF-228: an API key authenticates, and its role and limits apply.
- IOF-229: every change made through it is in the change log.
- IOF-121: in Rust.

### Non-goals

- **Its own permissions, or a read-only mode:** a viewer's key is read-only.
- **Marking a change log entry as made through MCP:** give the agent a key of its own, and its name says so.
- **OAuth sign-in:** the requirement is an API key.
- **MCP resources and prompts.**
- **A web UI page:** the MCP server adds no operator action (IOF-230).

## Constraints

| Constraint | Source |
|---|---|
| Whatever the API refuses, the MCP server refuses | IOF-228 |
| One program and one data file | Server design, "Architecture" |
| The official MCP SDK for Rust, and the transports the specification names | This feature |

## Design

### One crate for both

`server/iof-mcp`, a member of the server's workspace, built on [`rmcp`](https://github.com/modelcontextprotocol/rust-sdk), the official SDK. It makes the tools from an OpenAPI document and turns a tool call into a method, path, query, project and body. A `Backend` it is given makes that call. It knows no route by name.

| Served by | Transport | The backend | The tools come from |
|---|---|---|---|
| `iof mcp` | stdio | `iof-client`, over HTTP, with `IOF_KEY` | `GET /v1/openapi.json` of the server, read as it starts |
| `iof-server`, `POST /mcp` | Streamable HTTP | The operator API's routes, in the server's own process, with the request's `Authorization` and `IoF-Project` headers | The document built into the server |

So an `iof` older than its server still offers the server's actions.

### Tools

A tool's name is the operation's `operationId`, and its description the operation's summary and description. Its arguments are the path and query parameters by name, the `IoF-Project` header as `project`, and the JSON request body as `body`. The input schema carries the schemas it refers to, and takes no other argument: a misspelt `project` is refused, where ignoring it would change the key's own project. A `GET`, and an operation the document marks `x-iof-read-only` (the preview of a change to a flag, or of an import, and the count of what an import reaches), is marked read-only; every other tool is left as MCP's default, which a client may treat as destructive.

A 2xx answer is the tool's result: the route's JSON, or "Done." when there is none. Any other answer fails the call with `{"status": 403, "error": "<the API's sentence>"}`. Arguments that make no call, and a server that gives no answer, fail it with a sentence.

### Resources

The guides are resources (IOF-398): IoF's as `iof://guides/<name>` and a plugin's as `iof://plugin-guides/<plugin>`, Markdown, each listed with its title and line on what it is about. IoF's come group by group, each with its group at the start of its description and as `group` in its metadata, and then the plugins'. Listing and reading them are calls of the [guide routes](server.md#guides) through the same backend, so an agent reads the guides of the server's version and the plugins' guides its key's project is granted. A link in a guide to another is that guide's resource. The routes are tools too, so an agent can search the guides with `listGuides`.

### `iof mcp`

It takes the settings every `iof` command takes: `IOF_SERVER`, `IOF_KEY` and `IOF_PROJECT`. A tool's `project` replaces the last. A key the server refuses stops it before it answers the client, with exit 1; a missing setting, with exit 2. It ends with exit 0 when the client closes stdin. stdout carries only MCP messages. Calls are retried by the [client's rules](rust-client.md), through [`Client::request`](rust-client.md), and each retry is said on stderr.

### `/mcp`

Streamable HTTP with no sessions: every POST stands alone and answers JSON, so each is checked with the key it carries and a revoked key stops at its next request. Before MCP reads a request, the operator API judges its key and project, and its refusal is the answer: 401, 403 or 404, as for any route. The [edge](server.md#the-edge) applies, so TLS, the rate limit, the request timeout and `max_body_bytes` hold. A request with an `Origin` header is refused with 403, as the specification asks against DNS rebinding. Any `Host` is taken, since IoF does not know the names its operator gives it, and a rebound page has no key.

## Alternatives considered

- **A tool written for each action:** better descriptions, and a list to forget a route from.
- **`iof mcp` as a relay to `/mcp`:** one place makes the tools, but the stdio side would hand-write the protocol the SDK provides.
- **A separate MCP program:** a third thing to install and configure, for no new capability.
- **The body's fields as arguments of their own:** flatter, but a field and a path parameter can share a name.

## Security

The agent holds a key and can do what the key can, so the operator gives it a key of its own with the least role and limits that do its job. Text IoF stores, such as a flag's description or a device's reported version, reaches the agent and can try to instruct it; the key's role bounds what that achieves. `createKey`, `createWebhook` and `createDecisionHook` answer a new secret, which enters the agent's conversation. The tools have no confirmation of their own, unlike `iof`'s `--yes`: the MCP client asks the person.

## Validation

- Crate tests list and call tools over an in-memory stream, a route added to the document among them.
- Server tests use the official client against `/mcp`: every action called through its tool and every change read back from the change log (IOF-227, IOF-229); no key, a wrong key, a connector key, a viewer and a group-limited key (IOF-228).
- `iof` tests run `iof mcp` and speak to it over stdin and stdout.

## Rollout and back-out

Nothing to migrate or configure: `/mcp` is served once the server is upgraded, and takes only keys that the operator API already takes. Backing out is going back to the earlier version. It writes no data of its own.

## Open questions

None.

## References

- [IoF requirements](../requirements/iof.md)
- [Model Context Protocol, transports](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)
