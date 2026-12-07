/* The ESP-IDF layer (design: esp-idf v1), on the host against stand-ins for NVS, the
 * reset reason, esp_timer and FreeRTOS's mutex. The calls into mbedTLS are tested on the
 * target (test_app). */
#include <signal.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

#include "check.h"
#include "esp_stub.h"
#include "iof/esp_idf.h"
#include "iof/iof.h"
#include "latch.h"

static struct iof_chip chip;

/* The layer's part of a start that ended in `reason`, before app_main. */
static void start(esp_reset_reason_t reason)
{
    stub_set_reset_reason(reason);
    iof_esp_idf_latch_crash();
}

/* A start as far as the firmware's iof_esp_idf_chip. */
static void boot(esp_reset_reason_t reason)
{
    start(reason);
    CHECK(iof_esp_idf_chip(&chip) == 0);
}

/* A new device at its first power-on. */
static void fresh(void)
{
    stub_reset();
    boot(ESP_RST_POWERON);
}

static int read_record(uint32_t id, void *buf, size_t cap, size_t *len)
{
    return chip.store_read(chip.ctx, id, buf, cap, len);
}

/* IOF-61: the store is the chip's, one blob per record. */
static void test_store_round_trip(void)
{
    uint8_t out[8] = {0};
    size_t len = 0;

    fresh();
    CHECK(chip.store_write(chip.ctx, 7, "abcdef", 6) == 0);
    CHECK(read_record(7, out, sizeof out, &len) == 0 && len == 6 && memcmp(out, "abcdef", 6) == 0);
    CHECK(chip.store_write(chip.ctx, 7, "xyz", 3) == 0);
    CHECK(read_record(7, out, sizeof out, &len) == 0 && len == 3 && memcmp(out, "xyz", 3) == 0);
    CHECK(stub_blob_count() == 1);
}

/* A missing record is IOF_ERR_NOT_FOUND and only that is. */
static void test_missing_record_and_only_that(void)
{
    uint8_t out[8];
    size_t len = 99;

    fresh();
    CHECK(read_record(1, out, sizeof out, &len) == IOF_ERR_NOT_FOUND);
    CHECK(chip.store_write(chip.ctx, 1, "abcdef", 6) == 0);
    /* A record longer than the buffer, and an NVS failure, are other errors. */
    CHECK(read_record(1, out, 5, &len) != 0);
    CHECK(read_record(1, out, 5, &len) != IOF_ERR_NOT_FOUND);
    stub_fail_next("get");
    CHECK(read_record(1, out, sizeof out, &len) != 0);
    stub_fail_next("get");
    CHECK(read_record(1, out, sizeof out, &len) != IOF_ERR_NOT_FOUND);
}

/* Record numbers of any size make keys within NVS's limit, and no two share one. */
static void test_record_numbers_make_distinct_keys(void)
{
    uint8_t out[1];
    size_t len;

    fresh();
    CHECK(chip.store_write(chip.ctx, 0x00000001, "a", 1) == 0);
    CHECK(chip.store_write(chip.ctx, 0x10000001, "b", 1) == 0);
    CHECK(chip.store_write(chip.ctx, 0xffffffffu, "c", 1) == 0);
    CHECK(stub_blob_count() == 3);
    CHECK(read_record(1, out, 1, &len) == 0 && out[0] == 'a');
    CHECK(read_record(0x10000001, out, 1, &len) == 0 && out[0] == 'b');
    CHECK(read_record(0xffffffffu, out, 1, &len) == 0 && out[0] == 'c');
}

/* A write NVS refuses fails, and leaves the old record whole (IOF-17). */
static void test_failed_write_keeps_the_old_record(void)
{
    uint8_t out[8];
    size_t len;

    fresh();
    CHECK(chip.store_write(chip.ctx, 3, "old", 3) == 0);
    stub_fail_next("set");
    CHECK(chip.store_write(chip.ctx, 3, "new", 3) != 0);
    CHECK(read_record(3, out, sizeof out, &len) == 0 && memcmp(out, "old", 3) == 0);
    stub_fail_next("commit");
    CHECK(chip.store_write(chip.ctx, 3, "new", 3) != 0);
}

