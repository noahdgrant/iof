/* The Zephyr platform layer of the agent (design/agent.md, Zephyr package).
 *
 * It needs, from the firmware developer:
 * - the devicetree chosen node `iof,partition`, naming the flash partition IoF stores
 *   flags in. Its size is the agent's flash budget, and records are at most one of
 *   its erase pages less NVS's overhead;
 * - every setting in agent/ports/zephyr/Kconfig that has no default, such as the retained
 *   memory, storage and receive buffer sizes and the contact limit;
 * - its flag list, named to the build as IOF_FLAGS_HEADER (see iof/flags.h),
 *   iof_app_flag_changed, iof_app_report_ready, and iof_app_restart_pending when it
 *   declares a restart flag;
 * - the device's hardware revision in iof_config, which iof_init requires.
 *
 * It calls iof_core_tick (iof/core.h) itself, so neither the firmware nor a transport
 * does: on the system work queue, from boot at intervals of half the shorter of
 * CONFIG_IOF_CONTACT_SAVE_S and CONFIG_IOF_CONFIRM_SAVE_S. It ticks nothing when the build
 * sets CONFIG_IOF_CONTACT_LIMIT_NEVER and states no CONFIG_IOF_CONFIRM_SAVE_S. A flag
 * reverted for lost contact calls the firmware's callbacks there. */
#ifndef IOF_ZEPHYR_H
#define IOF_ZEPHYR_H

#include "iof/platform.h"

/* Fills `platform` with the Zephyr platform layer:
 * - store: NVS on the `iof,partition` partition; record IDs are 0 to 0xFFFF and a
 *   record holds at least one byte;
 * - verify_p256: PSA Crypto. The key is an uncompressed point (0x04, X, Y: 65 bytes)
 *   and the signature is r then s (64 bytes);
 * - retained: CONFIG_IOF_RETAINED_SIZE bytes that a restart does not clear;
 * - the default crash test: a watchdog or CPU lockup reset cause, a reset cause that
 *   can't be read, or the mark iof_record_fatal leaves. reset_handled clears the
 *   reset cause and the mark;
 * - uptime_s: k_uptime_get; lock and unlock: a k_mutex; in_interrupt: k_is_in_isr.
 *
 * Returns 0 on success. Returns -ENOTSUP when the chip can report neither a watchdog
 * nor a CPU lockup reset cause: the crash test members are then null, so the platform
 * is incomplete and the agent will not start, and every flag reads off, until the
 * developer sets reset_was_crash and reset_handled to a test of their own. The developer may replace the test the same
 * way after a 0 return. Any other negative errno means the store or PSA Crypto
 * failed to start, and `platform` is left zeroed. */
int iof_zephyr_platform(struct iof_platform *platform);

/* Call from the fatal error handler, then restart the device. The next start's
 * default crash test then reports a crash.
 *
 * With CONFIG_IOF_READ_MARKS_IN_FLASH it leaves no mark and does not return: it locks
 * interrupts and waits for the watchdog to reset the device, and the watchdog reset
 * cause is the crash. The firmware developer must run a watchdog in that mode. */
void iof_record_fatal(void);

#endif
