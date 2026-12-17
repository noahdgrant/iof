/* The flag state machine through the firmware interface and iof_core_receive, on the
 * test platform (design/protocol.md, Flag states; design/agent.md). One test per row of the
 * state table, then version limits, retries, restart flags and crash reverts. The test
 * firmware has a live flag, new-filter, and a restart flag, new-modem. Signatures are
 * checked by a stand-in that accepts every one unless a test says otherwise, so a test
 * can build any set. */
#include <setjmp.h>
#include <stdlib.h>
#include <string.h>

#include "check.h"
#include "flag_set_support.h"
#include "iof/core.h"
#include "iof/test_platform.h"

/* Every call the agent makes to the firmware, in order. */
struct call {
    enum iof_flag flag;
    enum iof_reason reason;
    bool restart;        /* iof_app_restart_pending, else iof_app_flag_changed */
    unsigned lock_depth; /* the agent's lock, held or not, during the call */
};
static struct call calls[16];
static size_t call_count;

static struct iof_test_platform *port;

/* When set, iof_app_flag_changed calls iof_flag_fail on the flag, as firmware may. */
static bool fail_from_callback;

static void record(enum iof_flag flag, enum iof_reason reason, bool restart)
{
    if (call_count < sizeof calls / sizeof calls[0])
        calls[call_count] = (struct call){flag, reason, restart, iof_test_platform_lock_depth(port)};
    call_count++;
}

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    record(flag, reason, false);
    if (fail_from_callback)
        iof_flag_fail(flag);
}

void iof_app_restart_pending(enum iof_flag flag, enum iof_reason reason)
{
    record(flag, reason, true);
}

/* Reports have their own test, report_test.c. */
void iof_app_report_ready(void)
{
}

/* Exactly one call was made since the last check, and it was this one, outside the lock. */
static bool called_once(enum iof_flag flag, enum iof_reason reason, bool restart)
{
    bool ok = call_count == 1 && calls[0].flag == flag && calls[0].reason == reason &&
              calls[0].restart == restart && calls[0].lock_depth == 0;
    call_count = 0;
    return ok;
}

static bool no_calls(void)
{
    bool ok = call_count == 0;
    call_count = 0;
    return ok;
}

/* When clear, the stand-in refuses every signature. */
static bool signatures_valid;

static int accept_signature(void *ctx, const uint8_t *key, const struct iof_part *parts,
                            size_t count, const uint8_t *signature)
{
    (void)ctx, (void)key, (void)parts, (void)count, (void)signature;
    return signatures_valid ? 0 : -1;
}

/* Writes a start makes before it handles a crash: with read marks in flash, the boot
 * record (design/agent.md, Startup). */
#ifdef IOF_READ_MARKS_IN_FLASH
#define BOOT_WRITES 1
#else
#define BOOT_WRITES 0
#endif

/* Store writes made through the agent's platform, and how many of the next ones fail
 * once as many as landing_writes have landed. */
static unsigned writes;
static unsigned failing_writes;
static unsigned landing_writes;

static int count_write(void *ctx, uint32_t id, const void *data, size_t len)
{
    writes++;
    if (landing_writes > 0) {
        landing_writes--;
    } else if (failing_writes > 0) {
        failing_writes--;
        return -5;
    }
    return iof_test_platform_interface(port)->store_write(ctx, id, data, len);
}

static struct iof_platform platform;
static const uint8_t point[65] = {0x04};
static const struct iof_key key_1 = {1, point};

static int start(const char *version)
{
    struct iof_config config = {&platform, "d", version, "r1", &key_1, 1};
    call_count = 0;
    return iof_init(&config);
}

/* A new device with nothing stored, started on firmware `version`. */
static void new_device(const char *version)
{
    port = iof_test_platform_new(128, 64);
    platform = *iof_test_platform_interface(port);
    platform.verify_p256 = accept_signature;
    platform.store_write = count_write;
    failing_writes = 0;
    landing_writes = 0;
    fail_from_callback = false;
    signatures_valid = true;
    CHECK(start(version) == 0);
}

/* A power cycle, after which the device runs firmware `version`. */
static void restart(const char *version)
{
    iof_test_platform_power_on(port);
    CHECK(start(version) == 0);
}

/* A firmware version limit: text that matches exactly, or a range whose ends, each
 * dot-separated numbers such as "38.30" or NULL for an open end, are included. */
struct limit {
    const char *exact;
    const char *min, *max;
};

/* One flag a set lists: its name, its limits, and the revert number it retries, or 0. */
struct flag {
    const char *name;
    const struct limit *limits;
    size_t limit_count;
    uint32_t retry;
};

static size_t put_text(uint8_t *out, const char *text)
{
    size_t n = cbor_head(out, 3, strlen(text));
    memcpy(out + n, text, strlen(text));
    return n + strlen(text);
}

/* A range end, "" giving one with no number, which no set may hold. */
static size_t put_bound(uint8_t *out, const char *v)
{
    if (v == NULL) {
        out[0] = 0xf6;
        return 1;
    }
    size_t count = *v != '\0';
    for (const char *c = v; *c != '\0'; c++)
        count += *c == '.';
    size_t n = cbor_head(out, 4, count);
    for (const char *c = v; *c != '\0'; c += *c == '.') {
        char *end;
        n += cbor_head(out + n, 0, strtoull(c, &end, 10));
        c = end;
    }
    return n;
}

static size_t put_flag(uint8_t *out, const struct flag *f)
{
    size_t n = cbor_head(out, 5, 1 + (f->limit_count > 0) + (f->retry != 0));
    n += cbor_head(out + n, 0, 0);
    n += put_text(out + n, f->name);
    if (f->limit_count > 0) {
        n += cbor_head(out + n, 0, 1);
        n += cbor_head(out + n, 4, f->limit_count);
        for (size_t i = 0; i < f->limit_count; i++) {
            const struct limit *l = &f->limits[i];
            if (l->exact != NULL) {
                n += put_text(out + n, l->exact);
            } else {
                n += cbor_head(out + n, 4, 2);
                n += put_bound(out + n, l->min);
                n += put_bound(out + n, l->max);
            }
        }
    }
    if (f->retry != 0) {
        n += cbor_head(out + n, 0, 2);
        n += cbor_head(out + n, 0, f->retry);
    }
    return n;
}

/* Signs `payload` and delivers it. */
static int receive_payload(const uint8_t *payload, size_t len)
{
    uint8_t message[512];
    return iof_core_receive(message, cose_wrap(message, esp256_kid_1, sizeof esp256_kid_1,
                                               payload, len));
}

/* Delivers set `number` for device "d", listing `flags` and disabling `disabled`. */
static int receive_set(uint64_t number, const struct flag *flags, size_t flag_count,
                       const char *const *disabled, size_t disabled_count)
{
    uint8_t payload[400];
    size_t n = 0;
    n += cbor_head(payload + n, 5, 5);
    static const uint8_t version_and_device[] = {0x00, 0x82, 0x01, 0x00, 0x01, 0x61, 0x64};
    memcpy(payload + n, version_and_device, sizeof version_and_device);
    n += sizeof version_and_device;
    n += cbor_head(payload + n, 0, 2);
    n += cbor_head(payload + n, 0, number);
    n += cbor_head(payload + n, 0, 3);
    n += cbor_head(payload + n, 4, flag_count);
    for (size_t i = 0; i < flag_count; i++)
        n += put_flag(payload + n, &flags[i]);
    n += cbor_head(payload + n, 0, 4);
    n += cbor_head(payload + n, 4, disabled_count);
    for (size_t i = 0; i < disabled_count; i++)
        n += put_text(payload + n, disabled[i]);
    return receive_payload(payload, n);
}

static const struct flag filter = {"new-filter", NULL, 0, 0};
static const struct flag modem = {"new-modem", NULL, 0, 0};
static const struct flag both[] = {{"new-filter", NULL, 0, 0}, {"new-modem", NULL, 0, 0}};
static const char *const disabled_filter[] = {"new-filter"};
static const char *const disabled_modem[] = {"new-modem"};

/* A flag set to `number` listing only new-filter, retrying `retry` (0 for none). */
static int send_filter(uint64_t number, uint32_t retry)
{
    struct flag f = filter;
    f.retry = retry;
    return receive_set(number, &f, 1, NULL, 0);
}

/* new-filter is on trial: it reads on and a failure reverts it. Leaves it reverted. */
static bool filter_was_on_trial(void)
{
    bool on = iof_flag_is_on(IOF_FLAG_NEW_FILTER);
    iof_flag_fail(IOF_FLAG_NEW_FILTER);
    return on && !iof_flag_is_on(IOF_FLAG_NEW_FILTER) &&
           called_once(IOF_FLAG_NEW_FILTER, IOF_REASON_REVERT, false);
}

/* new-filter is confirmed: it reads on and a failure is ignored. */
static bool filter_is_confirmed(void)
{
    bool on = iof_flag_is_on(IOF_FLAG_NEW_FILTER);
    iof_flag_fail(IOF_FLAG_NEW_FILTER);
    return on && iof_flag_is_on(IOF_FLAG_NEW_FILTER) && no_calls();
}

