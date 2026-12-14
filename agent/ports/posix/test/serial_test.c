/* The serial transport for the POSIX platform layer (iof/posix_serial.h; IOF-146,
 * IOF-323, IOF-331) with the real core. The test is the other end of a socket pair, which
 * stands for the serial port: it reads the frames the transport writes and answers as
 * connectors/serial/README.md says. The clock is the test's, and the platform the Linux
 * port's in-memory store, with a signature check that accepts every signature. */
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdbool.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>

#include "check.h"
#include "flag_set_support.h"
#include "iof/core.h"
#include "iof/test_platform.h"
#include "iof/posix_serial.h"
#include "iof/serial_frame.h"

/* The frame types of connectors/serial/README.md. */
enum { HELLO = 0x01, CHECKIN = 0x02, REPORT = 0x03, ACK = 0x81, SET = 0x82, REFUSED = 0x83 };

#define PERIOD_S 10u
#define TIMEOUT_MS 500u

static uint32_t now, signature_ms;
static struct iof_test_platform *test_platform;
static struct iof_platform platform;
static int device_fd = -1, connector_fd = -1;

static uint32_t now_ms(void) { return now; }

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag, (void)reason;
}

void iof_app_restart_pending(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag, (void)reason;
}

/* The firmware's report policy here (IOF-101): send as soon as a report waits. */
static bool asks = true;

void iof_app_report_ready(void)
{
    if (asks)
        iof_posix_serial_report_send();
}

/* Accepts every signature, after the time the test says a check takes. */
static int accept_signature(void *ctx, const uint8_t *key, const struct iof_part *parts,
                            size_t count, const uint8_t *signature)
{
    (void)ctx, (void)key, (void)parts, (void)count, (void)signature;
    now += signature_ms;
    iof_test_platform_set_uptime_s(test_platform, now / 1000);
    return 0;
}

/* The bytes the port's transmit buffer has room for, after which a write gets EAGAIN, as
 * on a non-blocking port. SIZE_MAX is a port that takes all it is given. */
static size_t room = SIZE_MAX;

ssize_t __real_write(int fd, const void *buf, size_t n);

ssize_t __wrap_write(int fd, const void *buf, size_t n)
{
    ssize_t wrote;

    if (fd != device_fd || room == SIZE_MAX)
        return __real_write(fd, buf, n);
    if (room == 0) {
        errno = EAGAIN;
        return -1;
    }
    wrote = __real_write(fd, buf, n < room ? n : room);
    if (wrote > 0)
        room -= (size_t)wrote;
    return wrote;
}

/* ---- The other end of the link --------------------------------------------------- */

struct frame {
    int count; /* the frames written since the last look */
    uint8_t type, number;
    size_t len;
    uint8_t payload[IOF_SERIAL_REPORT_SIZE];
};

/* The frames in the first `n` bytes: how many, and the last of them. */
static struct frame decode(const uint8_t *bytes, ssize_t n)
{
    static uint8_t buf[IOF_FRAME_OVERHEAD + IOF_SERIAL_REPORT_SIZE];
    struct iof_frame_decoder d;
    struct frame f = {0};

    iof_frame_decoder_init(&d, buf, sizeof buf);
    for (ssize_t i = 0; i < n; i++) {
        int result = iof_frame_push(&d, bytes[i]);
        CHECK(result != IOF_FRAME_BAD);
        if (result == IOF_FRAME_READY) {
            f.count++;
            f.type = d.type;
            f.number = d.number;
            f.len = d.len;
            memcpy(f.payload, d.payload, d.len);
        }
    }
    return f;
}

/* The frames the link wrote since the last call. */
static struct frame sent(void)
{
    static uint8_t bytes[4096];

    return decode(bytes, recv(connector_fd, bytes, sizeof bytes, MSG_DONTWAIT));
}

static void give(uint8_t type, uint8_t number, const uint8_t *payload, size_t len)
{
    static uint8_t out[IOF_FRAME_ENCODED_MAX(IOF_RECEIVE_BUFFER_SIZE)];
    size_t n = iof_frame_encode(type, number, payload, len, out, sizeof out);

    CHECK(n > 0 && write(connector_fd, out, n) == (ssize_t)n);
}

/* ---- The device ------------------------------------------------------------------ */

