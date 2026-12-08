/* The firmware's flags: the name between quotes is the one the operator gives the flag in
 * IoF. */
#include "iof/flags.h"

#define APP_FLAGS(X) X(STATUS_LED, "status-led", IOF_LIVE)
IOF_DEFINE_FLAGS(APP_FLAGS)
