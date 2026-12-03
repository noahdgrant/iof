/* The measured application's one flag. */
#include "iof/flags.h"

#define APP_FLAGS(X) X(EXAMPLE, "example-flag", IOF_LIVE)
IOF_DEFINE_FLAGS(APP_FLAGS)
