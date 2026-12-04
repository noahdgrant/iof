# Make a release

IoF has one version for the whole repository: the server, the `iof` command, the conformance suite, the Leshan connector and the MQTT example connector all carry it, and a release tag `vX.Y.Z` names it. [release-please](https://github.com/googleapis/release-please) writes the version and the changelog. A person decides when to release by merging a change request.

## How a release is made

1. Merge change requests into `main` as usual. Their squashed titles are Conventional Commits, and release-please reads them.
2. On each push to `main`, the `Release` workflow (`.github/workflows/release.yml`) opens or updates one change request, titled like `chore(main): release X.Y.Z`, on a branch named `release-please--branches--main`. It holds the next version in every manifest and the new section of `CHANGELOG.md`. Before 1.0, a `feat` or a breaking change (`!` or a `BREAKING CHANGE` footer) raises the minor version, and a fix or another listed change the patch version.
3. Review it. Do not edit it: release-please rewrites it on each push. To release a version of your choice, put a `Release-As: X.Y.Z` footer on a commit to `main`.
4. Merge it. The same workflow run makes a draft release with the changelog as its notes and the tag `vX.Y.Z`, then runs the release steps for that tag: every earlier release's connector tests against this server, the binaries, the server image and the agent's flash and RAM in the release notes. When they all pass, it publishes the release.

If a release step fails, the release stays a draft with its tag. When the failure passes on its own, such as a runner or a network fault, re-run the failed jobs of that workflow run. When that is no longer possible, run the `Release` workflow by hand (Actions, Run workflow) with the tag: it runs the release steps for that tag again and publishes the release, unless you clear `publish`. When the tagged tree itself fails, fix it on `main`, release the next version, and delete the draft.

The change request is opened in a job of its own, `Release change request`, which no release step waits for. If it fails, such as when `RELEASE_PLEASE_TOKEN` has expired, the release still goes out; renew the token and re-run that job.

## What the changelog lists

Features, fixes, performance changes, reverts, refactors and documentation, each under a heading of its own. Changes of type `test`, `ci`, `build`, `style` and `chore` are left out. `release-please-config.json` sets the list.

## Where the version is written

`.release-please-manifest.json` holds the current version. The `extra-files` of `release-please-config.json` name every place a release writes it: the `Cargo.toml` and `Cargo.lock` entries of each Rust package and the Leshan connector's `pom.xml`. `scripts/check-release-version.py`, run by `scripts/check.sh`, fails when a manifest carries another version or is missing from that list, so a new package must be added there.

## The token

The change request is opened with the `RELEASE_PLEASE_TOKEN` secret, a person's or a GitHub app's token with write access to contents and pull requests. GitHub starts no workflow for a change made with the workflow's own token, so without the secret the required checks would never run on the change request. The `Closes a unit` check skips it by its branch.

The release and its tag are made with the workflow's own token, so the tag starts no second run of the workflow.

## A release by hand

Pushing a `v*` tag still releases as before: its own run of the `Release` workflow makes the release, if none exists, and runs the same steps. A release that exists for the tag stays a draft or public as it is. release-please then takes that release as the latest. Set the manifests and `.release-please-manifest.json` to the tag's version first, or `scripts/check-release-version.py` and the next release change request will disagree with it.
