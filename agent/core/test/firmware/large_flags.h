/* Two of the thirty flags that the shared vector signed-flag-set/ok-large lists. */
#include "iof/flags.h"

#define LARGE_FLAGS(X)          \
    X(F00, "flag-00", IOF_LIVE) \
    X(F29, "flag-29", IOF_LIVE)
IOF_DEFINE_FLAGS(LARGE_FLAGS)
