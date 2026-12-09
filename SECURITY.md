# Security policy

## Report a vulnerability

Report it privately with GitHub's private vulnerability reporting: [report a vulnerability](https://github.com/noahdgrant/iof/security/advisories/new). Do not open a public issue, discussion or pull request for it.

Say which version or commit you used, which part of IoF it is in, how to reproduce it and what it lets someone do. Leave out real signing keys, API keys and device IDs.

## Which releases get fixes

Before 1.0, only the [latest release](https://github.com/noahdgrant/iof/releases/latest) gets fixes. A fix comes in a new release, not as a patch to an earlier one.

## What signing and the plugin sandbox protect against

IoF signs each flag set, and a device verifies it before it changes anything. The server runs plugins in a sandbox. The designs say what that stops, what it does not stop and who is trusted:

- [Protocol design, security](design/protocol/v1.2.md#security): the signature, the keys and the threats, from the server to the device.
- [Server design, security](design/server/v1.10.md#security): the signing key and the API keys.
- [Plugins design, security](design/plugins/v1.2.md#security): what a plugin can reach, and what the sandbox does not bound.
- [Agent design, security](design/agent/v1.4.md#security): how a device handles bytes from the network, and what it keeps in flash.

A limit that a design already accepts is not a new vulnerability. Do report code that does worse than its design says, or a threat the designs miss.
