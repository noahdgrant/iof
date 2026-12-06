/* The STM32L476 example's record store (src/store_log.c), on a RAM flash that behaves as
 * the chip's does: a double word programs once, from erased, and a program or erase can
 * be made to fail, or to cut power at a chosen step (IOF-16, IOF-17). */
#include <stdio.h>
#include <string.h>

#include "check.h"
#include "iof/iof.h"
#include "store_log.h"

#define NO_FAULT 0xffffffffu

static uint8_t ram[2 * STORE_HALF_SIZE];
static unsigned operations;   /* programs and erases so far */
static unsigned fail_at;      /* the operation that fails, counting from 1, or NO_FAULT */
static bool power_cut;        /* from fail_at on, every operation fails and writes nothing */
static unsigned fail_erase_at; /* the erase that fails, counting from 1, or NO_FAULT */
static unsigned erases;
static bool dead;

static int ram_program(void *ctx, uint32_t offset, const uint8_t dword[8])
{
    static const uint8_t erased[8] = {0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff};

    (void)ctx;
    operations++;
    if (dead || operations == fail_at) {
        dead = dead || power_cut;
        return -1;
    }
    if (offset % 8 != 0 || offset + 8 > sizeof ram || memcmp(ram + offset, erased, 8) != 0)
        return -1; /* flash cannot program a double word twice */
    memcpy(ram + offset, dword, 8);
    return 0;
}

static int ram_erase(void *ctx, unsigned half)
{
    (void)ctx;
    operations++;
    erases++;
    if (dead || operations == fail_at || erases == fail_erase_at) {
        dead = dead || (power_cut && operations == fail_at);
        return -1;
    }
    memset(ram + half * STORE_HALF_SIZE, 0xff, STORE_HALF_SIZE);
    return 0;
}

static const struct store_flash flash = {ram, ram_program, ram_erase, NULL};

static void reset_flash(void)
{
    memset(ram, 0xff, sizeof ram);
    operations = erases = 0;
    fail_at = fail_erase_at = NO_FAULT;
    power_cut = dead = false;
}

/* A restart after a power cut: the flash works again. */
static int reopen(struct store *s)
{
    dead = false;
    fail_at = fail_erase_at = NO_FAULT;
    return store_open(s, &flash);
}

static int put(struct store *s, uint32_t id, unsigned char fill, size_t len)
{
    unsigned char data[STORE_RECORD_MAX];

    memset(data, fill, len);
    return store_write(s, id, data, len);
}

/* True when `id` reads as `len` bytes of `fill`. */
static bool holds(struct store *s, uint32_t id, unsigned char fill, size_t len)
{
    unsigned char data[STORE_RECORD_MAX];
    size_t got = 0;

    if (store_read(s, id, data, sizeof data, &got) != 0 || got != len)
        return false;
    for (size_t i = 0; i < len; i++)
        if (data[i] != fill)
            return false;
    return true;
}

static bool missing(struct store *s, uint32_t id)
{
    unsigned char data[STORE_RECORD_MAX];
    size_t got;

    return store_read(s, id, data, sizeof data, &got) == IOF_ERR_NOT_FOUND;
}

static void test_write_read_overwrite_delete(void)
{
    struct store s;
    unsigned char small[4];
    size_t got;

    reset_flash();
    CHECK(store_open(&s, &flash) == 0);
    CHECK(missing(&s, 7));
    CHECK(put(&s, 7, 0xaa, 5) == 0);
    CHECK(holds(&s, 7, 0xaa, 5));
    CHECK(put(&s, 7, 0xbb, 12) == 0);
    CHECK(holds(&s, 7, 0xbb, 12));
    CHECK(store_read(&s, 7, small, sizeof small, &got) == -2); /* too small */
    CHECK(put(&s, 8, 0, 0) == 0);
    CHECK(holds(&s, 8, 0, 0));
    CHECK(store_delete(&s, 7) == 0);
    CHECK(missing(&s, 7));
    CHECK(store_delete(&s, 7) == 0); /* nothing to delete */
    CHECK(store_delete(&s, 99) == 0);
    CHECK(put(&s, 9, 1, STORE_RECORD_MAX + 1) == -1);
    CHECK(put(&s, 9, 1, STORE_RECORD_MAX) == 0);
    CHECK(holds(&s, 9, 1, STORE_RECORD_MAX));
}