/* Row: off to on trial, when the held set lists the flag, the firmware version is
 * within its limits and it isn't reverted. It stays on trial across power cycles and
 * time until confirmed (IOF-23, IOF-87). */
static void test_off_to_trial(void)
{
    new_device("1.0.0");
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(send_filter(10, 0) == 0);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    CHECK(called_once(IOF_FLAG_NEW_FILTER, IOF_REASON_CHANGE, false));

    iof_test_platform_set_uptime_s(port, 4000000000u);
    restart("1.0.0");
    restart("1.0.0");
    CHECK(no_calls()); /* a start calls no firmware function */
    CHECK(filter_was_on_trial());
    iof_test_platform_free(port);
}

/* Row: on trial to confirmed, when the firmware confirms it. A confirmed flag stays on
 * when the firmware reports a failure, across restarts too (IOF-24, IOF-28). */
static void test_trial_to_confirmed(void)
{
    new_device("1.0.0");
    CHECK(send_filter(10, 0) == 0);
    call_count = 0;
    iof_flag_confirm(IOF_FLAG_NEW_FILTER);
    CHECK(no_calls()); /* the value did not change */
    CHECK(filter_is_confirmed());
    restart("1.0.0");
    CHECK(filter_is_confirmed());
    iof_test_platform_free(port);
}

/* Row: on trial to reverted, by a reported failure. The flag stays off through new
 * sets that list it, power cycles and firmware updates, until a retry (IOF-28, IOF-30).
 * Confirm and fail are then ignored. */
static void test_trial_to_reverted(void)
{
    new_device("1.0.0");
    CHECK(send_filter(10, 0) == 0);
    call_count = 0;
    CHECK(filter_was_on_trial());

    iof_flag_confirm(IOF_FLAG_NEW_FILTER);
    iof_flag_fail(IOF_FLAG_NEW_FILTER);
    CHECK(send_filter(11, 0) == 0);
    CHECK(send_filter(12, 7) == 0); /* a retry of another revert */
    restart("1.0.0");
    restart("2.0.0");
    CHECK(send_filter(13, 0) == 0);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(no_calls());
    iof_test_platform_free(port);
}

/* Row: confirmed to on trial, when the firmware version changes (IOF-29). A restart on
 * the same version keeps it confirmed. */
static void test_confirmed_to_trial_on_firmware_change(void)
{
    new_device("1.0.0");
    CHECK(send_filter(10, 0) == 0);
    iof_flag_confirm(IOF_FLAG_NEW_FILTER);
    call_count = 0;
    restart("1.0.0");
    CHECK(filter_is_confirmed());
    restart("1.0.1");
    CHECK(filter_was_on_trial());
    iof_test_platform_free(port);
}

/* Row: on trial or confirmed to off, when the set no longer lists the flag (reason
 * change) or disables it (reason disable). Turning on again starts a new trial. */
static void test_trial_or_confirmed_to_off(void)
{
    for (int confirmed = 0; confirmed < 2; confirmed++) {
        new_device("1.0.0");
        CHECK(send_filter(10, 0) == 0);
        if (confirmed)
            iof_flag_confirm(IOF_FLAG_NEW_FILTER);
        call_count = 0;
        CHECK(receive_set(11, NULL, 0, NULL, 0) == 0);
        CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
        CHECK(called_once(IOF_FLAG_NEW_FILTER, IOF_REASON_CHANGE, false));
        restart("1.0.0");
        CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));

        CHECK(send_filter(12, 0) == 0);
        CHECK(called_once(IOF_FLAG_NEW_FILTER, IOF_REASON_CHANGE, false));
        if (confirmed)
            iof_flag_confirm(IOF_FLAG_NEW_FILTER);
        /* Being disabled wins over a listing in the same set. */
        CHECK(receive_set(13, &filter, 1, disabled_filter, 1) == 0);
        CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
        CHECK(called_once(IOF_FLAG_NEW_FILTER, IOF_REASON_DISABLE, false));
        CHECK(receive_set(14, NULL, 0, disabled_filter, 1) == 0);
        CHECK(no_calls());
        restart("1.0.0");
        CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));

        CHECK(send_filter(15, 0) == 0);
        call_count = 0;
        CHECK(filter_was_on_trial()); /* a new trial, though it was confirmed before */
        iof_test_platform_free(port);
    }
}

static const struct limit up_to_1_2[] = {{NULL, "1.0.0", "1.2.0"}};

/* Row: on trial or confirmed to off, when the firmware version leaves the flag's limits.
 * The device does it with no server contact, at the next start, and the flag turns on
 * again on a firmware version within them (IOF-78, IOF-79, IOF-80). */
static void test_version_leaving_limits_offline(void)
{
    struct flag limited = {"new-filter", up_to_1_2, 1, 0};
    for (int confirmed = 0; confirmed < 2; confirmed++) {
        new_device("1.2.0");
        CHECK(receive_set(10, &limited, 1, NULL, 0) == 0);
        CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
        if (confirmed)
            iof_flag_confirm(IOF_FLAG_NEW_FILTER);
        restart("1.3.0");
        CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
        restart("1.3.0");
        CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
        restart("1.2.0");
        CHECK(filter_was_on_trial());
        iof_test_platform_free(port);
    }

    /* A set whose limits exclude the running version leaves the flag off. */
    new_device("1.3.0");
    CHECK(receive_set(10, &limited, 1, NULL, 0) == 0);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(no_calls());
    iof_test_platform_free(port);
}

/* Whether new-filter turns on under `limits` on firmware `version`. */
static bool on_under(const struct limit *limits, size_t count, const char *version)
{
    struct flag f = {"new-filter", limits, count, 0};
    new_device(version);
    CHECK(receive_set(10, &f, 1, NULL, 0) == 0);
    bool on = iof_flag_is_on(IOF_FLAG_NEW_FILTER);
    iof_test_platform_free(port);
    return on;
}

/* Limits: single versions given exactly, in any form, and ranges of dot-separated
 * numbers that include both ends, open at either (IOF-76, IOF-98, IOF-99). */
