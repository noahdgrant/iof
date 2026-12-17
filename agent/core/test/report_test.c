/* Reports through iof_core_report_take and iof_core_report_delivered, on the test platform
 * (Report in design/protocol/decisions/2026-12-09-flag-identifiers.md; design/agent.md).
 * The test firmware has a live flag,
 * new-filter, and a restart flag, new-modem; the device is "d" on hardware "r1" and
 * holds key 1. Signatures are checked by a stand-in that accepts every one unless a
 * test says otherwise. Takes the path of protocol/vectors/report. */
#include <stdlib.h>
#include <string.h>

#include "check.h"
#include "flag_set_support.h"
#include "iof/core.h"
#include "iof/test_platform.h"
#include "store.h"

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag;
    (void)reason;
}

void iof_app_restart_pending(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag;
    (void)reason;
}

/* Calls of iof_app_report_ready since the last check. */
static unsigned ready_calls;

void iof_app_report_ready(void)
{
    ready_calls++;
}

static bool ready_once(void)
{
    bool ok = ready_calls == 1;
    ready_calls = 0;
    return ok;
}

static bool not_ready(void)
{
    bool ok = ready_calls == 0;
    ready_calls = 0;
    return ok;
}

static struct iof_test_platform *port;
static struct iof_platform platform;
static bool signatures_valid;

static int accept_signature(void *ctx, const uint8_t *key, const struct iof_part *parts,
                            size_t count, const uint8_t *signature)
{
    (void)ctx, (void)key, (void)parts, (void)count, (void)signature;
    return signatures_valid ? 0 : -1;
}

static const uint8_t point[65] = {0x04};
static const struct iof_key key_1 = {1, point};

static int start(const char *version)
{
    struct iof_config config = {&platform, "d", version, "r1", &key_1, 1};
    ready_calls = 0;
    int rc = iof_init(&config);
    return rc;
}

static void new_device(void)
{
    port = iof_test_platform_new(128, 64);
    platform = *iof_test_platform_interface(port);
    platform.verify_p256 = accept_signature;
    signatures_valid = true;
    CHECK(start("1.0") == 0);
}

static void restart(const char *version)
{
    iof_test_platform_power_on(port);
    CHECK(start(version) == 0);
}

/* Bytes from hex such as "a1 01 02", appended to `out` at `*n`. */
static void hex(uint8_t *out, size_t *n, const char *text)
{
    unsigned byte;
    int used;
    while (sscanf(text, " %2x%n", &byte, &used) == 1) {
        out[(*n)++] = (uint8_t)byte;
        text += used;
    }
}

/* A CBOR text string, appended to `out` at `*n`. */
static void text(uint8_t *out, size_t *n, const char *s)
{
    *n += cbor_head(out + *n, 3, strlen(s));
    memcpy(out + *n, s, strlen(s));
    *n += strlen(s);
}

/* The report expected: built up by the test, then compared with what the core gives. */
static uint8_t want[512];
static size_t want_len;

static void w(const char *bytes)
{
    hex(want, &want_len, bytes);
}

static void wt(const char *s)
{
    text(want, &want_len, s);
}

/* The take number of the report `took` last matched. */
static uint64_t take_number;

/* Takes the pending report: it is `want` with sequence number `sequence`, followed by a
 * take number (key 9), which is kept in `take_number`. */
static bool took(uint32_t sequence)
{
    uint8_t got[512];
    size_t len = 0;
    uint32_t seq = 0xffffffffu;
    int rc = iof_core_report_take(got, sizeof got, &len, &seq);
    bool ok = rc == 0 && seq == sequence && len > want_len + 1 &&
              memcmp(got, want, want_len) == 0 && got[want_len] == 0x09;
    /* The take number is a CBOR unsigned integer that ends the report. */
    if (ok) {
        uint8_t head = got[want_len + 1];
        size_t bytes = head < 24 ? 0 : (size_t)1 << (head - 24);
        ok = head < 28 && len == want_len + 2 + bytes;
        take_number = head < 24 ? head : 0;
        for (size_t i = 0; ok && i < bytes; i++)
            take_number = take_number << 8 | got[want_len + 2 + i];
    }
    if (!ok) {
        printf("took rc %d sequence %u, %zu bytes:", rc, (unsigned)seq, len);
        for (size_t i = 0; i < len; i++)
            printf(" %02x", got[i]);
        printf("\n");
    }
    want_len = 0;
    return ok;
}

static bool nothing_to_take(void)
{
    uint8_t got[512];
    size_t len = 0;
    uint32_t seq = 0;
    return iof_core_report_take(got, sizeof got, &len, &seq) == IOF_ERR_NO_REPORT;
}

/* The start of a report of protocol version [2, 1] from device "d": its map head of
 * `entries`, then the sequence number. */
static void report_head(unsigned entries, uint32_t sequence)
{
    /* And the take number, which `took` checks. */
    want_len += cbor_head(want + want_len, 5, entries + 1);
    w("00 82 02 01 01 61 64 02");
    want_len += cbor_head(want + want_len, 0, sequence);
}

/* The full report's key 4, from firmware `version` on hardware "r1". */
static void full_part(const char *version)
{
    w("04 a3 00");
    wt(version);
    w("01");
    wt("r1");
    w("02 82 82");
    wt("new-filter");
    w("f4 82");
    wt("new-modem");
    w("f5");
}

/* A state of flag `name` that is not reverted: {0: name, 1: state}. */
static void state(const char *name, unsigned value)
{
    w("a2 00");
    wt(name);
    want_len += cbor_head(want + want_len, 0, 1);
    want_len += cbor_head(want + want_len, 0, value);
}

