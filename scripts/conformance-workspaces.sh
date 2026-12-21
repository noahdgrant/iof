# shellcheck shell=bash
# Sourced, not run. The Cargo workspaces whose tests run the connector conformance suite
# against iof-server, in one place: scripts/check-earlier-connectors.sh runs each
# release's against the current server (IOF-110), and
# scripts/test-conformance-server-program.sh checks that their tests use the iof-server
# IOF_CONFORMANCE_SERVER_PROGRAM names. Each entry is the workspace's directory, `docker`
# when its run needs Docker or `-`, then the arguments after `cargo test --locked`. A
# workspace that has moved names its directory, then each it had in earlier releases,
# separated by `|`: a release's tree is run from the first of them it has. A workspace
# added since a release is not in that release's copy of this list, so is not run for it.
# shellcheck disable=SC2034 # used by the scripts that source it
conformance_workspaces=(
  "tests/conformance|connectors/conformance -"
  "connectors/mqtt|connectors/mqtt-example docker --test conformance -- --ignored"
  "connectors/aws-shadow docker --test conformance -- --ignored"
  "connectors/azure-twin - --test conformance -- --ignored"
)
