# The docs part

Run it alone: `scripts/check.sh docs`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- bash, `git`, `flock`, `curl` and Python 3.11 or later. No Docker or Rust build, and no network but in CI, which fetches the base commit (below).

## The base commit

An Accepted decision under `design/` or `requirements/` may change only its Status, so the part compares each one with a base commit: where HEAD left `origin/main`, or in a pull request's CI the base branch as the pull request was merged into it, which it fetches. `IOF_DOCS_BASE=<commit>` names another, and `IOF_DOCS_BASE=` with no value skips that comparison. Without `origin/main` it skips it and says so.
