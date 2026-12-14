/* Prints the writes and deletes the agent makes to its store in one day of a device that
 * checks in each hour (IOF-290): "<without a change> <with a change>". With the argument
 * "light" the device sleeps with its memory kept and the platform ticks the agent every
 * 300 s; with "restart" each wake is a restart, as after a deep sleep, and the device is
 * asleep again before a save is due. The day with a change turns the flag on at its
 * thirteenth check-in. The day before each measured one is not counted. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "iof/core.h"
#include "iof/test_platform.h"

#define WAKE_S 3600u
#define TICK_S 300u
#define WAKES 24u

static struct iof_test_platform *port;
static const struct iof_platform *under;
static struct iof_platform platform;
static unsigned writes;
static bool restarts;
static uint32_t uptime;

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)reason;
    if (iof_flag_is_on(flag))
        iof_flag_confirm(flag);
}

void iof_app_report_ready(void)
{
}

static int count_write(void *ctx, uint32_t id, const void *data, size_t len)
{
    writes++;
    return under->store_write(ctx, id, data, len);
}

static int count_delete(void *ctx, uint32_t id)
{
    writes++;
    return under->store_delete(ctx, id);
}

/* The signature check is timed apart, and costs no write. */
static int accept_signature(void *ctx, const uint8_t *key, const struct iof_part *parts,
                            size_t count, const uint8_t *signature)
{
    (void)ctx, (void)key, (void)parts, (void)count, (void)signature;
    return 0;
}

static const uint8_t point[65] = {0x04};
static const struct iof_key key = {1, point};

static void start(void)
{
    static struct iof_config config;
    config = (struct iof_config){&platform, "d", "1.0.0", "r1", &key, 1};
    if (iof_init(&config) != 0) {
        fprintf(stderr, "footprint writes: the agent did not start\n");
        exit(1);
    }
}

static void check_in(void)
{
    uint8_t report[256];
    size_t len;
    uint32_t sequence;

    iof_core_contact();
    if (iof_core_report_take(report, sizeof report, &len, &sequence) == 0)
        iof_core_report_delivered(sequence);
}

/* A signed set, number 1, that turns the flag "example-flag" on for device "d". */
static void deliver_change(void)
{
    static const uint8_t set[] = {
        0xd2, 0x84, 0x46, 0xa2, 0x01, 0x28, 0x04, 0x41, 0x01, 0xa0, 0x58, 0x1d,
        0xa5, 0x00, 0x82, 0x01, 0x00, 0x01, 0x61, 'd', 0x02, 0x01, 0x03, 0x81, 0xa1, 0x00,
        0x6c, 'e', 'x', 'a', 'm', 'p', 'l', 'e', '-', 'f', 'l', 'a', 'g', 0x04, 0x80,
        0x58, 0x40};
    uint8_t message[sizeof set + 64] = {0};

    memcpy(message, set, sizeof set);
    if (iof_core_receive(message, sizeof message) != 0 || !iof_flag_is_on(IOF_FLAG_EXAMPLE)) {
        fprintf(stderr, "footprint writes: the set did not turn the flag on\n");
        exit(1);
    }
}

/* One day; returns the writes made in it. */
static unsigned day(bool change)
{
    writes = 0;
    for (unsigned wake = 0; wake < WAKES; wake++) {
        if (restarts) {
            iof_test_platform_power_on(port);
            start();
        } else {
            for (unsigned t = 0; t < WAKE_S; t += TICK_S) {
                uptime += TICK_S;
                iof_test_platform_set_uptime_s(port, uptime);
                iof_core_tick();
            }
        }
        if (change && wake == 12)
            deliver_change();
        check_in();
    }
    return writes;
}

static unsigned measure(bool change)
{
    port = iof_test_platform_new(269, 64);
    under = iof_test_platform_interface(port);
    platform = *under;
    platform.store_write = count_write;
    platform.store_delete = count_delete;
    platform.verify_p256 = accept_signature;
    uptime = 0;
    start();
    (void)day(false);
    unsigned made = day(change);
    iof_test_platform_free(port);
    return made;
}

int main(int argc, char **argv)
{
    if (argc != 2 || (strcmp(argv[1], "light") != 0 && strcmp(argv[1], "restart") != 0)) {
        fprintf(stderr, "usage: writes light|restart\n");
        return 2;
    }
    restarts = strcmp(argv[1], "restart") == 0;
    unsigned without = measure(false);
    unsigned with = measure(true);
    printf("%u %u\n", without, with);
    return 0;
}
