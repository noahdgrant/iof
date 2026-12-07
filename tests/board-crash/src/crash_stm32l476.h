/* What the crash test applications on the STM32L476 Discovery kit share when no Zephyr
 * runs them, under FreeRTOS (agent/ports/freertos/examples/stm32l476), ThreadX
 * (agent/ports/threadx/examples/stm32l476) and no operating system
 * (agent/ports/baremetal/examples/stm32l476): the console, the agent's configuration,
 * the start line and the commands of tests/board-crash/src/main.c. Each crash_main.c
 * supplies its threads or its main loop, the queue the console's interrupt fills and
 * app_fatal. Included by one source file. */
#ifndef CRASH_STM32L476_H
#define CRASH_STM32L476_H

#include <stdarg.h>
#include <stdio.h>
#include <string.h>

#include "chip_stm32l476.h"
#include "crash_common.h"
#include "stm32l4xx_hal.h"

#define WATCHDOG_MS 1000
#define POLL_MS 10
/* How long the agent may take to apply the flag set. */
#define SET_WAIT_MS 3000

/* The firmware's fatal error handler, which every failed assert and stack overflow ends
 * in. It does not return. */
void app_fatal(void);

static UART_HandleTypeDef console;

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
}

/* Takes each byte by the interrupt, as the USART holds only one. Call once the queue
 * USART2_IRQHandler fills exists. */
static void console_listen(void)
{
    HAL_NVIC_SetPriority(USART2_IRQn, 6, 0);
    HAL_NVIC_EnableIRQ(USART2_IRQn);
    __HAL_UART_ENABLE_IT(&console, UART_IT_RXNE);
}

/* In USART2_IRQHandler: whether a byte arrived, and the byte. */
static bool console_take(uint8_t *c)
{
    if (__HAL_UART_GET_FLAG(&console, UART_FLAG_ORE))
        __HAL_UART_CLEAR_FLAG(&console, UART_CLEAR_OREF);
    if (!__HAL_UART_GET_FLAG(&console, UART_FLAG_RXNE))
        return false;
    *c = (uint8_t)(console.Instance->RDR & 0xffu);
    return true;
}

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag;
    (void)reason;
}

/* The flag set is not signed, so the chip's signature check is replaced by one that
 * accepts everything, for this test only. */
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

/* The link of the operating systems' transports. */
__attribute__((unused)) static int send_report(void *ctx, const uint8_t *report, size_t len)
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

/* Adds a byte from the console to the command line, and runs the line when it ends.
 * Returns false as run does. */
static bool console_char(uint8_t c)
{
    static char line[16];
    static size_t len;

    if (c != '\r' && c != '\n') {
        if (len < sizeof line - 1)
            line[len++] = (char)c;
        return true;
    }
    line[len] = '\0';
    len = 0;
    return run(line);
}

#endif
