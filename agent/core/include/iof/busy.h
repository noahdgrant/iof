/* IOF_ERR_BUSY, defined once: every port and the transports' shared rules return it, and
 * one firmware includes several of their headers. It is apart from iof/core.h, which
 * holds only what a transport calls in the core. */
#ifndef IOF_BUSY_H
#define IOF_BUSY_H

/* The last one has not finished yet. It follows the codes of iof/core.h. */
enum { IOF_ERR_BUSY = -5 };

#endif