static void test_version_limits(void)
{
    static const struct limit range[] = {{NULL, "1.2.3", "1.10.0"}};
    CHECK(!on_under(range, 1, "1.2.2"));
    CHECK(on_under(range, 1, "1.2.3"));
    CHECK(on_under(range, 1, "1.9.99"));
    CHECK(on_under(range, 1, "1.10.0"));
    CHECK(!on_under(range, 1, "1.10.1"));
    CHECK(!on_under(range, 1, "0.99.99"));
    CHECK(!on_under(range, 1, "2.0.0"));
    CHECK(on_under(range, 1, "01.02.03"));

    static const struct limit at_least[] = {{NULL, "1.2.3", NULL}};
    CHECK(!on_under(at_least, 1, "1.2.2"));
    CHECK(on_under(at_least, 1, "99.0.0"));
    static const struct limit at_most[] = {{NULL, NULL, "1.2.3"}};
    CHECK(on_under(at_most, 1, "0.0.0"));
    CHECK(!on_under(at_most, 1, "1.2.4"));
    static const struct limit any[] = {{NULL, NULL, NULL}};
    CHECK(on_under(any, 1, "7.7.7"));

    /* A version in any other form matches no range, only an exact limit. */
    CHECK(!on_under(any, 1, "1.2.3-beta"));
    CHECK(!on_under(any, 1, "v1.2"));
    CHECK(!on_under(any, 1, "1..3"));
    CHECK(!on_under(any, 1, "1.2."));
    CHECK(!on_under(any, 1, ".1"));
    CHECK(!on_under(any, 1, ""));
    CHECK(!on_under(any, 1, "1.2.18446744073709551616")); /* 2^64 */
    CHECK(on_under(any, 1, "1.2.18446744073709551615"));
    static const struct limit exact[] = {{"1.2.3-beta", NULL, NULL}};
    CHECK(on_under(exact, 1, "1.2.3-beta"));
    CHECK(!on_under(exact, 1, "1.2.3"));
    static const struct limit exact_triple[] = {{"1.2.3", NULL, NULL}};
    CHECK(on_under(exact_triple, 1, "1.2.3"));
    CHECK(!on_under(exact_triple, 1, "01.2.3"));

    CHECK(!on_under(exact_triple, 1, "1.2.3.0"));

    /* Versions and ends of two, three and four numbers, compared number by number from
     * the left, a missing number counting as 0 (IOF-98). */
    static const struct limit two[] = {{NULL, "38.30", "38.40"}};
    CHECK(!on_under(two, 1, "38.29"));
    CHECK(!on_under(two, 1, "38.29.99"));
    CHECK(on_under(two, 1, "38.30"));
    CHECK(on_under(two, 1, "38.30.0"));
    CHECK(on_under(two, 1, "38.30.0.1"));
    CHECK(on_under(two, 1, "38.40"));
    CHECK(on_under(two, 1, "38.40.0.0"));
    CHECK(!on_under(two, 1, "38.40.0.1"));
    CHECK(!on_under(two, 1, "38.41"));
    CHECK(!on_under(two, 1, "39"));
    static const struct limit four[] = {{NULL, "1.2.3.4", "1.2.3.9"}};
    CHECK(!on_under(four, 1, "1.2.3"));
    CHECK(!on_under(four, 1, "1.2.3.3"));
    CHECK(on_under(four, 1, "1.2.3.4"));
    CHECK(on_under(four, 1, "1.2.3.9"));
    CHECK(!on_under(four, 1, "1.2.3.10"));
    CHECK(!on_under(four, 1, "1.2.4"));
    CHECK(!on_under(four, 1, "1.2.3.4-rc.1"));
    static const struct limit one[] = {{NULL, "7", NULL}};
    CHECK(!on_under(one, 1, "6.99"));
    CHECK(on_under(one, 1, "7"));
    CHECK(on_under(one, 1, "7.0.0.0.0.0.0.0.0.0.0.1"));
    CHECK(on_under(any, 1, "1.2"));
    CHECK(on_under(any, 1, "1.2.3.4"));
    CHECK(on_under(any, 1, "1.2.3.18446744073709551615"));
    CHECK(!on_under(any, 1, "1.2.3.18446744073709551616")); /* 2^64 */
    /* The ends of a number's range, and numbers past an end's. */
    static const struct limit from_max[] = {{NULL, "18446744073709551615", NULL}};
    CHECK(on_under(from_max, 1, "18446744073709551615"));
    CHECK(!on_under(from_max, 1, "18446744073709551614"));
    static const struct limit to_max[] = {{NULL, NULL, "18446744073709551615"}};
    CHECK(on_under(to_max, 1, "18446744073709551614"));
    CHECK(on_under(to_max, 1, "18446744073709551615"));
    CHECK(!on_under(to_max, 1, "18446744073709551615.0.1"));
    static const struct limit to_1_2[] = {{NULL, NULL, "1.2"}};
    CHECK(!on_under(to_1_2, 1, "1.2.0.0.1"));
    CHECK(on_under(to_1_2, 1, "1.2.0.0.0"));
    static const struct limit from_1_2[] = {{NULL, "1.2", NULL}};
    CHECK(on_under(from_1_2, 1, "1.2.0.0.1"));
    CHECK(!on_under(from_1_2, 1, "1.1.99.99.99"));
    static const struct limit pre_release[] = {{"1.2.3-rc.1", NULL, NULL}, {NULL, "1.2.4", NULL}};
    CHECK(on_under(pre_release, 2, "1.2.3-rc.1"));
    CHECK(!on_under(pre_release, 2, "1.2.4-rc.1"));
    CHECK(on_under(pre_release, 2, "1.2.4"));

    /* A range end with no number is malformed, so the set is refused. */
    static const struct limit empty_end[] = {{NULL, "", NULL}};
    struct flag empty = {"new-filter", empty_end, 1, 0};
    new_device("1.0.0");
    CHECK(receive_set(10, &empty, 1, NULL, 0) != 0);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    iof_test_platform_free(port);

    /* Any one of several limits admits the version. */
    static const struct limit several[] = {{"dev-build", NULL, NULL}, {NULL, "2.0.0", NULL}};
    CHECK(on_under(several, 2, "dev-build"));
    CHECK(on_under(several, 2, "2.0.0"));
    CHECK(!on_under(several, 2, "1.0.0"));
}

/* Row: reverted to off, then on trial if still listed, when the set carries a retry
 * for this revert. A retry names one revert: an old or repeated retry clears nothing
 * newer (IOF-30, IOF-116). */
static void test_retry_clears_only_the_revert_it_names(void)
{
    new_device("1.0.0");
    CHECK(send_filter(10, 0) == 0);
    call_count = 0;
    CHECK(filter_was_on_trial()); /* revert 1 */
    CHECK(send_filter(11, 2) == 0);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(send_filter(12, 1) == 0);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(called_once(IOF_FLAG_NEW_FILTER, IOF_REASON_CHANGE, false));

    CHECK(filter_was_on_trial()); /* revert 2 */
    CHECK(send_filter(13, 1) == 0); /* the old retry, in a newer set */
    restart("1.0.0");               /* the held set still carries it */
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(no_calls());
    CHECK(send_filter(14, 2) == 0);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(called_once(IOF_FLAG_NEW_FILTER, IOF_REASON_CHANGE, false));
    restart("1.0.0");
    CHECK(filter_was_on_trial()); /* revert 3, numbered after a restart */
    CHECK(send_filter(15, 3) == 0);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    iof_test_platform_free(port);
}

/* A retry clears the revert but the flag turns on only if the set lists it within its
 * limits; outside them it is off, and on trial on a firmware within them. */
static void test_retry_outside_limits(void)
{
    new_device("1.3.0");
    CHECK(send_filter(10, 0) == 0);
    call_count = 0;
    CHECK(filter_was_on_trial()); /* revert 1 */
    struct flag limited = {"new-filter", up_to_1_2, 1, 1};
    CHECK(receive_set(11, &limited, 1, NULL, 0) == 0);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(no_calls());
    limited.retry = 0;
    CHECK(receive_set(12, &limited, 1, NULL, 0) == 0);
    restart("1.2.0");
    CHECK(filter_was_on_trial());
    iof_test_platform_free(port);
}

/* A restart flag changes state at once and its value at the next start; the restart
 * handler gets the reason each time: change, disable or revert (IOF-85, IOF-87, IOF-105,
 * IOF-107). iof_app_flag_changed is not called for it. */
static void test_restart_flag(void)
{
    new_device("1.0.0");
    CHECK(receive_set(10, &modem, 1, NULL, 0) == 0);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    CHECK(called_once(IOF_FLAG_NEW_MODEM, IOF_REASON_CHANGE, true));
    restart("1.0.0");
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));

    /* Disabled: off from the next start. */
    CHECK(receive_set(11, NULL, 0, disabled_modem, 1) == 0);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    CHECK(called_once(IOF_FLAG_NEW_MODEM, IOF_REASON_DISABLE, true));
    restart("1.0.0");
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));

    /* Revert: off from the next start, where it stays. */
    CHECK(receive_set(12, &modem, 1, NULL, 0) == 0);
    CHECK(called_once(IOF_FLAG_NEW_MODEM, IOF_REASON_CHANGE, true));
    restart("1.0.0");
    iof_flag_fail(IOF_FLAG_NEW_MODEM);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    CHECK(called_once(IOF_FLAG_NEW_MODEM, IOF_REASON_REVERT, true));
    restart("1.0.0");
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    CHECK(receive_set(13, &modem, 1, NULL, 0) == 0);
    CHECK(no_calls());
    iof_test_platform_free(port);

    /* Unlisted: off from the next start. */
    new_device("1.0.0");
    CHECK(receive_set(10, &modem, 1, NULL, 0) == 0);
    restart("1.0.0");
    iof_flag_confirm(IOF_FLAG_NEW_MODEM);
    call_count = 0;
    CHECK(receive_set(11, NULL, 0, NULL, 0) == 0);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    CHECK(called_once(IOF_FLAG_NEW_MODEM, IOF_REASON_CHANGE, true));
    restart("1.0.0");
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    iof_test_platform_free(port);
}

/* Confirm is ignored while a restart flag waits to turn on: its new behaviour has not
 * run, so it is still on trial after the restart. */
static void test_restart_flag_waiting_is_not_confirmed(void)
{
    new_device("1.0.0");
    CHECK(receive_set(10, &modem, 1, NULL, 0) == 0);
    iof_flag_confirm(IOF_FLAG_NEW_MODEM);
    restart("1.0.0");
    iof_flag_fail(IOF_FLAG_NEW_MODEM);
    CHECK(called_once(IOF_FLAG_NEW_MODEM, IOF_REASON_REVERT, true));
    restart("1.0.0");
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    iof_test_platform_free(port);
}

/* One set changes both kinds of flag: each gets its own call, in flag order. */
static void test_one_set_changes_both_kinds(void)
{
    new_device("1.0.0");
    CHECK(receive_set(10, both, 2, NULL, 0) == 0);
    CHECK(call_count == 2);
    CHECK(calls[0].flag == IOF_FLAG_NEW_FILTER && !calls[0].restart);
    CHECK(calls[1].flag == IOF_FLAG_NEW_MODEM && calls[1].restart);
    CHECK(calls[1].reason == IOF_REASON_CHANGE && calls[1].lock_depth == 0);
    iof_test_platform_free(port);
}

/* Firmware may call the agent from a callback: a flag failed as it turns on reverts. */
static void test_callback_calls_the_agent(void)
{
    new_device("1.0.0");
    fail_from_callback = true;
    CHECK(send_filter(10, 0) == 0);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(call_count == 2);
    CHECK(calls[1].reason == IOF_REASON_REVERT && calls[1].lock_depth == 0);
    iof_test_platform_free(port);
}

