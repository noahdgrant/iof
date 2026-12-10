/* The test firmware's flags: one live, one restart. */
#include "iof/flags.h"

#define APP_FLAGS(X)                        \
	X(NEW_FILTER, "new-filter", IOF_LIVE) \
	X(NEW_MODEM, "new-modem", IOF_RESTART)
IOF_DEFINE_FLAGS(APP_FLAGS)
