# Stack

What the repository is built with. Read by `ns-triage` and `ns-design-doc`. Most of it is planned; the designs under `design/` are the source, and a folder named here may not exist yet.

- **Server and command-line tool**: Rust. One program, `iof-server`; a client crate, `iof-client`, for the server's operator API; and one command, `iof`, built on that crate. SQLite holds all state. The server design says how it resolves flags, signs sets and serves both APIs. Folder: `server`, being built.
- **Device agent core**: portable C (C99) with no operating system dependency, using [zcbor](https://github.com/NordicSemiconductor/zcbor) for CBOR. Folders: `agent/core`; `agent/ports/posix`, the platform layer for Linux and NuttX (design: `design/posix`), with files for storage and P-256 signatures checked by OpenSSL 3 libcrypto, or by mbedTLS 3 on NuttX; `agent/ports/nuttx`, its build into NuttX and the tests that run on NuttX's simulator; and `agent/ports/linux`, a test platform that can simulate a power cut and a crash.
- **Zephyr package**: C, on Zephyr 4.3. It supplies storage (NVS on its own partition), signature checks (PSA Crypto), retained memory, the default crash test and the LwM2M, BLE and MQTT transports. Folder: `agent/zephyr`.
- **Reference connector**: Java, on Eclipse Leshan 2.0.0-M18, a milestone release, built with the Maven its wrapper pins (`connectors/leshan/mvnw`) on the JDK release that `connectors/leshan/.java-version` names, which CI installs and `scripts/check.sh` checks for. Folder: `connectors/leshan`.
- **Messages**: CBOR, signed with COSE_Sign1 (ECDSA P-256). One CDDL file, `protocol/iof.cddl`, defines both messages, with test vectors beside it. Planned.
- **Docs**: `requirements/`, `design/` (protocol, agent, posix, server, rust), `research/` (the survey, the roadmap and spike write-ups: historical records, not maintained) and `docs/agents/` (these pages).
- **Spikes**: `research/spikes/<name>` holds throwaway code a spike ran, kept so its write-up in `research/` can be re-run. The checks and CI do not build it, and it is not a pattern to extend: the real component replaces it.
- **Left for later**: a Rust agent for embedded devices, FreeRTOS and ESP-IDF ports, a web interface, a Rust LwM2M server. See the requirements' Won't list.
- **Where to look first**: the design for the part you change, then the requirement IDs it cites.
