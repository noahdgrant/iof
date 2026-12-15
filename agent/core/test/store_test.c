/* The agent's storage on the test platform, whose store can cut the power at any write
 * (IOF-16, IOF-17, IOF-18, IOF-51, IOF-52). The build sets a 256-byte slot, 64-byte
 * pieces and a 512-byte receive buffer; store_build.h has two builds with other sizes.
 * Signatures are checked by a stand-in that the test sets, so that a set can be built
 * at any size. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "check.h"
#include "flag_set_support.h"
#include "iof/test_platform.h"
#include "store.h"
#include "store_build.h"

/* This test's own build of store.c. */
static const struct store_build main_build = {
    iof_store_start, iof_store_save_set, iof_store_flag_write, iof_store_report_delivered,
    iof_store_set_max,
};

static bool signature_valid = true;
/* The flags iof_store_new_version found written by another version. */
static bool updated[8];

static int verify_p256(void *ctx, const uint8_t *key, const struct iof_part *parts, size_t count,
                       const uint8_t *signature)
{
    (void)ctx, (void)key, (void)parts, (void)count, (void)signature;
    return signature_valid ? 0 : -1;
}

/* A device: the test platform's store, with the test's signature check. */
struct device {
    struct iof_test_platform *port;
    struct iof_platform platform;
};

static void device_new(struct device *d, size_t record_max)
{
    d->port = iof_test_platform_new(record_max, 64);
    d->platform = *iof_test_platform_interface(d->port);
    d->platform.verify_p256 = verify_p256;
    signature_valid = true;
}

static const uint8_t point[65] = {0x04};
static const struct iof_key key_1 = {1, point};
static const struct iof_set_rules rules = {"d", &key_1, 1, false, 0, 0};

static enum iof_store_result start_on(const struct store_build *b, struct device *d,
                                      const char *version, const char *const *flags,
                                      size_t count, struct iof_flag_record *records,
                                      struct iof_held *held)
{
    struct iof_store_config config = {&d->platform, &rules, version, flags, count, false};
    return b->start(&config, records, held);
}

static enum iof_store_result start(struct device *d, const char *version,
                                   const char *const *flags, size_t count,
                                   struct iof_flag_record *records, struct iof_held *held)
{
    return start_on(&main_build, d, version, flags, count, records, held);
}

/* A power cut and a start with no flags declared, for a test that looks only at the set. */
static enum iof_store_result restart_for_set(struct device *d, struct iof_held *held)
{
    iof_test_platform_power_on(d->port);
    return start(d, "1.0.0", NULL, 0, NULL, held);
}

/* Writes into `out` a signed set for device "d" with the given number, exactly `len`
 * bytes long, padded with a flag whose name is filler. Returns false if it can't be. */
static bool make_set(uint8_t *out, uint64_t number, size_t len)
{
    for (size_t name_len = 0; name_len < 400; name_len++) {
        uint8_t payload[512];
        size_t n = 0;
        static const uint8_t head[] = {0xa5, 0x00, 0x82, 0x01, 0x00, 0x01, 0x61, 0x64, 0x02};
        memcpy(payload, head, sizeof head);
        n = sizeof head;
        n += cbor_head(payload + n, 0, number);
        payload[n++] = 0x03;
        payload[n++] = 0x81;
        payload[n++] = 0xa1;
        payload[n++] = 0x00;
        n += cbor_head(payload + n, 3, name_len);
        memset(payload + n, 'x', name_len);
        n += name_len;
        payload[n++] = 0x04;
        payload[n++] = 0x80;
        uint8_t message[1024];
        size_t got = cose_wrap(message, esp256_kid_1, sizeof esp256_kid_1, payload, n);
        if (got == len) {
            memcpy(out, message, len);
            return true;
        }
    }
    return false;
}

/* Builds a set of `len` bytes with the given number and saves it with build `b`. */
static enum iof_store_result save_on(const struct store_build *b, uint64_t number, size_t len)
{
    uint8_t message[1024];
    if (!make_set(message, number, len))
        return IOF_STORE_ERR_CONFIG;
    return b->save_set(message, len, number);
}

static enum iof_store_result save(uint64_t number, size_t len)
{
    return save_on(&main_build, number, len);
}

/* The device holds set `number`, of `len` bytes, exactly as saved. */
static bool holds(const struct iof_held *held, uint64_t number, size_t len)
{
    uint8_t message[1024];
    struct iof_set set;
    struct fake_verify verify;
    struct iof_set_rules any_size = rules;
    any_size.storage = sizeof message;
    fake_verify_init(&verify, true);
    if (!held->holds_set || held->set.number != number || !make_set(message, number, len))
        return false;
    if (iof_set_check(&verify.platform, &any_size, message, len, &set) != IOF_SET_ACCEPTED)
        return false;
    return held->set.payload_len == set.payload_len &&
           memcmp(held->set.payload, message + (set.payload - message), set.payload_len) == 0;
}

static const char *const declared[] = {"new-filter", "new-modem", "new-radio"};

static bool records_equal(const struct iof_flag_record *a, const struct iof_flag_record *b)
{
    return a->state == b->state && a->revert_reason == b->revert_reason &&
           a->revert_number == b->revert_number && a->read_since_on == b->read_since_on &&
           a->awaiting_report == b->awaiting_report && a->read_boot == b->read_boot;
}

static const struct iof_flag_record off = {IOF_STATE_OFF, 0, 0, false, false, 0, false, 0, 0, false, false};
static const struct iof_flag_record trial = {IOF_STATE_TRIAL, 0, 0, false, false, 0, false, 0, 0, false, false};
static const struct iof_flag_record trial_read = {IOF_STATE_TRIAL, 0, 0, true, false, 0, false, 0, 0, false, false};
static const struct iof_flag_record confirmed = {IOF_STATE_CONFIRMED, 0, 0, false, false, 0, false, 0, 0, false, false};
static const struct iof_flag_record confirmed_awaiting = {IOF_STATE_CONFIRMED, 0, 0, false, true, 0, false, 0, 0, false, false};
static const struct iof_flag_record trial_awaiting = {IOF_STATE_TRIAL, 0, 0, false, true, 0, false, 0, 0, false, false};
static const struct iof_flag_record reverted = {IOF_STATE_REVERTED, 2, 7, true, false, 0, false, 0, 0, false, false};
static const struct iof_flag_record reverted_awaiting = {IOF_STATE_REVERTED, 1, 3, false, true, 0, false, 0, 0, false, false};

/* First start: no set, every flag off, a full report due. */
static void test_first_start_holds_nothing(void)
{
    struct device d;
    struct iof_flag_record records[3];
    struct iof_held held;
    device_new(&d, 128);
    CHECK(start(&d, "1.0.0", declared, 3, records, &held) == IOF_STORE_OK);
    CHECK(!held.holds_set);
    CHECK(held.full_report);
    for (size_t i = 0; i < 3; i++)
        CHECK(records_equal(&records[i], &off));
    iof_test_platform_free(d.port);
}

/* A set of several pieces is held across power cycles, and each save takes the slot
 * not in use (IOF-16, IOF-18). */
static void test_holds_a_set_across_power_cycles(void)
{
    struct device d;
    struct iof_held held;
    device_new(&d, 128);
    CHECK(start(&d, "1.0.0", NULL, 0, NULL, &held) == IOF_STORE_OK);
    CHECK(save(6, 200) == IOF_STORE_OK);
    CHECK(iof_store_report_delivered(1, true) == IOF_STORE_OK);
    CHECK(restart_for_set(&d, &held) == IOF_STORE_OK);
    CHECK(holds(&held, 6, 200));
    CHECK(!held.full_report);
    CHECK(save(7, 150) == IOF_STORE_OK);
    CHECK(restart_for_set(&d, &held) == IOF_STORE_OK);
    CHECK(holds(&held, 7, 150));
    CHECK(save(8, 256) == IOF_STORE_OK);
    CHECK(restart_for_set(&d, &held) == IOF_STORE_OK);
    CHECK(holds(&held, 8, 256));
    iof_test_platform_free(d.port);
}

