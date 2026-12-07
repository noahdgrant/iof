/* The agent core's hooks for the firmware, for the test programs on NuttX, which share
 * one image and so one definition of them. The tests do nothing with them. */
#include "iof/core.h"

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag, (void)reason;
}

void iof_app_restart_pending(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag, (void)reason;
}

void iof_app_report_ready(void)
{
}
