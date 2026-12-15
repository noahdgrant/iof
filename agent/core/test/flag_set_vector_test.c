/* Runs one shared test vector from protocol/vectors through the flag set check.
 *
 *   flag_set_vector_test <signed-flag-set vector> <keys directory>
 *     Delivers the vector to the device its header describes, with the test platform's
 *     signature check, and expects the outcome its header names.
 *   flag_set_vector_test <flag-set vector>
 *     Wraps the payload in a COSE_Sign1 envelope that the platform accepts and
 *     expects ok-* to be accepted and bad-* refused as malformed. */
#include <stdlib.h>

#include "check.h"
#include "flag_set_support.h"
#include "iof/test_platform.h"

/* A file of hex bytes, as in protocol/vectors. A line starting with `#` is a comment;
 * `# name: value` lines are kept as the header. */
struct hex_file {
    uint8_t data[4096];
    size_t len;
    char header[8][128];
    size_t header_count;
};

/* Returns 0, or -1 when the file can't be read or holds something other than hex. */
static int hex_read(const char *path, struct hex_file *out)
{
    FILE *f = fopen(path, "r");
    char line[512];
    if (f == NULL)
        return -1;
    memset(out, 0, sizeof *out);
    while (fgets(line, sizeof line, f) != NULL) {
        if (line[0] == '#') {
            if (strstr(line, ": ") != NULL && out->header_count < 8) {
                char *h = out->header[out->header_count++];
                snprintf(h, sizeof out->header[0], "%s", line + 2);
                h[strcspn(h, "\n")] = '\0';
            }
            continue;
        }
        for (char *p = line; *p != '\0';) {
            unsigned byte;
            int used;
            if (sscanf(p, " %2x%n", &byte, &used) != 1)
                break;
            if (out->len == sizeof out->data) {
                fclose(f);
                return -1;
            }
            out->data[out->len++] = (uint8_t)byte;
            p += used;
        }
    }
    fclose(f);
    return 0;
}

/* The value of `# name: value` in the header, or NULL. */
static const char *hex_header(const struct hex_file *file, const char *name)
{
    size_t n = strlen(name);
    for (size_t i = 0; i < file->header_count; i++)
        if (strncmp(file->header[i], name, n) == 0 && strncmp(file->header[i] + n, ": ", 2) == 0)
            return file->header[i] + n + 2;
    return NULL;
}

static int signed_vector(const struct hex_file *vector, const char *keys_dir)
{
    const char *device = hex_header(vector, "device"), *keys = hex_header(vector, "keys");
    const char *held = hex_header(vector, "held"), *storage = hex_header(vector, "storage");
    const char *expect = hex_header(vector, "expect");
    if (!device || !keys || !held || !storage || !expect) {
        printf("vector header lacks device, keys, held, storage or expect\n");
        return 1;
    }

    static struct hex_file key_files[4];
    struct iof_key held_keys[4];
    size_t key_count = 0;
    for (const char *p = keys; *p != '\0' && key_count < 4;) {
        char *end, path[512];
        unsigned long id = strtoul(p, &end, 10);
        if (end == p)
            break;
        snprintf(path, sizeof path, "%s/key-%lu-public.hex", keys_dir, id);
        CHECK(hex_read(path, &key_files[key_count]) == 0 && key_files[key_count].len == 65);
        held_keys[key_count].id = id;
        held_keys[key_count].point = key_files[key_count].data;
        key_count++;
        p = end;
    }

    struct iof_set_rules rules = {device, held_keys, key_count, true,
                                  strtoull(held, NULL, 10), strtoul(storage, NULL, 10)};
    struct iof_test_platform *port = iof_test_platform_new(256, 64);
    struct iof_set set;
    enum iof_set_outcome got =
        iof_set_check(iof_test_platform_interface(port), &rules, vector->data, vector->len, &set);
    iof_test_platform_free(port);

    int want = strcmp(expect, "accept") == 0 ? IOF_SET_ACCEPTED
               : strncmp(expect, "refuse ", 7) == 0 ? atoi(expect + 7) : -1;
    if ((int)got != want)
        printf("expected %s, got outcome %d\n", expect, (int)got);
    CHECK((int)got == want);
    return failures != 0;
}

static int payload_vector(const struct hex_file *vector, const char *name)
{
    static uint8_t message[sizeof vector->data + 128];
    size_t len = cose_wrap(message, esp256_kid_1, sizeof esp256_kid_1, vector->data, vector->len);
    uint8_t point[65] = {0x04};
    struct iof_key key = {1, point};
    struct iof_set_rules rules = {"d", &key, 1, false, 0, sizeof message};
    struct fake_verify verify;
    struct iof_set set;
    fake_verify_init(&verify, true);

    enum iof_set_outcome got = iof_set_check(&verify.platform, &rules, message, len, &set);
    enum iof_set_outcome want =
        strncmp(name, "ok-", 3) == 0 ? IOF_SET_ACCEPTED : IOF_SET_REFUSED_MALFORMED;
    if (got != want)
        printf("expected outcome %d, got %d\n", (int)want, (int)got);
    CHECK(got == want);
    return failures != 0;
}

int main(int argc, char **argv)
{
    static struct hex_file vector;
    if (argc < 2 || hex_read(argv[1], &vector) != 0) {
        printf("usage: flag_set_vector_test <vector> [<keys directory>]\n");
        return 2;
    }
    if (hex_header(&vector, "expect") != NULL)
        return argc == 3 ? signed_vector(&vector, argv[2]) : 2;
    const char *name = strrchr(argv[1], '/');
    return payload_vector(&vector, name != NULL ? name + 1 : argv[1]);
}
