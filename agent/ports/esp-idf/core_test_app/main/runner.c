/* Runs one of the core's tests on the ESP32. The test prints each check that fails; the
 * last line here is TEST PASSED or TEST FAILED. Signatures are checked by the ESP-IDF
 * layer's mbedTLS call, in place of the host build's OpenSSL one. */
#include <stdio.h>
#include <string.h>

#include "iof/posix_port.h"
#include "verify.h"

struct test_file {
    const char *name;
    const unsigned char *data;
    size_t len;
};

/* test_files and run_test, from CMakeLists.txt. */
#include "generated.h"

/* The test's fopen: the shared vectors and the schema, by their path in the app. */
FILE *iof_test_fopen(const char *path, const char *mode)
{
    for (size_t i = 0; i < sizeof test_files / sizeof test_files[0]; i++)
        if (strcmp(path, test_files[i].name) == 0)
            return fmemopen((void *)test_files[i].data, test_files[i].len, mode);
    return NULL;
}

int iof_posix_verify_p256(void *ctx, const uint8_t *key, const struct iof_part *parts,
                          size_t count, const uint8_t *signature)
{
    return iof_esp_idf_verify_p256(ctx, key, parts, count, signature);
}

void app_main(void)
{
    printf(run_test() == 0 ? "TEST PASSED\n" : "TEST FAILED\n");
}