/* What a set does when it is refused, repeated, or can't be stored. */
static void test_receive_outcomes(void)
{
    uint8_t junk[] = {0x00};
    CHECK(iof_core_receive(junk, 1) == IOF_ERR_CONFIG); /* before a start */

    new_device("1.0.0");
    CHECK(iof_core_receive(junk, 1) == 6); /* malformed */
    CHECK(send_filter(10, 0) == 0);
    call_count = 0;
    CHECK(receive_set(9, NULL, 0, NULL, 0) == 3); /* older */
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    /* The set already held changes nothing, even with other contents. */
    CHECK(receive_set(10, NULL, 0, NULL, 0) == 0);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(no_calls());
    restart("1.0.0");
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));

    /* A set that can't be stored changes nothing, and the old one stays held. */
    iof_test_platform_cut_power_at_write(port, 1, false);
    CHECK(receive_set(11, NULL, 0, NULL, 0) == IOF_ERR_STORE);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(no_calls());
    restart("1.0.0");
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(receive_set(11, NULL, 0, NULL, 0) == 0);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    iof_test_platform_free(port);
}

/* Set 11 for device "d", listing nothing, with key 6 holding zero bytes enough that
 * the signed message is `message_len` bytes long. */
static int receive_padded(size_t message_len)
{
    static const uint8_t head[] = {0xa6, 0x00, 0x82, 0x01, 0x00, 0x01, 0x61, 0x64, 0x02,
                                   0x0b, 0x03, 0x80, 0x04, 0x80, 0x06, 0x59};
    uint8_t payload[400] = {0}, message[512];
    size_t padding = 200, len = 0;
    for (int i = 0; i < 3 && len != message_len; i++) {
        if (len != 0)
            padding = padding + message_len - len;
        memcpy(payload, head, sizeof head);
        payload[sizeof head] = (uint8_t)(padding >> 8);
        payload[sizeof head + 1] = (uint8_t)padding;
        len = cose_wrap(message, esp256_kid_1, sizeof esp256_kid_1, payload,
                        sizeof head + 2 + padding);
    }
    CHECK(len == message_len);
    return iof_core_receive(message, len);
}

/* Each refusal through iof_core_receive changes nothing: new-filter stays on trial
 * under set 10, which stays held. */
static void test_receive_refusals(void)
{
    static const uint8_t other_device[] = {0xa5, 0x00, 0x82, 0x01, 0x00, 0x01, 0x61,
                                           0x65, 0x02, 0x0b, 0x03, 0x80, 0x04, 0x80};
    static const uint8_t version_3[] = {0xa5, 0x00, 0x82, 0x03, 0x00, 0x01, 0x61,
                                        0x64, 0x02, 0x0b, 0x03, 0x80, 0x04, 0x80};
    new_device("1.0.0");
    CHECK(send_filter(10, 0) == 0);
    call_count = 0;

    signatures_valid = false;
    CHECK(receive_set(11, NULL, 0, NULL, 0) == 1); /* signature */
    signatures_valid = true;
    CHECK(receive_payload(other_device, sizeof other_device) == 2); /* another device */
    /* The test build stores a set of up to 256 bytes: its 256-byte slot. */
    CHECK(receive_padded(257) == 4); /* too large */
    CHECK(receive_payload(version_3, sizeof version_3) == 5); /* protocol version */
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(no_calls());
    restart("1.0.0");
    CHECK(filter_was_on_trial());

    /* One byte less fits. */
    CHECK(receive_padded(256) == 0);
    iof_test_platform_free(port);
}

/* A power cut after the set is stored, before a flag's record is: the next start
 * brings the flag in line with the held set. */
static void test_power_cut_after_the_commit(void)
{
    new_device("1.0.0");
    /* Writes: the set's two pieces and the commit record, then the flag record. */
    iof_test_platform_cut_power_at_write(port, 4, false);
    CHECK(send_filter(10, 0) == 0);
#ifdef IOF_READ_MARKS_IN_FLASH
    /* With the power cut, the read can't write its mark, so it returns off. */
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
#else
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
#endif
    restart("1.0.0");
    CHECK(filter_was_on_trial());
    iof_test_platform_free(port);
}

/* Storage failing under confirm or fail: off is the safe state. A failure that can't
 * be saved still turns the flag off now, and it is on trial after a restart; a confirm
 * that can't be saved leaves it on trial. */
static void test_confirm_and_fail_without_storage(void)
{
    new_device("1.0.0");
    CHECK(send_filter(10, 0) == 0);
    call_count = 0;
    /* Read first: with marks in flash, a first read with no storage returns off. */
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    iof_test_platform_cut_power_at_write(port, 1, false);
    iof_flag_confirm(IOF_FLAG_NEW_FILTER);
    CHECK(filter_was_on_trial());
    restart("1.0.0");
    /* Revert 1 was not saved, so its number is given again. */
    CHECK(filter_was_on_trial());
    CHECK(send_filter(11, 1) == 0);
    CHECK(called_once(IOF_FLAG_NEW_FILTER, IOF_REASON_CHANGE, false));

    /* The counter is saved, the flag's record is not. */
    iof_test_platform_cut_power_at_write(port, 2, false);
    CHECK(filter_was_on_trial());
    CHECK(iof_test_platform_power_is_cut(port));
    restart("1.0.0");
    CHECK(filter_was_on_trial());
    iof_test_platform_free(port);
}

/* Each config field is required; a start that fails leaves every flag off. */
static void test_init_needs_every_field(void)
{
    new_device("1.0.0");
    CHECK(send_filter(10, 0) == 0);
    iof_test_platform_power_on(port);
    struct iof_config full = {&platform, "d", "1.0.0", "r1", &key_1, 1}, c;
    c = full, c.device_id = NULL;
    CHECK(iof_init(&c) == IOF_ERR_CONFIG);
    c = full, c.firmware_version = NULL;
    CHECK(iof_init(&c) == IOF_ERR_CONFIG);
    c = full, c.hardware_revision = NULL;
    CHECK(iof_init(&c) == IOF_ERR_CONFIG);
    c = full, c.keys = NULL;
    CHECK(iof_init(&c) == IOF_ERR_CONFIG);
    c = full, c.key_count = 0;
    CHECK(iof_init(&c) == IOF_ERR_CONFIG);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(iof_core_receive((const uint8_t *)"", 0) == IOF_ERR_CONFIG);

#ifdef IOF_READ_MARKS_IN_FLASH
    /* A platform that can't tell an interrupt is incomplete in this build. */
    struct iof_platform no_interrupt_test = platform;
    no_interrupt_test.in_interrupt = NULL;
    CHECK(!iof_platform_valid(&no_interrupt_test));
    c = full, c.platform = &no_interrupt_test;
    CHECK(iof_init(&c) == IOF_ERR_CONFIG);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
#endif

    /* A flag record that can't fit one piece of storage. */
    static const char long_version[80] =
        "1.0.0-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    c = full, c.firmware_version = long_version;
    CHECK(iof_init(&c) == IOF_ERR_CONFIG);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));

    /* A store that can't be read. */
    iof_test_platform_cut_power_at_write(port, 1, false);
    CHECK(platform.store_delete(platform.ctx, 0xffff) != 0);
    CHECK(iof_init(&full) == IOF_ERR_STORE);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    restart("1.0.0");
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    iof_test_platform_free(port);
}

/* A flag outside the declared list reads off and is ignored. */
static void test_undeclared_flag_number(void)
{
    new_device("1.0.0");
    CHECK(receive_set(10, both, 2, NULL, 0) == 0);
    call_count = 0;
    CHECK(!iof_flag_is_on(IOF_FLAG_COUNT));
    CHECK(!iof_flag_is_on((enum iof_flag)-1));
    iof_flag_confirm(IOF_FLAG_COUNT);
    iof_flag_fail(IOF_FLAG_COUNT);
    CHECK(no_calls());
    iof_test_platform_free(port);
}

/* The uptime moves to `seconds` and the platform's tick runs. */
static void tick_at(uint32_t seconds)
{
    iof_test_platform_set_uptime_s(port, seconds);
    iof_core_tick();
}

/* Before a start, tick and contact do nothing. */
static void test_tick_and_contact_before_a_start(void)
{
    new_device("1.0.0");
    iof_test_platform_power_on(port);
    struct iof_config incomplete = {&platform, NULL, "1.0.0", "r1", &key_1, 1};
    CHECK(iof_init(&incomplete) == IOF_ERR_CONFIG);
    writes = 0;
    tick_at(4000000000u);
    iof_core_contact();
    CHECK(writes == 0);
    CHECK(no_calls());
    iof_test_platform_free(port);
}

#ifdef IOF_CONTACT_LIMIT_NEVER

/* A limit of "never" turns the rule off: a trial flag that was read stays on however
 * long the device goes without contact, and the count writes no flash (IOF-31). */
static void test_never_reverts_for_lost_contact(void)
{
    new_device("1.0.0");
    CHECK(send_filter(10, 0) == 0);
    call_count = 0;
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    writes = 0;
    for (uint32_t s = 1; s <= 600; s++)
        tick_at(s);
    tick_at(4000000000u);
    iof_core_contact();
    CHECK(writes == 0);
    CHECK(no_calls());
    CHECK(filter_was_on_trial());
    iof_test_platform_free(port);
}

#else

/* What this build's contact settings lead to, worked out by hand. Each build's limit
 * is 60 seconds. */
