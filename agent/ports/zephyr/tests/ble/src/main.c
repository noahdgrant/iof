/* The BLE transport's rules without a radio (design/ble.md; IOF-83), against the real
 * agent core on native_sim: the chunks of a flag set and of a report, the control
 * opcodes, and server contact. The core's own tests are unchanged. */
#include <errno.h>
#include <string.h>

#include <zephyr/kernel.h>
#include <zephyr/storage/flash_map.h>
#include <zephyr/ztest.h>

#include "iof/ble_link.h"
#include "iof/ble.h"
#include "iof/core.h"
#include "iof/iof.h"
#include "iof/zephyr.h"

#define WAIT K_SECONDS(10)

/* The shared vector protocol/vectors/signed-flag-set/ok-large: 406 bytes for device dev-1,
 * signed with key 1, that turns on thirty flags. */
static const uint8_t ok_large[] = {
#include "ok-large.inc"
};
static const uint8_t key_1[] = {
#include "key-1-public.inc"
};
static const struct iof_key key = {.id = 1, .point = key_1};

static struct iof_platform platform;
static const struct iof_config config = {
	.platform = &platform,
	.device_id = "dev-1",
	.firmware_version = "1.0.0",
	.hardware_revision = "r1",
	.keys = &key,
	.key_count = 1,
};

static uint32_t fake_uptime;

static uint32_t uptime_s(void *ctx)
{
	ARG_UNUSED(ctx);
	return fake_uptime;
}

static bool no_crash(void *ctx)
{
	ARG_UNUSED(ctx);
	return false;
}

static void crash_handled(void *ctx)
{
	ARG_UNUSED(ctx);
}

static K_SEM_DEFINE(report_ready, 0, 1);

void iof_app_report_ready(void)
{
	k_sem_give(&report_ready);
}

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
	ARG_UNUSED(flag);
	ARG_UNUSED(reason);
}

static uint8_t set_buffer[512];
static uint8_t report_buffer[256];
static struct iof_ble_link link;

/* Each test starts the agent on an empty store, with a full report pending, as on a
 * device's first start. */
static void before(void *fixture)
{
	const struct flash_area *area;

	ARG_UNUSED(fixture);
	zassert_ok(flash_area_open(DT_FIXED_PARTITION_ID(DT_CHOSEN(iof_partition)), &area));
	zassert_ok(flash_area_erase(area, 0, area->fa_size));
	flash_area_close(area);

	zassert_equal(iof_zephyr_platform(&platform), -ENOTSUP);
	platform.reset_was_crash = no_crash;
	platform.reset_handled = crash_handled;
	platform.uptime_s = uptime_s;
	fake_uptime = 0;
	zassert_ok(iof_init(&config));
	k_sem_reset(&report_ready);
	iof_ble_link_init(&link, set_buffer, sizeof(set_buffer), report_buffer,
			  sizeof(report_buffer));
}

ZTEST_SUITE(iof_ble, NULL, NULL, before, NULL, NULL);

/* Writes `message` to Flag Set in chunks of `payload` bytes of message, as a gateway
 * does, and returns what the last chunk returned. */
static int write_flag_set(const uint8_t *message, size_t len, size_t payload)
{
	uint8_t chunk[64];
	size_t sent = 0;
	int rc = 0;

	zassert_true(payload + 1 <= sizeof(chunk));
	do {
		size_t piece = MIN(len - sent, payload);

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
	zassert_ok(iof_core_receive(ok_large, sizeof(ok_large)));
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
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

		zassert_equal(chunk[0] & 0x01, first ? 0x01 : 0, "first bit on chunk %zu", *chunks);
		memcpy(&out[len], &chunk[1], n - 1);
		len += n - 1;
		(*chunks)++;
		if (last) {
			zassert_equal(iof_ble_link_next_chunk(&link, chunk, payload), 0);
			break;
		}
		zassert_equal(chunk[0] & ~0x01, 0, "a middle chunk sets no other bit");
		zassert_equal(n, payload + 1, "a chunk but the last is full");
	}
	return len;
}

