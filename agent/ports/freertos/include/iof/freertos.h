/* The FreeRTOS layer of the agent and its transport (design/platforms.md; IOF-60).
 *
 * It needs, from the firmware developer:
 * - a struct iof_chip for the chip (iof/chip.h), kept for as long as the agent runs;
 * - FreeRTOS built with configSUPPORT_STATIC_ALLOCATION, configUSE_RECURSIVE_MUTEXES,
 *   configUSE_MUTEXES and message buffers (configUSE_STREAM_BUFFERS), and the build
 *   settings IOF_FREERTOS_TASK_STACK_WORDS (the transport task's stack, in words),
 *   IOF_FREERTOS_TICK_S (seconds between the transport task's iof_core_tick calls,
 *   shorter than IOF_CONTACT_SAVE_S, and than IOF_CONFIRM_SAVE_S when a flag has a
 *   condition, and more often than the tick count wraps) and
 *   IOF_FREERTOS_REPORT_SIZE (the largest report, in bytes). IoF has no default for
 *   them, nor for IOF_RECEIVE_BUFFER_SIZE, which also bounds a flag set here;
 * - the firmware interface of iof/iof.h: IOF_FLAGS_HEADER, iof_app_flag_changed,
 *   iof_app_report_ready, and iof_app_restart_pending for a restart flag. The flag
 *   callbacks run on the transport's task. */
#ifndef IOF_FREERTOS_H
#define IOF_FREERTOS_H

#include <stddef.h>
#include <stdint.h>

#include "FreeRTOS.h"

#include "iof/busy.h"
#include "iof/chip.h"
#include "iof/core.h"

/* What the functions below return besides 0, IOF_ERR_BUSY of iof/busy.h and the codes of
 * iof/core.h, with the same value as in the Zephyr package. */
enum { IOF_ERR_SEND = -6 };

/* Fills `platform` from `chip` and FreeRTOS: lock and unlock are a recursive mutex in
 * static memory, uptime_s is the tick count widened across wraps, and the rest is the
 * chip's. The platform's lock is made here, so call this once, before iof_init and
 * before any other task uses the agent. Returns 0, or IOF_ERR_CONFIG with `platform`
 * zeroed when a required member of `chip` is missing. */
int iof_freertos_platform(const struct iof_chip *chip, struct iof_platform *platform);

/* Call from the firmware's own fatal error handler (a failed assert, a stack overflow
 * or malloc failure hook). It stops interrupts, asks the chip's watchdog to reset the
 * device and waits for the reset, so the next start's crash test reports a crash. It
 * does not return. The firmware must run a watchdog. */
void iof_freertos_record_fatal(void);

/* The link the firmware supplies to carry reports; flag sets come in through
 * iof_freertos_deliver. The link calls iof_core_contact itself at each server contact. */
struct iof_freertos_link {
    void *ctx;
    /* Sends one report. Returns 0 only once the server has it, which marks the report
     * delivered; any other value leaves it pending. */
    int (*send)(void *ctx, const uint8_t *report, size_t len);
};

/* Starts the transport's task at `priority`. `link` must stay valid. Returns 0, or
 * IOF_ERR_CONFIG when `link` or its send is missing or the task is already started. */
int iof_freertos_transport_start(UBaseType_t priority, const struct iof_freertos_link *link);

/* Hands the core a whole flag set, `len` bytes at `message`, copied at once. The
 * transport's task checks it, so the firmware's callbacks run there; acceptance or
 * refusal comes in the report. Not for an interrupt. Returns 0;
 * IOF_ERR_CONFIG for no message or none of length 0; IOF_ERR_TOO_SMALL when
 * the set is longer than IOF_RECEIVE_BUFFER_SIZE; IOF_ERR_BUSY when the last set is
 * still waiting for the task or another task is delivering, so the caller may try
 * again; and IOF_ERR_CONFIG also before iof_freertos_transport_start. */
int iof_freertos_deliver(const uint8_t *message, size_t len);

/* Sends the pending report through the link, when the firmware's policy says
 * (IOF-101), such as from iof_app_report_ready. A report the link did not accept stays
 * pending for the next call. Returns 0 once the link has it; IOF_ERR_BUSY while another
 * task is sending; IOF_ERR_SEND when the link refused it; IOF_ERR_TOO_SMALL when it is
 * larger than IOF_FREERTOS_REPORT_SIZE; IOF_ERR_NO_REPORT when nothing waits, which
 * sends nothing (IOF-19); or another code of iof_core_report_take. IOF_ERR_CONFIG
 * before iof_freertos_transport_start. */
int iof_freertos_report_send(void);

#endif
