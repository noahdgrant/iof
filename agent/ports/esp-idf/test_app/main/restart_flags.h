/* The test firmware's flags and one restart flag, which it has no handler for: a build
 * with this header must fail to link (IOF-106; scripts/check-esp-idf.sh). */
#include "iof/flags.h"

#define TEST_FLAGS(X)                            \
    X(READ_LIVE, "read-live", IOF_LIVE)          \
    X(UNREAD_LIVE, "unread-live", IOF_LIVE)      \
    X(CONFIRMED_LIVE, "confirmed-live", IOF_LIVE) \
    X(NEW_RESTART, "new-restart", IOF_RESTART)
IOF_DEFINE_FLAGS(TEST_FLAGS)
