/* The ThreadX layer and transport on ThreadX's Linux port (design/platforms.md;
 * IOF-147). The chip is the test platform's in-memory store with a signature check that
 * accepts every signature, so a test can send any set. The tests run in one thread on
 * the scheduler, in order: the transport is started once and runs until the process
 * exits, and the last test ends it. */
#include <stdlib.h>
#include <string.h>

#include "tx_api.h"

#include "check.h"
#include "flag_set_support.h"
#include "iof/test_platform.h"
#include "iof/threadx.h"

#define TICKS(seconds) ((ULONG)(seconds) * TX_TIMER_TICKS_PER_SECOND)
#define TEST_PRIORITY 10
#define STACK_BYTES 16384

/* Events the test waits on, so it never sleeps to see something happen. */
static TX_SEMAPHORE changed, ready, timer_ran;
static enum iof_flag changed_flag;
static enum iof_reason changed_reason;
static TX_THREAD *changed_on;
static TX_THREAD test_thread;

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    changed_flag = flag;
    changed_reason = reason;
    changed_on = tx_thread_identify();
    (void)tx_semaphore_put(&changed);
}

void iof_app_restart_pending(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag, (void)reason;
}

void iof_app_report_ready(void) { (void)tx_semaphore_put(&ready); }

/* Waits for an event; the timeout only ends a test that would hang. */
static bool happened(TX_SEMAPHORE *event)
{
    return tx_semaphore_get(event, TICKS(10)) == TX_SUCCESS;
}

static void forget(TX_SEMAPHORE *event)
{
    while (tx_semaphore_get(event, TX_NO_WAIT) == TX_SUCCESS) {
    }
}

/* Drops the test below the transport's thread, which then runs until it waits again,
 * and restores the test's priority. */
static void let_the_transport_wait(void)
{
    UINT mine, ignored;

    CHECK(tx_thread_priority_change(&test_thread, TEST_PRIORITY + 5, &mine) == TX_SUCCESS);
    CHECK(tx_thread_priority_change(&test_thread, mine, &ignored) == TX_SUCCESS);
}

static struct iof_test_platform *test_platform;
static unsigned watchdog_calls;

static int accept_signature(void *ctx, const uint8_t *key, const struct iof_part *parts,
                            size_t count, const uint8_t *signature)
{
    (void)ctx, (void)key, (void)parts, (void)count, (void)signature;
    return 0;
}

/* The last test's chip function: the fatal error handler must reach it and not return,
 * so it ends the process, with the result of every test before it. */
static void watchdog_reset(void *ctx)
{
    (void)ctx;
    watchdog_calls++;
    CHECK(watchdog_calls == 1);
    /* Interrupts were already off when the handler called this. */
    CHECK(tx_interrupt_control(TX_INT_DISABLE) == TX_INT_DISABLE);
    printf(failures == 0 ? "threadx_test: ok\n" : "threadx_test: failed\n");
    exit(failures != 0);
}

static struct iof_chip chip;
static struct iof_platform platform;

static void make_chip(void)
{
    const struct iof_platform *p = iof_test_platform_interface(test_platform);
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
}

static bool zeroed(const struct iof_platform *p)
{
    struct iof_platform zero;
    memset(&zero, 0, sizeof zero);
    return memcmp(p, &zero, sizeof zero) == 0;
}

/* IOF-149: a chip missing a member is refused and the platform left zeroed. */
static void test_an_incomplete_chip_is_refused(void)
{
    struct iof_chip incomplete = chip;
    memset(&platform, 0xff, sizeof platform);
    incomplete.watchdog_reset = NULL;
    CHECK(iof_threadx_platform(&incomplete, &platform) == IOF_ERR_CONFIG);
    CHECK(zeroed(&platform));
}

static int rc_in_timer;

static void make_platform_in_a_timer(ULONG arg)
{
    (void)arg;
    memset(&platform, 0xff, sizeof platform);
    rc_in_timer = iof_threadx_platform(&chip, &platform);
    (void)tx_semaphore_put(&timer_ran);
}

/* ThreadX makes no mutex from a timer, so there is no platform without a lock. This
 * runs before the first platform is made. */
static void test_a_platform_without_its_lock_is_refused(void)
{
    static TX_TIMER timer;
    static CHAR name[] = "in-timer";

    CHECK(tx_timer_create(&timer, name, make_platform_in_a_timer, 0, 1, 0, TX_AUTO_ACTIVATE) ==
          TX_SUCCESS);
    CHECK(happened(&timer_ran));
    CHECK(rc_in_timer == IOF_ERR_CONFIG);
    CHECK(zeroed(&platform));
}

/* The lock is recursive and excludes another thread until it is released as often as it
 * was taken. The helper outranks the test, so it runs the moment it can. */
static volatile bool helper_held_lock;

static void helper(ULONG arg)
{
    (void)arg;
    platform.lock(platform.ctx);
    helper_held_lock = true;
    platform.unlock(platform.ctx);
}

