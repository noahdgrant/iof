#include <stdio.h>
#include <string.h>

#include "iof/linux_port.h"

static int failures;
#define CHECK(cond)                                                             \
    do {                                                                        \
        if (!(cond)) {                                                          \
            printf("%s:%d: check failed: %s\n", __FILE__, __LINE__, #cond);     \
            failures++;                                                         \
        }                                                                       \
    } while (0)

static int read_str(const struct iof_platform *p, uint32_t id, char *out, size_t cap)
{
    size_t len = 0;
    int rc = p->store_read(p->ctx, id, out, cap - 1, &len);
    if (rc == 0)
        out[len] = '\0';
    return rc;
}

static int write_str(const struct iof_platform *p, uint32_t id, const char *s)
{
    return p->store_write(p->ctx, id, s, strlen(s));
}

static void test_valid_and_roundtrip(void)
{
    struct iof_linux *l = iof_linux_new(16, 8);
    const struct iof_platform *p = iof_linux_platform(l);
    char out[32];
    CHECK(iof_platform_valid(p));
    CHECK(p->store_record_max == 16);
    CHECK(read_str(p, 1, out, sizeof out) != 0);
    CHECK(write_str(p, 1, "old") == 0);
    CHECK(read_str(p, 1, out, sizeof out) == 0 && strcmp(out, "old") == 0);
    CHECK(write_str(p, 1, "new") == 0);
    CHECK(read_str(p, 1, out, sizeof out) == 0 && strcmp(out, "new") == 0);
    CHECK(p->store_delete(p->ctx, 1) == 0);
    CHECK(read_str(p, 1, out, sizeof out) != 0);
    iof_linux_free(l);
}

static void test_limits(void)
{
    struct iof_linux *l = iof_linux_new(4, 8);
    const struct iof_platform *p = iof_linux_platform(l);
    char out[32];
    CHECK(iof_linux_new(0, 8) == NULL);
    CHECK(iof_linux_new(8, 0) == NULL);
    CHECK(write_str(p, 1, "12345") != 0); /* larger than store_record_max */
    CHECK(write_str(p, 1, "1234") == 0);
    size_t len;
    CHECK(p->store_read(p->ctx, 1, out, 3, &len) != 0); /* buffer too small */
    iof_linux_free(l);
}

static void test_power_cut_write_lost(void)
{
    struct iof_linux *l = iof_linux_new(16, 8);
    const struct iof_platform *p = iof_linux_platform(l);
    char out[32];
    CHECK(write_str(p, 1, "old") == 0);
    iof_linux_cut_power_at_write(l, 2, false);
    CHECK(write_str(p, 2, "a") == 0);      /* write 1 of 2 */
    CHECK(write_str(p, 1, "new") != 0);    /* write 2: the cut */
    CHECK(iof_linux_power_is_cut(l));
    CHECK(read_str(p, 1, out, sizeof out) != 0); /* dead until power on */
    CHECK(write_str(p, 3, "x") != 0);
    iof_linux_power_on(l);
    CHECK(!iof_linux_power_is_cut(l));
    CHECK(read_str(p, 1, out, sizeof out) == 0 && strcmp(out, "old") == 0);
    CHECK(read_str(p, 2, out, sizeof out) == 0 && strcmp(out, "a") == 0);
    CHECK(read_str(p, 3, out, sizeof out) != 0);
    iof_linux_free(l);
}

static void test_power_cut_write_lands(void)
{
    struct iof_linux *l = iof_linux_new(16, 8);
    const struct iof_platform *p = iof_linux_platform(l);
    char out[32];
    CHECK(write_str(p, 1, "old") == 0);
    iof_linux_cut_power_at_write(l, 1, true);
    CHECK(write_str(p, 1, "new") != 0);
    iof_linux_power_on(l);
    CHECK(read_str(p, 1, out, sizeof out) == 0 && strcmp(out, "new") == 0);
    iof_linux_free(l);
}

static void test_power_cut_at_delete(void)
{
    struct iof_linux *l = iof_linux_new(16, 8);
    const struct iof_platform *p = iof_linux_platform(l);
    char out[32];
    CHECK(write_str(p, 1, "keep") == 0);
    iof_linux_cut_power_at_write(l, 1, false);
    CHECK(p->store_delete(p->ctx, 1) != 0);
    iof_linux_power_on(l);
    CHECK(read_str(p, 1, out, sizeof out) == 0 && strcmp(out, "keep") == 0);
    iof_linux_cut_power_at_write(l, 1, true);
    CHECK(p->store_delete(p->ctx, 1) != 0);
    iof_linux_power_on(l);
    CHECK(read_str(p, 1, out, sizeof out) != 0);
    iof_linux_free(l);
}

static void test_power_on_clears_retained_and_crash(void)
{
    struct iof_linux *l = iof_linux_new(16, 4);
    const struct iof_platform *p = iof_linux_platform(l);
    memcpy(p->retained, "abcd", 4);
    iof_linux_set_uptime_s(l, 90);
    iof_linux_crash(l);
    iof_linux_power_on(l);
    CHECK(((const uint8_t *)p->retained)[0] == 0 && ((const uint8_t *)p->retained)[3] == 0);
    CHECK(!p->reset_was_crash(p->ctx));
    CHECK(p->uptime_s(p->ctx) == 0);
    iof_linux_free(l);
}

static void test_crash_keeps_state_until_handled(void)
{
    struct iof_linux *l = iof_linux_new(16, 4);
    const struct iof_platform *p = iof_linux_platform(l);
    char out[32];
    CHECK(!p->reset_was_crash(p->ctx));
    CHECK(write_str(p, 1, "kept") == 0);
    memcpy(p->retained, "abcd", 4);
    iof_linux_set_uptime_s(l, 90);
    CHECK(p->uptime_s(p->ctx) == 90);
    iof_linux_crash(l);
    CHECK(p->reset_was_crash(p->ctx));
    CHECK(p->reset_was_crash(p->ctx)); /* stays until handled */
    CHECK(memcmp(p->retained, "abcd", 4) == 0);
    CHECK(read_str(p, 1, out, sizeof out) == 0 && strcmp(out, "kept") == 0);
    CHECK(p->uptime_s(p->ctx) == 0);
    p->reset_handled(p->ctx);
    CHECK(!p->reset_was_crash(p->ctx));
    iof_linux_free(l);
}

static void test_crash_during_cut_schedule_is_cleared(void)
{
    struct iof_linux *l = iof_linux_new(16, 4);
    const struct iof_platform *p = iof_linux_platform(l);
    iof_linux_cut_power_at_write(l, 1, false);
    iof_linux_crash(l);
    CHECK(write_str(p, 1, "x") == 0); /* the schedule belonged to the old boot */
    iof_linux_free(l);
}

static void test_signature_and_lock(void)
{
    struct iof_linux *l = iof_linux_new(16, 4);
    const struct iof_platform *p = iof_linux_platform(l);
    uint8_t key[64] = {0}, sig[64] = {0};
    struct iof_part part = { (const uint8_t *)"x", 1 };
    CHECK(p->verify_p256(p->ctx, key, &part, 1, sig) == 0);
    iof_linux_set_signature_valid(l, false);
    CHECK(p->verify_p256(p->ctx, key, &part, 1, sig) != 0);

    CHECK(iof_linux_lock_depth(l) == 0);
    p->lock(p->ctx);
    CHECK(iof_linux_lock_depth(l) == 1);
    p->unlock(p->ctx);
    CHECK(iof_linux_lock_depth(l) == 0);
    p->unlock(p->ctx);
    CHECK(iof_linux_lock_depth(l) == 0);
    iof_linux_free(l);
}

int main(void)
{
    test_valid_and_roundtrip();
    test_limits();
    test_power_cut_write_lost();
    test_power_cut_write_lands();
    test_power_cut_at_delete();
    test_power_on_clears_retained_and_crash();
    test_crash_keeps_state_until_handled();
    test_crash_during_cut_schedule_is_cleared();
    test_signature_and_lock();
    return failures != 0;
}
