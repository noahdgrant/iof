#include "iof/baremetal.h"

#include <stdbool.h>

#include "ticks.h"

#ifndef IOF_BAREMETAL_TICK_S
#error "Define IOF_BAREMETAL_TICK_S, the seconds between iof_core_tick calls (see iof/baremetal.h)"
#endif
#ifndef IOF_RECEIVE_BUFFER_SIZE
#error "Define IOF_RECEIVE_BUFFER_SIZE, the largest flag set in bytes (see iof/baremetal.h)"
#endif

static bool bound, polling, started;
static struct iof_ticks ticks;
static uint32_t seconds, ticked_s;
static uint32_t first_ms; /* the count the first poll passed, once started */

/* The set an interrupt hands to the main loop. Both are volatile so that the compiler
 * keeps the order the handover needs: the bytes before the length that says they are
 * there, and the length cleared only after the core is done with them. */
static volatile uint8_t received[IOF_RECEIVE_BUFFER_SIZE];
static volatile size_t waiting;

/* Only the main loop changes the agent's state, so there is nothing to exclude. */
static void no_lock(void *ctx)
{
    (void)ctx;
}

static uint32_t uptime_s(void *ctx)
{
    (void)ctx;
    return seconds;
}

int iof_baremetal_platform(const struct iof_chip *chip, struct iof_platform *platform)
{
    static const struct iof_chip_os os = {no_lock, no_lock, uptime_s};

    bound = false;
    if (iof_chip_platform(chip, &os, platform) != 0)
        return IOF_ERR_CONFIG;
    ticks = (struct iof_ticks){0, 0};
    seconds = ticked_s = 0;
    waiting = 0;
    started = false;
    bound = true;
    return 0;
}

void iof_baremetal_poll(uint32_t now_ms)
{
    if (!bound || polling)
        return;
    polling = true;
    if (!started) {
        started = true;
        first_ms = now_ms;
    }
    seconds = (uint32_t)(iof_ticks_extend(&ticks, (uint32_t)(now_ms - first_ms), 32) / 1000);
    if (waiting != 0) {
        (void)iof_core_receive((const uint8_t *)received, waiting);
        waiting = 0;
    }
    if (seconds - ticked_s >= IOF_BAREMETAL_TICK_S) {
        ticked_s = seconds;
        iof_core_tick();
    }
    polling = false;
}

int iof_baremetal_deliver(const uint8_t *message, size_t len)
{
    if (!bound || message == NULL || len == 0)
        return IOF_ERR_CONFIG;
    if (len > IOF_RECEIVE_BUFFER_SIZE)
        return IOF_ERR_TOO_SMALL;
    if (waiting != 0)
        return IOF_ERR_BUSY;
    for (size_t i = 0; i < len; i++)
        received[i] = message[i];
    waiting = len;
    return 0;
}

void iof_baremetal_record_fatal(void)
{
    iof_chip_watchdog_reset();
    for (;;) {
    }
}
