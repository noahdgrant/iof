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

/* The platform calls this at intervals of its choosing. The core adds the uptime that
 * passed since the start or the last tick to the powered-on time without server
 * contact, saves that time each IOF_CONTACT_SAVE_S seconds, and saves which trial flags
 * have read on since they turned on. Once the time passes IOF_CONTACT_LIMIT_S, each of
 * those flags reverts and the firmware is called for it. Time since the last save is
 * lost at a restart. Does nothing before iof_init succeeds, or when the build sets
 * IOF_CONTACT_LIMIT_NEVER (IOF-31, IOF-32, IOF-92, IOF-93, IOF-129). */
void iof_core_tick(void);

/* The transport reached the server: the powered-on time without contact is zero
 * again. Writes flash only when the saved time is not already zero; a write that
 * fails is made again at the next tick. Does nothing before iof_init succeeds, or when
 * the build sets IOF_CONTACT_LIMIT_NEVER. */
void iof_core_contact(void);

#endif
