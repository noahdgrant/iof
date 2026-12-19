# The docs part

Run it alone: `scripts/check.sh docs`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- bash, `git`, `flock`, `curl` and Python 3.11 or later. No Docker or Rust build, and no network but in CI, which fetches the base commit (below).

## The base commit

An Accepted decision under `design/` or `requirements/` may change only its Status, and a decision keeps the links it had when it was written, even to a file that has moved since. So the part compares each decision with a base commit, and checks only the links a decision has gained since it, all of a new one's. The base commit is where HEAD left `origin/main`; on `main` itself, as on a push to it, the commit before HEAD, which it fetches if it must, so the commit that brings a decision in has its links checked; or in a pull request's CI the base branch as the pull request was merged into it, which it fetches. `IOF_DOCS_BASE=<commit>` names another, and `IOF_DOCS_BASE=` with no value skips that comparison and the decisions' links. Without `origin/main` it skips them and says so, and in CI it fails instead.
