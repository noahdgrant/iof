#include "verify.h"

#include "mbedtls/sha256.h"
#include "p256-m.h"
#include "psa/crypto.h"

/* p256-m asks PSA for random numbers to sign and to make keys, which this firmware never
 * does, and it has no PSA. */
psa_status_t psa_generate_random(uint8_t *output, size_t output_size)
{
    (void)output;
    (void)output_size;
    return PSA_ERROR_NOT_SUPPORTED;
}

int sample_verify_p256(void *ctx, const uint8_t *key, const struct iof_part *parts,
                       size_t count, const uint8_t *signature)
{
    mbedtls_sha256_context sha;
    uint8_t digest[32];
    int rc;

    (void)ctx;
    if (key[0] != 0x04)
        return -1;
    mbedtls_sha256_init(&sha);
    rc = mbedtls_sha256_starts(&sha, 0);
    for (size_t i = 0; rc == 0 && i < count; i++)
        rc = mbedtls_sha256_update(&sha, parts[i].data, parts[i].len);
    if (rc == 0)
        rc = mbedtls_sha256_finish(&sha, digest);
    mbedtls_sha256_free(&sha);
    if (rc != 0)
        return -1;
    return p256_ecdsa_verify(signature, key + 1, digest, sizeof digest) == P256_SUCCESS ? 0 : -1;
}