/* A power cut at every write of a save, landing or lost, leaves the old set or the new
 * one: the new one only once the commit record lands (IOF-17). The old set is in the
 * second slot, so the new one overwrites the pieces of the set before it. */
static void test_power_cut_at_every_write_of_a_save(void)
{
    unsigned writes = 0;
    for (unsigned n = 1;; n++) {
        bool done = false;
        for (int lands = 0; lands <= 1; lands++) {
            struct device d;
            struct iof_held held;
            device_new(&d, 128);
            CHECK(start(&d, "1.0.0", NULL, 0, NULL, &held) == IOF_STORE_OK);
            CHECK(save(4, 230) == IOF_STORE_OK);
            CHECK(save(5, 180) == IOF_STORE_OK);
            iof_test_platform_cut_power_at_write(d.port, n, lands);
            enum iof_store_result saved = save(6, 200);
            if (!iof_test_platform_power_is_cut(d.port)) {
                CHECK(saved == IOF_STORE_OK);
                done = true;
                iof_test_platform_free(d.port);
                break;
            }
            CHECK(saved == IOF_STORE_ERR_IO);
            CHECK(restart_for_set(&d, &held) == IOF_STORE_OK);
            /* 200 bytes are four 64-byte pieces, so the fifth write is the commit. */
            bool new_set = n == 5 && lands;
            CHECK(new_set ? holds(&held, 6, 200) : holds(&held, 5, 180));
            iof_test_platform_free(d.port);
        }
        if (done) {
            writes = n - 1;
            break;
        }
    }
    CHECK(writes == 5);
}

/* A set larger than a slot is refused and the held set stays (IOF-51). */
static void test_refuses_a_set_larger_than_a_slot(void)
{
    struct device d;
    struct iof_held held;
    device_new(&d, 128);
    CHECK(start(&d, "1.0.0", NULL, 0, NULL, &held) == IOF_STORE_OK);
    CHECK(save(5, 100) == IOF_STORE_OK);
    CHECK(save(6, 257) == IOF_STORE_ERR_TOO_LARGE);
    CHECK(iof_store_save_set((const uint8_t *)"", 0, 6) == IOF_STORE_ERR_TOO_LARGE);
    CHECK(restart_for_set(&d, &held) == IOF_STORE_OK);
    CHECK(holds(&held, 5, 100));
    iof_test_platform_free(d.port);
}

/* Each flag state, read mark and report mark survives a power cycle, and records are
 * matched by name, which fixes the identifier, when a firmware update reorders the list
 * (IOF-16, IOF-254). */
static void test_flag_records_survive_a_reordered_list(void)
{
    struct device d;
    struct iof_flag_record records[3];
    struct iof_held held;
    device_new(&d, 128);
    CHECK(start(&d, "1.0.0", declared, 3, records, &held) == IOF_STORE_OK);
    CHECK(iof_store_flag_write(0, &confirmed) == IOF_STORE_OK);
    CHECK(iof_store_flag_write(1, &reverted_awaiting) == IOF_STORE_OK);
    CHECK(iof_store_flag_write(2, &trial_read) == IOF_STORE_OK);

    iof_test_platform_power_on(d.port);
    static const char *const reordered[] = {"new-radio", "new-modem", "new-light", "new-filter"};
    struct iof_flag_record got[4];
    CHECK(start(&d, "1.0.0", reordered, 4, got, &held) == IOF_STORE_OK);
    CHECK(records_equal(&got[0], &trial_read));
    CHECK(records_equal(&got[1], &reverted_awaiting));
    CHECK(records_equal(&got[2], &off));
    CHECK(records_equal(&got[3], &confirmed));

    /* A record rewritten in place, and one turned off, which deletes it. */
    CHECK(iof_store_flag_write(0, &reverted) == IOF_STORE_OK);
    CHECK(iof_store_flag_write(3, &off) == IOF_STORE_OK);
    CHECK(iof_store_flag_write(2, &off) == IOF_STORE_OK);
    iof_test_platform_power_on(d.port);
    CHECK(start(&d, "1.0.0", declared, 3, records, &held) == IOF_STORE_OK);
    CHECK(records_equal(&records[0], &off));
    CHECK(records_equal(&records[1], &reverted_awaiting));
    CHECK(records_equal(&records[2], &reverted));
    iof_test_platform_free(d.port);
}

/* Writes each record under firmware 1.0.0 for the flag of the same index in `names`. */
static void write_records(struct device *d, const char *const *names, size_t count,
                          const struct iof_flag_record *const *records)
{
    struct iof_flag_record got[8];
    struct iof_held held;
    iof_test_platform_power_on(d->port);
    CHECK(start(d, "1.0.0", names, count, got, &held) == IOF_STORE_OK);
    for (size_t i = 0; i < count; i++)
        CHECK(iof_store_flag_write(i, records[i]) == IOF_STORE_OK);
}

/* What a start that declares `names` under firmware 2.0.0 finds, once it has
 * returned confirmed flags of another version to trial. */
static void look(struct device *d, const char *const *names, size_t count,
                 struct iof_flag_record *records, struct iof_held *held)
{
    iof_test_platform_power_on(d->port);
    CHECK(start(d, "2.0.0", names, count, records, held) == IOF_STORE_OK);
    CHECK(iof_store_new_version(records, updated) == IOF_STORE_OK);
}

static const char *const mix_names[] = {
    "gone-confirmed", "gone-trial", "old-confirmed", "gone-reverted", "gone-awaiting",
    "trial", "reverted",
};
static const struct iof_flag_record *const mix_records[] = {
    &confirmed, &trial, &confirmed, &reverted_awaiting, &confirmed_awaiting, &trial_read,
    &reverted,
};
/* The flags that the start under test declares. */
static const char *const mix_declared[] = {"old-confirmed", "trial", "reverted"};
/* What that start leaves, in the order of mix_names. */
static const struct iof_flag_record *const mix_after[] = {
    &off, &off, &trial, &reverted_awaiting, &trial_awaiting, &trial_read, &reverted,
};

/* Each reconcile rule, on a firmware update from 1.0.0 to 2.0.0 that drops four flags. */
static void test_reconcile_rules(void)
{
    struct device d;
    struct iof_flag_record records[7];
    struct iof_held held;
    device_new(&d, 128);
    write_records(&d, mix_names, 7, mix_records);
    /* The start alone keeps a confirmed flag of another version confirmed, so a crash
     * revert, which comes between, finds it as the boot before ran it. */
    iof_test_platform_power_on(d.port);
    CHECK(start(&d, "2.0.0", mix_declared, 3, records, &held) == IOF_STORE_OK);
    CHECK(records_equal(&records[0], &confirmed));
    CHECK(iof_store_new_version(records, updated) == IOF_STORE_OK);
    CHECK(records_equal(&records[0], &trial));
    CHECK(records_equal(&records[1], &trial_read));
    CHECK(records_equal(&records[2], &reverted));

    look(&d, mix_names, 7, records, &held);
    for (size_t i = 0; i < 7; i++) {
        if (!records_equal(&records[i], mix_after[i]))
            printf("%s: state %d\n", mix_names[i], (int)records[i].state);
        CHECK(records_equal(&records[i], mix_after[i]));
    }
    iof_test_platform_free(d.port);
}

