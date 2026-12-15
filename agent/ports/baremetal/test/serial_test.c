/* The serial example's main loop transport (iof/baremetal_serial.h) with the
 * real core and bare metal layer, on Linux (IOF-146, IOF-148). The test is the other end
 * of the link: it reads the frames the transport writes and hands it the connector's,
 * byte by byte. The chip is the test platform's in-memory store, with a signature check that
 * accepts every signature. */
#include <stdbool.h>
#include <string.h>

#include "check.h"
#include "flag_set_support.h"
#include "iof/baremetal.h"
#include "iof/test_platform.h"
#include "iof/serial_frame.h"
#include "iof/baremetal_serial.h"

/* The frame types of connectors/serial/README.md. */
enum { HELLO = 0x01, CHECKIN = 0x02, REPORT = 0x03, ACK = 0x81, SET = 0x82, REFUSED = 0x83 };

#define PERIOD_S 10u
#define TIMEOUT_MS 500u

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag, (void)reason;
}

void iof_app_restart_pending(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag, (void)reason;
}

void iof_app_report_ready(void)
{
}

static int accept_signature(void *ctx, const uint8_t *key, const struct iof_part *parts,
                            size_t count, const uint8_t *signature)
{
    (void)ctx, (void)key, (void)parts, (void)count, (void)signature;
    return 0;
}

static void watchdog_reset(void *ctx)
{
    (void)ctx;
}

/* ---- The other end of the link --------------------------------------------------- */

static uint8_t wire[4096];
static size_t wire_len;

static void write_wire(const uint8_t *bytes, size_t len)
{
    CHECK(wire_len + len <= sizeof wire);
    if (wire_len + len > sizeof wire)
        return;
    memcpy(wire + wire_len, bytes, len);
    wire_len += len;
}

struct frame {
    int count; /* the frames written since the last look */
    uint8_t type, number;
    size_t len;
    uint8_t payload[600];
};

/* The frames the transport wrote since the last call: how many, and the last of them. */
static struct frame sent(void)
{
    static uint8_t buf[IOF_FRAME_OVERHEAD + 600];
    struct iof_frame_decoder d;
    struct frame f = {0};

    iof_frame_decoder_init(&d, buf, sizeof buf);
    for (size_t i = 0; i < wire_len; i++) {
        int result = iof_frame_push(&d, wire[i]);
        CHECK(result != IOF_FRAME_BAD);
        if (result == IOF_FRAME_READY) {
            f.count++;
            f.type = d.type;
            f.number = d.number;
            f.len = d.len;
            memcpy(f.payload, d.payload, d.len);
        }
    }
    wire_len = 0;
    return f;
}

static void receive(uint8_t type, uint8_t number, const uint8_t *payload, size_t len)
{
    static uint8_t encoded[IOF_FRAME_ENCODED_MAX(600)];
    size_t n = iof_frame_encode(type, number, payload, len, encoded, sizeof encoded);

    CHECK(n > 0);
    for (size_t i = 0; i < n; i++)
        iof_serial_receive(encoded[i]);
}

/* ---- The device ------------------------------------------------------------------ */

static struct iof_test_platform *test_platform;
static struct iof_chip chip;
static struct iof_platform platform;
static const uint8_t point[65] = {0x04};
static const struct iof_key key = {1, point};
static const struct iof_config config = {&platform, "d", "1.0.0", "r1", &key, 1};
static const struct iof_serial_config link_config = {"d", write_wire, PERIOD_S, TIMEOUT_MS};

static uint32_t now;

/* One pass of the firmware's main loop, `ms` after the last. */
static void pass(uint32_t ms)
{
    now += ms;
    iof_serial_poll(now);
    iof_baremetal_poll(now);
}

/* A new device: an empty store, a started agent and a started transport. */
static void start(void)
{
    const struct iof_platform *p;

    iof_test_platform_free(test_platform);
    test_platform = iof_test_platform_new(256, IOF_RETAINED_BYTES(IOF_FLAG_COUNT));
    p = iof_test_platform_interface(test_platform);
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
    };
    CHECK(iof_baremetal_platform(&chip, &platform) == 0);
    CHECK(iof_init(&config) == 0);
    CHECK(iof_serial_start(&link_config) == 0);
    wire_len = 0;
    now = 0;
}

/* Past HELLO and its ACK. */
static void start_linked(void)
{
    struct frame f;

    start();
    pass(0);
    f = sent();
    receive(ACK, f.number, NULL, 0);
    pass(1);
    CHECK(sent().count == 0);
}

