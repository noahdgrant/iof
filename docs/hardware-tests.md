# Run the hardware tests

The agent's tests run on one real Zephyr board (IOF-50): the STM32L476 Discovery kit, which Zephyr 4.3 calls `stm32l476g_disco`. A Raspberry Pi 4 is the test controller. The [agent design](../design/agent.md) says why. This guide sets up the rig and runs these tests:

<!-- sorted:start -->
- [Board test](#3-run-the-board-test), the end-to-end happy path over LwM2M: [`scripts/test-board.sh`](../scripts/test-board.sh)
- [Crash tests](#5-run-the-crash-tests), crashes and power cuts on Zephyr, FreeRTOS, ThreadX, no operating system and Rust: [`scripts/test-board-crashes.sh`](../scripts/test-board-crashes.sh)
- [Embassy sample](#run-the-embassy-sample), flags over the serial link light an LED: [`scripts/test-board-embassy.sh`](../scripts/test-board-embassy.sh)
- [FreeRTOS sample](#run-the-freertos-sample), flags over the serial link light an LED: [`scripts/test-board-freertos.sh`](../scripts/test-board-freertos.sh)
- [Linux crash tests](#run-the-linux-crash-tests), on the Pi itself: [`scripts/test-board-linux.sh`](../scripts/test-board-linux.sh)
- [MQTT board test](#4-run-the-mqtt-board-test), the same path as the board test over MQTT: [`scripts/test-board-mqtt.sh`](../scripts/test-board-mqtt.sh)
- [NuttX crash tests](#run-the-nuttx-crash-tests): [`scripts/test-board-nuttx.sh`](../scripts/test-board-nuttx.sh)
- [NuttX sample](#run-the-nuttx-sample), flags over the serial link light an LED: [`scripts/test-board-nuttx-sample.sh`](../scripts/test-board-nuttx-sample.sh)
- [Signature checking time](#measure-signature-checking-time): [`scripts/measure-board-signing.sh`](../scripts/measure-board-signing.sh)
- [ThreadX sample](#run-the-threadx-sample), flags over the serial link light an LED: [`scripts/test-board-threadx.sh`](../scripts/test-board-threadx.sh)
<!-- sorted:end -->

## What you need

- The STM32L476 Discovery kit (32L476GDISCOVERY).
- A Raspberry Pi 4 on Raspberry Pi OS 11, that you reach with `ssh` without a password, and where your user runs `sudo` without a password, as the `pi` user does.
- Two USB cables: USB-A to mini-B, and USB-A to micro-B. The micro-B one must carry data, not only power.
- A Linux machine to run the script on, with a Zephyr 4.3 workspace (`scripts/zephyr-workspace.sh`, which the scripts find with no variable set; [Zephyr workspace](agents/how-to-run.md#zephyr-workspace)), the Zephyr SDK, `cargo`, the JDK that `connectors/lwm2m-leshan/.java-version` names, and `python3`. It may be behind NAT: the Pi reaches it through `ssh -R`.

## 1. Connect the board

Plug both of the board's USB ports into the Pi:

- the ST-Link port (mini-B), which powers the board, flashes it and carries its console;
- the USB OTG port (micro-B), on which the board runs Ethernet (CDC-NCM).

The board's console is the ST-Link's serial port, `/dev/ttyACM0` on the Pi, at 115200 baud.

## 2. Set up the Pi

Install what the script runs on the Pi:

```sh
sudo apt install openocd socat openjdk-17-jre-headless uhubctl mosquitto
```

Flash with OpenOCD. `st-flash` 1.6.1, the version Raspberry Pi OS 11 has, fails on this chip with a flash loader error. `mosquitto` is the broker of the MQTT board test, below; the package also starts a broker of its own on the Pi's port 1883, which the test leaves alone. `uhubctl` is not used by the board test: it cuts the board's power for the power-cut tests, below.

The board is 192.168.7.2 on its USB link and the Pi is 192.168.7.1. The Pi names the board's interface `eth1`, and makes it again each time the board resets, so its address must come from the Pi's network manager, not be set once by hand. Add this to `/etc/dhcpcd.conf`:

```
interface eth1
static ip_address=192.168.7.1/24
nogateway
```

Then restart it with `sudo systemctl restart dhcpcd`. Once the board runs the test device, `ping 192.168.7.2` from the Pi answers.

## 3. Run the board test

On the Linux machine, from the repository's root:

```sh
scripts/test-board.sh pi@raspberrypi
```

Give the Pi's `ssh` destination in place of `pi@raspberrypi`. Name `1.0` or `1.1` after it to run one LwM2M version; both run by default.

For each version the script:

1. builds the end-to-end device (`tests/end-to-end/device`) for the board, iof-server and the Leshan connector's `EndToEnd`, and runs iof-server on this machine with the flag `e2e-flag` off for every device;
2. erases all of the board's flash, its flag store with it (the 64 KB partition at 0x080f0000), so the device starts fresh;
3. starts on the Pi the Leshan server with the Leshan connector, `socat` from UDP port 5683 on the board's link to it, and one reader of the board's console;
4. flashes the device with OpenOCD and starts it.

It prints `PASS` or `FAIL` for each step: the first set reaches IoF at registration with the flag off, then the flag turned on is run and confirmed, as IoF and the board both say. A failed step shows the logs of the board, Leshan and iof-server. The script exits non-zero when a step fails, and stops what it started on the Pi when it ends.

Only one program may read the console at a time: two readers split its bytes. Close any terminal open on `/dev/ttyACM0` before you run the script.

## 4. Run the MQTT board test

On the Linux machine, from the repository's root:

```sh
scripts/test-board-mqtt.sh pi@raspberrypi
```

Name `3.1.1` or `5` after the destination to run one MQTT version; both run by default. The Linux machine also needs `cargo`, but not the JDK.

For each version the script:

1. builds the MQTT end-to-end device (`tests/end-to-end/mqtt-device`) for the board, iof-server and the MQTT connector, and runs iof-server on this machine with the flag `e2e-flag` off for every device;
2. erases all of the board's flash, as in step 3;
3. starts on the Pi Mosquitto, which listens on the Pi's own loopback, `socat` from TCP port 18830, which takes only the board's link, to it, and one reader of the board's console; and on this machine the connector, which reaches Mosquitto through `ssh -L`;
4. flashes the device with OpenOCD and starts it, once the connector's subscription stands.

The device's broker is 192.168.7.1 port 18830 (`CONFIG_E2E_BROKER_ADDRESS` and `CONFIG_E2E_BROKER_PORT` in `tests/end-to-end/mqtt-device/boards/stm32l476g_disco.conf`). The script prints `PASS` or `FAIL` for each step: the first set reaches IoF with the flag off, then the flag turned on is run and confirmed, as IoF and the board both say, and Mosquitto saw the board connect on that MQTT version. A failed step shows the logs of the board, Mosquitto, the connector and iof-server. As with the LwM2M test, close any terminal open on `/dev/ttyACM0` first.

## 5. Run the crash tests

On the Linux machine, from the repository's root:

```sh
scripts/test-board-crashes.sh pi@raspberrypi
```

It needs only the Zephyr workspace and the Zephyr SDK on this machine, and on the Pi OpenOCD and `uhubctl`. The board's Ethernet is not used.

The script builds the crash test application (`tests/board-crash`) for the board in two forms: with read marks in retained memory, and with read marks in flash (`CONFIG_IOF_READ_MARKS_IN_FLASH`). For each form it runs five cases. Each case erases all of the board's flash, the flag store with it, flashes the application and waits until it has taken a flag set that puts `flag-a` and `flag-b` on trial and has read `flag-a` as on. The application has started the board's independent watchdog and feeds it. The script then ends the boot by a command on the board's console:

| Case | How the boot ends | What the next start must say |
|---|---|---|
| `watchdog` | the application stops feeding the watchdog | a watchdog reset; `flag-a` reverted, `flag-b` on trial (IOF-25) |
| `lockup` | the core locks up; this chip does not reset on a lockup, so the watchdog does | a watchdog reset; `flag-a` reverted, `flag-b` on trial (IOF-25) |
| `fatal` | a fatal error, whose handler calls `iof_record_fatal` | a software reset with read marks in retained memory, a watchdog reset with read marks in flash; `flag-a` reverted, `flag-b` on trial (IOF-25) |
| `power` | the Pi cuts the board's power, then turns it on | a power-on or brown-out reset; both flags on trial (IOF-26) |
| `confirmed` | the application confirms `flag-a`, then stops feeding the watchdog | a watchdog reset; `flag-a` confirmed, `flag-b` on trial (IOF-27) |

The application prints the reset cause and each flag's state at each start, from the agent's report, so printing them reads no flag. The script prints `PASS` or `FAIL` for each case, with that line, and shows the board's console when a case fails. It exits non-zero when a case fails, leaves the board powered, and stops what it started on the Pi.

As with the board test, close any terminal open on `/dev/ttyACM0` first.

To run the same cases on the Rust bindings' firmware instead, name it after the Pi:

```sh
scripts/test-board-crashes.sh pi@raspberrypi rust
```

It builds `tests/board-crash-embassy` with `cargo` and `arm-none-eabi-gcc`, and needs no Zephyr workspace. That firmware prints the same lines, and only the form with read marks in retained memory exists for it, so it runs the five cases once.

### The same tests on FreeRTOS

Give the script forms after the Pi to run only them: `retained` and `flash` are the two Zephyr forms above, `rust` is the Rust bindings' firmware above, `threadx` and `baremetal` run them on ThreadX and with no operating system (below), and `freertos` runs the same five cases on FreeRTOS (IOF-60), such as `scripts/test-board-crashes.sh pi@raspberrypi freertos`. It needs no Zephyr workspace, only `arm-none-eabi-gcc` on the `PATH`, or the prefix of another Arm compiler in `IOF_ARM_PREFIX`, such as `arm-zephyr-eabi-`. Without a form, the script runs `retained`, `flash`, `freertos`, `threadx` and `baremetal`.

The FreeRTOS form builds [`agent/ports/freertos/examples/stm32l476`](../agent/ports/freertos/examples/stm32l476): the crash test application, `crash_main.c`, on the worked example of the chip struct (IOF-150, [platforms design](../design/platforms.md)), [`agent/ports/chip/examples/stm32l476`](../agent/ports/chip/examples/stm32l476). The application speaks the same console lines as the Zephyr one, so the script's cases and what each must report are the same, with one difference: a fatal error ends in `iof_freertos_record_fatal`, which has the watchdog reset the device, so `fatal` always reports a watchdog reset.

The example is the file `src/chip_stm32l476.c`. It fills `struct iof_chip` with ST's HAL:

| Member | What the example does |
|---|---|
| `store_*` | A log of records in 16 KB of the second flash bank, from `0x080F0000`, in two halves that take turns (`src/store_log.c`, tested on the host). An entry counts only once its last double word is written, so a power cut leaves the old record or the new one |
| `retained` | A `.noinit` RAM section that a watchdog or software reset keeps |
| `reset_was_crash`, `reset_handled` | A watchdog reset is a crash, read from the reset flags in `RCC_CSR` at the start of `main`, which then clears them |
| `watchdog_reset` | Ends the feed to the independent watchdog, which then resets the chip |
| `verify_p256` | Refuses every signature. ST's HAL has no ECDSA, and this chip has no accelerator, so a developer adds a P-256 library here, as the samples do with [`p256m_verify.c`](../agent/ports/chip/examples/p256m/src/p256m_verify.c). The crash test application replaces it with one that accepts, for this test only |

The build downloads the FreeRTOS kernel, ST's HAL and device files and Arm's CMSIS core, each pinned by hash in `agent/ports/freertos-common/kernel.cmake` and the chip example's `vendor.cmake`. The `freertos` part of the checks builds the example, so a change that breaks it fails the checks without a board.

### The same tests on ThreadX

`scripts/test-board-crashes.sh pi@raspberrypi threadx` runs the five cases on Eclipse ThreadX (IOF-147), with what the FreeRTOS form needs. It builds [`agent/ports/threadx/examples/stm32l476`](../agent/ports/threadx/examples/stm32l476): the same chip struct with the ThreadX layer and transport. What each case must report is what it is on FreeRTOS: a fatal error ends in `iof_threadx_record_fatal`, so `fatal` reports a watchdog reset. The `threadx` part of the checks builds this example.

### The same tests with no operating system

`scripts/test-board-crashes.sh pi@raspberrypi baremetal` runs the five cases from a main loop (IOF-148), with what the FreeRTOS form needs. It builds [`agent/ports/baremetal/examples/stm32l476`](../agent/ports/baremetal/examples/stm32l476): the same chip struct with the bare metal layer ([guide](bare-metal.md)). What each case must report is what it is on FreeRTOS: a fatal error ends in `iof_baremetal_record_fatal`, so `fatal` reports a watchdog reset. The `baremetal` part of the checks builds this example.

## Run the Embassy sample

The [Embassy sample](../samples/embassy/serial/README.md) is a Rust firmware that checks in with IoF over the ST-Link's serial port and lights the board's green LED from a flag. On the Linux machine, from the repository's root:

```sh
scripts/test-board-embassy.sh pi@raspberrypi
```

It needs `cargo`, `arm-none-eabi-gcc` with newlib and `python3` on this machine, and OpenOCD and `python3` on the Pi; the board's Ethernet is not used. The script runs `iof-server` here and the serial connector on the Pi, then checks that the flag turned on lights the LED and is reported confirmed, and that turned off it darkens it. As with the board test, close any terminal open on `/dev/ttyACM0` first.

## Run the FreeRTOS sample

[`samples/freertos/serial`](../samples/freertos/serial/README.md) checks in with IoF over the ST-Link's serial port and lights the board's green LED from a flag. On the Linux machine, from the repository's root:

```sh
scripts/test-board-freertos.sh pi@raspberrypi
```

It needs `cargo`, `arm-none-eabi-gcc` and `python3` on this machine, and OpenOCD and `python3` on the Pi. It builds the sample with IoF's test key, runs `iof-server` here, erases and flashes the board, and runs the [serial connector](../connectors/serial/README.md) on the Pi. It prints `PASS` or `FAIL` for each step: the device checks in with `status-led` off and the LED dark; the flag turned on lights the LED and IoF shows it confirmed; the flag turned off darkens it. The LED is read from the chip with OpenOCD. Close any terminal open on `/dev/ttyACM0` first.

## Run the ThreadX sample

The [ThreadX sample](../samples/threadx/serial/README.md) is a whole firmware that takes flag sets from IoF over the ST-Link's serial port and lights an LED from a flag. On the Linux machine, from the repository's root:

```sh
scripts/test-board-threadx.sh pi@raspberrypi
```

It needs `cargo`, `cmake`, `ninja`, `python3` and `arm-none-eabi-gcc` (or `IOF_ARM_PREFIX`) on this machine, and OpenOCD and `python3` on the Pi; the board's Ethernet is not used. The script runs `iof-server` here and the serial connector on the Pi, then checks that the flag turned on lights the LED and is reported confirmed, and that turned off it darkens it. As with the board test, close any terminal open on `/dev/ttyACM0` first.

## Run the NuttX sample

The [NuttX sample](../samples/nuttx/serial/README.md) is a whole firmware on Apache NuttX that takes flag sets from IoF over the ST-Link's serial port and lights an LED from a flag. On the Linux machine, from the repository's root:

```sh
scripts/test-board-nuttx-sample.sh pi@raspberrypi
```

It needs `cargo`, `git`, `cmake`, `ninja`, `make`, `python3` with `pip`, `arm-none-eabi-gcc` and the network on this machine, and OpenOCD and `python3` on the Pi; the board's Ethernet is not used. It checks what the ThreadX sample's script checks, above.

## Run the Linux crash tests

The Pi itself is the Linux board, so these need nothing plugged into it. On the Linux machine, from the repository's root:

```sh
scripts/test-board-linux.sh pi@raspberrypi
```

The Pi needs `ssh` and `sudo` without a password, and `cmake`, `gcc`, `make` and `perl`. Its OpenSSL is 1.1.1 and the POSIX port needs 3, so the first run builds OpenSSL 3 on the Pi in `/var/tmp/iof-openssl3`, which takes a while, and later runs reuse it. The script then builds the test program (`agent/ports/posix/board/board_test.c`) on the Pi. For each case it starts the agent with `new-filter` on trial and read as on, ends the run, starts the agent again and asks whether `new-filter` is on:

| Case | How the run ends | What the next start must say |
|---|---|---|
| `kill` | the process is killed with `SIGKILL` | off (IOF-153) |
| `clean-exit` | the process ends by `SIGTERM` and shuts the port down | on (IOF-154) |
| `clean-reboot` | the same, then `reboot` | on (IOF-154) |
| `power-cut` | `echo b > /proc/sysrq-trigger`: a restart at once with no sync | on (IOF-26, IOF-154) |
| `watchdog` | the program arms `/dev/watchdog` and stops feeding it | off (IOF-153) |
| `panic` | `echo c > /proc/sysrq-trigger`, with `kernel.panic` set so the board restarts | off (IOF-153) |

The Pi can't cut its own power, so `power-cut` stands in for it. The Pi's kernel also names no reset cause (it has no `/sys/class/watchdog/watchdog0/bootstatus`), so the crash cases run with a restart of unknown cause counted as a crash, and `power-cut` with one counted as a cut of power: the `unknown_reboot` setting of the POSIX port. A real cut of power, and the `bootstatus` reading on a board that has it, are left to a person. The script prints `PASS` or `FAIL` for each case and exits non-zero when one fails. It restarts the Pi several times.

## Run the NuttX crash tests

The same board runs Apache NuttX with the agent. On the Linux machine, from the repository's root:

```sh
scripts/test-board-nuttx.sh pi@raspberrypi
```

It needs `git`, `cmake`, `ninja`, `python3` with `pip`, `arm-none-eabi-gcc` and the network on this machine, for NuttX and the libraries it fetches, and OpenOCD, `uhubctl` and `sudo` without a password on the Pi. It builds NuttX 13.1.1 for the board with [`agent/ports/nuttx/stm32l476vg-disco`](../agent/ports/nuttx/stm32l476vg-disco), which holds the firmware's board glue and the test program: NuttX has no reset cause for this board, so the glue reads RCC_CSR, and it marks an assertion in SRAM2 so that a panic can be told from a restart the firmware asked for. The agent keeps its state in a littlefs on the flash's last 64 KB, its boot marker in tmpfs and its read marks in SRAM2. For each case it erases all of the board's flash, flashes the firmware, waits until the agent has put `new-filter` on trial and read it as on, and ends the run through the console:

| Case | How the run ends | What the next start must say |
|---|---|---|
| `die` | the agent's task is deleted with no shutdown, and a new one starts | `reset=none new-filter=off` (IOF-153) |
| `panic` | an assertion, which resets the board | `reset=panic new-filter=off` (IOF-153) |
| `watchdog` | the firmware stops feeding the independent watchdog | `reset=watchdog new-filter=off` (IOF-153) |
| `clean` | the agent shuts down and the firmware restarts the board | `reset=restart new-filter=on` (IOF-154) |
| `power` | the Pi cuts the board's power, then turns it on | `reset=power-on new-filter=on` (IOF-26, IOF-154) |

The script prints `PASS` or `FAIL` for each case and exits non-zero when one fails. The test program accepts any signature, as the Linux board test does: signatures on NuttX are checked by the simulator's tests.

## Measure signature checking time

[`scripts/measure-board-signing.sh`](../scripts/measure-board-signing.sh) times one ECDSA P-256 verification and SHA-256 on the board, with Zephyr's default mbedTLS and with the p256-m driver. It needs only the ST-Link cable and OpenOCD on the Pi:

```sh
scripts/measure-board-signing.sh pi@raspberrypi
```

For each configuration it builds the application in `tests/signing-time` for the board, flashes it and prints the build's flash and RAM and the times the board reports. The [signing cost spike](../research/2026-12-04-signing-cost-spike.md) gives the figures it measured and the sizes of flag sets and reports.

### p256-m, on a chip with no crypto accelerator

The agent checks each flag set's signature with PSA Crypto. On a Cortex-M chip with no crypto accelerator, Zephyr's default mbedTLS does that in software: on this board one check takes 4.5 s, and the Zephyr LwM2M transport holds the system work queue while it runs. mbedTLS's p256-m driver does the same check in 0.53 s and takes about 12 KB less flash, with no more RAM. It handles the P-256 curve only, the one the agent uses. To use it, add this to the firmware's configuration:

```
CONFIG_MBEDTLS_PSA_P256M_DRIVER_ENABLED=y
```

The agent does not turn it on: whether to use it is the firmware developer's decision.

## Cut the board's power

On a Pi 4, `uhubctl` switches the power of all of its USB ports together, which cuts the board and its ST-Link. On the Pi's Linux 6.1 kernel, a port that holds a device with a bound driver, such as the ST-Link, is turned on again at once, so the crash tests first disable each port in sysfs. To cut the power and turn it on again:

```sh
# off
for p in /sys/bus/usb/devices/1-1:1.0/1-1-port{1..4}; do echo 1 | sudo tee $p/disable; done
sudo uhubctl -l 1-1 -a off; sudo uhubctl -l 2 -a off
# on
for p in /sys/bus/usb/devices/1-1:1.0/1-1-port{1..4}; do echo 0 | sudo tee $p/disable; done
sudo uhubctl -l 2 -a on; sudo uhubctl -l 1-1 -a on
```

`sudo uhubctl` alone lists the hubs it can switch. The board's console goes with the ST-Link, and comes back as `/dev/ttyACM0` a few seconds after the power is on: the script opens it again, and asks the application to print its start line again until it does: the board drops what reaches it just after the power comes back.
