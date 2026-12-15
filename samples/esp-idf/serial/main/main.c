/* An ESP-IDF firmware for the ESP32 that checks in with IoF over a serial link, and lights
 * an LED and prints a line while the flag status-led is on. README.md runs it. It uses the
 * ESP-IDF component and the serial example's transport on FreeRTOS
 * (iof/freertos_serial.h) on the UART the build names.
 *
 * It sends each report when the agent says one is ready, and again every few seconds until
 * it is delivered, and confirms the flag once the LED has been lit. */
#include <stdio.h>

#include "driver/gpio.h"
#include "driver/uart.h"
#include "esp_mac.h"
#include "esp_task_wdt.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "nvs_flash.h"
#include "sdkconfig.h"

#include "iof/esp_idf.h"
#include "iof/iof.h"
#include "iof/freertos_serial.h"

#if CONFIG_ESP_CONSOLE_UART && CONFIG_ESP_CONSOLE_UART_NUM == CONFIG_SAMPLE_LINK_UART
#error "The console's output would be mixed into the link: set CONFIG_ESP_CONSOLE_NONE, or move the link (README.md)"
#endif

/* How often the LED follows the flag and the watchdog is fed. */
#define LOOP_MS 100
/* How often a report that was not delivered is sent again. */
#define REPORT_RETRY_MS 5000

/* The longest a flag change waits to reach the device, and how long the connector's ACK
 * may take. */
#define CHECKIN_PERIOD_S 5
#define ACK_TIMEOUT_MS 2000

/* The link's rate, the connector's --baud, and the UART driver's receive buffer. */
#define LINK_BAUD 115200
#define LINK_RX_BUFFER 1024

/* The link outranks the agent, whose task checks signatures, and both outrank the
 * application, which app_main runs at priority 1. */
#define AGENT_PRIORITY (tskIDLE_PRIORITY + 2)
#define LINK_PRIORITY (tskIDLE_PRIORITY + 3)

/* The operator's public key, made from IOF_OPERATOR_KEY by the build. */
static const uint8_t operator_key[] = {
#include "operator_key.inc"
};
/* The key ID the operator gave this key in IoF's [signer]. */
static const struct iof_key key = {.id = 1, .point = operator_key};

/* The device ID: the chip's factory MAC address in hex. */
static char device_id[2 * 6 + 1];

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

static void port_write(void *ctx, const uint8_t *bytes, size_t len)
{
    (void)ctx;
    (void)uart_write_bytes(CONFIG_SAMPLE_LINK_UART, bytes, len);
}

/* Hands the link what the UART driver received. */
static void receive_task(void *arg)
{
    uint8_t byte;

    (void)arg;
    for (;;)
        if (uart_read_bytes(CONFIG_SAMPLE_LINK_UART, &byte, 1, portMAX_DELAY) == 1)
            iof_serial_received(&byte, 1);
}

static esp_err_t port_open(void)
{
    static const uart_config_t uart = {
        .baud_rate = LINK_BAUD,
        .data_bits = UART_DATA_8_BITS,
        .parity = UART_PARITY_DISABLE,
        .stop_bits = UART_STOP_BITS_1,
        .flow_ctrl = UART_HW_FLOWCTRL_DISABLE,
        .source_clk = UART_SCLK_DEFAULT,
    };
    esp_err_t rc = uart_driver_install(CONFIG_SAMPLE_LINK_UART, LINK_RX_BUFFER, 0, 0, NULL, 0);

    if (rc == ESP_OK)
        rc = uart_param_config(CONFIG_SAMPLE_LINK_UART, &uart);
    if (rc == ESP_OK)
        rc = uart_set_pin(CONFIG_SAMPLE_LINK_UART, CONFIG_SAMPLE_LINK_TX_GPIO,
                          CONFIG_SAMPLE_LINK_RX_GPIO, UART_PIN_NO_CHANGE, UART_PIN_NO_CHANGE);
    return rc;
}

/* The new behaviour: the LED lit, and a line on the console for a board with none. */
static void show(bool on)
{
#if CONFIG_SAMPLE_LED_GPIO >= 0
    (void)gpio_set_level(CONFIG_SAMPLE_LED_GPIO, on);
#endif
    printf("status-led: %s\n", on ? "on" : "off");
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

    /* NVS holds the agent's records and the application's data, so a failure is not
     * answered by erasing it. */
    if (nvs_flash_init() != ESP_OK || iof_esp_idf_chip(&chip) != 0 ||
        iof_esp_idf_platform(&chip, &platform) != 0 || iof_init(&config) != 0) {
        printf("the agent did not start: every flag reads off\n");
        return;
    }
    if (port_open() != ESP_OK || iof_serial_start(&serial, LINK_PRIORITY, AGENT_PRIORITY) != 0 ||
        xTaskCreate(receive_task, "receive", 2048, NULL, LINK_PRIORITY, NULL) != pdPASS)
        printf("the link did not start\n");
}

void app_main(void)
{
    uint8_t mac[6] = {0};
    TickType_t reported = 0;
    bool shown = false;

#if CONFIG_SAMPLE_LED_GPIO >= 0
    (void)gpio_reset_pin(CONFIG_SAMPLE_LED_GPIO);
    (void)gpio_set_direction(CONFIG_SAMPLE_LED_GPIO, GPIO_MODE_OUTPUT);
#endif
    show(false);
    (void)esp_efuse_mac_get_default(mac);
    (void)snprintf(device_id, sizeof device_id, "%02x%02x%02x%02x%02x%02x", mac[0], mac[1],
                   mac[2], mac[3], mac[4], mac[5]);
    /* A hang of this loop ends in a panic and a reset, which the next start reads as a
     * crash (iof/esp_idf.h). */
    (void)esp_task_wdt_add(NULL);
    agent_start();
    for (;;) {
        bool on = iof_flag_is_on(IOF_FLAG_STATUS_LED);

        (void)esp_task_wdt_reset();
        if (on != shown) {
            shown = on;
            show(on);
        }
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
