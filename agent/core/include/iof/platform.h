/* The platform interface: everything the agent core needs from the device.
 * The core calls only these members; a port supplies them (design: agent v1). */
#ifndef IOF_PLATFORM_H
#define IOF_PLATFORM_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

/* One piece of a signed message, checked in order without joining the pieces. */
struct iof_part {
    const uint8_t *data;
    size_t len;
};

/* Every function takes the port's own state as `ctx`. Functions returning int
 * return 0 on success and a negative value on failure. */

/* What store_read returns when no record has the number, and only then. It is no
 * errno value, so a port's other failures can't be taken for it. */
#define IOF_ERR_NOT_FOUND (-0x1000)
/* The bytes of retained memory the read marks need for `flags` declared flags: a
 * three-word header, then one word per flag. */
#define IOF_RETAINED_BYTES(flags) (4u * (3u + (flags)))

struct iof_platform {
    void *ctx;

    /* Numbered records. One write is atomic across a power cut. store_read fails,
     * with an error other than IOF_ERR_NOT_FOUND, for a record longer than `cap`. */
    int (*store_read)(void *ctx, uint32_t id, void *buf, size_t cap, size_t *len);
    int (*store_write)(void *ctx, uint32_t id, const void *data, size_t len);
    int (*store_delete)(void *ctx, uint32_t id);
    /* Largest record the store takes. */
    size_t store_record_max;

    /* ECDSA P-256 over the parts in order. Returns 0 only for a valid signature. */
    int (*verify_p256)(void *ctx, const uint8_t *key, const struct iof_part *parts,
                       size_t count, const uint8_t *signature);

    /* Memory that keeps its contents across a restart, for the read marks: on a
     * 4-byte boundary, and at least IOF_RETAINED_BYTES(number of declared flags). */
    void *retained;
    size_t retained_len;

    /* The crash test; the developer may replace it. */
    bool (*reset_was_crash)(void *ctx);
    /* Called once crash reverts are saved, to clear what the test read. */
    void (*reset_handled)(void *ctx);

    /* Seconds since start. */
    uint32_t (*uptime_s)(void *ctx);

    /* Guard changes of state. */
    void (*lock)(void *ctx);
    void (*unlock)(void *ctx);

    /* Whether the caller runs in an interrupt. Needed only by a build that sets
     * IOF_READ_MARKS_IN_FLASH, whose agent will not start without it: a read in an
     * interrupt can't write flash, so it returns off. */
    bool (*in_interrupt)(void *ctx);
};

/* True when every function and the retained memory are present; in_interrupt counts
 * only in a build that sets IOF_READ_MARKS_IN_FLASH. The core will check this when it
 * starts. */
bool iof_platform_valid(const struct iof_platform *platform);

#endif
