# Chip layer

The layer shared by the operating systems with no driver model of their own: FreeRTOS, ThreadX and bare metal (IOF-149). It is not a port to one chip. The [platforms design](../../../design/platforms.md#the-chip-struct) says how it fits between the core and those layers.

IoF ships no drivers for these systems. The firmware developer fills in `struct iof_chip` over their chip's HAL: storage, the signature check, retained memory, the crash test and the watchdog. An operating system's layer adds `struct iof_chip_os`: its lock, unlock and uptime. `iof_chip_platform()` checks that every required member is set and joins the two into the core's platform interface. [`include/iof/chip.h`](include/iof/chip.h) says what each member must do.

The [FreeRTOS](../freertos/README.md), ThreadX and [bare metal](../baremetal/README.md) layers and the ESP-IDF port build on it, so a firmware developer writes only the chip struct. [`chip_stm32l476.c`](examples/stm32l476/src/chip_stm32l476.c) fills it in for the STM32L476 Discovery kit, and the [bare metal guide](../../../docs/bare-metal.md) says how to build it in.

`src/ticks.h` widens a tick count that wraps, for a layer's uptime. `test/chip_test.c` tests the layer on Linux. [`p256m_verify.c`](examples/p256m/src/p256m_verify.h) is the struct's signature check in software, for a chip with no driver for it, with SHA-256 and p256-m from Mbed TLS. The samples build it and the published footprint counts it.

The MQTT samples that run on a computer share [`chip_posix.c`](examples/posix/src/chip_posix.h), the chip struct filled in over the [POSIX port](../posix), and the pin of their MQTT client, [coreMQTT](examples/coremqtt/coremqtt.cmake).

The layer and its examples belong to no platform, so their tests are in the `core` part of the checks.
