/* The firmware interface of the agent (design: agent v1). The build names the
 * firmware's flag header as IOF_FLAGS_HEADER; see iof/flags.h. */
#ifndef IOF_IOF_H
#define IOF_IOF_H

#include <stdbool.h>

#include "iof/flags.h"
#include "iof/platform.h"

#ifndef IOF_FLAGS_HEADER
#error "Define IOF_FLAGS_HEADER as the header that declares the firmware's flags (see iof/flags.h)"
#endif
#include IOF_FLAGS_HEADER

struct iof_config {
    const struct iof_platform *platform;
};

/* iof_init returns 0 or one of these. */
enum { IOF_ERR_CONFIG = -1 };

/* Starts the agent. Fails with IOF_ERR_CONFIG when config or its platform is
 * missing or incomplete; every flag then stays off. */
int iof_init(const struct iof_config *config);

/* Whether the flag is on. Off before iof_init and until a valid flag set turns it on. */
bool iof_flag_is_on(enum iof_flag flag);

/* The firmware's verdict on a flag on trial. Ignored unless the flag is on trial. */
void iof_flag_confirm(enum iof_flag flag);
void iof_flag_fail(enum iof_flag flag);

#endif
