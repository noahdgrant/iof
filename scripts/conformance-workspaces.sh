# shellcheck shell=bash
# Sourced, not run. The Cargo workspaces whose tests run the connector conformance suite
# against iof-server, in one place: scripts/check-earlier-connectors.sh runs each
# release's against the current server (IOF-110), and
# scripts/test-conformance-server-program.sh checks that their tests use the iof-server
# IOF_CONFORMANCE_SERVER_PROGRAM names. Each entry is the workspace's directory, `docker`
# when its run needs Docker or `-`, then the arguments after `cargo test --locked`.
# shellcheck disable=SC2034 # used by the scripts that source it
conformance_workspaces=(
  "connectors/conformance -"
  "connectors/mqtt-example docker --test conformance -- --ignored"
)