/* Flag sets */

ZTEST(iof_ble, test_flag_set_in_chunks_is_held)
{
	zassert_equal(write_flag_set(ok_large, sizeof(ok_large), 50), IOF_BLE_LINK_SET_COMPLETE);
	zassert_false(iof_flag_is_on(IOF_FLAG_F00), "nothing changes before the set is whole");
	zassert_ok(iof_ble_link_check_set(&link));
	zassert_ok(k_sem_take(&report_ready, WAIT));
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
	zassert_true(iof_flag_is_on(IOF_FLAG_F29));
}

ZTEST(iof_ble, test_flag_set_in_one_chunk)
{
	uint8_t tiny[] = {0x03, 1, 2, 3};

	zassert_equal(iof_ble_link_flag_set_chunk(&link, tiny, sizeof(tiny)),
		      IOF_BLE_LINK_SET_COMPLETE);
	zassert_equal(link.set_len, 3);
}

ZTEST(iof_ble, test_flag_set_larger_than_receive_buffer_is_dropped)
{
	static const uint8_t too_large[513];

	/* 513 bytes in chunks of 60: the buffer fills before the last chunk. */
	zassert_equal(write_flag_set(too_large, sizeof(too_large), 60), IOF_BLE_LINK_ERR_INVALID);
	zassert_false(iof_flag_is_on(IOF_FLAG_F00));
	/* The next set starts clean. */
	zassert_equal(write_flag_set(ok_large, sizeof(ok_large), 50), IOF_BLE_LINK_SET_COMPLETE);
}

ZTEST(iof_ble, test_flag_set_of_exactly_the_buffer_is_taken)
{
	static const uint8_t exact[512];

	zassert_equal(write_flag_set(exact, sizeof(exact), 60), IOF_BLE_LINK_SET_COMPLETE);
	zassert_equal(link.set_len, 512);
}

ZTEST(iof_ble, test_chunk_that_follows_no_first_chunk_is_refused)
{
	uint8_t orphan[] = {0x02, 1};

	zassert_equal(iof_ble_link_flag_set_chunk(&link, orphan, sizeof(orphan)),
		      IOF_BLE_LINK_ERR_INVALID);
	/* A last chunk after a whole set is an orphan too. */
	uint8_t whole[] = {0x03, 1};
	zassert_equal(iof_ble_link_flag_set_chunk(&link, whole, sizeof(whole)),
		      IOF_BLE_LINK_SET_COMPLETE);
	zassert_not_equal(iof_ble_link_check_set(&link), 0);
	zassert_equal(iof_ble_link_flag_set_chunk(&link, orphan, sizeof(orphan)),
		      IOF_BLE_LINK_ERR_INVALID);
}

ZTEST(iof_ble, test_chunk_with_an_undefined_bit_drops_its_set)
{
	uint8_t first[] = {0x01, 1};
	uint8_t bad[] = {0x04, 2};
	uint8_t last[] = {0x02, 3};

	zassert_ok(iof_ble_link_flag_set_chunk(&link, first, sizeof(first)));
	zassert_equal(iof_ble_link_flag_set_chunk(&link, bad, sizeof(bad)),
		      IOF_BLE_LINK_ERR_INVALID);
	zassert_equal(iof_ble_link_flag_set_chunk(&link, last, sizeof(last)),
		      IOF_BLE_LINK_ERR_INVALID);
}

ZTEST(iof_ble, test_chunk_with_no_flags_byte_is_refused)
{
	zassert_equal(iof_ble_link_flag_set_chunk(&link, (uint8_t[]){0}, 0),
		      IOF_BLE_LINK_ERR_INVALID);
}

