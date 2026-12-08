/* The sample's serial link (IOF-146, IOF-151). The test is the connector: it takes the
 * frames the link writes and answers them, as connectors/serial-example/README.md says.
 * The clock is the test's, the store is the Linux test port's and every signature is
 * accepted. The link is started once and the tests run in order. */
#include <stdbool.h>
#include <string.h>

#include "check.h"
#include "flag_set_support.h"
#include "iof/core.h"
#include "iof/iof.h"
#include "iof/linux_port.h"
#include "iof/serial_frame.h"
#include "serial_link.h"

enum { HELLO = 0x01, CHECKIN = 0x02, REPORT = 0x03, ACK = 0x81, SET = 0x82, REFUSED = 0x83 };

struct frame {
    uint8_t type, number;
    uint16_t len;
    uint8_t payload[256];
};

/* The frames the link wrote that the connector has not taken yet. */
static struct frame sent[8];
static unsigned sent_count, taken_count;
static struct iof_linux *port;
static uint32_t now_ms;
static enum iof_reason changed_reason;

static void write_port(const uint8_t *bytes, size_t len)
{
    static uint8_t buf[IOF_FRAME_OVERHEAD + 256];
    static struct iof_frame_decoder decoder;

    if (decoder.cap == 0)
        iof_frame_decoder_init(&decoder, buf, sizeof buf);
    for (size_t i = 0; i < len; i++) {
        if (iof_frame_push(&decoder, bytes[i]) != IOF_FRAME_READY)
            continue;
        struct frame *f = &sent[sent_count++ % 8];
        f->type = decoder.type;
        f->number = decoder.number;
        f->len = decoder.len;
        memcpy(f->payload, decoder.payload, decoder.len);
    }
}

/* Lets `ms` pass on both clocks and polls. */
static void pass(uint32_t ms)
{
    now_ms += ms;
    iof_linux_set_uptime_s(port, now_ms / 1000);
    serial_link_poll(now_ms);
}

/* The one frame the link wrote since the last take, or a frame of type 0 for none. */
static struct frame take(void)
{
    struct frame none = {0};

    if (sent_count == taken_count)
        return none;
    CHECK(sent_count == taken_count + 1);
    return sent[taken_count++ % 8];
}

static void give(uint8_t type, uint8_t number, const uint8_t *payload, size_t len)
{
    uint8_t out[IOF_FRAME_ENCODED_MAX(256)];
    size_t n = iof_frame_encode(type, number, payload, len, out, sizeof out);

    serial_link_receive(out, n);
}

static void ack(struct frame f) { give(ACK, f.number, NULL, 0); }

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag;
    changed_reason = reason;
}

void iof_app_restart_pending(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag, (void)reason;
}

void iof_app_report_ready(void) {}

static const struct serial_link_config config = {
    .device_id = "d",
    .write = write_port,
    .checkin_period_s = 3,
    .ack_timeout_ms = 1000,
};

#define REFUSES(field, value)                                                             \
    do {                                                                                  \
        struct serial_link_config bad = config;                                           \
        bad.field = value;                                                                \
        CHECK(serial_link_start(&bad) == IOF_ERR_CONFIG);                                 \
    } while (0)

static void test_a_bad_config_is_refused_and_nothing_runs(void)
{
    static char too_long[IOF_SERIAL_REPORT_SIZE + 2];

    memset(too_long, 'x', sizeof too_long - 1);
    CHECK(serial_link_start(NULL) == IOF_ERR_CONFIG);
    REFUSES(device_id, NULL);
    REFUSES(device_id, "");
    REFUSES(device_id, too_long);
    REFUSES(write, NULL);
    REFUSES(checkin_period_s, 0);
    REFUSES(checkin_period_s, 4294968);
    REFUSES(ack_timeout_ms, 0);
    give(ACK, 1, NULL, 0); /* before a start: ignored */
    pass(5000);
    CHECK(take().type == 0);
    CHECK(serial_link_report_send() == IOF_ERR_CONFIG);
}

static bool is_hello(struct frame f)
{
    return f.type == HELLO && f.len == 1 && f.payload[0] == 'd';
}

/* The device says who it is until an ACK of that frame's number comes. */
static void test_hello_is_sent_until_it_is_acked(void)
{
    pass(0);
    struct frame first = take();
    CHECK(is_hello(first));
    give(ACK, (uint8_t)(first.number + 1), NULL, 0); /* another frame's ACK */
    pass(999);
    CHECK(take().type == 0);
    pass(1);
    struct frame again = take();
    CHECK(is_hello(again));
    CHECK(again.number == (uint8_t)(first.number + 1));
    ack(again);
    pass(0);
    CHECK(take().type == 0);
}

