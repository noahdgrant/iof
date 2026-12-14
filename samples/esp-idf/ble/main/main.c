/* An ESP-IDF firmware for the ESP32 that checks in with IoF over BLE, and lights an LED
 * and prints a line while the flag status-led is on. README.md runs it. It uses the
 * ESP-IDF component and its BLE transport (iof/esp_idf_ble.h) on a NimBLE host the
 * application owns.
 *
 * It advertises each few seconds while no gateway is connected, sends each report when the
 * agent says one is ready, and again while it is not delivered, and confirms the flag once
 * the LED has been lit. */
#include <stdatomic.h>
#include <stdbool.h>
#include <stdio.h>
#include <string.h>

#include "driver/gpio.h"
#include "esp_mac.h"
#include "esp_task_wdt.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "host/ble_hs.h"
#include "host/util/util.h"
#include "nimble/nimble_port.h"
#include "nimble/nimble_port_freertos.h"
#include "nvs_flash.h"
#include "sdkconfig.h"
#include "services/gap/ble_svc_gap.h"
#include "services/gatt/ble_svc_gatt.h"

#include "iof/esp_idf.h"
#include "iof/esp_idf_ble.h"
#include "iof/iof.h"

/* How often the LED follows the flag and the watchdog is fed. */
#define LOOP_MS 100
/* The longest a flag change waits to reach the device after a contact ends: how often the
 * device advertises again. */
#define CONTACT_PERIOD_MS 5000
/* How often a report that was not delivered is sent again. */
#define REPORT_RETRY_MS 5000

/* The agent's task, which checks signatures, outranks the application, which app_main
 * runs at priority 1. */
#define AGENT_PRIORITY (tskIDLE_PRIORITY + 2)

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

/* Set once the NimBLE host and the controller have synced, and while a gateway is
 * connected. The host's task writes them and the application's loop reads them. */
static atomic_bool synced, connected;
static uint8_t own_addr_type;

void iof_app_report_ready(void)
{
    /* Sends nothing while no gateway is connected: the next contact carries it. */
    (void)iof_ble_report_send();
}

/* Nothing to do: the loop reads the flag. */
void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag;
    (void)reason;
}

/* The new behaviour: the LED lit, and a line on the console for a board with none. */
static void show(bool on)
{
#if CONFIG_SAMPLE_LED_GPIO >= 0
    (void)gpio_set_level(CONFIG_SAMPLE_LED_GPIO, on);
#endif
    printf("status-led: %s\n", on ? "on" : "off");
}

/* The application's GAP events: the transport takes each one. */
static int on_gap_event(struct ble_gap_event *event, void *arg)
{
    (void)arg;
    if (event->type == BLE_GAP_EVENT_CONNECT && event->connect.status == 0)
        atomic_store(&connected, true);
    else if (event->type == BLE_GAP_EVENT_DISCONNECT)
        atomic_store(&connected, false);
    iof_ble_gap_event(event);
    return 0;
}

static void on_sync(void)
{
    if (ble_hs_util_ensure_addr(0) == 0 && ble_hs_id_infer_auto(0, &own_addr_type) == 0)
        atomic_store(&synced, true);
}

/* Lets a gateway find the device. BLE_HS_EALREADY says it already does. */
static void advertise(void)
{
    static const struct ble_gap_adv_params params = {
        .conn_mode = BLE_GAP_CONN_MODE_UND,
        .disc_mode = BLE_GAP_DISC_MODE_GEN,
    };
    int rc = iof_ble_advertise(own_addr_type, &params, on_gap_event, NULL);

    if (rc != 0 && rc != BLE_HS_EALREADY)
        printf("not advertising: %d\n", rc);
}

static void host_task(void *arg)
{
    (void)arg;
    nimble_port_run();
    nimble_port_freertos_deinit();
}

/* Starts the agent, the NimBLE host and the transport. On failure every flag stays off. */
static void agent_start(void)
{
    /* NVS holds the agent's records and the application's data, so a failure is not
     * answered by erasing it. */
    if (nvs_flash_init() != ESP_OK || iof_esp_idf_chip(&chip) != 0 ||
        iof_esp_idf_platform(&chip, &platform) != 0 || iof_init(&config) != 0) {
        printf("the agent did not start: every flag reads off\n");
        return;
    }
    if (nimble_port_init() != ESP_OK) {
        printf("BLE did not start\n");
        return;
    }
    ble_hs_cfg.sync_cb = on_sync;
    ble_svc_gap_init();
    ble_svc_gatt_init();
    /* Before the host runs, as NimBLE takes no service after that. */
    if (iof_ble_init(device_id, AGENT_PRIORITY) != 0) {
        printf("the BLE transport did not start\n");
        return;
    }
    nimble_port_freertos_init(host_task);
}

void app_main(void)
{
    uint8_t mac[6] = {0};
    TickType_t advertised = 0, reported = 0;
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
        TickType_t now = xTaskGetTickCount();

        (void)esp_task_wdt_reset();
        if (on != shown) {
            shown = on;
            show(on);
        }
        /* The new behaviour ran and worked, so it ends its trial. */
        if (on)
            iof_flag_confirm(IOF_FLAG_STATUS_LED);
        if (atomic_load(&synced) && !atomic_load(&connected) &&
            now - advertised >= pdMS_TO_TICKS(CONTACT_PERIOD_MS)) {
            advertised = now;
            advertise();
        }
        if (now - reported >= pdMS_TO_TICKS(REPORT_RETRY_MS)) {
            reported = now;
            (void)iof_ble_report_send();
        }
        vTaskDelay(pdMS_TO_TICKS(LOOP_MS));
    }
}
