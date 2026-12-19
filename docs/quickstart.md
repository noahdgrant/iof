# Quickstart: change a device with a flag, with no hardware

<!-- group: Get started -->

Run IoF on your computer, turn a flag on, and watch a simulated device change what it does. Then break the device's new behaviour and watch it turn the flag off by itself, and roll the flag out to every device step by step. The devices are the [Linux sample](../samples/linux/serial/README.md), a real program with the IoF agent in it, which reaches the server through the [serial connector](../connectors/serial/README.md) over a pseudo terminal. There are three of them, `linux-1`, `linux-2` and `linux-3`.

```mermaid
flowchart LR
    accTitle: How the quickstart's parts connect
    accDescr: iof calls iof-server, which talks both ways with serial_connector.py, which talks both ways with the simulated device over a pseudo terminal.
    O[iof] --> S[iof-server]
    S <--> C[serial_connector.py]
    C <-->|pseudo terminal| D[Simulated device]
```

You need Docker with Compose, and this repository. Every part runs in one container, which publishes no port.

**The keys here are for trying IoF only.** The container makes new ones each time it starts, and keeps them, the database and the device's flags only until then. To run IoF for real, follow the [install guide](install.md).

Run every command from the repository's root, in a bash or zsh shell.

## 1. Start it

<!-- guide-test: then expect_greeting "greeting: hello" -->
```sh
docker compose -f samples/quickstart/compose.yaml up --build --wait
```

The first run builds IoF from your checkout, and downloads what that needs. The command returns once the devices have checked in.

## 2. Watch the device

**In a second terminal**, also at the repository's root:

<!-- guide-test: skip, it follows the log until Ctrl-C; the test reads the same log -->
```sh
docker compose -f samples/quickstart/compose.yaml logs --follow
```

The device `linux-1` prints `greeting: hello` every two seconds. The other two print the same, out of sight.

## 3. Turn the flag on

Back in the first terminal, make `iof` run the command-line tool inside the container, which already knows the server and your operator key. Then create the flag `new-greeting`, the one the device's firmware declares, and turn it on:

<!-- guide-test: then expect_greeting "greeting: hello, this is the new greeting" -->
```sh
iof() { docker compose -f samples/quickstart/compose.yaml exec -T quickstart iof "$@"; }
iof flag create new-greeting
iof flag set new-greeting on
```

It is on for every device. Within a few seconds the second terminal shows `greeting: hello, this is the new greeting`.

## 4. See the device's report

A new flag is on trial on the device until the firmware confirms it worked. The sample confirms it once the new greeting is written out, and reports that back:

<!-- guide-test: then expect_report confirmed -->
```sh
iof device show linux-1
```

In its `flags`, `new-greeting` has `"state": "confirmed"` and `"pending": false`. Run it again if the report had not arrived yet.

## 5. Break the new greeting

Say the new greeting has a bug on `linux-1`. The sample fails the flag's trial, in place of confirming it, while the file `/tmp/iof/linux-1.broken` exists in the container. A trial starts when the flag turns on, so break the device and turn the flag off:

<!-- guide-test: then expect_greeting "greeting: hello" && expect_report off -->
```sh
docker compose -f samples/quickstart/compose.yaml exec -T quickstart touch /tmp/iof/linux-1.broken
iof flag set new-greeting off
```

Once the old greeting is back, turn the flag on again:

<!-- guide-test: then expect_report reverted failure && expect_greeting "greeting: hello" -->
```sh
iof flag set new-greeting on
```

The device prints the new greeting once, fails it, and goes back to `greeting: hello` by itself. It needs no word from the server to do so.

## 6. See why it went back

<!-- guide-test: then expect_report reverted failure -->
```sh
iof device show linux-1
```

`new-greeting` has `"state": "reverted"` and `"revert_reason": "failure"`: the firmware said the new behaviour failed. IoF does not send the flag to that device again until you say so. The [firmware guide](firmware.md) has the other reasons a device reverts.

## 7. Mend it and try again

Mend the device, then retry the flag on every device that reverted it:

<!-- guide-test: then expect_greeting "greeting: hello, this is the new greeting" && expect_report confirmed -->
```sh
docker compose -f samples/quickstart/compose.yaml exec -T quickstart rm /tmp/iof/linux-1.broken
iof flag retry new-greeting
```

The new greeting returns, and `iof device show linux-1` shows the flag `confirmed` again.

## 8. Roll it out step by step

A rollout schedule turns a flag on for a share of the devices, waits, and goes on to more of them once enough have confirmed it. The container runs the [rollout schedules plugin](plugins.md#rollout-schedules) for it. First turn the flag off:

<!-- guide-test: then expect_greeting "greeting: hello" && expect_report off -->
```sh
iof flag set new-greeting off
```

Then create a schedule template, a schedule's steps kept under a name, and create a schedule from it. Each step is a percentage of the devices and a wait in seconds. This one turns the flag on for 33% of them, waits ten seconds, then turns it on for all of them. It takes each next step only once every device of the step has confirmed the flag:

```sh
iof schedule template create quick --step 33:10 --step 100:0 --confirmed 100
iof schedule create new-greeting --schedule-template quick
```

The first step's 33% is `linux-2` alone, so it goes first. Its log is in the container:

<!-- guide-test: then expect_device_greeting linux-2 "greeting: hello, this is the new greeting" -->
```sh
docker compose -f samples/quickstart/compose.yaml exec -T quickstart tail -n 3 /tmp/iof/linux-2.log
```

Within a few seconds its last line is `greeting: hello, this is the new greeting`, while `linux-1` in the second terminal still prints `greeting: hello`. Run it again if it had not changed yet.

## 9. Watch it finish

<!-- guide-test: then expect_schedule done && expect_every_device confirmed "greeting: hello, this is the new greeting" -->
```sh
iof schedule list
```

The schedule says which step it is at and what it waits for. Run it again until its `state` is `done`. By then the second step has reached `linux-1` and `linux-3`: the second terminal shows `greeting: hello, this is the new greeting`, and `iof device show linux-3` shows the flag `confirmed`. A real rollout waits far longer at each step, and can pause when too many devices revert the flag: [rollout schedules](plugins.md#rollout-schedules) and their [design](../design/rollout-schedules.md) have the rest.

## 10. Turn it off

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

- `iof --help` lists everything else an operator can do, such as groups, single devices and disabling a flag everywhere.
- [Rollout schedules](plugins.md#rollout-schedules) say what pauses a schedule, and how schedule templates and revert limits work.
- The [Linux sample](../samples/linux/serial/README.md) shows the program's code, and how to build and run each part yourself.
- The [custom protocol guide](custom-protocol.md) carries IoF over your own device's link.
