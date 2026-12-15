# Decision hooks

IoF can ask a service of yours before a change turns a flag on, and refuse the change when the service says no. Disabling a flag and turning a flag off are never held back. This guide registers a hook and answers its questions. The [decision hooks design](../design/decision-hooks.md) lists which changes are asked about.

## 1. Write the service

It receives a POST of JSON, signed the same way as a [webhook](webhooks.md#3-verify-each-delivery), so verify it with the same code and the hook's own secret:

```json
{"id":"dec_00112233445566778899aabbccddeeff","type":"flag.setting_set","created_at":1764633600000,"project":"default","data":{"flag":"new-radio","scope":"all","value":"on","by":"alice","by_kind":"key"}}
```

Answer with a 2xx and one of these:

```json
{"allow": true}
```

```json
{"allow": false, "reason": "release freeze until Monday"}
```

The reason is shown to whoever tried the change and kept in the change log, so put no secret in it. Anything else, an error status included, counts as no answer. To refuse a change, answer `{"allow": false}`, never a 403.

A flag made from a [flag template](../design/templates.md) has `template` in `data`, the template's name, in every question about it, so the service can hold the flag to that template's rules. Creating a flag from a template that turns it on, or to a percentage above 0, for any device is asked as one `flag.setting_set` question for each such setting, before the flag exists; a denial makes no flag. A template that turns it on for no device is not asked about.

IoF may ask the same question twice, with the same `id`.

## 2. Register it

You need the admin role in the project, not limited to groups.

```sh
iof decision-hook new https://decide.example.net/iof 2000 deny
```

The two values after the URL are yours to choose, and neither has a default:

| Value | Is |
|---|---|
| Timeout, in milliseconds | How long a change waits for your answer. It must be under the server's `request_timeout_seconds` |
| `allow` or `deny` | What happens to a change when your service gives no answer. With `deny`, nothing can be turned on while your service is down |

The answer holds the hook's `secret`, which starts `whsec_`. IoF shows it only this once. `iof decision-hook list`, `set` and `remove` manage hooks, and the web UI has a Decision hooks page.

A hook's URL is `https`. For one on a network you trust, the server's configuration can allow `http`:

```toml
[decision_hooks]
allow_http = true
```

## 3. See what was refused

A refused change says which hook refused it and why, and `iof change-log show` records it as `deny_change`. A change that went through because a hook with the rule `allow` gave no answer is recorded as `hook_unanswered`.

A change can also be refused because the flag or the device changed while its decision hooks were deciding: someone changed it in the meantime. Look at it, then try again. It is refused too if your key, session or access was taken away while it waited.

Removing a device removes its own settings. If that would turn a flag on, your service is asked first, as for removing the setting.

An [import](import.md) asks your service about each change of the file that could turn a flag on, and stops at the first denial. One whose questions don't all fit in the server's `request_timeout_seconds` is refused with 408, whatever your rule.

The server has at most 16 questions out at a time, for all projects together. Others wait their turn, and your timeout starts when yours is sent. If the server itself can't send a question, for want of a free socket for example, it refuses the change with 503 and doesn't apply your rule.
