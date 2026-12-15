/* The BLE framing and contact rules (design/ble.md; IOF-83, IOF-127), against the real
 * agent core on the test platform: the chunks of a flag set and of a report, the control
 * opcodes, and server contact. Takes the path of protocol/vectors. */
#include <stdbool.h>
#include <string.h>

#include "check.h"
#include "iof/ble_link.h"
#include "iof/core.h"
#include "iof/test_platform.h"

/* The shared vector protocol/vectors/signed-flag-set/ok-large: 406 bytes for device dev-1,
 * signed with key 1, that turns on thirty flags. */
static uint8_t ok_large[512];
static size_t ok_large_len;
static uint8_t key_1_point[65];
static const struct iof_key key_1 = {1, key_1_point};

/* Reads `vectors`/`name`.hex: hex bytes, and lines starting with `#` are comments.
 * Returns the number of bytes, at most `cap`. */
static size_t read_vector(const char *vectors, const char *name, uint8_t *out, size_t cap)
{
    char path[1024], line[512];
    size_t len = 0;

    snprintf(path, sizeof path, "%s/%s.hex", vectors, name);
    FILE *f = fopen(path, "r");
    CHECK(f != NULL);
    while (f != NULL && fgets(line, sizeof line, f) != NULL) {
        unsigned byte;
        int used;
        const char *p = line;
        while (*line != '#' && len < cap && sscanf(p, " %2x%n", &byte, &used) == 1) {
            out[len++] = (uint8_t)byte;
            p += used;
        }
    }
    if (f != NULL)
        fclose(f);
    return len;
}

/* Calls of iof_app_report_ready since the device started. */
static unsigned ready_calls;

void iof_app_report_ready(void)
{
    ready_calls++;
}

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag;
    (void)reason;
}

static struct iof_test_platform *port;
static struct iof_platform platform;
static uint8_t set_buffer[512];
static uint8_t report_buffer[256];
static struct iof_ble_link link;

static void set_uptime(uint32_t seconds)
{
    iof_test_platform_set_uptime_s(port, seconds);
}

/* The agent on an empty store, with a full report pending, as on a device's first
 * start. */
static void new_device(void)
{
    struct iof_config config = {&platform, "dev-1", "1.0.0", "r1", &key_1, 1};

    iof_test_platform_free(port);
    port = iof_test_platform_new(512, 64);
    platform = *iof_test_platform_interface(port);
    CHECK(iof_init(&config) == 0);
    ready_calls = 0;
    iof_ble_link_init(&link, set_buffer, sizeof(set_buffer), report_buffer, sizeof(report_buffer));
}

/* Writes `message` to Flag Set in chunks of `payload` bytes of message, as a gateway
 * does, and returns what the last chunk returned. */
static int write_flag_set(const uint8_t *message, size_t len, size_t payload)
{
    uint8_t chunk[64];
    size_t sent = 0;
    int rc = 0;

    CHECK(payload + 1 <= sizeof(chunk));
    do {
        size_t piece = len - sent < payload ? len - sent : payload;

        chunk[0] = (sent == 0 ? 0x01 : 0) | (sent + piece == len ? 0x02 : 0);
        memcpy(&chunk[1], &message[sent], piece);
        rc = iof_ble_link_flag_set_chunk(&link, chunk, piece + 1);
        sent += piece;
    } while (sent < len && rc == 0);
    return rc;
}

static int control(uint8_t opcode)
{
    return iof_ble_link_control(&link, &opcode, 1);
}

/* Puts every flag on trial and reads one, so that lost contact reverts it. */
static void read_flag_on_trial(void)
{
    CHECK(iof_core_receive(ok_large, ok_large_len) == 0);
    CHECK(iof_flag_is_on(IOF_FLAG_F00));
}

