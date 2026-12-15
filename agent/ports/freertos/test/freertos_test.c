/* The FreeRTOS layer and task on FreeRTOS's POSIX port (design/platforms.md;
 * IOF-60). The chip is the test platform's in-memory store with a signature check that
 * accepts every signature, so a test can send any set. The tests run in one task on the
 * scheduler, in order: the FreeRTOS task is started once and runs until the process exits,
 * and the last test ends it. */
#include <stdlib.h>
#include <string.h>

#include "FreeRTOS.h"
#include "semphr.h"
#include "task.h"

#include "check.h"
#include "flag_set_support.h"
#include "iof/freertos.h"
#include "iof/freertos_task.h"
#include "iof/test_platform.h"
#include "ticks.h"

/* Events the test waits on, so it never sleeps to see something happen. */
static SemaphoreHandle_t changed, ready;
static enum iof_flag changed_flag;
static enum iof_reason changed_reason;
static TaskHandle_t changed_on;
static TaskHandle_t test_handle;

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    changed_flag = flag;
    changed_reason = reason;
    changed_on = xTaskGetCurrentTaskHandle();
    (void)xSemaphoreGive(changed);
}

void iof_app_restart_pending(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag, (void)reason;
}

void iof_app_report_ready(void) { (void)xSemaphoreGive(ready); }

/* Waits for an event; the timeout only ends a test that would hang. */
static bool happened(SemaphoreHandle_t event)
{
    return xSemaphoreTake(event, 10 * configTICK_RATE_HZ) == pdTRUE;
}

static struct iof_test_platform *test_platform;
static unsigned watchdog_calls;
static bool interrupts_were_off;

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
    /* A task that stopped interrupts can't be preempted, so no other task runs now. */
    interrupts_were_off = xTaskGetSchedulerState() == taskSCHEDULER_RUNNING;
    CHECK(watchdog_calls == 1);
    CHECK(interrupts_were_off);
    printf(failures == 0 ? "freertos_test: ok\n" : "freertos_test: failed\n");
    exit(failures != 0);
}

static struct iof_chip chip;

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

/* IOF-149: a chip missing a member is refused and the platform left zeroed. */
static void test_an_incomplete_chip_is_refused(struct iof_platform *platform)
{
    struct iof_chip incomplete = chip;
    struct iof_platform zero;
    memset(&zero, 0, sizeof zero);
    memset(platform, 0xff, sizeof *platform);
    incomplete.watchdog_reset = NULL;
    CHECK(iof_freertos_platform(&incomplete, platform) == IOF_ERR_CONFIG);
    CHECK(memcmp(platform, &zero, sizeof zero) == 0);
}

/* The lock is recursive and excludes another task until it is released as often as it
 * was taken. The helper outranks the test, so it runs the moment it can. */
static volatile bool helper_held_lock;
static const struct iof_platform *locked_platform;

static void helper(void *arg)
{
    (void)arg;
    locked_platform->lock(locked_platform->ctx);
    helper_held_lock = true;
    locked_platform->unlock(locked_platform->ctx);
    vTaskDelete(NULL);
}

static void test_the_lock_is_recursive_and_excludes_tasks(const struct iof_platform *p)
{
    locked_platform = p;
    p->lock(p->ctx);
    p->lock(p->ctx);
    (void)xTaskCreate(helper, "helper", 8192, NULL, uxTaskPriorityGet(NULL) + 1, NULL);
    CHECK(!helper_held_lock);
    p->unlock(p->ctx);
    CHECK(!helper_held_lock);
    p->unlock(p->ctx);
    CHECK(helper_held_lock);
}

/* uptime_s counts whole seconds of ticks, and the tick count wraps (IOF-92, IOF-93). */
static void test_uptime_counts_seconds_across_tick_wraps(const struct iof_platform *p)
{
    CHECK(p->uptime_s(p->ctx) == 0);
    vTaskDelay(configTICK_RATE_HZ + configTICK_RATE_HZ / 10);
    CHECK(p->uptime_s(p->ctx) >= 1);

    struct iof_ticks t = {0, 0};
    CHECK(iof_ticks_extend(&t, 5, 32) == 5);
    CHECK(iof_ticks_extend(&t, 4000000000u, 32) == 4000000000u);
    CHECK(iof_ticks_extend(&t, 100, 32) == 4294967396u); /* 2^32 + 100 */
    CHECK(iof_ticks_extend(&t, 100, 32) == 4294967396u);
    CHECK(iof_ticks_extend(&t, 99, 32) == 8589934691u); /* 2 * 2^32 + 99 */

    struct iof_ticks wide = {0, 0};
    CHECK(iof_ticks_extend(&wide, 4000000000u, 64) == 4000000000u);
    CHECK(iof_ticks_extend(&wide, 1, 64) == 1); /* a 64-bit count has no wrap to add */
}

static uint8_t sent[IOF_FREERTOS_REPORT_SIZE];
static size_t sent_len;
static int send_result;
static int send_during_send;

static int send_report(void *ctx, const uint8_t *report, size_t len)
{
    (void)ctx;
    memcpy(sent, report, len);
    sent_len = len;
    send_during_send = iof_freertos_report_send();
    return send_result;
}

static const struct iof_freertos_link link_to_server = {NULL, send_report};

