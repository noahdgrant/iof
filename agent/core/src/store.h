/* The agent's storage: the held flag set in two slots switched by one commit record,
 * a record per flag matched by name, and reconciling those records at every start
 * (design/agent.md, Storage; IOF-16, IOF-17, IOF-51, IOF-52). Inside the core: the
 * firmware does not call it.
 *
 * The firmware developer sets three sizes as build macros, and IoF has no default
 * for any of them:
 *   IOF_SET_SLOT_SIZE        flash bytes for each of the two slots that hold a set
 *   IOF_SET_PIECE_SIZE       bytes of set in each stored record. Each record adds 13
 *                            bytes, so the piece size plus 13 must fit one record of
 *                            the store (store_record_max). A flag's name plus the
 *                            firmware version plus 11 bytes, 4 more with read marks in
 *                            flash and 8 more when a flag has a condition, must fit in
 *                            one piece
 *   IOF_RECEIVE_BUFFER_SIZE  RAM bytes that hold a whole set
 * The store keeps one copy of its state, as the agent is one per device. */
#ifndef IOF_STORE_H
#define IOF_STORE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "flag_set.h"
#include "iof/platform.h"

/* A flag's state, numbered as in the report (design/protocol.md). A flag with no record is off. */
enum iof_flag_state {
    IOF_STATE_OFF = 0,
    IOF_STATE_TRIAL = 1,
    IOF_STATE_CONFIRMED = 2,
    IOF_STATE_REVERTED = 3,
};

/* What the store keeps for one flag. */
struct iof_flag_record {
    enum iof_flag_state state;
    uint8_t revert_reason;
    uint32_t revert_number;
    bool read_since_on;
    bool awaiting_report;
    /* The number of the boot in which the flag's read mark was written, or 0 for none.
     * Stored only by a build that sets IOF_READ_MARKS_IN_FLASH. */
    uint32_t read_boot;
    /* While on trial under a condition: the flag has read on in this trial, under the
     * running firmware, so the condition counts. */
    bool counting;
    /* What the condition has counted since: powered-on seconds, and boots that ended
     * with no crash. */
    uint32_t ran_s, boots;
    /* Confirmed by its condition, not by the firmware. */
    bool by_condition;
    /* A restart flag's trial that began after its boot's start: that boot's reads may
     * be of the trial before, so they start no count. */
    bool late_trial;
};

/* What the store functions return. */
enum iof_store_result {
    IOF_STORE_OK = 0,
    /* A record was damaged, or the stored set failed its check: the store was
     * cleared, so every flag is off and a full report is due. */
    IOF_STORE_DAMAGED = 1,
    /* A config or flag name the store can't take, or a call before a start. */
    IOF_STORE_ERR_CONFIG = -1,
    /* A store read, write or delete failed, or at a start no flag record number
     * read as missing, so nothing was cleared. After a save or a flag write what is
     * stored is the old state or the new. After a start, every record is off, `held`
     * holds no set, and the store takes no other call until a start succeeds: the
     * next start finishes the work this one left. */
    IOF_STORE_ERR_IO = -2,
    /* A set larger than a slot or the receive buffer. */
    IOF_STORE_ERR_TOO_LARGE = -3,
};

struct iof_store_config {
    const struct iof_platform *platform;
    /* The device ID and keys that the stored set is checked against again; the
     * store fills in the rest of the rules. */
    const struct iof_set_rules *rules;
    /* The running firmware's version, stamped on each flag record written. */
    const char *firmware_version;
    /* The names of the flags the firmware declares, in its order. */
    const char *const *flags;
    size_t flag_count;
    /* Some flag has a condition, so a record may also hold what it counted. */
    bool conditions;
};

/* What the device holds after a start. */
struct iof_held {
    /* When true, `set` is the stored set, checked again; its payload is in the
     * store's receive buffer. */
    bool holds_set;
    struct iof_set set;
    /* A full report is due: none was delivered from the firmware version now running,
     * as at first start, or one was and the store was cleared since. */
    bool full_report;
    /* The sequence number of the next report: one more than the last delivered. */
    uint32_t sequence;
    /* Some record of a flag no longer declared awaits its report. */
    bool undeclared;
    /* The mark of the field values IoF last took, as iof_store_fields_delivered saved
     * it: 0 if never saved, and 1, which no values have, when it can't be told, as
     * when it is damaged. */
    uint32_t fields;
    /* The boot number iof_store_take_boot last saved: 0 if never saved, and UINT32_MAX
     * when it is damaged. */
    uint32_t take_boot;
    /* Powered-on seconds without server contact, as last saved: 0 if never saved, and
     * after a start that fails or finds the counter damaged. */
    uint32_t contact_s;
};

