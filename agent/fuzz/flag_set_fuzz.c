/* libFuzzer targets for the flag set check, the parser of bytes from the network
 * (design: agent v1, Testing). CMakeLists.txt builds this file twice:
 *
 *   fuzz_envelope  the input is a whole signed flag set.
 *   fuzz_payload   the input is the payload of a well-formed envelope, so every input
 *                  reaches the payload decoder.
 *
 * Every signature is valid, so the payload decoder runs on whatever envelope parses. */
#include <stdint.h>
#include <stdlib.h>

#include "flag_set_support.h"

/* Device "d" holding key 1 and set 1, with room for a message of any size. An
 * accepted set's payload must lie inside the message it came from. */
static void check(const uint8_t *message, size_t len)
{
    static const uint8_t point[65] = {0x04};
    static const struct iof_key key = {1, point};
    const struct iof_set_rules rules = {"d", &key, 1, true, 1, SIZE_MAX};
    struct fake_verify verify;
    struct iof_set set;
    fake_verify_init(&verify, true);
    if (iof_set_check(&verify.platform, &rules, message, len, &set) == IOF_SET_ACCEPTED &&
        (set.payload < message || set.payload + set.payload_len > message + len))
        abort();
}

int LLVMFuzzerTestOneInput(const uint8_t *data, size_t size);

#if defined(FUZZ_ENVELOPE)
int LLVMFuzzerTestOneInput(const uint8_t *data, size_t size)
{
    check(data, size);
    return 0;
}
#elif defined(FUZZ_PAYLOAD)
/* The envelope around a payload: the tag, the list, the protected header, the empty
 * unprotected map, the payload's head, and the signature with its head. */
#define ENVELOPE_BYTES (2 + 1 + sizeof esp256_kid_1 + 1 + 9 + 2 + 64)

int LLVMFuzzerTestOneInput(const uint8_t *data, size_t size)
{
    uint8_t *message = malloc(size + ENVELOPE_BYTES);
    if (message == NULL)
        return 0;
    check(message, cose_wrap(message, esp256_kid_1, sizeof esp256_kid_1, data, size));
    free(message);
    return 0;
}
#else
#error "Define FUZZ_ENVELOPE or FUZZ_PAYLOAD"
#endif
