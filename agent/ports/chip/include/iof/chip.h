/* The chip struct, which a firmware developer fills in for a chip on an operating
 * system with no driver model: FreeRTOS, ThreadX or bare metal (design: platforms v1).
 * IoF ships no drivers for it. An operating system's layer adds a lock, a clock and
 * the way it stops interrupts, and iof_chip_platform joins them into the core's
 * platform interface (IOF-149). */
#ifndef IOF_CHIP_H
#define IOF_CHIP_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "iof/platform.h"

/* Every function takes `ctx` first. The contracts are those of struct iof_platform
 * (iof/platform.h), except where noted. Every member is required but in_interrupt. */
struct iof_chip {
    void *ctx;

    int (*store_read)(void *ctx, uint32_t id, void *buf, size_t cap, size_t *len);
    int (*store_write)(void *ctx, uint32_t id, const void *data, size_t len);
    int (*store_delete)(void *ctx, uint32_t id);
    size_t store_record_max;

    int (*verify_p256)(void *ctx, const uint8_t *key, const struct iof_part *parts,
                       size_t count, const uint8_t *signature);

    void *retained;
    size_t retained_len;

    /* The crash test. IoF can't read a chip's reset cause, so the developer writes the
     * test, and it must report a watchdog reset as a crash. */
    bool (*reset_was_crash)(void *ctx);
    void (*reset_handled)(void *ctx);

    /* Makes the watchdog reset the device at once, usually by ending its feed. Called
     * with interrupts off from the operating system layer's fatal error call; it may
     * return, and the layer then waits for the reset. */
    void (*watchdog_reset)(void *ctx);

    /* Needed only by a build that sets IOF_READ_MARKS_IN_FLASH. */
    bool (*in_interrupt)(void *ctx);
};

/* What an operating system adds. All three are required, and each is called with the
 * chip's `ctx`, which the operating system's own functions ignore. */
struct iof_chip_os {
    void (*lock)(void *ctx);
    void (*unlock)(void *ctx);
    uint32_t (*uptime_s)(void *ctx);
};

/* Joins `chip` and `os` into `platform`, and remembers `chip` for
 * iof_chip_watchdog_reset. `chip` must stay valid for as long as the agent runs.
 * Returns 0, or IOF_ERR_CONFIG (iof/iof.h's value, -1) with `platform` zeroed when
 * an argument or a required member is missing, or the retained memory is empty. */
int iof_chip_platform(const struct iof_chip *chip, const struct iof_chip_os *os,
                      struct iof_platform *platform);

/* Calls the bound chip's watchdog_reset; does nothing when no chip is bound. */
void iof_chip_watchdog_reset(void);

#endif
