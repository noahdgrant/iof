/* The host test links this for the mbedTLS signature check, which the target test runs. */
#include "verify.h"

int iof_esp_idf_verify_p256(void *ctx, const uint8_t *key, const struct iof_part *parts,
                            size_t count, const uint8_t *signature)
{
    (void)ctx, (void)key, (void)parts, (void)count, (void)signature;
    return 0x5a;
}
