+++
title = "Signed flag sets, and who holds the key"
date = 2026-12-08
description = "What a device checks before it changes a flag, where the signing key can live, and who may ask for a change."
draft = true
+++

A feature flag is a remote switch for code in your firmware. Whoever can work the switch can change what your devices do. And in IoF (Internet of Flags) a flag set reaches a device through your own device server, over links IoF doesn't control.

So the device doesn't trust the path. IoF signs each **flag set**, which is the flag states for one device, and the device acts on none it can't verify. The connector in your device server only carries bytes.

```mermaid
flowchart LR
    O[Operator] -- API key --> I[IoF server]
    I <--> K[Key file or signing service]
    I -- signed flag set --> C[Connector]
    C -- signed flag set --> D[Device: verifies]
```

## What the device checks

A flag set is a [COSE_Sign1](https://www.rfc-editor.org/rfc/rfc9052) message, signed with ECDSA P-256 and SHA-256. The device reads only the envelope until the signature has passed. Then it reads what was signed. It checks, in this order:

1. **The signature.** The envelope names a key ID. That must be a public key built into this firmware, and the signature must verify with it. The signature also covers the fixed string `iof-flag-set`, so something else you signed with the same key doesn't pass as a flag set.
2. **The protocol version.** The device must read that major version.
3. **The device ID.** A set signed for another device is refused.
4. **The set number.** A number lower than the one the device holds is refused, so an old set can't be replayed to undo a newer one.
5. **The size.** The set must fit the storage your firmware gave the agent.

A set that is malformed anywhere is refused too. Only a set that passes is stored, whole, and only then does any flag change. A refused set changes no flag, and the device reports why. When it refused the set IoF has for it now, `iof device show` shows the reason. A refusal of some other set, such as a replayed old one or one signed for another device, isn't shown. A refusal on signature looks like this:

```json
"refusal": { "set": 1796731200000, "reason": "signature" }
```

A device doesn't trust a number inside a set whose signature failed, so its report names no set. IoF notes the refusal against the set it is offering, and goes on offering it. So junk sent to a device can't make IoF stop offering its set. Forged reports are another matter: see the limits below. The [protocol design](../../design/protocol.md) has the messages and the rules.

At each start, the agent verifies the set it has stored again. The checking itself is your platform's P-256 verify. The Zephyr package uses PSA Crypto. If you fill in the platform struct for your own chip, the signature check is one of the things you [supply](../../design/platforms.md).

## The keys in firmware

The firmware holds public keys, each with the ID the operator gave it, as a [`struct iof_key`](../../agent/core/include/iof/key.h):

```c
/* key1_point and key2_point are 65 bytes each: uncompressed P-256 points. */
static const struct iof_key keys[] = {
    { .id = 1, .point = key1_point },
    { .id = 2, .point = key2_point },
};
```

A device holding two keys accepts a set signed with either. That is how you rotate: ship firmware that holds the old key and the new one, then move the signer to the new one. Devices report the key IDs they hold, and IoF signs for each device with the newest key that its signer offers and the device has reported.

A signing service can offer both keys, so each device gets one it holds. A key file holds one key. Change it only once your devices run the new firmware, because a device that doesn't hold the file's key gets no set, not even one that disables a flag. There is no way to replace a key without a firmware update.

The private half stays on your side. You choose where.

## A key file

You supply a P-256 private key in a PEM file. This is the shortest setup:

```toml
[signer]
kind = "file"
path = "/etc/iof/signing-key.pem"
key_id = 1
```

The server refuses to start if anyone but the file's owner can read it. The [install guide](../../docs/install.md) makes the key and prints its public half for the firmware.

The limit is plain: whoever controls the server host controls the key. Keep an offline copy too. If the key is lost, no device accepts a new set until it runs firmware with a new public key.

## A signing service you run

If your keys live in a key service, or on a host IoF shouldn't be on, put a small service in front of them. IoF asks it to sign, and the private key never reaches IoF:

```toml
[signer]
kind = "service"
url = "https://signer.example.net"
credential_file = "/etc/iof/signer-credential"
timeout_ms = 5000   # an example; you choose, and there is no default
```

Your service answers two calls, both with the bearer credential from that file:

```text
GET  {url}/keys  -> {"keys": [{"id": 1}, {"id": 2}]}
POST {url}/sign     {"key_id": 2, "bytes": "<base64>"}
                 -> {"signature": "<base64, 64 bytes>"}
```

The signature is raw ECDSA P-256 over those bytes, with SHA-256. IoF requires an `https` URL, and refuses a credential file others can read. The [server design](../../design/server.md) is the contract.

Know what this buys. A thief of the IoF host gets no copy of the key. But while they hold the host and the credential, they can ask your service to sign. The service sees every payload it is asked to sign, so it can log them or apply rules of its own.

Two more things to plan for:

- **When the service is down,** IoF still serves the sets it has already signed. New changes wait, **disabling a flag included**.
- **When the service signs with the wrong private key,** the device is what catches it. It refuses the set, and you see the reason `signature`.

## Who can ask for a change

A signature proves that a set came through your signer. It says nothing about who asked IoF for the change. That is the API's job.

Every request needs a key, or a person signed in to the web UI through your OIDC provider. IoF shows a key once and stores only its fingerprint. You can revoke it. Give each person their own, and `iof change-log show` says who changed what.

A **connector key** reaches the check-in call and nothing else. Taking over a connector doesn't let anyone create or change a flag.

Every other key and person has one **level** in each project: viewer, member or project admin. A viewer reads. A member creates flags and changes only the flags it, or one of its teams, owns. A project admin does everything in the project. A system admin is a project admin in every project and manages the server. For example, a key for a script that rolls out one team's flag:

```sh
iof key create ci member
iof flag own new-filter key 3   # 3 stands for the ID of the key just made
```

That key sets, disables and retries `new-filter`. It can't touch a flag it doesn't own, or change a group, a device's values or who has access. A refusal says what was needed:

```text
this needs ownership of the flag "other-flag", and the key "ci" is a member, who changes only the flags they or their teams own
```

Nobody gives more than project admin within a project. The [access levels design](../../design/roles.md) lists what each level may do on each route.

## What signing doesn't do

- **Hide anything.** A flag set is signed, not encrypted. Whoever can read it sees your flag names.
- **Sign reports.** The server trusts the connector's word on what a device is running. Anyone who can forge a report, in a connector or on a device link your device server doesn't authenticate, can make IoF show a false state. They can also make it believe a set arrived, or was refused, and stop offering that set, even one that disables a flag.
- **Force delivery.** Whoever controls the device server or a connector can delay or drop a set, even one that disables a flag.
- **Survive a stolen signing key.** IoF has no way to detect one. The thief can sign sets for any device they can reach, until you ship firmware without that key.
- **Remember after a factory reset.** A device that has lost its held set number accepts any validly signed set for its ID, even an old one.
- **Protect against a stolen admin key.** It controls every flag. What it can do is still bounded by the behaviour already in your firmware.

Each design says what it defends against and who it trusts:

- [Protocol security](../../design/protocol.md#security): the signature, the keys and the path to the device.
- [Server security](../../design/server.md#security): the signing key and API keys.
- [Agent security](../../design/agent.md#security): bytes from the network, and what is kept in flash.
- [Access levels security](../../design/roles.md#security): what a member's key can't reach.
- [Web UI security](../../design/ui.md#security): sign-in and sessions.

To report a vulnerability, follow the [security policy](../../SECURITY.md).

## Try it

The [quickstart](../../docs/quickstart.md) runs a server and a simulated device on your own machine, and turns a flag on with a signed flag set. It needs no hardware. Its keys are for trying IoF only.
