#include "verify_p256.h"

#include "mbedtls/sha256.h"
#include "p256-m.h"

int verify_p256(void *ctx, const uint8_t *key, const struct iof_part *parts, size_t count,
                const uint8_t *signature)
{
    mbedtls_sha256_context sha;
    uint8_t hash[32];
    int rc;

    (void)ctx;
    /* p256-m takes the point without its leading byte, and checks it is on the curve. */
    if (key[0] != 0x04)
        return -1;
    mbedtls_sha256_init(&sha);
    rc = mbedtls_sha256_starts(&sha, 0);
    for (size_t i = 0; rc == 0 && i < count; i++)
        rc = mbedtls_sha256_update(&sha, parts[i].data, parts[i].len);
    if (rc == 0)
        rc = mbedtls_sha256_finish(&sha, hash);
    mbedtls_sha256_free(&sha);
    if (rc != 0)
        return -1;
    return p256_ecdsa_verify(signature, key + 1, hash, sizeof hash) == P256_SUCCESS ? 0 : -1;
}
