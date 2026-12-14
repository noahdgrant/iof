/* The serial example's transport on FreeRTOS (iof/freertos_serial.h), on FreeRTOS's
 * POSIX port (IOF-60, IOF-146). The test is the other end of the link: it reads the
 * frames the link writes and hands back the connector's, as the serial port's interrupt
 * or a task that reads the port would. iof_core_contact is wrapped by the linker to count server contacts. The tests run
 * in order in one task: the transport is started once and runs until the process exits. */
#include <stdlib.h>
#include <string.h>

#include "FreeRTOS.h"
#include "queue.h"
#include "semphr.h"
#include "task.h"

#include "check.h"
#include "flag_set_support.h"
#include "iof/test_platform.h"
#include "iof/serial_frame.h"
#include "iof/freertos.h"
#include "iof/freertos_serial.h"

/* The frame types of connectors/serial/README.md. */
#define HELLO 0x01
#define CHECKIN 0x02
#define REPORT 0x03
#define ACK 0x81
#define SET 0x82
#define REFUSED 0x83

static SemaphoreHandle_t changed;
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
    (void)xSemaphoreGive(changed);
}

void iof_app_restart_pending(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag, (void)reason;
}

void iof_app_report_ready(void) {}

struct frame {
    uint8_t type, number;
    uint16_t len;
    uint8_t payload[IOF_FREERTOS_REPORT_SIZE];
};

/* The frames the link wrote, decoded. */
static QueueHandle_t written;

static void write_port(void *ctx, const uint8_t *bytes, size_t len)
{
    static uint8_t buf[IOF_FRAME_OVERHEAD + IOF_FREERTOS_REPORT_SIZE];
    static struct iof_frame_decoder decoder;
    static struct frame frame;
    static bool ready;

    CHECK(ctx == &written);
    if (!ready) {
        iof_frame_decoder_init(&decoder, buf, sizeof buf);
        ready = true;
    }
    for (size_t i = 0; i < len; i++) {
        int result = iof_frame_push(&decoder, bytes[i]);

        CHECK(result != IOF_FRAME_BAD);
        if (result == IOF_FRAME_READY) {
            frame.type = decoder.type;
            frame.number = decoder.number;
            frame.len = decoder.len;
            memcpy(frame.payload, decoder.payload, decoder.len);
            (void)xQueueSend(written, &frame, 0);
        }
    }
}

/* Waits for the link's next frame; the timeout only ends a test that would hang. */
static struct frame next_frame(void)
{
    struct frame frame = {0};

    CHECK(xQueueReceive(written, &frame, 10 * configTICK_RATE_HZ) == pdTRUE);
    return frame;
}

/* The next frame that is not a check-in, which come whenever the period passes: each is
 * answered, so the link goes on. */
static struct frame next_frame_but_checkins(void);

static void receive_bytes(const uint8_t *bytes, size_t len)
{
    BaseType_t woken = pdFALSE;

    for (size_t i = 0; i < len; i++) {
        taskENTER_CRITICAL();
        iof_serial_received_from_isr(bytes[i], &woken);
        taskEXIT_CRITICAL();
    }
    if (woken)
        taskYIELD();
}

static void receive(uint8_t type, uint8_t number, const uint8_t *payload, size_t len)
{
    static uint8_t encoded[IOF_FRAME_ENCODED_MAX(IOF_RECEIVE_BUFFER_SIZE + 1)];
    size_t n = iof_frame_encode(type, number, payload, len, encoded, sizeof encoded);

    CHECK(n > 0);
    receive_bytes(encoded, n);
}

static struct frame next_frame_but_checkins(void)
{
    struct frame frame = next_frame();

    while (frame.type == CHECKIN) {
        receive(ACK, frame.number, NULL, 0);
        frame = next_frame();
    }
    return frame;
}

static struct iof_serial_config config = {
    .device_id = "d",
    .checkin_period_s = 1,
    .ack_timeout_ms = 1000,
    .write = write_port,
    .ctx = &written,
};

