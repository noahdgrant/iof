/* A firmware on native_sim that starts the agent through the Zephyr package and uses
 * every agent function (IOF-48, IOF-122). */
#include <errno.h>

#include <zephyr/drivers/hwinfo.h>
#include <zephyr/ztest.h>

#include "iof/iof.h"
#include "iof/zephyr.h"

#include "fake_hwinfo.h"

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
	ARG_UNUSED(flag);
	ARG_UNUSED(reason);
}

void iof_app_restart_pending(enum iof_flag flag, enum iof_reason reason)
{
	ARG_UNUSED(flag);
	ARG_UNUSED(reason);
}

void iof_app_report_ready(void)
{
}

static struct iof_platform platform;
static const uint8_t point[65] = {0x04};
static const struct iof_key key = {.id = 1, .point = point};
static const struct iof_config config = {
	.platform = &platform,
	.device_id = "d",
	.firmware_version = "1.0.0",
	.hardware_revision = "r1",
	.keys = &key,
	.key_count = 1,
};

static void before(void *fixture)
{
	ARG_UNUSED(fixture);
	fake_hwinfo = (struct fake_hwinfo){
		.supported = RESET_POR | RESET_SOFTWARE | RESET_WATCHDOG | RESET_CPU_LOCKUP,
		.cause = RESET_POR,
	};
}

ZTEST_SUITE(iof_agent, NULL, NULL, before, NULL, NULL);

static void check_every_flag_off(void)
{
	zassert_false(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
	zassert_false(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
}

/* Off is the safe state: with no crash test the agent does not start (IOF-25). */
ZTEST(iof_agent, test_chip_without_reset_cause_and_no_test_fails_init_with_flags_off)
{
	fake_hwinfo.no_reset_cause = true;
	zassert_equal(iof_zephyr_platform(&platform), -ENOTSUP);
	zassert_equal(iof_init(&config), IOF_ERR_CONFIG);
	check_every_flag_off();
}

ZTEST(iof_agent, test_chip_reporting_no_supported_cause_fails_init_with_flags_off)
{
	fake_hwinfo.supported = 0;
	zassert_equal(iof_zephyr_platform(&platform), -ENOTSUP);
	zassert_equal(iof_init(&config), IOF_ERR_CONFIG);
	check_every_flag_off();
}

ZTEST(iof_agent, test_chip_without_watchdog_cause_and_no_test_fails_init_with_flags_off)
{
	fake_hwinfo.supported = RESET_POR | RESET_SOFTWARE;
	zassert_equal(iof_zephyr_platform(&platform), -ENOTSUP);
	zassert_false(iof_platform_valid(&platform));
	zassert_equal(iof_init(&config), IOF_ERR_CONFIG);
	check_every_flag_off();
}

static bool developer_test(void *ctx)
{
	ARG_UNUSED(ctx);
	return false;
}

static void developer_handled(void *ctx)
{
	ARG_UNUSED(ctx);
}

ZTEST(iof_agent, test_chip_without_reset_cause_starts_with_developer_test)
{
	fake_hwinfo.no_reset_cause = true;
	zassert_equal(iof_zephyr_platform(&platform), -ENOTSUP);
	platform.reset_was_crash = developer_test;
	platform.reset_handled = developer_handled;
	zassert_equal(iof_init(&config), 0);
	check_every_flag_off();
}

/* Started with the default crash test and no flag set applied: every flag reads off,
 * and confirm and fail change nothing because no flag is on trial. */
ZTEST(iof_agent, test_agent_starts_and_uses_every_function)
{
	zassert_equal(iof_zephyr_platform(&platform), 0);
	zassert_equal(iof_init(&config), 0);
	check_every_flag_off();

	iof_flag_confirm(IOF_FLAG_NEW_FILTER);
	iof_flag_fail(IOF_FLAG_NEW_MODEM);
	check_every_flag_off();
}
