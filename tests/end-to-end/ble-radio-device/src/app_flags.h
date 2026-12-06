/* The device's one flag, which the end-to-end test turns on from IoF. */
#include "iof/flags.h"

#define APP_FLAGS(X) X(E2E, "e2e-flag", IOF_LIVE)
IOF_DEFINE_FLAGS(APP_FLAGS)
