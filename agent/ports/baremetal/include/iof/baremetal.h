/* The bare metal layer of the agent: no operating system, one main loop
 * (design/platforms.md; IOF-148). docs/bare-metal.md says when to call the agent, what each
 * call costs and what an interrupt may do.
 *
 * It needs, from the firmware developer:
 * - a struct iof_chip for the chip (iof/chip.h), kept for as long as the agent runs;
 * - a count of milliseconds since the start, wrapping at 32 bits, which the main loop
 *   passes to iof_baremetal_poll;
 * - the build settings IOF_BAREMETAL_TICK_S (seconds between the iof_core_tick calls
 *   iof_baremetal_poll makes, shorter than IOF_CONTACT_SAVE_S, and than
 *   IOF_CONFIRM_SAVE_S when a flag has a condition). IoF has no default for it, nor for IOF_RECEIVE_BUFFER_SIZE, which also bounds a flag set here;
 * - the firmware interface of iof/iof.h: IOF_FLAGS_HEADER (or iof_declare_flags), iof_app_flag_changed,
 *   iof_app_report_ready, and iof_app_restart_pending for a restart flag.
 *
 * There is no lock, since only the main loop changes the agent's state: of everything in
 * iof/iof.h, iof/core.h and here, an interrupt may call only iof_flag_is_on,
 * iof_baremetal_deliver and iof_baremetal_record_fatal. */
#ifndef IOF_BAREMETAL_H
#define IOF_BAREMETAL_H

#include <stddef.h>
#include <stdint.h>

#include "iof/chip.h"
#include "iof/core.h"

/* What iof_baremetal_deliver returns besides 0 and the codes of iof/core.h, with the
 * same value as in the other layers. */
enum { IOF_ERR_BUSY = -5 };

/* Fills `platform` from `chip`: lock and unlock do nothing, uptime_s is the time of the
 * last iof_baremetal_poll, and the rest is the chip's. Call it before iof_init, and
 * before any interrupt that delivers is enabled. It starts the clock at 0 and drops a
 * set still waiting. Returns 0, or IOF_ERR_CONFIG with `platform` zeroed when a
 * required member of `chip` is missing. */
int iof_baremetal_platform(const struct iof_chip *chip, struct iof_platform *platform);

/* Call from the main loop, never from an interrupt, on every pass. `now_ms` is the
 * milliseconds since the start, wrapping at 32 bits; it must keep counting while the
 * device sleeps, and be passed at least once each wrap. A set waiting from
 * iof_baremetal_deliver is checked and applied here, so the firmware's callbacks run
 * here; acceptance or refusal comes in the report. Then, once each
 * IOF_BAREMETAL_TICK_S seconds, it calls iof_core_tick. A call made from one of those
 * callbacks does nothing, as does one before iof_baremetal_platform succeeds. A set
 * waiting before iof_init succeeds is dropped. */
void iof_baremetal_poll(uint32_t now_ms);

/* Hands the layer a whole flag set, `len` bytes at `message`, copied at once, for the
 * next iof_baremetal_poll. May be called from an interrupt, such as the link's, but
 * from one context only: it must not interrupt another call of itself. Returns 0;
 * IOF_ERR_CONFIG for no message or none of length 0, and before
 * iof_baremetal_platform succeeds; IOF_ERR_TOO_SMALL when the set is longer than
 * IOF_RECEIVE_BUFFER_SIZE; and IOF_ERR_BUSY when the last set is still waiting, so the
 * caller may try again. */
int iof_baremetal_deliver(const uint8_t *message, size_t len);

/* Call from the firmware's own fatal error handler (a failed assert, a HardFault), with
 * interrupts off: the layer has no portable way to stop them. It asks the chip's
 * watchdog to reset the device and waits for the reset, so the next start's crash test
 * reports a crash. It does not return. The firmware must run a watchdog. */
void iof_baremetal_record_fatal(void);

#endif
