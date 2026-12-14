/* The serial example's ThreadX transport (iof/threadx_serial.h), on ThreadX's Linux port
 * (IOF-146, IOF-147, IOF-332). The test's thread is the connector: it takes the frames the
 * link writes and answers them, as connectors/serial/README.md says. The chip is the
 * test platform's in-memory store with a signature check that accepts every signature.
 * iof_core_contact is wrapped by the linker to count server contacts. The link is started
 * once and the tests run in order. */
#include <stdbool.h>
#include <stdlib.h>
#include <string.h>

#include "tx_api.h"

#include "check.h"
#include "flag_set_support.h"
#include "iof/core.h"
#include "iof/test_platform.h"
#include "iof/serial_frame.h"
#include "iof/threadx_serial.h"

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
static TX_THREAD test_thread;
static unsigned contacts;

void __real_iof_core_contact(void);
void __wrap_iof_core_contact(void);

void __wrap_iof_core_contact(void)
{
    contacts++;
    __real_iof_core_contact();
}

static void write_port(void *ctx, const uint8_t *bytes, size_t len)
{
    static uint8_t buf[IOF_FRAME_OVERHEAD + IOF_THREADX_REPORT_SIZE];
    static struct iof_frame_decoder decoder;

    CHECK(ctx == &written);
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

static void receive_bytes(const uint8_t *bytes, size_t len)
{
    for (size_t i = 0; i < len; i++)
        iof_serial_received_from_isr(bytes[i]);
}

static void give(uint8_t type, uint8_t number, const uint8_t *payload, size_t len)
{
    static uint8_t out[IOF_FRAME_ENCODED_MAX(IOF_RECEIVE_BUFFER_SIZE + 1)];
    size_t n = iof_frame_encode(type, number, payload, len, out, sizeof out);

    CHECK(n > 0);
    receive_bytes(out, n);
}

static void ack(struct frame f) { give(ACK, f.number, NULL, 0); }

/* The next frame that is not a check-in, which come whenever the period passes: each is
 * answered, so the link goes on. */
static struct frame next_but_checkins(void)
{
    struct frame f = next();

    while (f.type == CHECKIN) {
        ack(f);
        f = next();
    }
    return f;
}

/* Puts the test above the link, so what it hands in waits in the queue until it lets go. */
static void above_the_link(void)
{
    UINT ignored;

    CHECK(tx_thread_priority_change(&test_thread, LINK_PRIORITY - 1, &ignored) == TX_SUCCESS);
}

static void below_the_link(void)
{
    UINT ignored;

    CHECK(tx_thread_priority_change(&test_thread, TEST_PRIORITY, &ignored) == TX_SUCCESS);
}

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

/* Each test asks for the report itself (IOF-101). */
void iof_app_report_ready(void) {}

static struct iof_serial_config config = {
    .device_id = "d",
    .checkin_period_s = 3,
    .ack_timeout_ms = 1000,
    .write = write_port,
    .ctx = &written,
};

#define REFUSES(field, value)                                                             \
    do {                                                                                  \
        struct iof_serial_config bad = config;                                            \
        bad.field = value;                                                                \
        CHECK(iof_serial_start(&bad, LINK_PRIORITY, AGENT_PRIORITY) == IOF_ERR_CONFIG);   \
    } while (0)

/* A config the link cannot run on is refused, and calls before the start are ignored. */
static void test_a_wrong_config_is_refused(void)
{
    static char too_long[IOF_THREADX_REPORT_SIZE + 2];

    memset(too_long, 'x', sizeof too_long - 1);
    iof_serial_received_from_isr(0x7e);
    iof_serial_received((const uint8_t *)"~", 1);
    iof_serial_report_send();
    CHECK(iof_serial_start(NULL, LINK_PRIORITY, AGENT_PRIORITY) == IOF_ERR_CONFIG);
    REFUSES(device_id, NULL);
    REFUSES(device_id, "");
    REFUSES(device_id, too_long);
    REFUSES(write, NULL);
    REFUSES(checkin_period_s, 0);
    REFUSES(ack_timeout_ms, 0);
    CHECK(iof_serial_start(&config, TX_MAX_PRIORITIES, AGENT_PRIORITY) == IOF_ERR_CONFIG);
    CHECK(iof_serial_start(&config, LINK_PRIORITY, TX_MAX_PRIORITIES) == IOF_ERR_CONFIG);
}

static bool is_hello(struct frame f)
{
    return f.type == HELLO && f.len == 1 && f.payload[0] == 'd';
}

/* The link names the device first, says so again until it is acknowledged, and only the
 * ACK of the frame it sent is server contact. */
static void test_hello_is_sent_until_it_is_acknowledged(void)
{
    struct frame first = next();

    CHECK(is_hello(first));
    give(ACK, (uint8_t)(first.number + 1), NULL, 0); /* another frame's ACK */
    struct frame again = next();
    CHECK(is_hello(again));
    CHECK(again.number == (uint8_t)(first.number + 1));
    CHECK(contacts == 0);
    ack(again);

    struct frame checkin = next();
    CHECK(checkin.type == CHECKIN && checkin.len == 0);
    CHECK(contacts == 1);
    ack(checkin);
    CHECK(contacts == 2);
}

/* A report goes when the firmware asks, stays pending when no ACK comes, which also makes
 * the link say HELLO again, and is delivered by its ACK (IOF-101, IOF-19). */
static void test_a_report_stays_pending_until_it_is_acknowledged(void)
{
    iof_serial_report_send();
    struct frame report = next_but_checkins();
    CHECK(report.type == REPORT && report.len > 0);

    struct frame hello = next(); /* the ACK did not come */
    CHECK(is_hello(hello));
    ack(hello);

    iof_serial_report_send();
    struct frame again = next_but_checkins();
    CHECK(again.type == REPORT && again.len == report.len);
    CHECK(memcmp(again.payload, report.payload, report.len) == 0);
    ack(again);
    iof_serial_report_send(); /* nothing is pending */
    struct frame checkin = next();
    CHECK(checkin.type == CHECKIN);
    ack(checkin);
}

/* Set 10 for device "d", listing new-filter. */
static const uint8_t set_payload[] = {0xa5, 0x00, 0x82, 0x01, 0x00, 0x01, 0x61, 0x64,
                                      0x02, 0x0a, 0x03, 0x81, 0xa1, 0x00, 0x6a, 'n',
                                      'e',  'w',  '-',  'f',  'i',  'l',  't',  'e',
                                      'r',  0x04, 0x80};

/* A SET frame reaches the core; a damaged one, one too long and frames of other types
 * change nothing. */
static void test_a_set_frame_reaches_the_core(void)
{
    static uint8_t message[128], damaged[300], junk[IOF_RECEIVE_BUFFER_SIZE + 1];
    size_t len = cose_wrap(message, esp256_kid_1, sizeof esp256_kid_1, set_payload,
                           sizeof set_payload);
    size_t n = iof_frame_encode(SET, 0, message, len, damaged, sizeof damaged);
    struct frame checkin = next();

    damaged[n - 1] ^= 1;
    receive_bytes(damaged, n);
    give(SET, 0, junk, sizeof junk);
    give(REFUSED, 0, NULL, 0);
    give(0x7f, 0, NULL, 0);
    ack(checkin);
    /* Bytes are read in order, so the next check-in says the link has read all of those
     * above; the agent's thread, below the link, has run while the test waited for it. */
    checkin = next();
    CHECK(checkin.type == CHECKIN);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(tx_semaphore_get(&changed, TX_NO_WAIT) != TX_SUCCESS);

    give(SET, 0, message, len); /* before the check-in's ACK */
    CHECK(tx_semaphore_get(&changed, TICKS(10)) == TX_SUCCESS);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    ack(checkin);
    iof_serial_report_send();
    struct frame report = next_but_checkins();
    CHECK(report.type == REPORT);
    ack(report);
}

/* Set 11 for device "d", listing no flag, after line noise that is longer than the queue
 * holds. Returns the bytes' length, the noise's included. */
static size_t noise_then_an_empty_set(uint8_t *bytes, size_t cap)
{
    static const uint8_t empty[] = {0xa5, 0x00, 0x82, 0x01, 0x00, 0x01, 0x61, 0x64,
                                    0x02, 0x0b, 0x03, 0x80, 0x04, 0x80};
    static uint8_t message[128];
    size_t len = cose_wrap(message, esp256_kid_1, sizeof esp256_kid_1, empty, sizeof empty);
    size_t noise = 2 * IOF_SERIAL_RX_QUEUE_BYTES;
    size_t n = iof_frame_encode(SET, 0, message, len, bytes + noise, cap - noise);

    CHECK(n > 0);
    return noise + n;
}

static uint8_t noisy[2 * IOF_SERIAL_RX_QUEUE_BYTES + 300];

/* The receive interrupt cannot wait: what finds the queue full is dropped. */
static void test_bytes_from_an_interrupt_are_dropped_when_the_queue_is_full(void)
{
    size_t n = noise_then_an_empty_set(noisy, sizeof noisy);
    struct frame checkin = next();

    CHECK(checkin.type == CHECKIN);
    above_the_link();
    receive_bytes(noisy, n);
    below_the_link();
    ack(checkin);
    checkin = next();
    CHECK(checkin.type == CHECKIN);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    ack(checkin);
}

/* A thread that reads the port from a driver's buffer waits while the queue is full, so
 * none of its bytes is lost. */
static void test_bytes_from_a_thread_are_not_lost(void)
{
    size_t n = noise_then_an_empty_set(noisy, sizeof noisy);
    struct frame checkin = next();

    CHECK(checkin.type == CHECKIN);
    above_the_link();
    iof_serial_received(noisy, n);
    below_the_link();
    CHECK(tx_semaphore_get(&changed, TICKS(10)) == TX_SUCCESS);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    ack(checkin);
}

/* Each ACK is server contact: 90 seconds pass with a check-in acknowledged half way, and
 * the flag read on trial stays on under the limit of 60 seconds (IOF-32). The clock is set
 * here while the link waits for its next check-in, which then comes with the agent's
 * thread having counted the time. */
static void test_an_ack_is_server_contact(void)
{
    static uint8_t message[128];
    static uint8_t payload[sizeof set_payload];
    size_t len;

    memcpy(payload, set_payload, sizeof payload);
    payload[9] = 0x0c; /* set 12 */
    len = cose_wrap(message, esp256_kid_1, sizeof esp256_kid_1, payload, sizeof payload);
    give(SET, 0, message, len);
    CHECK(tx_semaphore_get(&changed, TICKS(10)) == TX_SUCCESS);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));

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
    struct iof_test_platform *port = iof_test_platform_new(256, IOF_RETAINED_BYTES(IOF_FLAG_COUNT));
    const struct iof_platform *p;

    (void)arg;
    CHECK(port != NULL);
    p = iof_test_platform_interface(port);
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

    test_a_wrong_config_is_refused();
    CHECK(iof_serial_start(&config, LINK_PRIORITY, AGENT_PRIORITY) == 0);
    CHECK(iof_serial_start(&config, LINK_PRIORITY, AGENT_PRIORITY) == IOF_ERR_CONFIG);
    test_hello_is_sent_until_it_is_acknowledged();
    test_a_report_stays_pending_until_it_is_acknowledged();
    test_a_set_frame_reaches_the_core();
    test_bytes_from_an_interrupt_are_dropped_when_the_queue_is_full();
    test_bytes_from_a_thread_are_not_lost();
    test_an_ack_is_server_contact();
    test_a_dead_link_reverts_a_flag_on_trial();
    printf(failures == 0 ? "threadx_link_test: ok\n" : "threadx_link_test: failed\n");
    exit(failures != 0);
}

void tx_application_define(void *first_unused_memory)
{
    static ULONG stack[STACK_BYTES / sizeof(ULONG)];
    static CHAR name[] = "test", written_name[] = "written", changed_name[] = "changed";

    (void)first_unused_memory;
    (void)tx_semaphore_create(&written, written_name, 0);
    (void)tx_semaphore_create(&changed, changed_name, 0);
    (void)tx_thread_create(&test_thread, name, test_main, 0, stack, sizeof stack, TEST_PRIORITY,
                           TEST_PRIORITY, TX_NO_TIME_SLICE, TX_AUTO_START);
}

int main(void)
{
    /* A test that fails and hangs must still have said why. */
    setvbuf(stdout, NULL, _IONBF, 0);
    tx_kernel_enter();
    return 2; /* the kernel never returns */
}
