/* The bare metal layer on Linux, with no operating system (design/platforms.md;
 * IOF-148). The chip is the test platform's in-memory store with a signature check that
 * accepts every signature, so a test can send any set. It counts the signature checks
 * and the store writes, which docs/bare-metal.md states for each call. The tests run in
 * one main loop, in order, and the last one ends the process. */
#include <stdlib.h>
#include <string.h>

#include "check.h"
#include "flag_set_support.h"
#include "iof/baremetal.h"
#include "iof/test_platform.h"

static unsigned changes, readies;
static void (*on_report_ready)(void);

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag, (void)reason;
    changes++;
}

void iof_app_restart_pending(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag, (void)reason;
}

void iof_app_report_ready(void)
{
    readies++;
    if (on_report_ready != NULL)
        on_report_ready();
}

static struct iof_test_platform *test_platform;
static const struct iof_platform *test_interface;
static struct iof_chip chip;
static struct iof_platform platform;
static unsigned verifies, writes, watchdog_calls;

static int accept_signature(void *ctx, const uint8_t *key, const struct iof_part *parts,
                            size_t count, const uint8_t *signature)
{
    (void)ctx, (void)key, (void)parts, (void)count, (void)signature;
    verifies++;
    return 0;
}

static int counted_write(void *ctx, uint32_t id, const void *data, size_t len)
{
    writes++;
    return test_interface->store_write(ctx, id, data, len);
}

static int counted_delete(void *ctx, uint32_t id)
{
    writes++;
    return test_interface->store_delete(ctx, id);
}

/* The last test's chip function: the fatal error call must reach it and not return, so
 * it ends the process, with the result of every test before it. */
static void watchdog_reset(void *ctx)
{
    (void)ctx;
    watchdog_calls++;
    CHECK(watchdog_calls == 1);
    printf(failures == 0 ? "baremetal_test: ok\n" : "baremetal_test: failed\n");
    exit(failures != 0);
}

static void make_chip(void)
{
    const struct iof_platform *p = test_interface;
    chip = (struct iof_chip){
        .ctx = p->ctx,
        .store_read = p->store_read,
        .store_write = counted_write,
        .store_delete = counted_delete,
        .store_record_max = p->store_record_max,
        .verify_p256 = accept_signature,
        .retained = p->retained,
        .retained_len = p->retained_len,
        .reset_was_crash = p->reset_was_crash,
        .reset_handled = p->reset_handled,
        .watchdog_reset = watchdog_reset,
        .in_interrupt = p->in_interrupt,
    };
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

/* IOF-149: a chip missing a member is refused, and the layer then takes nothing. */
static void test_an_incomplete_chip_is_refused(void)
{
    static const uint8_t any[] = {1};
    struct iof_chip incomplete = chip;
    struct iof_platform zero;

    CHECK(iof_baremetal_deliver(any, 1) == IOF_ERR_CONFIG); /* no platform yet */
    iof_baremetal_poll(5000);                               /* and nothing to do */

    memset(&zero, 0, sizeof zero);
    memset(&platform, 0xff, sizeof platform);
    incomplete.watchdog_reset = NULL;
    CHECK(iof_baremetal_platform(&incomplete, &platform) == IOF_ERR_CONFIG);
    CHECK(memcmp(&platform, &zero, sizeof zero) == 0);
    CHECK(iof_baremetal_deliver(any, 1) == IOF_ERR_CONFIG);
}

/* uptime_s is the milliseconds since the first poll, in whole seconds, widened across the
 * wraps of the 32-bit count (IOF-92, IOF-93). A count that did not start at 0, such as a
 * computer's uptime, adds no time. */
static void test_uptime_counts_from_the_first_poll_across_wraps(void)
{
    CHECK(iof_baremetal_platform(&chip, &platform) == 0);
    CHECK(iof_platform_valid(&platform));
    CHECK(platform.uptime_s(platform.ctx) == 0);
    iof_baremetal_poll(4000000000u);
    CHECK(platform.uptime_s(platform.ctx) == 0);
    iof_baremetal_poll(4000001999u);
    CHECK(platform.uptime_s(platform.ctx) == 1);
    iof_baremetal_poll(3999999000u); /* 2^32 - 1000 ms after the first */
    CHECK(platform.uptime_s(platform.ctx) == 4294966);
    iof_baremetal_poll(4000000704u); /* 2^32 + 704 ms after the first */
    CHECK(platform.uptime_s(platform.ctx) == 4294968);
}

/* A delivered set waits for the main loop, which checks and applies it. The writes and
 * the signature check are those docs/bare-metal.md gives for the call. */
static void test_a_delivered_set_is_applied_by_the_next_poll(void)
{
    static uint8_t junk[IOF_RECEIVE_BUFFER_SIZE + 1];
    uint8_t message[128];
    size_t len = make_set(message, 10);

    /* Two pieces of IOF_SET_PIECE_SIZE (64) bytes. */
    CHECK(len > 64 && len <= 128);
    CHECK(iof_baremetal_deliver(message, 0) == IOF_ERR_CONFIG);
    CHECK(iof_baremetal_deliver(NULL, 1) == IOF_ERR_CONFIG);
    CHECK(iof_baremetal_deliver(junk, sizeof junk) == IOF_ERR_TOO_SMALL);

    verifies = writes = changes = 0;
    CHECK(iof_baremetal_deliver(message, len) == 0);
    memset(message, 0, sizeof message); /* the link may reuse its buffer at once */
    CHECK(iof_baremetal_deliver(junk, 1) == IOF_ERR_BUSY);
    CHECK(verifies == 0 && writes == 0 && changes == 0);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));

    iof_baremetal_poll(0);
    CHECK(changes == 1);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(verifies == 1);
    CHECK(writes == 4); /* two pieces, the commit record, one flag */

    writes = 0;
    iof_baremetal_poll(0); /* an idle pass does nothing */
    CHECK(verifies == 1 && writes == 0);
    CHECK(iof_baremetal_deliver(junk, 1) == 0); /* the buffer is free again */
    iof_baremetal_poll(0);
}

