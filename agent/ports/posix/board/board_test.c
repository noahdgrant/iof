/* The agent on the POSIX port, driven by scripts/test-board-linux.sh on a real Linux
 * board (design: posix v1; IOF-25, IOF-26, IOF-153, IOF-154). Not part of ctest.
 *
 *   board_test <state dir> <retained file> <crash|power-cut> hold [watchdog]
 *       Starts the agent, takes a flag set that puts new-filter on trial, reads it as on,
 *       prints READY and waits. SIGTERM ends it cleanly (iof_posix_shutdown). With
 *       `watchdog` it instead arms /dev/watchdog and stops feeding it, so the board resets.
 *   board_test <state dir> <retained file> <crash|power-cut> query
 *       Starts the agent and prints "new-filter on" or "new-filter off".
 *
 * <crash|power-cut> is what a restart that ended a run unclean, with no cause the board
 * names, counts as. A signature is accepted by a stand-in, as in posix_agent_test. */
#define _GNU_SOURCE /* POSIX calls, hidden in C99 mode */
#include <fcntl.h>
#include <linux/watchdog.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <unistd.h>

#include "flag_set_support.h"
#include "iof/core.h"
#include "iof/posix_port.h"

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag, (void)reason;
}

void iof_app_restart_pending(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag, (void)reason;
}

void iof_app_report_ready(void)
{
}

static int accept_signature(void *ctx, const uint8_t *key, const struct iof_part *parts,
                            size_t count, const uint8_t *signature)
{
    (void)ctx, (void)key, (void)parts, (void)count, (void)signature;
    return 0;
}

static struct iof_platform platform;
static const uint8_t point[65] = {0x04};
static const struct iof_key key_1 = {1, point};
static volatile sig_atomic_t terminated;

static void on_term(int sig)
{
    (void)sig;
    terminated = 1;
}

/* Delivers set 10 for device "d", which lists new-filter. A set the agent already holds
 * is refused, which is fine. */
static void deliver_set(void)
{
    static const uint8_t payload[] = {
        0xa5, 0x00, 0x82, 0x01, 0x00, 0x01, 0x61, 0x64, 0x02, 0x0a, 0x03, 0x81,
        0xa1, 0x00, 0x6a, 'n',  'e',  'w',  '-',  'f',  'i',  'l',  't',  'e',
        'r',  0x04, 0x80};
    uint8_t message[256];
    (void)iof_core_receive(message, cose_wrap(message, esp256_kid_1, sizeof esp256_kid_1,
                                              payload, sizeof payload));
}

static void arm_watchdog_and_stop_feeding(void)
{
    int fd = open("/dev/watchdog", O_WRONLY);
    if (fd < 0) {
        perror("open /dev/watchdog");
        exit(1);
    }
    int timeout = 5;
    (void)ioctl(fd, WDIOC_SETTIMEOUT, &timeout);
    (void)write(fd, "1", 1); /* arms it; it is never fed again, and never closed cleanly */
    for (;;)
        pause();
}

int main(int argc, char **argv)
{
    if (argc < 5) {
        fprintf(stderr, "usage: board_test <state dir> <retained file> <crash|power-cut> "
                        "hold [watchdog] | query\n");
        return 2;
    }
    struct iof_posix_config c = {
        .state_dir = argv[1],
        .retained_path = argv[2],
        .record_max = 512,
        .retained_len = IOF_RETAINED_BYTES(IOF_FLAG_COUNT),
        .unknown_reboot = strcmp(argv[3], "crash") == 0 ? IOF_POSIX_UNKNOWN_IS_CRASH
                                                        : IOF_POSIX_UNKNOWN_IS_POWER_CUT,
        .reset_cause = iof_posix_watchdog_reset_cause,
    };
    struct iof_posix *port = iof_posix_open(&c);
    if (port == NULL) {
        perror("iof_posix_open");
        return 1;
    }
    platform = *iof_posix_platform(port);
    platform.verify_p256 = accept_signature;
    struct iof_config config = {&platform, "d", "1.0.0", "r1", &key_1, 1};
    if (iof_init(&config) != 0) {
        fprintf(stderr, "iof_init failed\n");
        return 1;
    }
    if (strcmp(argv[4], "query") == 0) {
        printf("new-filter %s\n", iof_flag_is_on(IOF_FLAG_NEW_FILTER) ? "on" : "off");
        return iof_posix_shutdown(port) == 0 ? 0 : 1;
    }
    deliver_set();
    if (!iof_flag_is_on(IOF_FLAG_NEW_FILTER)) {
        fprintf(stderr, "new-filter is not on trial\n");
        return 1;
    }
    signal(SIGTERM, on_term);
    printf("READY\n");
    fflush(stdout);
    if (argc > 5 && strcmp(argv[5], "watchdog") == 0)
        arm_watchdog_and_stop_feeding();
    while (!terminated)
        pause();
    return iof_posix_shutdown(port) == 0 ? 0 : 1;
}
