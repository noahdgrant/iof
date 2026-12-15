#include <stdio.h>
#include <string.h>

#include "iof/test_platform.h"

#include "check.h"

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
    struct iof_test_platform *l = iof_test_platform_new(16, 8);
    const struct iof_platform *p = iof_test_platform_interface(l);
    char out[32];
    CHECK(iof_platform_valid(p));
    CHECK(p->store_record_max == 16);
    CHECK(read_str(p, 1, out, sizeof out) == IOF_ERR_NOT_FOUND);
    CHECK(write_str(p, 1, "old") == 0);
    CHECK(read_str(p, 1, out, sizeof out) == 0 && strcmp(out, "old") == 0);
    CHECK(write_str(p, 1, "new") == 0);
    CHECK(read_str(p, 1, out, sizeof out) == 0 && strcmp(out, "new") == 0);
    CHECK(p->store_delete(p->ctx, 1) == 0);
    CHECK(read_str(p, 1, out, sizeof out) == IOF_ERR_NOT_FOUND);
    iof_test_platform_free(l);
}

static void test_limits(void)
{
    struct iof_test_platform *l = iof_test_platform_new(4, 8);
    const struct iof_platform *p = iof_test_platform_interface(l);
    char out[32];
    CHECK(iof_test_platform_new(0, 8) == NULL);
    CHECK(iof_test_platform_new(8, 0) == NULL);
    CHECK(write_str(p, 1, "12345") != 0); /* larger than store_record_max */
    CHECK(write_str(p, 1, "1234") == 0);
    size_t len;
    int rc = p->store_read(p->ctx, 1, out, 3, &len); /* buffer too small */
    CHECK(rc != 0 && rc != IOF_ERR_NOT_FOUND);
    iof_test_platform_free(l);
}

static void test_power_cut_write_lost(void)
{
    struct iof_test_platform *l = iof_test_platform_new(16, 8);
    const struct iof_platform *p = iof_test_platform_interface(l);
    char out[32];
    CHECK(write_str(p, 1, "old") == 0);
    iof_test_platform_cut_power_at_write(l, 2, false);
    CHECK(write_str(p, 2, "a") == 0);      /* write 1 of 2 */
    CHECK(write_str(p, 1, "new") != 0);    /* write 2: the cut */
    CHECK(iof_test_platform_power_is_cut(l));
    int dead = read_str(p, 1, out, sizeof out); /* dead until power on */
    CHECK(dead != 0 && dead != IOF_ERR_NOT_FOUND);
    CHECK(write_str(p, 3, "x") != 0);
    iof_test_platform_power_on(l);
    CHECK(!iof_test_platform_power_is_cut(l));
    CHECK(read_str(p, 1, out, sizeof out) == 0 && strcmp(out, "old") == 0);
    CHECK(read_str(p, 2, out, sizeof out) == 0 && strcmp(out, "a") == 0);
    CHECK(read_str(p, 3, out, sizeof out) != 0);
    iof_test_platform_free(l);
}

static void test_power_cut_write_lands(void)
{
    struct iof_test_platform *l = iof_test_platform_new(16, 8);
    const struct iof_platform *p = iof_test_platform_interface(l);
    char out[32];
    CHECK(write_str(p, 1, "old") == 0);
    iof_test_platform_cut_power_at_write(l, 1, true);
    CHECK(write_str(p, 1, "new") != 0);
    iof_test_platform_power_on(l);
    CHECK(read_str(p, 1, out, sizeof out) == 0 && strcmp(out, "new") == 0);
    iof_test_platform_free(l);
}

static void test_power_cut_at_delete(void)
{
    struct iof_test_platform *l = iof_test_platform_new(16, 8);
    const struct iof_platform *p = iof_test_platform_interface(l);
    char out[32];
    CHECK(write_str(p, 1, "keep") == 0);
    iof_test_platform_cut_power_at_write(l, 1, false);
    CHECK(p->store_delete(p->ctx, 1) != 0);
    iof_test_platform_power_on(l);
    CHECK(read_str(p, 1, out, sizeof out) == 0 && strcmp(out, "keep") == 0);
    iof_test_platform_cut_power_at_write(l, 1, true);
    CHECK(p->store_delete(p->ctx, 1) != 0);
    iof_test_platform_power_on(l);
    CHECK(read_str(p, 1, out, sizeof out) != 0);
    iof_test_platform_free(l);
}

static void test_power_on_clears_retained_and_crash(void)
{
    struct iof_test_platform *l = iof_test_platform_new(16, 4);
    const struct iof_platform *p = iof_test_platform_interface(l);
    memcpy(p->retained, "abcd", 4);
    iof_test_platform_set_uptime_s(l, 90);
    iof_test_platform_crash(l);
    iof_test_platform_power_on(l);
    CHECK(((const uint8_t *)p->retained)[0] == 0 && ((const uint8_t *)p->retained)[3] == 0);
    CHECK(!p->reset_was_crash(p->ctx));
    CHECK(p->uptime_s(p->ctx) == 0);
    iof_test_platform_free(l);
}

