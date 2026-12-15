# A POSIX platform layer for the agent, for Linux and NuttX

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all how a crash is told from a power cut |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | `agent/ports/posix` |
| Related | [Agent design](agent.md); [Protocol design](protocol.md); [Hardware tests guide](../docs/hardware-tests.md) |

## Summary

A platform layer for the agent core on any POSIX system, shared by the Linux agent (IOF-151) and the NuttX agent (IOF-152). It keeps flag sets in files in a directory the firmware developer names, keeps the read marks in a file on a RAM file system or in memory the firmware gives, tells a crash from a power cut with a record of how the last run ended and the board's reset cause, and checks signatures with OpenSSL on Linux and mbedTLS on NuttX. It costs a directory of small files to keep apart from the application's, and a call from the firmware when it shuts down on purpose. Version 1.2 adds what NuttX has no equivalent for: a boot marker where Linux has a boot ID, mbedTLS where Linux has OpenSSL, memory the firmware keeps where Linux has a mapped file, and NuttX's reset cause where Linux has the watchdog's `bootstatus`. The rule that tells a crash from a power cut is the same.

## Problem

`agent/test-support/platform` is a test platform: its store lives in the process and its crashes are simulated. A Linux device or gateway needs a platform that survives a restart of the process and of the board. On Linux the three ways a run ends that the requirements treat differently look alike to a program: a process that dies abnormally, a kernel panic or watchdog reset, and a power cut all leave no trace in the process's own memory. A clean shutdown must revert nothing (IOF-154), and a power cut on its own must revert nothing (IOF-26).

## Requirements

### Goals

- IOF-16, IOF-17: records survive a restart of the process and of the board, and a write leaves the old record or the new one whole.
- IOF-25, IOF-133, IOF-153: a process that dies abnormally, a kernel panic and a watchdog reset each revert the flags on trial that were read; when the reads can't be told, every flag on trial.
- IOF-26, IOF-154: a clean shutdown or restart, and a power cut, revert nothing.
- IOF-36: signatures are checked with the system's crypto library: OpenSSL on Linux, mbedTLS on NuttX.
- IOF-62, IOF-138: a Linux or NuttX device gets its flag sets and sends its reports through the MQTT client it already has, on topics the firmware developer names.
- IOF-127, IOF-155: written in C on the core, which stays free of any platform.
- IOF-128: the crash test stays replaceable.
- IOF-152, IOF-153, IOF-154: the same crash rule on NuttX, with no change to the core: an agent task that dies abnormally, an assertion or panic that resets the board and a watchdog reset revert the flags read on trial; a clean restart and a power cut do not.

### Non-goals

- **A raw flash partition as the store** (a unit choice below). The store is a directory; a partition is reachable through a file system on it.
- **A process supervisor or watchdog.** The firmware or the system starts the agent again and feeds the watchdog.
- **Board support in NuttX.** Whether a board's NuttX answers `board_reset_cause`, and its watchdog, are the board's. The firmware developer fills in what the board lacks, as on Linux.
- **A build for NuttX's Make system.** The glue is for its CMake build.

## Constraints

| Constraint | Source |
|---|---|
| The core calls only the platform interface | [Agent design](agent.md) |
| One store write is atomic across a power cut | [Agent design](agent.md), IOF-17 |
| `store_read` returns `IOF_ERR_NOT_FOUND` for a missing record and only then | [Agent design](agent.md) |
| Memory and files in RAM are empty after a board restart; a board's reset cause may be unavailable | Linux behaviour |
| The firmware developer decides what depends on the product, and IoF sets no default where a wrong one is unsafe | IoF's rules |

## Design

### Store

