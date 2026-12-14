/* What a transport's send call returns besides 0 and the codes of iof_core_report_take,
 * after those of iof/core.h. Every transport of the Zephyr package uses these. */
#ifndef IOF_TRANSPORT_H
#define IOF_TRANSPORT_H

#include "iof/busy.h"

enum { IOF_ERR_SEND = -6 };

#endif