static void test_not_open(void)
{
    struct store s;
    unsigned char data[8];
    size_t got;

    memset(&s, 0, sizeof s);
    CHECK(store_read(&s, 1, data, sizeof data, &got) == -1);
    CHECK(store_write(&s, 1, data, sizeof data) == -1);
    CHECK(store_delete(&s, 1) == -1);
}

static void test_records_survive_a_restart(void)
{
    struct store s;

    reset_flash();
    CHECK(store_open(&s, &flash) == 0);
    CHECK(put(&s, 1, 0x11, 20) == 0);
    CHECK(put(&s, 2, 0x22, 3) == 0);
    CHECK(put(&s, 1, 0x33, 21) == 0);
    CHECK(put(&s, 3, 0x44, 8) == 0);
    CHECK(store_delete(&s, 2) == 0);
    CHECK(reopen(&s) == 0);
    CHECK(holds(&s, 1, 0x33, 21));
    CHECK(missing(&s, 2));
    CHECK(holds(&s, 3, 0x44, 8));
}

static void test_a_full_half_is_copied_live_records_only(void)
{
    struct store s;
    unsigned char round;

    reset_flash();
    CHECK(store_open(&s, &flash) == 0);
    CHECK(put(&s, 1, 0x01, 100) == 0);
    CHECK(put(&s, 2, 0x02, 100) == 0);
    CHECK(put(&s, 3, 0x03, 100) == 0);
    CHECK(store_delete(&s, 3) == 0);
    /* Hundreds of rewrites of one record fill a half many times over. */
    for (round = 0; round < 200; round++)
        CHECK(put(&s, 4, round, STORE_RECORD_MAX) == 0);
    CHECK(s.seq > 5);
    CHECK(holds(&s, 1, 0x01, 100));
    CHECK(holds(&s, 2, 0x02, 100));
    CHECK(missing(&s, 3));
    CHECK(holds(&s, 4, 199, STORE_RECORD_MAX));
    CHECK(reopen(&s) == 0);
    CHECK(holds(&s, 1, 0x01, 100));
    CHECK(missing(&s, 3));
    CHECK(holds(&s, 4, 199, STORE_RECORD_MAX));
    /* The half that is not active is erased. */
    for (uint32_t i = 0; i < STORE_HALF_SIZE; i++)
        if (ram[(1u - s.active) * STORE_HALF_SIZE + i] != 0xff) {
            CHECK(!"the other half is erased");
            break;
        }
}

static void test_a_store_of_nothing_of_ours_starts_fresh(void)
{
    struct store s;

    reset_flash();
    memset(ram, 0x5a, sizeof ram);
    CHECK(store_open(&s, &flash) == 0);
    CHECK(missing(&s, 1));
    CHECK(put(&s, 1, 9, 9) == 0);
    CHECK(reopen(&s) == 0);
    CHECK(holds(&s, 1, 9, 9));
}

static void test_a_flash_that_cannot_erase_fails_the_open(void)
{
    struct store s;

    reset_flash();
    memset(ram, 0x5a, sizeof ram);
    fail_erase_at = 1;
    CHECK(store_open(&s, &flash) == -1);
    CHECK(!s.open);
    CHECK(missing(&s, 1) == false); /* a store that is not open reads -1, not not-found */
}

static void test_damage_ends_the_scan_and_the_half_is_copied(void)
{
    struct store s;

    reset_flash();
    CHECK(store_open(&s, &flash) == 0);
    CHECK(put(&s, 1, 0x11, 16) == 0);
    CHECK(put(&s, 2, 0x22, 16) == 0);
    CHECK(put(&s, 2, 0x33, 16) == 0);
    /* A bit flips in the last record's data: its CRC no longer fits. */
    ram[s.active * STORE_HALF_SIZE + s.end - 1 - 7] ^= 0x01;
    CHECK(reopen(&s) == 0);
    CHECK(holds(&s, 1, 0x11, 16));
    CHECK(holds(&s, 2, 0x22, 16)); /* the earlier record, not the damaged one */
    CHECK(put(&s, 5, 0x55, 4) == 0);
    CHECK(reopen(&s) == 0);
    CHECK(holds(&s, 5, 0x55, 4));
    CHECK(holds(&s, 1, 0x11, 16));
}