static const uint8_t point[65] = {0x04};
static const struct iof_key key = {1, point};
static const struct iof_config config = {&platform, "d", "1.0.0", "r1", &key, 1};

static struct iof_posix_serial_config link_config(void)
{
    struct iof_posix_serial_config c = {
        .fd = device_fd,
        .device_id = "d",
        .checkin_period_s = PERIOD_S,
        .ack_timeout_ms = TIMEOUT_MS,
        .now_ms = now_ms,
    };
    return c;
}

/* One pass of the firmware's main loop, `ms` after the last. */
static void pass(uint32_t ms)
{
    now += ms;
    iof_test_platform_set_uptime_s(test_platform, now / 1000);
    CHECK(iof_posix_serial_step(0) == 0);
}

static void close_wire(void)
{
    if (device_fd >= 0)
        close(device_fd);
    if (connector_fd >= 0)
        close(connector_fd);
    device_fd = connector_fd = -1;
}

/* A new device: an empty store, a started agent and a started link. */
static void start(void)
{
    struct iof_posix_serial_config c;
    int fds[2];

    close_wire();
    CHECK(socketpair(AF_UNIX, SOCK_STREAM, 0, fds) == 0);
    device_fd = fds[0];
    connector_fd = fds[1];
    now = 0;
    signature_ms = 0;
    room = SIZE_MAX;
    iof_test_platform_free(test_platform);
    test_platform = iof_test_platform_new(256, IOF_RETAINED_BYTES(IOF_FLAG_COUNT));
    platform = *iof_test_platform_interface(test_platform);
    platform.verify_p256 = accept_signature;
    CHECK(iof_init(&config) == 0);
    c = link_config();
    CHECK(iof_posix_serial_start(&c) == 0);
}

/* Past HELLO and the full report of a first start, both ACKed. */
static void start_linked(void)
{
    struct frame f;

    start();
    pass(0);
    f = sent();
    give(ACK, f.number, NULL, 0);
    pass(1);
    f = sent();
    CHECK(f.type == REPORT);
    give(ACK, f.number, NULL, 0);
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

static void test_a_report_asked_for_before_the_start_is_sent(void)
{
    CHECK(iof_posix_serial_step(0) == -1);
    start();
    pass(0);
    give(ACK, sent().number, NULL, 0);
    pass(1);
    CHECK(sent().type == REPORT);
}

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
    give(ACK, (uint8_t)(first.number + 1), NULL, 0);
    pass(1);
    again = sent();
    CHECK(again.count == 1 && again.type == HELLO);
    CHECK(again.number != first.number);
}

/* A report whose ACK does not come stays pending in the agent: the transport says HELLO
 * again, and sends the report only when the firmware asks again. */
static void test_a_report_is_delivered_by_its_ack(void)
{
    struct frame f, report;

    start();
    pass(0);
    give(ACK, sent().number, NULL, 0);
    pass(1);
    report = sent();
    CHECK(report.count == 1 && report.type == REPORT && report.len > 0);
    pass(TIMEOUT_MS);
    f = sent();
    CHECK(f.type == HELLO);
    give(ACK, f.number, NULL, 0);
    pass(1);
    CHECK(sent().count == 0);
    iof_posix_serial_report_send();
    pass(1);
    f = sent();
    CHECK(f.type == REPORT && f.len == report.len);
    CHECK(memcmp(f.payload, report.payload, report.len) == 0);
    give(ACK, f.number, NULL, 0);
    pass(1);
    /* Delivered, so there is nothing to send (IOF-19). */
    iof_posix_serial_report_send();
    pass(1);
    CHECK(sent().count == 0);
}

/* A call while another frame waits for its ACK is kept for the ACK. */
static void test_a_call_during_a_wait_is_kept(void)
{
    struct frame f;

    start();
    pass(0);
    f = sent();
    CHECK(f.type == HELLO);
    iof_posix_serial_report_send();
    pass(1);
    CHECK(sent().count == 0);
    give(ACK, f.number, NULL, 0);
    pass(1);
    CHECK(sent().type == REPORT);
}

/* With nothing asked, no report goes, whatever waits: the firmware decides (IOF-101). The
 * next tests build on a set the firmware never asked to report. */