/* With conditions, a declared flag on trial or confirmed that another version wrote is
 * stamped with the running one and said to be updated, once. */
static void test_a_new_version_stamps_records_under_conditions(void)
{
    static const char *const names[] = {"on-trial", "confirmed", "reverted"};
    static const struct iof_flag_record *const written[] = {&trial, &confirmed, &reverted};
    struct device d;
    struct iof_flag_record records[3];
    struct iof_held held;
    device_new(&d, 128);
    write_records(&d, names, 3, written);
    struct iof_store_config config = {&d.platform, &rules, "2.0.0", names, 3, true};
    for (int start_number = 0; start_number < 2; start_number++) {
        iof_test_platform_power_on(d.port);
        memset(updated, 0, sizeof updated);
        CHECK(iof_store_start(&config, records, &held) == IOF_STORE_OK);
        CHECK(iof_store_new_version(records, updated) == IOF_STORE_OK);
        bool first = start_number == 0;
        CHECK(updated[0] == first && updated[1] == first && !updated[2]);
        CHECK(records[0].state == IOF_STATE_TRIAL && records[1].state == IOF_STATE_TRIAL);
        CHECK(records[2].state == IOF_STATE_REVERTED);
    }
    iof_test_platform_free(d.port);
}

/* A flag record with a condition keeps eight more bytes, which must fit in a piece: 11
 * bytes, a 5-byte version and a 48-byte name fill a 64-byte one. */
static void test_a_condition_needs_room_in_its_record(void)
{
    static const char *const long_name[] = {"nnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnn"};
    struct device d;
    struct iof_flag_record records[1];
    struct iof_held held;
    device_new(&d, 128);
    struct iof_store_config config = {&d.platform, &rules, "1.0.0", long_name, 1, true};
    CHECK(iof_store_start(&config, records, &held) == IOF_STORE_ERR_CONFIG);
    config.conditions = false;
    CHECK(iof_store_start(&config, records, &held) == IOF_STORE_OK);
    iof_test_platform_free(d.port);
}

/* Reconcile and the return to trial give the same result however often they run: a
 * second start writes nothing, and a power cut at any of their writes is finished by
 * the next start. A start that the cut stops holds no set and takes no save; the next
 * one holds it. */
static void test_reconcile_is_idempotent_across_power_cuts(void)
{
    unsigned writes = 0;
    for (unsigned n = 1;; n++) {
        bool done = false;
        for (int lands = 0; lands <= 1; lands++) {
            struct device d;
            struct iof_flag_record records[7];
            struct iof_held held;
            device_new(&d, 128);
            write_records(&d, mix_names, 7, mix_records);
            CHECK(save(9, 200) == IOF_STORE_OK);
            iof_test_platform_power_on(d.port);
            iof_test_platform_cut_power_at_write(d.port, n, lands);
            enum iof_store_result result = start(&d, "2.0.0", mix_declared, 3, records, &held);
            bool loaded = result == IOF_STORE_OK;
            if (loaded)
                result = iof_store_new_version(records, updated);
            if (!iof_test_platform_power_is_cut(d.port)) {
                CHECK(result == IOF_STORE_OK);
                /* Again, with any write cutting the power: there is none. */
                iof_test_platform_cut_power_at_write(d.port, 1, false);
                CHECK(start(&d, "2.0.0", mix_declared, 3, records, &held) == IOF_STORE_OK);
                CHECK(iof_store_new_version(records, updated) == IOF_STORE_OK);
                CHECK(!iof_test_platform_power_is_cut(d.port));
                done = true;
                iof_test_platform_free(d.port);
                break;
            }
            CHECK(result == IOF_STORE_ERR_IO);
            if (!loaded) {
                for (size_t i = 0; i < 3; i++)
                    CHECK(records_equal(&records[i], &off));
                CHECK(!held.holds_set);
                CHECK(held.full_report);
                CHECK(save(10, 200) == IOF_STORE_ERR_CONFIG);
            }
            look(&d, mix_declared, 3, records, &held);
            CHECK(holds(&held, 9, 200));
            look(&d, mix_names, 7, records, &held);
            for (size_t i = 0; i < 7; i++)
                CHECK(records_equal(&records[i], mix_after[i]));
            /* Each flag has one record: turned off, none comes back. */
            for (size_t i = 0; i < 7; i++)
                CHECK(iof_store_flag_write(i, &off) == IOF_STORE_OK);
            look(&d, mix_names, 7, records, &held);
            for (size_t i = 0; i < 7; i++)
                CHECK(records_equal(&records[i], &off));
            iof_test_platform_free(d.port);
        }
        if (done) {
            writes = n - 1;
            break;
        }
    }
    /* Two drops, each a move and a delete, and two returns to trial. */
    CHECK(writes == 6);
}

/* The records of flags no longer declared that await their report are found one by
 * one, and none other. Once they are reported, one kept only for its report is
 * dropped and a reverted one stays, no longer awaiting; a delivered report alone
 * changes neither. */
static void test_undeclared_records_until_reported(void)
{
    struct device d;
    struct iof_flag_record records[3];
    static const char *const names[] = {"gone-awaiting", "gone-reverted", "kept"};
    static const struct iof_flag_record *const written[] = {
        &confirmed_awaiting, &reverted_awaiting, &trial_awaiting};
    device_new(&d, 128);
    write_records(&d, names, 3, written);
    iof_test_platform_power_on(d.port);
    struct iof_held held;
    CHECK(start(&d, "1.0.0", names, 3, records, &held) == IOF_STORE_OK);
    CHECK(!held.undeclared);
    size_t k = 0;
    struct iof_undeclared u;
    bool found = true;
    CHECK(iof_store_undeclared_next(&k, &u, &found) == IOF_STORE_OK && !found);

    iof_test_platform_power_on(d.port);
    CHECK(start(&d, "1.0.0", names + 2, 1, records, &held) == IOF_STORE_OK);
    CHECK(held.undeclared);
    CHECK(iof_store_report_delivered(1, true) == IOF_STORE_OK);
    k = 0;
    CHECK(iof_store_undeclared_next(&k, &u, &found) == IOF_STORE_OK && found);
    CHECK(u.name_len == 13 && memcmp(u.name, "gone-awaiting", 13) == 0);
    CHECK(records_equal(&u.record, &confirmed_awaiting));
    CHECK(iof_store_undeclared_next(&k, &u, &found) == IOF_STORE_OK && found);
    CHECK(u.name_len == 13 && memcmp(u.name, "gone-reverted", 13) == 0);
    CHECK(records_equal(&u.record, &reverted_awaiting));
    CHECK(iof_store_undeclared_next(&k, &u, &found) == IOF_STORE_OK && !found);

    CHECK(iof_store_undeclared_reported() == IOF_STORE_OK);
    iof_test_platform_power_on(d.port);
    CHECK(start(&d, "1.0.0", names, 3, records, &held) == IOF_STORE_OK);
    struct iof_flag_record reverted_delivered = reverted_awaiting;
    reverted_delivered.awaiting_report = false;
    CHECK(records_equal(&records[0], &off));
    CHECK(records_equal(&records[1], &reverted_delivered));
    /* A declared flag's record is the caller's to write. */
    CHECK(records_equal(&records[2], &trial_awaiting));

    /* A read or write that fails is reported. */
    iof_test_platform_power_on(d.port);
    write_records(&d, names, 1, written);
    iof_test_platform_power_on(d.port);
    CHECK(start(&d, "1.0.0", names + 2, 1, records, &held) == IOF_STORE_OK);
    iof_test_platform_cut_power_at_write(d.port, 1, false);
    CHECK(iof_store_undeclared_reported() == IOF_STORE_ERR_IO);
    k = 0;
    CHECK(iof_store_undeclared_next(&k, &u, &found) == IOF_STORE_ERR_IO && !found);
    CHECK(iof_store_undeclared_reported() == IOF_STORE_ERR_IO);
    iof_test_platform_free(d.port);
}

