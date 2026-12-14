# The esp-idf part

Run it alone: `scripts/check.sh esp-idf`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- `IDF_PATH`, an ESP-IDF 5.3 or later with its tools installed (`install.sh esp32,esp32c2,esp32c3`). The QEMU for the ESP32 is installed on the first run, which needs the network.
- The libraries that QEMU needs: those the `Install QEMU's libraries` step of the ESP-IDF job in `.github/workflows/check-esp-idf.yml` installs.

Without `IDF_PATH` the part passes and builds nothing on ESP-IDF.

## Without an ESP-IDF, in Docker

This runs the part in the image CI's ESP-IDF job uses, from the repository's root, in a checkout or a worktree. It works on a copy of the working tree, uncommitted changes included, so nothing in yours ends up owned by root. The image is large.

```sh
image="$(grep -o 'espressif/idf@sha256:[0-9a-f]*' .github/workflows/check-esp-idf.yml)"
gitdir="$(git rev-parse --path-format=absolute --git-common-dir)"
docker run --rm -v "$PWD:/src:ro" -v "$gitdir:$gitdir:ro" --entrypoint /bin/bash "$image" -ec '
  mkdir /work && tar -C /src --exclude=target -cf - . | tar -C /work -xf -
  cd /work && git config --global --add safe.directory "*"
  scripts/apt-install.sh libgcrypt20 libglib2.0-0 libpixman-1-0 libsdl2-2.0-0 libslirp0
  IDF_PATH=/opt/esp/idf scripts/check.sh esp-idf'
```
