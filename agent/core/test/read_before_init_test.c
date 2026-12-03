/* A fresh process: the agent has not been started (IOF-132). */
#include "check.h"
#include "iof/iof.h"

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag;
    (void)reason;
}

void iof_app_report_ready(void)
{
}

void iof_app_restart_pending(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag;
    (void)reason;
}

int main(void)
{
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));

    iof_flag_confirm(IOF_FLAG_NEW_FILTER);
    iof_flag_fail(IOF_FLAG_NEW_MODEM);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    return failures != 0;
}
