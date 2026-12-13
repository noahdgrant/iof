# ESP-IDF: the agent as a component on ESP-IDF's own drivers

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all how a crash is told from a power cut and what NVS guarantees |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | [`agent/ports/esp-idf/iof`](../agent/ports/esp-idf/iof/include/iof/esp_idf.h) |
| Related | [Platforms design](platforms.md); [Agent design](agent.md) |

## Summary

The agent runs under ESP-IDF on any ESP32 as one ESP-IDF component, `iof`. The component builds the agent core, the chip layer and the FreeRTOS transport of the [platforms design](platforms.md) from their own folders, unchanged, and adds one file that fills `struct iof_chip` from ESP-IDF's own drivers: NVS for the store, RTC memory for retained memory, the reset reason for the crash test and mbedTLS for signatures. Unlike a chip with no driver model, ESP-IDF has these, so the firmware developer writes no chip struct (IOF-149 does not apply here), but may replace any member of it. The tests run on QEMU, which needs no board; the run on a real ESP32 waits for a board (IOF-61). Version 1.1 also publishes the component to the ESP Component Registry, so a firmware adds it with `idf.py add-dependency noahdgrant/iof` and needs no checkout.

## Problem

IOF-61 asks that the agent run under ESP-IDF on any ESP32, with its tests passing on an ESP32 board. ESP-IDF's FreeRTOS, flash, reset reasons and crypto are the ESP-IDF's own, so the platform interface of the core can be filled from them once, for every ESP32. The core must not change (IOF-127, IOF-155). ESP-IDF developers add components from the ESP Component Registry, and a package there holds one folder, while the component builds sources from several.

## Requirements

### Goals

- IOF-61: an ESP-IDF component builds the agent with no change to the core, and the agent's tests, the core's own among them, pass without a board.
- IOF-155: the layer is C, on the core.
- IOF-127: the core stays free of ESP-IDF.
- IOF-25, IOF-26, IOF-27, IOF-153 do not change in meaning: a panic and a watchdog reset revert the flags read on trial, and a power cut reverts none.
- IOF-17: a flag set applies whole or not at all, as NVS makes one write atomic.
- IOF-128: the crash test can be replaced.
- IOF-31, IOF-51, IOF-52: the build settings the agent asks for still have no default.
- IOF-61: a firmware takes the component from the ESP Component Registry and needs nothing else from the repository.

### Non-goals

- **A run on a real ESP32 board.** The board is not chosen. That run is a Should, waits for Noah Grant to find a board and blocks nothing else. It reuses the test app of this design.
- **A `git` dependency of the component manager.** It copies one folder, and in the repository the component builds sources from elsewhere. A firmware uses the registry package or a checkout.
- **A transport of its own.** The FreeRTOS transport carries any link; the MQTT and BLE transports on ESP-IDF are in the [transports design](transports.md), and there is no LwM2M one (IOF-336).
- **Read marks in flash** (`IOF_READ_MARKS_IN_FLASH`). RTC memory keeps its contents through every reset but a power-on, so the mode for chips that clear memory is not offered.
- **ESP-IDF's other storage.** A raw partition would need a record log of IoF's own, which NVS already is.

## Constraints