/* A reverted state, with its reason and revert number. */
static void reverted(const char *name, unsigned reason, unsigned number)
{
    w("a4 00");
    wt(name);
    w("01 03 03");
    want_len += cbor_head(want + want_len, 0, reason);
    w("04");
    want_len += cbor_head(want + want_len, 0, number);
}

/* Signs `payload` and delivers it. */
static int receive_payload(const uint8_t *payload, size_t len)
{
    uint8_t message[512];
    return iof_core_receive(message, cose_wrap(message, esp256_kid_1, sizeof esp256_kid_1,
                                               payload, len));
}

/* Delivers set `number` for device "d" listing the flags named, asking for a full
 * report when `full`. */
static int receive_set(uint64_t number, const char *const *names, size_t count, bool full)
{
    uint8_t payload[256];
    size_t n = 0;
    n += cbor_head(payload + n, 5, full ? 6 : 5);
    hex(payload, &n, "00 82 01 00 01 61 64 02");
    n += cbor_head(payload + n, 0, number);
    hex(payload, &n, "03");
    n += cbor_head(payload + n, 4, count);
    for (size_t i = 0; i < count; i++) {
        hex(payload, &n, "a1 00");
        text(payload, &n, names[i]);
    }
    hex(payload, &n, "04 80");
    if (full)
        hex(payload, &n, "05 f5");
    return receive_payload(payload, n);
}

static const char *const filter[] = {"new-filter"};
static const char *const modem[] = {"new-modem"};

/* The first report taken and delivered: the full one, sequence 0. */
static void deliver_first_report(void)
{
    uint8_t got[512];
    size_t len;
    uint32_t seq = 1;
    CHECK(iof_core_report_take(got, sizeof got, &len, &seq) == 0);
    CHECK(seq == 0);
    iof_core_report_delivered(0);
    ready_calls = 0;
}

/* First start: a full report with every declared flag and the key IDs, signalled at
 * the end of the start. Taken again before delivery, it is the same. Once delivered,
 * nothing is pending, and a restart adds nothing to the link (IOF-19, IOF-136). */
static void test_full_report_on_first_start(void)
{
    new_device();
    CHECK(ready_once());
    for (int i = 0; i < 2; i++) {
        report_head(6, 0);
        full_part("1.0");
        w("05 82");
        state("new-filter", 0);
        state("new-modem", 0);
        w("07 81 01");
        CHECK(took(0));
    }
    iof_core_report_delivered(1); /* not the report taken */
    iof_core_report_delivered(0);
    CHECK(nothing_to_take());
    CHECK(not_ready());
    restart("1.0");
    CHECK(not_ready());
    CHECK(nothing_to_take());
    iof_test_platform_free(port);
}

/* After a firmware version change, a full report from the new version, due again after
 * a restart until it is delivered. */
static void test_full_report_after_a_firmware_version_change(void)
{
    new_device();
    deliver_first_report();
    restart("1.1");
    CHECK(ready_once());
    for (int i = 0; i < 2; i++) {
        if (i == 1) {
            restart("1.1");
            CHECK(ready_once());
        }
        report_head(6, 1);
        full_part("1.1");
        w("05 82");
        state("new-filter", 0);
        state("new-modem", 0);
        w("07 81 01");
        CHECK(took(1));
    }
    iof_core_report_delivered(1);
    restart("1.1");
    CHECK(not_ready());
    CHECK(nothing_to_take());
    iof_test_platform_free(port);
}

/* A set that asks for a full report gets one, with the held set number, even when it
 * is the set already held (IOF-126). */
static void test_full_report_when_a_set_asks(void)
{
    new_device();
    deliver_first_report();
    CHECK(receive_set(7, filter, 1, true) == 0);
    CHECK(ready_once());
    report_head(7, 1);
    w("03 07");
    full_part("1.0");
    w("05 82");
    state("new-filter", 1);
    state("new-modem", 0);
    w("07 81 01");
    CHECK(took(1));
    iof_core_report_delivered(1);

    CHECK(receive_set(7, filter, 1, true) == 0);
    CHECK(ready_once());
    report_head(7, 2);
    w("03 07");
    full_part("1.0");
    w("05 82");
    state("new-filter", 1);
    state("new-modem", 0);
    w("07 81 01");
    CHECK(took(2));
    iof_test_platform_free(port);
}

/* A set that changes a flag and asks for a full report gets one after a restart too,
 * though the flag's change waits in the store and the report names the held set. */
static void test_full_report_asked_for_survives_a_restart(void)
{
    new_device();
    deliver_first_report();
    CHECK(receive_set(7, filter, 1, true) == 0);
    restart("1.0");
    CHECK(ready_once());
    report_head(7, 1);
    w("03 07");
    full_part("1.0");
    w("05 82");
    state("new-filter", 1);
    state("new-modem", 0);
    w("07 81 01");
    CHECK(took(1));
    iof_core_report_delivered(1);
    restart("1.0");
    CHECK(nothing_to_take());
    iof_test_platform_free(port);
}

/* A set that changes a flag and asks for a full report, with the power cut at each
 * store write it makes: after the restart, if the set is held the report is full. A
 * report that names the held set without its full part would make IoF stop offering the
 * set, and the request would be lost. */