/* A device with set 9 (four pieces) and three flag records, restarted. */
static void damaged_device(struct device *d)
{
    static const struct iof_flag_record *const written[] = {&confirmed, &reverted, &trial_read};
    device_new(d, 128);
    write_records(d, declared, 3, written);
    CHECK(save(9, 200) == IOF_STORE_OK);
    iof_test_platform_power_on(d->port);
}

/* After damage, this start and every later one find every flag off, no set and a full
 * report due. */
static void check_cleared(struct device *d, enum iof_store_result want)
{
    struct iof_flag_record records[3];
    struct iof_held held;
    CHECK(start(d, "1.0.0", declared, 3, records, &held) == want);
    CHECK(!held.holds_set);
    CHECK(held.full_report);
    for (size_t i = 0; i < 3; i++)
        CHECK(records_equal(&records[i], &off));
}

/* The numbers of the records the store holds. */
static size_t stored_ids(struct device *d, uint32_t *ids)
{
    uint8_t buf[128];
    size_t len, count = 0;
    for (uint32_t id = 0; id <= 0xffff; id++)
        if (d->platform.store_read(d->platform.ctx, id, buf, sizeof buf, &len) == 0)
            ids[count++] = id;
    return count;
}

static uint32_t crc32(const uint8_t *data, size_t len)
{
    uint32_t crc = 0xffffffffu;
    for (size_t i = 0; i < len; i++) {
        crc ^= data[i];
        for (int b = 0; b < 8; b++)
            crc = (crc >> 1) ^ (0xedb88320u & (0u - (crc & 1u)));
    }
    return ~crc;
}

enum damage { FLIP_BYTE, TRUNCATE, MOVE, NEWER_FORMAT, DAMAGE_KINDS };

/* Damages record `id`: a flipped byte, a lost last byte, the record of `other` stored
 * under its number, or a newer format version with its checksum made valid. */
static void damage(struct device *d, uint32_t id, uint32_t other, enum damage how)
{
    uint8_t buf[128];
    size_t len;
    const struct iof_platform *p = &d->platform;
    CHECK(p->store_read(p->ctx, how == MOVE ? other : id, buf, sizeof buf, &len) == 0);
    if (how == FLIP_BYTE)
        buf[len / 2] ^= 0x10;
    if (how == TRUNCATE)
        len--;
    if (how == NEWER_FORMAT) {
        buf[0]++;
        uint32_t crc = crc32(buf, len - 4);
        for (int i = 0; i < 4; i++)
            buf[len - 4 + i] = (uint8_t)(crc >> (24 - 8 * i));
    }
    CHECK(p->store_write(p->ctx, id, buf, len) == 0);
}

/* Any damaged record leaves every flag off and asks for a full report, and the
 * store is cleared so that later starts do too (IOF-16, design/agent.md, Failure
 * modes). */
static void test_a_damaged_record_leaves_every_flag_off(void)
{
    static const uint8_t check[] = "123456789";
    CHECK(crc32(check, 9) == 0xcbf43926u); /* the CRC-32 check value */

    struct device d;
    uint32_t ids[64];
    damaged_device(&d);
    size_t count = stored_ids(&d, ids);
    iof_test_platform_free(d.port);
    CHECK(count == 8); /* the commit, four pieces and three flag records */

    for (size_t i = 0; i < count; i++) {
        for (int how = 0; how < DAMAGE_KINDS; how++) {
            damaged_device(&d);
            damage(&d, ids[i], ids[(i + 1) % count], (enum damage)how);
            check_cleared(&d, IOF_STORE_DAMAGED);
            iof_test_platform_power_on(d.port);
            check_cleared(&d, IOF_STORE_OK);
            iof_test_platform_free(d.port);
        }
    }
}

/* A stored set that fails its signature is treated as damage. */
static void test_a_stored_set_that_fails_its_signature(void)
{
    struct device d;
    damaged_device(&d);
    signature_valid = false;
    check_cleared(&d, IOF_STORE_DAMAGED);
    signature_valid = true;
    iof_test_platform_power_on(d.port);
    check_cleared(&d, IOF_STORE_OK);
    iof_test_platform_free(d.port);
}

/* A start whose every read fails, as while the power is still cut, ends with an error
 * and clears nothing, so the next start that can read finds the records kept. */
static void test_a_start_that_can_read_nothing(void)
{
    static const struct iof_flag_record *const want[] = {&confirmed, &reverted, &trial_read};
    struct device d;
    struct iof_flag_record records[3];
    struct iof_held held;
    damaged_device(&d);
    CHECK(start(&d, "1.0.0", declared, 3, records, &held) == IOF_STORE_OK);
    iof_test_platform_cut_power_at_write(d.port, 1, false);
    CHECK(save(10, 100) == IOF_STORE_ERR_IO);
    CHECK(iof_test_platform_power_is_cut(d.port));
    CHECK(start(&d, "1.0.0", declared, 3, records, &held) == IOF_STORE_ERR_IO);
    CHECK(!held.holds_set);
    CHECK(held.full_report);
    for (size_t i = 0; i < 3; i++)
        CHECK(records_equal(&records[i], &off));
    CHECK(save(10, 100) == IOF_STORE_ERR_CONFIG);
    iof_test_platform_power_on(d.port);
    CHECK(start(&d, "1.0.0", declared, 3, records, &held) == IOF_STORE_OK);
    CHECK(holds(&held, 9, 200));
    for (size_t i = 0; i < 3; i++)
        CHECK(records_equal(&records[i], want[i]));
    iof_test_platform_free(d.port);
}

/* A store read that fails for every record, with no record missing. */
static int read_fails(void *ctx, uint32_t id, void *buf, size_t cap, size_t *len)
{
    (void)ctx, (void)id, (void)buf, (void)cap, (void)len;
    return -5;
}

/* A start whose reads all fail while writes still work clears nothing: the
 * reverted record and the held set are still there once reads work again. */
static void test_a_start_whose_reads_fail_while_writes_work(void)
{
    static const struct iof_flag_record *const want[] = {&confirmed, &reverted, &trial_read};
    struct device d;
    struct iof_flag_record records[3];
    struct iof_held held;
    damaged_device(&d);
    CHECK(start(&d, "1.0.0", declared, 3, records, &held) == IOF_STORE_OK);
    int (*port_read)(void *, uint32_t, void *, size_t, size_t *) = d.platform.store_read;
    d.platform.store_read = read_fails;
    CHECK(start(&d, "1.0.0", declared, 3, records, &held) == IOF_STORE_ERR_IO);
    CHECK(!held.holds_set);
    CHECK(held.full_report);
    for (size_t i = 0; i < 3; i++)
        CHECK(records_equal(&records[i], &off));
    CHECK(save(10, 100) == IOF_STORE_ERR_CONFIG);
    d.platform.store_read = port_read;
    CHECK(start(&d, "1.0.0", declared, 3, records, &held) == IOF_STORE_OK);
    CHECK(holds(&held, 9, 200));
    for (size_t i = 0; i < 3; i++)
        CHECK(records_equal(&records[i], want[i]));
    iof_test_platform_free(d.port);
}

