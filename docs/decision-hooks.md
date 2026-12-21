# Decision hooks

<!-- group: Extend IoF -->

Have IoF ask a service of yours before a change turns a flag on, and refuse the change when the service says no. Disabling a flag and turning a flag off are never held back. This guide registers a hook and answers its questions. The [decision hooks design](../design/decision-hooks.md) lists which changes are asked about.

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

Editing a [device field](device-fields.md#edit-a-field) that devices must have a value for, so that they need not, can turn flags on for those with none. Your service is asked about each such flag as `field.may_be_unknown`, with `flag`, `field` and `turns_on`, how many devices get it.

A flag made from a [flag template](../design/templates.md) has `template` in `data`, the template's name, in every question about it, so the service can hold the flag to that template's rules. A flag that has plugins' [attachments](../design/plugins.md#attachments), or gets them from its template, has `attachments` in `data` too, each `{"plugin", "name", "value"}`, such as the schedule template its rollout names. Creating a flag from a template that turns it on, or to a percentage above 0, for any device is asked as one `flag.setting_set` question for each such setting, before the flag exists; a denial makes no flag. A template that turns it on for no device is not asked about.

IoF may ask the same question twice, with the same `id`.

## 2. Register it

You need to be a project admin in the project.

```sh
iof decision-hook create https://decide.example.net/iof 2000 deny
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

An [import](import.md) asks your service about each change of the file that could turn a flag on, and stops at the first denial. A file that adds a device to a group, takes one out of a group, changes a group's conditions or gives a device a value can turn a flag on through a setting: a group's, all devices' or a device's own, whether the file changes that setting or not. Your service is then asked about that setting, as the file leaves it, with `"regrouped": true` in `data`, even where the setting alone would not be asked about. Where several groups of a device turn the flag on, it is asked about one of them. Adding a device to a group through the API alone is never asked about. An import whose questions don't all fit in the server's `request_timeout_seconds` is refused with 408, whatever your rule.

The server has at most 16 questions out at a time, for all projects together. Others wait their turn, and your timeout starts when yours is sent. If the server itself can't send a question, for want of a free socket for example, it refuses the change with 503 and doesn't apply your rule.

## 4. Example: every flag reaches all devices through a rollout schedule

With the [rollout schedules](../design/rollout-schedules.md) plugin on, this hook makes every flag reach all devices on a schedule: it refuses each setting for all devices that the plugin did not make, by a person, a key or another plugin. A setting for a group or a device, and anything that is not a setting, goes through. A team that wants every flag on one standard schedule creates a schedule template (`iof schedule template create standard ...`) and creates each schedule from it.

It answers by the question's `by` and `by_kind`. The plugin's steps are asked with `by_kind` `plugin` and `by` the name it is installed under, `rollout-schedules` unless your system admin chose another. A setting that lowers a percentage or turns a flag off is never asked about, so nothing here holds back a rollback.

```python
"""A decision hook that lets only the rollout schedules plugin set a flag for all devices.
Run it with HOOK_SECRET, the hook's secret, and PORT. Serve it behind HTTPS."""
import base64, hashlib, hmac, json, os, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PLUGIN = "rollout-schedules"


def verify(secret, headers, body, now=None):
    """Whether IoF sent `body`, as the webhooks guide verifies a delivery."""
    identifier = headers["webhook-id"]
    timestamp = headers["webhook-timestamp"]
    if abs((now or time.time()) - int(timestamp)) > 300:
        return False
    key = base64.b64decode(secret.removeprefix("whsec_"))
    signed = f"{identifier}.{timestamp}.".encode() + body
    expected = "v1," + base64.b64encode(hmac.new(key, signed, hashlib.sha256).digest()).decode()
    return hmac.compare_digest(expected, headers["webhook-signature"])


def decide(question):
    data = question["data"]
    if question["type"] != "flag.setting_set" or data.get("scope") != "all":
        return {"allow": True}
    if data["by_kind"] == "plugin" and data["by"] == PLUGIN:
        return {"allow": True}
    return {
        "allow": False,
        "reason": f"{data['flag']} reaches all devices only through a rollout schedule: "
        f"iof schedule create {data['flag']}",
    }


class Hook(BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"]))
        if not verify(os.environ["HOOK_SECRET"], self.headers, body):
            self.send_response(401)
            self.end_headers()
            return
        answer = json.dumps(decide(json.loads(body))).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(answer)))
        self.end_headers()
        self.wfile.write(answer)


if __name__ == "__main__":
    ThreadingHTTPServer(("127.0.0.1", int(os.environ["PORT"])), Hook).serve_forever()
```

Register it with the rule `deny`, so that nothing reaches all devices while it is down. A schedule's step it refuses pauses the schedule, with the hook's reason, until an operator resumes it.
