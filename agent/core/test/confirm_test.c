/* Confirming by condition (design/agent.md, Confirming by condition; IOF-291 to IOF-294),
 * through the firmware interface on the test platform. The flags are the files of
 * firmware/confirm-files: new-filter after 100 seconds, new-modem (a restart flag) after 2
 * boots, both after both, and plain with no condition of its own. The test also builds with a condition
 * for every flag, of 500 seconds and 3 boots, and with a contact limit of 60 seconds. */
#include <string.h>

#include "check.h"
#include "flag_set_support.h"
#include "iof/core.h"
#include "iof/test_platform.h"

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag, (void)reason;
}

void iof_app_restart_pending(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag, (void)reason;
}

void iof_app_report_ready(void)
{
}

static int accept_signature(void *ctx, const uint8_t *key, const struct iof_part *parts,
                            size_t count, const uint8_t *signature)
{
    (void)ctx, (void)key, (void)parts, (void)count, (void)signature;
    return 0;
}

static struct iof_test_platform *port;
static struct iof_platform platform;
static const uint8_t point[65] = {0x04};
static const struct iof_key key_1 = {1, point};
static uint32_t uptime;
static unsigned writes;
/* While set, every store write fails. */
static bool store_fails;

static int count_write(void *ctx, uint32_t id, const void *data, size_t len)
{
    writes++;
    if (store_fails)
        return -5;
    return iof_test_platform_interface(port)->store_write(ctx, id, data, len);
}

/* While set, a start finds a clean reboot whatever the port says. */
static bool clean_reboot;

static bool was_crash(void *ctx)
{
    return !clean_reboot && iof_test_platform_interface(port)->reset_was_crash(ctx);
}

static void start(const char *version)
{
    struct iof_config config = {&platform, "d", version, "r1", &key_1, 1};
    uptime = 0;
    CHECK(iof_init(&config) == 0);
}

static void new_device(void)
{
    port = iof_test_platform_new(160, 64);
    platform = *iof_test_platform_interface(port);
    platform.verify_p256 = accept_signature;
    platform.store_write = count_write;
    platform.reset_was_crash = was_crash;
    start("1.0.0");
}

/* A clean restart or power cycle: no crash. */
static void restart(const char *version)
{
    iof_test_platform_power_on(port);
    start(version);
}

/* A clean restart that keeps retained memory, as a chip's software reset does: the
 * test platform's crash keeps it, and the start is told there was none. */
static void reboot(const char *version)
{
    iof_test_platform_crash(port);
    clean_reboot = true;
    start(version);
    clean_reboot = false;
}

static void crash(void)
{
    iof_test_platform_crash(port);
    start("1.0.0");
}

/* `seconds` of powered-on time pass, then a tick. */
static void run_for(uint32_t seconds)
{
    uptime += seconds;
    iof_test_platform_set_uptime_s(port, uptime);
    iof_core_tick();
}

/* A flag set that lists the `count` flags named. */
static void receive(uint64_t number, const char *const *names, size_t count)
{
    uint8_t payload[200], message[300];
    size_t n = cbor_head(payload, 5, 5);
    static const uint8_t version_and_device[] = {0x00, 0x82, 0x01, 0x00, 0x01, 0x61, 0x64};
    memcpy(payload + n, version_and_device, sizeof version_and_device);
    n += sizeof version_and_device;
    n += cbor_head(payload + n, 0, 2);
    n += cbor_head(payload + n, 0, number);
    n += cbor_head(payload + n, 0, 3);
    n += cbor_head(payload + n, 4, count);
    for (size_t i = 0; i < count; i++) {
        n += cbor_head(payload + n, 5, 1);
        n += cbor_head(payload + n, 0, 0);
        n += cbor_head(payload + n, 3, strlen(names[i]));
        memcpy(payload + n, names[i], strlen(names[i]));
        n += strlen(names[i]);
    }
    n += cbor_head(payload + n, 0, 4);
    n += cbor_head(payload + n, 4, 0);
    CHECK(iof_core_receive(message, cose_wrap(message, esp256_kid_1, sizeof esp256_kid_1,
                                              payload, n)) == 0);
}

static const char *const all_flags[] = {"both", "new-filter", "new-modem", "plain"};

/* Every flag on trial, the restart flag after the restart that turns it on. */
static void all_on_trial(void)
{
    new_device();
    receive(10, all_flags, 4);
    restart("1.0.0");
}

static void read_all(void)
{
    for (int f = 0; f < IOF_FLAG_COUNT; f++)
        CHECK(iof_flag_is_on((enum iof_flag)f));
}

