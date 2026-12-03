/* Firmware that starts the agent and defines no iof_app_restart_pending. */
#include "iof/iof.h"

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag;
    (void)reason;
}

void iof_app_report_ready(void)
{
}

int main(void)
{
    return iof_init(NULL) == IOF_ERR_CONFIG ? 0 : 1;
}
