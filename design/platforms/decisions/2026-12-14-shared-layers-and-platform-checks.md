# Platforms: what platforms share belongs to none, and each platform has its own checks

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-14 |
| Author | Noah Grant |
| Design | [platforms design](../../platforms.md) |
| Requirements | IOF-60, IOF-61, IOF-127, IOF-147, IOF-148, IOF-149, IOF-150, IOF-151, IOF-152, IOF-155 |

## Decision

Code that more than one platform builds is in a folder of its own under `agent/ports`, which belongs to no platform: `chip`, with its worked examples, `freertos-common` and `posix`. The platform the tests run on is no port, so it is with the rest of what tests share, in `agent/test-support/platform`. No platform's port, sample or example builds a file out of another platform's folder, and a shared folder builds on no platform's. A check holds the repository to it.

Each platform has checks of its own, in CI jobs of its own: its tests on Linux, its firmware, its footprint and its end-to-end run. The core's checks hold the core, the shared folders and the tests' platform. A change to one platform runs its checks and no other platform's. A change to a shared folder runs the core's and every platform that builds it.

## Context

The task that gives flag sets to the core on a FreeRTOS kernel was in the FreeRTOS port, named its transport, though ESP-IDF builds it on a kernel of its own, and NuttX's reset cause was in the POSIX port. The STM32L476's chip struct was in the FreeRTOS example, though ThreadX and bare metal build it. Three samples each had a copy of the software signature check.

The checks followed the folders. The core's built and tested every port, and Zephyr's built the firmware of FreeRTOS, ThreadX and bare metal with the compiler of its image, so a change to any of them ran the checks of all.

Serial, MQTT, BLE and LwM2M are the transports. The task is what they use, so it is named the FreeRTOS task: `iof/freertos_task.h` and `iof_freertos_task_start`.

IoF has no users yet, so a header can change its name and place with nothing left behind at the old one.

## Alternatives

**Keep shared code in the port that had it first, and only split the checks.** Nothing moves. It lost because a change to FreeRTOS's folder would still have to run ESP-IDF's checks, and the folder would not say which of its files are FreeRTOS's alone.

**A copy in each platform.** Each platform stands alone. It lost because copies drift, as the signature check's had, in the release of Mbed TLS.

**One `common` folder for every platform.** One place to look. It lost because a change to any file in it would run every platform, and the FreeRTOS task is of no use to ThreadX. `freertos-common` is for the platforms with a FreeRTOS kernel alone.

**Measure the footprint of the chip systems with the compiler already installed for NuttX.** One compiler less to fetch. It lost because the published figures would move with no change to the code. The jobs fetch the Arm compiler of the Zephyr SDK release that Zephyr's image has, alone, and Zephyr's checks fail when the two releases differ.