enum seen { TRIAL = 1, CONFIRMED = 2, REVERTED = 3, BY_CONDITION = 12 };

/* What the report says of flag `name`, which a full report lists while none has been
 * delivered: its state, or BY_CONDITION when it says the condition confirmed it. */
static int reported(const char *name)
{
    uint8_t report[600];
    size_t len, n = strlen(name);
    uint32_t sequence;
    CHECK(iof_core_report_take(report, sizeof report, &len, &sequence) == 0);
    for (size_t at = 0; at + n + 6 <= len; at++) {
        const uint8_t *p = report + at;
        if (p[0] != 0x00 || p[1] != 0x60 + n || memcmp(p + 2, name, n) != 0 || p[2 + n] != 0x01)
            continue;
        bool by = p[2 + n + 1] == CONFIRMED && at + n + 6 <= len && p[2 + n + 2] == 0x05 &&
                  p[2 + n + 3] == 0xf5;
        return by ? BY_CONDITION : p[2 + n + 1];
    }
    return -1;
}

#ifndef IOF_CONTACT_LIMIT_S
/* A time condition counts powered-on time from the first tick after the flag reads on,
 * and confirms once it has passed, not before. */
static void test_confirmed_after_the_time(void)
{
    all_on_trial();
    read_all();
    run_for(1); /* starts counting */
    run_for(99);
    CHECK(reported("new-filter") == TRIAL);
    run_for(1);
    CHECK(reported("new-filter") == BY_CONDITION);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    iof_flag_fail(IOF_FLAG_NEW_FILTER); /* confirmed, so ignored */
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    restart("1.0.0");
    CHECK(reported("new-filter") == BY_CONDITION);
    crash();
    CHECK(reported("new-filter") == BY_CONDITION);
    iof_test_platform_free(port);
}

/* Time adds up across restarts, less what passed since the last save, which is lost. */
static void test_time_adds_up_across_restarts(void)
{
    all_on_trial();
    read_all();
    run_for(1);
    run_for(60); /* saved */
    run_for(9);  /* less than the save interval: lost */
    restart("1.0.0");
    run_for(39);
    CHECK(reported("new-filter") == TRIAL);
    run_for(1);
    CHECK(reported("new-filter") == BY_CONDITION);
    iof_test_platform_free(port);
}

/* The time is saved each interval, not at each tick. */
static void test_time_is_saved_each_interval(void)
{
    all_on_trial();
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    run_for(1);
    writes = 0;
    for (int i = 0; i < 30; i++)
        run_for(1);
    CHECK(writes == 3);
    iof_test_platform_free(port);
}

/* A flag that never reads on never counts: its new behaviour never ran. A flag with no
 * condition stays on trial however long and however often it runs (IOF-291). */
static void test_unread_and_unconditional_flags_stay_on_trial(void)
{
    all_on_trial();
    run_for(1);
    run_for(100000);
    restart("1.0.0");
    restart("1.0.0");
    restart("1.0.0");
    CHECK(reported("new-filter") == TRIAL);
    CHECK(reported("new-modem") == TRIAL);
    CHECK(reported("both") == TRIAL);
#ifndef IOF_CONFIRM_AFTER_S
    read_all();
    run_for(1);
    run_for(100000);
    restart("1.0.0");
    restart("1.0.0");
    restart("1.0.0");
    CHECK(reported("plain") == TRIAL);
#endif
    iof_test_platform_free(port);
}

/* A boot counts once it has ended with no crash, from the boot the flag first ran in. */
static void test_confirmed_after_the_boots(void)
{
    all_on_trial();
    read_all();
    run_for(1);
    restart("1.0.0");
    CHECK(reported("new-modem") == TRIAL);
    restart("1.0.0");
    CHECK(reported("new-modem") == BY_CONDITION);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    iof_test_platform_free(port);
}

/* A boot that ends before its first tick counts like any other: a device never awake
 * long enough for a tick is still confirmed by its boots. */
