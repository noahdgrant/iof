/* Firmware that starts the agent and defines no iof_app_restart_pending. */
#include "iof/iof.h"

int main(void)
{
    return iof_init(NULL) == IOF_ERR_CONFIG ? 0 : 1;
}
