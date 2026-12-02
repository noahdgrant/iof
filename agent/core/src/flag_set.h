/* Checking a received flag set (design: agent v1, Security; protocol v1.1, Flag set).
 * Inside the core: the firmware does not call it. */
#ifndef IOF_FLAG_SET_H
#define IOF_FLAG_SET_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "iof/platform.h"

/* The outcome of a check. A refusal's value is its reason-* rule in protocol/iof.cddl. */
enum iof_set_outcome {
    IOF_SET_ACCEPTED = 0,
    IOF_SET_REFUSED_SIGNATURE = 1,
    IOF_SET_REFUSED_DEVICE = 2,
    IOF_SET_REFUSED_OLDER = 3,
    IOF_SET_REFUSED_TOO_LARGE = 4,
    IOF_SET_REFUSED_VERSION = 5,
    IOF_SET_REFUSED_MALFORMED = 6,
};

/* A public key the firmware holds: its key ID and its P-256 point, 65 bytes uncompressed. */
struct iof_key {
    uint64_t id;
    const uint8_t *point;
};

/* What the device knows when a set arrives. */
struct iof_set_rules {
    const char *device_id;
    const struct iof_key *keys;
    size_t key_count;
    /* The number of the set the device holds, if it holds one. */
    bool holds_set;
    uint64_t held_number;
    /* Bytes the firmware allotted to the flag set; a larger message is refused. */
    size_t storage;
};

/* An accepted set. `payload` points into the message that was checked. */
struct iof_set {
    uint64_t number;
    bool full_report;
    const uint8_t *payload;
    size_t payload_len;
};

/* Checks a COSE_Sign1 flag set: parses the envelope, verifies the signature with the
 * platform, and only then decodes the payload. Fills `set` only when accepted. A set
 * with the number already held is accepted: what it changes is for the caller. */
enum iof_set_outcome iof_set_check(const struct iof_platform *platform,
                                   const struct iof_set_rules *rules,
                                   const uint8_t *message, size_t len, struct iof_set *set);

#endif
