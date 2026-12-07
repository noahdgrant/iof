/* The POSIX port on a system that has neither fork nor a boot ID, as NuttX has none
 * (design: posix v1.2; IOF-25, IOF-26, IOF-133, IOF-152, IOF-153, IOF-154). The death of
 * a process is a port freed without iof_posix_shutdown; a restart of the board is the
 * boot marker removed and the retained memory filled with the garbage a chip powers up
 * with. The agent core runs on the port, with a flag on trial. This test uses only calls
 * NuttX has, so scripts/test-nuttx.sh runs it on NuttX's simulator, and ctest runs it on
 * Linux. Signatures are accepted by a stand-in, as in posix_agent_test. */
#define _GNU_SOURCE /* POSIX calls, hidden in C99 mode */
#include <errno.h>
#include <dirent.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#include "check.h"
#include "flag_set_support.h"
#include "iof/core.h"
#include "iof/posix_port.h"

#ifndef IOF_RESTART_ROOT
#define IOF_RESTART_ROOT "/tmp/iof-restart"
#endif

#ifndef IOF_TEST_HOOKS_ELSEWHERE /* app_hooks.c, in the NuttX image */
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
#endif

#define STATE_DIR IOF_RESTART_ROOT "/state"
#define MARKER IOF_RESTART_ROOT "/boot"
static uint32_t retained[IOF_RETAINED_BYTES(IOF_FLAG_COUNT) / 4];
static enum iof_posix_reset cause;
static enum iof_posix_unknown unknown;
static int cause_asked;

