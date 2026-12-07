/* The sample's serial link on ThreadX's Linux port (IOF-146, IOF-147). The test's thread
 * is the connector: it takes the frames the link writes and answers them byte by byte, as
 * connectors/serial-example/README.md says. The chip is the Linux port's in-memory store
 * with a signature check that accepts every signature. The link is started once and the
 * tests run in order. */
#include <stdbool.h>
#include <stdlib.h>
#include <string.h>

#include "tx_api.h"

#include "check.h"
#include "flag_set_support.h"
#include "iof/core.h"
#include "iof/linux_port.h"
#include "iof/serial_frame.h"
#include "iof/threadx.h"
#include "serial_link.h"

#define TICKS(seconds) ((ULONG)(seconds) * TX_TIMER_TICKS_PER_SECOND)
/* The test is below the link and the agent, so what it sends is handled at once. */
#define LINK_PRIORITY 8
#define AGENT_PRIORITY 9
#define TEST_PRIORITY 10
#define STACK_BYTES 16384

enum { HELLO = 0x01, CHECKIN = 0x02, REPORT = 0x03, ACK = 0x81, SET = 0x82, REFUSED = 0x83 };

struct frame {
    uint8_t type, number;
    uint16_t len;
    uint8_t payload[IOF_THREADX_REPORT_SIZE];
};

/* The frames the link wrote that the connector has not taken yet. */
static struct frame sent[32];
static unsigned sent_count, taken_count;
static TX_SEMAPHORE written, changed;
static enum iof_reason changed_reason;

static void write_uart(const uint8_t *bytes, size_t len)
{
    static uint8_t buf[IOF_FRAME_OVERHEAD + IOF_THREADX_REPORT_SIZE];
    static struct iof_frame_decoder decoder;

    if (decoder.cap == 0)
        iof_frame_decoder_init(&decoder, buf, sizeof buf);
    for (size_t i = 0; i < len; i++) {
        if (iof_frame_push(&decoder, bytes[i]) != IOF_FRAME_READY)
            continue;
        struct frame *f = &sent[sent_count % 32];
        f->type = decoder.type;
        f->number = decoder.number;
        f->len = decoder.len;
        memcpy(f->payload, decoder.payload, decoder.len);
        sent_count++;
        (void)tx_semaphore_put(&written);
    }
}

/* The next frame the link writes; the timeout only ends a test that would hang. */
static struct frame next(void)
{
    struct frame none = {0};

    if (tx_semaphore_get(&written, TICKS(10)) != TX_SUCCESS) {
        CHECK(!"the link wrote no frame");
        return none;
    }
    return sent[taken_count++ % 32];
}

static void give(uint8_t type, uint8_t number, const uint8_t *payload, size_t len)
{
    static uint8_t out[IOF_FRAME_ENCODED_MAX(256)];
    size_t n = iof_frame_encode(type, number, payload, len, out, sizeof out);

    for (size_t i = 0; i < n; i++)
        serial_link_receive(out[i]);
}

static void ack(struct frame f) { give(ACK, f.number, NULL, 0); }

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag;
    changed_reason = reason;
    (void)tx_semaphore_put(&changed);
}

void iof_app_restart_pending(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag, (void)reason;
}

void iof_app_report_ready(void) { serial_link_report_ready(); }

static struct serial_link_config config = {
    .device_id = "d",
    .write = write_uart,
    .checkin_period_s = 3,
    .ack_timeout_ms = 1000,
    .link_priority = LINK_PRIORITY,
    .agent_priority = AGENT_PRIORITY,
};

#define REFUSES(field, value)                                                             \
    do {                                                                                  \
        struct serial_link_config bad = config;                                           \
        bad.field = value;                                                                \
        CHECK(serial_link_start(&bad) == IOF_ERR_CONFIG);                                 \
    } while (0)

static void test_a_bad_config_is_refused(void)
{
    static char too_long[IOF_THREADX_REPORT_SIZE + 2];

    memset(too_long, 'x', sizeof too_long - 1);
    serial_link_receive(0x7e); /* before a start: dropped */
    serial_link_report_ready();
    CHECK(serial_link_start(NULL) == IOF_ERR_CONFIG);
    REFUSES(device_id, NULL);
    REFUSES(device_id, "");
    REFUSES(device_id, too_long);
    REFUSES(write, NULL);
    REFUSES(checkin_period_s, 0);
    REFUSES(ack_timeout_ms, 0);
    REFUSES(agent_priority, TX_MAX_PRIORITIES);
    REFUSES(link_priority, TX_MAX_PRIORITIES);
}

static bool is_hello(struct frame f)
{
    return f.type == HELLO && f.len == 1 && f.payload[0] == 'd';
}

/* The device says who it is until an ACK of that frame's number comes. */
static void test_hello_is_sent_until_it_is_acked(void)
{
    struct frame first = next();

    CHECK(is_hello(first));
    give(ACK, (uint8_t)(first.number + 1), NULL, 0); /* another frame's ACK */
    struct frame again = next();
    CHECK(is_hello(again));
    CHECK(again.number == (uint8_t)(first.number + 1));
    ack(again);
}

