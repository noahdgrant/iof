/* What NuttX 13.1.1 lacks on the STM32L476 Discovery kit, filled in by the firmware
 * (design: posix v1.2; IOF-25, IOF-26, IOF-152, IOF-153, IOF-154): the reset cause, read
 * from RCC_CSR, which the board does not answer through boardctl; a mark that an assertion
 * made the reset; and a board_reset the board does not define. Builds only on that board. */
#include <nuttx/config.h>

#include <nuttx/arch.h>
#include <nuttx/board.h>
#include <nuttx/sched.h>
#include <stdbool.h>
#include <stdint.h>

#include "board.h"

/* RCC_CSR (RM0351, 6.4.29) and its flags. Read as a plain register: NuttX keeps its
 * register names inside the architecture's own folder. */
#define RCC_CSR (*(volatile uint32_t *)0x40021094)
#define RCC_CSR_RMVF (1u << 23)
#define RCC_CSR_PINRSTF (1u << 26)
#define RCC_CSR_BORRSTF (1u << 27) /* also set by a power-on */
#define RCC_CSR_SFTRSTF (1u << 28)
#define RCC_CSR_IWDGRSTF (1u << 29)
#define RCC_CSR_WWDGRSTF (1u << 30)
#define RCC_CSR_LPWRRSTF (1u << 31)

/* The end of SRAM2, which the chip keeps through a reset and NuttX does not use
 * (CONFIG_STM32_SRAM2_HEAP is off): the mark an assertion leaves in the last two words,
 * and below it the agent's retained memory. Both hold garbage after a power-up, and the
 * mark is two words so that garbage is unlikely to pass for it. */
#define SRAM2_END 0x10008000u
#define PANIC_MARK ((volatile uint32_t *)(SRAM2_END - 8))
#define PANIC_MAGIC_A 0x1f1a6001u
#define PANIC_MAGIC_B 0xe0c0ffeeu

uint32_t *iof_board_retained_memory(size_t len)
{
    return (uint32_t *)(SRAM2_END - 8 - len);
}

/* Called by an assertion before the board resets (CONFIG_BOARD_CRASHDUMP_CUSTOM). */
void board_crashdump(uintptr_t sp, struct tcb_s *tcb, const char *filename, int lineno,
                     const char *msg, void *regs)
{
    (void)sp, (void)tcb, (void)filename, (void)lineno, (void)msg, (void)regs;
    PANIC_MARK[0] = PANIC_MAGIC_A;
    PANIC_MARK[1] = PANIC_MAGIC_B;
}

/* Called by an assertion (CONFIG_BOARD_RESET_ON_ASSERT) and by boardctl. */
int board_reset(int status)
{
    (void)status;
    up_systemreset();
    return 0;
}

struct iof_board_cause iof_board_take_reset_cause(void)
{
    struct iof_board_cause c;
    uint32_t csr = RCC_CSR;
    bool panic = PANIC_MARK[0] == PANIC_MAGIC_A && PANIC_MARK[1] == PANIC_MAGIC_B;
    /* A watchdog or software reset also sets the pin flag, and a power-on the BOR flag
     * and the pin flag, so the flags are read most specific first. */
    if (csr & (RCC_CSR_IWDGRSTF | RCC_CSR_WWDGRSTF)) {
        c.cause = IOF_POSIX_RESET_WATCHDOG, c.name = "watchdog";
    } else if (csr & RCC_CSR_BORRSTF) {
        c.cause = IOF_POSIX_RESET_POWER_ON, c.name = "power-on";
    } else if (csr & RCC_CSR_SFTRSTF) {
        c.cause = panic ? IOF_POSIX_RESET_PANIC : IOF_POSIX_RESET_POWER_ON;
        c.name = panic ? "panic" : "restart";
    } else if (csr & (RCC_CSR_LPWRRSTF | RCC_CSR_PINRSTF)) {
        c.cause = IOF_POSIX_RESET_POWER_ON, c.name = "pin";
    } else {
        c.cause = IOF_POSIX_RESET_UNKNOWN, c.name = "unknown";
    }
    PANIC_MARK[0] = PANIC_MARK[1] = 0;
    RCC_CSR |= RCC_CSR_RMVF;
    return c;
}
