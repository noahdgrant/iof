# Quickstart: change a device with a flag, with no hardware

Run IoF on your computer, turn a flag on, and watch a simulated device change what it does. The device is the [Linux sample](../samples/linux/serial/README.md), a real program with the IoF agent in it, which reaches the server through the [serial example connector](../connectors/serial-example/README.md) over a pseudo terminal.

```mermaid
flowchart LR
    O[iof] --> S[iof-server]
    S <--> C[serial_connector.py]
    C <-->|pseudo terminal| D[Simulated device]
```

You need Docker with Compose, and this repository. All three parts run in one container, which publishes no port.

**The keys here are for trying IoF only.** The container makes new ones each time it starts, and keeps them, the database and the device's flags only until then. To run IoF for real, follow the [install guide](install.md).

Run every command from the repository's root, in a bash or zsh shell.

## 1. Start it

<!-- guide-test: then expect_greeting "greeting: hello" -->
```sh
docker compose -f samples/quickstart/compose.yaml up --build --wait
```

The first run builds IoF from your checkout, and downloads what that needs. The command returns once the device has checked in.

## 2. Watch the device

**In a second terminal**, also at the repository's root:

<!-- guide-test: skip, it follows the log until Ctrl-C; the test reads the same log -->
```sh
docker compose -f samples/quickstart/compose.yaml logs --follow
```

The device prints `greeting: hello` every two seconds.

## 3. Turn the flag on

Back in the first terminal, make `iof` run the command-line tool inside the container, which already knows the server and your operator key. Then create the flag `new-greeting`, the one the device's firmware declares, and turn it on:

<!-- guide-test: then expect_greeting "greeting: hello, this is the new greeting" -->
```sh
iof() { docker compose -f samples/quickstart/compose.yaml exec -T quickstart iof "$@"; }
iof flag new new-greeting
iof flag set new-greeting on
```

Within a few seconds the second terminal shows `greeting: hello, this is the new greeting`.

## 4. See the device's report

A new flag is on trial on the device until the firmware confirms it worked. The sample confirms it once the new greeting is written out, and reports that back:

<!-- guide-test: then expect_report confirmed -->
```sh
iof device show linux-1
```

In its `flags`, `new-greeting` has `"state": "confirmed"` and `"pending": false`. Run it again if the report had not arrived yet.

## 5. Turn it off

<!-- guide-test: then expect_greeting "greeting: hello" && expect_report off -->
```sh
iof flag set new-greeting off
```

The old greeting returns, and `iof device show linux-1` shows the flag `off`.

## Stop it

```sh
docker compose -f samples/quickstart/compose.yaml down
```

## Next

- `iof --help` lists everything else an operator can do, such as groups, single devices and the kill switch.
- The [Linux sample](../samples/linux/serial/README.md) shows the program's code, and how to build and run each part yourself.
- The [custom protocol guide](custom-protocol.md) carries IoF over your own device's link.
