/* The chip struct's verify_p256 (iof/chip.h), in software: SHA-256 and p256-m from Mbed
 * TLS (../mbedtls.cmake). Returns 0 when `signature` (r then s) is the key's over the
 * parts in order, and -1 otherwise. `key` is the 65 bytes of an uncompressed point. */
#ifndef SAMPLE_VERIFY_H
#define SAMPLE_VERIFY_H

#include <stddef.h>
#include <stdint.h>

#include "iof/platform.h"

int sample_verify_p256(void *ctx, const uint8_t *key, const struct iof_part *parts,
                       size_t count, const uint8_t *signature);

#endif