/* Takes the whole message of the check-in or report just begun, and returns its length. */
static size_t read_message(uint8_t *out, size_t payload, size_t *chunks)
{
    uint8_t chunk[64];
    size_t len = 0;
    size_t n;

    *chunks = 0;
    while ((n = iof_ble_link_next_chunk(&link, chunk, payload)) > 0) {
        bool first = *chunks == 0;
        bool last = (chunk[0] & 0x02) != 0;

        CHECK((chunk[0] & 0x01) == (first ? 0x01 : 0));
        memcpy(&out[len], &chunk[1], n - 1);
        len += n - 1;
        (*chunks)++;
        if (last) {
            CHECK(iof_ble_link_next_chunk(&link, chunk, payload) == 0);
            break;
        }
        /* A middle chunk sets no other bit, and a chunk but the last is full. */
        CHECK((chunk[0] & ~0x01) == 0);
        CHECK(n == payload + 1);
    }
    return len;
}

/* Flag sets */

static void flag_set_in_chunks_is_held(void)
{
    new_device();
    CHECK(write_flag_set(ok_large, ok_large_len, 50) == IOF_BLE_LINK_SET_COMPLETE);
    CHECK(!iof_flag_is_on(IOF_FLAG_F00));
    CHECK(iof_ble_link_check_set(&link) == 0);
    CHECK(ready_calls > 0);
    CHECK(iof_flag_is_on(IOF_FLAG_F00));
    CHECK(iof_flag_is_on(IOF_FLAG_F29));
}

static void flag_set_in_one_chunk(void)
{
    new_device();
    uint8_t tiny[] = {0x03, 1, 2, 3};

    CHECK(iof_ble_link_flag_set_chunk(&link, tiny, sizeof(tiny)) == IOF_BLE_LINK_SET_COMPLETE);
    CHECK(link.set_len == 3);
}

static void flag_set_larger_than_receive_buffer_is_dropped(void)
{
    new_device();
    static const uint8_t too_large[513];

    /* 513 bytes in chunks of 60: the buffer fills before the last chunk. */
    CHECK(write_flag_set(too_large, sizeof(too_large), 60) == IOF_BLE_LINK_ERR_INVALID);
    CHECK(!iof_flag_is_on(IOF_FLAG_F00));
    /* The next set starts clean. */
    CHECK(write_flag_set(ok_large, ok_large_len, 50) == IOF_BLE_LINK_SET_COMPLETE);
}

static void flag_set_of_exactly_the_buffer_is_taken(void)
{
    new_device();
    static const uint8_t exact[512];

    CHECK(write_flag_set(exact, sizeof(exact), 60) == IOF_BLE_LINK_SET_COMPLETE);
    CHECK(link.set_len == 512);
}

static void chunk_that_follows_no_first_chunk_is_refused(void)
{
    new_device();
    uint8_t orphan[] = {0x02, 1};

    CHECK(iof_ble_link_flag_set_chunk(&link, orphan, sizeof(orphan)) == IOF_BLE_LINK_ERR_INVALID);
    /* A last chunk after a whole set is an orphan too. */
    uint8_t whole[] = {0x03, 1};
    CHECK(iof_ble_link_flag_set_chunk(&link, whole, sizeof(whole)) == IOF_BLE_LINK_SET_COMPLETE);
    CHECK(iof_ble_link_check_set(&link) != 0);
    CHECK(iof_ble_link_flag_set_chunk(&link, orphan, sizeof(orphan)) == IOF_BLE_LINK_ERR_INVALID);
}

static void chunk_with_an_undefined_bit_drops_its_set(void)
{
    new_device();
    uint8_t first[] = {0x01, 1};
    uint8_t bad[] = {0x04, 2};
    uint8_t last[] = {0x02, 3};

    CHECK(iof_ble_link_flag_set_chunk(&link, first, sizeof(first)) == 0);
    CHECK(iof_ble_link_flag_set_chunk(&link, bad, sizeof(bad)) == IOF_BLE_LINK_ERR_INVALID);
    CHECK(iof_ble_link_flag_set_chunk(&link, last, sizeof(last)) == IOF_BLE_LINK_ERR_INVALID);
}

static void chunk_with_no_flags_byte_is_refused(void)
{
    new_device();
    CHECK(iof_ble_link_flag_set_chunk(&link, (uint8_t[]){0}, 0) == IOF_BLE_LINK_ERR_INVALID);
}