static void test_boots_shorter_than_a_tick_count(void)
{
    all_on_trial();
    read_all();
    reboot("1.0.0");
    CHECK(reported("new-modem") == TRIAL);
    reboot("1.0.0");
    CHECK(reported("new-modem") == BY_CONDITION);
    iof_test_platform_free(port);

    /* A boot that read nothing starts no count. */
    all_on_trial();
    reboot("1.0.0");
    reboot("1.0.0");
    reboot("1.0.0");
    CHECK(reported("new-modem") == TRIAL);
    iof_test_platform_free(port);

    /* A read by the firmware before does not count for the one now running. */
    all_on_trial();
    read_all();
    reboot("2.0.0");
    reboot("2.0.0");
    reboot("2.0.0");
    CHECK(reported("new-modem") == TRIAL);
    read_all();
    reboot("2.0.0");
    CHECK(reported("new-modem") == TRIAL);
    reboot("2.0.0");
    CHECK(reported("new-modem") == BY_CONDITION);
    iof_test_platform_free(port);

    /* Nor does the read of a confirmed flag the update returned to trial. */
    all_on_trial();
    iof_flag_confirm(IOF_FLAG_NEW_MODEM);
    read_all();
    reboot("2.0.0");
    reboot("2.0.0");
    reboot("2.0.0");
    CHECK(reported("new-modem") == TRIAL);
    iof_test_platform_free(port);

    /* A restart flag put on a new trial mid-boot: a read of the trial before, or of the
     * value that boot holds, starts no count. */
    all_on_trial();
    read_all();
    receive(11, NULL, 0);
    receive(12, all_flags, 4);
    reboot("1.0.0");
    reboot("1.0.0");
    reboot("1.0.0");
    CHECK(reported("new-modem") == TRIAL);
    read_all();
    reboot("1.0.0");
    reboot("1.0.0");
    CHECK(reported("new-modem") == BY_CONDITION);
    iof_test_platform_free(port);
}

/* A boot whose start did not finish does not count. */
static void test_an_unfinished_start_does_not_count(void)
{
    all_on_trial();
    read_all();
    run_for(1);
    restart("1.0.0"); /* one boot counted */
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    iof_test_platform_crash(port);
    store_fails = true; /* so the revert can't be saved */
    struct iof_config config = {&platform, "d", "1.0.0", "r1", &key_1, 1};
    CHECK(iof_init(&config) == IOF_ERR_STORE);
    store_fails = false;
    reboot("1.0.0");
    CHECK(reported("new-modem") == TRIAL);
    reboot("1.0.0");
    CHECK(reported("new-modem") == BY_CONDITION);
    iof_test_platform_free(port);
}

/* With a time and boots, both must hold, in either order. */
static void test_both_must_hold(void)
{
    all_on_trial();
    read_all();
    run_for(1);
    run_for(200);
    CHECK(reported("both") == TRIAL);
    restart("1.0.0");
    CHECK(reported("both") == TRIAL);
    restart("1.0.0");
    CHECK(reported("both") == BY_CONDITION);
    iof_test_platform_free(port);

    all_on_trial();
    read_all();
    run_for(1);
    restart("1.0.0");
    restart("1.0.0");
    CHECK(reported("both") == TRIAL);
    run_for(99);
    CHECK(reported("both") == TRIAL);
    run_for(1);
    CHECK(reported("both") == BY_CONDITION);
    iof_test_platform_free(port);
}

/* A crash before the condition holds reverts a read flag as always (IOF-293), and
 * starts the count of boots again for one that boot did not read. */
static void test_a_crash_before_the_condition(void)
{
    all_on_trial();
    read_all();
    run_for(1);
    run_for(99);
    crash();
    CHECK(reported("new-filter") == REVERTED);
    CHECK(reported("new-modem") == REVERTED);
    CHECK(reported("both") == REVERTED);
    iof_test_platform_free(port);

    all_on_trial();
    read_all();
    run_for(1);
    restart("1.0.0"); /* one boot counted; new-modem is not read from now */
    crash();
    CHECK(reported("new-modem") == TRIAL);
    restart("1.0.0");
    CHECK(reported("new-modem") == TRIAL);
    restart("1.0.0");
    CHECK(reported("new-modem") == BY_CONDITION);
    iof_test_platform_free(port);
}

/* A power cut reverts nothing and its boot counts (IOF-26). */
static void test_a_power_cut_counts_as_a_boot(void)
{
    all_on_trial();
    read_all();
    run_for(1);
    restart("1.0.0");
    restart("1.0.0");
    CHECK(reported("new-modem") == BY_CONDITION);
    iof_test_platform_free(port);
}

/* A firmware update returns a flag its condition confirmed to trial, and one part way to
 * its condition starts again: both count from nothing, once the new firmware reads
 * them (IOF-29, IOF-293). */
