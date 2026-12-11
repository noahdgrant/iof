/* Helpers for the flag set tests: wrapping a payload in a COSE_Sign1 envelope, and a
 * platform whose signature check the test sets. */
#ifndef IOF_TEST_FLAG_SET_SUPPORT_H
#define IOF_TEST_FLAG_SET_SUPPORT_H

#include <stdio.h>
#include <string.h>

#include "flag_set.h"

/* Writes a CBOR head of the given major type and argument, as short as it can be. */
static size_t cbor_head(uint8_t *out, uint8_t major, uint64_t arg)
{
    uint8_t m = (uint8_t)(major << 5);
    if (arg < 24) {
        out[0] = m | (uint8_t)arg;
        return 1;
    }
    size_t bytes = arg <= 0xff ? 1 : arg <= 0xffff ? 2 : arg <= 0xffffffffu ? 4 : 8;
    out[0] = m | (uint8_t)(bytes == 1 ? 24 : bytes == 2 ? 25 : bytes == 4 ? 26 : 27);
    for (size_t i = 0; i < bytes; i++)
        out[1 + i] = (uint8_t)(arg >> (8 * (bytes - 1 - i)));
    return 1 + bytes;
}

/* The protected header {1: -9, 4: h'01'}: ESP256 and key ID 1. */
static const uint8_t esp256_kid_1[] = {0xa2, 0x01, 0x28, 0x04, 0x41, 0x01};

/* Writes the COSE_Sign1 message 18([protected, {}, payload, signature]) with a
 * signature of 64 zero bytes. Returns its length. */
static size_t cose_wrap(uint8_t *out, const uint8_t *protected_header, size_t protected_len,
                        const uint8_t *payload, size_t payload_len)
{
    size_t n = 0;
    out[n++] = 0xd2;
    out[n++] = 0x84;
    n += cbor_head(out + n, 2, protected_len);
    memcpy(out + n, protected_header, protected_len);
    n += protected_len;
    out[n++] = 0xa0;
    n += cbor_head(out + n, 2, payload_len);
    memcpy(out + n, payload, payload_len);
    n += payload_len;
    n += cbor_head(out + n, 2, 64);
    memset(out + n, 0, 64);
    return n + 64;
}

/* A platform with only a signature check, which answers `valid` and counts calls. When
 * `signed_bytes` is set, it also joins the pieces it is asked to verify there, up to
 * `signed_cap` bytes, and sets `signed_len` to their total length. */
struct fake_verify {
    struct iof_platform platform;
    bool valid;
    unsigned calls;
    uint8_t *signed_bytes;
    size_t signed_cap, signed_len;
};

static int fake_verify_p256(void *ctx, const uint8_t *key, const struct iof_part *parts,
                            size_t count, const uint8_t *signature)
{
    struct fake_verify *f = ctx;
    (void)key;
    (void)signature;
    f->calls++;
    f->signed_len = 0;
    for (size_t i = 0; i < count; i++) {
        if (f->signed_bytes != NULL && f->signed_len + parts[i].len <= f->signed_cap)
            memcpy(f->signed_bytes + f->signed_len, parts[i].data, parts[i].len);
        f->signed_len += parts[i].len;
    }
    return f->valid ? 0 : -1;
}

static void fake_verify_init(struct fake_verify *f, bool valid)
{
    memset(f, 0, sizeof *f);
    f->platform.ctx = f;
    f->platform.verify_p256 = fake_verify_p256;
    f->valid = valid;
}

#endif
