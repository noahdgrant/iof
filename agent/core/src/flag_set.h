/* Checking a received flag set (design/agent.md, Security; Flag set in
 * design/protocol/decisions/2026-12-09-flag-identifiers.md).
 * Inside the core: the firmware does not call it. */
#ifndef IOF_FLAG_SET_H
#define IOF_FLAG_SET_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "iof/key.h"
#include "iof/platform.h"

/* A flag's identifier: the 32-bit FNV-1a hash of its name (IOF-252). */
uint32_t iof_flag_id(const char *name);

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
 * platform, and only then decodes the payload. Fills `set` when accepted. On a refusal
 * `set` is zero but for its number: the uint under payload key 2 when the signature is
 * valid, so that the refusal names the set it refuses, and 0 when the signature fails,
 * the envelope can't be read or the payload has no such number. A set with the number
 * already held is accepted: what it changes is for the caller. */
enum iof_set_outcome iof_set_check(const struct iof_platform *platform,
                                   const struct iof_set_rules *rules,
                                   const uint8_t *message, size_t len, struct iof_set *set);

/* What an accepted set says about one flag. */
struct iof_set_flag {
    /* The set lists the flag under key 3. */
    bool listed;
    /* The set names the flag as disabled under key 4. */
    bool disabled;
    /* The flag has no limits, or one of them matches the firmware version. */
    bool in_limits;
    /* The revert number the set retries, when `has_retry`. */
    bool has_retry;
    uint64_t retry;
};

/* Fills `flag` with what `set`, accepted by iof_set_check and its payload still in
 * place, says about the flag `name` on firmware `version` (design/protocol.md, Flag set). A
 * limit given as text matches only that exact version; a range matches only a version
 * of three dot-separated runs of digits, each end included. When the set lists a name
 * twice, the first entry counts. Returns false, with nothing listed, if the payload
 * can't be read. */
bool iof_set_flag_find(const struct iof_set *set, const char *name, const char *version,
                       struct iof_set_flag *flag);

#endif
