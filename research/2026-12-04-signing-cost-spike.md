# Spike: signing cost and set size on a Cortex-M board

> **Historical record.** This is a dated record of research done while IoF was planned, kept because approved requirements and designs cite it. It is not maintained and may be out of date: the [requirements](../requirements/iof/) and [designs](../design/) say what IoF does now.

Date: 2026-12-04. Gives firmware developers the figures to set their flash and RAM budgets (IOF-51, IOF-52), and gives a real board's figures to set beside the emulated board's in the release notes (IOF-100); the release notes themselves are unchanged. Design: [protocol design 1.1](../design/protocol/v1.1.md), whose flag set is a COSE_Sign1 message signed with ECDSA P-256 (ESP256).

Code: the timing application [`tests/signing-time`](../tests/signing-time/), run on the board by [`scripts/measure-board-signing.sh`](../scripts/measure-board-signing.sh), and the size measurement [`research/spikes/set-size/run.sh`](spikes/set-size/run.sh).

## Question

On a Cortex-M board with no crypto accelerator, how long does checking a flag set's signature take, how much flash and RAM does the agent take, and how large are flag sets and reports as the number of flags grows?

## Answer

- One P-256 verification takes 4.5 s with Zephyr's default mbedTLS, and 0.53 s with the p256-m driver. Hashing the set is small beside it: about 1.4 ms for 1 KB.
- The agent takes 39 520 bytes of flash with the default mbedTLS and 27 356 bytes with p256-m, and 4 484 bytes of RAM at a 1 KB slot. p256-m changes flash, not RAM.
- A signed flag set grows by 23 bytes a flag, 31 with a version range on each. A full report grows by 48 bytes a flag. At 100 flags the set is 2.4 to 3.2 KB and the full report 4.9 KB.

IoF sets no maximum on any of them. The firmware developer sets the receive buffer, the slot size and the report size from the number of flags their firmware will hold, and chooses p256-m or not.

## What ran

- **Board**: the STM32L476 Discovery kit (`stm32l476g_disco`), a Cortex-M4F at 80 MHz with no crypto accelerator, the board [the hardware tests](../docs/hardware-tests.md) use, through the same Raspberry Pi rig.
- **Software**: Zephyr 4.3.0, Zephyr SDK 0.17.0 (`arm-zephyr-eabi-gcc` 12.2.0), PSA Crypto from Zephyr's mbedTLS module.
- **Timing**: the application makes a P-256 key with PSA, signs a SHA-256 hash with it, and times `psa_verify_hash` ten times, and `psa_hash_compute` ten times for each of 256, 512 and 1024 bytes, with Zephyr's timing functions. Its board overlay turns on the RNG and the 48 MHz clock it takes, as the end-to-end device's does.
- **Flash and RAM**: `scripts/footprint.sh stm32l476g_disco` and `scripts/footprint.sh stm32l476g_disco tests/signing-time/p256m.conf`, which build the application in `tests/footprint` for the board without the agent and with `tests/footprint/iof.conf`, and give the difference, as `scripts/footprint.sh` does for `mps2/an385`. The board's overlay puts the agent's partition in the last 32 KB of flash.
- **Sizes**: the server's encoder (`server/iof-protocol`) writes each signed set, and the agent core on the Linux port, with that many live flags declared, takes it and writes its reports.

## Signature checking time

Measured on the board on 2026-12-04, with `scripts/measure-board-signing.sh`.

| mbedTLS configuration | P-256 verify (min / mean / max of 10) | SHA-256, 1 KB | Application flash |
|---|---|---|---|
| Zephyr's default (`-Os`) | 4485 / 4489 / 4491 ms | 1380 µs | 43.3 KB |
| `CONFIG_MBEDTLS_HAVE_ASM` | 4140 / 4142 / 4146 ms | 1310 µs | 43.0 KB |
| `CONFIG_MBEDTLS_HAVE_ASM` and `CONFIG_SPEED_OPTIMIZATIONS` | 3672 / 3674 / 3678 ms | 1314 µs | 49.5 KB |
| p256-m (`CONFIG_MBEDTLS_PSA_P256M_DRIVER_ENABLED`) | 525 / 525 / 525 ms | 1381 µs | 29.8 KB |
| p256-m and `CONFIG_SPEED_OPTIMIZATIONS` | 497 / 497 / 497 ms | 1312 µs | 33.8 KB |

SHA-256 at the default settings: 445 µs for 256 bytes, 759 µs for 512 bytes, 1380 µs for 1024 bytes, so about 1.2 µs a byte. `CONFIG_MBEDTLS_ECP_NIST_OPTIM` could not be set: its dependencies are not met in this configuration. `scripts/measure-board-signing.sh` runs the first and the fourth rows, the two `scripts/check-zephyr.sh` builds.

The agent checks one signature for each flag set it receives, over a hash of the whole set. At 100 flags that is about 3 ms of hashing and one verification, so the verification is the cost, and it does not grow with the set.

## The agent's flash and RAM on the board

What the agent adds to the application in `tests/footprint`, built in the workspace on 2026-12-04 and given again by `scripts/footprint.sh stm32l476g_disco`, with `tests/signing-time/p256m.conf` as its second argument for p256-m. The figures for `mps2/an385` are `scripts/footprint.sh`'s at the same commit. The agent here is the core and the Zephyr platform layer with the PSA Crypto it selects, without a transport. The slot sizes are examples, not defaults.

