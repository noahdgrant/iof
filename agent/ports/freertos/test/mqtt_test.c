/* The FreeRTOS MQTT transport (iof/freertos_mqtt.h), on FreeRTOS's POSIX port, with a fake
 * MQTT client and the real agent core (IOF-325). The fake records what the transport
 * publishes; the test plays the broker and the connector. iof_core_contact is wrapped by
 * the linker to count server contacts. The tests run in order in one task: the transport is
 * started once and runs until the process exits. With the argument "taken", the FreeRTOS
 * task is started first, by another link. */
#include <stdlib.h>
#include <string.h>

#include "FreeRTOS.h"
#include "semphr.h"
#include "task.h"

#include "check.h"
#include "flag_set_support.h"
#include "iof/freertos.h"
#include "iof/freertos_mqtt.h"
#include "iof/test_platform.h"

static SemaphoreHandle_t changed;
static TaskHandle_t changed_on, test_handle;
static unsigned contacts;

void __real_iof_core_contact(void);
void __wrap_iof_core_contact(void);

void __wrap_iof_core_contact(void)
{
    contacts++;
    __real_iof_core_contact();
}

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag, (void)reason;
    changed_on = xTaskGetCurrentTaskHandle();
    (void)xSemaphoreGive(changed);
}

void iof_app_restart_pending(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag, (void)reason;
}

void iof_app_report_ready(void) {}

/* The fake client. */
static struct {
    unsigned published;
    char topic[128];
    uint8_t payload[512];
    size_t len;
    int result; /* what publish returns */
} client;

static int fake_publish(void *ctx, const char *topic, const uint8_t *payload, size_t len)
{
    CHECK(ctx == &client);
    if (client.result != 0)
        return client.result;
    client.published++;
    snprintf(client.topic, sizeof client.topic, "%s", topic);
    if (len > 0)
        memcpy(client.payload, payload, len);
    client.len = len;
    return 0;
}

static uint8_t report_buf[512];
static char topic_buf[IOF_MQTT_LINK_TOPICS_SIZE(9, 1)];
static const struct iof_freertos_mqtt_config config = {
    .publish = fake_publish,
    .ctx = &client,
    .root = "fleet/iof",
    .device_id = "d",
    .report_buf = report_buf,
    .report_cap = sizeof report_buf,
    .topic_buf = topic_buf,
    .topic_cap = sizeof topic_buf,
};

static int receive(const char *topic, const uint8_t *payload, size_t len)
{
    return iof_freertos_mqtt_receive(topic, strlen(topic), payload, len);
}

/* Set 10 for device "d", listing new-filter. */
static size_t flag_set_10(uint8_t *message)
{
    static const uint8_t payload[] = {0xa5, 0x00, 0x82, 0x01, 0x00, 0x01, 0x61, 0x64,
                                      0x02, 0x0a, 0x03, 0x81, 0xa1, 0x00, 0x6a, 'n',
                                      'e',  'w',  '-',  'f',  'i',  'l',  't',  'e',
                                      'r',  0x04, 0x80};
    return cose_wrap(message, esp256_kid_1, sizeof esp256_kid_1, payload, sizeof payload);
}

static void calls_before_the_start_do_nothing(void)
{
    uint8_t message[128];
    size_t n = flag_set_10(message);

    CHECK(iof_freertos_mqtt_flag_set_topic() == NULL);
    CHECK(iof_freertos_mqtt_refusal_topic() == NULL);
    CHECK(receive("fleet/iof/d/flag-set", message, n) == IOF_MQTT_LINK_ERR_TOPIC);
    CHECK(iof_freertos_mqtt_report_send() == IOF_MQTT_LINK_ERR_CONFIG);
    CHECK(iof_freertos_mqtt_check_in() == IOF_MQTT_LINK_ERR_CONFIG);
    iof_freertos_mqtt_published();
    iof_freertos_mqtt_gave_up();
    CHECK(contacts == 0);
    CHECK(client.published == 0);
}

