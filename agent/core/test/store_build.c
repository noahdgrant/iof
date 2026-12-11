/* store.c compiled again under the sizes BUILD_SLOT, BUILD_PIECE and BUILD_BUFFER,
 * with its functions renamed after BUILD_NAME, which names the store_build it fills. */
#undef IOF_SET_SLOT_SIZE
#undef IOF_SET_PIECE_SIZE
#undef IOF_RECEIVE_BUFFER_SIZE
#define IOF_SET_SLOT_SIZE BUILD_SLOT
#define IOF_SET_PIECE_SIZE BUILD_PIECE
#define IOF_RECEIVE_BUFFER_SIZE BUILD_BUFFER

#define JOIN2(a, b) a##_##b
#define JOIN(a, b) JOIN2(a, b)
#define iof_store_start JOIN(BUILD_NAME, start)
#define iof_store_save_set JOIN(BUILD_NAME, save_set)
#define iof_store_flag_write JOIN(BUILD_NAME, flag_write)
#define iof_store_report_delivered JOIN(BUILD_NAME, report_delivered)
#define iof_store_set_max JOIN(BUILD_NAME, set_max)
#define iof_store_next_revert JOIN(BUILD_NAME, next_revert)
#define iof_store_contact_save JOIN(BUILD_NAME, contact_save)
#define iof_store_take_boot JOIN(BUILD_NAME, take_boot)
#define iof_store_new_version JOIN(BUILD_NAME, new_version)
#define iof_store_full_report_due JOIN(BUILD_NAME, full_report_due)
#define iof_store_undeclared_next JOIN(BUILD_NAME, undeclared_next)
#define iof_store_undeclared_reported JOIN(BUILD_NAME, undeclared_reported)
#define iof_store_fields_delivered JOIN(BUILD_NAME, fields_delivered)
#define iof_store_boot JOIN(BUILD_NAME, boot)
#define iof_store_boot_save JOIN(BUILD_NAME, boot_save)

#include "store.c"
#include "store_build.h"

const struct store_build BUILD_NAME = {
    iof_store_start, iof_store_save_set, iof_store_flag_write, iof_store_report_delivered,
    iof_store_set_max,
};
