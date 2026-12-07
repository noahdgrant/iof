/* The chip struct's signature check: ECDSA P-256 over SHA-256, with Mbed TLS's SHA-256
 * and its p256-m. */
#ifndef VERIFY_H
#define VERIFY_H

#include "iof/platform.h"

/* struct iof_chip's verify_p256: 0 only for a valid signature, r then s, by the key, an
 * uncompressed point of 65 bytes, over the parts in order. */
int sample_verify_p256(void *ctx, const uint8_t *key, const struct iof_part *parts,
                       size_t count, const uint8_t *signature);

#endif
