# Add IoF to a Zephyr application

<!-- group: Add to firmware -->

Add the IoF agent to a Zephyr application, from a line in its `west.yml` to a device that takes flag sets. This is for the firmware developer, and the flag sets come through the application's LwM2M client. The [agent design](../design/agent.md) says how the agent works; this guide says what the application gives it.

Two complete applications follow these steps:

- [`samples/zephyr/lwm2m`](../samples/zephyr/lwm2m) takes IoF from its [`west.yml`](../samples/zephyr/lwm2m/west.yml), as your application will, and builds on `native_sim`. The checks build it that way on every change.
- [`tests/end-to-end/device`](../tests/end-to-end/device) is the device of the end-to-end test, which takes flag sets from a real IoF server through the Leshan connector, on `native_sim` and on a board.

## 1. Add IoF to `west.yml`

IoF needs Zephyr 4.3, with the `mbedtls` module for PSA Crypto and the `zcbor` module, which the agent decodes flag sets with. If your manifest imports Zephyr's with a `name-allowlist`, add both to it:

```yaml
    - name: zephyr
      url: https://github.com/zephyrproject-rtos/zephyr
      revision: v4.3.0
      import:
        name-allowlist:
          - mbedtls
          - zcbor
```

Then list IoF, pinned to a release tag from its [releases](https://github.com/noahdgrant/iof/releases):

<!-- x-release-please-start-version -->
```yaml
    - name: iof
      url: https://github.com/noahdgrant/iof
      revision: v0.5.0
      path: modules/lib/iof
```
<!-- x-release-please-end -->

Run `west update`. West registers IoF as a Zephyr module through the [`zephyr/module.yml`](../zephyr/module.yml) at its root, so the build finds the agent with no module path in your `CMakeLists.txt`. An application outside a west workspace names IoF's root in `ZEPHYR_EXTRA_MODULES` instead, as IoF's own tests do.

## 2. Set the agent's settings

Turn the agent on with `CONFIG_IOF=y`. It needs `CONFIG_FLASH=y`, `CONFIG_FLASH_MAP=y` and `CONFIG_FLASH_PAGE_LAYOUT`, which a flash driver that has a page layout turns on by default.

The settings below have no default, because the right value depends on your product. The build stops, naming the setting, when one is missing or not a whole number above 0. [`agent/ports/zephyr/Kconfig`](../agent/ports/zephyr/Kconfig) holds each one's help.

| Setting | What it decides | What you weigh |
|---|---|---|
| `CONFIG_IOF_RETAINED_SIZE` | The RAM, kept across a restart, that records which flags on trial the firmware read in this boot, so a crash reverts those. | It must be at least `IOF_RETAINED_BYTES(n)` for `n` declared flags, from [`iof/platform.h`](../agent/core/include/iof/platform.h): four bytes a flag and twelve more. A smaller size fails the build. Leave room for the flags you will add in later firmware. |
| `CONFIG_IOF_RECEIVE_BUFFER_SIZE` | The RAM that holds a flag set while the agent checks its signature, so the largest flag set the device takes. | A set grows with each flag your firmware declares, by a few bytes whatever its name; each release's notes give the sizes. A larger set is refused. Against it, the RAM you can spare. |
| `CONFIG_IOF_SET_SLOT_SIZE` | The flash for each of the two slots the agent keeps flag sets in: the one it holds and the one it saves. | The same largest flag set, and the flash budget: the agent's flash is the `iof,partition` partition (step 3), which must hold both slots and each flag's record. |
| `CONFIG_IOF_SET_PIECE_SIZE` | The size of the pieces a flag set is stored in, one record each. | The piece size plus 13 bytes must fit one record of the store, which is at most one erase page of the partition less NVS's overhead. Each flag's record, its name plus your firmware version plus 11 bytes, 4 more with `CONFIG_IOF_READ_MARKS_IN_FLASH` and 8 more when any flag has a condition, must fit one piece. Larger pieces write fewer records. A firmware update that makes it smaller treats the stored flag set and flag records as damaged. |
| `CONFIG_IOF_CONTACT_LIMIT_S` | The powered-on seconds without server contact after which the flags on trial that the firmware read revert. | How long your device can go without a check-in in normal use, against how long a device cut off from you should keep running a new behaviour nobody has confirmed. Time powered off does not count. Or set `CONFIG_IOF_CONTACT_LIMIT_NEVER=y` instead, and lost contact reverts nothing. |
| `CONFIG_IOF_CONTACT_SAVE_S` | How often the powered-on time without contact is saved to flash, so it adds up across restarts. | Flash wear against the time a restart forgets. It must be shorter than `CONFIG_IOF_CONTACT_LIMIT_S`, or the build fails. Not set with `CONFIG_IOF_CONTACT_LIMIT_NEVER`. |
| `CONFIG_IOF_LWM2M_OBJECT_ID` | The LwM2M object, from 1 to 65534, that carries flag sets and reports. | An ID no other object of your client uses. The integrator configures the connector with the same one. |
| `CONFIG_IOF_LWM2M_REPORT_SIZE` | The largest report the LwM2M transport sends. It holds two buffers of this size. | A full report lists every declared flag, so it grows with them and their names. A larger report is not sent until the size is raised. |

The last two exist only with the LwM2M transport, which `CONFIG_IOF_LWM2M` turns on whenever `CONFIG_LWM2M` is.

One setting has a default: `CONFIG_IOF_READ_MARKS_IN_FLASH`, off. Turn it on for a chip that clears RAM on a watchdog reset. The agent then records the reads in flash, and a fatal error waits for the watchdog, which you must then run (step 3).

## 3. Give it its devicetree and subsystems

The agent stores flags in the flash partition that the chosen node `iof,partition` names. Its size is the agent's flash budget. A board overlay names it:

```dts
/ {
	chosen {
		iof,partition = &storage_partition;
	};
};
```

The build stops when the node is missing. Give IoF a partition of its own, not one another subsystem uses.

The agent tells a crash from a power loss by the reset cause, through `hwinfo`: a watchdog or processor lockup reset is a crash. To catch a hang, run your chip's watchdog, enabled in the devicetree as for any Zephyr application, and feed it from your firmware. With `CONFIG_IOF_READ_MARKS_IN_FLASH` a watchdog is required, because a fatal error then waits for it.

`CONFIG_IOF` turns on these subsystems: NVS, which stores flags; `hwinfo`, which reads the reset cause; zcbor; and PSA Crypto with ECDSA, SHA-256 and P-256 public keys, which checks signatures. On LwM2M 1.1 with SenML JSON off it also turns on SenML CBOR, which reports are sent with.

## 4. Declare flags, start the agent and read a flag

The firmware's interface is in [`agent/core/include/iof`](../agent/core/include/iof) and the Zephyr package's in [`agent/ports/zephyr/include/iof`](../agent/ports/zephyr/include/iof).

**Declare the flags** as files, one for each, in a folder of your application, such as `flags/`. A file's name is the name the operator gives the flag in IoF, and its extension is the kind, `live` or `restart`; the file may be empty or say what the flag is for:

```
flags/
  new-filter.live
  new-modem.restart
```

Name the folder in `prj.conf`, relative to the application:

```
CONFIG_IOF_FLAGS_DIR="flags"
```

The build writes the header from the folder, so two branches that each add a flag add two files and never conflict. A flag's C name is its name in upper case with each character a C name can't hold turned into `_`: `new-filter` is `IOF_FLAG_NEW_FILTER`. The build fails, naming the files, when a name is not a letter followed by letters, digits, `.`, `_` and `-`, when an extension is not a kind, or when two names make one C name, such as `a-b` and `a_b`. It also fails when two names have the same identifier, the 32-bit hash that a flag set carries in place of the name, such as `costarring` and `liquid`; IoF refuses the second of them too. [`agent/core/iof_flags.cmake`](../agent/core/iof_flags.cmake) says the rest.

A firmware that prefers one hand-written header can still write one, as [`iof/flags.h`](../agent/core/include/iof/flags.h) shows, and name it with `zephyr_compile_definitions("IOF_FLAGS_HEADER=\"app_flags.h\"")` instead of setting `CONFIG_IOF_FLAGS_DIR`.

A live flag changes while the firmware runs. A restart flag changes at the next start, and a firmware with one must define `iof_app_restart_pending`, which the agent calls when a change waits for a restart, or the build fails to link. The agent never restarts the device itself.

**Define the callbacks** of [`iof/iof.h`](../agent/core/include/iof/iof.h): `iof_app_flag_changed`, called when a live flag turns on or off, and `iof_app_report_ready`, called when a report waits to be sent.

**Start the agent** early in `main`, before the LwM2M client:

1. Fill a `struct iof_platform` with `iof_zephyr_platform` from [`iof/zephyr.h`](../agent/ports/zephyr/include/iof/zephyr.h). When it returns `-ENOTSUP`, your chip reports neither a watchdog nor a lockup reset cause, so set `reset_was_crash` and `reset_handled` to a crash test of your own. Until you do, the agent does not start and every flag reads off.
2. Call `iof_init` with a `struct iof_config`: the platform, the device ID, your firmware's version and the device's hardware revision, and the operator's public keys. The device ID must be the one the connector gives IoF; with the Leshan connector it is the LwM2M endpoint name. The install guide shows how the operator [prints the public key](install.md#3-write-the-configuration-and-the-signing-key) and its ID, as a `struct iof_key` of [`iof/key.h`](../agent/core/include/iof/key.h) holds them. List two keys to rotate them with a firmware update.

**Read a flag** with `iof_flag_is_on(IOF_FLAG_<NAME>)`. It reads off before `iof_init`, when `iof_init` fails, and until a valid flag set turns it on, and it needs no server contact. A flag turned on is on trial: once the behaviour behind it has run and works, call `iof_flag_confirm`; when it fails, call `iof_flag_fail`, which turns it off.

**Or confirm on a condition,** for a flag you have no confirm call for yet. Write `confirm-after-seconds 86400`, `confirm-after-boots 3` or both in the flag's file, or set `CONFIG_IOF_CONFIRM_AFTER_S` and `CONFIG_IOF_CONFIRM_AFTER_BOOTS` for every flag whose file states none; either way set `CONFIG_IOF_CONFIRM_SAVE_S`, how often the counted time is saved. IoF chooses none of these. The agent then confirms the flag once it has read on and been on for that long, or through that many boots with no crash, and with both parts once both hold. A crash or a failure before then reverts it as before, a firmware update starts the count again, and IoF shows that the condition confirmed it. Choose a condition longer than a fault takes to appear, as a confirmed flag is no longer reverted.

**Lost contact and conditions** need no call from you. Unless the build sets `CONFIG_IOF_CONTACT_LIMIT_NEVER` and leaves `CONFIG_IOF_CONFIRM_SAVE_S` unset, the Zephyr package calls the core's `iof_core_tick` itself, on the system work queue, at intervals of half the shorter of `CONFIG_IOF_CONTACT_SAVE_S` and `CONFIG_IOF_CONFIRM_SAVE_S`. Neither your firmware nor a transport has to, whether the transport is IoF's or your own. That call counts the time without server contact, saves it, and reverts flags once the limit passes, and it counts what each condition waits for and confirms a flag once it holds, so your flag callbacks run on that queue then: give its stack room for them and a flash write.

**At a crash**, call `iof_record_fatal` from your fatal error handler, then restart. It leaves a mark that the default crash test of `iof_zephyr_platform` reads, so the next start reverts the flags on trial that were read as on:

```c
void k_sys_fatal_error_handler(unsigned int reason, const struct arch_esf *esf)
{
	iof_record_fatal();
	sys_reboot(SYS_REBOOT_COLD);
}
```

A watchdog or lockup reset needs nothing from the firmware. A power loss or a restart the firmware makes on purpose reverts nothing. A crash test of your own, set in step 1, never sees that mark: it must find the crash itself, such as from a mark of its own in RAM a restart keeps. The sample's test, for `native_sim` only, finds none, so a crash there reverts nothing; do not copy it to a board.

## 5. Connect it to the LwM2M client

The LwM2M transport, in [`iof/lwm2m.h`](../agent/ports/zephyr/include/iof/lwm2m.h), adds IoF's object to your application's own client; it opens no connection of its own. Your application:

- passes every event of its registration callback to `iof_lwm2m_rd_event`, and every event of its observe callback to `iof_lwm2m_observe_event`, the two callbacks it gives `lwm2m_rd_client_start`;
- calls `iof_lwm2m_report_send` when its own policy says to send a report, such as after `iof_app_report_ready`. A report that is not delivered stays pending, so call it again later, for example after the next registration update.

The transport works with a client built for LwM2M 1.0 or 1.1. On 1.1 it sends reports by Send; on 1.0 the server observes the report resource, and the reports go as notifications. The agent checks each flag set on the system work queue, so give that queue's stack room for a signature check.

On the server side, the integrator attaches IoF's [Leshan connector](../connectors/lwm2m-leshan/README.md), configured with your object ID, or writes a connector with the [connector guide](connector.md).

## 6. Or connect it over BLE

A device with no IP connection reaches IoF through a gateway in radio range. The BLE transport, in [`iof/ble.h`](../agent/ports/zephyr/include/iof/ble.h), adds one GATT service to your application's own Bluetooth stack; the [BLE design](../design/ble.md) gives the service. Set `CONFIG_BT_PERIPHERAL=y` and `CONFIG_IOF_BLE=y`, and set `CONFIG_IOF_BLE_REPORT_SIZE`, the largest report the transport sends. Your application:

- calls `bt_enable`, then `iof_ble_init` with the device ID it gave `iof_init`;
- calls `iof_ble_advertise` with advertising parameters of its own when its policy says the device should reach IoF. A gateway that sees the advertisement connects, and the device sends its pending report, or a message of no bytes when it has none. That is how often a flag change can reach it, so it is the same trade of battery against delay as the LwM2M update period;
- calls `iof_ble_report_send` when a report becomes ready while a gateway is still connected, such as after `iof_app_report_ready`. A report the gateway never answers stays pending and goes at the next contact.

The transport serves one gateway at a time. Set `CONFIG_IOF_BLE_REQUIRE_ENCRYPTION=y` to make a gateway pair and bond with the device before it can use the service; without it, anyone in radio range can write the service's Control characteristic, which counts as server contact. The flag sets themselves are signed either way.

On the gateway side, the integrator runs the [BLE gateway](../connectors/ble-gateway/README.md) on a Linux computer with BlueZ, or the [Zephyr gateway](../connectors/ble-gateway/zephyr-radio/README.md) with the same program on a host.

## 7. Or connect it over MQTT

A fleet whose devices already speak MQTT reaches IoF through its own broker. The MQTT transport, in [`iof/mqtt.h`](../agent/ports/zephyr/include/iof/mqtt.h), uses your application's own Zephyr MQTT client, on MQTT 3.1.1 or 5, whichever it connects with; the [MQTT design](../design/mqtt.md) says how. Set `CONFIG_MQTT_LIB=y` and `CONFIG_IOF_MQTT=y`, and set `CONFIG_IOF_MQTT_REPORT_SIZE`, the largest report the transport sends. Your application:

- calls `iof_mqtt_init` before the client connects, with the client, the check-in and flag set topics, for which IoF has no default, and a packet identifier it keeps for the transport;
- passes every event of its client's callback to `iof_mqtt_event`, and skips each one for which it returns true;
- calls `iof_mqtt_check_in` when its own policy says, such as after `iof_app_report_ready` and at intervals. A flag change reaches the device only after a check-in, so the interval is the same trade of data against delay as the LwM2M update period.

On the server side, the integrator runs a connector such as the [MQTT connector](../connectors/mqtt/README.md), whose README gives the topics. The device of the MQTT end-to-end test, [`tests/end-to-end/mqtt-device`](../tests/end-to-end/mqtt-device), is a complete application.

**AWS IoT Device Shadow.** A device on AWS IoT can carry IoF's messages in its shadow instead, through the [AWS IoT Device Shadow connector](../connectors/aws-shadow/README.md); the [design](../design/aws-shadow.md) says how. Set `CONFIG_IOF_MQTT_SHADOW=y` and `CONFIG_IOF_MQTT_SHADOW_DOCUMENT_SIZE`, the largest shadow document the transport sends or takes, held twice in RAM: the delta of the largest set and the accepted document of the largest report, each in base64, a third larger, with what the service adds. Give `iof_mqtt_init` a `shadow` with the key the integrator chose and the shadow's accepted and rejected topics, the shadow's `update` as the check-in topic and its `update/delta` as the flag set topic. IoF sets no default for any of them, and the thing name is the device ID:

```c
#define SHADOW IOF_MQTT_AWS_NAMED_SHADOW("sensor-7", "iof")
static const struct iof_mqtt_shadow shadow = {
	.key = "iof",
	.accepted_topic = SHADOW "update/accepted",
	.rejected_topic = SHADOW "update/rejected",
};
static const struct iof_mqtt_config mqtt_config = {
	.client = &client,
	.check_in_topic = SHADOW "update",
	.flag_set_topic = SHADOW "update/delta",
	.message_id = 1,
	.shadow = &shadow,
};
```

`IOF_MQTT_AWS_SHADOW("sensor-7")` is the classic shadow's. The transport takes every message on the three topics, so keep your own state in another shadow. The report is delivered when the service accepts it, not on the PUBACK. Connect to AWS IoT with TLS and the device's certificate, as your application already does. The device of the AWS IoT Device Shadow end-to-end test is the MQTT one built with its `overlay-shadow.conf`.

**Azure IoT Hub device twins.** A device on IoT Hub can carry IoF's messages in its device twin instead, through the [Azure IoT Hub device twin connector](../connectors/azure-twin/README.md); the [design](../design/azure-twin.md) says how. Set `CONFIG_IOF_MQTT_TWIN=y` and `CONFIG_IOF_MQTT_TWIN_DOCUMENT_SIZE`, the largest document the transport sends or takes, held twice in RAM: the full twin the transport asks for at each connection, with the largest set and the largest report, each in base64, a third larger, and your application's properties. Give `iof_mqtt_init` a `twin` with the key the integrator chose, and no topics: the transport uses IoT Hub's. IoF sets no default for the key, and the IoT Hub device ID is the device ID:

```c
static const struct iof_mqtt_twin twin = {.key = "iof"};
static const struct iof_mqtt_config mqtt_config = {
	.client = &client,
	.message_id = 1,
	.twin = &twin,
};
```

Connect to IoT Hub as your application already does: with TLS on port 8883, the device ID as the client ID, `<hub>.azure-devices.net/<device ID>/?api-version=2021-04-12` as the user name, and the device's signature or certificate. The transport takes every twin answer and desired patch on the connection, so keep your own state in reported properties you never need answered. The report is delivered when IoT Hub answers it with 204, not on the PUBACK. A build may have both modes, but a configuration gives a `shadow` or a `twin`, not both. The device of the Azure IoT Hub device twin end-to-end test is the MQTT one built with its `overlay-twin.conf`.

## 8. Or connect it over a serial link

A device on a UART can reach IoF through the [serial connector](../connectors/serial/README.md), with the serial example transport in [`iof/serial.h`](../agent/ports/zephyr/include/iof/serial.h). The package does not build it. Your application adds `agent/ports/zephyr/src/serial.c` and `agent/core/src/serial_frame.c` to its build, sets `CONFIG_UART_INTERRUPT_DRIVEN=y`, and defines two sizes, for which IoF has no default:

- `IOF_SERIAL_RECEIVE_SIZE`, the largest flag set it takes, as large as `CONFIG_IOF_RECEIVE_BUFFER_SIZE`;
- `IOF_SERIAL_REPORT_SIZE`, the largest report it sends.

Call `iof_serial_start` once `iof_init` has succeeded, and `iof_serial_report_send` when your policy says to send a report. [`tests/end-to-end/serial-device`](../tests/end-to-end/serial-device) is a complete application.