static void test_full_report_asked_for_survives_a_power_cut(void)
{
    for (unsigned n = 1;; n++) {
        for (int completes = 0; completes < 2; completes++) {
            new_device();
            deliver_first_report();
            iof_test_platform_cut_power_at_write(port, n, completes);
            (void)receive_set(7, filter, 1, true);
            if (!iof_test_platform_power_is_cut(port)) {
                iof_test_platform_free(port);
                return;
            }
            iof_test_platform_power_on(port);
            CHECK(start("1.0") == 0);
            uint8_t got[512];
            size_t len = 0;
            uint32_t seq = 0;
            int rc = iof_core_report_take(got, sizeof got, &len, &seq);
            bool held = rc == 0 && len > 12 && memcmp(got + 10, "\x03\x07", 2) == 0;
            if (held) {
                report_head(7, 1);
                w("03 07");
                full_part("1.0");
                w("05 82");
                state("new-filter", 1);
                state("new-modem", 0);
                w("07 81 01");
                /* Then the take number. */
                bool full = seq == 1 && len > want_len && memcmp(got, want, want_len) == 0;
                want_len = 0;
                if (!full)
                    printf("power cut at write %u (completes %d): set 7 held, report not full\n",
                           n, completes);
                CHECK(full);
            }
            iof_test_platform_free(port);
        }
    }
}

/* The set already held asks again for a full report, and the request can't be saved:
 * the receive fails and nothing is reported, so the set is not reported held and IoF
 * offers it again. */
static void test_a_full_report_request_that_cannot_be_saved(void)
{
    new_device();
    deliver_first_report();
    CHECK(receive_set(7, filter, 1, false) == 0);
    report_head(5, 1);
    w("03 07 05 81");
    state("new-filter", 1);
    CHECK(took(1));
    iof_core_report_delivered(1);
    ready_calls = 0;
    iof_test_platform_cut_power_at_write(port, 1, false);
    CHECK(receive_set(7, filter, 1, true) == IOF_ERR_STORE);
    CHECK(not_ready());
    CHECK(nothing_to_take());
    iof_test_platform_free(port);
}

/* Changes accumulate in one report, with one sequence number, until it is delivered,
 * across a power cycle too. The firmware is told of each, and the agent sends nothing
 * by itself (IOF-101). The revert carries its reason (IOF-22). */
static void test_changes_accumulate_until_delivered(void)
{
    new_device();
    deliver_first_report();
    CHECK(receive_set(7, filter, 1, false) == 0);
    CHECK(ready_once());
    report_head(5, 1);
    w("03 07 05 81");
    state("new-filter", 1);
    CHECK(took(1));

    iof_flag_fail(IOF_FLAG_NEW_FILTER);
    CHECK(ready_once());
    for (int i = 0; i < 2; i++) {
        if (i == 1) {
            restart("1.0");
            CHECK(ready_once());
        }
        report_head(5, 1);
        w("03 07 05 81");
        reverted("new-filter", 2, 1);
        CHECK(took(1));
    }
    iof_core_report_delivered(1);
    CHECK(nothing_to_take());
    restart("1.0");
    CHECK(not_ready());
    CHECK(nothing_to_take());
    iof_test_platform_free(port);
}

/* A change made after the report was taken is not delivered with it: it is pending
 * still, in the next report, and the firmware is told again. So is a change taken in two
 * states before delivery, as the device server may have acknowledged the first. */
static void test_a_change_after_the_take_stays_pending(void)
{
    for (int retaken = 0; retaken < 2; retaken++) {
        new_device();
        deliver_first_report();
        CHECK(receive_set(7, filter, 1, false) == 0);
        CHECK(ready_once());
        report_head(5, 1);
        w("03 07 05 81");
        state("new-filter", 1);
        CHECK(took(1));
        iof_flag_confirm(IOF_FLAG_NEW_FILTER);
        CHECK(ready_once());
        if (retaken) {
            report_head(5, 1);
            w("03 07 05 81");
            state("new-filter", 2);
            CHECK(took(1));
        }
        iof_core_report_delivered(1);
        CHECK(ready_once());
        report_head(5, 2);
        w("03 07 05 81");
        state("new-filter", 2);
        CHECK(took(2));
        iof_core_report_delivered(2);
        CHECK(nothing_to_take());
        CHECK(not_ready());
        iof_test_platform_free(port);
    }
}

/* A change that a first take left out, though taken again before the delivery, stays
 * pending: the device server may have acknowledged the first take. */
static void test_an_item_added_on_a_retake_stays_pending(void)
{
    new_device();
    deliver_first_report();
    CHECK(receive_set(7, filter, 1, false) == 0);
    report_head(5, 1);
    w("03 07 05 81");
    state("new-filter", 1);
    CHECK(took(1));
    CHECK(receive_set(8, (const char *const[]){"new-filter", "new-modem"}, 2, false) == 0);
    report_head(5, 1);
    w("03 08 05 82");
    state("new-filter", 1);
    w("a3 00");
    wt("new-modem");
    w("01 01 02 f5");
    CHECK(took(1));
    iof_core_report_delivered(1);
    report_head(5, 2);
    w("03 08 05 81 a3 00");
    wt("new-modem");
    w("01 01 02 f5");
    CHECK(took(2));
    iof_core_report_delivered(2);
    CHECK(nothing_to_take());
    iof_test_platform_free(port);
}

/* A delivery whose change can't be saved leaves the change pending, reported again
 * after a restart under the sequence number last saved. */
static void test_a_delivery_that_cannot_be_saved(void)
{
    new_device();
    deliver_first_report();
    CHECK(receive_set(7, filter, 1, false) == 0);
    report_head(5, 1);
    w("03 07 05 81");
    state("new-filter", 1);
    CHECK(took(1));
    iof_test_platform_cut_power_at_write(port, 1, false);
    iof_core_report_delivered(1);
    report_head(5, 2);
    w("03 07 05 81");
    state("new-filter", 1);
    CHECK(took(2));
    restart("1.0");
    report_head(5, 1);
    w("03 07 05 81");
    state("new-filter", 1);
    CHECK(took(1));
    iof_test_platform_free(port);
}

/* The set already held, received again, produces a report of the held number, though
 * nothing changed (IOF-114). */