static void test_the_lock_is_recursive_and_excludes_threads(void)
{
    static TX_THREAD thread;
    static ULONG stack[STACK_BYTES / sizeof(ULONG)];
    static CHAR name[] = "helper";

    platform.lock(platform.ctx);
    platform.lock(platform.ctx);
    CHECK(tx_thread_create(&thread, name, helper, 0, stack, sizeof stack, TEST_PRIORITY - 1,
                           TEST_PRIORITY - 1, TX_NO_TIME_SLICE, TX_AUTO_START) == TX_SUCCESS);
    CHECK(!helper_held_lock);
    platform.unlock(platform.ctx);
    CHECK(!helper_held_lock);
    platform.unlock(platform.ctx);
    CHECK(helper_held_lock);
}

/* uptime_s counts whole seconds of ticks, and the 32-bit tick count wraps (IOF-92,
 * IOF-93). The clock is set here, near its end. */
static void test_uptime_counts_seconds_across_tick_wraps(void)
{
    /* Binding again starts the count of wraps again, and keeps the lock. */
    tx_time_set(0);
    CHECK(iof_threadx_platform(&chip, &platform) == 0);
    CHECK(platform.uptime_s(platform.ctx) == 0);
    tx_time_set(TICKS(7));
    CHECK(platform.uptime_s(platform.ctx) == 7);
    tx_time_set(4294967295u);
    CHECK(platform.uptime_s(platform.ctx) == 4294967295u / TX_TIMER_TICKS_PER_SECOND);
    tx_time_set(TICKS(1000));
    /* (2^32 + 100000) / 100 */
    CHECK(platform.uptime_s(platform.ctx) == 42950672u);
    tx_time_set(0);
    CHECK(iof_threadx_platform(&chip, &platform) == 0);
}

static uint8_t sent[IOF_THREADX_REPORT_SIZE];
static size_t sent_len;
static int send_result;
static int send_during_send;

static int send_report(void *ctx, const uint8_t *report, size_t len)
{
    (void)ctx;
    memcpy(sent, report, len);
    sent_len = len;
    send_during_send = iof_threadx_report_send();
    return send_result;
}

static const struct iof_threadx_link link_to_server = {NULL, send_report};

/* Before the transport starts, and starting it with no link or at a priority ThreadX
 * has not got, do nothing. */
static void test_the_transport_needs_a_link_and_a_start(void)
{
    static const uint8_t any[] = {1};
    static const struct iof_threadx_link no_send = {NULL, NULL};

    CHECK(iof_threadx_deliver(any, 1) == IOF_ERR_CONFIG);
    CHECK(iof_threadx_report_send() == IOF_ERR_CONFIG);
    CHECK(iof_threadx_transport_start(1, NULL) == IOF_ERR_CONFIG);
    CHECK(iof_threadx_transport_start(1, &no_send) == IOF_ERR_CONFIG);
    CHECK(iof_threadx_transport_start(TX_MAX_PRIORITIES, &link_to_server) == IOF_ERR_CONFIG);
    CHECK(iof_threadx_deliver(any, 1) == IOF_ERR_CONFIG);
}

/* A set delivered by the link reaches the core on the transport's thread (IOF-83). */
static void test_a_set_is_applied_on_the_transport_thread(void)
{
    /* Set 10 for device "d", listing new-filter. */
    static const uint8_t payload[] = {0xa5, 0x00, 0x82, 0x01, 0x00, 0x01, 0x61, 0x64,
                                      0x02, 0x0a, 0x03, 0x81, 0xa1, 0x00, 0x6a, 'n',
                                      'e',  'w',  '-',  'f',  'i',  'l',  't',  'e',
                                      'r',  0x04, 0x80};
    uint8_t message[128];
    size_t len = cose_wrap(message, esp256_kid_1, sizeof esp256_kid_1, payload, sizeof payload);

    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(iof_threadx_deliver(message, len) == 0);
    memset(message, 0, sizeof message); /* the transport has its own copy */
    CHECK(happened(&changed));
    CHECK(happened(&ready)); /* the change is waiting to be reported */
    CHECK(changed_flag == IOF_FLAG_NEW_FILTER && changed_reason == IOF_REASON_CHANGE);
    CHECK(changed_on != &test_thread);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));
}

/* The thread counts time with no set to check, so a flag read on trial reverts once the
 * contact limit of 60 seconds has passed (IOF-32). */
static void test_the_thread_counts_time_without_contact(void)
{
    let_the_transport_wait(); /* so only its interval wakes it */
    forget(&changed);
    tx_time_set(tx_time_get() + TICKS(61));
    CHECK(happened(&changed));
    CHECK(changed_flag == IOF_FLAG_NEW_FILTER && changed_reason == IOF_REASON_REVERT);
    CHECK(changed_on != &test_thread);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
}

