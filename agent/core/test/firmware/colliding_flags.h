/* Two flags whose names have one identifier, as a header written by hand can list them:
 * "costarring" and "liquid" share their 32-bit FNV-1a hash. */
#include "iof/flags.h"

#define COLLIDING_FLAGS(X)                 \
    X(COSTARRING, "costarring", IOF_LIVE)  \
    X(LIQUID, "liquid", IOF_LIVE)
IOF_DEFINE_FLAGS(COLLIDING_FLAGS)
