# Server: a command of its own writes a new install's configuration and signing key

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-15 |
| Author | Noah Grant |
| Design | [server design](../../server.md#a-new-install) |
| Requirements | IOF-39, IOF-56 |

## Decision

`iof-server configure` writes the configuration file and the file signer's key, and nothing else. `init` stays as it was: it reads that configuration and creates the database and the first operator key. The install guide and the container instructions run `configure`, then `init`.

- **Flags only, no prompts.** Every value is a flag. A value whose wrong default would be unsafe, such as `key_id` or the database, has no default: a missing one stops the command, names the flag and writes nothing.
- **It overwrites nothing.** Run again with the same values, it changes nothing and says so. Any other file at either path stops it.
- **It never runs by itself.** The server does not make a key as it starts.
- **The public half on stdout.** It prints the 65 bytes `struct iof_key`'s `point` takes, with the `key_id`, as C source, and says to keep an offline copy of the private key.

## Why

Before it, the operator wrote both files by hand from the install guide, with `openssl` for the key and a heredoc for the configuration. A key made silently at start could be lost with a volume, and then devices reject every set until they run firmware that trusts another key, so making it is a step the operator takes and sees.

## Alternatives

- **`init` writes them too.** One command fewer, but `init` also runs on an install that already has its configuration, after the last admin key is revoked, and a second purpose would blur when it may write files.
- **Prompts for each value.** Friendlier at a terminal, but a container or a script has none, and the flags are what the guides show.
- **A default for each value.** Each depends on the fleet: a wrong `key_id` or database is unsafe, so there are none.
