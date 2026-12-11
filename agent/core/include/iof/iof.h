/* The firmware interface of the agent (design/agent.md). The build names the
 * firmware's flag header as IOF_FLAGS_HEADER; see iof/flags.h. */
#ifndef IOF_IOF_H
#define IOF_IOF_H

#include <stdbool.h>

#include <stddef.h>

#include "iof/flags.h"
#include "iof/key.h"
#include "iof/platform.h"

#ifndef IOF_FLAGS_HEADER
#error "Define IOF_FLAGS_HEADER as the header that declares the firmware's flags (see iof/flags.h)"
#endif
#include IOF_FLAGS_HEADER

struct iof_config {
    const struct iof_platform *platform;
    /* The device ID that a flag set must name. */
    const char *device_id;
    /* The running firmware's version, matched against each flag's limits. */
    const char *firmware_version;
    /* The device's hardware revision, which a full report gives so that IoF can apply
     * hardware limits before it signs a set. */
    const char *hardware_revision;
    /* The public keys a flag set may be signed with: at least one. */
    const struct iof_key *keys;
    size_t key_count;
};

/* iof_init and iof_core_receive return 0 or one of these. */
enum { IOF_ERR_CONFIG = -1, IOF_ERR_STORE = -2 };

/* Starts the agent (design/agent.md, Startup): loads the held set and the flag
 * states; after a crash, which the platform's crash test reports, reverts each flag on
 * trial that was read as on in the boot that crashed, or every one if that can't be
 * told; and publishes the values firmware reads, restart flags included (design/protocol.md,
 * Flag states). When the boot before crashed while it was starting, every flag reads
 * off for this boot. Fails with IOF_ERR_CONFIG when config, its platform or a field is
 * missing or incomplete, the retained memory is not on a 4-byte boundary or is shorter
 * than IOF_RETAINED_BYTES(IOF_FLAG_COUNT) (iof/platform.h), two declared flags' names
 * have one identifier, or a flag's record can't
 * fit the storage, or the build sets IOF_READ_MARKS_IN_FLASH and the platform has no
 * in_interrupt; and with IOF_ERR_STORE when the store can't be read or written, a
 * crash's revert can't be saved or, with IOF_READ_MARKS_IN_FLASH, the boot record
 * can't be saved as starting; every flag then stays off. The only firmware function
 * it calls is iof_app_report_ready, last, when a start succeeds with a report due: on
 * first start, after a firmware version change, or with changes not yet delivered. */
int iof_init(const struct iof_config *config);

/* Whether the flag is on. Off before iof_init and until a valid flag set turns it on.
 * A restart flag keeps the value it had at start until the next start. When the build
 * sets IOF_READ_MARKS_IN_FLASH, the first read of a flag on trial in a boot writes its
 * read mark to flash and may block; in an interrupt, or when the write fails, it writes
 * nothing and returns off, and a later read tries again (design/agent.md). */
bool iof_flag_is_on(enum iof_flag flag);

/* The firmware may instead state a condition on which the agent confirms a flag itself
 * (design/agent.md, Confirming by condition), for one flag in its file
 * (core/iof_flags.cmake) or for every flag with the build settings IOF_CONFIRM_AFTER_S,
 * powered-on seconds the flag has been on, and IOF_CONFIRM_AFTER_BOOTS, boots that ended
 * with no crash. A flag's own condition wins
 * whole over that of every flag, with both parts the two must both hold, and a flag with
 * neither stays on trial until the firmware confirms it. IoF has no default. Only a flag
 * that has read on counts, from the first tick after the read, and IOF_CONFIRM_SAVE_S,
 * which such a build must set, says how often the count is saved. Every revert still
 * applies until the flag is confirmed, and a firmware update starts the count again.
 *
 * The firmware's verdict on a flag on trial. Ignored unless the flag is on trial, and
 * confirm is ignored while a restart flag waits for a restart to turn on. A failure
 * reverts the flag: off at once for a live flag, from the next start for a restart flag. */
void iof_flag_confirm(enum iof_flag flag);
void iof_flag_fail(enum iof_flag flag);

/* The value of one field the device reports. */
struct iof_field {
    const char *name;
    const char *value;
};

/* Sets the values of the fields this device reports, replacing all of them; none when
 * `count` is 0. IoF takes a value only for a field an operator has defined as reported
 * by devices, and only one that is not empty and has no control character. The array
 * and its text must stay as they are until a later call returns. The core keeps nothing
 * of them across a restart, so call this after each iof_init, before the first report is
 * taken when it can be; the values last delivered are not sent again (IOF-19), in any
 * order. Returns 0, or IOF_ERR_CONFIG before iof_init succeeds, for a missing array,
 * name or value, and for a name given twice, which change nothing. */
int iof_set_fields(const struct iof_field *fields, size_t count);

/* The firmware defines this. The agent calls it when a live flag turns on or off while
 * the firmware runs, with the reason, after the change is published and outside the
 * agent's lock, so it may call the agent. */
void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason);

/* The firmware defines this. The agent calls it, outside its lock, each time something
 * new is waiting to be reported. The firmware decides when the transport takes the
 * report with iof_core_report_take and sends it (IOF-101); the agent sends nothing. */
void iof_app_report_ready(void);

#endif