| Constraint | Source |
|---|---|
| The core has no operating system | IOF-127 |
| The agent never restarts the device | IOF-86 |
| The consumer sets any value that depends on the product | AGENTS.md |
| ESP-IDF's FreeRTOS takes a spinlock for a critical section, and its headers sit under `freertos/` | [ESP-IDF FreeRTOS](https://docs.espressif.com/projects/esp-idf/en/v5.4.2/esp32/api-reference/system/freertos_idf.html) |
| NVS keys are at most 15 characters, and a blob write is atomic | [NVS](https://docs.espressif.com/projects/esp-idf/en/v5.4.2/esp32/api-reference/storage/nvs_flash.html) |

## Architecture

```mermaid
flowchart TD
    F[Firmware] --> C[Agent core]
    L[Link the firmware supplies] --> T[FreeRTOS transport]
    T --> C
    C -->|platform interface| X[Chip layer]
    E[ESP-IDF layer: NVS, RTC memory, reset reason, mbedTLS] --> X
    S[FreeRTOS mutex, esp_timer] --> X
```

| Part | Folder | May depend on |
|---|---|---|
| ESP-IDF layer and component | `agent/ports/esp-idf` | Chip layer, FreeRTOS transport, core and ESP-IDF |

## Design

### The component

`agent/ports/esp-idf/iof` is an ESP-IDF component. ESP-IDF names a component after its folder, so the folder is named `iof`. A firmware adds it from the registry, or to `EXTRA_COMPONENT_DIRS` from a checkout of the repository, and names `iof` in the `REQUIRES` of the components that use the agent. Its `CMakeLists.txt` takes the core's sources from `agent/core/sources.cmake`, as the Zephyr package does, and zcbor from `agent/zcbor.cmake`. Every file that includes `iof/iof.h` includes the firmware's flag header, so the firmware adds that header's folder to the component's public include path; the steps are in [`iof/esp_idf.h`](../agent/ports/esp-idf/iof/include/iof/esp_idf.h). Its `Kconfig` holds every build setting. Each setting with no default (the contact limit, storage sizes, retained size, record size, transport sizes, flag header) fails the build when left at 0 or empty, as on Zephyr (IOF-31). The FreeRTOS transport builds with the same settings; a small `shim/` folder gives it the bare FreeRTOS header names it includes.

### The registry package

`scripts/pack-esp-idf-component.sh` stages the component's folder, then copies the core, the chip layer, the FreeRTOS transport and `zcbor.cmake` into its `agent/` folder, laid out as in the repository, adds the licence and packs it with Espressif's `compote`. Only files git tracks are copied, so nothing a local build left behind is published. The component's `CMakeLists.txt` builds from `agent/` inside its own folder when that holds the core's sources, and from the repository's `agent/` otherwise, so the checkout keeps one copy of each source.

The component manager puts a registry component in a folder named `noahdgrant__iof`. `REQUIRES` still takes `iof`, but reading a property of the component, as the step that adds the flag header does, needs `noahdgrant__iof`. The package's `README.md` says so.

`idf_component.yml` carries the repository's one version, which a release writes and `scripts/check-release-version.py` checks. It names ESP-IDF 5.3 or later and the chips the component is offered for. zcbor is not in the package: as in a checkout, the first build downloads it.

A release uploads the package from its tag (`scripts/publish-esp-idf-component.sh`; [release guide](../docs/release.md)).

### The layer

`iof_esp_idf_chip` fills `struct iof_chip`, and `iof_esp_idf_platform` joins it with a recursive mutex in static memory and `esp_timer`, whose 64-bit count does not wrap, through `iof_chip_platform`.

| Member | ESP-IDF |
|---|---|
| Store | One NVS blob per record in the namespace `iof`, keyed `r` and the record number in eight hex digits. NVS writes a new blob before it drops the old, so a power cut leaves the old record or the new. The firmware calls `nvs_flash_init` first; the layer never erases the partition, which holds the application's data |
| Signature | mbedTLS ECDSA over the SHA-256 of the parts in order. The 65-byte key must lie on the curve to be read |
| Retained memory | An `RTC_NOINIT_ATTR` array of `CONFIG_IOF_RETAINED_SIZE` bytes; on a chip with no RTC memory, such as the ESP32-C2, a `__NOINIT_ATTR` one, because `RTC_NOINIT_ATTR` is empty there. A software, panic or watchdog reset keeps it; a power-on leaves it undefined, which the agent's read marks check for |
| Crash test | `esp_reset_reason`, kept until the agent handles it, as below. Not a crash: power-on, brownout, the reset pin, `esp_restart`, deep sleep. A crash: every other reason, a panic, either watchdog and a CPU lockup among them |
| Watchdog | `abort`, whose panic handler reboots with the panic reason |
| In interrupt | `xPortInIsrContext` |

### An unhandled crash

`esp_reset_reason` tells only how the last boot ended, and a firmware may restart or sleep before the agent has handled a crash, or the agent may fail to save the revert. So the layer keeps the crash until `reset_handled`:

1. A startup init function (`ESP_SYSTEM_INIT_FN`), before `app_main` and after the constructor that reads the reset reason, notes a crash in a word beside the read marks. A power-on clears the word, which is undefined then.
2. `iof_esp_idf_chip` saves a noted crash to NVS under the key `crash`, and takes one NVS holds. This outlives what clears RAM: a power cut, and deep sleep on a chip with no RTC memory. The read marks are lost with the RAM, so every flag on trial reverts (IOF-133).
3. `reset_handled` clears both.

### Fatal error

ESP-IDF already ends a fatal error, a failed assert or a stack overflow in its panic handler, which reboots with the reason `ESP_RST_PANIC` when `CONFIG_ESP_SYSTEM_PANIC` is a rebooting setting, the default. So the firmware calls nothing from its own handler, and there is no counterpart of `iof_freertos_record_fatal`. The FreeRTOS layer's source with that name is not built here, because it takes a critical section with no spinlock.

## Alternatives considered

**Note the crash from a constructor of the layer's own.** It needs no private header. It lost because ESP-IDF reads the reset reason in a constructor too, and the order between the two is the linker's: on QEMU ours ran first and read a power-on as a crash. `ESP_SYSTEM_INIT_FN` is in a header ESP-IDF calls private, so a later ESP-IDF may change it, which the build would show.

**A raw flash partition with a log of IoF's own.** IoF would own wear and recovery. It lost because NVS is ESP-IDF's tested store for exactly this, with atomic blob writes, and IOF-17 asks only for atomicity.

**Read marks in flash.** It would serve a chip that clears memory. It lost because RTC memory survives every reset that matters, and the option costs flash writes at each start.

**Treat a reason ESP-IDF can't name as a power cut.** It would never revert on a lost reading. It lost because off is the safe state, so an unnamed reset reverts.

**Move the sources the component builds into its folder.** No packing step. It lost because the core, the chip layer and the transport serve every platform, not ESP-IDF alone.

**Keep a committed copy of them in the component's folder.** A `git` dependency would then work. It lost because two copies of one source drift apart.

**Publish the core as a component of its own, which `iof` depends on.** Another port could reuse it. It lost because nothing else needs it yet, and two packages must then be released in step.

**Name the component through the component manager's `override_path`.** The firmware's manifest would list `iof` and point at the folder. It lost because ESP-IDF still registers the component under its folder's name.

**Reuse the FreeRTOS layer's `iof_freertos_platform`.** One less file. It lost because that file enters a critical section with no spinlock, which ESP-IDF's SMP kernel requires, and `esp_timer` already gives uptime without a wrap to handle.

## Failure modes and risks

| Failure | Detection | Behaviour | Reach |
|---|---|---|---|
| A build setting is 0 or empty | CMake | The build stops | A build |
| `iof_esp_idf_chip` before `nvs_flash_init` | `IOF_ERR_STORE` | The agent does not start, so every flag reads off | A build |
| The panic setting halts instead of rebooting | **None** | The device waits for a watchdog or for power; a power-on reverts nothing | A build |
| NVS partition full or damaged | A failed write or read | `IOF_ERR_STORE` from the core: no flag set applies, flags read off | A device |
| A reset reason is read as power-on that was a crash | **None** | A crash reverts nothing | A build |
| Power is lost, or a chip with no RTC memory sleeps deeply, after a crash and before `iof_esp_idf_chip` | **None** | The crash is forgotten | A device |
| RTC memory is lost without a power-on | The agent's read marks check it | Every flag on trial reverts at the next crash (IOF-133) | A device |
| The package lacks a file the build needs | The build against the packed copy, in CI | The check fails before a release | A change request |
| The upload fails | The release job | The release stays a draft until the job passes | A release |
| No `IDF_COMPONENT_API_TOKEN` | The release job | A notice; the release goes out with nothing uploaded | A release |

## Privacy

The layer stores flag sets and records of the agent in the device's own NVS, and sends nothing.

## Security

**New entry point:** none; flag set bytes come through the FreeRTOS transport and are checked as there. The signature check is security-critical: it uses mbedTLS's ECDSA verify and returns 0 only when every step succeeds, so an unreadable key or signature fails.

**Publishing:** the registry token is a repository secret that only the upload step of the release workflow receives. The package holds tracked files and the licence only.

## Validation

- **Host, in the core part:** against stand-ins for NVS, the reset reason, `esp_timer` and FreeRTOS's mutex, the store's round trip, missing record and only then, a failed write that keeps the old record, a record over the maximum, every reset reason, an unhandled crash through later resets and lost RAM, a replaced crash test, the platform, the refusals and the abort; the build settings with none refused.
- **The agent on QEMU for the ESP32, in CI** (`scripts/check-esp-idf.sh`, `test_app`): the layer's store, signature vectors made by another implementation and the platform; then flag sets signed with the shared test key, delivered through the FreeRTOS transport, over six boots. A panic, followed by an `esp_restart` before the agent starts, reverts the flag read on trial and not the unread or the confirmed one; a task watchdog reset reverts the flags read in that boot; `esp_restart` reverts nothing; and a power cut, which on QEMU is stopping it and starting it again on the same flash, reverts nothing and leaves the trial going (IOF-25, IOF-26, IOF-27, IOF-61, IOF-153).
- **Builds, in CI** (the same script): each setting with no default left unset, a retained size not a multiple of 4, a save interval not shorter than the limit and a restart flag with no handler must fail; "never" must build; and the ESP32-C2 and ESP32-C3 must build with the retained words in the section a reset keeps. No code runs on those two chips.
- **The core's own tests on QEMU, in CI** (`core_test_app`): each test under `agent/core/test`, unchanged, built against the component and run on the ESP32, with signatures checked by the layer's mbedTLS call. They run on the Linux port's in-memory device, as on the host, with external RAM for their large buffers, so they are not meant for a board without it. The builds under other settings, such as read marks in flash, stay host tests.
- **The registry package, in CI** (the same script): the component is packed and `test_app` is built, outside the repository, against the unpacked package as its `noahdgrant/iof` dependency, and the build fails if it compiled a file of the checkout. The package is built, not run.
- **The upload, on the host:** with `compote` stood in for, no token, a failed upload, a version the manifest does not carry and the command that uploads. No test reaches the registry.
- **A real ESP32 board:** `test_app`, cutting the power when it says to, when a board is chosen. Not yet run.

On QEMU `test_app` is built for one core and without the interrupt watchdog (`sdkconfig.qemu`). With two cores, ESP-IDF stops the other core before it touches flash and QEMU's second core did not always answer; and with the guest timed by the host's clock, the interrupt watchdog fired on a busy host with nothing wrong. The agent over two cores is therefore tested only by a board run.

## Rollout and back-out

1. The component and its layer, with the host test.
2. The test apps on QEMU, in CI.
3. The registry package and its upload at each release.
4. A board run, when a board is chosen.

**Back-out:** nothing in the core, the chip layer or the Zephyr package depends on the component, so removing `agent/ports/esp-idf` and the CI job backs it out. Removing the release job stops the uploads. A version already uploaded stays in the registry until its owner yanks it there.

## Open questions

None.

## References

- [Platforms design](platforms.md)
- [ESP Component Registry](https://components.espressif.com)
- [ESP-IDF NVS](https://docs.espressif.com/projects/esp-idf/en/v5.4.2/esp32/api-reference/storage/nvs_flash.html)
- [ESP-IDF on QEMU](https://docs.espressif.com/projects/esp-idf/en/v5.4.2/esp32/api-guides/tools/qemu.html)