/* A power cut at any write of clearing the store still leaves every flag off. */
static void test_power_cut_while_clearing(void)
{
    unsigned writes = 0;
    for (unsigned n = 1;; n++) {
        bool done = false;
        for (int lands = 0; lands <= 1; lands++) {
            struct device d;
            uint32_t ids[64];
            damaged_device(&d);
            stored_ids(&d, ids);
            damage(&d, ids[0], 0, FLIP_BYTE);
            iof_test_platform_cut_power_at_write(d.port, n, lands);
            struct iof_flag_record records[3];
            struct iof_held held;
            enum iof_store_result result = start(&d, "1.0.0", declared, 3, records, &held);
            if (!iof_test_platform_power_is_cut(d.port)) {
                CHECK(result == IOF_STORE_DAMAGED);
                done = true;
                iof_test_platform_free(d.port);
                break;
            }
            CHECK(result == IOF_STORE_ERR_IO);
            CHECK(!held.holds_set);
            CHECK(held.full_report);
            iof_test_platform_power_on(d.port);
            struct iof_flag_record after[3];
            enum iof_store_result next = start(&d, "1.0.0", declared, 3, after, &held);
            CHECK(next == IOF_STORE_OK || next == IOF_STORE_DAMAGED);
            CHECK(!held.holds_set);
            CHECK(held.full_report);
            for (size_t i = 0; i < 3; i++)
                CHECK(records_equal(&after[i], &off));
            iof_test_platform_free(d.port);
        }
        if (done) {
            writes = n - 1;
            break;
        }
    }
    /* Mark the commit record cleared, delete the record of the version last fully
     * reported and the three flag records, then the commit. */
    CHECK(writes == 6);
}

/* A record field the CRC can't catch: `bytes` bytes at `at` in the body of record `id`
 * set to `value`, big-endian; no bytes empties the body. */
struct bad_field {
    const char *what;
    uint32_t id;
    size_t at, bytes;
    uint64_t value;
};

/* Each field check, on the records damaged_device writes: the commit record (1), set
 * 9's first piece (0x1000) and the record of new-filter (0x8000), confirmed under
 * firmware 1.0.0. */
static const struct bad_field bad_fields[] = {
    {"commit names slot 2", 0x0001, 0, 1, 2},
    {"commit gives a set length of 0", 0x0001, 1, 4, 0},
    {"commit gives set number 8 for set 9", 0x0001, 5, 8, 8},
    {"an empty piece", 0x1000, 0, 0, 0},
    {"flag state 4", 0x8000, 0, 1, 4},
    {"flag mark bit 32", 0x8000, 1, 1, 32},
    {"flag name length one too long", 0x8000, 14, 2, 11},
};

/* Rewrites one field of a record as `bad` says, and makes its CRC valid again. */
static void set_field(struct device *d, const struct bad_field *bad)
{
    uint8_t buf[128];
    size_t len;
    const struct iof_platform *p = &d->platform;
    CHECK(p->store_read(p->ctx, bad->id, buf, sizeof buf, &len) == 0);
    if (bad->bytes == 0) {
        len = 13;
        memset(buf + 5, 0, 4);
    }
    for (size_t i = 0; i < bad->bytes; i++)
        buf[9 + bad->at + i] = (uint8_t)(bad->value >> (8 * (bad->bytes - 1 - i)));
    uint32_t crc = crc32(buf, len - 4);
    for (int i = 0; i < 4; i++)
        buf[len - 4 + i] = (uint8_t)(crc >> (24 - 8 * i));
    CHECK(p->store_write(p->ctx, bad->id, buf, len) == 0);
}

/* A record whose CRC is valid but one of whose fields is not is damage too. */
static void test_a_record_with_a_valid_crc_and_a_bad_field(void)
{
    for (size_t i = 0; i < sizeof bad_fields / sizeof bad_fields[0]; i++) {
        struct device d;
        damaged_device(&d);
        set_field(&d, &bad_fields[i]);
        int before = failures;
        check_cleared(&d, IOF_STORE_DAMAGED);
        iof_test_platform_power_on(d.port);
        check_cleared(&d, IOF_STORE_OK);
        if (failures != before)
            printf("bad field: %s\n", bad_fields[i].what);
        iof_test_platform_free(d.port);
    }
}

/* A record longer than this build's pieces, as an update that makes them smaller
 * leaves, is damage and not a missing record: the reverted record after it is not lost
 * silently, every flag is off and a full report is due. */
static void test_a_record_too_large_for_this_build(void)
{
    static const char *const names[] = {
        "a-name-of-seventy-bytes-xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx", "new-filter"};
    struct device d;
    struct iof_flag_record records[2];
    struct iof_held held;
    device_new(&d, 128);
    CHECK(start_on(&large_pieces, &d, "1.0.0", names, 2, records, &held) == IOF_STORE_OK);
    CHECK(large_pieces.flag_write(0, &confirmed) == IOF_STORE_OK);
    CHECK(large_pieces.flag_write(1, &reverted) == IOF_STORE_OK);
    iof_test_platform_power_on(d.port);
    check_cleared(&d, IOF_STORE_DAMAGED);
    iof_test_platform_power_on(d.port);
    check_cleared(&d, IOF_STORE_OK);
    iof_test_platform_free(d.port);
}

/* A firmware update that changes the sizes (IOF-51, IOF-52): a set must fit the receive
 * buffer as well as a slot, a held set the new buffer can't take is damage, and larger
 * pieces still read a set saved in smaller ones while smaller pieces can't. */
static void test_a_firmware_update_that_changes_the_sizes(void)
{
    struct device d;
    struct iof_held held;

    device_new(&d, 128);
    CHECK(start_on(&small_buffer, &d, "1.0.0", NULL, 0, NULL, &held) == IOF_STORE_OK);
    CHECK(save_on(&small_buffer, 6, 200) == IOF_STORE_ERR_TOO_LARGE);
    CHECK(save_on(&small_buffer, 6, 128) == IOF_STORE_OK);
    iof_test_platform_power_on(d.port);
    CHECK(start_on(&small_buffer, &d, "1.0.0", NULL, 0, NULL, &held) == IOF_STORE_OK);
    CHECK(holds(&held, 6, 128));
    iof_test_platform_free(d.port);

    device_new(&d, 128);
    CHECK(start(&d, "1.0.0", NULL, 0, NULL, &held) == IOF_STORE_OK);
    CHECK(save(6, 200) == IOF_STORE_OK);
    iof_test_platform_power_on(d.port);
    CHECK(start_on(&small_buffer, &d, "2.0.0", NULL, 0, NULL, &held) == IOF_STORE_DAMAGED);
    CHECK(!held.holds_set);
    CHECK(held.full_report);
    iof_test_platform_power_on(d.port);
    CHECK(start_on(&small_buffer, &d, "2.0.0", NULL, 0, NULL, &held) == IOF_STORE_OK);
    CHECK(!held.holds_set);
    iof_test_platform_free(d.port);

    device_new(&d, 128);
    CHECK(start(&d, "1.0.0", NULL, 0, NULL, &held) == IOF_STORE_OK);
    CHECK(save(6, 200) == IOF_STORE_OK);
    iof_test_platform_power_on(d.port);
    CHECK(start_on(&large_pieces, &d, "2.0.0", NULL, 0, NULL, &held) == IOF_STORE_OK);
    CHECK(holds(&held, 6, 200));
    CHECK(save_on(&large_pieces, 7, 200) == IOF_STORE_OK);
    iof_test_platform_power_on(d.port);
    CHECK(start_on(&large_pieces, &d, "2.0.0", NULL, 0, NULL, &held) == IOF_STORE_OK);
    CHECK(holds(&held, 7, 200));
    iof_test_platform_power_on(d.port);
    CHECK(start(&d, "3.0.0", NULL, 0, NULL, &held) == IOF_STORE_DAMAGED);
    CHECK(!held.holds_set);
    CHECK(held.full_report);
    iof_test_platform_free(d.port);
}

