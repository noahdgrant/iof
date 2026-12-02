/* The chip's reset cause, played by the test. These replace Zephyr's weak hwinfo
 * functions, which report that the chip has none. */
#include <errno.h>

#include <zephyr/drivers/hwinfo.h>

#include "fake_hwinfo.h"

struct fake_hwinfo fake_hwinfo;

int z_impl_hwinfo_get_supported_reset_cause(uint32_t *supported)
{
	if (fake_hwinfo.no_reset_cause) {
		return -ENOSYS;
	}
	*supported = fake_hwinfo.supported;
	return 0;
}

int z_impl_hwinfo_get_reset_cause(uint32_t *cause)
{
	if (fake_hwinfo.no_reset_cause) {
		return -ENOSYS;
	}
	if (fake_hwinfo.cause_unreadable) {
		return -EIO;
	}
	*cause = fake_hwinfo.cause;
	return 0;
}

int z_impl_hwinfo_clear_reset_cause(void)
{
	if (fake_hwinfo.no_reset_cause) {
		return -ENOSYS;
	}
	fake_hwinfo.cause = 0;
	return 0;
}
