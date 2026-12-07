/* The chip's signature check, which agent/ports/freertos/examples/stm32l476 leaves to the
 * firmware developer: SHA-256 and ECDSA P-256 in software, from Mbed TLS and its p256-m. */
#ifndef VERIFY_P256_H
#define VERIFY_P256_H

#include <stddef.h>
#include <stdint.h>

#include "iof/platform.h"

/* The verify_p256 of struct iof_chip: `key` is a 65-byte uncompressed point and
 * `signature` 64 bytes, r then s. Returns 0 only for a valid signature over the parts in
 * order. */
int verify_p256(void *ctx, const uint8_t *key, const struct iof_part *parts, size_t count,
                const uint8_t *signature);

#endif