One file per record, `r<id>.rec` in the state directory, made when missing, mode 0600. A file is a header (the bytes `IOF1`, the record's length, its CRC-32) and the record. A write goes to `r<id>.tmp`, is flushed with `fsync`, is renamed over the old file, and the directory is flushed. A power cut before the rename leaves the old file and a temporary file, which the next open removes; one after leaves the new file. A file whose header, length or CRC is wrong, or whose record is longer than the buffer, fails to read with an error that is not `IOF_ERR_NOT_FOUND`, so the core treats damage as damage and starts with every flag off. The directory belongs to the agent. The record limit is a setting the firmware developer gives.

### Retained memory

A file the firmware developer names, mapped shared into the process. It outlives a process that dies, and it is empty after a board restart when the file is on a RAM file system such as `/run`, which is what that path should be. A file of another size is made new and zeroed. The core's read marks are therefore exact across a process death. Across a kernel panic or a watchdog reset they are lost, the core can't tell which flags were read, and by IOF-133 every flag on trial reverts, which includes flags the firmware did not read. This is the safe side of IOF-153 and the price of memory that forgets. A board whose retained memory survives a reset (a RAM region kept by the bootloader, mapped as a file) points the path there and gets exact marks; a build can instead keep the marks in flash (`IOF_READ_MARKS_IN_FLASH`, agent design).

On a system where mapping a file is not available or not wanted, the firmware gives the memory itself (`retained_memory`: aligned to 4 bytes, `retained_len` long, kept for as long as the agent runs), such as a no-init RAM section on a microcontroller. The port then maps nothing. The memory holds power-up garbage after a restart of the board; the core takes a retained region that is not its own for lost read marks, so a watchdog reset or a panic reverts every flag on trial (IOF-133), and a power cut reverts nothing because the crash test, not the marks, decides whether to revert.

### Telling how the last run ended

The state directory holds a run record: the state and the boot ID of the run that wrote it. The boot ID is `/proc/sys/kernel/random/boot_id`, or the file a test names. Open reads the record, decides, and writes `running` (or `crashed`) for this run. The firmware calls `iof_posix_shutdown` when it stops on purpose, which writes `clean`.

| Record found | Crash? |
|---|---|
| None: a first start | No |
| `clean` | No, whatever the board says |
| `crashed`: an earlier open found a crash and it was not handled | Yes, until `reset_handled` writes `running` |
| `running`, the same boot ID | Yes: the process died and the board stayed up (IOF-153) |
| `running`, another boot ID, the board says a watchdog or a panic | Yes (IOF-25, IOF-153) |
| `running`, another boot ID, the board says power or a requested restart | No (IOF-26, IOF-154) |
| `running`, another boot ID, the board says nothing | What the firmware developer chose |

A boot ID that can't be read counts as another boot. NuttX has no boot ID, so the firmware names a boot marker (`boot_marker_path`), a file on a RAM file system such as tmpfs. An open that finds the marker reads the boot ID from it: the same boot as the run before. One that does not find it is the first open since the board restarted: it makes the marker with the ID `m<n>`, where `n` is one more than the number in the last run's record, so the new ID always differs from the last run's, and it needs no random numbers or clock. A marker that can't be made leaves the boot unnamed, which counts as another boot, so the board's cause decides. The board's answer comes from a function the firmware developer may give. IoF supplies one that reads the watchdog's `bootstatus`, `/sys/class/watchdog/watchdog0/bootstatus`, for the card-reset bit. A kernel panic is named by a function of the developer's own, such as one that looks in pstore, since boards differ. On NuttX, `iof_nuttx_reset_cause` asks `boardctl(BOARDIOC_RESET_CAUSE)` and maps the answer: a watchdog reset is a watchdog; a software reset that names an assert or a panic as its reason is a panic; a power-on, brown-out, pin, deep-sleep or low-power reset, and a software reset for a reboot, a bootloader, a recovery, a factory restore or a thermal reboot, are power or a requested restart; anything else, or a board that does not answer, is nothing. It needs `CONFIG_BOARDCTL_RESET_CAUSE`, which needs an architecture that has a reset and a board that answers, and NuttX only reports an assert as a software reset with that reason when the firmware builds NuttX to reset on assert (`CONFIG_BOARD_RESET_ON_ASSERT`); otherwise an assertion halts the board and a person or the watchdog restarts it. With no cause function the answer is nothing. When the board says nothing, a cut of power and a panic look alike, and a board can't meet both IOF-26 and IOF-153 for them. The developer chooses which to accept as the setting `unknown_reboot`, and the port refuses to open without one. The same function can replace the whole crash test (IOF-128) through the platform's `reset_was_crash`.

### The rest of the interface

`verify_p256` is OpenSSL 3 libcrypto's ECDSA P-256 over SHA-256, the check the test platform already used, or mbedTLS 3's when the build defines `IOF_POSIX_MBEDTLS` (NuttX carries mbedTLS 3; mbedTLS 4 is not tried). Both answer the same signed vector. `lock` and `unlock` are a recursive mutex, since the core may take its lock inside a callback. `uptime_s` is the seconds since the port opened, on the clock that counts suspend. `in_interrupt` is always false: a process has no interrupts, and a signal handler must not read a flag in a build with read marks in flash.

### NuttX

NuttX gives the POSIX calls this port uses, so one source serves both. `agent/ports/nuttx` builds it into NuttX's CMake build as an external application; `sources.cmake` there lists the core, the zcbor release the other builds use, the port, the transport and, with `CONFIG_BOARDCTL_RESET_CAUSE`, the reset cause, for a firmware to build with its own flags header and settings. NuttX links every program into one image, so the agent is one library and the tests are builtin programs that share it.

The differences from Linux, and nothing else:

| | Linux | NuttX |
|---|---|---|
| Signatures | OpenSSL 3 | mbedTLS 3 (`IOF_POSIX_MBEDTLS`) |
| The boot | `/proc/sys/kernel/random/boot_id` | A boot marker on tmpfs (`boot_marker_path`) |
| The board's cause | The watchdog's `bootstatus` | `boardctl(BOARDIOC_RESET_CAUSE)` (`iof_nuttx_reset_cause`) |
| Retained memory | A mapped file on `/run` | A mapped file on tmpfs, or memory the firmware keeps (`retained_memory`) |
| The agent dies | A process dies, the board stays up | A task is killed in a protected or kernel build with the board up (the same boot, a crash); in a flat build an assert or a fault resets or halts the board (the board's cause) |

The STM32L476 Discovery kit's NuttX (13.1.1) has no `board_reset_cause`. A firmware for it gives a `reset_cause` of its own that reads the reset flags in RCC_CSR, or sets `unknown_reboot` and accepts that a power cut and a panic look alike (IOF-26 against IOF-153), as the Linux section says.

`agent/ports/nuttx/stm32l476vg-disco` is that firmware's glue and the board test, which `scripts/test-board-nuttx.sh` builds and runs on the kit of the hardware rig. The glue reads RCC_CSR once a boot and clears it: a watchdog flag is a watchdog reset, the BOR flag (which a power-up sets, with the pin flag) is a power-on, and the software reset flag is a panic when the last two words of SRAM2 hold a mark that `board_crashdump` left, and a restart the firmware asked for when they do not. NuttX calls `board_crashdump` from an assertion before it resets the board (`CONFIG_BOARD_CRASHDUMP_CUSTOM`, `CONFIG_BOARD_RESET_ON_ASSERT=2`); the mark is two words so that the garbage SRAM2 holds after a power-up is unlikely to pass for it. The agent's retained memory is the words below the mark: the chip keeps SRAM2 through a reset and NuttX does not use it, so a panic or a watchdog reset leaves the read marks exact. The state directory is a littlefs on the flash's last 64 KB, through NuttX's on-chip flash MTD, and the boot marker is in tmpfs. The kit's NuttX defines no `board_reset`, which `boardctl` and an assertion call, so the glue defines it with `up_systemreset`. The test sets `unknown_reboot` to a crash, the safe side, though every reset on this chip carries a flag and none is unknown.

The transport is the MQTT one of the next section and builds unchanged on NuttX. The firmware's MQTT client on NuttX, such as MQTT-C from NuttX's apps, gives it a publish function; the transport links no library.

### Transports

A Linux or NuttX device already has a client for its device server. The first transport on both uses the existing MQTT client (IOF-62), because MQTT clients on Linux (Paho, Mosquitto) are common, need no object model, and the MQTT connector exists. There is no LwM2M transport on either until an open-source client is there to build on (IOF-336). The serial transport (`agent/ports/posix/include/iof/posix_serial.h`), over a serial port the firmware has opened, and the MQTT rules shared with other ports are in the [transports design](transports.md).

The transport (`agent/ports/posix/include/iof/mqtt.h`) runs no network code and links no MQTT library. The firmware developer gives it a function that publishes a message at QoS 1, not retained, and passes it what the client receives (`iof_mqtt_receive`) and the broker's PUBACK of a check-in (`iof_mqtt_published`). That keeps it independent of the library, which is the firmware's choice, and testable with a fake client.

The topics are those of the MQTT connector, `ROOT/<device ID>/check-in`, `flag-set` and `refusal`, with the root the firmware developer names; IoF sets no default (IOF-138). The firmware subscribes its client to the `flag-set` and `refusal` topics on every connection, before it checks in, using `iof_mqtt_flag_set_topic` and `iof_mqtt_refusal_topic`.

- A flag set on the `flag-set` topic goes whole to `iof_core_receive` in the caller's thread, and is server contact. The result is in the next report.
- A report goes out as a check-in when the firmware calls `iof_mqtt_report_send` (IOF-101). With nothing pending it sends nothing (IOF-19). `iof_mqtt_check_in` sends an empty check-in instead, for a firmware that wants its flag set and has nothing to say; only the firmware's call makes it.
- One report is in flight. Until the broker's PUBACK, a second send returns busy. The PUBACK calls `iof_core_report_delivered` and counts as server contact. A message on the `refusal` topic drops the report in flight, which stays pending to be sent again.
- A refused publish leaves the report pending. A report larger than the buffer the firmware gives stays pending and returns `IOF_ERR_TOO_SMALL`.

MQTT 3.1.1 and 5 (IOF-137) differ only inside the client, which the transport never sees, so one transport serves both. The end-to-end test through a real broker, and the Zephyr MQTT transport, are other units'. The transport is tested here with a fake client and the real core; it is not yet tested against a broker or the connector.

## Alternatives considered

**A raw flash partition as the store.** Fewest layers. It lost to a directory because a partition needs a write-leveling and atomic-update layer the board's file system already gives, and a file works on a board with no spare partition and in CI. A file system on a partition covers it.

**A single file for all records, rewritten whole.** Fewer files. It lost because every write copies every record, and a write of one flag's state would risk the rest.

**One port for Linux, a second for NuttX.** It lost because both are POSIX and the code is the same; the differences are four small settings, and a second port would copy the store and the crash rule and let them drift.

**A boot ID from a clock or a random number on NuttX.** A time of boot looks the simplest. It lost because a NuttX board with no RTC starts at the same time every boot, so two boots would look alike and a power cut would read as a process death. A counter in the run record needs neither.

**mbedTLS on Linux too.** One crypto library everywhere. It lost because a Linux device already carries OpenSSL, and a second library in its image costs more than a conditional in one file.

**Guess a crash from the process's exit status.** A supervisor knows how a process ended. It lost because the agent starts again after a board restart too, when no supervisor was watching, and because the record needs no supervisor.

**Treat every unclean end as a crash.** Off is the safe state. It lost because IOF-26 says a power cut reverts nothing, and a flag reverted by every power cut can't be kept on in a field with a poor supply.

**A default for the unknown end.** Simpler for the developer. It lost because either default is wrong for some board, and IoF sets no default where a wrong one is unsafe.

## Failure modes and risks

| Failure | What happens |
|---|---|
| Power cut during a write | The old record or the new one; a stale temporary file is removed at the next open |
| A record file is damaged | The read fails, the core starts with every flag off |
| The run record can't be written at open | Open fails, the agent doesn't start, every flag reads off |
| The run record can't be written by `reset_handled` | The crash is handled again at the next open, which reverts only what is on trial |
| The firmware never calls `iof_posix_shutdown` | Every orderly restart looks like an unclean end; with `IOF_POSIX_UNKNOWN_IS_CRASH` it reverts, with the other it follows the board's cause |
| The board's file system ignores `fsync` | An atomic write is not guaranteed; the firmware developer picks a file system that honours it |
| The client refuses a publish, or the broker never acknowledges it | The report stays pending; the firmware sends again on its own policy |
| A hostile or wrong message on the device's topics | A flag set is checked by the core as any other; a refusal only drops the report in flight, which stays pending |
| Kernel panic with retained memory in RAM | Every flag on trial reverts, read or not (IOF-133) |
| The boot marker is on storage that keeps files across a power cut | A power cut looks like the process dying with the board up: a crash, every flag read on trial reverts. This is the safe side; the marker belongs on a RAM file system |
| The boot marker can't be made | The boot is unnamed and counts as another: the board's cause or `unknown_reboot` decides |
| A NuttX board that answers no reset cause | `unknown_reboot` decides, and the open refuses to start without it |
| The firmware's retained memory is not 4-byte aligned | Open fails, the agent doesn't start |
| A kernel panic the board can't name, with `UNKNOWN_IS_POWER_CUT` | No revert; the developer chose it |

## Security

New entry points are the files in the state directory and the retained file. Nothing in them is trusted for authority: a flag set is verified again at each start, and a damaged or planted file reads as damage. Someone who can write the directory can clear a revert, as with flash on any device (agent design, Security). Files are made 0600 and the directory 0700. The boot ID and cause files are read as plain text with fixed-size buffers.

## Validation

- **Records:** read, overwrite, delete, limits, damaged files, a stale temporary file and a writer killed with SIGKILL during writes, which leaves one whole record.
- **How a run ends, with no fork:** the same cases as below with a task's death a port freed with no shutdown, a restart of the board a removed boot marker and power-up garbage in the firmware's memory, with the core on the port. It runs on Linux in `ctest` and on NuttX's simulator.
- **NuttX's reset cause:** each cause boardctl names, mapped, on Linux against a copy of NuttX's header, since the simulator has no board that answers.
- **The signature check:** a signature made with the `openssl` tool, accepted whole and in parts, and refused when the message, the signature or the key is altered, with OpenSSL and with mbedTLS on Linux and on NuttX's simulator.
- **NuttX's simulator in CI:** `scripts/test-nuttx.sh` builds NuttX 13.1.1 with the agent and runs the restart, signature and MQTT programs, in NuttX's own checks.
- **How a run ends:** a child process that aborts, a clean shutdown, and a restart with each cause the board can name and each choice for an unknown one, with the agent core on the port in each case (a flag on trial that was read reverts after a process death, is kept after a clean shutdown and after a power cut, and reverts with the rest after a panic).
- **The agent's tests on Linux:** the core's own tests run on the test platform in CI; the port's signature check is the same code, which the shared signed vectors check with real signatures.
- **Real board, Linux:** crash and power-cut tests on a Linux board, the Raspberry Pi of the hardware rig being one (the board unit's guide), with a watchdog reset, a kernel panic, a process killed, a clean reboot and a cut of power, each with a flag on trial read.
- **Real board, NuttX:** `scripts/test-board-nuttx.sh` on the STM32L476 Discovery kit: the agent's task deleted with no shutdown, an assertion, a watchdog reset, a clean restart and a cut of the board's power by the Pi, each with a flag on trial read, then the next start's cause and whether the flag is on (hardware tests guide).

## Rollout and back-out

1. The platform layer and its tests.
2. A transport on Linux.
3. The hardware tests on the Raspberry Pi.
4. NuttX on its simulator, with mbedTLS, a boot marker and the reset cause (this version).
5. The crash and power-cut tests on an STM32L476 Discovery kit running NuttX (this version).

**Back-out:** a Linux agent is the developer's own firmware, so a bad flag is handled by disabling it. The records are the core's, which an older agent reads.

## Open questions

- Not yet tried on NuttX: an ESP32 board, a real MQTT broker, and signature checking on the board.

## References

- [Agent design](agent.md)
- [NuttX `boardctl`, `BOARDIOC_RESET_CAUSE`](https://github.com/apache/nuttx/blob/nuttx-13.1.1/include/sys/boardctl.h)
- [Linux watchdog API, `bootstatus`](https://www.kernel.org/doc/html/latest/watchdog/watchdog-api.html)