static enum iof_posix_reset board_cause(void *ctx)
{
    (void)ctx;
    cause_asked++;
    return cause;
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

static void remove_tree(void)
{
    DIR *d = opendir(STATE_DIR);
    struct dirent *e;
    while (d != NULL && (e = readdir(d)) != NULL) {
        char path[300];
        snprintf(path, sizeof path, STATE_DIR "/%s", e->d_name);
        unlink(path);
    }
    if (d != NULL)
        closedir(d);
    rmdir(STATE_DIR);
    unlink(MARKER);
    rmdir(IOF_RESTART_ROOT);
}

/* A new device: nothing on its storage, and the board's cause and the unknown restart
 * set for the scenario. */
static void new_device(enum iof_posix_unknown unknown_reboot)
{
    remove_tree();
    CHECK(mkdir(IOF_RESTART_ROOT, 0700) == 0);
    memset(retained, 0, sizeof retained);
    cause = IOF_POSIX_RESET_UNKNOWN;
    unknown = unknown_reboot;
    cause_asked = 0;
}

static struct iof_posix_config port_config(const char *marker)
{
    struct iof_posix_config c = {
        .state_dir = STATE_DIR,
        .record_max = 512,
        .retained_len = sizeof retained,
        .unknown_reboot = unknown,
        .reset_cause = board_cause,
        .boot_marker_path = marker,
        .retained_memory = retained,
    };
    return c;
}

static struct iof_posix *open_port(void)
{
    struct iof_posix_config c = port_config(MARKER);
    struct iof_posix *port = iof_posix_open(&c);
    CHECK(port != NULL);
    return port;
}

/* Opens the port and starts the agent on firmware 1.0.0. */
static struct iof_posix *start(void)
{
    struct iof_posix *port = open_port();
    if (port == NULL)
        return NULL;
    platform = *iof_posix_platform(port);
    platform.verify_p256 = accept_signature;
    struct iof_config config = {&platform, "d", "1.0.0", "r1", &key_1, 1};
    CHECK(iof_init(&config) == 0);
    return port;
}

/* Delivers set 10 for device "d", which lists new-filter. */
static int deliver_set(void)
{
    static const uint8_t payload[] = {
        0xa5, 0x00, 0x82, 0x01, 0x00, 0x01, 0x61, 0x64, 0x02, 0x0a, 0x03, 0x81,
        0xa1, 0x00, 0x6a, 'n',  'e',  'w',  '-',  'f',  'i',  'l',  't',  'e',
        'r',  0x04, 0x80};
    uint8_t message[256];
    return iof_core_receive(message, cose_wrap(message, esp256_kid_1, sizeof esp256_kid_1,
                                               payload, sizeof payload));
}

enum end { DIE, EXIT_CLEAN };

/* One run: apply the set, read the flag when `read`, and end as `end` says. */
static void run(bool read, enum end end)
{
    struct iof_posix *port = start();
    CHECK(port != NULL);
    CHECK(deliver_set() == 0);
    if (read)
        CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    if (end == EXIT_CLEAN)
        CHECK(iof_posix_shutdown(port) == 0);
    iof_posix_free(port);
}

/* The board restarts: a new boot, with the garbage a chip powers up with in memory it
 * does not clear. */
static void restart_board(enum iof_posix_reset why)
{
    CHECK(unlink(MARKER) == 0);
    memset(retained, 0xa5, sizeof retained);
    cause = why;
}

static bool flag_reads_on_next_start(void)
{
    struct iof_posix *port = start();
    bool on = iof_flag_is_on(IOF_FLAG_NEW_FILTER);
    iof_posix_free(port);
    return on;
}

/* A task that dies after reading a flag on trial, with the board up: reverts, and the
 * board is not asked (IOF-153). */
static void test_process_death_after_a_read_reverts(void)
{
    new_device(IOF_POSIX_UNKNOWN_IS_POWER_CUT);
    run(true, DIE);
    CHECK(!flag_reads_on_next_start());
    CHECK(cause_asked == 0);
}

static void test_process_death_without_a_read_keeps_the_trial(void)
{
    new_device(IOF_POSIX_UNKNOWN_IS_POWER_CUT);
    run(false, DIE);
    CHECK(flag_reads_on_next_start());
}

/* The first start after the board restarted is a new boot, and so is the one after
 * that, though the run record carries a marker from the boot before. */
static void test_a_death_in_a_later_boot_is_still_seen(void)
{
    new_device(IOF_POSIX_UNKNOWN_IS_POWER_CUT);
    run(false, EXIT_CLEAN);
    restart_board(IOF_POSIX_RESET_POWER_ON);
    run(true, DIE);
    CHECK(!flag_reads_on_next_start());
    CHECK(cause_asked == 0);
}

static void test_clean_shutdown_reverts_nothing(void)
{
    new_device(IOF_POSIX_UNKNOWN_IS_POWER_CUT);
    run(true, EXIT_CLEAN);
    CHECK(flag_reads_on_next_start());
}

static void test_clean_restart_of_the_board_reverts_nothing(void)
{
    new_device(IOF_POSIX_UNKNOWN_IS_POWER_CUT);
    run(true, EXIT_CLEAN);
    restart_board(IOF_POSIX_RESET_WATCHDOG);
    CHECK(flag_reads_on_next_start());
}

static void test_power_cut_reverts_nothing(void)
{
    new_device(IOF_POSIX_UNKNOWN_IS_CRASH);
    run(true, DIE);
    restart_board(IOF_POSIX_RESET_POWER_ON);
    CHECK(flag_reads_on_next_start());
}

/* The retained memory held garbage after the restart, so the reads can't be told and
 * every flag on trial reverts, read or not (IOF-133). */
static void test_watchdog_and_panic_revert_every_flag_on_trial(void)
{
    new_device(IOF_POSIX_UNKNOWN_IS_POWER_CUT);
    run(true, DIE);
    restart_board(IOF_POSIX_RESET_WATCHDOG);
    CHECK(!flag_reads_on_next_start());

    new_device(IOF_POSIX_UNKNOWN_IS_POWER_CUT);
    run(false, DIE);
    restart_board(IOF_POSIX_RESET_PANIC);
    CHECK(!flag_reads_on_next_start());
}

static void test_unknown_restart_follows_the_firmwares_choice(void)
{
    new_device(IOF_POSIX_UNKNOWN_IS_CRASH);
    run(true, DIE);
    restart_board(IOF_POSIX_RESET_UNKNOWN);
    CHECK(!flag_reads_on_next_start());

    new_device(IOF_POSIX_UNKNOWN_IS_POWER_CUT);
    run(true, DIE);
    restart_board(IOF_POSIX_RESET_UNKNOWN);
    CHECK(flag_reads_on_next_start());
}

/* The firmware's memory is the port's retained memory, and no retained file is made. */
static void test_the_firmwares_retained_memory_is_used(void)
{
    new_device(IOF_POSIX_UNKNOWN_IS_POWER_CUT);
    struct iof_posix *port = open_port();
    CHECK(iof_posix_platform(port)->retained == retained);
    CHECK(iof_posix_platform(port)->retained_len == sizeof retained);
    iof_posix_free(port);
}

/* A misaligned buffer would fault on a Cortex-M, and no retained memory at all leaves
 * the port nowhere to keep it: Open refuses both. */
static void test_misaligned_or_missing_retained_memory_is_refused(void)
{
    new_device(IOF_POSIX_UNKNOWN_IS_CRASH);
    struct iof_posix_config c = port_config(MARKER);
    c.retained_memory = (uint8_t *)retained + 1;
    CHECK(iof_posix_open(&c) == NULL && errno == EINVAL);
    c = port_config(MARKER);
    c.retained_memory = NULL;
    CHECK(iof_posix_open(&c) == NULL && errno == EINVAL);
}

/* A marker that can't be made leaves the boot unknown, which counts as another boot:
 * the board's cause decides, not a guess that the board stayed up. */
static void test_unwritable_marker_falls_back_to_the_board(void)
{
    new_device(IOF_POSIX_UNKNOWN_IS_CRASH);
    struct iof_posix_config c = port_config(IOF_RESTART_ROOT "/nowhere/boot");
    struct iof_posix *port = iof_posix_open(&c);
    CHECK(port != NULL);
    iof_posix_free(port);
    cause = IOF_POSIX_RESET_POWER_ON;
    port = iof_posix_open(&c);
    CHECK(port != NULL);
    const struct iof_platform *pf = iof_posix_platform(port);
    CHECK(!pf->reset_was_crash(pf->ctx));
    CHECK(cause_asked == 1);
    iof_posix_free(port);
}

int main(void)
{
    test_process_death_after_a_read_reverts();
    test_process_death_without_a_read_keeps_the_trial();
    test_a_death_in_a_later_boot_is_still_seen();
    test_clean_shutdown_reverts_nothing();
    test_clean_restart_of_the_board_reverts_nothing();
    test_power_cut_reverts_nothing();
    test_watchdog_and_panic_revert_every_flag_on_trial();
    test_unknown_restart_follows_the_firmwares_choice();
    test_the_firmwares_retained_memory_is_used();
    test_misaligned_or_missing_retained_memory_is_refused();
    test_unwritable_marker_falls_back_to_the_board();
    remove_tree();
    if (failures == 0)
        printf("restart_test: all passed\n");
    return failures == 0 ? 0 : 1;
}
