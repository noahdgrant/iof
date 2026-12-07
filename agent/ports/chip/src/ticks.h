/* The tick count widened across wraps, for the uptime_s of an operating system's layer.
 * Inside the layers; the FreeRTOS test reaches in for it, since the POSIX port's tick
 * count is 64 bits and never wraps. */
#ifndef IOF_CHIP_TICKS_H
#define IOF_CHIP_TICKS_H

#include <stdint.h>

struct iof_ticks {
    uint64_t last;
    uint64_t wrapped; /* ticks of the wraps seen so far */
};

/* The ticks since start, given the tick count `now`, which is `bits` wide (at most 64).
 * It counts a wrap when `now` is less than the last count it saw, so it must be called
 * at least once per wrap. A 64-bit count never wraps in practice, and adds nothing. */
static inline uint64_t iof_ticks_extend(struct iof_ticks *t, uint64_t now, unsigned bits)
{
    if (now < t->last && bits < 64)
        t->wrapped += (uint64_t)1 << bits;
    t->last = now;
    return t->wrapped + now;
}

#endif