/* A record over the largest the firmware set is refused before NVS sees it. */
static void test_record_over_the_maximum_is_refused(void)
{
    static uint8_t big[IOF_STORE_RECORD_MAX + 1];
    size_t len;

    fresh();
    CHECK(chip.store_record_max == IOF_STORE_RECORD_MAX);
    CHECK(chip.store_write(chip.ctx, 1, big, IOF_STORE_RECORD_MAX) == 0);
    CHECK(chip.store_write(chip.ctx, 2, big, sizeof big) != 0);
    CHECK(read_record(2, big, sizeof big, &len) == IOF_ERR_NOT_FOUND);
}

static void test_delete(void)
{
    uint8_t out[8];
    size_t len;

    fresh();
    CHECK(chip.store_write(chip.ctx, 5, "abc", 3) == 0);
    CHECK(chip.store_delete(chip.ctx, 5) == 0);
    CHECK(read_record(5, out, sizeof out, &len) == IOF_ERR_NOT_FOUND);
    CHECK(chip.store_delete(chip.ctx, 5) == 0); /* already gone */
    stub_fail_next("erase");
    CHECK(chip.store_delete(chip.ctx, 5) != 0);
    CHECK(chip.store_write(chip.ctx, 5, "abc", 3) == 0);
    stub_fail_next("commit");
    CHECK(chip.store_delete(chip.ctx, 5) != 0);
}

/* IOF-25, IOF-26, IOF-61: what is a crash and what is not. */
static void test_reset_reasons(void)
{
    static const struct {
        esp_reset_reason_t reason;
        bool crash;
    } table[] = {
        {ESP_RST_PANIC, true},       {ESP_RST_INT_WDT, true},    {ESP_RST_TASK_WDT, true},
        {ESP_RST_WDT, true},         {ESP_RST_CPU_LOCKUP, true}, {ESP_RST_UNKNOWN, true},
        {ESP_RST_SDIO, true},        {ESP_RST_POWERON, false},   {ESP_RST_BROWNOUT, false},
        {ESP_RST_SW, false},         {ESP_RST_DEEPSLEEP, false}, {ESP_RST_EXT, false},
    };

    for (size_t i = 0; i < sizeof table / sizeof table[0]; i++) {
        fresh();
        boot(table[i].reason);
        CHECK(chip.reset_was_crash(chip.ctx) == table[i].crash);
        chip.reset_handled(chip.ctx);
        CHECK(!chip.reset_was_crash(chip.ctx));
    }
}

/* IOF-25: a crash stays a crash until the agent has handled it, whatever ends the starts
 * in between. */
static void test_unhandled_crash_outlives_later_resets(void)
{
    static const esp_reset_reason_t later[] = {ESP_RST_SW, ESP_RST_DEEPSLEEP, ESP_RST_BROWNOUT,
                                               ESP_RST_EXT};

    for (size_t i = 0; i < sizeof later / sizeof later[0]; i++) {
        fresh();
        boot(ESP_RST_PANIC);
        boot(later[i]);
        CHECK(chip.reset_was_crash(chip.ctx));
        chip.reset_handled(chip.ctx);
        boot(later[i]);
        CHECK(!chip.reset_was_crash(chip.ctx));
    }
}

/* The firmware restarts before it reaches iof_esp_idf_chip. */
static void test_crash_outlives_a_restart_before_the_chip_is_filled(void)
{
    fresh();
    start(ESP_RST_PANIC);
    boot(ESP_RST_SW);
    CHECK(chip.reset_was_crash(chip.ctx));
}

/* Deep sleep on a chip with no RTC memory, or a power cut, loses the RAM: NVS still has
 * the crash. A power-on stands for the lost RAM. */
static void test_unhandled_crash_outlives_lost_ram(void)
{
    fresh();
    boot(ESP_RST_PANIC);
    boot(ESP_RST_POWERON);
    CHECK(chip.reset_was_crash(chip.ctx));
    chip.reset_handled(chip.ctx);
    boot(ESP_RST_POWERON);
    CHECK(!chip.reset_was_crash(chip.ctx));
}

/* A crash that can't be saved or looked up fails the chip, so the agent does not start
 * and every flag reads off (IOF-2). */
static void test_crash_that_cannot_be_kept_fails_the_chip(void)
{
    static const char *const calls[] = {"get", "set", "commit"};

    for (size_t i = 0; i < sizeof calls / sizeof calls[0]; i++) {
        fresh();
        start(ESP_RST_PANIC);
        stub_fail_next(calls[i]);
        CHECK(iof_esp_idf_chip(&chip) == IOF_ERR_STORE);
        boot(ESP_RST_SW);
        CHECK(chip.reset_was_crash(chip.ctx));
        chip.reset_handled(chip.ctx);
    }
}

