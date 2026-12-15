/* The signature check in software (src/p256m_verify.c; IOF-36), built for this computer: the
 * cases and the openssl signature of the POSIX port's check, and an example of RFC 6979. */
#include <stdio.h>
#include <string.h>

#include "check.h"
#include "p256m_verify.h"

/* A key that is no point on the curve, and a zero signature, are refused. */
static void test_bad_signature_is_refused(void)
{
    const uint8_t key[65] = {0x04};
    const uint8_t sig[64] = {0};
    const struct iof_part part = {(const uint8_t *)"abc", 3};
    CHECK(p256m_verify(NULL, key, &part, 1, sig) != 0);
}

/* A signature made with the openssl tool over "iof signed vector" (ECDSA P-256 with
 * SHA-256, r || s) is accepted whole or in parts, and refused when the message, the
 * signature or the key is altered. A key without the
 * uncompressed point's first byte is refused too. */
static void test_good_signature_is_accepted(void)
{
    static const uint8_t key[65] = {
        0x04, 0xef, 0xea, 0xb8, 0xd8, 0x64, 0x28, 0x8e, 0x8b, 0xae, 0x15, 0x24,
        0x77, 0xbd, 0x02, 0xfc, 0xd3, 0x54, 0xdf, 0x5c, 0xaf, 0xa7, 0x41, 0x2d,
        0x0d, 0x3c, 0xfc, 0xaa, 0x0b, 0x9c, 0x46, 0xcd, 0xc2, 0xe3, 0xdd, 0xab,
        0x42, 0x6a, 0xb7, 0xc9, 0x9e, 0xb0, 0x4a, 0xd3, 0x19, 0x25, 0xdd, 0xf9,
        0x84, 0x8f, 0x0a, 0x4d, 0x61, 0x4d, 0xbd, 0xa1, 0x8c, 0x05, 0xc4, 0x71,
        0x70, 0x34, 0x6a, 0xc8, 0x78};
    static const uint8_t sig[64] = {
        0x76, 0x14, 0x1c, 0x3d, 0xec, 0x55, 0xdb, 0x10, 0xc6, 0xa9, 0x21, 0xad,
        0xa3, 0x9a, 0x89, 0xba, 0x76, 0x70, 0x1b, 0xf8, 0x3b, 0x6f, 0xd8, 0xe4,
        0xfc, 0x4d, 0x6d, 0x31, 0x90, 0xbd, 0x74, 0xa4, 0x42, 0x3a, 0xd7, 0xa4,
        0x65, 0x30, 0x06, 0x2f, 0xd3, 0x2d, 0x47, 0x21, 0x4f, 0x86, 0x83, 0xfe,
        0xc8, 0xbb, 0x3e, 0x0f, 0xd1, 0x50, 0x60, 0x97, 0x34, 0xfc, 0x3c, 0x19,
        0x1e, 0xcb, 0xd2, 0x3d};
    const struct iof_part whole = {(const uint8_t *)"iof signed vector", 17};
    const struct iof_part parts[] = {
        {(const uint8_t *)"iof ", 4}, {(const uint8_t *)"signed", 6}, {(const uint8_t *)" vector", 7}};
    const struct iof_part altered = {(const uint8_t *)"iof signed vectoR", 17};
    CHECK(p256m_verify(NULL, key, &whole, 1, sig) == 0);
    CHECK(p256m_verify(NULL, key, parts, 3, sig) == 0);
    CHECK(p256m_verify(NULL, key, &altered, 1, sig) != 0);
    uint8_t bad_sig[64], bad_key[65];
    memcpy(bad_sig, sig, sizeof sig);
    bad_sig[63] ^= 1;
    CHECK(p256m_verify(NULL, key, &whole, 1, bad_sig) != 0);
    memcpy(bad_key, key, sizeof key);
    bad_key[64] ^= 1;
    CHECK(p256m_verify(NULL, bad_key, &whole, 1, sig) != 0);
    memcpy(bad_key, key, sizeof key);
    bad_key[0] = 0x02;
    CHECK(p256m_verify(NULL, bad_key, &whole, 1, sig) != 0);
}

