#include "iof/nuttx.h"

#include <stdint.h>
#include <sys/boardctl.h>

static enum iof_posix_reset software_reset(uint32_t reason)
{
    switch (reason) {
    case BOARDIOC_SOFTRESETCAUSE_ASSERT:
    case BOARDIOC_SOFTRESETCAUSE_PANIC:
        return IOF_POSIX_RESET_PANIC;
    case BOARDIOC_SOFTRESETCAUSE_USER_REBOOT:
    case BOARDIOC_SOFTRESETCAUSE_ENTER_BOOTLOADER:
    case BOARDIOC_SOFTRESETCAUSE_ENTER_RECOVERY:
    case BOARDIOC_SOFTRESETCAUSE_RESTORE_FACTORY:
    case BOARDIOC_SOFTRESETCAUSE_RESTORE_FACTORY_INQUIRY:
    case BOARDIOC_SOFTRESETCAUSE_THERMAL:
        return IOF_POSIX_RESET_POWER_ON;
    default:
        return IOF_POSIX_RESET_UNKNOWN;
    }
}

enum iof_posix_reset iof_nuttx_reset_cause(void *ctx)
{
    (void)ctx;
    struct boardioc_reset_cause_s why = {0};
    if (boardctl(BOARDIOC_RESET_CAUSE, (uintptr_t)&why) < 0)
        return IOF_POSIX_RESET_UNKNOWN;
    switch (why.cause) {
    case BOARDIOC_RESETCAUSE_SYS_RWDT:
    case BOARDIOC_RESETCAUSE_CORE_MWDT:
    case BOARDIOC_RESETCAUSE_CORE_RWDT:
    case BOARDIOC_RESETCAUSE_CPU_MWDT:
    case BOARDIOC_RESETCAUSE_CPU_RWDT:
        return IOF_POSIX_RESET_WATCHDOG;
    case BOARDIOC_RESETCAUSE_CORE_SOFT:
    case BOARDIOC_RESETCAUSE_CPU_SOFT:
        return software_reset(why.flag);
    case BOARDIOC_RESETCAUSE_SYS_CHIPPOR:
    case BOARDIOC_RESETCAUSE_SYS_BOR:
    case BOARDIOC_RESETCAUSE_CORE_DPSP:
    case BOARDIOC_RESETCAUSE_PIN:
    case BOARDIOC_RESETCAUSE_LOWPOWER:
        return IOF_POSIX_RESET_POWER_ON;
    default:
        return IOF_POSIX_RESET_UNKNOWN;
    }
}
