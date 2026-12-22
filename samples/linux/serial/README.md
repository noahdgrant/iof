# A Linux program that changes its greeting from a flag

A program for a Linux device that you can copy: it starts the IoF agent on the [POSIX platform layer](../../../agent/ports/posix), checks in over a serial link through the [serial connector](../../../connectors/serial/README.md), and greets the new way while the flag `new-greeting` is on (IOF-146, IOF-151). It needs no hardware: the serial link is a pseudo terminal on your own computer.

```mermaid
flowchart LR
    O[iof] --> S[iof-server]
    S <--> C[serial_connector.py]
    C <-->|serial link| D[This program]
```

| File | What it is |
|---|---|
| [`src/main.c`](src/main.c) | The one loop, the link's port and its settings, and the platform's settings |
| [`src/greeting.c`](src/greeting.c) | The greeting, which the flag changes, and the end of its trial |
| [`src/behaviour.h`](src/behaviour.h) | What the loop calls: the function to replace with what your program does |
| [`flags/`](flags) | The program's flags, one file each |
| `src/operator_key.inc` | The public key the program accepts flag sets from |
| [`CMakeLists.txt`](CMakeLists.txt) | The build, and the agent's sizes and limits |

The transport is the POSIX port's [`iof/posix_serial.h`](../../../agent/ports/posix/include/iof/posix_serial.h), on the [serial framing](../../../design/agent.md#serial-example-transport), stepped from the loop.

## What you need

A Linux computer with this repository, `cmake`, a C compiler, OpenSSL 3 with its headers (`libssl-dev` on Debian and Ubuntu), `openssl`, `python3`, and Rust through `rustup`. The first build downloads the libraries it needs.

Where the system's OpenSSL is older than 3, as on Raspberry Pi OS 11, build OpenSSL 3 into a folder of its own, add `-DOPENSSL_ROOT_DIR=<that folder>` to the first `cmake` command in step 3, and start the program with `LD_LIBRARY_PATH=<that folder>/lib` before it.

Run every command from the repository's root, in one terminal unless a step says otherwise.

## 1. Start IoF

Build the server and the `iof` tool:

```sh
(cd server && cargo build --release --locked --bins)
export PATH="$PWD/server/target/release:$PATH"
```

Make a signing key and a configuration in a new folder. This server is for trying the example on one computer, over plain HTTP; the [install guide](../../../docs/install.md) sets up a real one. If something else listens on port 8080, use another port everywhere below.

```sh
mkdir -m 700 ~/iof-sample
(umask 077 && openssl ecparam -name prime256v1 -genkey -noout -out ~/iof-sample/signing-key.pem)
cat >~/iof-sample/iof.toml <<END
listen = "127.0.0.1:8080"
database = "$HOME/iof-sample/iof.db"
insecure_http = true
max_body_bytes = 65536
request_timeout_seconds = 30
database_wait_ms = 10000
rate_limit_requests = 600
rate_limit_window_seconds = 60

[signer]
kind = "file"
path = "$HOME/iof-sample/signing-key.pem"
key_id = 1
END
export IOF_SERVER=http://127.0.0.1:8080
export IOF_KEY="$(iof-server init ~/iof-sample/iof.toml alice)"
iof-server serve ~/iof-sample/iof.toml 2>~/iof-sample/server.log &
```

## 2. Give the program your public key

This replaces `src/operator_key.inc`, which holds the public half of IoF's published test key. A program that keeps that one accepts flag sets anyone can sign.

```sh
openssl ec -in ~/iof-sample/signing-key.pem -pubout -outform DER 2>/dev/null | tail -c 65 |
  od -An -v -tx1 | sed 's/\([0-9a-f][0-9a-f]\)/0x\1,/g' >samples/linux/serial/src/operator_key.inc
```

## 3. Build and run the program

```sh
cmake -S samples/linux/serial -B build-linux-serial
cmake --build build-linux-serial
```

Run it **in a second terminal**, from the repository's root, so you can watch what it prints:

```sh
build-linux-serial/iof-linux-sample --pty linux-1 ~/iof-sample/state \
  /dev/shm/iof-linux-1-$(id -u) ~/iof-sample/tty
```

