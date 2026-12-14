/* A FreeRTOS firmware for the STM32L476 Discovery kit that checks in with IoF over a
 * serial link and lights the green LED (LD5) while the flag status-led is on. README.md
 * runs it. It uses the FreeRTOS port, the chip struct of agent/ports/chip/examples/stm32l476
 * with the signature check beside it, and the serial example's transport
 * (iof/freertos_serial.h) on USART2, the ST-Link's serial port.
 *
 * It sends each report when the agent says one is ready, and again every few seconds
 * until it is delivered, and confirms the flag once the LED has been lit. */
#include <stdio.h>

#include "FreeRTOS.h"
#include "task.h"

#include "chip_stm32l476.h"
#include "iof/iof.h"
#include "iof/freertos.h"
#include "iof/freertos_serial.h"
#include "stm32l4xx_hal.h"
#include "p256m_verify.h"

/* How often the LED follows the flag and the watchdog is fed. */
#define LOOP_MS 100
#define WATCHDOG_MS 4000
/* How often a report that was not delivered is sent again. */
#define REPORT_RETRY_MS 5000

/* The longest a flag change waits to reach the device, and how long the connector's ACK
 * may take. */
#define CHECKIN_PERIOD_S 5
#define ACK_TIMEOUT_MS 2000

/* The link outranks the agent, whose task checks signatures, and both outrank the
 * application, so a hung task of theirs stops the watchdog's feed. */
#define APP_PRIORITY (tskIDLE_PRIORITY + 1)
#define AGENT_PRIORITY (tskIDLE_PRIORITY + 2)
#define LINK_PRIORITY (tskIDLE_PRIORITY + 3)

/* LD5, the green LED. */
#define LED_PORT GPIOE
#define LED_PIN GPIO_PIN_8

static UART_HandleTypeDef port;

/* The operator's public key, made from IOF_OPERATOR_KEY by the build. */
static const uint8_t operator_key[] = {
#include "operator_key.inc"
};
/* The key ID the operator gave this key in IoF's [signer]. */
static const struct iof_key key = {.id = 1, .point = operator_key};

/* The device ID: the chip's 96-bit unique ID in hex. */
static char device_id[2 * 12 + 1];

static struct iof_platform platform;
static const struct iof_config config = {
    .platform = &platform,
    .device_id = device_id,
    .firmware_version = "1.0.0",
    .hardware_revision = "r1",
    .keys = &key,
    .key_count = 1,
};

/* A failed assert and a stack overflow end here: the watchdog resets the device, and the
 * next start reverts the flags read on trial. A hard fault stops the feed by itself. */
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
    iof_serial_report_send();
}

/* Nothing to do: the loop reads the flag. */
void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag;
    (void)reason;
}

void USART2_IRQHandler(void)
{
    BaseType_t woken = pdFALSE;

    if (__HAL_UART_GET_FLAG(&port, UART_FLAG_ORE))
        __HAL_UART_CLEAR_FLAG(&port, UART_CLEAR_OREF);
    if (__HAL_UART_GET_FLAG(&port, UART_FLAG_RXNE))
        iof_serial_received_from_isr((uint8_t)(port.Instance->RDR & 0xffu), &woken);
    portYIELD_FROM_ISR(woken);
}

static void port_write(void *ctx, const uint8_t *bytes, size_t len)
{
    (void)ctx;
    (void)HAL_UART_Transmit(&port, (uint8_t *)bytes, (uint16_t)len, ACK_TIMEOUT_MS);
}

/* USART2 on PD5 and PD6, at the connector's --baud. */
static void port_open(void)
{
    GPIO_InitTypeDef pins = {.Pin = GPIO_PIN_5 | GPIO_PIN_6,
                             .Mode = GPIO_MODE_AF_PP,
                             .Pull = GPIO_PULLUP,
                             .Speed = GPIO_SPEED_FREQ_HIGH,
                             .Alternate = GPIO_AF7_USART2};

    __HAL_RCC_GPIOD_CLK_ENABLE();
    __HAL_RCC_USART2_CLK_ENABLE();
    HAL_GPIO_Init(GPIOD, &pins);
    port = (UART_HandleTypeDef){.Instance = USART2,
                                .Init = {.BaudRate = 115200,
                                         .WordLength = UART_WORDLENGTH_8B,
                                         .StopBits = UART_STOPBITS_1,
                                         .Parity = UART_PARITY_NONE,
                                         .Mode = UART_MODE_TX_RX,
                                         .HwFlowCtl = UART_HWCONTROL_NONE,
                                         .OverSampling = UART_OVERSAMPLING_16}};
    (void)HAL_UART_Init(&port);
}

