/* The application's flags: one that changes while it runs and one that waits for a
 * restart. Each name is the one the operator gives the flag in IoF. */
#include "iof/flags.h"

#define APP_FLAGS(X)                                                                    \
	X(NEW_GREETING, "new-greeting", IOF_LIVE)                                       \
	X(NEW_RADIO_PROFILE, "new-radio-profile", IOF_RESTART)
IOF_DEFINE_FLAGS(APP_FLAGS)