/* A poll from inside a firmware callback does nothing, so a callback that waits by
 * running the main loop's work does not check the same set again. */
static unsigned nested_polls;

static void poll_again(void)
{
    nested_polls++;
    iof_baremetal_poll(0);
}

static void test_a_poll_inside_a_poll_does_nothing(void)
{
    uint8_t message[128];
    size_t len = make_set(message, 11);

    CHECK(iof_baremetal_deliver(message, len) == 0);
    on_report_ready = poll_again;
    verifies = 0;
    iof_baremetal_poll(0);
    on_report_ready = NULL;
    CHECK(nested_polls == 1);
    CHECK(verifies == 1);
}

/* poll calls iof_core_tick once each IOF_BAREMETAL_TICK_S (10) seconds, and no more
 * often. The flag, on trial and read, reverts at the first tick past the contact limit
 * of 60 s (IOF-32). */
static void test_poll_ticks_the_core_at_the_interval(void)
{
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    iof_core_contact();
    changes = 0;
    writes = 0;
    iof_baremetal_poll(9000);
    CHECK(writes == 0); /* not yet an interval */
    iof_baremetal_poll(59000);
    CHECK(writes == 2); /* the count of time without contact, and the read */
    CHECK(changes == 0);
    iof_baremetal_poll(65000); /* past the limit, but 6 s after the last tick */
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    iof_baremetal_poll(69000);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(changes == 1);
}

static const uint8_t point[65] = {0x04};
static const struct iof_key key = {1, point};
static const struct iof_config config = {&platform, "d", "1.0.0", "r1", &key, 1};

/* An empty store, a started agent and new-filter on trial. */
static void start_a_trial(void)
{
    uint8_t message[128];
    size_t len = make_set(message, 1);

    iof_test_platform_free(test_platform);
    test_platform = iof_test_platform_new(256, IOF_RETAINED_BYTES(IOF_FLAG_COUNT));
    test_interface = iof_test_platform_interface(test_platform);
    make_chip();
    CHECK(iof_baremetal_platform(&chip, &platform) == 0);
    CHECK(iof_init(&config) == 0);
    CHECK(iof_baremetal_deliver(message, len) == 0);
    iof_baremetal_poll(0);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
}

/* The writes of server contact, of the firmware's verdicts, of a report and of a
 * restart. */
static void test_the_writes_of_the_other_calls(void)
{
    uint8_t report[256];
    size_t report_len;
    uint32_t sequence;

    writes = 0;
    iof_core_contact();
    CHECK(writes == 1); /* the saved count of time without contact is lowered */
    writes = 0;
    iof_core_contact();
    CHECK(writes == 0); /* it is already 0 */

    start_a_trial();
    writes = 0;
    CHECK(iof_core_report_take(report, sizeof report, &report_len, &sequence) == 0);
    CHECK(writes == 1); /* the boot's take number */
    writes = 0;
    iof_core_report_delivered(sequence);
    CHECK(writes == 3); /* the sequence number, the full report's version, one flag */
    writes = 0;
    iof_flag_confirm(IOF_FLAG_NEW_FILTER);
    CHECK(writes == 1);

    start_a_trial();
    writes = 0;
    iof_flag_fail(IOF_FLAG_NEW_FILTER);
    CHECK(writes == 2); /* the revert counter and the flag */

    /* A restart: the held set is checked once, and nothing is written. */
    CHECK(iof_baremetal_platform(&chip, &platform) == 0);
    verifies = writes = 0;
    CHECK(iof_init(&config) == 0);
    CHECK(verifies == 1 && writes == 0);
}

/* The last test: the fatal error call asks the chip's watchdog and does not return. */
static void test_the_fatal_error_call_asks_the_watchdog(void)
{
    iof_baremetal_record_fatal();
    CHECK(false); /* not reached */
}

int main(void)
{
    test_platform = iof_test_platform_new(256, IOF_RETAINED_BYTES(IOF_FLAG_COUNT));
    CHECK(test_platform != NULL);
    test_interface = iof_test_platform_interface(test_platform);
    make_chip();

    test_an_incomplete_chip_is_refused();
    test_uptime_counts_from_the_first_poll_across_wraps();
    CHECK(iof_baremetal_platform(&chip, &platform) == 0); /* the clock starts again */
    CHECK(iof_init(&config) == 0);
    test_a_delivered_set_is_applied_by_the_next_poll();
    test_a_poll_inside_a_poll_does_nothing();
    test_poll_ticks_the_core_at_the_interval();
    test_the_writes_of_the_other_calls();
    test_the_fatal_error_call_asks_the_watchdog();
    return 2;
}
