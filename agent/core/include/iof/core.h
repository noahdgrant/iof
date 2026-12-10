/* What the transport calls in the agent core (design/protocol.md, Agent core and transport). */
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
 * lost at a restart. It also counts what each flag's condition waits for, and confirms the
 * flag once it holds (iof/iof.h; IOF-292). Does nothing before iof_init succeeds, or when
 * the build sets IOF_CONTACT_LIMIT_NEVER and states no condition (IOF-31, IOF-32, IOF-92,
 * IOF-93, IOF-129). */
void iof_core_tick(void);

/* The transport reached the server: the powered-on time without contact is zero
 * again. Writes flash only when the saved time is not already zero; a write that
 * fails is made again at the next tick. Does nothing before iof_init succeeds, or when
 * the build sets IOF_CONTACT_LIMIT_NEVER. */
void iof_core_contact(void);

/* What iof_core_report_take returns besides 0, IOF_ERR_CONFIG and IOF_ERR_STORE. */
enum { IOF_ERR_NO_REPORT = -3, IOF_ERR_TOO_SMALL = -4 };

/* Writes the pending report into `buf`, up to `cap` bytes, sets `*len` to its length
 * and `*sequence` to its sequence number (Report in
 * design/protocol.md). Each take also carries
 * a take number, higher than that of any earlier take under that sequence number that
 * said something else, restarts included; the first take of a boot saves one value for
 * this. It is a full report on
 * first start, after a firmware version change and when a set asked for one, across
 * restarts until one is delivered; otherwise it carries the flags that changed, and
 * either carries the changes to flags the firmware no longer declares. The field values
 * set with iof_set_fields go whole, in a report taken after they changed and in a full
 * report. A refusal
 * carries the reason, the key IDs the firmware holds when the reason is the signature,
 * and the refused set's number when its signature was valid, else 0. Each change stays
 * pending, and later ones join it, until a report holding it is delivered, so a second
 * take before delivery gives the same sequence number with every change so far.
 * Returns 0; IOF_ERR_NO_REPORT when nothing is waiting, so the link carries nothing
 * (IOF-19); IOF_ERR_TOO_SMALL when the report does not fit and IOF_ERR_STORE when the
 * store can't be read, can't save the boot's take number, or can't first save that field
 * values other than IoF last took are leaving, none of which changes what a report
 * carries; and IOF_ERR_CONFIG before
 * iof_init succeeds. */
int iof_core_report_take(uint8_t *buf, size_t cap, size_t *len, uint32_t *sequence);

/* The device server acknowledged the report with this sequence number. What it carried
 * is no longer pending, except a change made after it was taken, which the next report
 * carries; the next report has the next sequence number. Ignored for any number but
 * that of the report last taken, and before iof_init succeeds. */
void iof_core_report_delivered(uint32_t sequence);

#endif
