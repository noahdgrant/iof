/* An application on ThreadX on the STM32L476 Discovery kit that takes flag sets from IoF
 * over its serial port (IOF-146, IOF-147, IOF-150), and lights the green LED (LD5) while
 * the flag green-led is on. The README says how to run it.
 *
 * Three threads: the link to the connector (the ThreadX port's serial transport,
 * iof/threadx_serial.h), the port's thread that checks each flag set, and the
 * application's, which runs the LED, confirms the flag once it has worked and feeds the
 * watchdog. */
#include <stdio.h>

#include "tx_api.h"

#include "chip_stm32l476.h"
#include "iof/iof.h"
#include "iof/threadx_serial.h"
#include "stm32l4xx_hal.h"
#include "verify.h"

/* A smaller number is a higher priority. */
#define LINK_PRIORITY 8
#define AGENT_PRIORITY 9
#define APP_PRIORITY 10
#define APP_STACK_BYTES 4096
/* Longer than the agent takes to check a signature, which holds up the application's
 * thread, and at most the 4095 ms the chip's watchdog counts here. */
#define WATCHDOG_MS 4000
#define POLL_TICKS (TX_TIMER_TICKS_PER_SECOND / 10)
/* The longest a flag change waits to reach the device, and the wait for the connector's
 * ACK. */
#define CHECKIN_PERIOD_S 2
#define ACK_TIMEOUT_MS 1000
/* How often a report the connector did not acknowledge is sent again. */
#define REPORT_RETRY_TICKS (5 * TX_TIMER_TICKS_PER_SECOND)

#define LED_PORT GPIOE
#define LED_PIN GPIO_PIN_8 /* LD5, green */

_Static_assert(TX_TIMER_TICKS_PER_SECOND == 1000, "the HAL counts milliseconds by the tick");

static const uint8_t operator_key[] = {
#include "operator_key.inc"
};
/* The key ID the operator gave this key in IoF's [signer]. */
static const struct iof_key key = {.id = 1, .point = operator_key};

/* The device ID: the chip's unique ID in hex. */
static char device_id[3 * 8 + 1];

static struct iof_chip chip;
static struct iof_platform platform;
static const struct iof_config config = {
    .platform = &platform,
    .device_id = device_id,
    .firmware_version = "1.0.0",
    .hardware_revision = "r1",
    .keys = &key,
    .key_count = 1,
};

static UART_HandleTypeDef uart;
static TX_THREAD app;
static ULONG app_stack[APP_STACK_BYTES / sizeof(ULONG)];

/* The link to the connector is USART2 on PD5 and PD6, the ST-Link's serial port. It
 * carries frames only, so the firmware prints nothing. */
static void uart_open(void)
{
    GPIO_InitTypeDef pins = {.Pin = GPIO_PIN_5 | GPIO_PIN_6,
                             .Mode = GPIO_MODE_AF_PP,
                             .Pull = GPIO_PULLUP,
                             .Speed = GPIO_SPEED_FREQ_HIGH,
                             .Alternate = GPIO_AF7_USART2};

    __HAL_RCC_GPIOD_CLK_ENABLE();
    __HAL_RCC_USART2_CLK_ENABLE();
    HAL_GPIO_Init(GPIOD, &pins);
    uart = (UART_HandleTypeDef){.Instance = USART2,
                                .Init = {.BaudRate = 115200,
                                         .WordLength = UART_WORDLENGTH_8B,
                                         .StopBits = UART_STOPBITS_1,
                                         .Parity = UART_PARITY_NONE,
                                         .Mode = UART_MODE_TX_RX,
                                         .HwFlowCtl = UART_HWCONTROL_NONE,
                                         .OverSampling = UART_OVERSAMPLING_16}};
    (void)HAL_UART_Init(&uart);
}

/* The USART holds one byte, so the interrupt takes each as it comes. */
void USART2_IRQHandler(void)
{
    if (__HAL_UART_GET_FLAG(&uart, UART_FLAG_ORE))
        __HAL_UART_CLEAR_FLAG(&uart, UART_CLEAR_OREF);
    if (__HAL_UART_GET_FLAG(&uart, UART_FLAG_RXNE))
        iof_serial_received_from_isr((uint8_t)(uart.Instance->RDR & 0xffu));
}

static void uart_write(void *ctx, const uint8_t *bytes, size_t len)
{
    (void)ctx;
    (void)HAL_UART_Transmit(&uart, (uint8_t *)bytes, (uint16_t)len, 1000);
}

static void led_open(void)
{
    GPIO_InitTypeDef pin = {.Pin = LED_PIN, .Mode = GPIO_MODE_OUTPUT_PP, .Pull = GPIO_NOPULL,
                            .Speed = GPIO_SPEED_FREQ_LOW};

    __HAL_RCC_GPIOE_CLK_ENABLE();
    HAL_GPIO_WritePin(LED_PORT, LED_PIN, GPIO_PIN_RESET);
    HAL_GPIO_Init(LED_PORT, &pin);
}