static void test_the_set_already_held_produces_a_report(void)
{
    new_device();
    deliver_first_report();
    CHECK(receive_set(7, NULL, 0, false) == 0);
    CHECK(ready_once());
    report_head(4, 1);
    w("03 07");
    CHECK(took(1));
    iof_core_report_delivered(1);
    CHECK(nothing_to_take());

    CHECK(receive_set(7, NULL, 0, false) == 0);
    CHECK(ready_once());
    report_head(4, 2);
    w("03 07");
    CHECK(took(2));
    iof_test_platform_free(port);
}

/* A restart flag's change waits for a restart, and the report says so (IOF-88). */
static void test_restart_flag_waiting(void)
{
    new_device();
    deliver_first_report();
    CHECK(receive_set(7, modem, 1, false) == 0);
    report_head(5, 1);
    w("03 07 05 81 a3 00");
    wt("new-modem");
    w("01 01 02 f5");
    CHECK(took(1));
    restart("1.0");
    report_head(5, 1);
    w("03 07 05 81");
    state("new-modem", 1);
    CHECK(took(1));
    iof_test_platform_free(port);
}

/* A restart flag shown as waiting is shown running once the device restarts, even
 * when the report that showed it waiting was delivered: the restart signals a report
 * that no longer says it waits. One restart is enough, and a second adds nothing to
 * the link (IOF-88). */
static void test_restart_flag_running_after_the_restart(void)
{
    new_device();
    deliver_first_report();
    CHECK(receive_set(7, modem, 1, false) == 0);
    CHECK(ready_once());
    report_head(5, 1);
    w("03 07 05 81 a3 00");
    wt("new-modem");
    w("01 01 02 f5");
    CHECK(took(1));
    iof_core_report_delivered(1);
    CHECK(not_ready());
    CHECK(nothing_to_take());
    restart("1.0");
    CHECK(ready_once());
    report_head(5, 2);
    w("03 07 05 81");
    state("new-modem", 1);
    CHECK(took(2));
    iof_core_report_delivered(2);
    restart("1.0");
    CHECK(not_ready());
    CHECK(nothing_to_take());
    iof_test_platform_free(port);
}

/* A restart flag waiting to turn off is likewise shown off after the restart. */
static void test_restart_flag_off_after_the_restart(void)
{
    new_device();
    deliver_first_report();
    CHECK(receive_set(7, modem, 1, false) == 0);
    restart("1.0");
    report_head(5, 1);
    w("03 07 05 81");
    state("new-modem", 1);
    CHECK(took(1));
    iof_core_report_delivered(1);
    CHECK(receive_set(8, NULL, 0, false) == 0);
    report_head(5, 2);
    w("03 08 05 81 a3 00");
    wt("new-modem");
    w("01 00 02 f5");
    CHECK(took(2));
    iof_core_report_delivered(2);
    CHECK(nothing_to_take());
    restart("1.0");
    CHECK(ready_once());
    report_head(5, 3);
    w("03 08 05 81");
    state("new-modem", 0);
    CHECK(took(3));
    iof_core_report_delivered(3);
    restart("1.0");
    CHECK(nothing_to_take());
    iof_test_platform_free(port);
}

/* A crash revert is reported with reason reset (IOF-22). */
static void test_crash_revert_reported(void)
{
    new_device();
    deliver_first_report();
    CHECK(receive_set(7, filter, 1, false) == 0);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    iof_test_platform_crash(port);
    CHECK(start("1.0") == 0);
    CHECK(ready_once());
    report_head(5, 1);
    w("03 07 05 81");
    reverted("new-filter", 1, 1);
    CHECK(took(1));
    iof_test_platform_free(port);
}

/* Restarts the device with the record of flag "old-flag" in its store, reverted for a
 * failure with revert number 4 and awaiting its report, as a firmware that declared it
 * left it, on the test firmware, which does not declare it. */
static void restart_with_an_undeclared_revert(void)
{
    static const char *const old[] = {"old-flag"};
    struct iof_set_rules rules = {"d", &key_1, 1, false, 0, 0};
    struct iof_store_config store = {&platform, &rules, "1.0", old, 1, false};
    struct iof_flag_record record = {IOF_STATE_REVERTED, 2, 4, true, true, 0, false, 0, 0, false, false};
    struct iof_flag_record loaded;
    struct iof_held held;
    iof_test_platform_power_on(port);
    CHECK(iof_store_start(&store, &loaded, &held) == IOF_STORE_OK);
    CHECK(iof_store_flag_write(0, &record) == IOF_STORE_OK);
    restart("1.0");
}

/* A flag the firmware no longer declares, whose revert awaits its report, is in every
 * report, full or not, until one holding it is delivered, across restarts; then it is
 * not (IOF-22). A store that can't be read gives no report. */
static void test_an_undeclared_revert_is_reported_before_it_is_dropped(void)
{
    new_device();
    restart_with_an_undeclared_revert();
    CHECK(ready_once());
    for (int i = 0; i < 2; i++) {
        if (i == 1) {
            restart("1.0");
            CHECK(ready_once());
        }
        report_head(6, 0);
        full_part("1.0");
        w("05 83");
        state("new-filter", 0);
        state("new-modem", 0);
        reverted("old-flag", 2, 4);
        w("07 81 01");
        CHECK(took(0));
    }
    iof_core_report_delivered(0);
    CHECK(nothing_to_take());
    restart("1.0");
    CHECK(nothing_to_take());
    iof_test_platform_free(port);

    new_device();
    deliver_first_report();
    restart_with_an_undeclared_revert();
    CHECK(ready_once());
    iof_test_platform_cut_power_at_write(port, 1, false);
    CHECK(receive_set(7, NULL, 0, false) == IOF_ERR_STORE);
    uint8_t got[512];
    size_t len;
    uint32_t seq;
    CHECK(iof_core_report_take(got, sizeof got, &len, &seq) == IOF_ERR_STORE);
    restart("1.0");
    for (int i = 0; i < 2; i++) {
        report_head(4, 1);
        w("05 81");
        reverted("old-flag", 2, 4);
        CHECK(took(1));
    }
    iof_core_report_delivered(1);
    CHECK(nothing_to_take());
    restart("1.0");
    CHECK(nothing_to_take());
    iof_test_platform_free(port);
}