#if IOF_CONTACT_LIMIT_S == 60 && IOF_CONTACT_SAVE_S == 59
/* Flash writes of the count in 60 seconds ticked one at a time: at 59. */
#define SAVES_IN_60_S 1
/* Boots, each ticked to the save interval, before the one where the limit passes: the
 * first saves 59, the second passes 60 at 118. */
#define BOOTS_UNDER_LIMIT 1
#elif IOF_CONTACT_LIMIT_S == 60 && IOF_CONTACT_SAVE_S == 10
/* At 10, 20, 30, 40, 50 and 60. */
#define SAVES_IN_60_S 6
/* Six boots save 60 in all; the seventh passes it. */
#define BOOTS_UNDER_LIMIT 6
#else
#error "Work out this build's expected values"
#endif

/* new-filter on trial under set 10, read since it turned on. */
static void read_filter_on_trial(void)
{
    CHECK(send_filter(10, 0) == 0);
    call_count = 0;
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
}

/* Past the limit without contact, a trial flag read since it turned on reverts, with
 * the reason revert and a revert number that a retry names. A trial flag not yet read
 * stays on trial, until it is read. Reaching the limit is not passing it (IOF-32). */
static void test_lost_contact_reverts_read_trial_flags(void)
{
    new_device("1.0.0");
    CHECK(receive_set(10, both, 2, NULL, 0) == 0);
    restart("1.0.0");
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    tick_at(60);
    CHECK(no_calls());
    tick_at(61);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(called_once(IOF_FLAG_NEW_FILTER, IOF_REASON_REVERT, false));

    /* new-modem was not read: it is still on trial. Read now, it reverts at the next
     * tick, its restart handler told so. */
    tick_at(62);
    CHECK(no_calls());
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    tick_at(63);
    CHECK(called_once(IOF_FLAG_NEW_MODEM, IOF_REASON_REVERT, true));
    restart("1.0.0");
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));

    /* The first revert was number 1. */
    CHECK(send_filter(11, 1) == 0);
    CHECK(called_once(IOF_FLAG_NEW_FILTER, IOF_REASON_CHANGE, false));
    iof_test_platform_free(port);
}

/* A confirmed flag does not revert for lost contact, and a flag that turns on trial
 * again starts with no read: it reverts only once read in its new trial. */
static void test_lost_contact_leaves_confirmed_and_new_trials(void)
{
    new_device("1.0.0");
    read_filter_on_trial();
    iof_flag_confirm(IOF_FLAG_NEW_FILTER);
    tick_at(61);
    CHECK(no_calls());
    CHECK(filter_is_confirmed());

    CHECK(receive_set(11, NULL, 0, NULL, 0) == 0);
    CHECK(send_filter(12, 0) == 0);
    call_count = 0;
    tick_at(62);
    CHECK(no_calls());
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    tick_at(63);
    CHECK(called_once(IOF_FLAG_NEW_FILTER, IOF_REASON_REVERT, false));
    iof_test_platform_free(port);
}

/* A read is saved at the next tick, so a flag read in an earlier boot and not since
 * still counts as read since it turned on. */
static void test_a_read_counts_across_restarts(void)
{
    new_device("1.0.0");
    read_filter_on_trial();
    tick_at(1);
    restart("1.0.0");
    tick_at(61);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(called_once(IOF_FLAG_NEW_FILTER, IOF_REASON_REVERT, false));
    iof_test_platform_free(port);
}

/* Powered-on time adds up across restarts, to the last save: each boot runs exactly
 * the save interval, and the limit passes in the boot after BOOTS_UNDER_LIMIT. Time
 * since the last save is lost at a restart (IOF-93). */
static void test_time_adds_up_across_restarts(void)
{
    new_device("1.0.0");
    read_filter_on_trial();
    for (int boot = 0; boot < BOOTS_UNDER_LIMIT; boot++) {
        tick_at(IOF_CONTACT_SAVE_S);
        restart("1.0.0");
        CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    }
    tick_at(IOF_CONTACT_SAVE_S);
    CHECK(called_once(IOF_FLAG_NEW_FILTER, IOF_REASON_REVERT, false));
    iof_test_platform_free(port);

    /* Boots shorter than the save interval save nothing, so the limit never passes. */
    new_device("1.0.0");
    read_filter_on_trial();
    for (int boot = 0; boot < 20; boot++) {
        tick_at(IOF_CONTACT_SAVE_S - 1);
        restart("1.0.0");
    }
    tick_at(60);
    CHECK(no_calls());
    CHECK(filter_was_on_trial());
    iof_test_platform_free(port);
}

/* Only powered-on time counts: the uptime starts again at each start, and the count
 * goes on from what was saved, not from the uptime before the power went off (IOF-92). */
static void test_powered_off_time_does_not_count(void)
{
    new_device("1.0.0");
    read_filter_on_trial();
    tick_at(IOF_CONTACT_SAVE_S);
    restart("1.0.0");
    tick_at(0);
    tick_at(60 - IOF_CONTACT_SAVE_S);
    CHECK(no_calls());
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    tick_at(61 - IOF_CONTACT_SAVE_S);
    CHECK(called_once(IOF_FLAG_NEW_FILTER, IOF_REASON_REVERT, false));
    iof_test_platform_free(port);

    /* Time before the start does not count either. */
    new_device("1.0.0");
    read_filter_on_trial();
    tick_at(1); /* saves the read */
    iof_test_platform_power_on(port);
    iof_test_platform_set_uptime_s(port, 1000);
    CHECK(start("1.0.0") == 0);
    tick_at(1060);
    CHECK(no_calls());
    CHECK(filter_was_on_trial());
    iof_test_platform_free(port);
}

/* The count is written to flash at the developer's interval: a build with a shorter
 * interval writes more often (IOF-129). */
static void test_saved_at_the_interval(void)
{
    new_device("1.0.0");
    writes = 0;
    for (uint32_t s = 1; s <= 60; s++)
        tick_at(s);
    CHECK(writes == SAVES_IN_60_S);
    iof_test_platform_free(port);
}

/* Contact starts the count again, writing flash only when the saved count is not
 * zero; a write that fails is made again at the next tick (IOF-32, IOF-93). */
static void test_contact_resets_the_count(void)
{
    new_device("1.0.0");
    read_filter_on_trial();
    tick_at(1); /* saves the read */
    writes = 0;
    tick_at(IOF_CONTACT_SAVE_S - 1);
    iof_core_contact();
    CHECK(writes == 0);
    tick_at(IOF_CONTACT_SAVE_S);
    CHECK(writes == 0); /* the count is 1 */
    tick_at(2 * IOF_CONTACT_SAVE_S);
    CHECK(writes == 1);
    iof_core_contact();
    CHECK(writes == 2);
    iof_core_contact();
    CHECK(writes == 2);
    tick_at(2 * IOF_CONTACT_SAVE_S + 60);
    CHECK(no_calls());
    tick_at(2 * IOF_CONTACT_SAVE_S + 61);
    CHECK(called_once(IOF_FLAG_NEW_FILTER, IOF_REASON_REVERT, false));
    iof_test_platform_free(port);

    /* The write of zero fails, and is made at the next tick: after a restart the count
     * starts from zero. */
    new_device("1.0.0");
    read_filter_on_trial();
    tick_at(IOF_CONTACT_SAVE_S);
    writes = 0;
    failing_writes = 1;
    iof_core_contact();
    CHECK(writes == 1);
    tick_at(IOF_CONTACT_SAVE_S);
    CHECK(writes == 2);
    restart("1.0.0");
    tick_at(60);
    CHECK(no_calls());
    CHECK(filter_was_on_trial());
    iof_test_platform_free(port);
}

/* A save that fails, of a read or of the count, is made again at the next tick. */
static void test_a_failed_save_is_tried_again(void)
{
    new_device("1.0.0");
    read_filter_on_trial();
    writes = 0;
    failing_writes = 1;
    tick_at(1); /* the read */
    tick_at(2);
    CHECK(writes == 2);
    failing_writes = 1;
    tick_at(IOF_CONTACT_SAVE_S); /* the count */
    tick_at(IOF_CONTACT_SAVE_S + 1);
    CHECK(writes == 4);
    restart("1.0.0");
    tick_at(60 - IOF_CONTACT_SAVE_S - 1);
    CHECK(no_calls());
    tick_at(60 - IOF_CONTACT_SAVE_S);
    CHECK(called_once(IOF_FLAG_NEW_FILTER, IOF_REASON_REVERT, false));
    iof_test_platform_free(port);
}

/* A read whose save fails in the tick that passes the limit still reverts the flag:
 * the read is known in memory, and off is the safe state (IOF-32, IOF-33). */
static void test_unsaved_read_still_reverts_for_lost_contact(void)
{
    new_device("1.0.0");
    read_filter_on_trial();
    failing_writes = 2; /* the count, then the read */
    tick_at(61);
    CHECK(failing_writes == 0);
    CHECK(called_once(IOF_FLAG_NEW_FILTER, IOF_REASON_REVERT, false));
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    iof_test_platform_free(port);
}

#endif

/* The firmware developer's own crash test, in place of the port's. */
static bool developer_says_crash;
static unsigned developer_handled_calls;