/* A record of a flag no longer declared that a new version returns to trial, or that
 * is rewritten once reported, keeps the firmware version it was written with, so a longer running
 * version can't make it outgrow a piece. 11 + 5 + 48 bytes fill a 64-byte piece. */
static void test_rewriting_an_undeclared_record_under_a_longer_version(void)
{
    static const char *const names[] = {"a-name-that-is-forty-eight-bytes-long-xxxxxxxxxx",
                                        "b-name-that-is-forty-eight-bytes-long-xxxxxxxxxx"};
    static const struct iof_flag_record *const written[] = {&confirmed_awaiting,
                                                            &reverted_awaiting};
    struct device d;
    struct iof_flag_record records[2];
    struct iof_held held;
    device_new(&d, 77);
    write_records(&d, names, 2, written);
    for (int i = 0; i < 2; i++) {
        iof_test_platform_power_on(d.port);
        CHECK(start(&d, "2.0.0-rc1", NULL, 0, NULL, &held) == IOF_STORE_OK);
        CHECK(iof_store_new_version(NULL, NULL) == IOF_STORE_OK);
    }
    iof_test_platform_power_on(d.port);
    CHECK(start(&d, "1.0.0", names, 2, records, &held) == IOF_STORE_OK);
    CHECK(records_equal(&records[0], &trial_awaiting));
    CHECK(records_equal(&records[1], &reverted_awaiting));

    iof_test_platform_power_on(d.port);
    CHECK(start(&d, "2.0.0-rc1", NULL, 0, NULL, &held) == IOF_STORE_OK);
    CHECK(iof_store_undeclared_reported() == IOF_STORE_OK);
    iof_test_platform_power_on(d.port);
    CHECK(start(&d, "1.0.0", names, 2, records, &held) == IOF_STORE_OK);
    struct iof_flag_record reverted_delivered = reverted_awaiting;
    reverted_delivered.awaiting_report = false;
    CHECK(records_equal(&records[0], &off));
    CHECK(records_equal(&records[1], &reverted_delivered));
    iof_test_platform_free(d.port);
}

/* What the store can't take is refused before it writes anything. */
static void test_refuses_what_it_cannot_store(void)
{
    struct device d;
    struct iof_flag_record records[1];
    struct iof_held held;

    device_new(&d, 128);
    CHECK(iof_store_start(NULL, records, &held) == IOF_STORE_ERR_CONFIG);
    CHECK(iof_store_save_set((const uint8_t *)"x", 1, 1) == IOF_STORE_ERR_CONFIG);
    CHECK(iof_store_flag_write(0, &confirmed) == IOF_STORE_ERR_CONFIG);
    CHECK(iof_store_report_delivered(1, true) == IOF_STORE_ERR_CONFIG);
    CHECK(iof_store_fields_delivered(7) == IOF_STORE_ERR_CONFIG);
    CHECK(iof_store_full_report_due() == IOF_STORE_ERR_CONFIG);
    size_t k = 0;
    struct iof_undeclared u;
    bool found = true;
    CHECK(iof_store_undeclared_next(&k, &u, &found) == IOF_STORE_ERR_CONFIG && !found);
    CHECK(iof_store_undeclared_reported() == IOF_STORE_ERR_CONFIG);
    CHECK(iof_store_new_version(records, updated) == IOF_STORE_ERR_CONFIG);
    struct iof_store_config config = {NULL, &rules, "1.0.0", NULL, 0, false};
    CHECK(iof_store_start(&config, records, &held) == IOF_STORE_ERR_CONFIG);
    config.platform = &d.platform;
    config.rules = NULL;
    CHECK(iof_store_start(&config, records, &held) == IOF_STORE_ERR_CONFIG);
    config.rules = &rules;
    config.firmware_version = NULL;
    CHECK(iof_store_start(&config, records, &held) == IOF_STORE_ERR_CONFIG);
    iof_test_platform_free(d.port);

    /* A store whose records can't hold a 64-byte piece. */
    device_new(&d, 76);
    CHECK(start(&d, "1.0.0", NULL, 0, NULL, &held) == IOF_STORE_ERR_CONFIG);
    iof_test_platform_free(d.port);
    device_new(&d, 77);
    CHECK(start(&d, "1.0.0", NULL, 0, NULL, &held) == IOF_STORE_OK);
    iof_test_platform_free(d.port);

    /* A flag whose name and firmware version don't fit in a 64-byte record body. */
    device_new(&d, 128);
    static const char *const fits[] = {"a-name-that-is-forty-eight-bytes-long-xxxxxxxxxx"};
    static const char *const too_long[] = {"a-name-that-is-forty-nine-bytes-long-xxxxxxxxxxxx"};
    CHECK(start(&d, "1.0.0", fits, 1, records, &held) == IOF_STORE_OK);
    CHECK(start(&d, "1.0.0", too_long, 1, records, &held) == IOF_STORE_ERR_CONFIG);
    CHECK(records_equal(&records[0], &off));
    CHECK(start(&d, "1.0.0", fits, 1, records, &held) == IOF_STORE_OK);
    CHECK(iof_store_flag_write(1, &confirmed) == IOF_STORE_ERR_CONFIG);

    /* A flag name that grew after the start is refused, not written past a piece. */
    static char grown[64] = "short";
    static const char *const grows[] = {grown};
    CHECK(start(&d, "1.0.0", grows, 1, records, &held) == IOF_STORE_OK);
    memset(grown, 'x', 49);
    CHECK(iof_store_flag_write(0, &confirmed) == IOF_STORE_ERR_CONFIG);
    memset(grown + 48, 0, 1);
    CHECK(iof_store_flag_write(0, &confirmed) == IOF_STORE_OK);

    /* A write that fails reports it. */
    iof_test_platform_cut_power_at_write(d.port, 1, false);
    CHECK(iof_store_flag_write(0, &confirmed) == IOF_STORE_ERR_IO);
    iof_test_platform_free(d.port);
}

/* The largest set is the smaller of a slot and the receive buffer (IOF-51, IOF-52). */
static void test_largest_set(void)
{
    CHECK(main_build.set_max() == 256);    /* a 256-byte slot, a 512-byte buffer */
    CHECK(small_buffer.set_max() == 128);  /* a 256-byte slot, a 128-byte buffer */
}

/* Revert numbers start at 1 and rise by one, across restarts and across a clearing for
 * other damage, so a retry names one revert. A damaged counter is cleared with the rest. */
static void test_revert_numbers(void)
{
    struct device d;
    struct iof_held held;
    uint32_t n = 0;
    device_new(&d, 128);
    CHECK(start(&d, "1.0.0", NULL, 0, NULL, &held) == IOF_STORE_OK);
    CHECK(iof_store_next_revert(&n) == IOF_STORE_OK && n == 1);
    CHECK(iof_store_next_revert(&n) == IOF_STORE_OK && n == 2);
    iof_test_platform_power_on(d.port);
    CHECK(start(&d, "1.0.0", NULL, 0, NULL, &held) == IOF_STORE_OK);
    CHECK(iof_store_next_revert(&n) == IOF_STORE_OK && n == 3);

    /* A number whose save fails is still given, and not again before a restart. */
    iof_test_platform_cut_power_at_write(d.port, 1, false);
    CHECK(iof_store_next_revert(&n) == IOF_STORE_ERR_IO && n == 4);
    CHECK(iof_store_next_revert(&n) == IOF_STORE_ERR_IO && n == 5);
    iof_test_platform_power_on(d.port);
    CHECK(start(&d, "1.0.0", NULL, 0, NULL, &held) == IOF_STORE_OK);
    CHECK(iof_store_next_revert(&n) == IOF_STORE_OK && n == 4);

    /* Damage elsewhere clears the store but keeps the counter. */
    CHECK(save(9, 200) == IOF_STORE_OK);
    iof_test_platform_power_on(d.port);
    damage(&d, 0x0001, 0x0001, FLIP_BYTE); /* the commit record */
    CHECK(start(&d, "1.0.0", NULL, 0, NULL, &held) == IOF_STORE_DAMAGED);
    CHECK(iof_store_next_revert(&n) == IOF_STORE_OK && n == 5);

    /* A damaged counter is damage: the store is cleared and numbers start again. */
    iof_test_platform_power_on(d.port);
    damage(&d, 0x0002, 0x0002, FLIP_BYTE);
    CHECK(start(&d, "1.0.0", NULL, 0, NULL, &held) == IOF_STORE_DAMAGED);
    CHECK(iof_store_next_revert(&n) == IOF_STORE_OK && n == 1);

    /* A store that has not started gives none. */
    iof_test_platform_cut_power_at_write(d.port, 1, false);
    CHECK(iof_store_next_revert(&n) == IOF_STORE_ERR_IO);
    CHECK(start(&d, "1.0.0", NULL, 0, NULL, &held) == IOF_STORE_ERR_IO);
    CHECK(iof_store_next_revert(&n) == IOF_STORE_ERR_CONFIG);
    iof_test_platform_free(d.port);
}

