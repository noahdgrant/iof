# Webhooks

<!-- group: Run the server -->

IoF can call a URL of yours when a flag changes or is disabled, and when a device checks in for the first time, or confirms, reverts or refuses something. This guide turns webhooks on, registers an endpoint and verifies a delivery. The [webhooks design](../design/webhooks.md) lists every event with its data, and says what is retried.

## 1. Turn webhooks on

Add this table to the server's configuration and restart it. The numbers are an example; each is yours to choose, and only `allow_http` has a default.

```toml
[webhooks]
timeout_seconds = 10          # how long one attempt waits for your answer
attempts = 8                  # how many times a delivery is tried
first_retry_seconds = 30      # the wait before the second attempt; each later one doubles
keep_seconds = 604800         # how long a finished delivery stays listed
allow_http = false            # true lets an endpoint be http, which anyone on the path can read
```

## 2. Register an endpoint

You need the admin role in the project, not limited to groups.

```sh
iof webhook create https://hooks.example.net/iof flag.disabled device.flag_reverted
```

The answer holds the endpoint's `secret`, which starts `whsec_`. IoF shows it only this once, so store it with your receiver. To change it, or if you lose it, remove the endpoint and register it again: a project has one endpoint for each URL. `iof webhook list`, `iof webhook edit` and `iof webhook delete` manage endpoints, and the web UI has a Webhooks page.

## 3. Verify each delivery

A delivery is a POST of JSON with three headers, as [Standard Webhooks](https://www.standardwebhooks.com) defines them, so you can use one of its libraries:

| Header | Holds |
|---|---|
| `webhook-id` | The event's ID, the same at every attempt |
| `webhook-timestamp` | When this attempt was made, in Unix seconds |
| `webhook-signature` | `v1,` and the base64 HMAC-SHA256 of `<webhook-id>.<webhook-timestamp>.<body>` |

The key of the HMAC is what follows `whsec_` in the secret, decoded from base64. In Python:

```python
import base64, hashlib, hmac, time

def verify(secret, headers, body, now=None):
    """Whether IoF sent `body`, the raw bytes received, with these headers."""
    identifier = headers["webhook-id"]
    timestamp = headers["webhook-timestamp"]
    # An old delivery may be one someone recorded and sent again.
    if abs((now or time.time()) - int(timestamp)) > 300:
        return False
    key = base64.b64decode(secret.removeprefix("whsec_"))
    signed = f"{identifier}.{timestamp}.".encode() + body
    expected = "v1," + base64.b64encode(hmac.new(key, signed, hashlib.sha256).digest()).decode()
    return hmac.compare_digest(expected, headers["webhook-signature"])
```

Verify the bytes as they arrived, before you parse them. The 300 seconds are your choice.

To check your code, use this example. The secret is `whsec_AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=`, the ID `evt_00112233445566778899aabbccddeeff`, the timestamp `1764633600`, and the body this one line:

```json
{"id":"evt_00112233445566778899aabbccddeeff","type":"flag.disabled","created_at":1764633600000,"project":"default","data":{"flag":"new-radio","by":"alice","by_kind":"key"}}
```

The signature is `v1,nlVX5ni1ao5q53EAyFVbM4vBWWT8pWQ5oaKXoC5YPic=`.

## 4. Answer, and drop what you have seen

- Answer with a 2xx within `timeout_seconds`. Do slow work after answering.
- Keep the IDs you have handled and drop a repeat: an event can arrive twice.
- Don't rely on order. A retried event can arrive after a later one; `created_at` says when it happened.
- A 408, 425, 429 or 5xx, a timeout or a lost connection is retried. Any other answer, a redirect included, fails the delivery at once.

## When something does not arrive

```sh
iof delivery list 1
```

It lists the latest deliveries of the endpoint with the ID 1, newest first: each one's state (`pending`, `delivered` or `failed`), attempts, the status your receiver answered, why it failed and when it is tried next. A `failed` delivery is not sent again, so read what you missed from the API. The server also writes each failed attempt on stderr.
