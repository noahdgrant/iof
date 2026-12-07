/* The sample's signature check (IOF-36), with the signature of the POSIX port's test. */
#include <string.h>

#include "check.h"
#include "verify.h"

/* A key that is no point on the curve, and a zero signature, are refused. */
static void test_bad_signature_is_refused(void)
{
    const uint8_t key[65] = {0x04};
    const uint8_t sig[64] = {0};
    const struct iof_part part = {(const uint8_t *)"abc", 3};
    CHECK(sample_verify_p256(NULL, key, &part, 1, sig) != 0);
}

/* A signature made with the openssl tool over "iof signed vector" (ECDSA P-256 with
 * SHA-256, r || s), and its public key. */
static const uint8_t good_key[65] = {
    0x04, 0xef, 0xea, 0xb8, 0xd8, 0x64, 0x28, 0x8e, 0x8b, 0xae, 0x15, 0x24,
    0x77, 0xbd, 0x02, 0xfc, 0xd3, 0x54, 0xdf, 0x5c, 0xaf, 0xa7, 0x41, 0x2d,
    0x0d, 0x3c, 0xfc, 0xaa, 0x0b, 0x9c, 0x46, 0xcd, 0xc2, 0xe3, 0xdd, 0xab,
    0x42, 0x6a, 0xb7, 0xc9, 0x9e, 0xb0, 0x4a, 0xd3, 0x19, 0x25, 0xdd, 0xf9,
    0x84, 0x8f, 0x0a, 0x4d, 0x61, 0x4d, 0xbd, 0xa1, 0x8c, 0x05, 0xc4, 0x71,
    0x70, 0x34, 0x6a, 0xc8, 0x78};
static const uint8_t good_sig[64] = {
    0x76, 0x14, 0x1c, 0x3d, 0xec, 0x55, 0xdb, 0x10, 0xc6, 0xa9, 0x21, 0xad,
    0xa3, 0x9a, 0x89, 0xba, 0x76, 0x70, 0x1b, 0xf8, 0x3b, 0x6f, 0xd8, 0xe4,
    0xfc, 0x4d, 0x6d, 0x31, 0x90, 0xbd, 0x74, 0xa4, 0x42, 0x3a, 0xd7, 0xa4,
    0x65, 0x30, 0x06, 0x2f, 0xd3, 0x2d, 0x47, 0x21, 0x4f, 0x86, 0x83, 0xfe,
    0xc8, 0xbb, 0x3e, 0x0f, 0xd1, 0x50, 0x60, 0x97, 0x34, 0xfc, 0x3c, 0x19,
    0x1e, 0xcb, 0xd2, 0x3d};

/* The signature is accepted whole or in parts, and refused when the message, the
 * signature or the key is altered. */
static void test_good_signature_is_accepted(void)
{
    const struct iof_part whole = {(const uint8_t *)"iof signed vector", 17};
    const struct iof_part parts[] = {
        {(const uint8_t *)"iof ", 4}, {(const uint8_t *)"signed", 6}, {(const uint8_t *)" vector", 7}};
    const struct iof_part altered = {(const uint8_t *)"iof signed vectoR", 17};
    CHECK(sample_verify_p256(NULL, good_key, &whole, 1, good_sig) == 0);
    CHECK(sample_verify_p256(NULL, good_key, parts, 3, good_sig) == 0);
    CHECK(sample_verify_p256(NULL, good_key, &altered, 1, good_sig) != 0);
    uint8_t bad_sig[64], bad_key[65];
    memcpy(bad_sig, good_sig, sizeof good_sig);
    bad_sig[63] ^= 1;
    CHECK(sample_verify_p256(NULL, good_key, &whole, 1, bad_sig) != 0);
    memcpy(bad_key, good_key, sizeof good_key);
    bad_key[64] ^= 1;
    CHECK(sample_verify_p256(NULL, bad_key, &whole, 1, good_sig) != 0);
}

/* A key in any form but the uncompressed one is refused, though its coordinates and the
 * signature are right. */
static void test_a_key_not_uncompressed_is_refused(void)
{
    const struct iof_part whole = {(const uint8_t *)"iof signed vector", 17};
    uint8_t key[65];

    memcpy(key, good_key, sizeof key);
    key[0] = 0x02;
    CHECK(sample_verify_p256(NULL, key, &whole, 1, good_sig) != 0);
}

int main(void)
{
    test_bad_signature_is_refused();
    test_good_signature_is_accepted();
    test_a_key_not_uncompressed_is_refused();
    printf(failures == 0 ? "sample_verify_test: ok\n" : "sample_verify_test: failed\n");
    return failures != 0;
}