/* The ECDSA P-256 and SHA-256 example of RFC 6979, appendix A.2.5: its public key and its
 * signature of the message "sample". */
static const uint8_t rfc_key[65] = {
    0x04, 0x60, 0xfe, 0xd4, 0xba, 0x25, 0x5a, 0x9d, 0x31, 0xc9, 0x61, 0xeb, 0x74,
    0xc6, 0x35, 0x6d, 0x68, 0xc0, 0x49, 0xb8, 0x92, 0x3b, 0x61, 0xfa, 0x6c, 0xe6,
    0x69, 0x62, 0x2e, 0x60, 0xf2, 0x9f, 0xb6, 0x79, 0x03, 0xfe, 0x10, 0x08, 0xb8,
    0xbc, 0x99, 0xa4, 0x1a, 0xe9, 0xe9, 0x56, 0x28, 0xbc, 0x64, 0xf2, 0xf1, 0xb2,
    0x0c, 0x2d, 0x7e, 0x9f, 0x51, 0x77, 0xa3, 0xc2, 0x94, 0xd4, 0x46, 0x22, 0x99};

static const uint8_t rfc_signature[64] = {
    0xef, 0xd4, 0x8b, 0x2a, 0xac, 0xb6, 0xa8, 0xfd, 0x11, 0x40, 0xdd, 0x9c, 0xd4,
    0x5e, 0x81, 0xd6, 0x9d, 0x2c, 0x87, 0x7b, 0x56, 0xaa, 0xf9, 0x91, 0xc3, 0x4d,
    0x0e, 0xa8, 0x4e, 0xaf, 0x37, 0x16, 0xf7, 0xcb, 0x1c, 0x94, 0x2d, 0x65, 0x7c,
    0x41, 0xd4, 0x36, 0xc7, 0xa1, 0xb6, 0xe2, 0x9f, 0x65, 0xf3, 0xe9, 0x00, 0xdb,
    0xb9, 0xaf, 0xf4, 0x06, 0x4d, 0xc4, 0xab, 0x2f, 0x84, 0x3a, 0xcd, 0xa8};

/* It is accepted in the two parts the core would give it in, and refused over a part of the
 * message or over another one, or with a key that is not a point on the curve. */
static void test_rfc_6979_example(void)
{
    static const struct iof_part sample[] = {{(const uint8_t *)"sam", 3},
                                             {(const uint8_t *)"ple", 3}};
    static const struct iof_part other = {(const uint8_t *)"sampla", 6};
    uint8_t wrong[64], wrong_key[65];

    CHECK(p256m_verify(NULL, rfc_key, sample, 2, rfc_signature) == 0);
    CHECK(p256m_verify(NULL, rfc_key, sample, 1, rfc_signature) != 0);
    CHECK(p256m_verify(NULL, rfc_key, &other, 1, rfc_signature) != 0);
    memcpy(wrong, rfc_signature, sizeof wrong);
    wrong[63] ^= 1;
    CHECK(p256m_verify(NULL, rfc_key, sample, 2, wrong) != 0);
    memset(wrong, 0, sizeof wrong);
    CHECK(p256m_verify(NULL, rfc_key, sample, 2, wrong) != 0);
    memcpy(wrong_key, rfc_key, sizeof wrong_key);
    wrong_key[64] ^= 1;
    CHECK(p256m_verify(NULL, wrong_key, sample, 2, rfc_signature) != 0);
    memcpy(wrong_key, rfc_key, sizeof wrong_key);
    wrong_key[0] = 0x02;
    CHECK(p256m_verify(NULL, wrong_key, sample, 2, rfc_signature) != 0);
}

int main(void)
{
    test_bad_signature_is_refused();
    test_good_signature_is_accepted();
    test_rfc_6979_example();
    if (failures == 0)
        printf("p256m_verify_test: all passed\n");
    return failures == 0 ? 0 : 1;
}
