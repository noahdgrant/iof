/* The agent's crash and power-cut tests on FreeRTOS, on the STM32L476 Discovery kit
 * (IOF-25, IOF-26, IOF-27, IOF-60; design: platforms v1), the same tests as
 * tests/board-crash runs on Zephyr, and driven by the same script
 * (scripts/test-board-crashes.sh) through the console. It speaks the same lines: see the
 * comment of tests/board-crash/src/main.c for the start line and the commands.
 *
 * Here the flag set reaches the agent through the FreeRTOS transport, and a fatal error
 * ends in iof_freertos_record_fatal, which has the watchdog reset the device. The
 * flag set is not signed: the chip's signature check is replaced by one that accepts
 * everything, for this test only. */
#include <stdarg.h>
#include <stdio.h>
#include <string.h>

#include "FreeRTOS.h"
#include "queue.h"
#include "semphr.h"
#include "task.h"

#include "chip_stm32l476.h"
#include "crash_common.h"
#include "iof/freertos.h"
#include "stm32l4xx_hal.h"

#define WATCHDOG_MS 1000
#define POLL_MS 10
/* How long the agent may take to apply the flag set. */
#define SET_WAIT_MS 3000

static UART_HandleTypeDef console;
static StaticQueue_t chars_storage;
static uint8_t chars_items[64];
static QueueHandle_t chars;
static StaticSemaphore_t set_applied_storage;
static SemaphoreHandle_t set_applied;

static void say(const char *fmt, ...) __attribute__((format(printf, 1, 2)));

static void say(const char *fmt, ...)
{
    char line[200];
    va_list args;
    int n;

    va_start(args, fmt);
    n = vsnprintf(line, sizeof line - 1, fmt, args);
    va_end(args);
    if (n > (int)sizeof line - 2)
        n = (int)sizeof line - 2;
    line[n++] = '\n';
    (void)HAL_UART_Transmit(&console, (uint8_t *)line, (uint16_t)n, 1000);
}

/* The ST-Link's serial port: USART2 on PD5 and PD6. */
static void console_open(void)
{
    GPIO_InitTypeDef pins = {.Pin = GPIO_PIN_5 | GPIO_PIN_6,
                             .Mode = GPIO_MODE_AF_PP,
                             .Pull = GPIO_PULLUP,
                             .Speed = GPIO_SPEED_FREQ_HIGH,
                             .Alternate = GPIO_AF7_USART2};

    __HAL_RCC_GPIOD_CLK_ENABLE();
    __HAL_RCC_USART2_CLK_ENABLE();
    HAL_GPIO_Init(GPIOD, &pins);
    console = (UART_HandleTypeDef){.Instance = USART2,
                                   .Init = {.BaudRate = 115200,
                                            .WordLength = UART_WORDLENGTH_8B,
                                            .StopBits = UART_STOPBITS_1,
                                            .Parity = UART_PARITY_NONE,
                                            .Mode = UART_MODE_TX_RX,
                                            .HwFlowCtl = UART_HWCONTROL_NONE,
                                            .OverSampling = UART_OVERSAMPLING_16}};
    (void)HAL_UART_Init(&console);
    set_applied = xSemaphoreCreateBinaryStatic(&set_applied_storage);
    chars = xQueueCreateStatic(sizeof chars_items, 1, chars_items, &chars_storage);
    /* Each byte is taken by the interrupt, as the USART holds only one. */
    HAL_NVIC_SetPriority(USART2_IRQn, 6, 0);
    HAL_NVIC_EnableIRQ(USART2_IRQn);
    __HAL_UART_ENABLE_IT(&console, UART_IT_RXNE);
}

void USART2_IRQHandler(void)
{
    BaseType_t woken = pdFALSE;

    if (__HAL_UART_GET_FLAG(&console, UART_FLAG_ORE))
        __HAL_UART_CLEAR_FLAG(&console, UART_CLEAR_OREF);
    if (__HAL_UART_GET_FLAG(&console, UART_FLAG_RXNE)) {
        uint8_t c = (uint8_t)(console.Instance->RDR & 0xffu);

        /* A byte that finds the queue full is dropped. */
        (void)xQueueSendFromISR(chars, &c, &woken);
    }
    portYIELD_FROM_ISR(woken);
}

/* The firmware's fatal error handler, which every failed assert and stack overflow ends
 * in. */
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

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag;
    (void)reason;
}

void iof_app_report_ready(void)
{
    (void)xSemaphoreGive(set_applied);
}