static void test_crash_keeps_state_until_handled(void)
{
    struct iof_test_platform *l = iof_test_platform_new(16, 4);
    const struct iof_platform *p = iof_test_platform_interface(l);
    char out[32];
    CHECK(!p->reset_was_crash(p->ctx));
    CHECK(write_str(p, 1, "kept") == 0);
    memcpy(p->retained, "abcd", 4);
    iof_test_platform_set_uptime_s(l, 90);
    CHECK(p->uptime_s(p->ctx) == 90);
    iof_test_platform_crash(l);
    CHECK(p->reset_was_crash(p->ctx));
    CHECK(p->reset_was_crash(p->ctx)); /* stays until handled */
    CHECK(memcmp(p->retained, "abcd", 4) == 0);
    CHECK(read_str(p, 1, out, sizeof out) == 0 && strcmp(out, "kept") == 0);
    CHECK(p->uptime_s(p->ctx) == 0);
    p->reset_handled(p->ctx);
    CHECK(!p->reset_was_crash(p->ctx));
    iof_test_platform_free(l);
}

static void test_crash_during_cut_schedule_is_cleared(void)
{
    struct iof_test_platform *l = iof_test_platform_new(16, 4);
    const struct iof_platform *p = iof_test_platform_interface(l);
    iof_test_platform_cut_power_at_write(l, 1, false);
    iof_test_platform_crash(l);
    CHECK(write_str(p, 1, "x") == 0); /* the schedule belonged to the old boot */
    iof_test_platform_free(l);
}

/* A flag set from protocol/vectors/signed-flag-set/refuse-version.hex, validly signed
 * with protocol/vectors/keys key 1, as the pieces of its COSE Sig_structure. */
static const uint8_t key_1[65] = {
    0x04, 0xe7, 0x0b, 0x71, 0xe4, 0x6e, 0xdd, 0x08, 0x00, 0x67, 0x8c, 0xc8, 0x40, 0xfb, 0xbc, 0x00,
    0xc8, 0xb6, 0x6a, 0x25, 0xc5, 0x75, 0x82, 0xb8, 0xb1, 0x89, 0x12, 0x53, 0x89, 0x2f, 0x9e, 0x67,
    0xfb, 0x59, 0x9c, 0x3e, 0xce, 0x49, 0xe5, 0x50, 0x0d, 0xcb, 0x55, 0xbd, 0x40, 0xa8, 0xad, 0x62,
    0x69, 0xa4, 0x13, 0x6e, 0xd9, 0xb9, 0x5f, 0x38, 0x1e, 0x81, 0xb3, 0x4a, 0xc7, 0x96, 0x98, 0x15,
    0xcd};
static const uint8_t signed_head[] = "\x84\x6aSignature1\x46\xa2\x01\x28\x04\x41\x01"
                                     "\x4ciof-flag-set\x58\x1a";
static const uint8_t signed_payload[] = {
    0xa5, 0x00, 0x82, 0x02, 0x00, 0x01, 0x65, 0x64, 0x65, 0x76, 0x2d, 0x31, 0x02,
    0x1b, 0x00, 0x00, 0x01, 0x9a, 0xd7, 0x35, 0x84, 0x00, 0x03, 0x80, 0x04, 0x80};
static const uint8_t signature[64] = {
    0x99, 0x42, 0xc0, 0x0a, 0x5f, 0xd1, 0xe6, 0x47, 0x25, 0xfd, 0x4c, 0xf5, 0x57, 0xd8, 0xd2, 0x5e,
    0x2a, 0x41, 0x16, 0xf6, 0x54, 0xe2, 0xb1, 0x27, 0xe9, 0x69, 0x80, 0xb4, 0x5f, 0xf7, 0xda, 0xcf,
    0xdb, 0x6f, 0xeb, 0x9f, 0x10, 0x77, 0xaa, 0xb5, 0xc8, 0x4d, 0xa0, 0x1c, 0x33, 0xd7, 0xd0, 0xb9,
    0x17, 0x6f, 0x77, 0xe8, 0x38, 0xbb, 0xd5, 0x00, 0xad, 0x44, 0x65, 0xca, 0x1e, 0xdf, 0xe3, 0x62};

static void test_signature_and_lock(void)
{
    struct iof_test_platform *l = iof_test_platform_new(16, 4);
    const struct iof_platform *p = iof_test_platform_interface(l);
    /* The head is split where the protected header starts, so the parts are hashed in order. */
    struct iof_part parts[] = {
        {signed_head, 12}, {signed_head + 12, sizeof signed_head - 1 - 12},
        {signed_payload, sizeof signed_payload}};
    uint8_t altered[sizeof signed_payload], zero_key[65] = {0x04};
    memcpy(altered, signed_payload, sizeof altered);
    altered[3] = 0x01;
    struct iof_part altered_parts[] = {parts[0], parts[1], {altered, sizeof altered}};
    uint8_t bad_signature[64] = {0};

    CHECK(p->verify_p256(p->ctx, key_1, parts, 3, signature) == 0);
    CHECK(p->verify_p256(p->ctx, key_1, altered_parts, 3, signature) != 0);
    CHECK(p->verify_p256(p->ctx, key_1, parts, 2, signature) != 0);
    CHECK(p->verify_p256(p->ctx, zero_key, parts, 3, signature) != 0);
    CHECK(p->verify_p256(p->ctx, key_1, parts, 3, bad_signature) != 0);
    iof_test_platform_set_signature_valid(l, false);
    CHECK(p->verify_p256(p->ctx, key_1, parts, 3, signature) != 0);

    CHECK(iof_test_platform_lock_depth(l) == 0);
    p->lock(p->ctx);
    CHECK(iof_test_platform_lock_depth(l) == 1);
    p->unlock(p->ctx);
    CHECK(iof_test_platform_lock_depth(l) == 0);
    p->unlock(p->ctx);
    CHECK(iof_test_platform_lock_depth(l) == 0);
    CHECK(!p->in_interrupt(p->ctx));
    iof_test_platform_free(l);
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