static bool developer_test(void *ctx)
{
    (void)ctx;
    return developer_says_crash;
}

static void developer_handled(void *ctx)
{
    (void)ctx;
    developer_says_crash = false;
    developer_handled_calls++;
}

/* A crash or watchdog reset, after which the device runs firmware `version`. */
static void crash(const char *version)
{
    iof_test_platform_crash(port);
    CHECK(start(version) == 0);
}

/* new-filter on trial and new-modem confirmed, both on, on firmware 1.0.0. */
static void filter_on_trial_modem_confirmed(void)
{
    new_device("1.0.0");
    CHECK(receive_set(10, both, 2, NULL, 0) == 0);
    restart("1.0.0");
    iof_flag_confirm(IOF_FLAG_NEW_MODEM);
}

/* A crash reverts the flags on trial that the firmware read as on in the boot that
 * crashed: a live flag and a restart flag, each off from that start. A trial flag not
 * read, and a confirmed flag read, stay on (IOF-25, IOF-27). */
static void test_crash_reverts_trial_flags_read_as_on(void)
{
    new_device("1.0.0");
    CHECK(receive_set(10, both, 2, NULL, 0) == 0);
    restart("1.0.0");
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    crash("1.0.0");
    CHECK(no_calls()); /* a start calls no firmware function */
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    CHECK(filter_was_on_trial()); /* not read, so not reverted; revert 2 */
    restart("1.0.0");
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    /* The crash's revert is number 1: a retry of it turns the restart flag on again. */
    struct flag retry_modem = {"new-modem", NULL, 0, 1};
    CHECK(receive_set(11, &retry_modem, 1, NULL, 0) == 0);
    CHECK(called_once(IOF_FLAG_NEW_MODEM, IOF_REASON_CHANGE, true));
    iof_test_platform_free(port);

    filter_on_trial_modem_confirmed();
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    crash("1.0.0");
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    crash("1.0.0");
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM)); /* still confirmed after a second crash */
    restart("1.0.0");
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    iof_test_platform_free(port);
}

/* A read counts only in the boot it was made in, and only while the flag is on the
 * trial that the crash ends: a flag read, turned off and put on a new trial is not
 * reverted unless it is read again. */
static void test_crash_counts_only_reads_of_this_trial(void)
{
    new_device("1.0.0");
    CHECK(send_filter(10, 0) == 0);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(receive_set(11, NULL, 0, NULL, 0) == 0);
    CHECK(send_filter(12, 0) == 0);
    crash("1.0.0");
    call_count = 0;
    CHECK(filter_was_on_trial());
    iof_test_platform_free(port);

    /* Read in the boot before, which ended in a restart that was no crash, and not in
     * the boot that crashed. The restart keeps retained memory. */
    new_device("1.0.0");
    platform.reset_was_crash = developer_test;
    platform.reset_handled = developer_handled;
    CHECK(send_filter(10, 0) == 0);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    developer_says_crash = false;
    crash("1.0.0");
    developer_says_crash = true;
    crash("1.0.0");
    call_count = 0;
    CHECK(filter_was_on_trial());
    iof_test_platform_free(port);
}

/* A power loss on its own reverts nothing, with the record of reads lost (IOF-26). */
static void test_power_loss_reverts_nothing(void)
{
    filter_on_trial_modem_confirmed();
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    restart("1.0.0");
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    CHECK(filter_was_on_trial());
    iof_test_platform_free(port);
}

/* After a crash, a record of reads that can't be read reverts every flag on trial,
 * read or not, and no confirmed flag (IOF-133, IOF-27). */
static void test_unreadable_marks_after_a_crash_revert_every_trial_flag(void)
{
    static const uint8_t fills[] = {0x00, 0xff, 0x55};
    for (size_t i = 0; i < sizeof fills; i++) {
        filter_on_trial_modem_confirmed();
        iof_test_platform_crash(port);
        memset(platform.retained, fills[i], platform.retained_len);
        CHECK(start("1.0.0") == 0);
        CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
        CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
        restart("1.0.0");
        CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
        CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
        iof_test_platform_free(port);
    }
}

/* After a crash, one damaged mark reverts every flag on trial, not only its own: the
 * other marks may be wrong too (IOF-133). Neither flag was read. */
static void test_one_unreadable_mark_after_a_crash_reverts_every_trial_flag(void)
{
    for (size_t damaged = 0; damaged < IOF_FLAG_COUNT; damaged++) {
        new_device("1.0.0");
        CHECK(receive_set(10, both, 2, NULL, 0) == 0);
        restart("1.0.0");
        iof_test_platform_crash(port);
        ((uint8_t *)platform.retained)[IOF_RETAINED_BYTES(damaged)] ^= 0x01;
        CHECK(start("1.0.0") == 0);
        CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
        CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));
        restart("1.0.0");
        CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
        CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));
        iof_test_platform_free(port);
    }
}

/* After a crash, a damaged mark of a confirmed flag still means no mark can be trusted:
 * the unread flag on trial reverts, and the confirmed flag stays on (IOF-27, IOF-133). */
static void test_damaged_mark_of_a_confirmed_flag_reverts_every_trial_flag(void)
{
    filter_on_trial_modem_confirmed();
    iof_test_platform_crash(port);
    ((uint8_t *)platform.retained)[IOF_RETAINED_BYTES(IOF_FLAG_NEW_MODEM)] ^= 0x01;
    CHECK(start("1.0.0") == 0);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    restart("1.0.0");
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    iof_test_platform_free(port);
}

/* After a crash, damage to any one bit of retained memory never saves a flag on trial
 * that was read: its mark, the header or the startup word, damaged, still reverts it
 * (IOF-25, IOF-133). */
static void test_damage_to_any_bit_still_reverts_a_read_trial_flag(void)
{
    for (size_t byte = 0; byte < 64; byte++) {
        filter_on_trial_modem_confirmed();
        CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
        iof_test_platform_crash(port);
        ((uint8_t *)platform.retained)[byte] ^= 0x01;
        CHECK(start("1.0.0") == 0);
        CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
        restart("1.0.0");
        CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
        iof_test_platform_free(port);
    }
}

/* A crash in the boot that updated the firmware: a flag confirmed and read under the
 * old firmware returns to trial and is not reverted, as it was not on trial when the
 * crash came (IOF-27, IOF-29). */
static void test_crash_with_firmware_update_keeps_a_confirmed_flag(void)
{
    filter_on_trial_modem_confirmed();
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    crash("2.0.0");
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    CHECK(filter_was_on_trial()); /* on trial, not read */
    iof_flag_fail(IOF_FLAG_NEW_MODEM);
    CHECK(called_once(IOF_FLAG_NEW_MODEM, IOF_REASON_REVERT, true)); /* now on trial */
    iof_test_platform_free(port);

#ifndef IOF_READ_MARKS_IN_FLASH
    /* With the record of reads lost too, only the flag on trial before reverts. */
    filter_on_trial_modem_confirmed();
    iof_test_platform_crash(port);
    memset(platform.retained, 0, platform.retained_len);
    CHECK(start("2.0.0") == 0);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    iof_flag_fail(IOF_FLAG_NEW_MODEM);
    CHECK(called_once(IOF_FLAG_NEW_MODEM, IOF_REASON_REVERT, true)); /* now on trial */
    iof_test_platform_free(port);
#endif
}

/* A start that fails after it began: the store can't be read. */
static void fail_start(void)
{
    iof_test_platform_crash(port);
    iof_test_platform_cut_power_at_write(port, 1, false);
    CHECK(platform.store_delete(platform.ctx, 0xffff) != 0);
    CHECK(start("1.0.0") == IOF_ERR_STORE);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));
}

/* A crash during a start makes the next start publish every flag as off, for that boot
 * only, so a fault in applying flags can't restart the device without end. States do
 * not change, and the flags are back at the start after. */
static void test_crash_during_startup_publishes_every_flag_off(void)
{
    filter_on_trial_modem_confirmed();
    fail_start();
    crash("1.0.0");
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    iof_flag_confirm(IOF_FLAG_NEW_FILTER); /* reads off, so ignored */
    crash("1.0.0");
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    CHECK(filter_was_on_trial());
    iof_test_platform_free(port);

    /* A power loss after a failed start is no crash: the flags are published. */
    filter_on_trial_modem_confirmed();
    fail_start();
    restart("1.0.0");
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    CHECK(filter_was_on_trial());
    iof_test_platform_free(port);
}

/* A crash at a store write of a start, as a fault would: the write lands, then the
 * start stops where it is. Armed by crash_at_write. */
static jmp_buf crash_point;
static unsigned writes_until_crash;

static int write_or_crash(void *ctx, uint32_t id, const void *data, size_t len)
{
    int rc = iof_test_platform_interface(port)->store_write(ctx, id, data, len);
    if (writes_until_crash > 0 && --writes_until_crash == 0)
        longjmp(crash_point, 1);
    return rc;
}