ZTEST(iof_ble, test_first_chunk_drops_the_partial_set_before_it)
{
	uint8_t first[] = {0x01, 1, 1};
	uint8_t again[] = {0x03, 9};

	zassert_ok(iof_ble_link_flag_set_chunk(&link, first, sizeof(first)));
	zassert_equal(iof_ble_link_flag_set_chunk(&link, again, sizeof(again)),
		      IOF_BLE_LINK_SET_COMPLETE);
	zassert_equal(link.set_len, 1);
}

ZTEST(iof_ble, test_chunk_while_core_checks_last_set_is_refused)
{
	uint8_t whole[] = {0x03, 1};

	zassert_equal(iof_ble_link_flag_set_chunk(&link, whole, sizeof(whole)),
		      IOF_BLE_LINK_SET_COMPLETE);
	zassert_equal(iof_ble_link_flag_set_chunk(&link, whole, sizeof(whole)),
		      IOF_BLE_LINK_ERR_BUSY);
	zassert_not_equal(iof_ble_link_check_set(&link), 0);
	zassert_equal(iof_ble_link_flag_set_chunk(&link, whole, sizeof(whole)),
		      IOF_BLE_LINK_SET_COMPLETE);
}

ZTEST(iof_ble, test_set_the_core_refuses_is_reported_and_the_link_goes_on)
{
	uint8_t junk[] = {0x03, 1, 2, 3};

	zassert_equal(iof_ble_link_flag_set_chunk(&link, junk, sizeof(junk)),
		      IOF_BLE_LINK_SET_COMPLETE);
	zassert_not_equal(iof_ble_link_check_set(&link), 0, "the core gives the reason it refused");
	zassert_false(iof_flag_is_on(IOF_FLAG_F00));
	zassert_equal(write_flag_set(ok_large, sizeof(ok_large), 50), IOF_BLE_LINK_SET_COMPLETE);
}

/* Reports */

ZTEST(iof_ble, test_first_message_of_a_contact_is_the_pending_report_in_chunks)
{
	uint8_t pending[256];
	uint8_t sent[256];
	size_t len;
	uint32_t sequence;
	size_t chunks;

	zassert_ok(iof_core_report_take(pending, sizeof(pending), &len, &sequence));
	zassert_ok(iof_ble_link_begin_check_in(&link));
	zassert_equal(read_message(sent, 20, &chunks), len);
	zassert_mem_equal(sent, pending, len);
	zassert_equal(chunks, (len + 19) / 20, "%zu bytes in chunks of 20", len);
	zassert_true(chunks > 1, "a full report spans chunks");
}

ZTEST(iof_ble, test_report_in_large_chunks_comes_back_whole)
{
	uint8_t pending[256];
	uint8_t sent[256];
	size_t len;
	uint32_t sequence;
	size_t chunks;

	zassert_ok(iof_core_report_take(pending, sizeof(pending), &len, &sequence));
	zassert_ok(iof_ble_link_begin_check_in(&link));
	zassert_equal(read_message(sent, 63, &chunks), len);
	zassert_equal(chunks, (len + 62) / 63);
	zassert_equal(read_message(sent, 62, &chunks), 0, "nothing is left");
}

ZTEST(iof_ble, test_first_message_with_nothing_pending_is_one_chunk_of_no_bytes)
{
	uint8_t chunk[8];

	zassert_ok(iof_ble_link_begin_check_in(&link));
	zassert_ok(control(IOF_BLE_CONTROL_DELIVERED));
	zassert_ok(iof_ble_link_begin_check_in(&link));
	zassert_equal(iof_ble_link_next_chunk(&link, chunk, 4), 1);
	zassert_equal(chunk[0], 0x03, "first and last, no bytes");
	zassert_equal(iof_ble_link_next_chunk(&link, chunk, 4), 0);
	zassert_false(link.in_flight, "an empty message waits for no answer");
}

