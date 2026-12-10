# The ble-android part

Run it alone: `scripts/check.sh ble-android`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- The JDK release `connectors/lwm2m-leshan/.java-version` names, from any vendor. Another release fails the part, so set `JAVA_HOME` to it and put `$JAVA_HOME/bin` on `PATH`. On Ubuntu it is under `/usr/lib/jvm/`. `connectors/ble-android/.java-version` links to that file.
- Rust, through rustup, and a C compiler, for the conformance suite and `iof-server`.
- `unzip`, and `wget` or `curl`, for Maven's wrapper.
- The network on the first run, for Maven and the dependencies.
- `ANDROID_HOME`, an Android SDK with the platform and build tools `connectors/ble-android/example/build-apk.sh` names. Without it the example app is not built.
