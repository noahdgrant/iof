# Zephyr gateway

The radio of a gateway that runs Zephyr (IOF-143). A Zephyr application, a GATT client, scans for devices that advertise IoF's service, connects to one, reads its ID, subscribes to its reports, and relays between the radio and a host over a UART, in the frames "The gateways" in the [BLE design](../../../design/ble/v1.1.md) lists. The host runs the [BLE gateway](../README.md) program with `--board-file` (or `--board-tcp` behind a bridge), which holds the connector key and calls IoF. The board never holds the key and only relays bytes it cannot read.

It serves one device at a time: while one is connected, it scans for no other. A device that does not complete a step of its connection, discovery, ID read or subscription within `CONFIG_IOF_GATEWAY_STEP_TIMEOUT_MS` is dropped, and the board scans again. A write the host asks for is answered Done once the device has taken it, or Failed, so the host sends one at a time.

## Build it

The application needs a board with a Bluetooth controller and a UART that is not its console. `boards/` has one overlay for each board it supports; to add a board, name the UART in `iof,gateway-uart` and turn that board's console off, as `boards/nrf52840dk_nrf52840.conf` does.

```sh
west build -b nrf52840dk/nrf52840 connectors/ble-gateway-example/zephyr-radio
```

| Board | UART |
|---|---|
| `native_sim` | The second pseudo-terminal UART, `uart1` |
| `nrf52840dk/nrf52840` | `uart0`, the one on the debugger's virtual COM port, so the console is off |

`scripts/check-zephyr.sh` builds it for both boards. It runs on a board, or on `native_sim` with Zephyr's BLE simulation, where there is one: no CI job has a radio, so the radio code builds in CI and runs on hardware.

The build sets `CONFIG_IOF_GATEWAY_STEP_TIMEOUT_MS`, `CONFIG_IOF_GATEWAY_MAX_FRAME` (the largest frame body the board takes, at least the chunk payload plus 2) and `CONFIG_IOF_GATEWAY_RX_BUFFER_SIZE`, in `prj.conf`. None has a default, and a build that leaves one out fails. Its scan and connection parameters are Zephyr's defaults, which suit a gateway in the same room as its devices.
