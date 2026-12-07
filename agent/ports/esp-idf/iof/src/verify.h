/* The signature check, apart from the rest of the layer because it needs mbedTLS. */
#ifndef IOF_ESP_IDF_VERIFY_H
#define IOF_ESP_IDF_VERIFY_H

#include <stddef.h>
#include <stdint.h>

#include "iof/platform.h"

/* The platform interface's verify_p256: a 65-byte uncompressed key and a 64-byte r || s
 * signature over the SHA-256 of the parts in order. Returns 0 only for a valid one. */
int iof_esp_idf_verify_p256(void *ctx, const uint8_t *key, const struct iof_part *parts,
                            size_t count, const uint8_t *signature);

#endif
