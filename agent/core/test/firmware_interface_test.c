#include <string.h>

#include "check.h"
#include "iof/iof.h"
#include "iof/test_platform.h"

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag;
    (void)reason;
}

void iof_app_report_ready(void)
{
}

void iof_app_restart_pending(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag;
    (void)reason;
}

/* The declaration gives one name per flag and a table for reports (IOF-2, IOF-85). */
static void test_flag_table(void)
{
    CHECK(IOF_FLAG_COUNT == 2);
    CHECK(strcmp(iof_flag_table[IOF_FLAG_NEW_FILTER].name, "new-filter") == 0);
    CHECK(iof_flag_table[IOF_FLAG_NEW_FILTER].kind == IOF_LIVE);
    CHECK(iof_flag_table[IOF_FLAG_NEW_FILTER].restart_pending == NULL);
    CHECK(strcmp(iof_flag_table[IOF_FLAG_NEW_MODEM].name, "new-modem") == 0);
    CHECK(iof_flag_table[IOF_FLAG_NEW_MODEM].kind == IOF_RESTART);
    CHECK(iof_flag_table[IOF_FLAG_NEW_MODEM].restart_pending == iof_app_restart_pending);
}

static void test_init_refuses_a_missing_or_incomplete_platform(void)
{
    struct iof_config config = {NULL};
    struct iof_platform incomplete;
    memset(&incomplete, 0, sizeof incomplete);

    CHECK(iof_init(NULL) == IOF_ERR_CONFIG);
    CHECK(iof_init(&config) == IOF_ERR_CONFIG);
    config.platform = &incomplete;
    CHECK(iof_init(&config) == IOF_ERR_CONFIG);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));
}

/* Started with no flag set applied, with no server: every flag reads off (IOF-2, IOF-3). */
static void test_flags_read_off_until_a_set_is_applied(void)
{
    static const uint8_t point[65] = {0x04};
    static const struct iof_key key = {1, point};
    struct iof_test_platform *port = iof_test_platform_new(256, 64);
    struct iof_config config = {NULL, "d", "1.0.0", "r1", &key, 1};
    config.platform = iof_test_platform_interface(port);

    CHECK(iof_init(&config) == 0);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));

    /* Neither flag is on trial, so confirm and fail change nothing. */
    iof_flag_confirm(IOF_FLAG_NEW_FILTER);
    iof_flag_fail(IOF_FLAG_NEW_MODEM);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    iof_test_platform_free(port);
}

int main(void)
{
    test_flag_table();
    test_init_refuses_a_missing_or_incomplete_platform();
    test_flags_read_off_until_a_set_is_applied();
    return failures != 0;
}