ZTEST(iof_ble, test_a_chunk_size_of_zero_sends_nothing)
{
	uint8_t chunk[8];

	zassert_ok(iof_ble_link_begin_check_in(&link));
	zassert_equal(iof_ble_link_next_chunk(&link, chunk, 0), 0);
}

ZTEST(iof_ble, test_report_larger_than_the_report_buffer_is_not_taken)
{
	static uint8_t small[8];

	iof_ble_link_init(&link, set_buffer, sizeof(set_buffer), small, sizeof(small));
	zassert_equal(iof_ble_link_begin_check_in(&link), IOF_ERR_TOO_SMALL);
	zassert_equal(iof_ble_link_begin_report(&link), IOF_ERR_TOO_SMALL);
	uint8_t chunk[8];

	zassert_equal(iof_ble_link_next_chunk(&link, chunk, 4), 0);
}

ZTEST(iof_ble, test_report_sent_later_needs_one_to_be_pending)
{
	zassert_ok(iof_ble_link_begin_report(&link));
	zassert_ok(control(IOF_BLE_CONTROL_DELIVERED));
	zassert_equal(iof_ble_link_begin_report(&link), IOF_ERR_NO_REPORT);
}

ZTEST(iof_ble, test_report_waiting_for_an_answer_is_not_sent_again)
{
	zassert_ok(iof_ble_link_begin_report(&link));
	zassert_equal(iof_ble_link_begin_report(&link), IOF_ERR_BUSY);
}

/* Control opcodes */

ZTEST(iof_ble, test_delivered_ends_the_report)
{
	uint8_t pending[256];
	size_t len;
	uint32_t sequence;

	zassert_ok(iof_ble_link_begin_report(&link));
	zassert_ok(control(IOF_BLE_CONTROL_DELIVERED));
	zassert_equal(iof_core_report_take(pending, sizeof(pending), &len, &sequence),
		      IOF_ERR_NO_REPORT);
	zassert_false(link.in_flight);
}

ZTEST(iof_ble, test_refused_leaves_the_report_pending_and_free_to_go_again)
{
	uint8_t pending[256];
	size_t len;
	uint32_t sequence;

	zassert_ok(iof_ble_link_begin_report(&link));
	zassert_ok(control(IOF_BLE_CONTROL_REFUSED));
	zassert_ok(iof_core_report_take(pending, sizeof(pending), &len, &sequence));
	zassert_ok(iof_ble_link_begin_report(&link));
}

ZTEST(iof_ble, test_a_delivered_for_no_report_sent_delivers_nothing)
{
	uint8_t pending[256];
	size_t len;
	uint32_t sequence;

	zassert_ok(control(IOF_BLE_CONTROL_DELIVERED));
	zassert_ok(iof_core_report_take(pending, sizeof(pending), &len, &sequence));
}

ZTEST(iof_ble, test_an_opcode_the_link_does_not_know_is_refused)
{
	zassert_equal(control(0), IOF_BLE_LINK_ERR_INVALID);
	zassert_equal(control(4), IOF_BLE_LINK_ERR_INVALID);
	zassert_equal(control(0xff), IOF_BLE_LINK_ERR_INVALID);
}

ZTEST(iof_ble, test_a_control_write_of_the_wrong_length_is_refused)
{
	uint8_t two[] = {IOF_BLE_CONTROL_CONTACT, 0};

	zassert_equal(iof_ble_link_control(&link, two, sizeof(two)), IOF_BLE_LINK_ERR_INVALID);
	zassert_equal(iof_ble_link_control(&link, two, 0), IOF_BLE_LINK_ERR_INVALID);
}

ZTEST(iof_ble, test_disconnect_leaves_the_report_pending_for_the_next_contact)
{
	uint8_t pending[256];
	size_t len;
	uint32_t sequence;

	zassert_ok(iof_ble_link_begin_report(&link));
	iof_ble_link_disconnected(&link);
	zassert_ok(iof_core_report_take(pending, sizeof(pending), &len, &sequence));
	zassert_ok(iof_ble_link_begin_check_in(&link));
	zassert_true(link.in_flight);
}