static void first_chunk_drops_the_partial_set_before_it(void)
{
    new_device();
    uint8_t first[] = {0x01, 1, 1};
    uint8_t again[] = {0x03, 9};

    CHECK(iof_ble_link_flag_set_chunk(&link, first, sizeof(first)) == 0);
    CHECK(iof_ble_link_flag_set_chunk(&link, again, sizeof(again)) == IOF_BLE_LINK_SET_COMPLETE);
    CHECK(link.set_len == 1);
}

static void chunk_while_core_checks_last_set_is_refused(void)
{
    new_device();
    uint8_t whole[] = {0x03, 1};

    CHECK(iof_ble_link_flag_set_chunk(&link, whole, sizeof(whole)) == IOF_BLE_LINK_SET_COMPLETE);
    CHECK(iof_ble_link_flag_set_chunk(&link, whole, sizeof(whole)) == IOF_BLE_LINK_ERR_BUSY);
    CHECK(iof_ble_link_check_set(&link) != 0);
    CHECK(iof_ble_link_flag_set_chunk(&link, whole, sizeof(whole)) == IOF_BLE_LINK_SET_COMPLETE);
}

static void set_the_core_refuses_is_reported_and_the_link_goes_on(void)
{
    new_device();
    uint8_t junk[] = {0x03, 1, 2, 3};

    CHECK(iof_ble_link_flag_set_chunk(&link, junk, sizeof(junk)) == IOF_BLE_LINK_SET_COMPLETE);
    CHECK(iof_ble_link_check_set(&link) != 0);
    CHECK(!iof_flag_is_on(IOF_FLAG_F00));
    CHECK(write_flag_set(ok_large, ok_large_len, 50) == IOF_BLE_LINK_SET_COMPLETE);
}

/* Reports */

static void first_message_of_a_contact_is_the_pending_report_in_chunks(void)
{
    new_device();
    uint8_t pending[256];
    uint8_t sent[256];
    size_t len;
    uint32_t sequence;
    size_t chunks;

    CHECK(iof_core_report_take(pending, sizeof(pending), &len, &sequence) == 0);
    CHECK(iof_ble_link_begin_check_in(&link) == 0);
    CHECK(read_message(sent, 20, &chunks) == len);
    CHECK(memcmp(sent, pending, len) == 0);
    CHECK(chunks == (len + 19) / 20);
    CHECK(chunks > 1);
}

static void report_in_large_chunks_comes_back_whole(void)
{
    new_device();
    uint8_t pending[256];
    uint8_t sent[256];
    size_t len;
    uint32_t sequence;
    size_t chunks;

    CHECK(iof_core_report_take(pending, sizeof(pending), &len, &sequence) == 0);
    CHECK(iof_ble_link_begin_check_in(&link) == 0);
    CHECK(read_message(sent, 63, &chunks) == len);
    CHECK(chunks == (len + 62) / 63);
    CHECK(read_message(sent, 62, &chunks) == 0);
}

static void first_message_with_nothing_pending_is_one_chunk_of_no_bytes(void)
{
    new_device();
    uint8_t chunk[8];

    CHECK(iof_ble_link_begin_check_in(&link) == 0);
    CHECK(control(IOF_BLE_CONTROL_DELIVERED) == 0);
    CHECK(iof_ble_link_begin_check_in(&link) == 0);
    CHECK(iof_ble_link_next_chunk(&link, chunk, 4) == 1);
    CHECK(chunk[0] == 0x03);
    CHECK(iof_ble_link_next_chunk(&link, chunk, 4) == 0);
    CHECK(!link.in_flight);
}

static void a_chunk_size_of_zero_sends_nothing(void)
{
    new_device();
    uint8_t chunk[8];

    CHECK(iof_ble_link_begin_check_in(&link) == 0);
    CHECK(iof_ble_link_next_chunk(&link, chunk, 0) == 0);
}

static void report_larger_than_the_report_buffer_is_not_taken(void)
{
    new_device();
    static uint8_t small[8];

    iof_ble_link_init(&link, set_buffer, sizeof(set_buffer), small, sizeof(small));
    CHECK(iof_ble_link_begin_check_in(&link) == IOF_ERR_TOO_SMALL);
    CHECK(iof_ble_link_begin_report(&link) == IOF_ERR_TOO_SMALL);
    uint8_t chunk[8];

    CHECK(iof_ble_link_next_chunk(&link, chunk, 4) == 0);
}

