/* The agent's crash and power-cut tests on ThreadX, on the STM32L476 Discovery kit
 * (IOF-25, IOF-26, IOF-27, IOF-147; design: platforms v1.2), the same tests as
 * tests/board-crash runs on Zephyr, and driven by the same script
 * (scripts/test-board-crashes.sh) through the console. It speaks the same lines: see the
 * comment of tests/board-crash/src/main.c for the start line and the commands.
 *
 * Here the flag set reaches the agent through the ThreadX transport, and a fatal error
 * ends in iof_threadx_record_fatal, which has the watchdog reset the device. What is not
 * ThreadX's is shared with FreeRTOS's in tests/board-crash/src/crash_stm32l476.h. */
#include "tx_api.h"

#include "crash_stm32l476.h"
#include "iof/threadx.h"

#define APP_PRIORITY 10
/* The transport's thread outranks the application's, so a set is applied as it is
 * delivered. */
#define IOF_PRIORITY 9
#define APP_STACK_BYTES 4096
#define CHARS 64
/* A tick is a millisecond in this build. */
_Static_assert(TX_TIMER_TICKS_PER_SECOND == 1000, "the HAL counts milliseconds by the tick");

static TX_QUEUE chars;
/* A ThreadX queue message is a whole number of words. */
static ULONG chars_items[CHARS];
static TX_SEMAPHORE set_applied;
static TX_THREAD app;
static ULONG app_stack[APP_STACK_BYTES / sizeof(ULONG)];

void USART2_IRQHandler(void)
{
    uint8_t c;

    if (console_take(&c)) {
        ULONG word = c;

        /* A byte that finds the queue full is dropped. */
        (void)tx_queue_send(&chars, &word, TX_NO_WAIT);
    }
}

void app_fatal(void)
{
    iof_threadx_record_fatal();
}

static void stack_overflowed(TX_THREAD *thread)
{
    (void)thread;
    app_fatal();
}

void iof_app_report_ready(void)
{
    (void)tx_semaphore_put(&set_applied);
}

static const struct iof_threadx_link link = {.send = send_report};

static void stop(void)
{
    (void)tx_thread_suspend(tx_thread_identify());
}

static void app_main(ULONG arg)
{
    struct iof_chip chip = *stm32l476_chip();
    ULONG word;

    (void)arg;
    if (stm32l476_store_open() != 0) {
        say("crash: the store did not open");
        stop();
    }
    chip.verify_p256 = accept_signature;
    if (iof_threadx_platform(&chip, &platform) != 0) {
        say("crash: the platform layer failed to start");
        stop();
    }
    if (iof_init(&config) != 0) {
        say("crash: the agent failed to start");
        stop();
    }
    make_start_line(stm32l476_reset_causes());
    say("%s", start_line);

    /* The first report was ready at the start; wait only for the set's. */
    (void)tx_semaphore_get(&set_applied, TX_NO_WAIT);
    if (iof_threadx_transport_start(IOF_PRIORITY, &link) != 0 ||
        iof_threadx_deliver(flag_set, sizeof flag_set) != 0) {
        say("crash: the agent did not take the flag set");
        stop();
    }
    /* The transport's thread applies the set, and the agent then has a report ready. */
    (void)tx_semaphore_get(&set_applied, SET_WAIT_MS);
    say("crash: flag-a=%s", iof_flag_is_on(IOF_FLAG_FLAG_A) ? "on" : "off");
    stm32l476_watchdog_start(WATCHDOG_MS);
    say("crash: ready");

    for (;;) {
        stm32l476_watchdog_feed();
        if (tx_queue_receive(&chars, &word, POLL_MS) == TX_SUCCESS &&
            !console_char((uint8_t)word))
            stop();
    }
}

/* The HAL counts milliseconds by the kernel's tick, and the kernel owns SysTick. */
HAL_StatusTypeDef HAL_InitTick(uint32_t priority)
{
    (void)priority;
    return HAL_OK;
}

uint32_t HAL_GetTick(void)
{
    return tx_time_get();
}

void tx_application_define(void *first_unused_memory)
{
    static CHAR app_name[] = "app", chars_name[] = "chars", applied_name[] = "applied";

    (void)first_unused_memory;
    (void)tx_thread_stack_error_notify(stack_overflowed);
    (void)tx_queue_create(&chars, chars_name, TX_1_ULONG, chars_items, sizeof chars_items);
    (void)tx_semaphore_create(&set_applied, applied_name, 0);
    (void)tx_thread_create(&app, app_name, app_main, 0, app_stack, sizeof app_stack, APP_PRIORITY,
                           APP_PRIORITY, TX_NO_TIME_SLICE, TX_AUTO_START);
    console_listen();
}

int main(void)
{
    stm32l476_chip_early();
    HAL_Init();
    SystemCoreClockUpdate();
    console_open();
    tx_kernel_enter();
    return 0; /* not reached: the kernel never returns */
}