static void test_no_report_goes_unasked(void)
{
    uint8_t message[128];
    size_t len = make_set(message, 1);
    struct frame f;

    start_linked();
    asks = false;
    give(SET, 0, message, len);
    pass(1);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(sent().count == 0);
    pass(PERIOD_S * 1000);
    f = sent();
    CHECK(f.type == CHECKIN);
    give(ACK, f.number, NULL, 0);
    iof_posix_serial_report_send();
    pass(1);
    CHECK(sent().type == REPORT);
    asks = true;
}

static void test_a_check_in_goes_each_period(void)
{
    struct frame f;

    start_linked(); /* the report went at 1 ms */
    pass(PERIOD_S * 1000 - 2);
    CHECK(sent().count == 0);
    pass(1);
    f = sent();
    CHECK(f.count == 1 && f.type == CHECKIN && f.len == 0);
    give(ACK, f.number, NULL, 0);
    pass(PERIOD_S * 1000);
    CHECK(sent().type == CHECKIN);
}

/* The new behaviour reaches the device, and its report goes back at once. A signature
 * check longer than the ACK's wait costs the report nothing. */
static void test_a_set_turns_the_flag_on_and_is_reported(void)
{
    uint8_t message[128];
    size_t len = make_set(message, 1);
    struct frame f;

    start_linked();
    signature_ms = TIMEOUT_MS * 4;
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    give(SET, 0, message, len);
    pass(1);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    f = sent();
    CHECK(f.count == 1 && f.type == REPORT);
    pass(TIMEOUT_MS - 1);
    CHECK(sent().count == 0);
    give(ACK, f.number, NULL, 0);
    pass(1);
    /* A confirmation is a change, which the next step reports once asked. */
    iof_flag_confirm(IOF_FLAG_NEW_FILTER);
    pass(1);
    CHECK(sent().type == REPORT);
}

/* Steps a second apart for `seconds`, with the connector ACKing every frame or none. */
static void run_for(uint32_t seconds, bool acking)
{
    for (uint32_t i = 0; i < seconds; i++) {
        struct frame f;

        pass(1000);
        f = sent();
        if (acking && f.count > 0)
            give(ACK, f.number, NULL, 0);
    }
}

/* An ACK is server contact: a read flag on trial stays on far past the test build's 60 s
 * limit while the connector answers, and reverts once it stops (IOF-32). */
static void test_the_link_ticks_the_agent(void)
{
    uint8_t message[128];
    size_t len = make_set(message, 1);

    start_linked();
    give(SET, 0, message, len);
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
    give(REFUSED, 0, NULL, 0);
    give(CHECKIN, 0, NULL, 0);
    encoded[n - 1] ^= 1; /* a damaged CRC */
    CHECK(write(connector_fd, encoded, n) == (ssize_t)n);
    pass(1);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(sent().count == 0);
}

/* A device that closed is said to have, and the agent is still ticked (IOF-32). */
static void test_a_closed_device_is_an_error_and_still_ticks(void)
{
    uint8_t message[128];
    size_t len = make_set(message, 1);

    start_linked();
    give(SET, 0, message, len);
    pass(1);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    close(connector_fd);
    connector_fd = -1;
    for (int i = 0; i < 120; i++) {
        now += 1000;
        iof_test_platform_set_uptime_s(test_platform, now / 1000);
        CHECK(iof_posix_serial_step(0) == -1);
    }
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
}

/* Makes the port's read non-blocking, as that of a port that returns EAGAIN is. */
static void make_non_blocking(void)
{
    CHECK(fcntl(device_fd, F_SETFL, O_NONBLOCK) == 0);
}

/* A port whose transmit buffer is smaller than a frame takes it a part at a time: the rest
 * follows as room comes, and the wait for the ACK starts when the whole frame has gone. */
static void test_a_frame_larger_than_the_port_buffer_is_delivered(void)
{
    struct frame f;

    start();
    make_non_blocking();
    pass(0);
    give(ACK, sent().number, NULL, 0);
    room = 8;
    pass(1); /* the report starts */
    while (room == 0) {
        room = 8;
        /* A step wakes when the port has room, long before this wait ends. */
        now += TIMEOUT_MS - 1;
        CHECK(iof_posix_serial_step(600000) == 0);
    }
    f = sent();
    CHECK(f.count == 1 && f.type == REPORT && f.len > 8);
    pass(TIMEOUT_MS - 1);
    CHECK(sent().count == 0);
    give(ACK, f.number, NULL, 0);
    pass(1);
    iof_posix_serial_report_send();
    pass(1);
    CHECK(sent().count == 0);
}