/* Before the task starts, and starting it with no link, do nothing. */
static void test_the_task_needs_a_link_and_a_start(void)
{
    static const uint8_t any[] = {1};
    static const struct iof_freertos_link no_send = {NULL, NULL};

    CHECK(iof_freertos_deliver(any, 1) == IOF_ERR_CONFIG);
    CHECK(iof_freertos_report_send() == IOF_ERR_CONFIG);
    CHECK(iof_freertos_task_start(1, NULL) == IOF_ERR_CONFIG);
    CHECK(iof_freertos_task_start(1, &no_send) == IOF_ERR_CONFIG);
}

/* A set delivered by the link reaches the core on the FreeRTOS task (IOF-83). */
static void test_a_set_is_applied_on_the_freertos_task(void)
{
    /* Set 10 for device "d", listing new-filter. */
    static const uint8_t payload[] = {0xa5, 0x00, 0x82, 0x01, 0x00, 0x01, 0x61, 0x64,
                                      0x02, 0x0a, 0x03, 0x81, 0xa1, 0x00, 0x6a, 'n',
                                      'e',  'w',  '-',  'f',  'i',  'l',  't',  'e',
                                      'r',  0x04, 0x80};
    uint8_t message[128];
    size_t len = cose_wrap(message, esp256_kid_1, sizeof esp256_kid_1, payload, sizeof payload);

    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(iof_freertos_deliver(message, len) == 0);
    CHECK(happened(changed));
    CHECK(happened(ready)); /* the change is waiting to be reported */
    CHECK(changed_flag == IOF_FLAG_NEW_FILTER && changed_reason == IOF_REASON_CHANGE);
    CHECK(changed_on != test_handle);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));
}

/* A set is refused to the link when it is too large for the receive buffer, and while
 * the one before it waits; the test outranks the FreeRTOS task, so it waits. */
static void test_a_set_is_refused_to_the_link_when_it_cannot_wait(void)
{
    static uint8_t junk[IOF_RECEIVE_BUFFER_SIZE + 1];

    CHECK(iof_freertos_deliver(junk, 0) == IOF_ERR_CONFIG);
    CHECK(iof_freertos_deliver(NULL, 1) == IOF_ERR_CONFIG);
    CHECK(iof_freertos_deliver(junk, sizeof junk) == IOF_ERR_TOO_SMALL);
    CHECK(iof_freertos_deliver(junk, IOF_RECEIVE_BUFFER_SIZE) == 0);
    CHECK(iof_freertos_deliver(junk, 1) == IOF_ERR_BUSY);
    /* The core refuses the junk as a malformed set, and says so in a report. */
    CHECK(happened(ready));
}

/* A report is sent when the firmware says, stays pending when the link fails, and is
 * delivered when it succeeds (IOF-101, IOF-19). */
static void test_a_report_stays_pending_until_the_link_takes_it(void)
{
    uint8_t first[IOF_FREERTOS_REPORT_SIZE];

    CHECK(iof_freertos_task_start(1, &link_to_server) == IOF_ERR_CONFIG); /* started */
    send_result = -1;
    CHECK(iof_freertos_report_send() == IOF_ERR_SEND);
    CHECK(sent_len > 0);
    CHECK(send_during_send == IOF_ERR_BUSY); /* one send at a time */
    memcpy(first, sent, sent_len);
    size_t first_len = sent_len;

    send_result = 0;
    CHECK(iof_freertos_report_send() == 0);
    CHECK(sent_len == first_len && memcmp(sent, first, first_len) == 0);

    sent_len = 0;
    CHECK(iof_freertos_report_send() == IOF_ERR_NO_REPORT);
    CHECK(sent_len == 0);
}

/* The last test: the fatal error handler asks the chip's watchdog and does not return. */
static void test_the_fatal_error_handler_asks_the_watchdog(void)
{
    iof_freertos_record_fatal();
    CHECK(false); /* not reached */
}

static void test_task(void *arg)
{
    (void)arg;
    static struct iof_platform platform;
    static const uint8_t point[65] = {0x04};
    static const struct iof_key key = {1, point};
    struct iof_config config = {&platform, "d", "1.0.0", "r1", &key, 1};

    test_handle = xTaskGetCurrentTaskHandle();
    changed = xSemaphoreCreateBinary();
    ready = xSemaphoreCreateBinary();
    test_platform = iof_test_platform_new(256, IOF_RETAINED_BYTES(IOF_FLAG_COUNT));
    CHECK(test_platform != NULL);
    make_chip();

    test_an_incomplete_chip_is_refused(&platform);
    CHECK(iof_freertos_platform(&chip, &platform) == 0);
    CHECK(iof_platform_valid(&platform));
    test_the_lock_is_recursive_and_excludes_tasks(&platform);
    test_uptime_counts_seconds_across_tick_wraps(&platform);
    test_the_task_needs_a_link_and_a_start();

    CHECK(iof_init(&config) == 0);
    (void)xSemaphoreTake(ready, 0); /* the first report, due at first start */
    CHECK(iof_freertos_task_start(uxTaskPriorityGet(NULL) - 1, &link_to_server) == 0);
    test_a_set_is_applied_on_the_freertos_task();
    /* From here the test outranks the FreeRTOS task until it waits on an event. */
    vTaskPrioritySet(NULL, uxTaskPriorityGet(NULL) + 2);
    test_a_set_is_refused_to_the_link_when_it_cannot_wait();
    test_a_report_stays_pending_until_the_link_takes_it();
    test_the_fatal_error_handler_asks_the_watchdog();
}

int main(void)
{
    (void)xTaskCreate(test_task, "test", 8192, NULL, 3, NULL);
    vTaskStartScheduler();
    return 2; /* the scheduler returns only without memory for its idle task */
}