/* The report of the first start goes when the program asks. Unacknowledged, it is still
 * pending after a new HELLO, and once acknowledged nothing is. */
static void test_a_report_goes_again_until_it_is_acked(void)
{
    CHECK(serial_link_report_send() == 0);
    CHECK(serial_link_report_send() == SERIAL_LINK_ERR_BUSY);
    pass(0);
    struct frame report = take();
    CHECK(report.type == REPORT && report.len > 0);
    pass(1000); /* no ACK came */
    struct frame hello = take();
    CHECK(is_hello(hello));
    ack(hello);
    CHECK(serial_link_report_send() == 0);
    pass(0);
    struct frame again = take();
    CHECK(again.type == REPORT && again.len == report.len);
    CHECK(memcmp(again.payload, report.payload, report.len) == 0);
    ack(again);
    CHECK(serial_link_report_send() == IOF_ERR_NO_REPORT);
}

static void test_a_check_in_goes_each_period(void)
{
    pass(2999);
    CHECK(take().type == 0);
    pass(1);
    struct frame checkin = take();
    CHECK(checkin.type == CHECKIN && checkin.len == 0);
    ack(checkin);
}

/* A flag set reaches the agent. A damaged frame, a REFUSED and a type the device does not
 * know change nothing. */
static void test_a_set_is_applied_and_reported(void)
{
    /* Set 10 for device "d", listing new-filter. */
    static const uint8_t payload[] = {0xa5, 0x00, 0x82, 0x01, 0x00, 0x01, 0x61, 0x64,
                                      0x02, 0x0a, 0x03, 0x81, 0xa1, 0x00, 0x6a, 'n',
                                      'e',  'w',  '-',  'f',  'i',  'l',  't',  'e',
                                      'r',  0x04, 0x80};
    uint8_t message[128];
    size_t len = cose_wrap(message, esp256_kid_1, sizeof esp256_kid_1, payload, sizeof payload);
    uint8_t damaged[IOF_FRAME_ENCODED_MAX(128)];
    size_t n = iof_frame_encode(SET, 0, message, len, damaged, sizeof damaged);

    damaged[n - 1] ^= 1;
    serial_link_receive(damaged, n);
    give(REFUSED, 0, NULL, 0);
    give(0x99, 0, NULL, 0);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));

    give(SET, 0, message, len);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(serial_link_report_send() == 0);
    pass(0);
    struct frame report = take();
    CHECK(report.type == REPORT);
    ack(report);
}

/* Each ACK is server contact: 90 seconds pass with one half way, and the flag read on
 * trial stays on under the limit of 60 seconds (IOF-32). */
static void test_an_ack_is_server_contact(void)
{
    for (int i = 0; i < 2; i++) {
        pass(45000);
        struct frame checkin = take();
        CHECK(checkin.type == CHECKIN);
        ack(checkin);
    }
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
}

/* With no ACK the poll keeps ticking the core, and the flag on trial reverts (IOF-32). */
static void test_a_dead_link_reverts_a_flag_on_trial(void)
{
    pass(61000);
    CHECK(changed_reason == IOF_REASON_REVERT);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
}

static int accept_signature(void *ctx, const uint8_t *key, const struct iof_part *parts,
                            size_t count, const uint8_t *signature)
{
    (void)ctx, (void)key, (void)parts, (void)count, (void)signature;
    return 0;
}

int main(void)
{
    static const uint8_t point[65] = {0x04};
    static const struct iof_key key = {1, point};
    static struct iof_platform platform;
    struct iof_config agent = {&platform, "d", "1.0.0", "r1", &key, 1};

    port = iof_linux_new(256, IOF_RETAINED_BYTES(IOF_FLAG_COUNT));
    CHECK(port != NULL);
    platform = *iof_linux_platform(port);
    platform.verify_p256 = accept_signature;
    CHECK(iof_init(&agent) == 0);

    test_a_bad_config_is_refused_and_nothing_runs();
    CHECK(serial_link_start(&config) == 0);
    test_hello_is_sent_until_it_is_acked();
    test_a_report_goes_again_until_it_is_acked();
    test_a_check_in_goes_each_period();
    test_a_set_is_applied_and_reported();
    test_an_ack_is_server_contact();
    test_a_dead_link_reverts_a_flag_on_trial();
    iof_linux_free(port);
    printf(failures == 0 ? "sample_link_test: ok\n" : "sample_link_test: failed\n");
    return failures != 0;
}
