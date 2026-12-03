/* A public key the firmware holds, that a flag set's signature is checked against. */
#ifndef IOF_KEY_H
#define IOF_KEY_H

#include <stdint.h>

/* Its key ID and its P-256 point, 65 bytes uncompressed. */
struct iof_key {
    uint64_t id;
    const uint8_t *point;
};

#endif
