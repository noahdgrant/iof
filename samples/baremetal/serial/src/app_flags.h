/* The application's one flag, by the name the operator gives it in IoF: while it is on,
 * the firmware lights the board's green LED. A live flag changes while it runs. */
#include "iof/flags.h"

#define APP_FLAGS(X) X(GREEN_LED, "green-led", IOF_LIVE)
IOF_DEFINE_FLAGS(APP_FLAGS)