/* Reads the hex vector protocol/vectors/report/<name>.hex into `want`. */
static bool load_vector(const char *dir, const char *name)
{
    char path[512], line[512];
    snprintf(path, sizeof path, "%s/%s.hex", dir, name);
    FILE *f = fopen(path, "r");
    if (f == NULL) {
        printf("cannot open %s\n", path);
        return false;
    }
    want_len = 0;
    while (fgets(line, sizeof line, f) != NULL) {
        char *comment = strchr(line, '#');
        if (comment != NULL)
            *comment = '\0';
        w(line);
    }
    fclose(f);
    if (want_len == 0)
        return false;
    /* One more entry in the vector's map head: the take number, which `took` checks. */
    want[0]++;
    return true;
}

/* Set 8 for device "d" listing nothing, with key 6 holding zero bytes enough that the
 * signed message is longer than the 256 bytes the test build stores. */
static int receive_too_large(void)
{
    uint8_t payload[400] = {0};
    size_t n = 0;
    hex(payload, &n, "a6 00 82 01 00 01 61 64 02 08 03 80 04 80 06 59 01 00");
    return receive_payload(payload, n + 256);
}

/* Each refusal, received after set 7 while the report of set 7 waits, gives the shared
 * vector exactly: sequence 1, held set 7, refused set 8 (6 when older), and the key IDs
 * with a refusal for the signature only (IOF-111, IOF-136). A refusal for the signature
 * names set 0, not the 8 its message carries, which anyone could have written. */
static void test_refusals_match_the_shared_vectors(const char *dir)
{
    static const char *const names[] = {"ok-refusal-signature", "ok-refusal-device",
                                        "ok-refusal-older",     "ok-refusal-too-large",
                                        "ok-refusal-version",   "ok-refusal-malformed"};
    for (int reason = 1; reason <= 6; reason++) {
        new_device();
        deliver_first_report();
        CHECK(receive_set(7, NULL, 0, false) == 0);
        ready_calls = 0;
        int rc;
        switch (reason) {
        case 1:
            signatures_valid = false;
            rc = receive_set(8, NULL, 0, false);
            break;
        case 2: {
            static const uint8_t other_device[] = {0xa5, 0x00, 0x82, 0x01, 0x00, 0x01, 0x61,
                                                   0x65, 0x02, 0x08, 0x03, 0x80, 0x04, 0x80};
            rc = receive_payload(other_device, sizeof other_device);
            break;
        }
        case 3:
            rc = receive_set(6, NULL, 0, false);
            break;
        case 4:
            rc = receive_too_large();
            break;
        case 5: {
            static const uint8_t version_3[] = {0xa5, 0x00, 0x82, 0x03, 0x00, 0x01, 0x61,
                                                0x64, 0x02, 0x08, 0x03, 0x80, 0x04, 0x80};
            rc = receive_payload(version_3, sizeof version_3);
            break;
        }
        default: {
            static const uint8_t none_disabled[] = {0xa4, 0x00, 0x82, 0x01, 0x00, 0x01,
                                               0x61, 0x64, 0x02, 0x08, 0x03, 0x80};
            rc = receive_payload(none_disabled, sizeof none_disabled);
        }
        }
        CHECK(rc == reason);
        CHECK(ready_once());
        CHECK(load_vector(dir, names[reason - 1]));
        if (!took(1)) {
            printf("for %s\n", names[reason - 1]);
            CHECK(false);
        }
        iof_test_platform_free(port);
    }
}

/* A refusal of a message whose number can't be read names set 0, and with no set held
 * the report has no held number. */
static void test_refusal_of_an_unreadable_message(void)
{
    new_device();
    deliver_first_report();
    uint8_t junk[] = {0x00};
    CHECK(iof_core_receive(junk, sizeof junk) == 6);
    CHECK(ready_once());
    report_head(4, 1);
    w("06 82 00 06");
    CHECK(took(1));
    iof_test_platform_free(port);
}

/* A set accepted after a refusal, before the refusal is delivered, takes its place:
 * the report names the set held and no refusal (IOF-111). */
static void test_an_acceptance_replaces_a_refusal(void)
{
    new_device();
    deliver_first_report();
    signatures_valid = false;
    CHECK(receive_set(7, NULL, 0, false) == IOF_SET_REFUSED_SIGNATURE);
    report_head(5, 1);
    w("06 82 00 01 07 81 01");
    CHECK(took(1));
    signatures_valid = true;
    CHECK(receive_set(7, NULL, 0, false) == 0);
    report_head(4, 1);
    w("03 07");
    CHECK(took(1));
    iof_test_platform_free(port);
}

/* A buffer too small for the report changes nothing; before a start there is no report. */
static void test_take_fails_without_changing_anything(void)
{
    uint8_t got[512];
    size_t len;
    uint32_t seq;
    new_device();
    CHECK(iof_core_report_take(got, 20, &len, &seq) == IOF_ERR_TOO_SMALL);
    iof_core_report_delivered(0); /* nothing was taken */
    report_head(6, 0);
    full_part("1.0");
    w("05 82");
    state("new-filter", 0);
    state("new-modem", 0);
    w("07 81 01");
    CHECK(took(0));
    iof_test_platform_free(port);
}

