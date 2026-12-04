/* The store's functions as one build of store.c has them, so that a test can start a
 * store written by one build under another, as a firmware update that changes the
 * storage sizes does. */
#ifndef IOF_STORE_BUILD_H
#define IOF_STORE_BUILD_H

#include "store.h"

struct store_build {
    enum iof_store_result (*start)(const struct iof_store_config *config,
                                   struct iof_flag_record *records, struct iof_held *held);
    enum iof_store_result (*save_set)(const uint8_t *message, size_t len, uint64_t number);
    enum iof_store_result (*flag_write)(size_t flag, const struct iof_flag_record *record);
    enum iof_store_result (*report_delivered)(uint32_t next_sequence, bool full);
    size_t (*set_max)(void);
};

/* store.c built again with a 256-byte slot, 64-byte pieces and a 128-byte receive
 * buffer: smaller than the slot. */
extern const struct store_build small_buffer;
/* store.c built again with a 256-byte slot, 96-byte pieces and a 512-byte receive
 * buffer. */
extern const struct store_build large_pieces;
/* store.c built again with a 256-byte slot, 64-byte pieces, a 512-byte receive buffer
 * and IOF_READ_MARKS_IN_FLASH. */
extern const struct store_build marks_in_flash;

#endif