/* Each setting the firmware gives, left out, refuses the start (IOF-323). */
static void a_config_with_a_setting_left_unset_is_refused(void)
{
    struct iof_freertos_mqtt_config wrong;

    CHECK(iof_freertos_mqtt_start(NULL, 1) == IOF_ERR_CONFIG);
    wrong = config, wrong.publish = NULL;
    CHECK(iof_freertos_mqtt_start(&wrong, 1) == IOF_ERR_CONFIG);
    wrong = config, wrong.root = NULL;
    CHECK(iof_freertos_mqtt_start(&wrong, 1) == IOF_ERR_CONFIG);
    wrong = config, wrong.device_id = NULL;
    CHECK(iof_freertos_mqtt_start(&wrong, 1) == IOF_ERR_CONFIG);
    wrong = config, wrong.report_buf = NULL;
    CHECK(iof_freertos_mqtt_start(&wrong, 1) == IOF_ERR_CONFIG);
    wrong = config, wrong.report_cap = 0;
    CHECK(iof_freertos_mqtt_start(&wrong, 1) == IOF_ERR_CONFIG);
    wrong = config, wrong.topic_buf = NULL;
    CHECK(iof_freertos_mqtt_start(&wrong, 1) == IOF_ERR_CONFIG);
    wrong = config, wrong.topic_cap = IOF_MQTT_LINK_TOPICS_SIZE(9, 1) - 1;
    CHECK(iof_freertos_mqtt_start(&wrong, 1) == IOF_ERR_CONFIG);
    CHECK(iof_freertos_mqtt_flag_set_topic() == NULL);
}

static void a_second_start_is_refused_and_changes_nothing(void)
{
    struct iof_freertos_mqtt_config other = config;

    other.root = "other/iof";
    CHECK(iof_freertos_mqtt_start(&other, 1) == IOF_ERR_CONFIG);
    CHECK(strcmp(iof_freertos_mqtt_flag_set_topic(), "fleet/iof/d/flag-set") == 0);
    CHECK(strcmp(iof_freertos_mqtt_refusal_topic(), "fleet/iof/d/refusal") == 0);
}

/* The port's own report send would deliver an unacknowledged report: here it sends
 * nothing, and the report stays pending. */
static void the_ports_report_send_delivers_nothing(void)
{
    CHECK(iof_freertos_report_send() == IOF_ERR_SEND);
    CHECK(client.published == 0);
}

static void a_report_stays_in_flight_until_its_puback(void)
{
    CHECK(iof_freertos_mqtt_report_send() == 0);
    CHECK(client.published == 1);
    CHECK(strcmp(client.topic, "fleet/iof/d/check-in") == 0);
    CHECK(client.len > 0);
    CHECK(iof_freertos_mqtt_report_send() == IOF_ERR_BUSY);
    CHECK(contacts == 0);
    iof_freertos_mqtt_published();
    CHECK(contacts == 1);
    CHECK(iof_freertos_mqtt_report_send() == IOF_ERR_NO_REPORT);
    CHECK(client.published == 1);
}

/* The FreeRTOS task checks each set (iof_freertos_deliver), so the callbacks run there. */
static void a_flag_set_is_checked_on_the_freertos_task(void)
{
    uint8_t message[128];
    size_t n = flag_set_10(message);

    CHECK(receive("fleet/iof/other/flag-set", message, n) == IOF_MQTT_LINK_ERR_TOPIC);
    CHECK(receive("fleet/iof/d/flag-set", message, n) == 0);
    CHECK(contacts == 2);
    CHECK(xSemaphoreTake(changed, 10 * configTICK_RATE_HZ) == pdTRUE);
    CHECK(changed_on != test_handle);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
}

static void a_flag_set_too_large_is_dropped(void)
{
    static const uint8_t large[IOF_RECEIVE_BUFFER_SIZE + 1];

    CHECK(receive("fleet/iof/d/flag-set", large, sizeof large) == IOF_ERR_TOO_SMALL);
}