/* Takes each byte by the interrupt, as the USART holds only one. Call before the link
 * starts, so its first ACK is not missed; the link ignores bytes until then. */
static void port_listen(void)
{
    HAL_NVIC_SetPriority(USART2_IRQn, configLIBRARY_MAX_SYSCALL_INTERRUPT_PRIORITY + 1, 0);
    HAL_NVIC_EnableIRQ(USART2_IRQn);
    __HAL_UART_ENABLE_IT(&port, UART_IT_RXNE);
}

static void led_open(void)
{
    GPIO_InitTypeDef pin = {.Pin = LED_PIN, .Mode = GPIO_MODE_OUTPUT_PP};

    __HAL_RCC_GPIOE_CLK_ENABLE();
    HAL_GPIO_WritePin(LED_PORT, LED_PIN, GPIO_PIN_RESET);
    HAL_GPIO_Init(LED_PORT, &pin);
}

/* 80 MHz from the 4 MHz MSI: a software signature check takes about half a second at this
 * speed, and twenty times that on the clock the chip starts on, past the watchdog. */
static void clock_open(void)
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

    /* A chip that stays on the slow clock would be reset by its watchdog at each flag
     * set, so stop here instead. */
    if (HAL_RCC_OscConfig(&osc) != HAL_OK ||
        HAL_RCC_ClockConfig(&clocks, FLASH_LATENCY_4) != HAL_OK)
        for (;;) {
        }
}

/* Starts the agent and its link. On failure every flag stays off. */
static void agent_start(void)
{
    static const struct iof_serial_config serial = {
        .device_id = device_id,
        .checkin_period_s = CHECKIN_PERIOD_S,
        .ack_timeout_ms = ACK_TIMEOUT_MS,
        .write = port_write,
    };
    static struct iof_chip chip;

    chip = *stm32l476_chip();
    chip.verify_p256 = p256m_verify;
    if (stm32l476_store_open() == 0 && iof_freertos_platform(&chip, &platform) == 0 &&
        iof_init(&config) == 0) {
        port_listen();
        (void)iof_serial_start(&serial, LINK_PRIORITY, AGENT_PRIORITY);
    }
}

static void app_task(void *arg)
{
    TickType_t reported = 0;

    (void)arg;
    /* The watchdog runs first: the agent's fatal error call needs it. */
    stm32l476_watchdog_start(WATCHDOG_MS);
    agent_start();
    for (;;) {
        bool on = iof_flag_is_on(IOF_FLAG_STATUS_LED);

        stm32l476_watchdog_feed();
        HAL_GPIO_WritePin(LED_PORT, LED_PIN, on ? GPIO_PIN_SET : GPIO_PIN_RESET);
        /* The new behaviour ran and worked, so it ends its trial. */
        if (on)
            iof_flag_confirm(IOF_FLAG_STATUS_LED);
        if (xTaskGetTickCount() - reported >= pdMS_TO_TICKS(REPORT_RETRY_MS)) {
            reported = xTaskGetTickCount();
            iof_serial_report_send();
        }
        vTaskDelay(pdMS_TO_TICKS(LOOP_MS));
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
    const uint32_t unique[3] = {HAL_GetUIDw0(), HAL_GetUIDw1(), HAL_GetUIDw2()};

    stm32l476_chip_early();
    HAL_Init();
    clock_open();
    SystemCoreClockUpdate();
    led_open();
    port_open();
    for (size_t i = 0; i < 3; i++)
        (void)snprintf(device_id + 8 * i, 9, "%08lx", (unsigned long)unique[i]);
    (void)xTaskCreateStatic(app_task, "app", sizeof stack / sizeof stack[0], NULL, APP_PRIORITY,
                            stack, &task);
    vTaskStartScheduler();
    for (;;) {
    }
}
