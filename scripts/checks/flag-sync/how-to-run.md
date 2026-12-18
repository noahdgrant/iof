# The flag-sync part

Run it alone: `scripts/check.sh flag-sync`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

It builds `iof-server` and `iof` from this checkout, starts the server on a free port of 127.0.0.1 with a stand-in for GitHub's comments API and GitLab's merge request notes API, and runs `ci/flag-sync/sync.sh` and `post-github.sh` as the Action runs them, and `post-gitlab.sh` as the GitLab CI file does (`scripts/test-flag-sync.sh`). CI's Flag sync job runs the Action itself against the same server first (`.github/workflows/check-flag-sync.yml`).

## Needs

- The Rust toolchain of `server/rust-toolchain.toml`.
- `curl`, `jq` and `python3`. Without one of them the part passes and checks nothing.
