#ifndef FAKE_HWINFO_H
#define FAKE_HWINFO_H

#include <stdbool.h>
#include <stdint.h>

struct fake_hwinfo {
	bool no_reset_cause; /* the hwinfo calls fail with -ENOSYS */
	bool cause_unreadable; /* only hwinfo_get_reset_cause fails, with -EIO */
	uint32_t supported;
	uint32_t cause;
};

extern struct fake_hwinfo fake_hwinfo;

#endif