/* Starts firmware `version` and crashes at its n-th store write. */
static void crash_at_write(const char *version, unsigned n)
{
    writes_until_crash = n;
    platform.store_write = write_or_crash;
    if (setjmp(crash_point) == 0) {
        (void)start(version);
        CHECK(!"the start crashed");
    }
    platform.store_write = iof_test_platform_interface(port)->store_write;
}

/* Reads made in a boot that ended in no crash never count, even when the start after
 * it does not finish and a crash follows: the next start publishes every flag off for
 * one boot and reverts nothing, with or without a firmware update between. A flag
 * confirmed when it was read stays (IOF-25, IOF-27). */
static void test_crash_after_an_unfinished_start_ignores_reads_from_a_clean_boot(void)
{
    for (int update = 0; update < 2; update++) {
        for (int crashes = 0; crashes <= update; crashes++) {
            const char *version = update ? "2.0.0" : "1.0.0";
            filter_on_trial_modem_confirmed();
            platform.reset_was_crash = developer_test;
            platform.reset_handled = developer_handled;
            CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
            CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));

            /* A restart that is no crash, then a start that does not finish: it fails
             * to read the store, or crashes as the update returns new-modem to trial. */
            developer_says_crash = false;
            iof_test_platform_crash(port);
            if (crashes) {
                crash_at_write(version, 1);
            } else {
                iof_test_platform_cut_power_at_write(port, 1, false);
                CHECK(platform.store_delete(platform.ctx, 0xffff) != 0);
                CHECK(start(version) == IOF_ERR_STORE);
            }

            developer_says_crash = true;
            crash(version);
            CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
            CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));
            restart(version);
            CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
#ifdef IOF_READ_MARKS_IN_FLASH
            /* Marks in flash: a start that can't use the store can't save a boot number,
             * so the clean boot's reads count for the crash, which reverts new-filter. */
            if (!crashes) {
                CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
                iof_test_platform_free(port);
                continue;
            }
#endif
            CHECK(filter_was_on_trial());
            iof_test_platform_free(port);
        }
    }
}

/* Once a start has handled a crash, the crash's reads no longer count, even when that
 * start does not finish: a flag confirmed when it was read, returned to trial by a
 * firmware update, is not reverted by a crash during the start (IOF-27). */
static void test_crash_during_a_start_that_handled_a_crash(void)
{
    filter_on_trial_modem_confirmed();
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    iof_test_platform_crash(port);
    /* After the boot record, if any, two writes save new-filter's revert and the next
     * returns new-modem to trial. */
    crash_at_write("2.0.0", BOOT_WRITES + 3);
    crash("2.0.0");
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    restart("2.0.0");
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    iof_flag_fail(IOF_FLAG_NEW_MODEM);
    CHECK(called_once(IOF_FLAG_NEW_MODEM, IOF_REASON_REVERT, true)); /* now on trial */
    iof_test_platform_free(port);
}

/* A restart flag's value holds for the whole boot, so a new trial in the boot it was
 * read in keeps the read: turned off and on again, it still reverts after a crash
 * (IOF-25). */
static void test_restart_flag_given_a_new_trial_keeps_its_read(void)
{
    new_device("1.0.0");
    CHECK(receive_set(10, &modem, 1, NULL, 0) == 0);
    restart("1.0.0");
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    CHECK(receive_set(11, NULL, 0, NULL, 0) == 0);
    CHECK(receive_set(12, &modem, 1, NULL, 0) == 0);
    crash("1.0.0");
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    restart("1.0.0");
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    /* Reverted with reason reset, revert 1: a retry of it turns the flag on again. */
    struct flag retry_modem = {"new-modem", NULL, 0, 1};
    CHECK(receive_set(13, &retry_modem, 1, NULL, 0) == 0);
    CHECK(called_once(IOF_FLAG_NEW_MODEM, IOF_REASON_CHANGE, true));
    iof_test_platform_free(port);
}

/* A crash revert that can't be saved fails the start with every flag off, and keeps
 * the record of reads and the crash for the next start. A crash then reverts the flag
 * and, being a crash during startup, publishes every flag off for that boot. A power
 * cut instead loses the revert: the flag stays on trial. */
static void test_crash_revert_that_cannot_be_saved(void)
{
    for (int then_crash = 0; then_crash < 2; then_crash++) {
        filter_on_trial_modem_confirmed();
        CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
        iof_test_platform_crash(port);
        iof_test_platform_cut_power_at_write(port, 1, false);
        CHECK(start("1.0.0") == IOF_ERR_STORE);
        CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
        CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));
        if (then_crash) {
            crash("1.0.0");
            CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));
            restart("1.0.0");
            CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
        } else {
            restart("1.0.0");
            CHECK(filter_was_on_trial());
        }
        CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
        iof_test_platform_free(port);
    }
}

/* The crash test can be replaced: the agent asks the developer's test, not the port's,
 * and calls the developer's reset_handled once after a crash's reverts (IOF-128). */
static void test_crash_test_can_be_replaced(void)
{
    new_device("1.0.0");
    platform.reset_was_crash = developer_test;
    platform.reset_handled = developer_handled;
    developer_handled_calls = 0;
    CHECK(send_filter(10, 0) == 0);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));

    /* The port reports a crash; the developer's test does not. */
    developer_says_crash = false;
    crash("1.0.0");
    CHECK(developer_handled_calls == 0);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));

    /* The developer's test reports a crash. */
    developer_says_crash = true;
    crash("1.0.0");
    CHECK(developer_handled_calls == 1);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    restart("1.0.0");
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(developer_handled_calls == 1);
    iof_test_platform_free(port);
}

/* The read marks need IOF_RETAINED_BYTES of retained memory in 4-byte words: for two
 * flags, 20. Less, or memory not on a word boundary, fails the start. */
static void test_retained_memory_too_small_or_unaligned(void)
{
    CHECK(IOF_RETAINED_BYTES(IOF_FLAG_COUNT) == 20);
    new_device("1.0.0");
    CHECK(send_filter(10, 0) == 0);
    iof_test_platform_power_on(port);
    platform.retained_len = 19;
    CHECK(start("1.0.0") == IOF_ERR_CONFIG);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    platform.retained_len = 20;
    platform.retained = (uint8_t *)iof_test_platform_interface(port)->retained + 1;
    CHECK(start("1.0.0") == IOF_ERR_CONFIG);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    platform.retained = iof_test_platform_interface(port)->retained;
    CHECK(start("1.0.0") == 0);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    iof_test_platform_free(port);
}

#ifdef IOF_READ_MARKS_IN_FLASH
/* Read marks in flash, for a chip that clears memory on a watchdog reset
 * (design/agent.md, Crash detection and read marks). */

/* A crash that clears retained memory, after which the device runs firmware 1.0.0. */
static void crash_clearing_memory(void)
{
    iof_test_platform_crash(port);
    memset(platform.retained, 0, platform.retained_len);
    CHECK(start("1.0.0") == 0);
}

/* A start writes flash twice, the boot record as starting then as done, and a boot
 * writes one mark for each flag on trial first read as on, and no more: none for a
 * second read, a confirmed flag or a flag that reads off. */
static void test_flash_writes_of_a_boot(void)
{
    filter_on_trial_modem_confirmed();
    writes = 0;
    restart("1.0.0");
    CHECK(writes == 2);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(writes == 3);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    CHECK(writes == 3);
    restart("1.0.0");
    CHECK(writes == 5);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(writes == 6);
    iof_test_platform_free(port);

    new_device("1.0.0");
    writes = 0;
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(writes == 0);
    iof_test_platform_free(port);
}

/* A crash during a start, once it has saved its boot record, makes the next start
 * publish every flag off for one boot even when the crash clears retained memory, and
 * the reads of the boot whose crash that start was handling still count, after any
 * number of such starts (design/agent.md, Startup). */
static void test_crash_during_startup_clearing_memory_publishes_every_flag_off(void)
{
    for (int read = 0; read < 2; read++) {
        filter_on_trial_modem_confirmed();
        if (read)
            CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
        iof_test_platform_crash(port);
        memset(platform.retained, 0, platform.retained_len);
        for (int starts = 0; starts < 2; starts++) {
            crash_at_write("1.0.0", 1); /* the boot record, saved as starting */
            iof_test_platform_crash(port);
            memset(platform.retained, 0, platform.retained_len);
        }
        CHECK(start("1.0.0") == 0);
        CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
        CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));
        crash_clearing_memory();
        CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
        if (read)
            CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
        else
            CHECK(filter_was_on_trial());
        iof_test_platform_free(port);
    }
}

/* A start whose boot record can't be saved as done still succeeds, and a crash in its
 * boot is then taken as one during startup: every flag reads off for the next. */
static void test_a_start_not_saved_as_done(void)
{
    filter_on_trial_modem_confirmed();
    iof_test_platform_power_on(port);
    landing_writes = 1; /* the boot record as starting */
    failing_writes = 1; /* as done */
    CHECK(start("1.0.0") == 0);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    crash_clearing_memory();
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    restart("1.0.0");
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    CHECK(filter_was_on_trial());
    iof_test_platform_free(port);
}