/* A config the link cannot run on is refused, and bytes before the start are ignored. */
static void test_a_wrong_config_is_refused(void)
{
    static char too_long[IOF_FREERTOS_REPORT_SIZE + 2];
    struct iof_serial_config wrong;
    BaseType_t woken = pdFALSE;

    iof_serial_received_from_isr(0x7e, &woken);
    iof_serial_received((const uint8_t *)"~", 1);
    iof_serial_report_send();
    CHECK(woken == pdFALSE);

    CHECK(iof_serial_start(NULL, 2, 1) == IOF_ERR_CONFIG);
    wrong = config, wrong.write = NULL;
    CHECK(iof_serial_start(&wrong, 2, 1) == IOF_ERR_CONFIG);
    wrong = config, wrong.device_id = NULL;
    CHECK(iof_serial_start(&wrong, 2, 1) == IOF_ERR_CONFIG);
    wrong = config, wrong.device_id = "";
    CHECK(iof_serial_start(&wrong, 2, 1) == IOF_ERR_CONFIG);
    memset(too_long, 'x', sizeof too_long - 1);
    wrong = config, wrong.device_id = too_long;
    CHECK(iof_serial_start(&wrong, 2, 1) == IOF_ERR_CONFIG);
    wrong = config, wrong.checkin_period_s = 0;
    CHECK(iof_serial_start(&wrong, 2, 1) == IOF_ERR_CONFIG);
    wrong = config, wrong.ack_timeout_ms = 0;
    CHECK(iof_serial_start(&wrong, 2, 1) == IOF_ERR_CONFIG);
}

/* The link names the device first, says so again until it is acknowledged, and only the
 * ACK of the frame it sent is server contact. */
static void test_hello_is_sent_until_it_is_acknowledged(void)
{
    struct frame first = next_frame();

    CHECK(first.type == HELLO && first.len == 1 && first.payload[0] == 'd');
    receive(ACK, (uint8_t)(first.number + 1), NULL, 0); /* not this frame's */
    struct frame second = next_frame();
    CHECK(second.type == HELLO && second.number == (uint8_t)(first.number + 1));
    CHECK(contacts == 0);
    receive(ACK, second.number, NULL, 0);

    struct frame checkin = next_frame();
    CHECK(checkin.type == CHECKIN && checkin.len == 0);
    CHECK(contacts == 1);
    receive(ACK, checkin.number, NULL, 0);
    CHECK(next_frame().type == CHECKIN);
    CHECK(contacts == 2);
}

/* Set 10 for device "d", listing new-filter. */
static const uint8_t set_payload[] = {0xa5, 0x00, 0x82, 0x01, 0x00, 0x01, 0x61, 0x64,
                                      0x02, 0x0a, 0x03, 0x81, 0xa1, 0x00, 0x6a, 'n',
                                      'e',  'w',  '-',  'f',  'i',  'l',  't',  'e',
                                      'r',  0x04, 0x80};

/* A SET frame reaches the core, also one that comes while the link waits for an ACK;
 * a damaged one, one too long and frames of other types change nothing. */
static void test_a_set_frame_reaches_the_core(void)
{
    static uint8_t message[128], damaged[300], junk[IOF_RECEIVE_BUFFER_SIZE + 1];
    size_t len = cose_wrap(message, esp256_kid_1, sizeof esp256_kid_1, set_payload,
                           sizeof set_payload);
    size_t n = iof_frame_encode(SET, 0, message, len, damaged, sizeof damaged);
    struct frame checkin = next_frame();

    damaged[n - 1] ^= 1;
    receive_bytes(damaged, n);
    receive(SET, 0, junk, sizeof junk);
    receive(REFUSED, 0, NULL, 0);
    receive(0x7f, 0, NULL, 0);
    receive(ACK, checkin.number, NULL, 0);
    /* Bytes are read in order, so the next check-in says the link has read all of those
     * above; the agent task, below the link, has run while the test waited for it. */
    checkin = next_frame();
    CHECK(checkin.type == CHECKIN);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(xSemaphoreTake(changed, 0) == pdFALSE);

    receive(SET, 0, message, len); /* before the check-in's ACK */
    CHECK(xSemaphoreTake(changed, 10 * configTICK_RATE_HZ) == pdTRUE);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    receive(ACK, checkin.number, NULL, 0);
}

