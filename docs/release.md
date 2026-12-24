# Make a release

IoF has one version for the whole repository: the server, the `iof` command (package `iof-cli`), the Rust client for the operator API (`iof-client`), the conformance suite, the Leshan connector, the MQTT connector and the ESP-IDF component all carry it, and a release tag `vX.Y.Z` names it. [release-please](https://github.com/googleapis/release-please) writes the version and the changelog. A person decides when to release by merging a change request.

## How a release is made

1. Merge change requests into `main` as usual. Their squashed titles are Conventional Commits, and release-please reads them.
2. On each push to `main`, the `Release` workflow (`.github/workflows/release.yml`) opens or updates one change request, titled like `chore(main): release X.Y.Z`, on a branch named `release-please--branches--main`. It holds the next version in every manifest and the new section of `CHANGELOG.md`. Before 1.0, a `feat` or a breaking change (`!` or a `BREAKING CHANGE` footer) raises the minor version, and a fix or another listed change the patch version.
3. Review it. Of its checks only the quick jobs run, among them the docs part, which fails when the release leaves a pinned version behind, such as a link of a skill (`scripts/check-skills.py`): it changes only versions and the changelog, and the merge runs every check on `main` and then the release steps. Do not edit it: release-please rewrites it on each push. To release a version of your choice, put a `Release-As: X.Y.Z` footer on a commit to `main`.
4. Merge it. The same workflow run makes a draft release with the changelog as its notes and the tag `vX.Y.Z`, waits until every check has passed on `main` for that commit, and runs the release steps for that tag: every earlier release's connector tests against this server, the binaries, the server image, and in the release notes the size of a flag set, for every platform the agent's flash and RAM, the time to check a signature and the flash writes a day, and the server's results under the [load harness](load.md) for the release scenario on one copy on SQLite and three copies on PostgreSQL. A platform that was not measured, or a load measure missing or a check-in failed, fails the release, and so does the load harness's [capacity gate](load.md#the-capacity-gate), unless three PostgreSQL copies answer 1.5 times the check-ins a second of one. When they all pass, it publishes the Rust packages to crates.io, the Leshan connector to Maven Central and the ESP-IDF component to the ESP Component Registry, and then the release.

If a release step fails, the release stays a draft with its tag. When the failure passes on its own, such as a runner or a network fault, re-run the failed jobs of that workflow run. When that is no longer possible, run the `Release` workflow by hand (Actions, Run workflow) with the tag: it runs the release steps for that tag again and publishes the release, unless you clear `publish`. When the tagged tree itself fails, fix it on `main`, release the next version, and delete the draft.

The change request is opened in a job of its own, `Release change request`, which no release step waits for. If it fails, such as when `RELEASE_PLEASE_TOKEN` has expired, the release still goes out; renew the token and re-run that job.

## What goes to the release as plugins

The `Plugins` job builds the plugins that ship with IoF for WebAssembly, rollout schedules and lookup, and attaches each one's `iof-plugin-<name>-<version>.wasm`, its `.sha256` and its `.minisig` to the release, which a system admin installs as the [plugin guide](plugins.md#rollout-schedules) and the [lookup guide](lookup.md) say. `scripts/release-plugins.sh` builds and packs them into `dist/`, and with `--sign` signs them. The job runs these as two steps, and only the second has the secret key, since a build runs its dependencies' code. `scripts/test-release-plugins.sh`, run by the `packages` part of the checks, tests that script with a key of its own. The publishing steps wait for this job.

The signature is made with IoF's publisher key. Its public half is built into the server from `server/iof-server/iof-publisher.pub`, and the job fails when a signature would not pass with it. To set the key up, once: run `minisign -G -p server/iof-server/iof-publisher.pub -s <a file outside the repository>`, commit the public key, and set these repository secrets (Settings, Secrets and variables, Actions):

- `IOF_PUBLISHER_SECRET_KEY`: the whole secret key file.
- `IOF_PUBLISHER_PASSWORD`: its password. Leave it out for a key made with `-W`, which has none.

While the public key file is empty and no secret is set, the plugin goes out unsigned. Once the public key is committed, the job fails without the secret key.

## What goes to crates.io

The `Crates` job publishes eleven Rust packages at the release's version, each after the packages it depends on: `iof-protocol`, `iof-guides`, `iof-plugin-actions`, `iof-mcp`, `iof-plugin`, `iof-server`, `iof-client`, `iof-cli`, `iof-conformance`, `iof-agent-sys` and `iof-agent`. An operator then gets the `iof` command with `cargo install iof-cli`, an operator's own Rust tools the API's client with `cargo add iof-client`, and an integrator the conformance suite with `cargo install iof-conformance`, and a Rust firmware developer the agent with `cargo add iof-agent`, and a plugin author the interface's Rust crate with `cargo add iof-plugin`. The package of the `iof` command is `iof-cli` because the crate name `iof` belongs to another project on crates.io.

It runs after every other release step has passed and before the release is published, and only when the release is to be published: a version on crates.io can be yanked but never deleted. `scripts/publish-crates.sh` skips a package whose version crates.io has already, so a repeated run publishes only what an earlier one did not. `scripts/check.sh` runs `cargo publish --dry-run` for the server's packages and the agent's, and `cargo package` for the conformance suite, so a change that would stop them publishing fails the checks.

Without the `CARGO_REGISTRY_TOKEN` secret, the job publishes nothing, leaves a notice in the run's summary and passes, and the release goes out without its packages. To publish them once the secret exists, run the `Release` workflow by hand with that release's tag and `publish` ticked.

## What goes to Maven Central

The `Maven Central` job publishes the Leshan connector, its jar, sources and javadoc signed with a GPG key, as `io.github.noahdgrant:iof-connector-leshan` at the release's version. It runs at the same point as the `Crates` job, after every other release step and before the release is published, and only when the release is to be published: a version on Maven Central can never be deleted. `scripts/publish-maven.sh` skips a version Maven Central already has. The `release` profile of `connectors/lwm2m-leshan/pom.xml` adds the sources, the javadoc, the signatures and the upload; a plain build leaves it off.

The job has two steps. `scripts/prefetch-maven.sh --release` downloads everything Maven uses, without the secrets. `scripts/publish-maven.sh` then has the secrets and downloads nothing. In both, every plugin, dependency and POM must have the checksum that `connectors/lwm2m-leshan/.mvn/checksums/checksums.sha256` records, or the job fails before anything is signed. After a change of a plugin's version, record them again as [How to run](agents/how-to-run.md) says under Maven's checksums. `scripts/check.sh lwm2m-leshan` runs the whole publish with a key of its own against a server on the machine.

Without any of the four secrets below, the job publishes nothing, leaves a notice in the run's summary and passes, and the release goes out without the connector on Maven Central. To publish it once they exist, run the `Release` workflow by hand with that release's tag and `publish` ticked.

To set them up, sign in to the [Central Portal](https://central.sonatype.com) with the GitHub account that owns the repository, which verifies the namespace `io.github.noahdgrant`, and make a user token there. Make a GPG key for signing, publish its public half to a key server such as `keyserver.ubuntu.com`, and export the private half with `gpg --armor --export-secret-keys <key id>`. Set these repository secrets (Settings, Secrets and variables, Actions):

- `MAVEN_CENTRAL_USERNAME` and `MAVEN_CENTRAL_PASSWORD`: the user token's two halves.
- `MAVEN_GPG_PRIVATE_KEY`: the exported private key.
- `MAVEN_GPG_PASSPHRASE`: its passphrase.

## What goes to the ESP Component Registry

The `ESP Component Registry` job uploads the ESP-IDF component as [`noahdgrant/iof`](https://components.espressif.com/components/noahdgrant/iof) at the release's version, at the same point as the `Crates` job and only when the release is to be published. `scripts/pack-esp-idf-component.sh` packs the component with the sources it builds from elsewhere under `agent/`, and `scripts/check-esp-idf.sh` builds an app against that package, so a missing file fails the checks. A version the registry already has passes, so a repeated run is safe.

It needs the `IDF_COMPONENT_API_TOKEN` secret. To get it, sign in to the [ESP Component Registry](https://components.espressif.com) with the GitHub account that owns the repository, which gives the namespace `noahdgrant`, make an API token with write access under Tokens in your account menu, and set it as a repository secret of that name (Settings, Secrets and variables, Actions). Without it, the job uploads nothing, leaves a notice in the run's summary and passes, and the release goes out; to upload once the secret exists, run the `Release` workflow by hand with that release's tag and `publish` ticked. When a token expires, the job fails and the release stays a draft; renew the token and re-run that job.

## What the changelog lists

Features, fixes, performance changes and reverts, each under a heading of its own: release-please's own list. Every other type, such as `docs` and `refactor`, is left out, unless the change is breaking. Mark a breaking change of any type with `!` in its title, a refactor that renames something people use too, or the notes do not say it.

## Where the version is written

`.release-please-manifest.json` holds the current version. The `extra-files` of `release-please-config.json` name every place a release writes it: the `Cargo.toml` and `Cargo.lock` entries of each Rust package, including the version of each dependency on another IoF package, the Leshan connector's `pom.xml` and the ESP-IDF component's `idf_component.yml`. `scripts/check-release-version.py`, run by `scripts/check.sh`, fails when a manifest carries another version or is missing from that list, so a new package must be added there.

## The token

The change request is opened with the `RELEASE_PLEASE_TOKEN` secret, a person's or a GitHub app's token with write access to contents and pull requests. GitHub starts no workflow for a change made with the workflow's own token, so without the secret the required checks would never run on the change request. The `Closes a unit` check skips it by its branch.

The release and its tag are made with the workflow's own token, so the tag starts no second run of the workflow.

The packages are published to crates.io with the `CARGO_REGISTRY_TOKEN` secret, a crates.io API token with the scopes `publish-new` and `publish-update`. To make or renew it, sign in to crates.io as an owner of the packages, open Account Settings, then API Tokens, make a token with those two scopes, and set it as the repository secret `CARGO_REGISTRY_TOKEN` (Settings, Secrets and variables, Actions). Once the packages exist, you can limit the token to the crates `iof-protocol`, `iof-guides`, `iof-plugin-actions`, `iof-mcp`, `iof-plugin`, `iof-server`, `iof-client`, `iof-cli`, `iof-conformance`, `iof-agent-sys` and `iof-agent`. When a token expires, the `Crates` job fails and the release stays a draft; renew the token and re-run that job.

## A release by hand

Pushing a `v*` tag to a commit of `main` still releases as before, once every check has passed on that commit: its own run of the `Release` workflow makes the release, if none exists, and runs the same steps. A release that exists for the tag stays a draft or public as it is. Its packages are not published to crates.io, Maven Central or the ESP Component Registry; run the `Release` workflow by hand with the tag and `publish` ticked to publish them and the release. release-please then takes that release as the latest. Set the manifests and `.release-please-manifest.json` to the tag's version first, or `scripts/check-release-version.py` and the next release change request will disagree with it.

## Re-record the README's recording

The README shows a recording of the [quickstart](quickstart.md), `docs/assets/quickstart.gif`. Record it again after a change to a command in the quickstart, or to what `iof` or the sample prints, and look over those before you merge a release change request. A release makes no recording of its own.

```sh
scripts/record-quickstart.sh
```

It needs what the quickstart needs, `python3`, and Docker's socket at `/var/run/docker.sock`. Open the GIF to check it, then commit it with `docs/assets/quickstart.tape`, the tape it was recorded from. The docs part fails while that tape differs from the one the quickstart's commands make now.

The script starts a fresh quickstart under a Compose project of its own, and records it with [VHS](https://github.com/charmbracelet/vhs): the device's log above, and below it the quickstart's `iof` commands up to the device's report. `scripts/quickstart-tape.py` takes the commands from the quickstart, and what to wait for from its `guide-test` markers, so a changed command needs no change to the script. The one thing it adds is a `grep` after `iof device show`, which keeps the report to the lines the quickstart points at. If a step does not show what the quickstart says, the script fails and leaves the recording as it was.
