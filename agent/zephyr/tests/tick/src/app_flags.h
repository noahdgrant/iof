/* The test firmware's flags: two of the thirty that the large shared vector lists. */
#include "iof/flags.h"

#define APP_FLAGS(X)                        \
	X(F00, "flag-00", IOF_LIVE) \
	X(F29, "flag-29", IOF_LIVE)
IOF_DEFINE_FLAGS(APP_FLAGS)