/* A set is refused to the link when it is too large for the receive buffer, and while
 * the one before it waits; the test outranks the transport's thread, so it waits. */
static void test_a_set_is_refused_to_the_link_when_it_cannot_wait(void)
{
    static uint8_t junk[IOF_RECEIVE_BUFFER_SIZE + 1];

    forget(&ready);
    CHECK(iof_threadx_deliver(junk, 0) == IOF_ERR_CONFIG);
    CHECK(iof_threadx_deliver(NULL, 1) == IOF_ERR_CONFIG);
    CHECK(iof_threadx_deliver(junk, sizeof junk) == IOF_ERR_TOO_SMALL);
    CHECK(iof_threadx_deliver(junk, IOF_RECEIVE_BUFFER_SIZE) == 0);
    CHECK(iof_threadx_deliver(junk, 1) == IOF_ERR_BUSY);
    /* The core refuses the junk as a malformed set, and says so in a report. */
    CHECK(happened(&ready));
    let_the_transport_wait(); /* it has finished with the set */
    CHECK(iof_threadx_deliver(junk, 1) == 0);
    CHECK(happened(&ready));
}

/* A report is sent when the firmware says, stays pending when the link fails, and is
 * delivered when it succeeds (IOF-101, IOF-19). */
static void test_a_report_stays_pending_until_the_link_takes_it(void)
{
    uint8_t first[IOF_THREADX_REPORT_SIZE];

    CHECK(iof_threadx_transport_start(1, &link_to_server) == IOF_ERR_CONFIG); /* started */
    send_result = -1;
    CHECK(iof_threadx_report_send() == IOF_ERR_SEND);
    CHECK(sent_len > 0);
    CHECK(send_during_send == IOF_ERR_BUSY); /* one send at a time */
    memcpy(first, sent, sent_len);
    size_t first_len = sent_len;

    send_result = 0;
    CHECK(iof_threadx_report_send() == 0);
    CHECK(sent_len == first_len && memcmp(sent, first, first_len) == 0);

    sent_len = 0;
    CHECK(iof_threadx_report_send() == IOF_ERR_NO_REPORT);
    CHECK(sent_len == 0);
}

/* The last test: the fatal error handler asks the chip's watchdog and does not return. */
static void test_the_fatal_error_handler_asks_the_watchdog(void)
{
    iof_threadx_record_fatal();
    CHECK(false); /* not reached */
}

static void test_main(ULONG arg)
{
    (void)arg;
    static const uint8_t point[65] = {0x04};
    static const struct iof_key key = {1, point};
    struct iof_config config = {&platform, "d", "1.0.0", "r1", &key, 1};
    UINT old;

    test_platform = iof_test_platform_new(256, IOF_RETAINED_BYTES(IOF_FLAG_COUNT));
    CHECK(test_platform != NULL);
    make_chip();

    test_an_incomplete_chip_is_refused();
    test_a_platform_without_its_lock_is_refused();
    CHECK(iof_threadx_platform(&chip, &platform) == 0);
    CHECK(iof_platform_valid(&platform));
    test_the_lock_is_recursive_and_excludes_threads();
    test_uptime_counts_seconds_across_tick_wraps();
    test_the_transport_needs_a_link_and_a_start();

    CHECK(iof_init(&config) == 0);
    forget(&ready); /* the first report, due at first start */
    CHECK(iof_threadx_transport_start(TEST_PRIORITY + 1, &link_to_server) == 0);
    test_a_set_is_applied_on_the_transport_thread();
    test_the_thread_counts_time_without_contact();
    /* From here the test outranks the transport's thread until it waits on an event. */
    CHECK(tx_thread_priority_change(&test_thread, TEST_PRIORITY - 5, &old) == TX_SUCCESS);
    test_a_set_is_refused_to_the_link_when_it_cannot_wait();
    test_a_report_stays_pending_until_the_link_takes_it();
    test_the_fatal_error_handler_asks_the_watchdog();
}

void tx_application_define(void *first_unused_memory)
{
    static ULONG stack[STACK_BYTES / sizeof(ULONG)];
    static CHAR test_name[] = "test", changed_name[] = "changed", ready_name[] = "ready",
                timer_name[] = "timer";

    (void)first_unused_memory;
    (void)tx_semaphore_create(&changed, changed_name, 0);
    (void)tx_semaphore_create(&ready, ready_name, 0);
    (void)tx_semaphore_create(&timer_ran, timer_name, 0);
    (void)tx_thread_create(&test_thread, test_name, test_main, 0, stack, sizeof stack,
                           TEST_PRIORITY, TEST_PRIORITY, TX_NO_TIME_SLICE, TX_AUTO_START);
}

int main(void)
{
    /* A test that fails and hangs must still have said why. */
    setvbuf(stdout, NULL, _IONBF, 0);
    tx_kernel_enter();
    return 2; /* the kernel never returns */
}
