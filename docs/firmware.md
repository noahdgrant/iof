# What every firmware does with IoF

<!-- group: Add to firmware -->

This page is for the firmware developer, on any platform. It says what is the same everywhere: the flags you declare, the settings IoF gives no default, how you read and confirm a flag, and what your transport tells the agent. Your platform's guide says how to build the agent in, what the platform needs from your device and what records a crash:

| Platform | Guide |
|---|---|
| Bare metal, with no operating system | [Bare metal guide](bare-metal.md) |
| ESP-IDF | [ESP-IDF guide](esp-idf.md) |
| FreeRTOS | [FreeRTOS guide](freertos.md) |
| Linux | [Linux guide](linux.md) |
| NuttX | [NuttX guide](nuttx.md) |
| Rust, such as on Embassy | [Rust guide](../agent/rust/README.md) |
| ThreadX | [ThreadX guide](threadx.md) |
| Zephyr | [Zephyr guide](zephyr.md) |

On a platform with no guide, the agent core is C99 and runs on anything that can give it [the platform interface](../agent/core/include/iof/platform.h): a record store whose writes survive a power cut, a signature check, memory that a restart keeps, a test for a crash, the uptime and a lock. The [agent design](../design/agent.md) says what the core expects of each.

## Declare the flags

Make a folder of your firmware, such as `flags/`, with one file for each flag. A file's name is the name the operator gives the flag in IoF, and its extension is the kind, `live` or `restart`. The file may be empty or say what the flag is for:

```
flags/
  new-filter.live
  new-modem.restart
```

A live flag changes while the firmware runs. A restart flag changes at the next start, and the firmware decides when that is.

The build writes a header from the folder, so two branches that each add a flag add two files and never conflict. In a CMake build, `include(agent/core/iof_flags.cmake)` and call `iof_declare_flags(<target> <folder>)`. A flag's C name is its name in upper case with each character a C name can't hold turned into `_`: `new-filter` is `IOF_FLAG_NEW_FILTER`. The build fails, naming the files, when a name or a kind is not valid, or when two names would clash; [`iof_flags.cmake`](../agent/core/iof_flags.cmake) says the rules. A firmware that prefers one hand-written header can write one, as [`iof/flags.h`](../agent/core/include/iof/flags.h) shows, and name it `IOF_FLAGS_HEADER`.

## Set the settings

These depend on your product, so IoF gives them no default and the build stops while one is missing. A CMake or C build sets each as a macro with the name below. Zephyr and ESP-IDF set them in Kconfig, under the same name with `CONFIG_` in front, and a Rust build sets environment variables of the same names.

| Setting | What it decides | What you weigh |
|---|---|---|
| `IOF_RECEIVE_BUFFER_SIZE` | The RAM that holds a flag set while the agent checks its signature, so the largest flag set the device takes. | A set grows with each flag your firmware declares, by a few bytes whatever its name; each release's notes give the sizes. A larger set is refused. Against it, the RAM you can spare. |
| `IOF_SET_SLOT_SIZE` | The storage for each of the two slots the agent keeps flag sets in: the one it holds and the one it saves. | The same largest flag set, and the storage you can give the agent, which also holds a record for each flag. |
| `IOF_SET_PIECE_SIZE` | The size of the pieces a flag set is stored in, one record each. | The piece size plus 13 bytes must fit the largest record your store takes. Each flag's record, its name plus your firmware version plus 11 bytes, 4 more with `IOF_READ_MARKS_IN_FLASH` and 8 more when any flag has a condition, must fit one piece. A firmware update that makes it smaller treats the stored flag set and flag records as damaged. |
| `IOF_CONTACT_LIMIT_S` | The powered-on seconds without server contact after which the flags on trial that the firmware read revert. | How long your device can go without a check-in in normal use, against how long a device cut off from you should keep running a new behaviour nobody has confirmed. Or define `IOF_CONTACT_LIMIT_NEVER` instead, and lost contact reverts nothing. |
| `IOF_CONTACT_SAVE_S` | How often the powered-on time without contact is saved, so it adds up across restarts. | Flash wear against the time a restart forgets. It must be shorter than `IOF_CONTACT_LIMIT_S`. Not set with `IOF_CONTACT_LIMIT_NEVER`. |
| `IOF_CONFIRM_SAVE_S` | How often the time a flag's condition counts is saved. Needed only when a flag has a condition. | Flash wear against the time a restart forgets. |

