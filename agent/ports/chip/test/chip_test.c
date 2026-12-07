/* The chip layer (design: platforms v1, The chip struct): a complete struct becomes a
 * platform whose functions reach the developer's code with the struct's ctx, and a
 * struct with a required member missing is refused. */
#include <string.h>

#include "check.h"
#include "iof/chip.h"

static int ctx_marker;
static unsigned watchdog_calls;
static void *watchdog_ctx;

static int store_read(void *ctx, uint32_t id, void *buf, size_t cap, size_t *len)
{
    (void)id, (void)buf, (void)cap;
    *len = ctx == &ctx_marker ? 7 : 0;
    return 0;
}
static int store_write(void *ctx, uint32_t id, const void *data, size_t len)
{
    (void)ctx, (void)id, (void)data, (void)len;
    return 0;
}
static int store_delete(void *ctx, uint32_t id)
{
    (void)ctx, (void)id;
    return 0;
}
static int verify_p256(void *ctx, const uint8_t *key, const struct iof_part *parts,
                       size_t count, const uint8_t *signature)
{
    (void)ctx, (void)key, (void)parts, (void)count, (void)signature;
    return 0;
}
static bool reset_was_crash(void *ctx) { return ctx == &ctx_marker; }
static void reset_handled(void *ctx) { (void)ctx; }
static void watchdog_reset(void *ctx)
{
    watchdog_calls++;
    watchdog_ctx = ctx;
}
static bool in_interrupt(void *ctx) { return ctx == &ctx_marker; }
static void lock(void *ctx) { (void)ctx; }
static void unlock(void *ctx) { (void)ctx; }
static uint32_t uptime_s(void *ctx)
{
    (void)ctx;
    return 42;
}

static uint32_t retained_words[8];

static struct iof_chip complete(void)
{
    return (struct iof_chip){
        .ctx = &ctx_marker,
        .store_read = store_read,
        .store_write = store_write,
        .store_delete = store_delete,
        .store_record_max = 256,
        .verify_p256 = verify_p256,
        .retained = retained_words,
        .retained_len = sizeof retained_words,
        .reset_was_crash = reset_was_crash,
        .reset_handled = reset_handled,
        .watchdog_reset = watchdog_reset,
        .in_interrupt = in_interrupt,
    };
}

static const struct iof_chip_os os = {lock, unlock, uptime_s};

/* IOF-149: the one struct is enough, and its members are the platform's. */
static void test_a_complete_chip_becomes_a_platform(void)
{
    struct iof_chip chip = complete();
    struct iof_platform p;
    size_t len = 0;

    CHECK(iof_chip_platform(&chip, &os, &p) == 0);
    CHECK(iof_platform_valid(&p));
    CHECK(p.ctx == &ctx_marker);
    CHECK(p.store_record_max == 256);
    CHECK(p.retained == retained_words && p.retained_len == sizeof retained_words);
    CHECK(p.store_read(p.ctx, 1, NULL, 0, &len) == 0 && len == 7);
    CHECK(p.reset_was_crash(p.ctx));
    CHECK(p.in_interrupt != NULL && p.in_interrupt(p.ctx));
    CHECK(p.uptime_s(p.ctx) == 42);
    CHECK(p.lock == lock && p.unlock == unlock);
}

/* in_interrupt is the only optional member. */
static void test_in_interrupt_is_optional(void)
{
    struct iof_chip chip = complete();
    struct iof_platform p;

    chip.in_interrupt = NULL;
    CHECK(iof_chip_platform(&chip, &os, &p) == 0);
    CHECK(p.in_interrupt == NULL);
}

/* Each required member missing refuses the chip and leaves the platform zeroed, so
 * the agent does not start (IOF-2). */
static void test_each_missing_member_is_refused(void)
{
    struct iof_platform zero, p;
    memset(&zero, 0, sizeof zero);
    struct iof_chip chip;

#define REFUSES(field, value)                                             \
    do {                                                                   \
        chip = complete();                                                 \
        chip.field = value;                                                \
        memset(&p, 0xff, sizeof p);                                        \
        CHECK(iof_chip_platform(&chip, &os, &p) == -1);                    \
        CHECK(memcmp(&p, &zero, sizeof p) == 0);                           \
    } while (0)
    REFUSES(store_read, NULL);
    REFUSES(store_write, NULL);
    REFUSES(store_delete, NULL);
    REFUSES(store_record_max, 0);
    REFUSES(verify_p256, NULL);
    REFUSES(retained, NULL);
    REFUSES(retained_len, 0);
    REFUSES(reset_was_crash, NULL);
    REFUSES(reset_handled, NULL);
    REFUSES(watchdog_reset, NULL);
#undef REFUSES

    chip = complete();
    struct iof_chip_os bad = os;
    bad.lock = NULL;
    CHECK(iof_chip_platform(&chip, &bad, &p) == -1);
    bad = os;
    bad.unlock = NULL;
    CHECK(iof_chip_platform(&chip, &bad, &p) == -1);
    bad = os;
    bad.uptime_s = NULL;
    CHECK(iof_chip_platform(&chip, &bad, &p) == -1);
    CHECK(iof_chip_platform(&chip, NULL, &p) == -1);
    CHECK(iof_chip_platform(NULL, &os, &p) == -1);
    CHECK(iof_chip_platform(&chip, &os, NULL) == -1);
}

/* The fatal error path: nothing happens before a chip is bound, then the developer's
 * watchdog_reset is called with the struct's ctx. */
static void test_watchdog_reset_reaches_the_chip(void)
{
    struct iof_chip chip = complete();
    struct iof_platform p;

    iof_chip_watchdog_reset();
    CHECK(watchdog_calls == 0);
    CHECK(iof_chip_platform(&chip, &os, &p) == 0);
    iof_chip_watchdog_reset();
    CHECK(watchdog_calls == 1 && watchdog_ctx == &ctx_marker);
}

int main(void)
{
    /* First: it needs the process's one bound chip to be unset. */
    test_watchdog_reset_reaches_the_chip();
    test_a_complete_chip_becomes_a_platform();
    test_in_interrupt_is_optional();
    test_each_missing_member_is_refused();
    return failures != 0;
}
