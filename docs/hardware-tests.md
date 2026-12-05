# Run the hardware tests

The agent's tests run on one real Zephyr board (IOF-50): the STM32L476 Discovery kit, which Zephyr 4.3 calls `stm32l476g_disco`. A Raspberry Pi 4 is the test controller. [Agent design 1.5](../design/agent/v1.5.md) says why. This guide sets up the rig and runs the end-to-end happy path on the board with [`scripts/test-board.sh`](../scripts/test-board.sh).

## What you need

- The STM32L476 Discovery kit (32L476GDISCOVERY).
- A Raspberry Pi 4 on Raspberry Pi OS 11, that you reach with `ssh` without a password.
- Two USB cables: USB-A to mini-B, and USB-A to micro-B. The micro-B one must carry data, not only power.
- A Linux machine to run the script on, with a Zephyr 4.3 workspace (`scripts/zephyr-workspace.sh`, then set `ZEPHYR_BASE`), the Zephyr SDK, `cargo`, the JDK that `connectors/leshan/.java-version` names, and `python3`. It may be behind NAT: the Pi reaches it through `ssh -R`.

## 1. Connect the board

Plug both of the board's USB ports into the Pi:

- the ST-Link port (mini-B), which powers the board, flashes it and carries its console;
- the USB OTG port (micro-B), on which the board runs Ethernet (CDC-NCM).

The board's console is the ST-Link's serial port, `/dev/ttyACM0` on the Pi, at 115200 baud.

## 2. Set up the Pi

Install what the script runs on the Pi:

```sh
sudo apt install openocd socat openjdk-17-jre-headless uhubctl
```

Flash with OpenOCD. `st-flash` 1.6.1, the version Raspberry Pi OS 11 has, fails on this chip with a flash loader error. `uhubctl` is not used by the board test: it cuts the board's power for the power-cut tests, below.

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
3. starts on the Pi the Leshan server with the reference connector, `socat` from UDP port 5683 on the board's link to it, and one reader of the board's console;
4. flashes the device with OpenOCD and starts it.

It prints `PASS` or `FAIL` for each step: the first set reaches IoF at registration with the flag off, then the flag turned on is run and confirmed, as IoF and the board both say. A failed step shows the logs of the board, Leshan and iof-server. The script exits non-zero when a step fails, and stops what it started on the Pi when it ends.

Only one program may read the console at a time: two readers split its bytes. Close any terminal open on `/dev/ttyACM0` before you run the script.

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

On a Pi 4, `uhubctl` switches the power of all of its USB ports together, which cuts the board and its ST-Link:

```sh
sudo uhubctl                     # lists the hubs it can switch, and the board on its port
sudo uhubctl -l <hub> -a off     # <hub> is the location it lists, such as 1-1
sudo uhubctl -l <hub> -a on
```