/* A handled crash NVS can't forget is reported again: the safe side. */
static void test_crash_nvs_cannot_forget_is_reported_again(void)
{
    fresh();
    boot(ESP_RST_PANIC);
    stub_fail_next("erase");
    chip.reset_handled(chip.ctx);
    CHECK(!chip.reset_was_crash(chip.ctx));
    boot(ESP_RST_SW);
    CHECK(chip.reset_was_crash(chip.ctx));
    chip.reset_handled(chip.ctx);
}

/* IOF-128: the firmware developer's own test replaces ours. */
static bool never_crash(void *ctx)
{
    (void)ctx;
    return false;
}

static void test_the_crash_test_can_be_replaced(void)
{
    struct iof_platform p;

    fresh();
    chip.reset_was_crash = never_crash;
    stub_set_reset_reason(ESP_RST_PANIC);
    CHECK(iof_esp_idf_platform(&chip, &p) == 0);
    CHECK(!p.reset_was_crash(p.ctx));
}

/* IOF-149: the chip becomes the core's platform. */
static void test_platform(void)
{
    struct iof_platform p;

    fresh();
    CHECK(iof_esp_idf_platform(&chip, &p) == 0);
    CHECK(iof_platform_valid(&p));
    CHECK(p.retained_len == IOF_RETAINED_SIZE && ((uintptr_t)p.retained & 3) == 0);
    CHECK(p.verify_p256(p.ctx, NULL, NULL, 0, NULL) == 0x5a);
    stub_set_time_us(5999999);
    CHECK(p.uptime_s(p.ctx) == 5);
    stub_set_time_us(4000LL * 1000000 * 1000);
    CHECK(p.uptime_s(p.ctx) == (uint32_t)4000000);
    CHECK(!p.in_interrupt(p.ctx));
    stub_set_in_isr(1);
    CHECK(p.in_interrupt(p.ctx));
    p.lock(p.ctx);
    p.lock(p.ctx);
    CHECK(stub_lock_depth() == 2);
    p.unlock(p.ctx);
    p.unlock(p.ctx);
    CHECK(stub_lock_depth() == 0);
}

/* A chip with a member missing makes no platform, so every flag reads off (IOF-2). */
static void test_a_chip_with_a_member_missing_is_refused(void)
{
    struct iof_platform p;
    struct iof_platform zero;

    memset(&zero, 0, sizeof zero);
    fresh();
    chip.store_write = NULL;
    memset(&p, 0xff, sizeof p);
    CHECK(iof_esp_idf_platform(&chip, &p) == IOF_ERR_CONFIG);
    CHECK(memcmp(&p, &zero, sizeof p) == 0);
}

static void test_chip_refusals(void)
{
    stub_reset();
    CHECK(iof_esp_idf_chip(NULL) == IOF_ERR_CONFIG);
    stub_fail_next("open");
    CHECK(iof_esp_idf_chip(&chip) == IOF_ERR_STORE);
}

/* The watchdog call ends in the panic handler: abort. */
static void test_watchdog_reset_aborts(void)
{
    int status = 0;
    pid_t pid;

    fresh();
    pid = fork();
    if (pid == 0) {
        signal(SIGABRT, SIG_DFL);
        chip.watchdog_reset(chip.ctx);
        _exit(0);
    }
    CHECK(waitpid(pid, &status, 0) == pid);
    CHECK(WIFSIGNALED(status) && WTERMSIG(status) == SIGABRT);
}

int main(void)
{
    test_store_round_trip();
    test_missing_record_and_only_that();
    test_record_numbers_make_distinct_keys();
    test_failed_write_keeps_the_old_record();
    test_record_over_the_maximum_is_refused();
    test_delete();
    test_reset_reasons();
    test_unhandled_crash_outlives_later_resets();
    test_crash_outlives_a_restart_before_the_chip_is_filled();
    test_unhandled_crash_outlives_lost_ram();
    test_crash_that_cannot_be_kept_fails_the_chip();
    test_crash_nvs_cannot_forget_is_reported_again();
    test_the_crash_test_can_be_replaced();
    test_platform();
    test_a_chip_with_a_member_missing_is_refused();
    test_chip_refusals();
    test_watchdog_reset_aborts();
    if (failures != 0) {
        printf("%d check(s) failed\n", failures);
        return 1;
    }
    printf("esp_idf_port_test: all checks passed\n");
    return 0;
}