/* 80 MHz from the 4 MHz oscillator the chip starts on: at 4 MHz one signature check takes
 * seconds. A clock that fails to start leaves the chip on 4 MHz. */
static void clock_80mhz(void)
{
    RCC_OscInitTypeDef osc = {.OscillatorType = RCC_OSCILLATORTYPE_MSI,
                              .MSIState = RCC_MSI_ON,
                              .MSIClockRange = RCC_MSIRANGE_6,
                              .PLL = {.PLLState = RCC_PLL_ON,
                                      .PLLSource = RCC_PLLSOURCE_MSI,
                                      .PLLM = 1,
                                      .PLLN = 40,
                                      .PLLP = RCC_PLLP_DIV7,
                                      .PLLQ = RCC_PLLQ_DIV2,
                                      .PLLR = RCC_PLLR_DIV2}};
    RCC_ClkInitTypeDef clocks = {.ClockType = RCC_CLOCKTYPE_SYSCLK | RCC_CLOCKTYPE_HCLK |
                                              RCC_CLOCKTYPE_PCLK1 | RCC_CLOCKTYPE_PCLK2,
                                 .SYSCLKSource = RCC_SYSCLKSOURCE_PLLCLK,
                                 .AHBCLKDivider = RCC_SYSCLK_DIV1,
                                 .APB1CLKDivider = RCC_HCLK_DIV1,
                                 .APB2CLKDivider = RCC_HCLK_DIV1};

    if (HAL_RCC_OscConfig(&osc) == HAL_OK)
        (void)HAL_RCC_ClockConfig(&clocks, FLASH_LATENCY_4);
}

static void stack_overflowed(TX_THREAD *thread)
{
    (void)thread;
    iof_threadx_record_fatal();
}

/* The application's thread reads its flag each time round, so it needs no telling. */
void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag;
    (void)reason;
}

void iof_app_report_ready(void)
{
    iof_serial_report_send();
}

/* Starts the agent and the link. When either fails, every flag reads off and the LED
 * stays dark. */
static void start_iof(void)
{
    static const struct iof_serial_config link = {
        .device_id = device_id,
        .write = uart_write,
        .checkin_period_s = CHECKIN_PERIOD_S,
        .ack_timeout_ms = ACK_TIMEOUT_MS,
    };

    (void)snprintf(device_id, sizeof device_id, "%08lx%08lx%08lx",
                   (unsigned long)HAL_GetUIDw0(), (unsigned long)HAL_GetUIDw1(),
                   (unsigned long)HAL_GetUIDw2());
    /* The chip struct is the one of the FreeRTOS example, whose signature check refuses
     * everything, with a real check in its place. */
    chip = *stm32l476_chip();
    chip.verify_p256 = sample_verify_p256;
    if (stm32l476_store_open() != 0 || iof_threadx_platform(&chip, &platform) != 0 ||
        iof_init(&config) != 0 ||
        iof_serial_start(&link, LINK_PRIORITY, AGENT_PRIORITY) != 0)
        return;
    HAL_NVIC_SetPriority(USART2_IRQn, 6, 0);
    HAL_NVIC_EnableIRQ(USART2_IRQn);
    __HAL_UART_ENABLE_IT(&uart, UART_IT_RXNE);
}

static void app_main(ULONG arg)
{
    ULONG reported = 0;

    (void)arg;
    /* First, so that a hang anywhere after is a watchdog reset, which the next start
     * takes for a crash. */
    stm32l476_watchdog_start(WATCHDOG_MS);
    start_iof();
    for (;;) {
        bool on = iof_flag_is_on(IOF_FLAG_GREEN_LED);

        stm32l476_watchdog_feed();
        /* The new behaviour. */
        HAL_GPIO_WritePin(LED_PORT, LED_PIN, on ? GPIO_PIN_SET : GPIO_PIN_RESET);
        /* It worked, so its trial ends. A firmware confirms once its new behaviour has
         * proved itself: here, once the pin of the lit LED reads high. */
        if (on && HAL_GPIO_ReadPin(LED_PORT, LED_PIN) == GPIO_PIN_SET)
            iof_flag_confirm(IOF_FLAG_GREEN_LED);
        if (tx_time_get() - reported >= REPORT_RETRY_TICKS) {
            reported = tx_time_get();
            iof_serial_report_send();
        }
        (void)tx_thread_sleep(POLL_TICKS);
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
    static CHAR app_name[] = "app";

    (void)first_unused_memory;
    (void)tx_thread_stack_error_notify(stack_overflowed);
    (void)tx_thread_create(&app, app_name, app_main, 0, app_stack, sizeof app_stack, APP_PRIORITY,
                           APP_PRIORITY, TX_NO_TIME_SLICE, TX_AUTO_START);
}

int main(void)
{
    stm32l476_chip_early();
    HAL_Init();
    clock_80mhz();
    SystemCoreClockUpdate();
    led_open();
    uart_open();
    tx_kernel_enter();
    return 0; /* not reached: the kernel never returns */
}