static void test_a_missing_commit_mark_is_damage(void)
{
    struct store s;
    uint32_t end;

    reset_flash();
    CHECK(store_open(&s, &flash) == 0);
    CHECK(put(&s, 1, 0x11, 8) == 0);
    end = s.end;
    CHECK(put(&s, 1, 0x22, 8) == 0);
    /* Erase the commit double word of the second entry, as a cut before it leaves it. */
    memset(ram + s.active * STORE_HALF_SIZE + end + 8, 0xff, 8);
    CHECK(reopen(&s) == 0);
    CHECK(holds(&s, 1, 0x11, 8));
}

static void test_the_newer_half_wins_when_both_are_valid(void)
{
    struct store s;

    reset_flash();
    CHECK(store_open(&s, &flash) == 0);
    CHECK(put(&s, 1, 0x11, 8) == 0);
    /* The copy's header is written, and the cut comes before the old half is erased: the
     * erase of the old half fails. */
    fail_erase_at = erases + 2; /* the copy's erase of the new half, then of the old */
    for (unsigned i = 0; put(&s, 2, 0x22, STORE_RECORD_MAX) == 0 && i < 100; i++) {
    }
    CHECK(reopen(&s) == 0);
    CHECK(holds(&s, 1, 0x11, 8));
    CHECK(holds(&s, 2, 0x22, STORE_RECORD_MAX));
    for (uint32_t i = 0; i < STORE_HALF_SIZE; i++)
        if (ram[(1u - s.active) * STORE_HALF_SIZE + i] != 0xff) {
            CHECK(!"the older half is erased at the next start");
            break;
        }
}

/* After a failed commit, the entry is not there, and a later write that succeeds is kept. */
static void test_a_failed_commit_does_not_lose_later_writes(void)
{
    struct store s;
    unsigned before;

    reset_flash();
    CHECK(store_open(&s, &flash) == 0);
    CHECK(put(&s, 1, 0x11, 8) == 0);
    before = operations;
    /* One header, one data double word and the commit: the third operation fails. */
    fail_at = before + 3;
    CHECK(put(&s, 2, 0x22, 8) == -1);
    CHECK(missing(&s, 2));
    CHECK(holds(&s, 1, 0x11, 8));
    CHECK(put(&s, 3, 0x33, 8) == 0);
    CHECK(put(&s, 1, 0x44, 8) == 0);
    CHECK(holds(&s, 3, 0x33, 8));
    CHECK(reopen(&s) == 0);
    CHECK(missing(&s, 2));
    CHECK(holds(&s, 3, 0x33, 8));
    CHECK(holds(&s, 1, 0x44, 8));
}

/* A failed header of the copy leaves the store as it was, and it keeps working. */
static void test_a_failed_copy_leaves_the_store_as_it_was(void)
{
    struct store s;
    unsigned char fill = 0;
    unsigned header_at;

    reset_flash();
    CHECK(store_open(&s, &flash) == 0);
    CHECK(put(&s, 1, 0x11, 8) == 0);
    /* Fill the half to just short of a copy. */
    while (s.end + 16 + STORE_RECORD_MAX <= STORE_HALF_SIZE)
        CHECK(put(&s, 2, ++fill, STORE_RECORD_MAX) == 0);
    /* The copy erases (1), writes record 1 (3 operations), record 2 (16 + ... double
     * words, the last being record 2's commit) and then the header. */
    header_at = operations + 1 + 3 + (1 + STORE_RECORD_MAX / 8 + 1) + 1;
    fail_at = header_at;
    CHECK(put(&s, 2, 0x77, STORE_RECORD_MAX) == -1);
    CHECK(holds(&s, 1, 0x11, 8));
    CHECK(holds(&s, 2, fill, STORE_RECORD_MAX));
    fail_at = NO_FAULT;
    CHECK(put(&s, 2, 0x88, STORE_RECORD_MAX) == 0);
    CHECK(put(&s, 6, 0x66, 8) == 0);
    CHECK(reopen(&s) == 0);
    CHECK(holds(&s, 1, 0x11, 8));
    CHECK(holds(&s, 2, 0x88, STORE_RECORD_MAX));
    CHECK(holds(&s, 6, 0x66, 8));
}

