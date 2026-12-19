# Create a firmware's flags from its CI

<!-- group: Add to firmware -->

Create in IoF each flag a firmware declares, by running `iof flag sync` from the firmware repository's CI. A firmware declares its flags as files in a folder (see [what every firmware does](firmware.md)), and `iof flag sync` reads that folder and creates, in the IoF project, each flag it declares that the project does not have. Then a developer who adds a flag file does not also create the flag by hand, and `iof flag check` (IOF-268) does not fail the build on a flag the server lacks.

A flag that sync creates has no settings, so it is off for every device until an operator turns it on. Off is the safe state, so CI can create flags with no person watching. Sync changes no flag that exists, and closes or deletes none (IOF-374 to IOF-376).

IoF provides a GitHub Action and a GitLab CI file to include that run it (IOF-377):

- **On a change request** they run `iof flag sync --dry-run` and comment what merging would create, the closed flags the firmware still declares, and the active flags it no longer declares. They do not run `iof flag check` there: it fails on the flag the change request adds, which the project does not have yet.
- **On the default branch** they run `iof flag sync`, which creates the new flags, then `iof flag check`.

## What sync does

```sh
iof flag sync flags --dry-run
iof flag sync flags --template radio --min-firmware 2.4.0
```

- It reads the folder as the firmware build does, one file a flag, `NAME.live` or `NAME.restart`, and as `iof flag check` does. A folder the build would not read creates nothing and exits 2.
- It creates every new flag in one change, or none: one that the server refuses, such as a name a deleted flag keeps, refuses them all, and `iof` exits 1.
- A new flag's description is the first `#` comment line of its flag file. Write one that says what the flag turns on:

  ```text
  # Uses the new radio profile.
  ```

  A file with no comment makes a flag with no description.
- `--template NAME` starts each new flag from that [flag template](../design/templates.md), with its owners, field values, limits and settings. A project that requires a template refuses a sync without one.
- `--min-firmware VERSION` lets each new flag run only on that firmware version and later. Pass the version the CI builds, which is the first to declare the flag. With a template, it narrows the template's limits.
- It warns, on stderr, of each declared flag that is closed, as `iof flag check` does, and notes each active flag that the folder no longer declares.
- `--dry-run` says all of this and creates nothing.

It prints one JSON object on stdout:

```json
{
  "dry_run": true,
  "new": [{"name": "new-radio", "description": "Uses the new radio profile."}],
  "closed": [{"name": "old-filter", "state": "kept"}],
  "undeclared": ["dark-mode"]
}
```

`new` lists the flags the project lacks, which a sync without `--dry-run` has created.

## A key that may only create flags

Give the CI a key of its own, at the level member, which creates flags and changes only the flags it owns. Sync needs nothing else: reading the project's flags and templates needs no permission, and limits given at creation need none beyond creating a flag. As a project admin:

```sh
iof key create firmware-ci member
```

The command prints the key once. Store it as a secret of the firmware repository, `IOF_KEY` here. A member key can't change or delete a flag it does not own, and the flags it owns are those it created, so a leaked key reaches only the flags the CI made. Revoke it with `iof key revoke` when the repository no longer needs it.

## Which project a branch syncs to

A key acts in its own project unless the call names another, and the Action and the GitLab file pass `project` as `IOF_PROJECT`. Each firmware repository syncs to the project of its product. A project is one product's flags and devices, so firmware for two products syncs each to its own project, with a key for each.

Only the default branch creates flags. A change request only reports, so a branch that is never merged leaves nothing in IoF. A repository that releases from other branches as well, such as a long-lived release branch, can run the sync on a push to that branch too, to the same project: the flags it declares are the same flags.

## What to do with a flag the firmware no longer declares

Sync lists each active flag of the project that the folder does not declare, and changes none of them. Whether such a flag is kept or dropped decides what devices still running older firmware get (IOF-263, IOF-264), so it is a person's decision:

- If the behaviour stays, as the new default, close it as kept: older firmware that still asks gets it on.
- If the behaviour was removed, close it as dropped: older firmware that still asks gets it off.
- If another firmware of the project still declares it, leave it active.

`iof flag stale --not-declared-from VERSION` shows whether any device on that version or later still declares it. See the [lifecycle design](../design/lifecycle.md).

## GitHub Actions

The Action is in IoF's repository at `ci/flag-sync`. Use it at the release whose `iof` you want:

<!-- x-release-please-start-version -->
```yaml
name: IoF flags
on:
  pull_request:
  push:
    branches: [main]
permissions:
  contents: read
  pull-requests: write
jobs:
  flags:
    # A change request from a fork gets no secrets, so it has no key.
    if: github.event_name == 'push' || github.event.pull_request.head.repo.full_name == github.repository
    runs-on: ubuntu-24.04
    steps:
      - uses: actions/checkout@v4
      - uses: noahdgrant/iof/ci/flag-sync@v0.3.1
        with:
          iof-version: 0.3.1
          folder: flags
          server: https://iof.example.net
          key: ${{ secrets.IOF_KEY }}
          min-firmware: ${{ vars.FIRMWARE_VERSION }}
```
<!-- x-release-please-end -->

Its inputs:

| Input | |
|---|---|
| `folder` | The folder of flag files. Required |
| `server` | The server's URL. Required |
| `key` | The CI's key, from a secret. Required |
| `project` | The project to sync to. Without it, the key's own |
| `template` | The flag template each new flag starts from |
| `min-firmware` | The firmware version being built |
| `iof-version` | The IoF release whose `iof` to download, for a Linux runner |
| `iof` | The path of an `iof` already on the runner, in place of a download |
| `mode` | `dry-run` or `sync`. `auto`, the default, dry-runs on a pull request and syncs on a push to the default branch |
| `comment` | `false` keeps a dry run from commenting |

A dry run comments on the pull request with the job's token, which needs `pull-requests: write`, and changes the same comment on each later run. Both modes put the report in the job's summary too. The step fails when `iof` does: on a refusal by the server, such as a key without `flags.create`, or a folder the build would not read.

## GitLab CI

`ci/flag-sync/gitlab-ci.yml` in IoF's repository is a file to include at a release. Set its variables in the firmware repository's `.gitlab-ci.yml`:

<!-- x-release-please-start-version -->
```yaml
include:
  - remote: https://raw.githubusercontent.com/noahdgrant/iof/v0.3.1/ci/flag-sync/gitlab-ci.yml
variables:
  IOF_VERSION: "0.3.1"
  IOF_FLAGS_FOLDER: flags
  IOF_SERVER: https://iof.example.net
```
<!-- x-release-please-end -->

Add the CI's key as the masked variable `IOF_KEY`, and a project access token with the `api` scope as `IOF_NOTE_TOKEN`, which comments on merge requests. `IOF_PROJECT`, `IOF_TEMPLATE` and `IOF_MIN_FIRMWARE` are optional, as the Action's inputs are. The job `iof flag sync dry run` runs on a merge request and comments what merging would create in one note, which it changes on each later run (`ci/flag-sync/post-gitlab.sh`); `iof flag sync` runs on the default branch.

## How IoF tests them

IoF's CI runs the Action against a test server on every change to it, to `iof` or to the server: as on a change request, checking the comment against a stand-in for GitHub's API and the note `post-gitlab.sh` leaves against one for GitLab's and that no flag was created, and as on the default branch, checking the flags created (`scripts/test-flag-sync.sh`, the `flag-sync` part of the checks).