/* Server contact */

ZTEST(iof_ble, test_flag_reverts_without_contact)
{
	read_flag_on_trial();
	fake_uptime = CONFIG_IOF_CONTACT_LIMIT_S + 1;
	iof_core_tick();
	zassert_false(iof_flag_is_on(IOF_FLAG_F00));
}

ZTEST(iof_ble, test_contact_opcode_is_server_contact)
{
	read_flag_on_trial();
	fake_uptime = CONFIG_IOF_CONTACT_LIMIT_S - 1;
	iof_core_tick();
	zassert_ok(control(IOF_BLE_CONTROL_CONTACT));
	fake_uptime = CONFIG_IOF_CONTACT_LIMIT_S + 1;
	iof_core_tick();
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
}

ZTEST(iof_ble, test_delivered_is_server_contact)
{
	read_flag_on_trial();
	zassert_ok(iof_ble_link_begin_report(&link));
	fake_uptime = CONFIG_IOF_CONTACT_LIMIT_S - 1;
	iof_core_tick();
	zassert_ok(control(IOF_BLE_CONTROL_DELIVERED));
	fake_uptime = CONFIG_IOF_CONTACT_LIMIT_S + 1;
	iof_core_tick();
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
}

ZTEST(iof_ble, test_refused_is_not_server_contact)
{
	read_flag_on_trial();
	zassert_ok(iof_ble_link_begin_report(&link));
	fake_uptime = CONFIG_IOF_CONTACT_LIMIT_S - 1;
	iof_core_tick();
	zassert_ok(control(IOF_BLE_CONTROL_REFUSED));
	fake_uptime = CONFIG_IOF_CONTACT_LIMIT_S + 1;
	iof_core_tick();
	zassert_false(iof_flag_is_on(IOF_FLAG_F00));
}

ZTEST(iof_ble, test_a_flag_set_is_server_contact)
{
	read_flag_on_trial();
	fake_uptime = CONFIG_IOF_CONTACT_LIMIT_S - 1;
	iof_core_tick();
	zassert_equal(write_flag_set(ok_large, sizeof(ok_large), 50), IOF_BLE_LINK_SET_COMPLETE);
	zassert_ok(iof_ble_link_check_set(&link));
	fake_uptime = CONFIG_IOF_CONTACT_LIMIT_S + 1;
	iof_core_tick();
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
}

/* A set the core refuses may be anyone's, so it is no contact. */
ZTEST(iof_ble, test_a_flag_set_the_core_refuses_is_not_server_contact)
{
	uint8_t junk[] = {0x03, 1, 2, 3};

	read_flag_on_trial();
	fake_uptime = CONFIG_IOF_CONTACT_LIMIT_S - 1;
	iof_core_tick();
	zassert_equal(iof_ble_link_flag_set_chunk(&link, junk, sizeof(junk)),
		      IOF_BLE_LINK_SET_COMPLETE);
	zassert_not_equal(iof_ble_link_check_set(&link), 0);
	fake_uptime = CONFIG_IOF_CONTACT_LIMIT_S + 1;
	iof_core_tick();
	zassert_false(iof_flag_is_on(IOF_FLAG_F00));
}

/* The transport's setup */

ZTEST(iof_ble, test_init_takes_a_device_id_of_one_to_255_bytes)
{
	char longest[256];

	memset(longest, 'x', 255);
	longest[255] = '\0';
	zassert_equal(iof_ble_init(NULL), -EINVAL);
	zassert_equal(iof_ble_init(""), -EINVAL);
	zassert_ok(iof_ble_init(longest));
	longest[255] = 'x';
	zassert_equal(iof_ble_init("dev-1"), 0);
}

ZTEST(iof_ble, test_report_send_with_no_gateway_is_refused)
{
	zassert_equal(iof_ble_report_send(), IOF_ERR_SEND);
}
