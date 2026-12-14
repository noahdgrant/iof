/* The computer's chip struct. A run that is killed or aborts reads as a crash to the next
 * one, as a watchdog reset does on a chip. */
#include "chip_posix.h"

#include <stdlib.h>

#include "iof/core.h"
#include "iof/iof.h"
#include "iof/posix_port.h"

/* The stand-in for the watchdog resetting the device. */
static void watchdog_reset(void *ctx)
{
    (void)ctx;
    abort();
}

int chip_posix_open(struct iof_chip *chip, const char *state_dir, const char *retained_path)
{
    const struct iof_posix_config config = {
        .state_dir = state_dir,
        .retained_path = retained_path,
        .record_max = 1024,
        .retained_len = IOF_RETAINED_BYTES(IOF_FLAG_COUNT),
        /* A restart of the computer is a power cut to the agent, which reverts nothing. */
        .unknown_reboot = IOF_POSIX_UNKNOWN_IS_POWER_CUT,
    };
    struct iof_posix *port = iof_posix_open(&config);

    if (port == NULL)
        return -1;
    const struct iof_platform *p = iof_posix_platform(port);

    *chip = (struct iof_chip){
        .ctx = p->ctx,
        .store_read = p->store_read,
        .store_write = p->store_write,
        .store_delete = p->store_delete,
        .store_record_max = p->store_record_max,
        .verify_p256 = p->verify_p256,
        .retained = p->retained,
        .retained_len = p->retained_len,
        .reset_was_crash = p->reset_was_crash,
        .reset_handled = p->reset_handled,
        .watchdog_reset = watchdog_reset,
        .in_interrupt = p->in_interrupt,
    };
    return 0;
}