static int accept_signature(void *ctx, const uint8_t *key, const struct iof_part *parts,
                            size_t count, const uint8_t *signature)
{
    (void)ctx;
    (void)key;
    (void)parts;
    (void)count;
    (void)signature;
    return 0;
}

static int send_report(void *ctx, const uint8_t *report, size_t len)
{
    (void)ctx;
    (void)report;
    (void)len;
    return 0;
}

static struct iof_platform platform;
static const uint8_t point[65] = {0x04};
static const struct iof_key key = {.id = 1, .point = point};
static const struct iof_config config = {
    .platform = &platform,
    .device_id = "d",
    .firmware_version = "1.0.0",
    .hardware_revision = "r1",
    .keys = &key,
    .key_count = 1,
};
static const struct iof_freertos_link link = {.send = send_report};

static char start_line[160];

static void make_start_line(uint32_t cause)
{
    static const struct {
        uint32_t bit;
        const char *name;
    } causes[] = {
        {STM32L476_RESET_BROWNOUT, "brownout"},
        {STM32L476_RESET_PIN, "pin"},           {STM32L476_RESET_SOFTWARE, "software"},
        {STM32L476_RESET_WATCHDOG, "watchdog"},
    };
    const char *states[IOF_FLAG_COUNT];
    size_t n = (size_t)snprintf(start_line, sizeof start_line, "crash: start reset=");
    const char *sep = "";

    for (size_t i = 0; i < ARRAY_SIZE(causes); i++) {
        if (cause & causes[i].bit) {
            n += (size_t)snprintf(start_line + n, sizeof start_line - n, "%s%s", sep,
                                  causes[i].name);
            sep = ",";
        }
    }
    if (*sep == '\0')
        n += (size_t)snprintf(start_line + n, sizeof start_line - n, "none");
    report_states(states);
    for (size_t i = 0; i < IOF_FLAG_COUNT; i++)
        n += (size_t)snprintf(start_line + n, sizeof start_line - n, " %s=%s",
                              iof_flag_table[i].name, states[i]);
}

/* Masks faults, then raises one: the HardFault can't be taken, so the core locks up. */
static void lock_up(void)
{
    __asm__ volatile("cpsid f\n\tudf #0" ::: "memory");
}

/* Runs a command; returns false when the boot ends without the watchdog fed. */
static bool run(const char *command)
{
    if (strcmp(command, "start") == 0) {
        say("%s", start_line);
    } else if (strcmp(command, "confirm") == 0) {
        iof_flag_confirm(IOF_FLAG_FLAG_A);
        say("crash: confirmed flag-a");
    } else if (strcmp(command, "watchdog") == 0) {
        say("crash: no longer feeding the watchdog");
        stm32l476_chip()->watchdog_reset(NULL);
        return false;
    } else if (strcmp(command, "lockup") == 0) {
        say("crash: locking up");
        lock_up();
    } else if (strcmp(command, "fatal") == 0) {
        say("crash: raising a fatal error");
        app_fatal();
    } else if (strcmp(command, "power") == 0) {
        say("crash: waiting for the power cut");
    } else if (command[0] != '\0') {
        say("crash: unknown command %s", command);
    }
    return true;
}

static void app_task(void *arg)
{
    struct iof_chip chip = *stm32l476_chip();
    char line[16];
    size_t len = 0;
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

    if (iof_freertos_transport_start(tskIDLE_PRIORITY + 2, &link) != 0 ||
        iof_freertos_deliver(flag_set, sizeof flag_set) != 0) {
        say("crash: the agent did not take the flag set");
        vTaskSuspend(NULL);
    }
    /* The transport's task applies the set, and the agent then has a report ready. */
    (void)xSemaphoreTake(set_applied, pdMS_TO_TICKS(SET_WAIT_MS));
    say("crash: flag-a=%s", iof_flag_is_on(IOF_FLAG_FLAG_A) ? "on" : "off");
    stm32l476_watchdog_start(WATCHDOG_MS);
    say("crash: ready");

    for (;;) {
        stm32l476_watchdog_feed();
        if (xQueueReceive(chars, &c, pdMS_TO_TICKS(POLL_MS)) != pdTRUE)
            continue;
        if (c != '\r' && c != '\n') {
            if (len < sizeof line - 1)
                line[len++] = (char)c;
            continue;
        }
        line[len] = '\0';
        len = 0;
        if (!run(line))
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
    (void)xTaskCreateStatic(app_task, "app", sizeof stack / sizeof stack[0], NULL,
                            tskIDLE_PRIORITY + 1, stack, &task);
    vTaskStartScheduler();
    for (;;) {
    }
}
