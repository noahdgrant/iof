# The lwm2m-leshan part

Run it alone: `scripts/check.sh lwm2m-leshan`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- The JDK release `connectors/lwm2m-leshan/.java-version` names, from any vendor. Another release fails the part, so set `JAVA_HOME` to it and put `$JAVA_HOME/bin` on `PATH`. On Ubuntu it is under `/usr/lib/jvm/`.
- `unzip`, and `wget` or `curl`, for Maven's wrapper.
- The network on the first run, for Maven (which `mvnw` downloads) and the dependencies.
