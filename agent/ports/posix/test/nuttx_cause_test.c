/* The NuttX reset cause (design: posix v1.2; IOF-25, IOF-26, IOF-153, IOF-154) on a
 * boardctl the test answers for, against the stub of NuttX's header. */
#include <stdio.h>
#include <sys/boardctl.h>

#include "check.h"
#include "iof/nuttx.h"

static int answer_rc;
static struct boardioc_reset_cause_s answer;

int boardctl(unsigned int cmd, uintptr_t arg)
{
    CHECK(cmd == BOARDIOC_RESET_CAUSE);
    *(struct boardioc_reset_cause_s *)arg = answer;
    return answer_rc;
}

static enum iof_posix_reset cause_of(enum boardioc_reset_cause_e cause, uint32_t flag)
{
    answer_rc = 0;
    answer.cause = cause;
    answer.flag = flag;
    return iof_nuttx_reset_cause(NULL);
}

int main(void)
{
    CHECK(cause_of(BOARDIOC_RESETCAUSE_SYS_RWDT, 0) == IOF_POSIX_RESET_WATCHDOG);
    CHECK(cause_of(BOARDIOC_RESETCAUSE_CORE_MWDT, 1) == IOF_POSIX_RESET_WATCHDOG);
    CHECK(cause_of(BOARDIOC_RESETCAUSE_CORE_RWDT, 0) == IOF_POSIX_RESET_WATCHDOG);
    CHECK(cause_of(BOARDIOC_RESETCAUSE_CPU_MWDT, 0) == IOF_POSIX_RESET_WATCHDOG);
    CHECK(cause_of(BOARDIOC_RESETCAUSE_CPU_RWDT, 0) == IOF_POSIX_RESET_WATCHDOG);

    CHECK(cause_of(BOARDIOC_RESETCAUSE_CORE_SOFT, BOARDIOC_SOFTRESETCAUSE_ASSERT) ==
          IOF_POSIX_RESET_PANIC);
    CHECK(cause_of(BOARDIOC_RESETCAUSE_CPU_SOFT, BOARDIOC_SOFTRESETCAUSE_PANIC) ==
          IOF_POSIX_RESET_PANIC);
    CHECK(cause_of(BOARDIOC_RESETCAUSE_CORE_SOFT, BOARDIOC_SOFTRESETCAUSE_USER_REBOOT) ==
          IOF_POSIX_RESET_POWER_ON);
    CHECK(cause_of(BOARDIOC_RESETCAUSE_CPU_SOFT, BOARDIOC_SOFTRESETCAUSE_ENTER_BOOTLOADER) ==
          IOF_POSIX_RESET_POWER_ON);
    CHECK(cause_of(BOARDIOC_RESETCAUSE_CPU_SOFT, BOARDIOC_SOFTRESETCAUSE_THERMAL) ==
          IOF_POSIX_RESET_POWER_ON);
    CHECK(cause_of(BOARDIOC_RESETCAUSE_CPU_SOFT, 999) == IOF_POSIX_RESET_UNKNOWN);

    CHECK(cause_of(BOARDIOC_RESETCAUSE_SYS_CHIPPOR, 0) == IOF_POSIX_RESET_POWER_ON);
    CHECK(cause_of(BOARDIOC_RESETCAUSE_SYS_BOR, 0) == IOF_POSIX_RESET_POWER_ON);
    CHECK(cause_of(BOARDIOC_RESETCAUSE_CORE_DPSP, 0) == IOF_POSIX_RESET_POWER_ON);
    CHECK(cause_of(BOARDIOC_RESETCAUSE_PIN, 0) == IOF_POSIX_RESET_POWER_ON);
    CHECK(cause_of(BOARDIOC_RESETCAUSE_LOWPOWER, 0) == IOF_POSIX_RESET_POWER_ON);

    CHECK(cause_of(BOARDIOC_RESETCAUSE_NONE, 0) == IOF_POSIX_RESET_UNKNOWN);
    CHECK(cause_of(BOARDIOC_RESETCAUSE_UNKOWN, 0) == IOF_POSIX_RESET_UNKNOWN);
    CHECK(cause_of((enum boardioc_reset_cause_e)99, 0) == IOF_POSIX_RESET_UNKNOWN);

    /* A board that does not answer is unknown, whatever the buffer holds. */
    answer_rc = -1;
    answer.cause = BOARDIOC_RESETCAUSE_SYS_RWDT;
    CHECK(iof_nuttx_reset_cause(NULL) == IOF_POSIX_RESET_UNKNOWN);

    if (failures == 0)
        printf("nuttx_cause_test: all passed\n");
    return failures == 0 ? 0 : 1;
}