/* The report of the first start goes next. Unacknowledged, it goes again after a HELLO,
 * and is not sent once acknowledged: the next frame is a check-in. */
static void test_a_report_goes_again_until_it_is_acked(void)
{
    struct frame report = next();

    CHECK(report.type == REPORT && report.len > 0);
    struct frame hello = next(); /* no ACK came */
    CHECK(is_hello(hello));
    ack(hello);
    struct frame again = next();
    CHECK(again.type == REPORT && again.len == report.len);
    CHECK(memcmp(again.payload, report.payload, report.len) == 0);
    ack(again);
    struct frame checkin = next();
    CHECK(checkin.type == CHECKIN && checkin.len == 0);
    ack(checkin);
}

/* A flag set reaches the agent, and its report goes with no wait for the next check-in. A
 * damaged frame, a REFUSED and a type the device does not know change nothing. */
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
    for (size_t i = 0; i < n; i++)
        serial_link_receive(damaged[i]);
    give(REFUSED, 0, NULL, 0);
    give(0x99, 0, NULL, 0);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));

    give(SET, 0, message, len);
    CHECK(tx_semaphore_get(&changed, TICKS(10)) == TX_SUCCESS);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    struct frame report = next();
    CHECK(report.type == REPORT);
    ack(report);
}

/* Each ACK is server contact: 90 seconds pass with a check-in acknowledged half way, and
 * the flag read on trial stays on under the limit of 60 seconds (IOF-32). The clock is set
 * here while the link waits for its next check-in, which then comes with the agent's
 * thread having counted the time. */
static void test_an_ack_is_server_contact(void)
{
    for (int i = 0; i < 2; i++) {
        tx_time_set(tx_time_get() + TICKS(45));
        struct frame checkin = next();
        CHECK(checkin.type == CHECKIN);
        ack(checkin);
    }
    struct frame checkin = next();
    CHECK(checkin.type == CHECKIN);
    ack(checkin);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
}

/* With no ACK the device keeps counting, and the flag on trial reverts (IOF-32). */
static void test_a_dead_link_reverts_a_flag_on_trial(void)
{
    tx_time_set(tx_time_get() + TICKS(61));
    CHECK(tx_semaphore_get(&changed, TICKS(10)) == TX_SUCCESS);
    CHECK(changed_reason == IOF_REASON_REVERT);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
}

static int accept_signature(void *ctx, const uint8_t *key, const struct iof_part *parts,
                            size_t count, const uint8_t *signature)
{
    (void)ctx, (void)key, (void)parts, (void)count, (void)signature;
    return 0;
}

static void watchdog_reset(void *ctx) { (void)ctx; }

static void test_main(ULONG arg)
{
    static const uint8_t point[65] = {0x04};
    static const struct iof_key key = {1, point};
    static struct iof_platform platform;
    struct iof_config agent = {&platform, "d", "1.0.0", "r1", &key, 1};
    struct iof_linux *port = iof_linux_new(256, IOF_RETAINED_BYTES(IOF_FLAG_COUNT));
    const struct iof_platform *p;

    (void)arg;
    CHECK(port != NULL);
    p = iof_linux_platform(port);
    const struct iof_chip chip = {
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
    CHECK(iof_threadx_platform(&chip, &platform) == 0);
    CHECK(iof_init(&agent) == 0);

    test_a_bad_config_is_refused();
    CHECK(serial_link_start(&config) == 0);
    CHECK(serial_link_start(&config) == IOF_ERR_CONFIG);
    test_hello_is_sent_until_it_is_acked();
    test_a_report_goes_again_until_it_is_acked();
    test_a_set_is_applied_and_reported();
    test_an_ack_is_server_contact();
    test_a_dead_link_reverts_a_flag_on_trial();
    printf(failures == 0 ? "sample_link_test: ok\n" : "sample_link_test: failed\n");
    exit(failures != 0);
}

void tx_application_define(void *first_unused_memory)
{
    static TX_THREAD thread;
    static ULONG stack[STACK_BYTES / sizeof(ULONG)];
    static CHAR name[] = "test", written_name[] = "written", changed_name[] = "changed";

    (void)first_unused_memory;
    (void)tx_semaphore_create(&written, written_name, 0);
    (void)tx_semaphore_create(&changed, changed_name, 0);
    (void)tx_thread_create(&thread, name, test_main, 0, stack, sizeof stack, TEST_PRIORITY,
                           TEST_PRIORITY, TX_NO_TIME_SLICE, TX_AUTO_START);
}

int main(void)
{
    /* A test that fails and hangs must still have said why. */
    setvbuf(stdout, NULL, _IONBF, 0);
    tx_kernel_enter();
    return 2; /* the kernel never returns */
}