/* A port that stays full is given up on: the next frame starts over, and the other end
 * finds it after the part that did go. */
static void test_a_port_that_stays_full_is_given_up_on(void)
{
    /* The two bytes that got through, then the start of a new frame. */
    static const uint8_t starts[] = {IOF_FRAME_DELIMITER, HELLO, IOF_FRAME_DELIMITER, HELLO};
    uint8_t bytes[64];
    struct frame f;
    ssize_t n;

    start();
    make_non_blocking();
    room = 2;
    pass(0);
    pass(TIMEOUT_MS);
    room = SIZE_MAX;
    pass(1);
    n = recv(connector_fd, bytes, sizeof bytes, MSG_DONTWAIT);
    CHECK(n > (ssize_t)sizeof starts && memcmp(bytes, starts, sizeof starts) == 0);
    f = decode(bytes, n);
    CHECK(f.count == 1 && f.type == HELLO && f.len == 1);
}

static void test_a_port_that_fails_partway_through_a_frame_is_an_error(void)
{
    start();
    make_non_blocking();
    room = 2;
    pass(0);
    CHECK(shutdown(device_fd, SHUT_WR) == 0);
    room = SIZE_MAX;
    CHECK(iof_posix_serial_step(0) == -1);
}

static void test_a_device_that_takes_no_bytes_is_an_error(void)
{
    start();
    CHECK(shutdown(device_fd, SHUT_WR) == 0);
    CHECK(iof_posix_serial_step(0) == -1);
}

/* A frame longer than one read of the device arrives over several steps. These bytes
 * are no flag set, so the report that follows the whole frame is the agent's refusal. */
static void test_a_long_frame_arrives_over_several_steps(void)
{
    static const uint8_t junk[300];

    start_linked();
    give(SET, 0, junk, sizeof junk);
    pass(1);
    CHECK(sent().count == 0);
    pass(1);
    CHECK(sent().type == REPORT);
}

static void test_a_config_with_a_missing_field_is_refused(void)
{
    static char long_id[IOF_SERIAL_REPORT_SIZE + 2];
    struct iof_posix_serial_config bad[8];

    start();
    memset(long_id, 'a', sizeof long_id - 1);
    for (size_t i = 0; i < 8; i++)
        bad[i] = link_config();
    bad[0].fd = -1;
    bad[1].device_id = NULL;
    bad[2].device_id = "";
    bad[3].device_id = long_id;
    bad[4].checkin_period_s = 0;
    bad[5].checkin_period_s = 4294968u;
    bad[6].ack_timeout_ms = 0;
    bad[7].now_ms = NULL;
    CHECK(iof_posix_serial_start(NULL) == IOF_ERR_CONFIG);
    for (size_t i = 0; i < 8; i++)
        CHECK(iof_posix_serial_start(&bad[i]) == IOF_ERR_CONFIG);
    /* A refused start leaves the link stopped. */
    CHECK(iof_posix_serial_step(0) == -1);
    CHECK(sent().count == 0);
}

int main(void)
{
    /* A write to a closed socket then fails, as one to a failed device does. */
    signal(SIGPIPE, SIG_IGN);
    /* The first test: a call before the first start is kept for it, as the one from
     * iof_init is. */
    test_a_report_asked_for_before_the_start_is_sent();
    test_hello_names_the_device_until_it_is_acked();
    test_a_report_is_delivered_by_its_ack();
    test_a_call_during_a_wait_is_kept();
    test_no_report_goes_unasked();
    test_a_check_in_goes_each_period();
    test_a_set_turns_the_flag_on_and_is_reported();
    test_the_link_ticks_the_agent();
    test_a_long_frame_arrives_over_several_steps();
    test_frames_that_are_not_the_connectors_are_ignored();
    test_a_closed_device_is_an_error_and_still_ticks();
    test_a_frame_larger_than_the_port_buffer_is_delivered();
    test_a_port_that_stays_full_is_given_up_on();
    test_a_port_that_fails_partway_through_a_frame_is_an_error();
    test_a_device_that_takes_no_bytes_is_an_error();
    test_a_config_with_a_missing_field_is_refused();
    close_wire();
    iof_test_platform_free(test_platform);
    return failures != 0;
}
