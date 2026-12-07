/* The agent with no operating system, run from one main loop on the STM32L476 Discovery
 * kit (IOF-148; design: platforms v1.3), as the agent's crash and power-cut tests
 * (IOF-25, IOF-26, IOF-27): the same tests as tests/board-crash runs on Zephyr, and
 * driven by the same script (scripts/test-board-crashes.sh) through the console. It
 * speaks the same lines: see the comment of tests/board-crash/src/main.c for the start
 * line and the commands.
 *
 * The loop in main is how a firmware runs the agent (docs/bare-metal.md): it feeds the
 * watchdog, calls iof_baremetal_poll with the HAL's millisecond count, and does its own
 * work, here the console. The flag set reaches the agent through iof_baremetal_deliver,
 * and a fatal error ends in iof_baremetal_record_fatal, which has the watchdog reset the
 * device. What is not the main loop's is shared with FreeRTOS's and ThreadX's in
 * tests/board-crash/src/crash_stm32l476.h. */
#include "crash_stm32l476.h"
#include "iof/baremetal.h"

/* The bytes the console's interrupt has taken and the main loop has not. */
#define CHARS 64
static volatile uint8_t chars[CHARS];
static volatile unsigned chars_in, chars_out;

void USART2_IRQHandler(void)
{
    uint8_t c;

    /* A byte that finds the ring full is dropped. */
    if (console_take(&c) && chars_in - chars_out < CHARS) {
        chars[chars_in % CHARS] = c;
        chars_in++;
    }
}

/* The HAL counts milliseconds in SysTick, and this count is the agent's clock. */
void SysTick_Handler(void)
{
    HAL_IncTick();
}

void app_fatal(void)
{
    __disable_irq();
    iof_baremetal_record_fatal();
}

/* Called from inside the agent's calls: a firmware that sends its reports sets a mark
 * here and takes the report from its main loop. These tests leave it pending, as the
 * start line is read from it. */
void iof_app_report_ready(void)
{
}

/* Ends the application where it stands. */
static void stop(void)
{
    for (;;) {
    }
}

int main(void)
{
    static struct iof_chip chip;

    stm32l476_chip_early();
    HAL_Init();
    SystemCoreClockUpdate();
    console_open();
    console_listen();

    if (stm32l476_store_open() != 0) {
        say("crash: the store did not open");
        stop();
    }
    chip = *stm32l476_chip();
    chip.verify_p256 = accept_signature;
    if (iof_baremetal_platform(&chip, &platform) != 0) {
        say("crash: the platform layer failed to start");
        stop();
    }
    if (iof_init(&config) != 0) {
        say("crash: the agent failed to start");
        stop();
    }
    make_start_line(stm32l476_reset_causes());
    say("%s", start_line);

    /* A link would deliver from its interrupt; the next poll applies the set. */
    if (iof_baremetal_deliver(flag_set, sizeof flag_set) != 0) {
        say("crash: the agent did not take the flag set");
        stop();
    }
    iof_baremetal_poll(HAL_GetTick());
    say("crash: flag-a=%s", iof_flag_is_on(IOF_FLAG_FLAG_A) ? "on" : "off");
    stm32l476_watchdog_start(WATCHDOG_MS);
    say("crash: ready");

    for (;;) {
        stm32l476_watchdog_feed();
        iof_baremetal_poll(HAL_GetTick());
        if (chars_out != chars_in) {
            uint8_t c = chars[chars_out % CHARS];

            chars_out++;
            if (!console_char(c))
                stop();
        }
    }
}
