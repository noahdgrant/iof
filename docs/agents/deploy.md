# Deploy

How IoF is published, how to tell that it worked, and how to go back. Read by `ns-sdlc-release` and by the hook of `ns`. [Make a release](../release.md) is the owner's guide: how to set up each secret, and what to do when a release step fails.

A session does not publish or take back anything. Only the owner does. The website is the one exception: it goes out with every merge.

`(not proven)` below a command means that it has not worked yet. Take the mark away once it has.

## Where it goes

Every channel but the website carries the one version of the repository.

| Channel | What goes there | Who may authorize it |
| --- | --- | --- |
| GitHub Releases | The tag, the changelog, the `iof-server` and `iof` binaries and the plugins | The owner, Noah Grant, never a session |
| GHCR, GitHub's container registry | `ghcr.io/noahdgrant/iof` at the version; `ghcr.io/noahdgrant/iof-demo` at the version and `latest` | The owner, never a session |
| crates.io | The packages `scripts/publish-crates.sh` lists | The owner, never a session |
| Maven Central | `io.github.noahdgrant:iof-connector-leshan` | The owner, never a session |
| ESP Component Registry | `noahdgrant/iof` | The owner, never a session |
| GitHub Pages | The website, <https://noahdgrant.github.io/iof/> | Whoever may merge the pull request that changes it |

## Deploy

### A release

release-please keeps one pull request open, `chore(main): release <version>`, from the branch `release-please--branches--main`. The owner merging it is the release: the same run of `.github/workflows/release.yml` makes the tag and a draft release, and then releases that tag. Two other things start the release steps: a `v*` tag that is pushed, and a run of that workflow by hand.

Merging any other pull request releases nothing. It only updates the open one.

A session never:

- merges, approves or edits that pull request;
- makes, moves, pushes or deletes a release tag;
- runs the `Release` workflow by hand, or re-runs a run of it that has a tag to release;
- makes, edits or deletes a GitHub release or its files, or an image on GHCR;
- runs a publish script, or publishes, yanks or deletes a package;
- changes a version, `CHANGELOG.md` or `.release-please-manifest.json`, which release-please writes;
- sets or reads out a secret.

What each channel needs, in the order the workflow gets to them:

| Channel | Job | Needs |
| --- | --- | --- |
| GitHub Releases, the files | `Build`, `Plugins` | The workflow's own token. `IOF_PUBLISHER_SECRET_KEY` and `IOF_PUBLISHER_PASSWORD` sign the plugins |
| GHCR | `Build`, `Image` | The workflow's own token |
| crates.io | `Crates` | `CARGO_REGISTRY_TOKEN` |
| Maven Central | `Maven Central` | `MAVEN_CENTRAL_USERNAME`, `MAVEN_CENTRAL_PASSWORD`, `MAVEN_GPG_PRIVATE_KEY`, `MAVEN_GPG_PASSPHRASE` |
| ESP Component Registry | `ESP Component Registry` | `IDF_COMPONENT_API_TOKEN` |
| GitHub Releases, no longer a draft | `Publish` | The workflow's own token |

Without its secrets, the job of a package registry publishes nothing, leaves a notice and is green. `gh secret list` shows which secrets are set, by name alone. `RELEASE_PLEASE_TOKEN` is only for the release pull request, so that its checks run.

### The website

Each push to `main` runs `.github/workflows/site.yml`, which builds the website, checks it and deploys it to GitHub Pages. It needs no secret, only the repository's Pages setting, source GitHub Actions. It has no run by hand.

## Healthy

A green run does not show that a package went out, so look at each channel. `<version>` is `0.5.0`, say, and its tag `v0.5.0`.

The release: its tag, `false` for a draft, and the archives of `iof` for `x86_64` and `aarch64` and a `.wasm` for each plugin, each with its `.sha256`.

```sh
gh release view --json tagName,isDraft,assets --jq '.tagName, .isDraft, .assets[].name'
```

The images: each shows `linux/amd64` and `linux/arm64`, and `latest` has the digest of the version.

```sh
docker buildx imagetools inspect ghcr.io/noahdgrant/iof:<version>
docker buildx imagetools inspect ghcr.io/noahdgrant/iof-demo:<version>
docker buildx imagetools inspect ghcr.io/noahdgrant/iof-demo:latest
```

crates.io: the new version, for each package the script lists.

```sh
cargo info iof-cli --registry crates-io
```
(not proven)

Maven Central: status 200. A new version can take a while to show.

```sh
curl -sSI https://repo1.maven.org/maven2/io/github/noahdgrant/iof-connector-leshan/<version>/iof-connector-leshan-<version>.pom
```
(not proven)