/* Nothing new, nothing to report: a tick, contact and a confirm that is ignored do not
 * signal the firmware (IOF-19). */
static void test_no_report_without_a_change(void)
{
    new_device();
    deliver_first_report();
    iof_core_tick();
    iof_core_contact();
    iof_flag_confirm(IOF_FLAG_NEW_FILTER);
    iof_flag_fail(IOF_FLAG_NEW_FILTER);
    CHECK(not_ready());
    CHECK(nothing_to_take());
    iof_test_platform_free(port);
}

/* The hardware revision is required: a full report can't be made without it. A start
 * that fails leaves no report to take. */
static void test_init_needs_the_hardware_revision(void)
{
    new_device();
    iof_test_platform_power_on(port);
    ready_calls = 0;
    struct iof_config config = {&platform, "d", "1.0", NULL, &key_1, 1};
    CHECK(iof_init(&config) == IOF_ERR_CONFIG);
    CHECK(not_ready());
    uint8_t got[512];
    size_t len;
    uint32_t seq;
    CHECK(iof_core_report_take(got, sizeof got, &len, &seq) == IOF_ERR_CONFIG);
    iof_core_report_delivered(0);
    iof_test_platform_free(port);
}

/* The field values the firmware sets are reported by name when they change, and in every
 * full report that has any (IOF-260). The same values again send nothing (IOF-19). */
static void test_field_values_are_reported_when_they_change(const char *dir)
{
    static const struct iof_field two[] = {{"site", "oslo"}, {"modem", "2.0.0"}};
    static const struct iof_field swapped[] = {{"modem", "2.0.0"}, {"site", "oslo"}};
    new_device();
    deliver_first_report();
    CHECK(iof_set_fields(two, 2) == 0);
    CHECK(ready_once());
    CHECK(load_vector(dir, "ok-fields"));
    CHECK(took(1));
    iof_core_report_delivered(1);
    CHECK(nothing_to_take());
    CHECK(iof_set_fields(swapped, 2) == 0);
    CHECK(not_ready());
    CHECK(nothing_to_take());

    /* After a restart, nothing is said until the firmware sets them, and the same
     * values again are not sent. */
    restart("1.0");
    CHECK(nothing_to_take());
    CHECK(iof_set_fields(two, 2) == 0);
    CHECK(not_ready());
    CHECK(nothing_to_take());

    CHECK(iof_set_fields(NULL, 0) == 0);
    CHECK(ready_once());
    report_head(4, 2);
    w("08 a0");
    CHECK(took(2));
    iof_core_report_delivered(2);
    CHECK(nothing_to_take());
    iof_test_platform_free(port);
}

static void test_a_full_report_carries_the_field_values(void)
{
    static const struct iof_field site[] = {{"site", "oslo"}};
    new_device();
    deliver_first_report();
    CHECK(iof_set_fields(site, 1) == 0);
    iof_core_report_delivered(1); /* nothing was taken */
    CHECK(receive_set(7, NULL, 0, true) == 0);
    report_head(8, 1);
    w("03 07");
    full_part("1.0");
    w("05 82");
    state("new-filter", 0);
    state("new-modem", 0);
    w("07 81 01 08 a1");
    wt("site");
    wt("oslo");
    CHECK(took(1));
    iof_core_report_delivered(1);
    CHECK(nothing_to_take());
    iof_test_platform_free(port);
}

/* A full report taken before the firmware set its values says it has none, so they
 * are reported again once set. */
static void test_values_a_full_report_left_out_are_sent_again(void)
{
    static const struct iof_field site[] = {{"site", "oslo"}};
    new_device();
    deliver_first_report();
    CHECK(iof_set_fields(site, 1) == 0);
    uint8_t got[512];
    size_t len;
    uint32_t seq;
    CHECK(iof_core_report_take(got, sizeof got, &len, &seq) == 0);
    iof_core_report_delivered(seq);
    restart("1.1");
    CHECK(iof_core_report_take(got, sizeof got, &len, &seq) == 0);
    iof_core_report_delivered(seq);
    ready_calls = 0;
    CHECK(iof_set_fields(site, 1) == 0);
    CHECK(ready_once());
    report_head(4, 3);
    w("08 a1");
    wt("site");
    wt("oslo");
    CHECK(took(3));
    iof_test_platform_free(port);
}

/* A value changed after the report was taken stays pending, even one changed back to
 * what was last delivered; and when two takes of one report held different values, the
 * values are sent again, after a restart too. */
static void test_a_value_changed_after_the_take_stays_pending(void)
{
    static const struct iof_field a[] = {{"site", "a"}};
    static const struct iof_field b[] = {{"site", "b"}};
    uint8_t got[512];
    size_t len;
    uint32_t seq;
    new_device();
    deliver_first_report();
    CHECK(iof_set_fields(a, 1) == 0);
    CHECK(iof_core_report_take(got, sizeof got, &len, &seq) == 0);
    iof_core_report_delivered(1);
    CHECK(iof_set_fields(b, 1) == 0);
    CHECK(iof_core_report_take(got, sizeof got, &len, &seq) == 0);
    CHECK(iof_set_fields(a, 1) == 0);
    iof_core_report_delivered(2); /* the server now has b */
    report_head(4, 3);
    w("08 a1");
    wt("site");
    wt("a");
    CHECK(took(3));
    CHECK(iof_set_fields(b, 1) == 0);
    CHECK(iof_core_report_take(got, sizeof got, &len, &seq) == 0);
    iof_core_report_delivered(3); /* which of a and b arrived can't be told */
    restart("1.0");
    CHECK(iof_set_fields(b, 1) == 0);
    report_head(4, 4);
    w("08 a1");
    wt("site");
    wt("b");
    CHECK(took(4));
    iof_test_platform_free(port);
}

