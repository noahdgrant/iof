# Plugin sources: install a signed plugin from where it is published

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all what a signature covers and whom a new install trusts |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | Not built yet. It extends [`plugins.rs`](../server/iof-server/src/plugins.rs) and [`api/plugins.rs`](../server/iof-server/src/api/plugins.rs) |
| Related | [Plugins design](plugins.md); [web UI design](ui.md); [server design](server.md) |

Approved by Noah Grant's decisions of 2026-12-09.

## Summary

An install admin installs a plugin from an `https` URL, from a repository's release or from an **index**, as well as from a file. The server downloads it, checks its SHA-256 checksum and its publisher's signature, and then installs it as the [plugins design](plugins.md) installs a file. A **publisher** is an Ed25519 key in [minisign](https://jedisct1.github.io/minisign/)'s format. A new install trusts IoF's key only; an install admin adds others after seeing their fingerprints. The signature also states the plugin's name and version, so one signed plugin can't pass as another or as a newer one. A file may be unsigned unless the install requires signatures. The server contacts a source only when it is asked to.

## Problem

A plugin published on GitHub has to be downloaded by hand and handed to the server, nothing says who made it, and there is no place to find one. The requirements ask for sources and required signatures (IOF-302 to IOF-314). A plugin runs inside the server that signs every flag set, so a download must be shown to be what its publisher made.

## Requirements

### Goals

- IOF-302, IOF-303: install from a URL and from a repository's release.
- IOF-304, IOF-309, IOF-310: signatures, whom to trust, and file installs.
- IOF-305: update on request.
- IOF-306 to IOF-308: indexes, the official one among them, with browse and search.
- IOF-311, IOF-312: install admin only, logged, in every operator tool.
- IOF-313: a server with no internet access works as before.
- IOF-314: releases sign the first-party plugins.

### Non-goals

- Sources that need credentials (IOF-315), forges other than GitHub (IOF-316) and unasked updates (IOF-317).
- Reviewing or vouching for what a plugin does. A signature says who published it. The [grant](plugins.md#the-grant) still bounds what it can do.
- A web service that hosts plugins. An index is files in a Git repository.

## Constraints

- The server ships as one program in an image with no shell and no `git`.
- No database connection is held while something is downloaded.
- Several copies of the server may run (IOF-243), so everything kept is in the database.

## Design

### Publishers and signatures

A publisher's key is a minisign public key: the base64 line of `minisign.pub`. Its **fingerprint** is the SHA-256 of its 32 key bytes in lowercase hex. The key ID inside minisign's format is chosen freely by whoever makes a key, so it identifies nothing.

A publisher signs a component with the standard tool, naming the plugin and its version in the trusted comment, which the signature covers:

```
minisign -S -s publisher.key -m iof-plugin-watch-1.2.0.wasm -t "iof-plugin name:watch version:1.2.0"
```

The server verifies in its own process with the [`minisign-verify`](https://github.com/jedisct1/rust-minisign-verify) crate. It accepts only prehashed signatures (`ED`, the default of current minisign). Both the signature and the global signature over the trusted comment must pass. The trusted comment must be exactly `iof-plugin name:<name> version:<semantic version>`. The name must be the one the component declares in `iof:plugin-needs`, and the version the one asked for, where a release or an index entry names one. A plugin installed under another name (`--as`) is signed under its declared name.

The trusted publishers are rows of a table, each with a name the install admin chooses and the key. The server tries the signature against the key whose key ID matches. `iof` names IoF's own key, which is built into the server and can be neither removed nor replaced; a new one comes with a new release.

Adding a publisher takes the name, the key and the fingerprint, and is refused when the fingerprint is not the key's. `iof publisher add <name> <key>` with no `--fingerprint` prints the fingerprint, changes nothing and exits non-zero; run again with it, it adds the key. The web UI's confirmation shows the fingerprint, and a `[[publishers]]` entry of the configuration file carries `name`, `key` and `fingerprint`. The publisher is where a person checks the fingerprint.

A removal outlasts the configuration file. The database remembers a removed key, and a `[[publishers]]` entry that still carries it, under any name, is skipped with a message on stderr naming the entry. Only an install admin adding the key through the API, `iof` or the web UI trusts it again.

Removing a publisher leaves its plugins installed and on or off as they were, shown as signed by an untrusted key. The answer names them. Their config entries still apply while unchanged, since nothing new is taken up.

### Sources

| Source | Written | Component | Checksum and signature |
|---|---|---|---|
| URL | `https://host/path/x.wasm` | that URL | the URL with `.sha256` and `.minisig` added |
| Release | `github:<owner>/<repo>@<version>` | the asset `iof-plugin-<name>-<version>.wasm` | the assets of that name with `.sha256` and `.minisig` added |
| Index | the index's name, the plugin and the version | the entry's source | the entry's |

A `.sha256` file is as `sha256sum` writes it, and only its first field is read.

A release is the one tagged `v<version>` or `<version>`. When it holds more than one plugin, the source names one: `github:<owner>/<repo>/<name>@<version>`, and without a name it is refused with the names.

A forge is one trait: given a repository, list its releases, each with its version and its assets' names and URLs. The first is GitHub's REST API without credentials. Tests give the server a fake one. Drafts and pre-releases are not listed.

### Downloading

- `https` only, redirects included, since a release asset redirects to another host. The server uses the machine's certificate roots.
- A component or companion file is read up to the server's `max_body_bytes`, the bound an uploaded file already has.
- An install is bounded by the request timeout. A connection failure, a 5xx or a rate limit is retried with a growing wait within it; anything else fails at once.
- Nothing is parsed or compiled until the checksum and the signature pass, apart from reading those two companion files.
- A refusal names the source and one reason: unreachable, checksum mismatch, missing signature, untrusted key (with its key ID) or bad signature. It never quotes what was downloaded.

After the checks the component goes through the install the plugins design has: the declaration, the maximum, `describe`, the name. The `plugins` table gains the source, the version, the publisher's key and the signature, and for an install from an index the index's name and the plugin's name in it. The version, key and signature are empty for an unsigned file.

### File installs

A file install may carry a signature (`--signature`, a second field in the web UI, `signature` in a `[[plugins]]` entry). One that is given must pass the checks above; it is never ignored. Without one the plugin is shown as **unsigned**. With `require_plugin_signatures = true` in the configuration file, a file install without one is refused. It is off by default, and turning it on stops nothing already installed.

### The configuration file

A `[[plugins]]` entry has `file` or `source`, one of the two. A `source` is a URL or a release, and may carry `sha256` to hold the download to a known file.

An entry takes up a component only when what it names has changed. The database keeps what each plugin's entry last applied, apart from what is installed: the `source` and `sha256`, or the checksum of the file. While the entry still says that, a start leaves the installed component alone and contacts no source, so an update or another later install stands. This also holds for `file` entries, which the plugins design compared with the installed component. A changed entry is downloaded or read, checked, and takes the plugin's place. So does an entry for a plugin that is not installed. An entry naming the source and `sha256` its plugin already came from is only recorded. What a URL serves may change without the server noticing; change the entry's URL or `sha256` to take it up.

An entry that can't be applied stops the server from starting, an unreachable source included. At start the server applies `[[publishers]]`, `[[plugin_indexes]]` and the setting before `[[plugins]]`.

### Upgrades

`iof plugin upgrade <name>` and the Upgrade button take the newest version of the plugin's source: the highest semantic version of the repository's releases, or, for an install from an index, of that index's entry for the plugin, whether its source is a URL or a release. An update is refused when the index has been removed or no longer lists it. A file or URL install has no versions and is not updated this way. The new component passes every check of an install, and also:

- it declares the same name;
- its version is higher than the installed one's;
- it is signed by the same publisher key, unless `--publisher <fingerprint>` names another trusted one, for a publisher that changes its key.

It then takes the old one's place as a new file from the configuration does: the grant, whether it is on, its storage and the settings the new one still describes are kept, and so is a limit an install admin gave. The new declared needs are checked against the maximum. A refusal changes nothing.

### Indexes

An index is a Git repository with one file for each plugin, `plugins/<name>.json`, which this schema describes:

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "type": "object",
  "additionalProperties": false,
  "required": ["name", "description", "publisher", "versions"],
  "properties": {
    "name": {"type": "string", "pattern": "^[A-Za-z0-9_-]+$"},
    "description": {"type": "string"},
    "publisher": {
      "type": "object",
      "additionalProperties": false,
      "required": ["name", "key"],
      "properties": {"name": {"type": "string"}, "key": {"type": "string"}}
    },
    "versions": {
      "type": "array",
      "minItems": 1,
      "items": {
        "type": "object",
        "additionalProperties": false,
        "required": ["version", "source", "sha256", "signature"],
        "properties": {
          "version": {"type": "string"},
          "source": {"type": "string", "pattern": "^(https://|github:)"},
          "sha256": {"type": "string", "pattern": "^[0-9a-f]{64}$"},
          "signature": {"type": "string"}
        }
      }
    }
  }
}
```

`name` is the file's name and the plugin's declared one. `signature` is the whole `.minisig` file. An entry's publisher key is information: installing from it still needs that key to be trusted, and the refusal gives the fingerprint to add.

The server reads an index with a shallow fetch over `https` into a temporary directory, using the [`gix`](https://github.com/GitoxideLabs/gitoxide) crate, and reads the files from the fetched commit without checking them out, so no link or hook in the repository acts on the server. The fetch is bounded by the request timeout and `max_body_bytes`. A file that does not match the schema is left out and reported; one index that fails is reported and the others are still listed.

**The official index** is the `iof-plugins` repository beside IoF's own, whose address is built into the server under the name `iof`. It also holds `SHA256SUMS`, over every file in `plugins/`, and `SHA256SUMS.minisig`, signed with IoF's key with the trusted comment `iof-index`. The server refuses the whole index when the signature fails, or a file is missing, added or altered. Its CI checks each entry against the schema, downloads each version and checks its checksum and signature, and signs the list when a change is merged. Its first entry is `rollout-schedules`.

**Other indexes** are not signed: each plugin in them still is. An install admin adds one by name and URL, and removes any, `iof` included, with `iof plugin index add` and `remove`, the web UI, or a `[[plugin_indexes]]` entry (`name` and `url`, or `name` and `remove = true`). Removing an entry from the file changes nothing, as for plugins. `iof plugin index add iof`, with no URL, puts the official one back.

As for publishers, what an install admin does through the API, `iof` or the web UI outlasts the file. The database remembers an index removed or added that way, and an entry that would undo it, one with `remove = true` included, is skipped with a message on stderr.

**Search and browse** read every index when asked. The server then records, for each installed plugin that came from an index, the newest version that index has and when it looked. The Plugins page shows that record, so opening it contacts nothing; the Browse tab and a **Check for updates** button look again.

### Operator API

Each route needs an install admin and ignores the `IoF-Project` header.

| Route | Does |
|---|---|
| `POST /v1/plugins` | As now with `component`, which may have a `signature`; or with `source`, or `index`, `plugin` and `version`. Each takes an optional `sha256` |
| `POST /v1/plugins/{name}/upgrade` | Upgrade, with an optional `publisher` fingerprint |
| `GET /v1/publishers`, `POST /v1/publishers`, `DELETE /v1/publishers/{name}` | List, trust, remove |
| `GET /v1/plugin-indexes`, `POST /v1/plugin-indexes`, `DELETE /v1/plugin-indexes/{name}` | List, add, remove |
| `GET /v1/plugin-catalog?q=` | Search every index, and record newer versions |

`iof plugin install` takes a file, a source, or `<index>/<plugin>@<version>`. A file that exists wins over the last form. `iof` gains `plugin upgrade`, `plugin search`, `plugin index` and `publisher`. The Rust client and the MCP server gain each route (IOF-312). The web UI's Plugins page gains a source field, a Browse tab and the publishers and indexes. `GET /v1/plugins` adds each plugin's source, version, publisher and fingerprint or `unsigned`, whether its key is still trusted, and the newest version seen.

The install's change log gains `add_publisher`, `remove_publisher`, `add_plugin_index`, `remove_plugin_index` and `set_require_plugin_signatures`. `install_plugin` and `upgrade_plugin` gain the source, version and publisher's fingerprint beside the checksum (IOF-311).

### Releases

`scripts/release-plugins.sh` writes `.minisig` beside each component and checksum, and the release workflow uploads all three. The secret key is a secret of the release workflow, and the public key is a file in the server's source. The owner makes the pair once, before the first signed release.

## Alternatives considered

- **Sigstore** (keyless signatures): no key to keep, but verifying needs its trust root and log, and the owner chose offline verification.
- **Signify, GPG or a format of our own:** minisign is a small, documented Ed25519 format with a tool publishers can already install.
- **Signing the component bytes only:** an old, flawed version could be served as the newest, or another plugin of the same publisher in its place.
- **A signature inside the component:** one file to carry, but signing would need a tool of our own.
- **The checksum alone:** it comes from the same place as the file, so whoever replaces one replaces both. It is kept to tell a damaged download from a forged one.
- **An HTTP API or one JSON file as an index:** a service to run, or one file every publisher edits. A Git repository takes changes by pull request.
- **Running `git`:** the image has none, and a program would be given an address from outside.
- **Reading indexes on a timer:** a server that calls out unasked, and one copy would have to own the timer.
- **Signing every index:** it would make every company that lists its own plugins keep a second kind of signature, and what is installed is checked anyway.

## Failure modes and risks

| Failure | Effect | Handling |
|---|---|---|
| A source or forge is down or rate limits | The install or update is refused | Retried within the request; the refusal says it was unreachable. Install from a file |
| A source in the configuration file is down at a first start | The server does not start | As any entry that can't be applied. Once installed, restarts need no network |
| A publisher's key is stolen | A forged plugin passes as theirs, if the thief can also serve it | Remove the publisher, turn off its plugins |
| IoF's key is stolen | The same, for every install | A release with a new key. Removing the official index stops reading from it |
| An old copy of an index is served | Newer versions are not seen | Updates never go to a lower version |
| A publisher loses its key | Its plugins can't be updated under it | `--publisher` with the new key, once trusted |

## Security

What is downloaded is untrusted until its signature passes, and a signed plugin is still untrusted code, held to its grant by the sandbox. Names and descriptions from an index lose control characters, are cut short and are escaped on pages, as a plugin's own are. A source's address comes from an install admin or from an index: the server sends no credential with a request, accepts only `https`, and returns nothing of an answer that fails the checks, so an index entry that points inside the operator's network learns nothing. The official index being signed protects its list from whoever can write to the repository without the key; the key in the index's CI is as sensitive as the one in IoF's release.

## Validation

No test reaches the internet. Server tests use a local HTTPS server, a fake forge and local index repositories, with keys made for the test in place of IoF's: each source, each refusal of IOF-302 and IOF-304, updates and their refusals, an update of an index entry whose source is a URL, trust and removal, the setting, the configuration file across restarts, and a server whose sources are all unreachable. `iof`, web UI, Rust client and MCP tests cover each action. A script test signs with a test key and verifies.

Three restarts with an unchanged configuration file have their own tests. A publisher or index removed through the API stays removed. An index added back through the API stays despite its `remove = true` entry. After an update, the updated version stays, and the server starts with the source unreachable and sends it nothing.

## Rollout and back-out

Built in three steps: URLs with signatures and publishers, then releases and updates, then indexes. A migration adds the columns and two tables, for publishers and indexes. A plugin installed before it is shown as unsigned. Backing out is installing from files; an older server needs the database restored from before the upgrade.

## Open questions

None.

## References

- [minisign](https://jedisct1.github.io/minisign/)
- [GitHub REST API: releases](https://docs.github.com/en/rest/releases/releases)