/* A crash that clears memory reverts the flags on trial read as on in the boot that
 * crashed, and no others: not a confirmed flag read, not a flag on trial left unread,
 * and not one read only in an earlier boot, whose mark is kept but ignored (IOF-25,
 * IOF-27, IOF-133). */
static void test_crash_clearing_memory_reverts_flags_read_in_that_boot(void)
{
    filter_on_trial_modem_confirmed();
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    crash_clearing_memory();
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    restart("1.0.0");
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    iof_test_platform_free(port);

    new_device("1.0.0");
    CHECK(receive_set(10, both, 2, NULL, 0) == 0);
    restart("1.0.0");
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    crash_clearing_memory();
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    CHECK(filter_was_on_trial());
    iof_test_platform_free(port);

    new_device("1.0.0");
    CHECK(send_filter(10, 0) == 0);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    restart("1.0.0");
    crash_clearing_memory();
    CHECK(filter_was_on_trial());
    iof_test_platform_free(port);
}

/* A firmware thread that reads new-filter during the store write `read_at` writes
 * from now, as the lock allows: it waits for the agent's lock when that is held, as a
 * thread would, and reads when the lock is released. */
static unsigned read_at;
static bool read_waiting;
static int read_result = -1;

static void read_filter(void)
{
    read_result = iof_flag_is_on(IOF_FLAG_NEW_FILTER);
}

static int write_with_a_read(void *ctx, uint32_t id, const void *data, size_t len)
{
    if (read_at > 0 && --read_at == 0) {
        if (iof_test_platform_lock_depth(port) > 0)
            read_waiting = true;
        else
            read_filter();
    }
    return iof_test_platform_interface(port)->store_write(ctx, id, data, len);
}

static void unlock_then_read(void *ctx)
{
    iof_test_platform_interface(port)->unlock(ctx);
    if (read_waiting && iof_test_platform_lock_depth(port) == 0) {
        read_waiting = false;
        read_filter();
    }
}

/* A first read made while a start saves its boot as done waits for that write, so the
 * boot record and the flag's record both stay whole: the next crash reverts the flag
 * read and keeps the confirmed flag and the held set (IOF-132, IOF-133). */
static void test_a_read_during_the_last_write_of_a_start(void)
{
    filter_on_trial_modem_confirmed();
    iof_test_platform_power_on(port);
    platform.store_write = write_with_a_read;
    platform.unlock = unlock_then_read;
    read_at = 2; /* the boot record, saved as done */
    read_result = -1;
    CHECK(start("1.0.0") == 0);
    CHECK(read_result == 1);
    platform.store_write = count_write;
    platform.unlock = iof_test_platform_interface(port)->unlock;
    crash_clearing_memory();
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    restart("1.0.0");
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    iof_test_platform_free(port);
}

static bool in_an_interrupt(void *ctx)
{
    (void)ctx;
    return true;
}

/* The first read of a flag on trial in a boot that can't write its mark, in an
 * interrupt or when the write fails, returns off and marks nothing, so a crash after it
 * reverts nothing. A later read that writes the mark returns on, and once the flag is
 * marked a read in an interrupt does too. A confirmed flag needs no mark. */
static void test_a_read_whose_mark_cannot_be_written_returns_off(void)
{
    for (int fails = 0; fails < 2; fails++) {
        filter_on_trial_modem_confirmed();
        restart("1.0.0");
        writes = 0;
        if (fails)
            failing_writes = 1;
        else
            platform.in_interrupt = in_an_interrupt;
        CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
        CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
        CHECK(writes == (unsigned)fails); /* a write that failed */
        platform.in_interrupt = iof_test_platform_interface(port)->in_interrupt;
        crash_clearing_memory();
        CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));

        writes = 0;
        if (fails)
            failing_writes = 1;
        else
            platform.in_interrupt = in_an_interrupt;
        CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
        platform.in_interrupt = iof_test_platform_interface(port)->in_interrupt;
        CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
        CHECK(writes == (unsigned)fails + 1);
        platform.in_interrupt = in_an_interrupt;
        CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
        platform.in_interrupt = iof_test_platform_interface(port)->in_interrupt;
        crash_clearing_memory();
        CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
        CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
        iof_test_platform_free(port);
    }
}

/* A live flag read on trial, then turned off and on again in the same boot, loses its
 * mark, so a crash reverts it only for a read of its new trial. */
static void test_a_new_trial_in_the_boot_clears_the_mark(void)
{
    for (int read_again = 0; read_again < 2; read_again++) {
        new_device("1.0.0");
        CHECK(send_filter(10, 0) == 0);
        CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
        CHECK(receive_set(11, NULL, 0, NULL, 0) == 0);
        CHECK(send_filter(12, 0) == 0);
        if (read_again)
            CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
        crash_clearing_memory();
        call_count = 0;
        if (read_again)
            CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
        else
            CHECK(filter_was_on_trial());
        iof_test_platform_free(port);
    }
}

/* A start whose boot number can't be saved fails with every flag off, and the next
 * start that can save it publishes them (design/agent.md, Startup). */
static void test_a_boot_number_that_cannot_be_saved(void)
{
    filter_on_trial_modem_confirmed();
    iof_test_platform_power_on(port);
    failing_writes = 1;
    CHECK(start("1.0.0") == IOF_ERR_STORE);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    restart("1.0.0");
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    CHECK(filter_was_on_trial());
    iof_test_platform_free(port);
}

/* After a crash, when the boot that ended can't be told, as when the boot record is
 * missing, every flag on trial reverts, read or not, and no confirmed flag (IOF-133).
 * Nor can it be told whether that boot's start finished, so every flag reads off for
 * the boot. */
static void test_unknown_boot_after_a_crash_reverts_every_trial_flag(void)
{
    new_device("1.0.0");
    CHECK(receive_set(10, both, 2, NULL, 0) == 0);
    restart("1.0.0");
    iof_flag_confirm(IOF_FLAG_NEW_MODEM);
    iof_test_platform_crash(port);
    CHECK(platform.store_delete(platform.ctx, 0x0006) == 0); /* the boot record */
    CHECK(start("1.0.0") == 0);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    restart("1.0.0");
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_MODEM));
    iof_test_platform_free(port);
}

#endif

int main(void)
{
    test_receive_outcomes();
    test_receive_refusals();
    test_off_to_trial();
    test_trial_to_confirmed();
    test_trial_to_reverted();
    test_confirmed_to_trial_on_firmware_change();
    test_trial_or_confirmed_to_off();
    test_version_leaving_limits_offline();
    test_version_limits();
    test_retry_clears_only_the_revert_it_names();
    test_retry_outside_limits();
    test_restart_flag();
    test_restart_flag_waiting_is_not_confirmed();
    test_one_set_changes_both_kinds();
    test_callback_calls_the_agent();
    test_power_cut_after_the_commit();
    test_confirm_and_fail_without_storage();
    test_init_needs_every_field();
    test_undeclared_flag_number();
    test_tick_and_contact_before_a_start();
#ifdef IOF_CONTACT_LIMIT_NEVER
    test_never_reverts_for_lost_contact();
#else
    test_lost_contact_reverts_read_trial_flags();
    test_lost_contact_leaves_confirmed_and_new_trials();
    test_a_read_counts_across_restarts();
    test_time_adds_up_across_restarts();
    test_powered_off_time_does_not_count();
    test_saved_at_the_interval();
    test_contact_resets_the_count();
    test_a_failed_save_is_tried_again();
    test_unsaved_read_still_reverts_for_lost_contact();
#endif
    test_crash_reverts_trial_flags_read_as_on();
    test_crash_counts_only_reads_of_this_trial();
    test_power_loss_reverts_nothing();
#ifndef IOF_READ_MARKS_IN_FLASH
    /* Marks kept in retained memory, damaged there. */
    test_unreadable_marks_after_a_crash_revert_every_trial_flag();
    test_one_unreadable_mark_after_a_crash_reverts_every_trial_flag();
    test_damaged_mark_of_a_confirmed_flag_reverts_every_trial_flag();
#endif
    test_damage_to_any_bit_still_reverts_a_read_trial_flag();
    test_crash_with_firmware_update_keeps_a_confirmed_flag();
    test_crash_during_startup_publishes_every_flag_off();
    test_crash_after_an_unfinished_start_ignores_reads_from_a_clean_boot();
    test_crash_during_a_start_that_handled_a_crash();
    test_restart_flag_given_a_new_trial_keeps_its_read();
    test_crash_revert_that_cannot_be_saved();
    test_crash_test_can_be_replaced();
    test_retained_memory_too_small_or_unaligned();
#ifdef IOF_READ_MARKS_IN_FLASH
    test_flash_writes_of_a_boot();
    test_crash_clearing_memory_reverts_flags_read_in_that_boot();
    test_a_read_whose_mark_cannot_be_written_returns_off();
    test_a_boot_number_that_cannot_be_saved();
    test_unknown_boot_after_a_crash_reverts_every_trial_flag();
    test_a_new_trial_in_the_boot_clears_the_mark();
    test_crash_during_startup_clearing_memory_publishes_every_flag_off();
    test_a_start_not_saved_as_done();
    test_a_read_during_the_last_write_of_a_start();
#endif
    return failures != 0;
}