static void report_sent_later_needs_one_to_be_pending(void)
{
    new_device();
    CHECK(iof_ble_link_begin_report(&link) == 0);
    CHECK(control(IOF_BLE_CONTROL_DELIVERED) == 0);
    CHECK(iof_ble_link_begin_report(&link) == IOF_ERR_NO_REPORT);
}

static void report_waiting_for_an_answer_is_not_sent_again(void)
{
    new_device();
    CHECK(iof_ble_link_begin_report(&link) == 0);
    CHECK(iof_ble_link_begin_report(&link) == IOF_ERR_BUSY);
}

/* Control opcodes */

static void delivered_ends_the_report(void)
{
    new_device();
    uint8_t pending[256];
    size_t len;
    uint32_t sequence;

    CHECK(iof_ble_link_begin_report(&link) == 0);
    CHECK(control(IOF_BLE_CONTROL_DELIVERED) == 0);
    CHECK(iof_core_report_take(pending, sizeof(pending), &len, &sequence) == IOF_ERR_NO_REPORT);
    CHECK(!link.in_flight);
}

static void refused_leaves_the_report_pending_and_free_to_go_again(void)
{
    new_device();
    uint8_t pending[256];
    size_t len;
    uint32_t sequence;

    CHECK(iof_ble_link_begin_report(&link) == 0);
    CHECK(control(IOF_BLE_CONTROL_REFUSED) == 0);
    CHECK(iof_core_report_take(pending, sizeof(pending), &len, &sequence) == 0);
    CHECK(iof_ble_link_begin_report(&link) == 0);
}

static void a_delivered_for_no_report_sent_delivers_nothing(void)
{
    new_device();
    uint8_t pending[256];
    size_t len;
    uint32_t sequence;

    CHECK(control(IOF_BLE_CONTROL_DELIVERED) == 0);
    CHECK(iof_core_report_take(pending, sizeof(pending), &len, &sequence) == 0);
}

static void an_opcode_the_link_does_not_know_is_refused(void)
{
    new_device();
    CHECK(control(0) == IOF_BLE_LINK_ERR_INVALID);
    CHECK(control(4) == IOF_BLE_LINK_ERR_INVALID);
    CHECK(control(0xff) == IOF_BLE_LINK_ERR_INVALID);
}

static void a_control_write_of_the_wrong_length_is_refused(void)
{
    new_device();
    uint8_t two[] = {IOF_BLE_CONTROL_CONTACT, 0};

    CHECK(iof_ble_link_control(&link, two, sizeof(two)) == IOF_BLE_LINK_ERR_INVALID);
    CHECK(iof_ble_link_control(&link, two, 0) == IOF_BLE_LINK_ERR_INVALID);
}

static void disconnect_leaves_the_report_pending_for_the_next_contact(void)
{
    new_device();
    uint8_t pending[256];
    size_t len;
    uint32_t sequence;

    CHECK(iof_ble_link_begin_report(&link) == 0);
    iof_ble_link_disconnected(&link);
    CHECK(iof_core_report_take(pending, sizeof(pending), &len, &sequence) == 0);
    CHECK(iof_ble_link_begin_check_in(&link) == 0);
    CHECK(link.in_flight);
}

/* Server contact */

static void flag_reverts_without_contact(void)
{
    new_device();
    read_flag_on_trial();
    set_uptime(IOF_CONTACT_LIMIT_S + 1);
    iof_core_tick();
    CHECK(!iof_flag_is_on(IOF_FLAG_F00));
}

static void contact_opcode_is_server_contact(void)
{
    new_device();
    read_flag_on_trial();
    set_uptime(IOF_CONTACT_LIMIT_S - 1);
    iof_core_tick();
    CHECK(control(IOF_BLE_CONTROL_CONTACT) == 0);
    set_uptime(IOF_CONTACT_LIMIT_S + 1);
    iof_core_tick();
    CHECK(iof_flag_is_on(IOF_FLAG_F00));
}