/* Loads the stored set and checks it again, loads the flag records and reconciles
 * them with the declared flags:
 *  - A declared flag with no record is off.
 *  - A reverted record is kept, declared or not.
 *  - A record awaiting its report is kept, declared or not.
 *  - Any other record of a flag that is no longer declared is dropped.
 * A confirmed record written by another firmware version stays confirmed until
 * iof_store_new_version. Running it again gives the same result, and a power cut during it is repaired by
 * the next. Fills `records[i]` for `config->flags[i]`. On anything but IOF_STORE_OK
 * every record is off, `held` holds no set nor undeclared record, and a full report
 * is due. A record longer
 * than this build's pieces, as an update that makes them smaller leaves, is damage. */
enum iof_store_result iof_store_start(const struct iof_store_config *config,
                                      struct iof_flag_record *records,
                                      struct iof_held *held);

/* After a start: returns each confirmed record written by another firmware version to
 * trial, with no read mark, has each condition count again from nothing, and updates
 * `records` (as filled by the start) for the declared ones (design/agent.md, Startup step
 * 4; IOF-29). With conditions, each declared flag on trial is stamped with the running
 * version too, and `updated`, one entry per declared flag, is set for each that another
 * version had written: no read under that version counts. Running it again gives the same result, and a
 * power cut during it is finished by the next start that runs it. */
enum iof_store_result iof_store_new_version(struct iof_flag_record *records, bool *updated);

/* Stores a set that passed its check, with its number: writes it to the slot not in
 * use, then the commit record. A power cut leaves the old set or the new one. */
enum iof_store_result iof_store_save_set(const uint8_t *message, size_t len, uint64_t number);

/* Stores the record of the declared flag `flag` (an index into config->flags). An
 * off record not awaiting its report is deleted. */
enum iof_store_result iof_store_flag_write(size_t flag, const struct iof_flag_record *record);

/* The largest set, in bytes, that the store takes: the smaller of a slot and the
 * receive buffer. */
size_t iof_store_set_max(void);

/* Gives the next revert number and saves it, so that no number is given twice, across
 * restarts too (design/protocol.md, Flag states). The first is 1. On IOF_STORE_ERR_IO the
 * number is still given and not given again until a restart, but it may be given again
 * after one. A damaged counter is cleared with the rest of the store at start. */
enum iof_store_result iof_store_next_revert(uint32_t *number);

/* Saves the powered-on seconds without server contact, which the next start gives in
 * iof_held.contact_s. A damaged counter is cleared with the rest of the store at start. */
enum iof_store_result iof_store_contact_save(uint32_t seconds);

/* A full report was asked for: until one is delivered, each start finds a full
 * report due. */
enum iof_store_result iof_store_full_report_due(void);

/* A report was delivered: saves `next_sequence`, the sequence number of the next
 * report, which the next start gives in iof_held.sequence. When the report was `full`,
 * it also saves the running firmware version as reported, so that the next start
 * finds no full report due. */
enum iof_store_result iof_store_report_delivered(uint32_t next_sequence, bool full);

/* A report is about to leave for the first time in this boot: saves the boot's number
 * among those that took one, which the next start gives in iof_held.take_boot. */
enum iof_store_result iof_store_take_boot(uint32_t number);

/* A delivered report carried field values, or was full with none: saves their mark,
 * which the next start gives in iof_held.fields. */
enum iof_store_result iof_store_fields_delivered(uint32_t mark);

/* The record of a flag no longer declared that awaits its report. `name` points into
 * the store's buffer and holds until the next store call. */
struct iof_undeclared {
    struct iof_flag_record record;
    const uint8_t *name;
    size_t name_len;
};

/* Finds, from flag record `*k` on, the next record of a flag no longer declared that
 * awaits its report, fills `u` and moves `*k` past it; start with `*k` at 0. Sets
 * `found` false when there is none left. Records are numbered afresh by a flag write
 * or iof_store_undeclared_reported, so a walk makes no other store call. */
enum iof_store_result iof_store_undeclared_next(size_t *k, struct iof_undeclared *u, bool *found);

/* A report holding every record that iof_store_undeclared_next finds was delivered:
 * a reverted one stays, no longer awaiting, and any other is dropped. */
enum iof_store_result iof_store_undeclared_reported(void);

/* Read marks in flash, for a build that sets IOF_READ_MARKS_IN_FLASH
 * (design/agent.md, Crash detection and read marks). Each mark is kept in its flag's record, as
 * iof_flag_record.read_boot; the boot record says which boot it was written in. */
struct iof_boot {
    /* The boot's number. */
    uint32_t number;
    /* The first boot whose read marks count should this one crash: this one, or, while
     * the crash of an earlier boot is not yet handled, that boot. */
    uint32_t first;
    /* Its start is done. */
    bool done;
};

/* Gives the boot record as iof_store_boot_save last saved it. IOF_STORE_DAMAGED, with
 * `*boot` all 0, when it is missing, damaged or can't be read: which boot ended is then
 * unknown. The store's clearing keeps it. */
enum iof_store_result iof_store_boot(struct iof_boot *boot);
/* Saves the boot record. One write. */
enum iof_store_result iof_store_boot_save(const struct iof_boot *boot);

#endif