/* The write that fails in the middle of a copy leaves the half it was copying from
 * intact, whichever step fails. */
static void test_a_failure_at_any_step_loses_no_acknowledged_write(void)
{
    for (unsigned step = 1; step < 120; step++) {
        struct store s;
        unsigned char fill = 0;

        reset_flash();
        CHECK(store_open(&s, &flash) == 0);
        CHECK(put(&s, 1, 0x11, 8) == 0);
        while (s.end + 16 + STORE_RECORD_MAX <= STORE_HALF_SIZE)
            CHECK(put(&s, 2, ++fill, STORE_RECORD_MAX) == 0);
        fail_at = operations + step;
        if (put(&s, 3, 0x33, 40) == 0) {
            CHECK(holds(&s, 3, 0x33, 40));
        } else {
            CHECK(missing(&s, 3));
        }
        fail_at = NO_FAULT;
        CHECK(holds(&s, 1, 0x11, 8));
        CHECK(holds(&s, 2, fill, STORE_RECORD_MAX));
        CHECK(put(&s, 4, 0x44, 8) == 0);
        CHECK(reopen(&s) == 0);
        CHECK(holds(&s, 1, 0x11, 8));
        CHECK(holds(&s, 2, fill, STORE_RECORD_MAX));
        CHECK(holds(&s, 4, 0x44, 8));
    }
}

/* Power lost at each step of a write, a rewrite and a copy: after the restart, a record
 * holds the value it held or the new one, never anything else, and the others are whole. */
static void test_a_power_cut_at_any_step_leaves_the_old_value_or_the_new(void)
{
    for (unsigned step = 1; step < 140; step++) {
        struct store s;
        unsigned char fill = 0;

        reset_flash();
        CHECK(store_open(&s, &flash) == 0);
        CHECK(put(&s, 1, 0x11, 8) == 0);
        while (s.end + 16 + STORE_RECORD_MAX <= STORE_HALF_SIZE)
            CHECK(put(&s, 2, ++fill, STORE_RECORD_MAX) == 0);
        power_cut = true;
        fail_at = operations + step;
        (void)put(&s, 2, 0x99, STORE_RECORD_MAX); /* triggers a copy, then the append */
        CHECK(reopen(&s) == 0);
        CHECK(holds(&s, 1, 0x11, 8));
        CHECK(holds(&s, 2, fill, STORE_RECORD_MAX) || holds(&s, 2, 0x99, STORE_RECORD_MAX));
        CHECK(put(&s, 3, 0x33, 8) == 0);
        CHECK(reopen(&s) == 0);
        CHECK(holds(&s, 1, 0x11, 8));
        CHECK(holds(&s, 3, 0x33, 8));
    }
}

int main(void)
{
    test_write_read_overwrite_delete();
    test_not_open();
    test_records_survive_a_restart();
    test_a_full_half_is_copied_live_records_only();
    test_a_store_of_nothing_of_ours_starts_fresh();
    test_a_flash_that_cannot_erase_fails_the_open();
    test_damage_ends_the_scan_and_the_half_is_copied();
    test_a_missing_commit_mark_is_damage();
    test_the_newer_half_wins_when_both_are_valid();
    test_a_failed_commit_does_not_lose_later_writes();
    test_a_failed_copy_leaves_the_store_as_it_was();
    test_a_failure_at_any_step_loses_no_acknowledged_write();
    test_a_power_cut_at_any_step_leaves_the_old_value_or_the_new();
    if (failures != 0)
        return 1;
    puts("store tests passed");
    return 0;
}
