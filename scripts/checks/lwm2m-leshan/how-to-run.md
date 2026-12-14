# The lwm2m-leshan part

Run it alone: `scripts/check.sh lwm2m-leshan`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- The JDK release `connectors/lwm2m-leshan/.java-version` names, from any vendor, installed anywhere usual: [The JDK](../../../docs/agents/how-to-run.md#the-jdk).
- `unzip` and `python3`, for Maven's wrapper, and `gpg`, for the release's publish, which the part runs with a key of its own against a server on the machine.
- The network on the first run, for Maven (which `mvnw` downloads) and the dependencies.
