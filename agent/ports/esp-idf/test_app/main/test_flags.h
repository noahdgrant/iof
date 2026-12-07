/* The test firmware's flags, all live: one it reads on trial, one it does not read before
 * the first crash and one it confirms. */
#include "iof/flags.h"

#define TEST_FLAGS(X)                            \
    X(READ_LIVE, "read-live", IOF_LIVE)          \
    X(UNREAD_LIVE, "unread-live", IOF_LIVE)      \
    X(CONFIRMED_LIVE, "confirmed-live", IOF_LIVE)
IOF_DEFINE_FLAGS(TEST_FLAGS)