/* A delivery whose values can't be saved as reported sends them again. */
static void test_field_values_that_cannot_be_saved_are_sent_again(void)
{
    static const struct iof_field site[] = {{"site", "a"}};
    uint8_t got[512];
    size_t len;
    uint32_t seq;
    new_device();
    deliver_first_report();
    CHECK(iof_set_fields(site, 1) == 0);
    CHECK(iof_core_report_take(got, sizeof got, &len, &seq) == 0);
    iof_test_platform_cut_power_at_write(port, 1, false);
    iof_core_report_delivered(1);
    CHECK(iof_core_report_take(got, sizeof got, &len, &seq) == 0);
    iof_test_platform_free(port);
}

/* A report taken without the values, then taken again with them before the delivery,
 * may arrive as it first was, so the values are sent again. */
static void test_values_a_retake_added_are_sent_again(void)
{
    static const struct iof_field b[] = {{"site", "b"}};
    uint8_t got[512];
    size_t len;
    uint32_t seq;
    new_device();
    deliver_first_report();
    CHECK(receive_set(7, filter, 1, false) == 0);
    CHECK(iof_core_report_take(got, sizeof got, &len, &seq) == 0);
    CHECK(iof_set_fields(b, 1) == 0);
    CHECK(iof_core_report_take(got, sizeof got, &len, &seq) == 0);
    iof_core_report_delivered(1); /* which take arrived can't be told */
    report_head(5, 2);
    w("03 07 08 a1");
    wt("site");
    wt("b");
    CHECK(took(2));
    iof_test_platform_free(port);
}

/* IoF may have taken values sent before a restart that no delivery acknowledged, so the
 * values it took before them are sent again. */
static void test_values_sent_before_a_restart_are_not_taken_as_undelivered(void)
{
    static const struct iof_field a[] = {{"site", "a"}};
    static const struct iof_field b[] = {{"site", "b"}};
    uint8_t got[512];
    size_t len;
    uint32_t seq;
    new_device();
    deliver_first_report();
    CHECK(iof_set_fields(a, 1) == 0);
    CHECK(iof_core_report_take(got, sizeof got, &len, &seq) == 0);
    iof_core_report_delivered(seq);
    CHECK(iof_set_fields(b, 1) == 0);
    CHECK(iof_core_report_take(got, sizeof got, &len, &seq) == 0);
    restart("1.0");
    CHECK(iof_set_fields(a, 1) == 0);
    CHECK(ready_once());
    report_head(4, 2);
    w("08 a1");
    wt("site");
    wt("a");
    CHECK(took(2));
    iof_test_platform_free(port);
}

/* A report whose values can't first be saved as unacknowledged is not given out. */
static void test_values_are_not_sent_unless_that_is_saved(void)
{
    static const struct iof_field site[] = {{"site", "a"}};
    uint8_t got[512];
    size_t len;
    uint32_t seq;
    new_device();
    deliver_first_report();
    CHECK(iof_set_fields(site, 1) == 0);
    iof_test_platform_cut_power_at_write(port, 1, false);
    CHECK(iof_core_report_take(got, sizeof got, &len, &seq) == IOF_ERR_STORE);
    iof_core_report_delivered(1); /* nothing was taken */
    restart("1.0");
    CHECK(iof_set_fields(site, 1) == 0);
    report_head(4, 1);
    w("08 a1");
    wt("site");
    wt("a");
    CHECK(took(1));
    iof_test_platform_free(port);
}

/* The writes and deletes of the store since the count was cleared. */
static unsigned writes;
static struct iof_platform counted;

static int count_write(void *ctx, uint32_t id, const void *data, size_t len)
{
    writes++;
    return counted.store_write(ctx, id, data, len);
}

static int count_delete(void *ctx, uint32_t id)
{
    writes++;
    return counted.store_delete(ctx, id);
}

/* The writes of the first take of a boot and a delivery of a full report with changed field
 * values and one flag record, within what docs/bare-metal.md allows: 2, and 3 with 2 for
 * the record. */
static void test_the_writes_of_a_report_with_field_values(void)
{
    static const struct iof_field site[] = {{"site", "a"}};
    uint8_t got[512];
    size_t len;
    uint32_t seq;
    new_device();
    deliver_first_report();
    counted = platform;
    platform.store_write = count_write;
    platform.store_delete = count_delete;
    restart("1.0");
    CHECK(receive_set(7, filter, 1, true) == 0);
    CHECK(iof_set_fields(site, 1) == 0);
    writes = 0;
    CHECK(iof_core_report_take(got, sizeof got, &len, &seq) == 0);
    /* The field values' mark and the boot's take number. */
    CHECK(writes == 2);
    writes = 0;
    CHECK(iof_core_report_take(got, sizeof got, &len, &seq) == 0);
    CHECK(writes == 0);
    iof_core_report_delivered(seq);
    /* The field values' mark, the sequence number, the version and the flag record. */
    CHECK(writes == 4);
    iof_test_platform_free(port);
}

/* A take that says something else than the one before it has a higher number, so IoF can
 * tell which of two reports under one sequence number is the older, a restart between them
 * included; one that says the same is the same bytes. The first take of a boot saves one
 * value for this, and later takes none (design/protocol.md, Over a poor link). */
