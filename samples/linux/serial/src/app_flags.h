/* The program's one flag, by the name the operator gives it in IoF: while it is on, the
 * program greets the new way. A live flag changes while it runs. */
#include "iof/flags.h"

#define APP_FLAGS(X) X(NEW_GREETING, "new-greeting", IOF_LIVE)
IOF_DEFINE_FLAGS(APP_FLAGS)
