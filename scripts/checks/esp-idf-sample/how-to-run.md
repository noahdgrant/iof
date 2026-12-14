# The esp-idf-sample part

Run it alone: `scripts/check.sh esp-idf-sample`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- `IDF_PATH`, an ESP-IDF 5.3 or later with its tools installed (`install.sh esp32,esp32c2,esp32c3`). The QEMU for the ESP32 is installed on the first run, which needs the network.
- The libraries that QEMU needs: those the `Install QEMU's libraries and Mosquitto` step of the ESP-IDF samples job in `.github/workflows/check-esp-idf-sample.yml` installs.
- Rust, through rustup, and a C compiler.
- `mosquitto` on `PATH`, or Docker running.
- `python3`.

Without `IDF_PATH` the part passes and does not build the samples.

Without an ESP-IDF, use [the esp-idf part's Docker command](../esp-idf/how-to-run.md#without-an-esp-idf-in-docker) with `esp-idf-sample` as the part. The image has no Rust, so before `scripts/check.sh` add the commands of the `Install rustup` step of the ESP-IDF samples job in `.github/workflows/check-esp-idf-sample.yml`, with `RUNNER_TEMP=/tmp`, and add `mosquitto` to the packages `scripts/apt-install.sh` installs.
