/* What ThreadX's Cortex-M4 port leaves to the firmware: the start of the tick, the
 * priorities of the kernel's exceptions and the SysTick handler. The context switch,
 * PendSV_Handler, is the port's own. */
#include "stm32l4xx_hal.h"
#include "tx_api.h"

/* The kernel's own names, which its headers do not give a firmware. */
extern VOID *_tx_thread_system_stack_ptr;
extern VOID *_tx_initialize_unused_memory;
VOID _tx_initialize_low_level(VOID);
VOID _tx_timer_interrupt(VOID);

/* From the linker script: the top of RAM, and the end of what the image uses. */
extern uint32_t _estack, end;

/* Called by tx_kernel_enter, with interrupts off until the first thread runs. */
VOID _tx_initialize_low_level(VOID)
{
    __disable_irq();
    _tx_thread_system_stack_ptr = &_estack;
    _tx_initialize_unused_memory = &end;
    SysTick->LOAD = SystemCoreClock / TX_TIMER_TICKS_PER_SECOND - 1;
    SysTick->VAL = 0;
    SysTick->CTRL = SysTick_CTRL_CLKSOURCE_Msk | SysTick_CTRL_TICKINT_Msk |
                    SysTick_CTRL_ENABLE_Msk;
    /* The context switch must be the lowest priority of all. */
    NVIC_SetPriority(SVCall_IRQn, 15);
    NVIC_SetPriority(PendSV_IRQn, 15);
    NVIC_SetPriority(SysTick_IRQn, 4);
}

void SysTick_Handler(void)
{
    _tx_timer_interrupt();
}
