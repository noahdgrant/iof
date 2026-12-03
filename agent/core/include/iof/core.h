/* What the transport calls in the agent core (protocol v1.1, Agent core and transport). */
#ifndef IOF_CORE_H
#define IOF_CORE_H

#include <stddef.h>
#include <stdint.h>

#include "iof/iof.h"

/* A whole flag set arrived, as `len` bytes at `message`. The core checks it, stores it,
 * then brings each flag's state in line with it and calls the firmware for each change.
 * Returns 0 when the device holds the set, including one with the number it already
 * held, which changes nothing; the reason in protocol/iof.cddl (1 to 6) when it refuses
 * the set; IOF_ERR_CONFIG before iof_init succeeds; and IOF_ERR_STORE when storing it
 * failed, which leaves the set held before. */
int iof_core_receive(const uint8_t *message, size_t len);

#endif