static void a_report_given_up_on_goes_again(void)
{
    CHECK(iof_freertos_mqtt_report_send() == 0);
    size_t len = client.len;
    uint8_t first[sizeof client.payload];
    memcpy(first, client.payload, len);

    iof_freertos_mqtt_gave_up();
    CHECK(iof_freertos_mqtt_report_send() == 0);
    CHECK(client.len == len && memcmp(client.payload, first, len) == 0);
    /* So does one IoF refused. */
    CHECK(receive("fleet/iof/d/refusal", NULL, 0) == 0);
    CHECK(iof_freertos_mqtt_report_send() == 0);
    CHECK(client.len == len);
    iof_freertos_mqtt_published();
    CHECK(iof_freertos_mqtt_report_send() == IOF_ERR_NO_REPORT);
}

static void a_check_in_with_nothing_to_report_is_empty(void)
{
    unsigned before = client.published;

    CHECK(iof_freertos_mqtt_check_in() == 0);
    CHECK(client.published == before + 1);
    CHECK(strcmp(client.topic, "fleet/iof/d/check-in") == 0);
    CHECK(client.len == 0);
    client.result = -1;
    CHECK(iof_freertos_mqtt_check_in() == IOF_MQTT_LINK_ERR_SEND);
    client.result = 0;
}

static int accept_signature(void *ctx, const uint8_t *key, const struct iof_part *parts,
                            size_t count, const uint8_t *signature)
{
    (void)ctx, (void)key, (void)parts, (void)count, (void)signature;
    return 0;
}

static void watchdog_reset(void *ctx) { (void)ctx; }

static int send_nothing(void *ctx, const uint8_t *report, size_t len)
{
    (void)ctx, (void)report, (void)len;
    return -1;
}

static void test_task(void *arg)
{
    static struct iof_platform platform;
    static struct iof_chip chip;
    static const uint8_t point[65] = {0x04};
    static const struct iof_key key = {1, point};
    struct iof_config agent = {&platform, "d", "1.0.0", "r1", &key, 1};
    struct iof_test_platform *port = iof_test_platform_new(256, IOF_RETAINED_BYTES(IOF_FLAG_COUNT));

    CHECK(port != NULL);
    const struct iof_platform *p = iof_test_platform_interface(port);
    chip = (struct iof_chip){
        .ctx = p->ctx,
        .store_read = p->store_read,
        .store_write = p->store_write,
        .store_delete = p->store_delete,
        .store_record_max = p->store_record_max,
        .verify_p256 = accept_signature,
        .retained = p->retained,
        .retained_len = p->retained_len,
        .reset_was_crash = p->reset_was_crash,
        .reset_handled = p->reset_handled,
        .watchdog_reset = watchdog_reset,
        .in_interrupt = p->in_interrupt,
    };
    changed = xSemaphoreCreateBinary();
    test_handle = xTaskGetCurrentTaskHandle();
    CHECK(iof_freertos_platform(&chip, &platform) == 0);
    CHECK(iof_init(&agent) == 0);

    if (arg != NULL) {
        static const struct iof_freertos_link other = {NULL, send_nothing};

        CHECK(iof_freertos_task_start(1, &other) == 0);
        CHECK(iof_freertos_mqtt_start(&config, 1) == IOF_ERR_CONFIG);
        calls_before_the_start_do_nothing();
    } else {
        calls_before_the_start_do_nothing();
        a_config_with_a_setting_left_unset_is_refused();
        CHECK(iof_freertos_mqtt_start(&config, 1) == 0);
        a_second_start_is_refused_and_changes_nothing();
        the_ports_report_send_delivers_nothing();
        a_report_stays_in_flight_until_its_puback();
        a_flag_set_is_checked_on_the_freertos_task();
        a_flag_set_too_large_is_dropped();
        a_report_given_up_on_goes_again();
        a_check_in_with_nothing_to_report_is_empty();
    }

    printf(failures == 0 ? "freertos_mqtt_test: ok\n" : "freertos_mqtt_test: failed\n");
    exit(failures != 0);
}

int main(int argc, char **argv)
{
    /* Above the transport, so a set is checked only while the test waits for it. */
    (void)xTaskCreate(test_task, "test", 8192, argc > 1 ? argv[1] : NULL, 3, NULL);
    vTaskStartScheduler();
    return 2; /* the scheduler returns only without memory for its idle task */
}
