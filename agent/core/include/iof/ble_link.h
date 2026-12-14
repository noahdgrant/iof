/* The rules of the BLE transports that need no radio (design/ble.md, "Chunks", "Control
 * opcodes" and "One contact"): the framing and what counts as server contact. Portable C
 * with no operating system, which calls the agent core. A transport calls it from its
 * stack's callbacks, one call at a time, under a lock of its own.
 *
 * It is not one of the core's sources (agent/core/sources.cmake), so a firmware builds
 * src/ble_link.c only beside a transport that uses it. */
#ifndef IOF_BLE_LINK_H
#define IOF_BLE_LINK_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "iof/busy.h"
#include "iof/core.h"

/* What iof_ble_link_flag_set_chunk returns besides 0. */
enum { IOF_BLE_LINK_SET_COMPLETE = 1 };

/* What the link's calls return besides a code of iof/core.h: a request to refuse. */
enum {
    /* The core still checks the last set. */
    IOF_BLE_LINK_ERR_BUSY = -20,
    /* The chunk or opcode breaks a rule, or the set is too long. The set it belongs to
     * is dropped. */
    IOF_BLE_LINK_ERR_INVALID = -21,
};

/* Control opcodes. */
enum { IOF_BLE_CONTROL_DELIVERED = 1, IOF_BLE_CONTROL_REFUSED = 2, IOF_BLE_CONTROL_CONTACT = 3 };

struct iof_ble_link {
    uint8_t *set;
    size_t set_cap;
    size_t set_len;
    bool set_open;
    /* From the last chunk of a set until the core has checked it. */
    bool checking;

    uint8_t *report;
    size_t report_cap;
    size_t report_len;
    size_t report_sent;
    /* The last chunk of the message begun has been written out. */
    bool report_done;
    uint32_t report_sequence;
    /* A report was sent and has had neither Delivered nor Refused. */
    bool in_flight;
};

/* `set` holds a flag set while the core checks it, `report` the report being sent. */
void iof_ble_link_init(struct iof_ble_link *link, uint8_t *set, size_t set_cap, uint8_t *report,
                       size_t report_cap);

/* A chunk written to Flag Set. Returns 0 while the set goes on; IOF_BLE_LINK_SET_COMPLETE when
 * the chunk ended it, after which the caller runs iof_ble_link_check_set; IOF_BLE_LINK_ERR_BUSY;
 * or IOF_BLE_LINK_ERR_INVALID. */
int iof_ble_link_flag_set_chunk(struct iof_ble_link *link, const uint8_t *chunk, size_t len);

/* Gives the whole set to the core, and counts it as server contact when the core holds
 * it. Returns what iof_core_receive returns. */
int iof_ble_link_check_set(struct iof_ble_link *link);

/* A write to Control. Returns 0, or IOF_BLE_LINK_ERR_INVALID for a value that is not exactly
 * one known opcode. */
int iof_ble_link_control(struct iof_ble_link *link, const uint8_t *data, size_t len);

/* Takes the first message of a contact: the pending report, or, when none waits, a message
 * of no bytes. Returns 0, or a code of iof_core_report_take other than IOF_ERR_NO_REPORT. */
int iof_ble_link_begin_check_in(struct iof_ble_link *link);

/* Takes the pending report. Returns 0; IOF_ERR_BUSY while one waits for Delivered or
 * Refused; or a code of iof_core_report_take, IOF_ERR_NO_REPORT among them. */
int iof_ble_link_begin_report(struct iof_ble_link *link);

/* Writes the next chunk of the message begun into `chunk`, which holds `payload` bytes of
 * message after the flags byte, so is at most payload + 1 long. Returns its length, or 0
 * once the message is whole. */
size_t iof_ble_link_next_chunk(struct iof_ble_link *link, uint8_t *chunk, size_t payload);

/* The gateway has gone: what it never answered stays pending in the core. */
void iof_ble_link_disconnected(struct iof_ble_link *link);

#endif