The read marks, which record the flags on trial that the firmware read in this boot, live in memory a restart keeps. It takes `IOF_RETAINED_BYTES(n)` bytes for `n` declared flags, from [`iof/platform.h`](../agent/core/include/iof/platform.h). Leave room for the flags you will add in later firmware. On a chip that clears RAM on a watchdog reset, define `IOF_READ_MARKS_IN_FLASH`, and the agent records the reads in the store instead.

## Start the agent

Call `iof_init` early, with a `struct iof_config` from [`iof/iof.h`](../agent/core/include/iof/iof.h):

- **The platform**, which your platform's guide makes.
- **The device ID.** It must be the name your connector gives IoF for this device.
- **The firmware version**, which IoF matches against each flag's limits, and the **hardware revision**. A range in the limits matches a version of one or more dot-separated numbers, such as `38.30` or `1.2.3.4`, compared number by number with a missing number counting as 0; a version in any other form, such as `1.2.3-rc.1`, matches only a limit that names it exactly.
- **The operator's public keys**, at least one, each a `struct iof_key` from [`iof/key.h`](../agent/core/include/iof/key.h). The [install guide](install.md#3-write-the-configuration-and-the-signing-key) shows how the operator prints the public key and its ID. List two keys to rotate them with a firmware update.

Define the functions the agent calls: `iof_app_flag_changed` when a live flag turns on or off, `iof_app_report_ready` when a report waits to be sent, and `iof_app_restart_pending` when you declare a restart flag. The agent never restarts the device itself.

## Read, confirm and fail a flag

`iof_flag_is_on(IOF_FLAG_<NAME>)` reads a flag and needs no server contact. It reads off before `iof_init`, when `iof_init` fails, and until a valid flag set turns the flag on. Keep the old behaviour as the path taken when it reads off: off is the safe state.

A flag turned on is on trial. Once the behaviour behind it has run and worked, call `iof_flag_confirm`; when it fails, call `iof_flag_fail`, which turns it off. Put each call where the firmware knows which happened, not just after the read.

A flag with no such call yet can be confirmed on a condition. Write `confirm-after-seconds <n>`, `confirm-after-boots <n>` or both in the flag's file, or define `IOF_CONFIRM_AFTER_S` and `IOF_CONFIRM_AFTER_BOOTS` for every flag whose file states none. The agent then confirms the flag once it has read on and been on that long, with no crash. Choose a condition longer than a fault takes to appear, as a confirmed flag is no longer reverted.

## Crashes

After a crash the agent reverts the flags on trial that were read as on. For that, your platform must say at the next start that the last run ended in a crash: a watchdog reset, a lockup or a fatal error counts, and a power cut or a restart made on purpose does not. Your platform's guide says what you call or configure. Without it, a crash reverts nothing.

## Connect a transport

A transport carries the flag set to the device and the report back. Each platform's guide says which it has ready. To write one, or to carry IoF over a protocol of your own, follow the [custom protocol guide](custom-protocol.md). A transport makes these calls of [`iof/core.h`](../agent/core/include/iof/core.h):

- `iof_core_receive`, with each whole flag set;
- `iof_core_contact`, when the server was reached;
- `iof_core_report_take`, when your policy says to send a report, and `iof_core_report_delivered` only when the server acknowledged it;
- `iof_core_tick` at intervals, with the link up or down, where the platform or a ready transport does not. Without it, lost contact never reverts a flag and a condition on time never confirms one.
