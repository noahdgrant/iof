#include "iof/chip.h"

#include <string.h>

#include "iof/iof.h"

/* One chip per firmware. */
static const struct iof_chip *bound;

int iof_chip_platform(const struct iof_chip *chip, const struct iof_chip_os *os,
                      struct iof_platform *platform)
{
    if (platform == NULL)
        return IOF_ERR_CONFIG;
    memset(platform, 0, sizeof *platform);
    if (chip == NULL || os == NULL || chip->store_read == NULL || chip->store_write == NULL ||
        chip->store_delete == NULL || chip->store_record_max == 0 ||
        chip->verify_p256 == NULL || chip->retained == NULL || chip->retained_len == 0 ||
        chip->reset_was_crash == NULL || chip->reset_handled == NULL ||
        chip->watchdog_reset == NULL || os->lock == NULL || os->unlock == NULL ||
        os->uptime_s == NULL)
        return IOF_ERR_CONFIG;

    *platform = (struct iof_platform){
        .ctx = chip->ctx,
        .store_read = chip->store_read,
        .store_write = chip->store_write,
        .store_delete = chip->store_delete,
        .store_record_max = chip->store_record_max,
        .verify_p256 = chip->verify_p256,
        .retained = chip->retained,
        .retained_len = chip->retained_len,
        .reset_was_crash = chip->reset_was_crash,
        .reset_handled = chip->reset_handled,
        .uptime_s = os->uptime_s,
        .lock = os->lock,
        .unlock = os->unlock,
        .in_interrupt = chip->in_interrupt,
    };
    bound = chip;
    return 0;
}

void iof_chip_watchdog_reset(void)
{
    if (bound != NULL)
        bound->watchdog_reset(bound->ctx);
}