static void test_a_firmware_update_counts_again(void)
{
    all_on_trial();
    read_all();
    run_for(1);
    run_for(100);
    CHECK(reported("new-filter") == BY_CONDITION);
    restart("2.0.0"); /* both has its time; one boot short */
    CHECK(reported("new-filter") == TRIAL);
    restart("2.0.0");
    restart("2.0.0");
    run_for(100000);
    CHECK(reported("new-filter") == TRIAL);
    CHECK(reported("new-modem") == TRIAL);
    CHECK(reported("both") == TRIAL);
    read_all();
    run_for(1);
    run_for(99);
    CHECK(reported("new-filter") == TRIAL);
    run_for(1);
    CHECK(reported("new-filter") == BY_CONDITION);
    CHECK(reported("both") == TRIAL);
    iof_test_platform_free(port);
}

/* Turning off and on again is a new trial, which counts from nothing. */
static void test_a_new_trial_counts_again(void)
{
    all_on_trial();
    read_all();
    run_for(1);
    run_for(99);
    receive(11, NULL, 0);
    receive(12, all_flags, 4);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    run_for(1);
    run_for(99);
    CHECK(reported("new-filter") == TRIAL);
    run_for(1);
    CHECK(reported("new-filter") == BY_CONDITION);
    iof_test_platform_free(port);
}

/* The firmware's confirm still ends a trial, and says nothing of a condition. */
static void test_the_firmware_may_confirm_first(void)
{
    all_on_trial();
    read_all();
    iof_flag_confirm(IOF_FLAG_NEW_FILTER);
    CHECK(reported("new-filter") == CONFIRMED);
    restart("1.0.0");
    CHECK(reported("new-filter") == CONFIRMED);
    iof_test_platform_free(port);
}

/* A confirmation that can't be saved leaves the flag on trial, and the next tick makes
 * it. A count that can't be saved is saved later. */
static void test_a_failing_store(void)
{
    all_on_trial();
    read_all();
    store_fails = true;
    run_for(1); /* the start of the count can't be saved, so it has not started */
    store_fails = false;
    run_for(1);
    store_fails = true;
    run_for(100);
    store_fails = false; /* a boot's first report saves its take number */
    CHECK(reported("new-filter") == TRIAL);
    run_for(0);
    CHECK(reported("new-filter") == BY_CONDITION);
    iof_test_platform_free(port);

    all_on_trial();
    read_all();
    run_for(1);
    store_fails = true;
    run_for(60); /* not saved */
    store_fails = false;
    run_for(0); /* saved now */
    restart("1.0.0");
    run_for(39);
    CHECK(reported("new-filter") == TRIAL);
    run_for(1);
    CHECK(reported("new-filter") == BY_CONDITION);
    iof_test_platform_free(port);
}

#ifdef IOF_CONFIRM_AFTER_S
/* The condition for every flag, 500 seconds and 3 boots, holds for the one flag that
 * states none. The others keep their own, which wins whole. */
static void test_the_condition_for_every_flag(void)
{
    all_on_trial();
    read_all();
    run_for(1);
    run_for(499);
    restart("1.0.0");
    restart("1.0.0");
    restart("1.0.0");
    CHECK(reported("plain") == TRIAL); /* 499 seconds */
    run_for(1);
    CHECK(reported("plain") == BY_CONDITION);
    iof_test_platform_free(port);
}
#endif
#else
/* The contact limit passes before the time does, and reverts as always: a condition
 * replaces the confirm call and no other safety (IOF-293). */
static void test_lost_contact_comes_first(void)
{
    all_on_trial();
    read_all();
    run_for(1);
    run_for(100);
    CHECK(reported("new-filter") == REVERTED);
    iof_test_platform_free(port);

    all_on_trial();
    read_all();
    run_for(1);
    run_for(50);
    iof_core_contact();
    run_for(50);
    CHECK(reported("new-filter") == BY_CONDITION);
    iof_test_platform_free(port);
}
#endif

int main(void)
{
#ifndef IOF_CONTACT_LIMIT_S
    test_confirmed_after_the_time();
    test_time_adds_up_across_restarts();
    test_time_is_saved_each_interval();
    test_unread_and_unconditional_flags_stay_on_trial();
    test_confirmed_after_the_boots();
    test_boots_shorter_than_a_tick_count();
    test_an_unfinished_start_does_not_count();
    test_both_must_hold();
    test_a_crash_before_the_condition();
    test_a_power_cut_counts_as_a_boot();
    test_a_firmware_update_counts_again();
    test_a_new_trial_counts_again();
    test_the_firmware_may_confirm_first();
    test_a_failing_store();
#ifdef IOF_CONFIRM_AFTER_S
    test_the_condition_for_every_flag();
#endif
#else
    test_lost_contact_comes_first();
#endif
    return failures != 0;
}