static void delivered_is_server_contact(void)
{
    new_device();
    read_flag_on_trial();
    CHECK(iof_ble_link_begin_report(&link) == 0);
    set_uptime(IOF_CONTACT_LIMIT_S - 1);
    iof_core_tick();
    CHECK(control(IOF_BLE_CONTROL_DELIVERED) == 0);
    set_uptime(IOF_CONTACT_LIMIT_S + 1);
    iof_core_tick();
    CHECK(iof_flag_is_on(IOF_FLAG_F00));
}

static void refused_is_not_server_contact(void)
{
    new_device();
    read_flag_on_trial();
    CHECK(iof_ble_link_begin_report(&link) == 0);
    set_uptime(IOF_CONTACT_LIMIT_S - 1);
    iof_core_tick();
    CHECK(control(IOF_BLE_CONTROL_REFUSED) == 0);
    set_uptime(IOF_CONTACT_LIMIT_S + 1);
    iof_core_tick();
    CHECK(!iof_flag_is_on(IOF_FLAG_F00));
}

static void a_flag_set_is_server_contact(void)
{
    new_device();
    read_flag_on_trial();
    set_uptime(IOF_CONTACT_LIMIT_S - 1);
    iof_core_tick();
    CHECK(write_flag_set(ok_large, ok_large_len, 50) == IOF_BLE_LINK_SET_COMPLETE);
    CHECK(iof_ble_link_check_set(&link) == 0);
    set_uptime(IOF_CONTACT_LIMIT_S + 1);
    iof_core_tick();
    CHECK(iof_flag_is_on(IOF_FLAG_F00));
}

/* A set the core refuses may be anyone's, so it is no contact. */
static void a_flag_set_the_core_refuses_is_not_server_contact(void)
{
    new_device();
    uint8_t junk[] = {0x03, 1, 2, 3};

    read_flag_on_trial();
    set_uptime(IOF_CONTACT_LIMIT_S - 1);
    iof_core_tick();
    CHECK(iof_ble_link_flag_set_chunk(&link, junk, sizeof(junk)) == IOF_BLE_LINK_SET_COMPLETE);
    CHECK(iof_ble_link_check_set(&link) != 0);
    set_uptime(IOF_CONTACT_LIMIT_S + 1);
    iof_core_tick();
    CHECK(!iof_flag_is_on(IOF_FLAG_F00));
}

int main(int argc, char **argv)
{
    if (argc != 2)
        return 2;
    ok_large_len = read_vector(argv[1], "signed-flag-set/ok-large", ok_large, sizeof ok_large);
    CHECK(ok_large_len == 406);
    CHECK(read_vector(argv[1], "keys/key-1-public", key_1_point, sizeof key_1_point) == 65);

    flag_set_in_chunks_is_held();
    flag_set_in_one_chunk();
    flag_set_larger_than_receive_buffer_is_dropped();
    flag_set_of_exactly_the_buffer_is_taken();
    chunk_that_follows_no_first_chunk_is_refused();
    chunk_with_an_undefined_bit_drops_its_set();
    chunk_with_no_flags_byte_is_refused();
    first_chunk_drops_the_partial_set_before_it();
    chunk_while_core_checks_last_set_is_refused();
    set_the_core_refuses_is_reported_and_the_link_goes_on();
    first_message_of_a_contact_is_the_pending_report_in_chunks();
    report_in_large_chunks_comes_back_whole();
    first_message_with_nothing_pending_is_one_chunk_of_no_bytes();
    a_chunk_size_of_zero_sends_nothing();
    report_larger_than_the_report_buffer_is_not_taken();
    report_sent_later_needs_one_to_be_pending();
    report_waiting_for_an_answer_is_not_sent_again();
    delivered_ends_the_report();
    refused_leaves_the_report_pending_and_free_to_go_again();
    a_delivered_for_no_report_sent_delivers_nothing();
    an_opcode_the_link_does_not_know_is_refused();
    a_control_write_of_the_wrong_length_is_refused();
    disconnect_leaves_the_report_pending_for_the_next_contact();
    flag_reverts_without_contact();
    contact_opcode_is_server_contact();
    delivered_is_server_contact();
    refused_is_not_server_contact();
    a_flag_set_is_server_contact();
    a_flag_set_the_core_refuses_is_not_server_contact();
    iof_test_platform_free(port);
    return failures != 0;
}
