/* The ThreadX layer of the agent and its transport (design/platforms.md; IOF-147).
 *
 * It needs, from the firmware developer:
 * - a struct iof_chip for the chip (iof/chip.h), kept for as long as the agent runs;
 * - Eclipse ThreadX, with TX_TIMER_TICKS_PER_SECOND saying the real tick rate, and the
 *   build settings IOF_THREADX_THREAD_STACK_BYTES (the transport thread's stack, in
 *   bytes), IOF_THREADX_TICK_S (seconds between the transport thread's iof_core_tick
 *   calls, shorter than IOF_CONTACT_SAVE_S, and than IOF_CONFIRM_SAVE_S when a flag has
 *   a condition, and more often than the 32-bit tick count wraps) and IOF_THREADX_REPORT_SIZE (the largest report, in bytes). IoF has no
 *   default for them, nor for IOF_RECEIVE_BUFFER_SIZE, which also bounds a flag set
 *   here;
 * - the firmware interface of iof/iof.h: IOF_FLAGS_HEADER, iof_app_flag_changed,
 *   iof_app_report_ready, and iof_app_restart_pending for a restart flag. The flag
 *   callbacks run on the transport's thread.
 *
 * Call the agent from threads: its lock is a mutex, which an interrupt or an application
 * timer cannot wait for. */
#ifndef IOF_THREADX_H
#define IOF_THREADX_H

#include <stddef.h>
#include <stdint.h>

#include "tx_api.h"

#include "iof/busy.h"
#include "iof/chip.h"
#include "iof/core.h"

/* What the functions below return besides 0, IOF_ERR_BUSY of iof/busy.h and the codes of
 * iof/core.h, with the same value as in the Zephyr package. */
enum { IOF_ERR_SEND = -6 };

/* Fills `platform` from `chip` and ThreadX: lock and unlock are a mutex with priority
 * inheritance, uptime_s is the tick count widened across wraps, and the rest is the
 * chip's. The mutex is made here, so call this from a thread or from
 * tx_application_define, before iof_init and before any other thread uses the agent.
 * Returns 0, or IOF_ERR_CONFIG with `platform` zeroed when a required member of `chip`
 * is missing or ThreadX won't make the mutex, as in an interrupt or a timer. */
int iof_threadx_platform(const struct iof_chip *chip, struct iof_platform *platform);

/* Call from the firmware's own fatal error handler (a failed assert, a stack error
 * notification or a fault handler). It stops interrupts, asks the chip's watchdog to
 * reset the device and waits for the reset, so the next start's crash test reports a
 * crash. It does not return. The firmware must run a watchdog. */
void iof_threadx_record_fatal(void);

/* The link the firmware supplies to carry reports; flag sets come in through
 * iof_threadx_deliver. The link calls iof_core_contact itself at each server contact. */
struct iof_threadx_link {
    void *ctx;
    /* Sends one report. Returns 0 only once the server has it, which marks the report
     * delivered; any other value leaves it pending. */
    int (*send)(void *ctx, const uint8_t *report, size_t len);
};

/* Starts the transport's thread at `priority`, where 0 is the highest. `link` must stay
 * valid. Returns 0, or IOF_ERR_CONFIG when `link` or its send is missing, the thread is
 * already started or ThreadX refuses the thread, as for a priority of
 * TX_MAX_PRIORITIES or more. */
int iof_threadx_transport_start(UINT priority, const struct iof_threadx_link *link);

/* Hands the core a whole flag set, `len` bytes at `message`, copied at once. The
 * transport's thread checks it, so the firmware's callbacks run there; acceptance or
 * refusal comes in the report. Not for an interrupt. Returns 0; IOF_ERR_CONFIG for no
 * message or none of length 0, or before iof_threadx_transport_start;
 * IOF_ERR_TOO_SMALL when the set is longer than IOF_RECEIVE_BUFFER_SIZE; and
 * IOF_ERR_BUSY while the thread has not finished with the last set, so the caller may
 * try again. */
int iof_threadx_deliver(const uint8_t *message, size_t len);

/* Sends the pending report through the link, when the firmware's policy says
 * (IOF-101), such as from iof_app_report_ready. A report the link did not accept stays
 * pending for the next call. Returns 0 once the link has it; IOF_ERR_BUSY while a send
 * is under way; IOF_ERR_SEND when the link refused it; IOF_ERR_TOO_SMALL when it is
 * larger than IOF_THREADX_REPORT_SIZE; IOF_ERR_NO_REPORT when nothing waits, which
 * sends nothing (IOF-19); or another code of iof_core_report_take. IOF_ERR_CONFIG
 * before iof_threadx_transport_start. */
int iof_threadx_report_send(void);

#endif