/* The mark of the field values delivered is given at the next start: 0 when none was
 * saved, and 1 when it is damaged, which clears nothing. */
static void test_fields_mark(void)
{
    struct device d;
    struct iof_held held;
    struct iof_flag_record records[1];
    device_new(&d, 128);
    CHECK(start(&d, "1.0.0", declared, 1, records, &held) == IOF_STORE_OK);
    CHECK(held.fields == 0);
    CHECK(iof_store_fields_delivered(4000000000u) == IOF_STORE_OK);
    iof_test_platform_power_on(d.port);
    CHECK(start(&d, "1.0.0", declared, 1, records, &held) == IOF_STORE_OK);
    CHECK(held.fields == 4000000000u);
    iof_test_platform_power_on(d.port);
    damage(&d, 0x0007, 0x0007, FLIP_BYTE);
    CHECK(start(&d, "1.0.0", declared, 1, records, &held) == IOF_STORE_OK);
    CHECK(held.fields == 1);
    iof_test_platform_cut_power_at_write(d.port, 1, false);
    CHECK(iof_store_fields_delivered(7) == IOF_STORE_ERR_IO);
    iof_test_platform_free(d.port);
}

/* A delivered report saves the next sequence number, and a full one the firmware
 * version it came from: a full report is due again only on another version, or after
 * the store is cleared. A damaged sequence number starts again at 0 with a full report
 * due, and clears nothing. */
static void test_report_sequence_and_version(void)
{
    struct device d;
    struct iof_held held;
    struct iof_flag_record records[1];
    static const struct iof_flag_record *const written[] = {&trial};
    device_new(&d, 128);
    write_records(&d, declared, 1, written);
    iof_test_platform_power_on(d.port);
    CHECK(start(&d, "1.0.0", declared, 1, records, &held) == IOF_STORE_OK);
    CHECK(held.full_report && held.sequence == 0);
    CHECK(iof_store_report_delivered(1, false) == IOF_STORE_OK);
    iof_test_platform_power_on(d.port);
    CHECK(start(&d, "1.0.0", declared, 1, records, &held) == IOF_STORE_OK);
    CHECK(held.full_report && held.sequence == 1);
    CHECK(iof_store_report_delivered(4000000000u, true) == IOF_STORE_OK);
    iof_test_platform_power_on(d.port);
    CHECK(start(&d, "1.0.0", declared, 1, records, &held) == IOF_STORE_OK);
    CHECK(!held.full_report && held.sequence == 4000000000u);
    /* A full report asked for is due at each start until one is delivered. */
    CHECK(iof_store_full_report_due() == IOF_STORE_OK);
    for (int i = 0; i < 2; i++) {
        iof_test_platform_power_on(d.port);
        CHECK(start(&d, "1.0.0", declared, 1, records, &held) == IOF_STORE_OK);
        CHECK(held.full_report && held.sequence == 4000000000u);
    }
    CHECK(iof_store_report_delivered(4000000000u, true) == IOF_STORE_OK);
    iof_test_platform_power_on(d.port);
    CHECK(start(&d, "1.0.0", declared, 1, records, &held) == IOF_STORE_OK);
    CHECK(!held.full_report);
    iof_test_platform_cut_power_at_write(d.port, 1, false);
    CHECK(iof_store_full_report_due() == IOF_STORE_ERR_IO);
    iof_test_platform_power_on(d.port);
    CHECK(start(&d, "1.0.1", declared, 1, records, &held) == IOF_STORE_OK);
    CHECK(held.full_report);

    iof_test_platform_power_on(d.port);
    damage(&d, 0x0004, 0x0004, FLIP_BYTE);
    CHECK(start(&d, "1.0.0", declared, 1, records, &held) == IOF_STORE_OK);
    CHECK(held.full_report && held.sequence == 0);
    CHECK(records_equal(&records[0], &trial));

    CHECK(iof_store_report_delivered(1, true) == IOF_STORE_OK);
    iof_test_platform_power_on(d.port);
    damage(&d, 0x8000, 0x8000, FLIP_BYTE); /* the flag record */
    check_cleared(&d, IOF_STORE_DAMAGED);
    check_cleared(&d, IOF_STORE_OK);

    /* A failed save is reported. */
    iof_test_platform_cut_power_at_write(d.port, 1, false);
    CHECK(iof_store_report_delivered(2, false) == IOF_STORE_ERR_IO);
    iof_test_platform_power_on(d.port);
    CHECK(start(&d, "1.0.0", NULL, 0, NULL, &held) == IOF_STORE_OK);
    iof_test_platform_cut_power_at_write(d.port, 2, false);
    CHECK(iof_store_report_delivered(2, true) == IOF_STORE_ERR_IO);
    iof_test_platform_free(d.port);

    /* A version longer than a piece can't be saved as reported. */
    static const char long_version[80] =
        "1.0.0-a-version-longer-than-the-sixty-four-bytes-of-a-piece-of-the-test-build";
    device_new(&d, 128);
    CHECK(start(&d, long_version, NULL, 0, NULL, &held) == IOF_STORE_OK);
    CHECK(iof_store_report_delivered(1, true) == IOF_STORE_ERR_CONFIG);
    iof_test_platform_free(d.port);
}

/* The powered-on seconds without contact survive a restart, and survive a clearing
 * for other damage. A damaged counter is damage: the store is cleared and the count is
 * 0 (IOF-93). */
static void test_contact_seconds(void)
{
    struct device d;
    struct iof_held held;
    device_new(&d, 128);
    CHECK(start(&d, "1.0.0", NULL, 0, NULL, &held) == IOF_STORE_OK);
    CHECK(held.contact_s == 0);
    CHECK(iof_store_contact_save(4000000000u) == IOF_STORE_OK);
    iof_test_platform_power_on(d.port);
    CHECK(start(&d, "1.0.0", NULL, 0, NULL, &held) == IOF_STORE_OK);
    CHECK(held.contact_s == 4000000000u);

    CHECK(save(9, 200) == IOF_STORE_OK);
    iof_test_platform_power_on(d.port);
    damage(&d, 0x0001, 0x0001, FLIP_BYTE); /* the commit record */
    CHECK(start(&d, "1.0.0", NULL, 0, NULL, &held) == IOF_STORE_DAMAGED);
    CHECK(held.contact_s == 4000000000u);

    iof_test_platform_power_on(d.port);
    damage(&d, 0x0003, 0x0003, TRUNCATE);
    CHECK(start(&d, "1.0.0", NULL, 0, NULL, &held) == IOF_STORE_DAMAGED);
    CHECK(held.contact_s == 0);
    iof_test_platform_power_on(d.port);
    CHECK(start(&d, "1.0.0", NULL, 0, NULL, &held) == IOF_STORE_OK);
    CHECK(held.contact_s == 0);

    /* A failed save is reported, and a store that has not started saves nothing. */
    iof_test_platform_cut_power_at_write(d.port, 1, false);
    CHECK(iof_store_contact_save(5) == IOF_STORE_ERR_IO);
    CHECK(start(&d, "1.0.0", NULL, 0, NULL, &held) == IOF_STORE_ERR_IO);
    CHECK(held.contact_s == 0);
    CHECK(iof_store_contact_save(5) == IOF_STORE_ERR_CONFIG);
    iof_test_platform_free(d.port);
}