static void test_a_take_that_says_something_new_has_a_higher_number(void)
{
    uint8_t got[512];
    size_t len;
    uint32_t seq;
    new_device();
    counted = platform;
    platform.store_write = count_write;
    platform.store_delete = count_delete;
    restart("1.0");
    writes = 0;
    CHECK(iof_core_report_take(got, 20, &len, &seq) == IOF_ERR_TOO_SMALL);
    CHECK(writes == 0);
    for (int i = 0; i < 2; i++) {
        report_head(6, 0);
        full_part("1.0");
        w("05 82");
        state("new-filter", 0);
        state("new-modem", 0);
        w("07 81 01");
        CHECK(took(0));
        CHECK(take_number == 0x10001);
    }
    CHECK(writes == 1);
    CHECK(receive_set(7, filter, 1, false) == 0);
    report_head(7, 0);
    w("03 07");
    full_part("1.0");
    w("05 82");
    state("new-filter", 1);
    state("new-modem", 0);
    w("07 81 01");
    CHECK(took(0));
    CHECK(take_number == 0x10002);
    restart("1.0");
    report_head(7, 0);
    w("03 07");
    full_part("1.0");
    w("05 82");
    state("new-filter", 1);
    state("new-modem", 0);
    w("07 81 01");
    CHECK(took(0));
    CHECK(take_number == 0x20001);
    iof_test_platform_free(port);
}

/* A take whose boot number can't be saved fails, as a later boot could then take under a
 * number no higher than it. */
static void test_a_take_number_that_cannot_be_saved(void)
{
    uint8_t got[512];
    size_t len;
    uint32_t seq;
    new_device();
    iof_test_platform_cut_power_at_write(port, 1, false);
    CHECK(iof_core_report_take(got, sizeof got, &len, &seq) == IOF_ERR_STORE);
    restart("1.0");
    report_head(6, 0);
    full_part("1.0");
    w("05 82");
    state("new-filter", 0);
    state("new-modem", 0);
    w("07 81 01");
    CHECK(took(0));
    CHECK(take_number == 0x10001);
    iof_test_platform_free(port);
}

/* When the saved boot number can't be read, which boot this is can't be told: its
 * reports carry no take number, and IoF takes them as it takes an older agent's. The
 * next boot numbers its takes again. */
static void test_a_damaged_take_number(void)
{
    uint8_t got[512];
    size_t len;
    uint32_t seq;
    new_device();
    CHECK(platform.store_write(platform.ctx, 0x0008u, "x", 1) == 0);
    restart("1.0");
    report_head(6, 0);
    /* `report_head` counts the take number, which this report does not have. */
    want[0]--;
    full_part("1.0");
    w("05 82");
    state("new-filter", 0);
    state("new-modem", 0);
    w("07 81 01");
    CHECK(iof_core_report_take(got, sizeof got, &len, &seq) == 0);
    CHECK(len == want_len && memcmp(got, want, len) == 0);
    want_len = 0;
    restart("1.0");
    CHECK(iof_core_report_take(got, sizeof got, &len, &seq) == 0);
    CHECK(got[0] == want[0] + 1);
    iof_test_platform_free(port);
}

static void test_set_fields_refuses_what_it_cannot_report(void)
{
    static const struct iof_field twice[] = {{"site", "a"}, {"site", "b"}};
    static const struct iof_field no_name[] = {{NULL, "a"}};
    static const struct iof_field no_value[] = {{"site", NULL}};
    new_device();
    deliver_first_report();
    CHECK(iof_set_fields(twice, 2) == IOF_ERR_CONFIG);
    CHECK(iof_set_fields(no_name, 1) == IOF_ERR_CONFIG);
    CHECK(iof_set_fields(no_value, 1) == IOF_ERR_CONFIG);
    CHECK(iof_set_fields(NULL, 1) == IOF_ERR_CONFIG);
    CHECK(not_ready());
    CHECK(nothing_to_take());
    iof_test_platform_power_on(port);
    struct iof_config config = {&platform, "d", "1.0", NULL, &key_1, 1};
    CHECK(iof_init(&config) == IOF_ERR_CONFIG);
    CHECK(iof_set_fields(NULL, 0) == IOF_ERR_CONFIG);
    iof_test_platform_free(port);
}

int main(int argc, char **argv)
{
    if (argc != 2) {
        printf("usage: report_test <path to protocol/vectors/report>\n");
        return 2;
    }
    test_full_report_on_first_start();
    test_full_report_after_a_firmware_version_change();
    test_full_report_when_a_set_asks();
    test_full_report_asked_for_survives_a_restart();
    test_full_report_asked_for_survives_a_power_cut();
    test_a_full_report_request_that_cannot_be_saved();
    test_changes_accumulate_until_delivered();
    test_a_change_after_the_take_stays_pending();
    test_an_item_added_on_a_retake_stays_pending();
    test_a_delivery_that_cannot_be_saved();
    test_the_set_already_held_produces_a_report();
    test_restart_flag_waiting();
    test_restart_flag_running_after_the_restart();
    test_restart_flag_off_after_the_restart();
    test_crash_revert_reported();
    test_refusals_match_the_shared_vectors(argv[1]);
    test_refusal_of_an_unreadable_message();
    test_an_acceptance_replaces_a_refusal();
    test_an_undeclared_revert_is_reported_before_it_is_dropped();
    test_take_fails_without_changing_anything();
    test_no_report_without_a_change();
    test_init_needs_the_hardware_revision();
    test_field_values_are_reported_when_they_change(argv[1]);
    test_a_full_report_carries_the_field_values();
    test_values_a_full_report_left_out_are_sent_again();
    test_a_value_changed_after_the_take_stays_pending();
    test_field_values_that_cannot_be_saved_are_sent_again();
    test_values_a_retake_added_are_sent_again();
    test_values_sent_before_a_restart_are_not_taken_as_undelivered();
    test_values_are_not_sent_unless_that_is_saved();
    test_the_writes_of_a_report_with_field_values();
    test_set_fields_refuses_what_it_cannot_report();
    test_a_take_that_says_something_new_has_a_higher_number();
    test_a_take_number_that_cannot_be_saved();
    test_a_damaged_take_number();
    return failures != 0;
}
