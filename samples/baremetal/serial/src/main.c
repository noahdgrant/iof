/* An application with no operating system on the STM32L476 Discovery kit that takes flag
 * sets from IoF over its serial port (IOF-146, IOF-148, IOF-150), and lights the green
 * LED (LD5) while the flag green-led is on. The README says how to run it.
 *
 * One main loop does everything (docs/bare-metal.md): it feeds the watchdog, polls the
 * link to the connector and the agent, sends reports and runs the LED. The only
 * interrupts take the UART's bytes and count milliseconds. */
#include <stdio.h>

#include "chip_stm32l476.h"
#include "iof/baremetal.h"
#include "iof/iof.h"
#include "iof/baremetal_serial.h"
#include "stm32l4xx_hal.h"
#include "verify.h"

/* Longer than the longest pass of the main loop, the one that checks a set's signature
 * and writes it, and at most the 4095 ms the chip's watchdog counts here. */
#define WATCHDOG_MS 4000
/* The longest a flag change waits to reach the device, and the wait for the connector's
 * ACK. */
#define CHECKIN_PERIOD_S 2
#define ACK_TIMEOUT_MS 1000
/* How often a report that was not delivered is sent again. */
#define REPORT_RETRY_MS 500

#define LED_PORT GPIOE
#define LED_PIN GPIO_PIN_8 /* LD5, green */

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

/* Call once the transport has started. */
static void uart_listen(void)
{
    HAL_NVIC_SetPriority(USART2_IRQn, 6, 0);
    HAL_NVIC_EnableIRQ(USART2_IRQn);
    __HAL_UART_ENABLE_IT(&uart, UART_IT_RXNE);
}

/* The USART holds one byte, so the interrupt takes each as it comes. */
void USART2_IRQHandler(void)
{
    if (__HAL_UART_GET_FLAG(&uart, UART_FLAG_ORE))
        __HAL_UART_CLEAR_FLAG(&uart, UART_CLEAR_OREF);
    if (__HAL_UART_GET_FLAG(&uart, UART_FLAG_RXNE))
        iof_serial_receive((uint8_t)(uart.Instance->RDR & 0xffu));
}

static void uart_write(const uint8_t *bytes, size_t len)
{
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

/* 80 MHz from the 4 MHz oscillator the chip starts on: at 4 MHz a signature check in
 * software takes longer than the watchdog allows. */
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

/* The HAL counts milliseconds in SysTick, and this count is the agent's clock. */
void SysTick_Handler(void)
{
    HAL_IncTick();
}

/* A crash: the watchdog resets the chip, and the next start reverts each flag on trial
 * that was read as on in this one. Call it from your own failed asserts too. */
void HardFault_Handler(void)
{
    __disable_irq();
    iof_baremetal_record_fatal();
}

/* The main loop reads its flag on every pass, so it needs no telling. */
void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag;
    (void)reason;
}

/* Called from inside the agent's calls: it sets a mark, and the main loop sends. */
static bool report_waiting;

void iof_app_report_ready(void)
{
    report_waiting = true;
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
    if (stm32l476_store_open() != 0 || iof_baremetal_platform(&chip, &platform) != 0 ||
        iof_init(&config) != 0 || iof_serial_start(&link) != 0)
        return;
    uart_listen();
}

int main(void)
{
    uint32_t reported_ms = 0;

    stm32l476_chip_early();
    HAL_Init();
    clock_80mhz();
    SystemCoreClockUpdate();
    led_open();
    uart_open();
    /* First, so that a hang anywhere after is a watchdog reset, which the next start
     * takes for a crash. */
    stm32l476_watchdog_start(WATCHDOG_MS);
    start_iof();

    for (;;) {
        uint32_t now = HAL_GetTick();
        bool on;

        stm32l476_watchdog_feed();
        /* Both do nothing when the agent or the link did not start. */
        iof_serial_poll(now);
        iof_baremetal_poll(now);

        /* The report policy (IOF-101): as soon as a report waits, and again until it is
         * delivered. A call with nothing to send does nothing. */
        if (report_waiting || now - reported_ms >= REPORT_RETRY_MS) {
            report_waiting = false;
            reported_ms = now;
            (void)iof_serial_report_send();
        }

        /* The new behaviour. */
        on = iof_flag_is_on(IOF_FLAG_GREEN_LED);
        HAL_GPIO_WritePin(LED_PORT, LED_PIN, on ? GPIO_PIN_SET : GPIO_PIN_RESET);
        /* It worked, so its trial ends. A firmware confirms once its new behaviour has
         * proved itself: here, once the pin of the lit LED reads high. */
        if (on && HAL_GPIO_ReadPin(LED_PORT, LED_PIN) == GPIO_PIN_SET)
            iof_flag_confirm(IOF_FLAG_GREEN_LED);
    }
}
