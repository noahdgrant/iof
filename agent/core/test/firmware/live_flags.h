/* A firmware with live flags only, which needs no restart handler. */
#include "iof/flags.h"

#define LIVE_FLAGS(X) X(NEW_FILTER, "new-filter", IOF_LIVE)
IOF_DEFINE_FLAGS(LIVE_FLAGS)