/* The boot record of read marks in flash (design/agent.md, Crash detection and read
 * marks) survives a restart and a clearing for other damage; a missing or damaged one is
 * unknown. */
static void test_boot_record(void)
{
    struct device d;
    struct iof_held held;
    struct iof_flag_record records[2];
    struct iof_boot boot = {9, 9, true};
    device_new(&d, 128);
    CHECK(start(&d, "1.0.0", declared, 2, records, &held) == IOF_STORE_OK);
    CHECK(iof_store_boot(&boot) == IOF_STORE_DAMAGED);
    CHECK(boot.number == 0 && boot.first == 0 && !boot.done);
    CHECK(iof_store_boot_save(&(struct iof_boot){4000000000u, 3999999999u, false}) == IOF_STORE_OK);

    CHECK(save(9, 200) == IOF_STORE_OK);
    iof_test_platform_power_on(d.port);
    damage(&d, 0x0001, 0x0001, FLIP_BYTE); /* the commit record */
    CHECK(start(&d, "1.0.0", declared, 2, records, &held) == IOF_STORE_DAMAGED);
    CHECK(iof_store_boot(&boot) == IOF_STORE_OK);
    CHECK(boot.number == 4000000000u && boot.first == 3999999999u && !boot.done);
    CHECK(iof_store_boot_save(&(struct iof_boot){7, 7, true}) == IOF_STORE_OK);
    CHECK(iof_store_boot(&boot) == IOF_STORE_OK);
    CHECK(boot.number == 7 && boot.first == 7 && boot.done);

    iof_test_platform_power_on(d.port);
    damage(&d, 0x0006, 0x0006, FLIP_BYTE);
    CHECK(start(&d, "1.0.0", declared, 2, records, &held) == IOF_STORE_OK);
    CHECK(iof_store_boot(&boot) == IOF_STORE_DAMAGED && boot.number == 0);

    iof_test_platform_cut_power_at_write(d.port, 1, false);
    CHECK(iof_store_boot_save(&(struct iof_boot){1, 1, true}) == IOF_STORE_ERR_IO);
    /* A store that has not started has none. */
    CHECK(start(&d, "1.0.0", declared, 2, records, &held) == IOF_STORE_ERR_IO);
    CHECK(iof_store_boot(&boot) == IOF_STORE_ERR_CONFIG);
    CHECK(iof_store_boot_save(&boot) == IOF_STORE_ERR_CONFIG);
    iof_test_platform_free(d.port);
}

/* With read marks in flash, each flag's read mark is kept in its own record, so a start
 * takes as many declared flags as without: here 4097. A build without them keeps no
 * mark, drops one it rewrites, and fits a longer name in a piece. */
static void test_read_marks_in_flag_records(void)
{
    static char names[4097][8];
    static const char *flags[4097];
    static struct iof_flag_record records[4097];
    struct device d;
    struct iof_held held;
    for (size_t i = 0; i < 4097; i++) {
        snprintf(names[i], sizeof names[i], "f%zu", i);
        flags[i] = names[i];
    }
    device_new(&d, 128);
    CHECK(start_on(&marks_in_flash, &d, "1.0.0", flags, 4097, records, &held) == IOF_STORE_OK);
    struct iof_flag_record marked = {IOF_STATE_TRIAL, 0, 0, false, true, 4000000000u, false, 0, 0, false, false};
    CHECK(marks_in_flash.flag_write(4096, &marked) == IOF_STORE_OK);
    iof_test_platform_power_on(d.port);
    CHECK(start_on(&marks_in_flash, &d, "1.0.0", flags, 4097, records, &held) == IOF_STORE_OK);
    CHECK(records_equal(&records[4096], &marked));
    CHECK(records_equal(&records[4095], &off));

    /* The main build reads the mark and writes none. */
    iof_test_platform_power_on(d.port);
    CHECK(start(&d, "1.0.0", flags, 4097, records, &held) == IOF_STORE_OK);
    CHECK(records[4096].read_boot == 4000000000u);
    CHECK(iof_store_flag_write(4096, &records[4096]) == IOF_STORE_OK);
    iof_test_platform_power_on(d.port);
    CHECK(start_on(&marks_in_flash, &d, "1.0.0", flags, 4097, records, &held) == IOF_STORE_OK);
    marked.read_boot = 0;
    CHECK(records_equal(&records[4096], &marked));

    /* A confirmed flag returned to trial by a new firmware version loses its mark. */
    struct iof_flag_record confirmed_marked = {IOF_STATE_CONFIRMED, 0, 0, false, false, 5, false, 0, 0, false, false};
    CHECK(marks_in_flash.flag_write(0, &confirmed_marked) == IOF_STORE_OK);
    iof_test_platform_power_on(d.port);
    CHECK(start(&d, "2.0.0", flags, 4097, records, &held) == IOF_STORE_OK);
    CHECK(records[0].read_boot == 5);
    CHECK(iof_store_new_version(records, updated) == IOF_STORE_OK);
    CHECK(records[0].state == IOF_STATE_TRIAL && records[0].read_boot == 0);
    iof_test_platform_free(d.port);

    /* 11 bytes, a 5-byte version and a 48-byte name fill a 64-byte piece: a mark
     * does not fit. */
    static const char *const long_name[] = {"nnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnn"};
    device_new(&d, 128);
    CHECK(start_on(&marks_in_flash, &d, "1.0.0", long_name, 1, records, &held) ==
          IOF_STORE_ERR_CONFIG);
    CHECK(start_on(&small_buffer, &d, "1.0.0", long_name, 1, records, &held) == IOF_STORE_OK);
    iof_test_platform_free(d.port);
}

int main(void)
{
    test_first_start_holds_nothing();
    test_holds_a_set_across_power_cycles();
    test_power_cut_at_every_write_of_a_save();
    test_refuses_a_set_larger_than_a_slot();
    test_flag_records_survive_a_reordered_list();
    test_reconcile_rules();
    test_a_new_version_stamps_records_under_conditions();
    test_a_condition_needs_room_in_its_record();
    test_reconcile_is_idempotent_across_power_cuts();
    test_undeclared_records_until_reported();
    test_a_damaged_record_leaves_every_flag_off();
    test_a_stored_set_that_fails_its_signature();
    test_a_start_that_can_read_nothing();
    test_a_start_whose_reads_fail_while_writes_work();
    test_power_cut_while_clearing();
    test_a_record_with_a_valid_crc_and_a_bad_field();
    test_a_record_too_large_for_this_build();
    test_a_firmware_update_that_changes_the_sizes();
    test_rewriting_an_undeclared_record_under_a_longer_version();
    test_refuses_what_it_cannot_store();
    test_largest_set();
    test_revert_numbers();
    test_contact_seconds();
    test_report_sequence_and_version();
    test_fields_mark();
    test_boot_record();
    test_read_marks_in_flag_records();
    return failures != 0;
}
