# Plugins: an action's input and result as JSON Schema, its place, and whether it changes anything

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-17 |
| Author | Claude, for Noah Grant |
| Design | [plugins design](../../plugins.md#actions) |
| Requirements | IOF-393, IOF-394, IOF-395, IOF-196, IOF-59, IOF-44, IOF-227 |
| Issue | #616 |

## Decision

Version 0.4.0 of the plugin interface gives the record `action` four fields:

- **`input`**: a JSON Schema of the request's body, as a string, in a subset: `type` of `object`, `string`, `integer`, `number`, `boolean` or `array`; `enum`; `properties`, `required` and `items`; `title`, `description` and `default`; and `format` `iof-flag` or `iof-group` on a string. `{}` is any JSON. The top is an object. The server refuses to install a plugin whose schema uses more, and refuses a request whose body does not match before the plugin is called, saying where. As in JSON Schema, an object lets through a property the schema does not name, and a property that is not required may also be null, as the API's bodies take null for "none".
- **`result`**: a JSON Schema of the answer, in the same subset. The server does not check answers against it; surfaces read it to show an answer as more than JSON.
- **`applies-to`**: `project`, offered on the plugin's page, or `flag`, offered on the page of the flag its input's required `flag`, of the format `iof-flag`, names. The server refuses to install an action for a flag whose input does not take one.
- **`changes`**: whether it changes anything. During an action that says it does not, the server refuses `call` with any method but GET, a write to or a removal from storage, `emit` and a timer, as it refuses them to a decision hook, and `fetch` with any method but GET or HEAD, which a decision hook may send, and then refuses the action with a sentence that says so, so a plugin that ignores the refusal still answers nothing. What the plugin says of itself after such an action is not kept. The plugin goes on. The web UI runs such an action with no confirmation, and the MCP server marks its tool read-only.

`GET /v1/plugin-actions` lists each action of each plugin on and running in the project, with the plugin's name and all four, for any operator of the project. The web UI makes a form of each input, `iof plugin act <plugin> <action>` takes each property as an option with help made from the description, and the MCP server offers each as a tool named `<plugin>__<action>` with the input as its schema. So that each such name is one action of one plugin, a plugin's name and an action's have no `_` at either end and no `__`, and the server refuses to install a plugin under any other; the MCP server shortens a name longer than 64 characters, which some MCP clients refuse, to its first 55 and a mark of the whole. So that each property of an input is an option of `iof`, the top object's property names are names, none starts with `-` or `_`, none is `help`, `project` or `server`, which are `iof`'s own options, and no two are the same once `_` is `-`. An `enum` holds text and numbers, and an `integer` is any number with no fraction, `1.0` as well as `1`, as JSON Schema has it. A plugin with a page of its own keeps it; the form is the floor.

The interface was released at 0.3.0, so this is 0.4.0. A plugin built for 0.3.0 is refused at install and stopped when it is called, until a build for 0.4.0 is installed, as at 0.3.0. No migration: a description stored before it reads as an action that takes any object, answers any JSON, is offered on the plugin's page and changes something, and such a plugin does not run.

## Alternatives

**A WIT record of field kinds.** Typed by the interface, and a second schema language that the MCP server and the OpenAPI document, which use JSON Schema, would each translate, and that would be kept as it is until 1.0 (#289).

**Full JSON Schema.** Each surface would meet keywords it can't make a field of, such as `oneOf` and `$ref`, and offer a JSON box for them. The subset is what a form can show, and a plugin that needs more takes a property of `{}`.

**Closed objects**, refusing a property the schema does not name. It catches a misspelt option, and it is not what JSON Schema says, so an MCP client or a script reading the schema would expect one thing and get another. The plugin refuses what it does not take, as the rollout schedules plugin does.

**Letting any `fetch` through during an action that changes nothing.** The server can't tell what a request to another host changes, and the grant names the hosts. But the web UI runs such an action with no confirmation and the MCP server marks it read-only, so a POST or DELETE to another service would change it unasked. A GET or HEAD reads, by HTTP's own rule, and a read from another host is what such an action is for; a decision hook keeps every method, since asking a service that decides may take a POST.

**Refusing at install a plugin whose tool name passes 64 characters.** It keeps names whole, and refuses a plugin for a limit of some MCP clients that the server and `iof` do not have.

**An action that changes nothing refused only what it tries, and answered.** The plugin would answer as though the change were made. Refusing the action keeps an operator from reading an answer that is not so.