/* Set `number` for device "d", listing new-filter. Returns its length. */
static size_t make_set(uint8_t *message, uint8_t number)
{
    uint8_t payload[] = {0xa5, 0x00, 0x82, 0x01, 0x00, 0x01, 0x61, 0x64,
                         0x02, number, 0x03, 0x81, 0xa1, 0x00, 0x6a, 'n',
                         'e',  'w',  '-',  'f',  'i',  'l',  't',  'e',
                         'r',  0x04, 0x80};
    return cose_wrap(message, esp256_kid_1, sizeof esp256_kid_1, payload, sizeof payload);
}

/* The transport says who it is first, and again until it is heard. */
static void test_hello_names_the_device_until_it_is_acked(void)
{
    struct frame first, again;

    start();
    pass(0);
    first = sent();
    CHECK(first.count == 1 && first.type == HELLO);
    CHECK(first.len == 1 && first.payload[0] == 'd');
    pass(TIMEOUT_MS - 1);
    CHECK(sent().count == 0);
    /* An ACK of another frame is not this one's. */
    receive(ACK, (uint8_t)(first.number + 1), NULL, 0);
    pass(1);
    again = sent();
    CHECK(again.count == 1 && again.type == HELLO);
    CHECK(again.number != first.number);
    /* A late ACK of the first is ignored too. */
    receive(ACK, first.number, NULL, 0);
    pass(TIMEOUT_MS);
    CHECK(sent().type == HELLO);
}

static void test_a_check_in_goes_each_period(void)
{
    struct frame f;

    start_linked(); /* HELLO went at 0 */
    pass(PERIOD_S * 1000 - 2);
    CHECK(sent().count == 0);
    pass(1);
    f = sent();
    CHECK(f.count == 1 && f.type == CHECKIN && f.len == 0);
    receive(ACK, f.number, NULL, 0);
    pass(PERIOD_S * 1000);
    CHECK(sent().type == CHECKIN);
}

/* A check-in with no ACK means the connector may have restarted: HELLO again. */
static void test_a_check_in_with_no_ack_says_hello_again(void)
{
    start_linked();
    pass(PERIOD_S * 1000);
    CHECK(sent().type == CHECKIN);
    pass(TIMEOUT_MS);
    CHECK(sent().type == HELLO);
}

/* The report goes on the next pass, and is delivered only by its ACK (IOF-101). */
static void test_a_report_is_delivered_by_its_ack(void)
{
    struct frame f;

    start_linked();
    CHECK(iof_serial_report_send() == 0); /* the full report of a first start */
    CHECK(iof_serial_report_send() == IOF_SERIAL_ERR_BUSY);
    CHECK(sent().count == 0);
    pass(1);
    f = sent();
    CHECK(f.count == 1 && f.type == REPORT && f.len > 0);
    CHECK(iof_serial_report_send() == IOF_SERIAL_ERR_BUSY);
    receive(ACK, f.number, NULL, 0);
    pass(1);
    CHECK(sent().count == 0);
    CHECK(iof_serial_report_send() == IOF_ERR_NO_REPORT);
}

static void test_a_report_with_no_ack_stays_pending(void)
{
    struct frame f;

    start_linked();
    CHECK(iof_serial_report_send() == 0);
    pass(1);
    CHECK(sent().type == REPORT);
    pass(TIMEOUT_MS);
    f = sent();
    CHECK(f.type == HELLO);
    receive(ACK, f.number, NULL, 0);
    pass(1);
    CHECK(sent().count == 0); /* the firmware's policy sends it again, not the link */
    CHECK(iof_serial_report_send() == 0);
    pass(1);
    CHECK(sent().type == REPORT);
}

/* A report taken before the link is up waits for HELLO's ACK. */
static void test_a_report_waits_for_hello(void)
{
    struct frame f;

    start();
    CHECK(iof_serial_report_send() == 0);
    pass(0);
    f = sent();
    CHECK(f.count == 1 && f.type == HELLO);
    receive(ACK, f.number, NULL, 0);
    pass(1);
    CHECK(sent().type == REPORT);
}

/* The new behaviour reaches the device: the set is applied in the pass that reads it. */
static void test_a_set_turns_the_flag_on(void)
{
    uint8_t message[128];
    size_t len = make_set(message, 1);

    start_linked();
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    receive(SET, 0, message, len);
    pass(1);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
}

/* Passes of the main loop for `seconds`, a second apart, with the connector ACKing every
 * frame or none. */
static void run_for(uint32_t seconds, bool acking)
{
    for (uint32_t i = 0; i < seconds; i++) {
        struct frame f;

        pass(1000);
        f = sent();
        if (acking && f.count > 0)
            receive(ACK, f.number, NULL, 0);
    }
}

