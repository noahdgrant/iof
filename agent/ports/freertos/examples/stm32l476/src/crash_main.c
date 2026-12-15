/* The agent's crash and power-cut tests on FreeRTOS, on the STM32L476 Discovery kit
 * (IOF-25, IOF-26, IOF-27, IOF-60; design/platforms.md), the same tests as
 * tests/board-crash runs on Zephyr, and driven by the same script
 * (scripts/test-board-crashes.sh) through the console. It speaks the same lines: see the
 * comment of tests/board-crash/src/main.c for the start line and the commands.
 *
 * Here the flag set reaches the agent through the FreeRTOS task, and a fatal error
 * ends in iof_freertos_record_fatal, which has the watchdog reset the device. What is
 * not FreeRTOS's is shared with ThreadX's in tests/board-crash/src/crash_stm32l476.h. */
#include "FreeRTOS.h"
#include "queue.h"
#include "semphr.h"
#include "task.h"

#include "crash_stm32l476.h"
#include "iof/freertos.h"
#include "iof/freertos_task.h"

static StaticQueue_t chars_storage;
static uint8_t chars_items[64];
static QueueHandle_t chars;
static StaticSemaphore_t set_applied_storage;
static SemaphoreHandle_t set_applied;

void USART2_IRQHandler(void)
{
    BaseType_t woken = pdFALSE;
    uint8_t c;

    /* A byte that finds the queue full is dropped. */
    if (console_take(&c))
        (void)xQueueSendFromISR(chars, &c, &woken);
    portYIELD_FROM_ISR(woken);
}

void app_fatal(void)
{
    iof_freertos_record_fatal();
}

void vApplicationStackOverflowHook(TaskHandle_t task, char *name)
{
    (void)task;
    (void)name;
    app_fatal();
}

void iof_app_report_ready(void)
{
    (void)xSemaphoreGive(set_applied);
}

static const struct iof_freertos_link link = {.send = send_report};

static void app_task(void *arg)
{
    struct iof_chip chip = *stm32l476_chip();
    uint8_t c;

    (void)arg;
    if (stm32l476_store_open() != 0) {
        say("crash: the store did not open");
        vTaskSuspend(NULL);
    }
    chip.verify_p256 = accept_signature;
    if (iof_freertos_platform(&chip, &platform) != 0) {
        say("crash: the platform layer failed to start");
        vTaskSuspend(NULL);
    }
    if (iof_init(&config) != 0) {
        say("crash: the agent failed to start");
        vTaskSuspend(NULL);
    }
    make_start_line(stm32l476_reset_causes());
    say("%s", start_line);

    if (iof_freertos_task_start(tskIDLE_PRIORITY + 2, &link) != 0 ||
        iof_freertos_deliver(flag_set, sizeof flag_set) != 0) {
        say("crash: the agent did not take the flag set");
        vTaskSuspend(NULL);
    }
    /* The FreeRTOS task applies the set, and the agent then has a report ready. */
    (void)xSemaphoreTake(set_applied, pdMS_TO_TICKS(SET_WAIT_MS));
    say("crash: flag-a=%s", iof_flag_is_on(IOF_FLAG_FLAG_A) ? "on" : "off");
    stm32l476_watchdog_start(WATCHDOG_MS);
    say("crash: ready");

    for (;;) {
        stm32l476_watchdog_feed();
        if (xQueueReceive(chars, &c, pdMS_TO_TICKS(POLL_MS)) == pdTRUE && !console_char(c))
            vTaskSuspend(NULL);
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
    return xTaskGetTickCount();
}

int main(void)
{
    static StaticTask_t task;
    static StackType_t stack[1024];

    stm32l476_chip_early();
    HAL_Init();
    SystemCoreClockUpdate();
    console_open();
    set_applied = xSemaphoreCreateBinaryStatic(&set_applied_storage);
    chars = xQueueCreateStatic(sizeof chars_items, 1, chars_items, &chars_storage);
    console_listen();
    (void)xTaskCreateStatic(app_task, "app", sizeof stack / sizeof stack[0], NULL,
                            tskIDLE_PRIORITY + 1, stack, &task);
    vTaskStartScheduler();
    for (;;) {
    }
}