The arguments are the device ID, the folder the agent keeps its flags in, the file for what must outlive the process but not a restart of the computer, and the serial port. `--pty` makes a pseudo terminal and links `~/iof-sample/tty` to it. It prints `greeting: hello` every two seconds. It reports firmware 1.0.0 on hardware `r1`; `--firmware <version>` and `--hardware <revision>` change them, so that copies of it can stand for a fleet, as the [demo image](../../demo/README.md)'s devices do. `--help` says more.

## 4. Start the connector

Back in the first terminal, once the program runs. Give the connector a key of its own:

```sh
export IOF_CONNECTOR_KEY="$(iof key create serial connector |
  python3 -c 'import json, sys; print(json.load(sys.stdin)["key"])')"
connectors/serial/serial_connector.py --port ~/iof-sample/tty --baud 115200 \
  --iof-url "$IOF_SERVER" --retry-ms 1000 --retry-max-ms 60000 --timeout-ms 10000 \
  --max-payload-bytes 512 2>~/iof-sample/connector.log &
```

## 5. Turn the flag on

Create the flag with the name the program declares, then look for the device. It appears once it has checked in:

```sh
iof flag create new-greeting
iof device list
```

Turn the flag on:

```sh
iof flag set new-greeting on
```

Within a few seconds the program prints `greeting: hello, this is the new greeting`. It confirms the flag once that line is written out, and the report says so:

```sh
iof device show linux-1
```

In its `flags`, `new-greeting` has `"state": "confirmed"` and `"pending": false`. Run it again if the report had not arrived yet.

Turn it off with `iof flag set new-greeting off`, and the old greeting returns.

To see a flag revert, start the program with `--fail-file <file>`. While that file exists, the program fails the flag's trial in place of confirming it, as a bug in the new greeting would. The next time the flag turns on, the program prints the new greeting once, turns the flag off by itself, and reports `"state": "reverted"` with `"revert_reason": "failure"`. Remove the file and run `iof flag retry new-greeting` to try it again. The [quickstart](../../../docs/quickstart.md) goes through it.

When you are done, press Ctrl-C in the second terminal, which ends the connector too, then `kill %1` in the first stops the server. Put the repository's key back with `git checkout samples/linux/serial/src/operator_key.inc`, and remove `~/iof-sample`, `/dev/shm/iof-linux-1-$(id -u)` and `build-linux-serial` before you start over.

## When the greeting does not change

| What you see | Look at |
|---|---|
| `iof device list` shows no device | `~/iof-sample/connector.log`. The connector ends when the program does, so start it again after each start of the program |
| The device shows a refusal for its signature | The program was built with another public key: do steps 2 and 3 again |
| The device shows a refusal for an old set | `~/iof-sample/state` holds a set from an earlier server: remove the folder |
| The program says every flag reads off | The state folder or the retained file can't be made or read |
| `new-greeting` has `"state": "reverted"` | The program ended uncleanly while the flag was on trial, or its `--fail-file` exists. `iof flag retry new-greeting --device linux-1` tries it again |

## When you copy it

- Keep your own public key, and keep the signing key off the device.
- Put the state folder on storage that survives a power cut, and the retained file on a RAM file system that only your program writes, such as a folder of its own under `/run`. Run one copy of the program on each state folder.
- Stop it with SIGINT or SIGTERM, as a service manager does. A run that ends any other way counts as a crash at the next start, which reverts the flags on trial that were read.
- `src/main.c` says what a restart of the computer counts as when nothing names its cause. Choose for your board, and see the [POSIX design](../../../design/posix.md). The program feeds no watchdog; add one for your board.
- The sizes, the limit on time without server contact and the check-in period are this example's choices, in [`CMakeLists.txt`](CMakeLists.txt) and `src/main.c`. Choose yours.
- On a real serial port, drop `--pty` and give the port, such as `/dev/ttyS1`. The program does not open a port again once it is gone.
- The serial link has no device authentication and no encryption, as the [serial connector](../../../connectors/serial/README.md) says.
