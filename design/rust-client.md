# Rust support: a client crate for the operator API

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all what the crate answers with and how the CLI uses it |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | [`server/iof-client`](../server/iof-client) |
| Related | [Server design](server.md); [MCP server design](mcp.md) |

Approved by Noah Grant, from the interview of 2026-12-04 and the decisions of 2026-12-08.

## Summary

`iof-client` is a Rust crate with one async method for each route of the operator API. It answers with each route's answer, and fails with the API's errors, as Rust types. The `iof` command makes every call through it, so the command and the crate cannot drift. It is published to crates.io with each release, at the repository's version. It costs a second public interface to keep stable, and its answer types must follow the server's.

## Problem

An operator's own tools and services, such as a deploy pipeline that turns a flag on for a group, can only reach IoF by shelling out to `iof` or writing HTTP calls against the OpenAPI document. IOF-157 asks for a Rust client crate that covers every action in the API. The `iof` command already holds the calls, the retry rules and the path checks, so a second copy would drift from it.

## Requirements

### Goals

- IOF-157: a Rust client crate that covers every action in the operator API, its tests calling each action against a running server.
- IOF-43, IOF-44: the CLI uses only the API, through the same crate.
- IOF-121: in Rust.

### Non-goals

- **Bindings to the agent core** (IOF-156): a later version of this design.
- **A blocking interface:** a caller without a runtime builds one, as `iof` does.
- **The connector's check-in call:** a connector is not an operator, and the conformance suite covers it.

## Constraints

| Constraint | Source |
|---|---|
| Every route of the operator API, and only those | Server design, "Operator API" |
| One version for the whole repository | `docs/release.md` |
| The consumer sets timeouts and waits | AGENTS.md, "The consumer decides" |

## Design

### The crate

`server/iof-client`, a member of the server's Cargo workspace. `Client::new(server, key, first_wait, timeout)` takes the server's URL, an operator key, the wait before the first retry and how long one attempt waits. It has no defaults. Each method is one route:

| Method | Route |
|---|---|
| `create_flag`, `delete_flag` | `POST /v1/flags`, `DELETE /v1/flags/{name}` |
| `create_flag_from` | `POST /v1/flags` with a [template](templates.md) |
| `create_flags` | `POST /v1/flag-batches` |
| `templates`, `template`, `create_template`, `edit_template`, `delete_template` | `GET /v1/flag-templates`, `/v1/flag-templates/{name}`, `POST`, `PUT`, `DELETE` |
| `template_requirement`, `require_templates` | `GET`, `PUT /v1/flag-template-requirement` |
| `set_limits` | `PUT /v1/flags/{name}/limits` |
| `set_flag` with `Scope::AllDevices`, `Group` or `Device` | `PUT /v1/flags/{name}/settings/...` |
| `disable_flag`, `enable_flag` | `PUT`, `DELETE /v1/flags/{name}/disable` |
| `freeze_flag`, `unfreeze_flag` | `PUT`, `DELETE /v1/flags/{name}/freeze` |
| `retry_flag` | `POST /v1/flags/{name}/retries` |
| `flag`, `flag_status` | `GET /v1/flags/{name}`, `GET /v1/flags/{name}/status` |
| `preview_flag` with a `FlagChange` | `POST /v1/flags/{name}/preview` |
| `create_group`, `set_group_devices` | `POST /v1/groups`, `PUT /v1/groups/{group}/devices` |
| `add_group_devices`, `remove_group_devices`, `group_devices` | `PATCH`, `GET /v1/groups/{group}/devices` |
| `devices`, `device`, `delete_device` | `GET /v1/devices`, `GET`, `DELETE /v1/devices/{id}` |
| `request_report` | `POST /v1/devices/{id}/report-requests` |
| `create_key`, `revoke_key` | `POST /v1/keys`, `DELETE /v1/keys/{id}` |
| `change_log` | `GET /v1/change-log` |
| `import`, `preview_import`, `count_import`, `export` | `POST /v1/import`, `POST /v1/import/preview`, `POST /v1/import/preview/counts`, `GET /v1/export`. A file is text, sent and answered as it is, so that a refusal's line is the file's |
| `find_flags`, `find_devices`, `find_groups`, `find_people`, `find_keys`, `find_change_log` | The same lists, with their [parameters](server.md#lists), answered as a `Paged` |
| `openapi` | `GET /v1/openapi.json` |
| `request` | Any route, by its path |

**Answers:** each is a struct shaped as the route's JSON answer in the OpenAPI document, such as `Devices { devices }`, so `iof` prints it unchanged. A value the API takes from a fixed list, such as a resolution, is a string, so a server that adds a value does not break a client built before it.

**Errors:** `Error` has a variant for each error the API gives (400, 401, 403, 404, 409), one for any other status with its reason, and one each for a change that may have been applied, no answer, an answer the API does not give, and a call that cannot be made. `Error::status` gives the status of a refusal.

**Retries:** the rules `iof` had move into the crate unchanged. A GET, and the preview of a change to a flag or of an import, with its counts, which only reads, is made again after any failure that can pass, whether `preview_flag` or `request` makes it, but for a count of an import's devices that ran out of time, which would take as long again, a PUT or DELETE only when the server cannot have applied it, any other POST once; at most three attempts, each wait double the last. `on_retry` lets a caller hear of each retry; `iof` prints it.

**Names in a path:** a name a URL would change (`.`, `..`, or one with a tab, line feed or carriage return) is refused before any call, as `iof` refused it.

### Calling a route by its path

`iof mcp` makes its tools from the server's OpenAPI document, so it calls routes the crate it was built with may not know. `Client::request(method, path, query, project, body)` calls the route whose path after `/v1` is `path`, in `project` when it names one. It answers the status and body of whatever the server said, a refusal's as `{"error": "<sentence>"}`, and fails only when there is no answer to give (IOF-227). The retry rules and the refusal of names a URL would change are those above, since both stay in the one place that makes a call.

### The CLI

`iof` parses its arguments, maps each command to one method, and prints the answer as JSON. `iof export` prints the server's own text. Confirmation with `--yes` and the `MIN..MAX` range syntax stay in the CLI. Its exit codes are unchanged, 1 when `Error::status` is a status and 2 otherwise, with one exception: `iof key revoke` takes the key ID as a number, so an ID that is not one is a usage mistake and exits 2 before any call, where the server used to refuse it with exit 1.

### Release

`iof-client` carries the repository's version, which release-please bumps, and `scripts/publish-crates.sh` publishes it after `iof-server` and before `iof-cli`.

## Alternatives considered

- **Answers as untyped JSON:** nothing to keep in step with the server, but a caller learns the shape from the OpenAPI document and finds a mistake only at run time.
- **Enums for the API's fixed lists:** a caller could match on them, but a client older than the server would fail to read any answer with a new value in it.
- **A second HTTP client in `iof mcp`, for the routes the crate does not know:** a second copy of the retry rules and path checks, which would drift.
- **A blocking client:** closer to the old CLI, but it cannot be used from inside an async service, which is where an operator's services run.

## Failure modes and risks

| Failure | Effect | Handling |
|---|---|---|
| The server adds a field to an answer | The client drops it, so `iof` stops printing all of the answer | The crate's tests compare each typed answer, written back as JSON, with the JSON a real server sends, on a device with every optional field set, so a field the type does not name fails them |
| The server removes or renames a field | Every call to that route fails with `InvalidAnswer` | The same tests fail first |
| A change times out | Unknown whether it was applied | `MaybeApplied`, never retried |

## Security

The key is sent only as a bearer token and is never in an error message. A name is sent as one path segment or refused, so it cannot reach another route.

## Validation

The crate's tests call every method against `iof-server`'s router on a local port with its own database, and check each answer and change log entry (IOF-157). Its retry tests use a fake server. The CLI's tests run the `iof` binary against the same router.

## Rollout and back-out

Additive. Backing it out is reverting the change; versions already on crates.io can be yanked.

## Open questions

None.

## References

- [IoF requirements](../requirements/iof.md)
- [Server design](server.md)