| Target | mbedTLS | Slot size (example) | Flash | RAM | Flag set storage (flash) |
|---|---|---|---|---|---|
| `stm32l476g_disco` | Zephyr's default | 1024 bytes | 39 520 B | 4 484 B | 2 152 B |
| `stm32l476g_disco` | Zephyr's default | 4096 bytes | 39 520 B | 7 556 B | 8 608 B |
| `stm32l476g_disco` | p256-m | 1024 bytes | 27 356 B | 4 484 B | 2 152 B |
| `stm32l476g_disco` | p256-m | 4096 bytes | 27 356 B | 7 556 B | 8 608 B |
| `mps2/an385` (emulated) | Zephyr's default | 1024 bytes | 39 932 B | 4 460 B | 2 152 B |
| `mps2/an385` (emulated) | Zephyr's default | 4096 bytes | 39 932 B | 7 532 B | 8 608 B |

The real board and the emulated one differ by less than 1.1 % in flash and by 24 bytes of RAM, so the release notes' figures for `mps2/an385` hold for a Cortex-M4 too. p256-m saves 12 164 bytes of flash and no RAM. Flash and RAM are what the build adds. The slot size adds no code, but it moves RAM, through the receive buffer each build sets to it, and the flash the flag set takes in the storage partition: two slots, each in pieces of 256 bytes with 13 bytes of record a piece, so 2 × (slot size + pieces × 13), as `scripts/footprint.sh` works it out. The partition also holds the commit record, a record per flag and the counters.

The end-to-end device (`tests/end-to-end/device`), the whole firmware with networking, USB and LwM2M, at its board configuration:

| | Flash | RAM |
|---|---|---|
| LwM2M 1.0, default mbedTLS | 185 132 B | 85 572 B |
| LwM2M 1.0, p256-m | 172 880 B | 85 508 B |
| LwM2M 1.1, default mbedTLS | 194 188 B | 93 188 B |
| LwM2M 1.1, p256-m | 181 932 B | 93 124 B |

These are the figures measured on 2026-12-04. Built again at commit `b991004`, each takes 16 to 20 bytes more flash (185 148, 172 900, 194 208 and 181 948 B) and the same RAM. p256-m saves about 12 KB of flash here too.

With p256-m the device passed the end-to-end happy path on the board on LwM2M 1.1 (first set at registration, then the flag turned on, run and confirmed), so the agent's signature check works with it.

## Flag set and report sizes

Measured with `research/spikes/set-size/run.sh`. Every flag name is 20 characters, the device ID is 36 (a UUID), and the set number needs 4 bytes. The set lists every flag on, with no killed flags; in the third column each flag also carries one version range, `[1.0.0, open]`. The full report is the one a device sends on its first start, with firmware version `1.2.3` and hardware revision `rev-b`: every declared flag, and every flag's state. The last column is the report after the device takes the set with the ranges: each flag's new state.

| Flags | Signed set | Signed set, a version range on each flag | Full report | Report after the set |
|---|---|---|---|---|
| 1 | 155 B | 163 B | 117 B | 79 B |
| 10 | 363 B | 443 B | 549 B | 304 B |
| 50 | 1284 B | 1684 B | 2471 B | 1305 B |
| 100 | 2434 B | 3234 B | 4871 B | 2555 B |
| 250 | 5884 B | 7884 B | 12071 B | 6305 B |
| 500 | 11635 B | 15635 B | 24073 B | 12556 B |

A set costs about 130 bytes of envelope and header (the signature is 64 of them) and 23 bytes a flag, 3 of them besides its name. Each version range adds 8 bytes. A full report costs about 70 bytes and 48 bytes a flag, as it lists each flag's name twice, once declared and once with its state. Longer names, device IDs and version strings add their own length.

## What it means for a firmware developer's budget

- **Receive buffer and slot size** (`CONFIG_IOF_RECEIVE_BUFFER_SIZE`, `CONFIG_IOF_SET_SLOT_SIZE`): the largest signed set the device must take. Take the most flags IoF may ever turn on for the device at once, with the limits the operator will put on them, from the set columns or the per-flag costs. A set larger than either is refused as too large. The slot size also sets flash: the storage partition holds two slots of it, with 13 bytes a piece besides, and the rest of the store.
- **Report size** (`CONFIG_IOF_LWM2M_REPORT_SIZE` on LwM2M): the full report for every flag the firmware declares, which is larger than any other report it sends.
- **Time**: one verification for each set received. With Zephyr's default mbedTLS the Zephyr LwM2M transport's check holds the system work queue for 4.5 s on this board, and the transport refuses another write of a set until it ends. With p256-m it holds it for 0.53 s.
- **Flash**: p256-m saves about 12 KB of flash on this board and costs nothing measured here. It handles P-256 only, which is the one curve the agent uses; a firmware that needs other curves from mbedTLS keeps mbedTLS's own code for them. Choosing it is the firmware developer's decision; the agent does not turn it on.

## Not covered

- The stack the verification takes. The application runs it on an 8 KB main stack and the end-to-end device on its 4 KB system work queue stack; neither was measured for its peak.
- The heap PSA uses at run time. The figures are what the linker places.
- Other boards, clock speeds, compilers, or a chip with a crypto accelerator.
- A Cortex-M0 or M0+, which lacks instructions this Cortex-M4 has: its times were not measured.
- Sets that kill flags, and reports with reverted flags or a refused set, which add a few bytes each.
