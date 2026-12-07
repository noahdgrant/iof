#include "iof/threadx.h"

#include <stdbool.h>
#include <string.h>

#include "tx_api.h"

#include "ticks.h"

static TX_MUTEX lock_mutex;
static bool lock_made;
static struct iof_ticks ticks;

/* A ThreadX mutex counts its owner's gets, so this lock is recursive. */
static void lock(void *ctx)
{
    (void)ctx;
    (void)tx_mutex_get(&lock_mutex, TX_WAIT_FOREVER);
}

static void unlock(void *ctx)
{
    (void)ctx;
    (void)tx_mutex_put(&lock_mutex);
}

static uint32_t uptime_s(void *ctx)
{
    (void)ctx;
    UINT posture = tx_interrupt_control(TX_INT_DISABLE);
    uint64_t t = iof_ticks_extend(&ticks, tx_time_get(), 8 * sizeof(ULONG));
    (void)tx_interrupt_control(posture);
    return (uint32_t)(t / TX_TIMER_TICKS_PER_SECOND);
}

int iof_threadx_platform(const struct iof_chip *chip, struct iof_platform *platform)
{
    static const struct iof_chip_os os = {lock, unlock, uptime_s};
    static CHAR name[] = "iof";

    if (iof_chip_platform(chip, &os, platform) != 0)
        return IOF_ERR_CONFIG;
    /* ThreadX must not be asked to make a mutex that exists. */
    if (!lock_made) {
        if (tx_mutex_create(&lock_mutex, name, TX_INHERIT) != TX_SUCCESS) {
            memset(platform, 0, sizeof *platform);
            return IOF_ERR_CONFIG;
        }
        lock_made = true;
    }
    ticks = (struct iof_ticks){0, 0};
    return 0;
}

void iof_threadx_record_fatal(void)
{
    (void)tx_interrupt_control(TX_INT_DISABLE);
    iof_chip_watchdog_reset();
    for (;;) {
    }
}
