/* An ESP-IDF firmware for the ESP32 that checks in with IoF over MQTT, and lights an LED
 * and prints a line while the flag status-led is on. README.md runs it. It uses the
 * ESP-IDF component's MQTT transport (iof/esp_idf_mqtt.h) on an esp-mqtt client of its
 * own, over Wi-Fi, or over the Ethernet QEMU emulates.
 *
 * It checks in when the agent says a report is ready, and every few seconds to collect a
 * change, and confirms the flag once the LED has been lit. */
#include <stdio.h>
#include <string.h>

#include "driver/gpio.h"
#include "esp_eth.h"
#include "esp_event.h"
#include "esp_mac.h"
#include "esp_netif.h"
#include "esp_task_wdt.h"
#include "esp_wifi.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "mqtt_client.h"
#include "nvs_flash.h"
#include "sdkconfig.h"

#include "iof/esp_idf.h"
#include "iof/esp_idf_mqtt.h"
#include "iof/iof.h"

/* How often the LED follows the flag and the watchdog is fed. */
#define LOOP_MS 100
/* The longest a flag change waits to reach the device. */
#define CHECK_IN_PERIOD_MS 5000
/* How long after a lost connection the client tries again. */
#define RECONNECT_MS 2000

/* The agent's task checks signatures, and outranks the application, which app_main runs
 * at priority 1. */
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

void iof_app_report_ready(void)
{
    /* Before the client has connected this sends nothing, and the loop tries again. */
    (void)iof_esp_idf_mqtt_check_in();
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

#if CONFIG_SAMPLE_NET_QEMU
static esp_err_t network_start(void)
{
    eth_mac_config_t mac_config = ETH_MAC_DEFAULT_CONFIG();
    eth_phy_config_t phy_config = ETH_PHY_DEFAULT_CONFIG();
    phy_config.autonego_timeout_ms = 100;
    esp_eth_config_t eth_config = ETH_DEFAULT_CONFIG(esp_eth_mac_new_openeth(&mac_config),
                                                     esp_eth_phy_new_dp83848(&phy_config));
    esp_netif_config_t netif_config = ESP_NETIF_DEFAULT_ETH();
    esp_netif_t *netif = esp_netif_new(&netif_config);
    esp_eth_handle_t eth = NULL;
    esp_err_t rc = esp_eth_driver_install(&eth_config, &eth);

    if (rc == ESP_OK)
        rc = esp_netif_attach(netif, esp_eth_new_netif_glue(eth));
    if (rc == ESP_OK)
        rc = esp_eth_start(eth);
    return rc;
}
#else
/* Connects, and connects again after each loss. */
static void wifi_event(void *arg, esp_event_base_t base, int32_t id, void *data)
{
    (void)arg, (void)base, (void)data;
    if (id == WIFI_EVENT_STA_START || id == WIFI_EVENT_STA_DISCONNECTED)
        (void)esp_wifi_connect();
}

static esp_err_t network_start(void)
{
    wifi_init_config_t init = WIFI_INIT_CONFIG_DEFAULT();
    wifi_config_t wifi = {0};

    strncpy((char *)wifi.sta.ssid, CONFIG_SAMPLE_WIFI_SSID, sizeof wifi.sta.ssid);
    strncpy((char *)wifi.sta.password, CONFIG_SAMPLE_WIFI_PASSWORD, sizeof wifi.sta.password);
    (void)esp_netif_create_default_wifi_sta();
    esp_err_t rc = esp_wifi_init(&init);
    if (rc == ESP_OK)
        rc = esp_event_handler_register(WIFI_EVENT, ESP_EVENT_ANY_ID, wifi_event, NULL);
    if (rc == ESP_OK)
        rc = esp_wifi_set_mode(WIFI_MODE_STA);
    if (rc == ESP_OK)
        rc = esp_wifi_set_config(WIFI_IF_STA, &wifi);
    if (rc == ESP_OK)
        rc = esp_wifi_start();
    return rc;
}
#endif

/* Every event of the client goes to the transport; a firmware with topics of its own
 * handles what the transport returns false for. */
static void mqtt_event(void *arg, esp_event_base_t base, int32_t id, void *data)
{
    (void)arg, (void)base, (void)id;
    (void)iof_esp_idf_mqtt_event(data);
}

/* The application's MQTT client, and the transport on it. */
static esp_err_t mqtt_start(void)
{
    static const esp_mqtt_client_config_t mqtt = {
        .broker.address.uri = CONFIG_SAMPLE_BROKER_URI,
        .credentials.client_id = device_id,
        /* The broker keeps the session, so a reconnection subscribes to nothing. */
        .session.disable_clean_session = true,
#if CONFIG_MQTT_PROTOCOL_5
        .session.protocol_ver = MQTT_PROTOCOL_V_5,
#endif
        .network.reconnect_timeout_ms = RECONNECT_MS,
    };
    esp_mqtt_client_handle_t client = esp_mqtt_client_init(&mqtt);

    if (client == NULL)
        return ESP_FAIL;
    const struct iof_esp_idf_mqtt_config transport = {
        .client = client,
        .root = CONFIG_SAMPLE_TOPIC_ROOT,
        .device_id = device_id,
    };
    if (iof_esp_idf_mqtt_start(&transport, AGENT_PRIORITY) != 0)
        return ESP_FAIL;
    esp_err_t rc = esp_mqtt_client_register_event(client, ESP_EVENT_ANY_ID, mqtt_event, NULL);
    if (rc == ESP_OK)
        rc = esp_mqtt_client_start(client);
    return rc;
}

/* Starts the agent and its transport. On failure every flag stays off. */
static void agent_start(void)
{
    /* NVS holds the agent's records and the application's data, so a failure is not
     * answered by erasing it. */
    if (nvs_flash_init() != ESP_OK || iof_esp_idf_chip(&chip) != 0 ||
        iof_esp_idf_platform(&chip, &platform) != 0 || iof_init(&config) != 0) {
        printf("the agent did not start: every flag reads off\n");
        return;
    }
    if (esp_netif_init() != ESP_OK || esp_event_loop_create_default() != ESP_OK ||
        network_start() != ESP_OK || mqtt_start() != ESP_OK)
        printf("the link did not start\n");
}

void app_main(void)
{
    uint8_t mac[6] = {0};
    TickType_t checked_in = 0;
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
        if (xTaskGetTickCount() - checked_in >= pdMS_TO_TICKS(CHECK_IN_PERIOD_MS)) {
            checked_in = xTaskGetTickCount();
            (void)iof_esp_idf_mqtt_check_in();
        }
        vTaskDelay(pdMS_TO_TICKS(LOOP_MS));
    }
}
