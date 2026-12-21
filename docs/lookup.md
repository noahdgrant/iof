# Look up device fields in your own service

<!-- group: Extend IoF -->

Have IoF ask a service of yours about each device at its check-in, for facts your gateway does not know, such as a customer's tier or a release channel. The lookup plugin, which ships with IoF, sends your service a signed request, and that check-in's flag set follows the answer, so a new device is in the right groups at its first check-in. The [lookup design](../design/lookup.md#the-lookup-plugin) has the whole behaviour.

Where your connector already knows the values, send them with the check-in instead, as the [connector guide](connector.md) says. A project takes values from one plugin at a time.

## 1. Define the fields

A project admin defines each field the service gives as set by a plugin, and says whether it must be known:

```sh
iof field create device tier --plugin --must-be-known
iof field create device channel --plugin --may-be-unknown
```

A device with no value for a field that must be known gets off any flag a group of that field turns off, so a device the service has not answered for yet is treated as one that may be left out. [Device fields](device-fields.md#define-a-device-field) says how to choose. The plugin asks nothing in a project with no such field.

## 2. Write the service

IoF sends one request for each device it asks about:

```
POST <url>
content-type: application/json
webhook-id: lkp_<32 hex>
webhook-timestamp: <Unix seconds>
webhook-signature: v1,<base64 HMAC-SHA256>

{"project":"default","device_id":"SN-004211","firmware_version":"1.0.0","hardware_revision":"B"}
```

`firmware_version` and `hardware_revision` are left out when IoF does not know them. The signature is that of a [webhook delivery](webhooks.md#3-verify-each-delivery): an HMAC-SHA256 of `<webhook-id>.<webhook-timestamp>.<body>`, keyed with the plugin's `secret`. A secret that starts `whsec_` is keyed with the bytes the base64 after it encodes, as a [Standard Webhooks](https://www.standardwebhooks.com) library takes it, and any other with its own bytes. Refuse a request whose signature does not verify, or whose time is far from yours.

Answer `200` with the device's values:

```json
{"fields": {"channel": "stable", "tier": "standard"}}
```

These replace every value of the project's fields a plugin sets, so a field you leave out has no value afterwards. A name that is no such field is ignored. **Answer `404` for a device you do not know**, never an empty `fields`, which would clear its values. Anything other than a `200` of this shape is no answer, and the device keeps the values it has: no connection, no answer within `timeout_ms`, another status, a redirect, a body over 64 KiB, a name given twice, even one that is no such field, and a value that is not text, is empty or holds a control character. IoF tries each request once.

This service, in Python with nothing to install, verifies each request and answers from a table; yours reads your own records. It takes the secret from `LOOKUP_SECRET` and listens on the port `PORT` names:

```python
import base64
import hashlib
import hmac
import json
import os
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

SECRET = os.environ["LOOKUP_SECRET"]
# A secret that starts whsec_ is keyed with the bytes it encodes, as IoF keys it.
if SECRET.startswith("whsec_"):
    KEY = base64.b64decode(SECRET.removeprefix("whsec_"))
else:
    KEY = SECRET.encode()
PORT = int(os.environ.get("PORT", "8000"))

# What the service knows of each device. Yours reads your own records.
DEVICES = {
    "SN-004211": {"channel": "stable", "tier": "standard"},
    "SN-004212": {"channel": "beta", "tier": "vip"},
}


def verified(headers, body):
    """Whether IoF signed this request, less than five minutes ago."""
    sent_id = headers.get("webhook-id", "")
    timestamp = headers.get("webhook-timestamp", "")
    if not timestamp.isdigit() or abs(time.time() - int(timestamp)) > 300:
        return False
    signed = f"{sent_id}.{timestamp}.".encode() + body
    digest = hmac.new(KEY, signed, hashlib.sha256).digest()
    expected = "v1," + base64.b64encode(digest).decode()
    given = headers.get("webhook-signature", "").split(" ")
    return any(hmac.compare_digest(expected, signature) for signature in given)


class Lookup(BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("content-length", "0")))
        if not verified(self.headers, body):
            self.answer(401)
            return
        known = DEVICES.get(json.loads(body).get("device_id"))
        if known is None:
            # Not {"fields": {}}, which would clear the device's values.
            self.answer(404)
            return
        self.answer(200, {"fields": known})

    def answer(self, status, body=None):
        data = json.dumps(body).encode() if body is not None else b""
        self.send_response(status)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


ThreadingHTTPServer(("127.0.0.1", PORT), Lookup).serve_forever()
```

Run it behind your HTTPS proxy: `LOOKUP_SECRET='<secret>' PORT=8000 python3 lookup_service.py`. Make the secret long and random, such as with `openssl rand -base64 32`.

## 3. Install, grant and set up the plugin

A system admin installs it from the release, or builds it with `cargo build --release --target wasm32-wasip2 -p iof-plugin-lookup` in `server/plugins`:

```sh
iof plugin install github:noahdgrant/iof/lookup@<version>
```

Grant it the project as its field source, a level that reads devices, storage, the clock and your service's host:

```sh
iof plugin grant lookup --in-project default --level viewer --storage-bytes <bytes> \
  --clock --host directory.example.net \
  --field-source-timeout <ms> --field-source-max-concurrent <count>
```

`--field-source-timeout` is how long a check-in waits for the plugin, and `--field-source-max-concurrent` how many devices each server copy asks about at once: the [plugin guide](plugins.md#a-field-source) says how they work. The plugin keeps some 320 bytes for each device, more with a long URL, field names or versions, and some 60 more once a request has seen a mark of `changed`. Each device named in a `changed` keeps a mark of some 50 bytes more, and `--all` one for the project. Give `--storage-bytes` for the whole fleet, and for every project the plugin is granted, which share it. When its storage is full it can't remember a request that got no answer, and asks again at each check-in.

Then give it its settings and turn it on:

```sh
iof plugin set lookup url=https://directory.example.net/iof/devices secret='<secret>' \
  timeout_ms=<ms> refresh_seconds=<seconds> retry_seconds=<seconds>
iof plugin enable lookup
```

| Setting | Meaning |
|---|---|
| `url` | Your service: `https`, or `http` with `allow_http` |
| `secret` | Signs each request |
| `timeout_ms` | How long one request may take. Set it under `--field-source-timeout`, or the check-in stops waiting before the plugin can note that the service did not answer. A call of the plugin may run 10 seconds, and a request gives up at 9 of them whatever `timeout_ms` says, so that the plugin can note it |
| `refresh_seconds` | How long an answer stays good. 0 asks at every check-in |
| `retry_seconds` | How long after no answer before the same device is asked about again |
| `allow_http` | `true` lets `url` be `http`, which anyone on the path can read. `false` when left out |

IoF sets none of them but `allow_http`, since the right ones depend on your fleet and your service. Until all the others are set, the plugin asks nothing, and `iof plugin show lookup` says which is missing.

## When it asks

At a check-in the plugin asks your service about the device when:

- IoF has no answer from it for the device, or did not take the last, such as one that came after the check-in stopped waiting;
- the last answer is `refresh_seconds` old;
- a field a plugin sets has been defined since the last request; or
- the device's firmware version or hardware revision differs from what the last request said; or
- someone said the device changed since the last request was sent, with `changed`;

unless a request about it got no answer less than `retry_seconds` ago and nobody has said since that it changed. And it asks whenever `url` has changed since the last request, even within `retry_seconds` of no answer, so a fixed URL takes effect at once. Otherwise the device keeps its values and nothing is sent. While the plugin is off or failed, nothing is asked, and devices keep their values.

## When a record changes

An answer is good for `refresh_seconds`. When your records change, tell IoF, and each device named is asked about at its next check-in:

```sh
iof plugin act lookup changed --devices SN-004211 --devices SN-004212
iof plugin act lookup changed --all
```

It answers what it marked, such as `{"all": false, "devices": ["SN-004211", "SN-004212"]}`. It marks only devices IoF knows, and refuses the whole list, marking none, when one is not. A mark made while a request about the device is out still stands, so the device is asked about again after it. Changing `url` marks every device. `iof plugin set` replaces every setting, so give them all again with the new `url`, as in [step 3](#3-install-grant-and-set-up-the-plugin). A project admin runs it, from `iof`, the plugin's page in the web UI, the API (`POST /v1/plugins/lookup/actions/changed` with `{"devices": [...]}` or `{"all": true}`) or the MCP server's `lookup__changed`, since what the service says decides which devices a group holds.

## Try a device

To see what the service says of a device without waiting for its check-in, a project admin runs `try`:

```sh
iof plugin act lookup try --device SN-004211
```

```json
{"device": "SN-004211", "status": 200, "takes": {"channel": "stable"}, "ignored": ["tier"]}
```

It sends the request a check-in would, whatever the plugin keeps of the device, and stores nothing: the device keeps its values, and its next check-in asks only for the reasons above. `takes` is what IoF would take, and `ignored` names what the answer gives that is no field a plugin sets, such as a misspelt name. When IoF would take nothing, `no_answer` says why, beside `status` when the service answered at all. It is refused while a setting is missing and for a device IoF does not know.

## What it costs

Each request a check-in makes adds the service's time to that check-in. The plugin also costs writes to the database, each of which waits for the disk:

| A check-in | With no field source | The plugin, answer fresh | The plugin, asking the service |
|---|---|---|---|
| That gets no new flag set | 1 write | 1 on SQLite, 2 on PostgreSQL | 3 |
| That gets a new flag set | 2 | 3 | 4 |

Measure it on your own servers with the [load harness](load.md) before you turn it on for a large fleet.

What the harness measured on one copy on SQLite, on a laptop with 16 CPUs (Intel Core i9-11900H) and 32 GB whose disk takes some 9 ms for each write, with 100 devices, a field set by a plugin, the guide's sample service answering every device, `--field-source-timeout 2000`, `--field-source-max-concurrent 16` and `timeout_ms=1000`. Every device had checked in and been asked about before the times began. Each device then checked in every 2 seconds, which offers 50 check-ins a second, or every 5 seconds, which offers 20, and 5 seconds in a flag every device had on was disabled, which a device sees at its next check-in. Each run took 90 seconds and was made twice; where the two differ, the table gives the slower:

| Run | Check-ins a second offered | Answered | Median | 99th percentile | The disabled flag off on every device after |
|---|---|---|---|---|---|
| No field source | 50 | 50.0 | 16 ms | 0.61 s | 2.9 s |
| The plugin, every answer fresh (`refresh_seconds=3600`) | 50 | 50.0 | 18 ms | 1.6 s | 4.0 s |
| The plugin, asking at every check-in (`refresh_seconds=0`) | 20 | 20.0 | 43 ms | 0.09 s | 5.0 s |
| The plugin, asking at every check-in (`refresh_seconds=0`) | 50 | 40.4 | 13 s | 21 s | 4.2 s |

**Every change that reaches the whole fleet slows check-ins for some seconds, and more with the plugin on.** The 99th percentile of the first two rows is that moment: every device needs a new flag set at once, which takes 3 writes each with the plugin and 2 without. Check-ins then took up to 2 seconds with the plugin and 0.9 without, and were back to normal some 6 seconds after the change, and 4 without. A larger fleet takes longer.

In the last row the check-ins ask for more writes than the disk takes, so they wait for each other, and most go on with no answer after their 2 seconds: give `refresh_seconds` a time that keeps the requests under what your disk takes.

They hold for that machine and the release this guide comes with only.

## When it goes wrong

- **The service is down or slow**: check-ins go on, and devices keep their values. A new device has none, so it is off for any flag a group of a field that must be known turns off. The plugin logs each request that got no answer, and `iof plugin show lookup` shows the last for each project, as of when the plugin last started.
- **A device has the wrong values**: `try` it, to see what the service answers and what IoF ignores, and then mark it with `changed`. The device's page shows each value with when it was set.
- **Another service for another project**: install a second copy under another name, such as `iof plugin install github:noahdgrant/iof/lookup@<version> --as lookup-lab`, and grant it that project.
