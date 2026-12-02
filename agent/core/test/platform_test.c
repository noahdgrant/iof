#include <stdio.h>
#include <string.h>

#include "iof/platform.h"

static int failures;
#define CHECK(cond)                                                             \
    do {                                                                        \
        if (!(cond)) {                                                          \
            printf("%s:%d: check failed: %s\n", __FILE__, __LINE__, #cond);     \
            failures++;                                                         \
        }                                                                       \
    } while (0)

static int s_read(void *c, uint32_t i, void *b, size_t cap, size_t *l)
{ (void)c; (void)i; (void)b; (void)cap; (void)l; return 0; }
static int s_write(void *c, uint32_t i, const void *d, size_t l)
{ (void)c; (void)i; (void)d; (void)l; return 0; }
static int s_delete(void *c, uint32_t i) { (void)c; (void)i; return 0; }
static int s_verify(void *c, const uint8_t *k, const struct iof_part *p, size_t n,
                    const uint8_t *s)
{ (void)c; (void)k; (void)p; (void)n; (void)s; return 0; }
static bool s_crash(void *c) { (void)c; return false; }
static void s_void(void *c) { (void)c; }
static uint32_t s_uptime(void *c) { (void)c; return 0; }

static uint8_t ram[8];

static struct iof_platform complete(void)
{
    struct iof_platform p;
    memset(&p, 0, sizeof p);
    p.store_read = s_read;
    p.store_write = s_write;
    p.store_delete = s_delete;
    p.store_record_max = 64;
    p.verify_p256 = s_verify;
    p.retained = ram;
    p.retained_len = sizeof ram;
    p.reset_was_crash = s_crash;
    p.reset_handled = s_void;
    p.uptime_s = s_uptime;
    p.lock = s_void;
    p.unlock = s_void;
    return p;
}

int main(void)
{
    struct iof_platform p = complete();
    CHECK(iof_platform_valid(&p));
    CHECK(!iof_platform_valid(NULL));

    p = complete(); p.store_read = NULL;        CHECK(!iof_platform_valid(&p));
    p = complete(); p.store_write = NULL;       CHECK(!iof_platform_valid(&p));
    p = complete(); p.store_delete = NULL;      CHECK(!iof_platform_valid(&p));
    p = complete(); p.store_record_max = 0;     CHECK(!iof_platform_valid(&p));
    p = complete(); p.verify_p256 = NULL;       CHECK(!iof_platform_valid(&p));
    p = complete(); p.retained = NULL;          CHECK(!iof_platform_valid(&p));
    p = complete(); p.retained_len = 0;         CHECK(!iof_platform_valid(&p));
    p = complete(); p.reset_was_crash = NULL;   CHECK(!iof_platform_valid(&p));
    p = complete(); p.reset_handled = NULL;     CHECK(!iof_platform_valid(&p));
    p = complete(); p.uptime_s = NULL;          CHECK(!iof_platform_valid(&p));
    p = complete(); p.lock = NULL;              CHECK(!iof_platform_valid(&p));
    p = complete(); p.unlock = NULL;            CHECK(!iof_platform_valid(&p));

    return failures != 0;
}