/* An ACK is server contact: a read flag on trial stays on far past the test build's 60 s
 * limit while the connector answers, and reverts once it stops (IOF-32). */
static void test_acks_are_server_contact(void)
{
    uint8_t message[128];
    size_t len = make_set(message, 1);

    start_linked();
    receive(SET, 0, message, len);
    pass(1);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    run_for(180, true);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    run_for(120, false);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
}

static void test_frames_that_are_not_the_connectors_are_ignored(void)
{
    uint8_t message[128];
    uint8_t encoded[IOF_FRAME_ENCODED_MAX(128)];
    size_t len = make_set(message, 1);
    size_t n = iof_frame_encode(SET, 0, message, len, encoded, sizeof encoded);

    start_linked();
    receive(REFUSED, 0, NULL, 0);
    receive(CHECKIN, 0, NULL, 0);
    encoded[n - 1] ^= 1; /* a damaged CRC */
    for (size_t i = 0; i < n; i++)
        iof_serial_receive(encoded[i]);
    pass(1);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(sent().count == 0);
}

/* A main loop busy elsewhere loses nothing of the largest set's frame and an ACK, even
 * when every byte of the set is escaped; more than that is dropped and the link finds its
 * place again. */
static void test_bytes_wait_for_a_busy_main_loop(void)
{
    static uint8_t largest[IOF_RECEIVE_BUFFER_SIZE];
    static uint8_t message[128];
    struct frame f;
    size_t len = make_set(message, 1);

    start();
    pass(0);
    f = sent();
    memset(largest, IOF_FRAME_ESCAPE, sizeof largest);
    receive(SET, IOF_FRAME_ESCAPE, largest, sizeof largest);
    receive(ACK, f.number, NULL, 0);
    pass(1); /* the junk set is refused; the ACK after it was kept */
    pass(PERIOD_S * 1000);
    CHECK(sent().type == CHECKIN);

    for (int i = 0; i < 3; i++)
        receive(SET, 0, largest, sizeof largest);
    pass(1);
    receive(SET, 0, message, len);
    pass(1);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
}

static void test_a_config_with_a_missing_field_is_refused(void)
{
    static char long_id[IOF_SERIAL_REPORT_SIZE + 2];
    struct iof_serial_config bad[6];

    memset(long_id, 'a', sizeof long_id - 1);
    for (size_t i = 0; i < 6; i++)
        bad[i] = link_config;
    bad[0].device_id = NULL;
    bad[1].device_id = "";
    bad[2].device_id = long_id;
    bad[3].write = NULL;
    bad[4].checkin_period_s = 0;
    bad[5].ack_timeout_ms = 0;

    start_linked();
    CHECK(iof_serial_start(NULL) == IOF_ERR_CONFIG);
    for (size_t i = 0; i < 6; i++)
        CHECK(iof_serial_start(&bad[i]) == IOF_ERR_CONFIG);
    bad[0] = link_config;
    bad[0].checkin_period_s = 4294968u;
    CHECK(iof_serial_start(&bad[0]) == IOF_ERR_CONFIG);
    /* A refused start leaves the transport stopped. */
    iof_serial_receive(IOF_FRAME_DELIMITER);
    pass(PERIOD_S * 1000);
    CHECK(sent().count == 0);
    CHECK(iof_serial_report_send() == IOF_ERR_CONFIG);
}

static void test_a_failed_take_leaves_the_transport_free(void)
{
    start_linked();
    CHECK(iof_serial_report_send() == 0);
    pass(1);
    receive(ACK, sent().number, NULL, 0);
    pass(1);
    CHECK(iof_serial_report_send() == IOF_ERR_NO_REPORT);
    CHECK(iof_serial_report_send() == IOF_ERR_NO_REPORT);
}

int main(void)
{
    test_hello_names_the_device_until_it_is_acked();
    test_a_check_in_goes_each_period();
    test_a_check_in_with_no_ack_says_hello_again();
    test_a_report_is_delivered_by_its_ack();
    test_a_report_with_no_ack_stays_pending();
    test_a_report_waits_for_hello();
    test_a_set_turns_the_flag_on();
    test_acks_are_server_contact();
    test_frames_that_are_not_the_connectors_are_ignored();
    test_bytes_wait_for_a_busy_main_loop();
    test_a_failed_take_leaves_the_transport_free();
    test_a_config_with_a_missing_field_is_refused();
    iof_test_platform_free(test_platform);
    return failures != 0;
}
