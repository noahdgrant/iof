/* The test firmware's flags, both live. */
#include "iof/flags.h"

#define APP_FLAGS(X)                \
	X(FLAG_A, "flag-a", IOF_LIVE) \
	X(FLAG_B, "flag-b", IOF_LIVE)
IOF_DEFINE_FLAGS(APP_FLAGS)