/* A driver that reads the port in a task hands the bytes in with iof_serial_received,
 * which waits for room: none is lost, also when they are more than the queue holds. */
static void test_bytes_from_a_task_are_not_lost(void)
{
    /* Set 11 for device "d", listing no flag. */
    static const uint8_t empty[] = {0xa5, 0x00, 0x82, 0x01, 0x00, 0x01, 0x61, 0x64,
                                    0x02, 0x0b, 0x03, 0x80, 0x04, 0x80};
    static uint8_t message[128], bytes[2 * IOF_SERIAL_RX_QUEUE_BYTES + 300];
    size_t len = cose_wrap(message, esp256_kid_1, sizeof esp256_kid_1, empty, sizeof empty);
    /* Line noise ahead of the frame, more than the queue holds. */
    size_t noise = 2 * IOF_SERIAL_RX_QUEUE_BYTES;
    size_t n = iof_frame_encode(SET, 0, message, len, bytes + noise, sizeof bytes - noise);
    struct frame checkin = next_frame();

    CHECK(checkin.type == CHECKIN && n > 0);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    iof_serial_received(bytes, noise + n);
    CHECK(xSemaphoreTake(changed, 10 * configTICK_RATE_HZ) == pdTRUE);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    receive(ACK, checkin.number, NULL, 0);
}

/* A report goes when the firmware asks, stays pending when no ACK comes, which also makes
 * the link say HELLO again, and is delivered by its ACK (IOF-101, IOF-19). */
static void test_a_report_stays_pending_until_it_is_acknowledged(void)
{
    iof_serial_report_send();
    struct frame report = next_frame_but_checkins();
    CHECK(report.type == REPORT && report.len > 0);

    struct frame hello = next_frame(); /* the ACK did not come */
    CHECK(hello.type == HELLO);
    receive(ACK, hello.number, NULL, 0);

    iof_serial_report_send();
    struct frame again = next_frame_but_checkins();
    CHECK(again.type == REPORT && again.len == report.len);
    CHECK(memcmp(again.payload, report.payload, report.len) == 0);
    unsigned before = contacts;
    receive(ACK, again.number, NULL, 0);

    struct frame checkin = next_frame();
    CHECK(checkin.type == CHECKIN);
    CHECK(contacts == before + 1);
    receive(ACK, checkin.number, NULL, 0);
    iof_serial_report_send(); /* nothing is pending */
    CHECK(next_frame().type == CHECKIN);
}

static int accept_signature(void *ctx, const uint8_t *key, const struct iof_part *parts,
                            size_t count, const uint8_t *signature)
{
    (void)ctx, (void)key, (void)parts, (void)count, (void)signature;
    return 0;
}

static void watchdog_reset(void *ctx) { (void)ctx; }

static void test_task(void *arg)
{
    (void)arg;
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
    written = xQueueCreate(16, sizeof(struct frame));
    CHECK(iof_freertos_platform(&chip, &platform) == 0);
    CHECK(iof_init(&agent) == 0);

    test_a_wrong_config_is_refused();
    CHECK(iof_serial_start(&config, 2, 1) == 0);
    CHECK(iof_serial_start(&config, 2, 1) == IOF_ERR_CONFIG);
    test_hello_is_sent_until_it_is_acknowledged();
    test_a_set_frame_reaches_the_core();
    test_bytes_from_a_task_are_not_lost();
    test_a_report_stays_pending_until_it_is_acknowledged();

    printf(failures == 0 ? "freertos_link_test: ok\n" : "freertos_link_test: failed\n");
    exit(failures != 0);
}

int main(void)
{
    /* Above the link, so a frame is read only while the test waits for it. */
    (void)xTaskCreate(test_task, "test", 8192, NULL, 3, NULL);
    vTaskStartScheduler();
    return 2; /* the scheduler returns only without memory for its idle task */
}
