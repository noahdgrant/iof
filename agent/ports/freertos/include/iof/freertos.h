/* The FreeRTOS layer of the agent (design/platforms.md; IOF-60): the core's platform, from
 * a chip and FreeRTOS. The task its transports use is iof/freertos_task.h's.
 *
 * It needs, from the firmware developer:
 * - a struct iof_chip for the chip (iof/chip.h), kept for as long as the agent runs;
 * - FreeRTOS built with configSUPPORT_STATIC_ALLOCATION, configUSE_RECURSIVE_MUTEXES and
 *   configUSE_MUTEXES;
 * - the firmware interface of iof/iof.h. */
#ifndef IOF_FREERTOS_H
#define IOF_FREERTOS_H

#include "iof/chip.h"
#include "iof/core.h"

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

#endif