The ESP Component Registry: the new version is among the component's versions.

```sh
curl -fsS https://components.espressif.com/api/components/noahdgrant/iof
```
(not proven)

The website: the newest run is of the commit at the top of `main` and is green, and the address answers 200.

```sh
gh run list --workflow site.yml --branch main --limit 1
curl -sSI https://noahdgrant.github.io/iof/
```

## Roll back

For a release there is no way back that reaches what people have installed, and firmware in the field needs an update of its own. The fix is the next release. Only the owner runs what the table names.

| Channel | Can it be undone? |
| --- | --- |
| GitHub Releases | In part. A release, its files and its tag can be deleted, or an earlier one marked latest, `gh release edit <tag> --latest` (not proven). Copies people downloaded stay |
| GHCR | In part. An image can be deleted in the package's settings, and `iof-demo:latest` pointed at an earlier version (not proven). Copies people pulled stay |
| crates.io | No. A version cannot be deleted or replaced. `cargo yank` only keeps new projects from picking it (not proven) |
| Maven Central | No. A version can never be deleted or replaced |
| ESP Component Registry | No. A version can be yanked or deleted, but its number is never used again (not proven) |
| GitHub Pages | Yes. Revert the commit on `main` with a pull request like any other, and its merge deploys the website again |

An operator who goes back to an earlier server must restore a backup, since migrations only go forward ([Back up and upgrade](../install.md#back-up-and-upgrade)).

What is checked before the release instead: nothing is attached until every check has passed on the tag's commit and every earlier release's connector tests pass against this server. The package registries wait for the images, the measurements on every platform and the load test as well. So most failures leave a draft with a tag and no package out. The images are the exception: they wait for neither the measurements nor the load test, so a release that fails there has already put its version on GHCR and moved `iof-demo:latest`, even in a run by hand with `publish` cleared. The three registries publish side by side, so one can have the version when another failed. The publish scripts skip or accept a version that is there already, so the owner can run the release again.

## Guarded commands

A session runs none of these, as the page says above. A hook of `ns` stops one that is about to run by mistake: the harness asks first, and only the owner may say yes. Where nobody can be asked, the command is refused. The hook knows a command by its text alone, and of other tools only one that merges a pull request, so it does not see what a script or another tool runs, nor every other spelling of a command. This page forbids those just the same.

`gh run rerun` is not on the list, since its text does not say which workflow it re-runs, and re-running a failed check is fine. Look at the run first: one of `Release` that has a tag is the owner's.

A `gh api` call that makes, edits or deletes a release is not on it either, since that line would ask at every read of the releases too. Such a call is the owner's.

Some harmless commands are asked about too: `cargo publish --dry-run`, for which `scripts/check.sh packages` is the way, a `git tag` that only reads but names a whole version, and a `gh api` call that only lists images or reads `git/refs`.

One to a line: how the command starts, with `*` for any text within one word, or `merge: <branch>` for merging the pull request of a branch.

```guarded
# The release pull request
merge: release-please--*
# The Release workflow, the only one that runs by hand
gh workflow run
gh api *actions/workflows/*/dispatches
# Release tags
git tag v*.*.*
git tag -a
git tag -s
git tag -f
git tag -d
git push origin v*.*.*
git push origin +v*.*.*
git push origin :v*.*.*
git push origin tag
git push origin *refs/tags/*
git push origin * v*.*.*
git push --tags
git push origin --tags
git push origin * --tags
git push --follow-tags
git push origin --follow-tags
git push origin * --follow-tags
git push --mirror
git push origin --mirror
gh api *git/refs
gh api *git/refs/tags/*
# GitHub Releases
gh release create
gh release edit
gh release upload
gh release delete
gh release delete-asset
# GHCR
docker push ghcr.io/*
docker image push ghcr.io/*
docker buildx imagetools create
docker build --push
docker build * --push
docker build . --push
docker buildx build --push
docker buildx build * --push
docker buildx build . --push
gh api *packages/container/*
# crates.io
scripts/publish-crates.sh
cargo publish
cargo yank
# Maven Central
scripts/publish-maven.sh
mvn deploy
mvn * deploy
mvn clean deploy
mvn clean * deploy
mvnw deploy
mvnw * deploy
mvnw clean deploy
mvnw clean * deploy
scripts/maven-from-sources.sh deploy
scripts/maven-from-sources.sh clean deploy
# ESP Component Registry
scripts/publish-esp-idf-component.sh
compote component upload
compote component yank
compote component delete
```
