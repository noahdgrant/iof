/* The agent core on the POSIX port, with each way a run can end (design: posix v1;
 * IOF-25 to IOF-27, IOF-153, IOF-154). A run is a child process that starts the agent,
 * applies a flag set that puts new-filter on trial, and then reads the flag or not and
 * ends one way. The parent starts the agent again on the same files and asks whether
 * the flag is on. Signatures are accepted by a stand-in, as in the core's state test;
 * the port's own check is tested with the shared vectors. */
#define _GNU_SOURCE /* POSIX calls, hidden in C99 mode */
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <sys/wait.h>
#include <unistd.h>

#include "check.h"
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

static char root[64], state_dir[96], retained_path[96], boot_id_path[96];
static enum iof_posix_reset cause;

static enum iof_posix_reset board_cause(void *ctx)
{
    (void)ctx;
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

/* Opens the port and starts the agent on firmware 1.0.0. */
static struct iof_posix *start(void)
{
    struct iof_posix_config c = {
        .state_dir = state_dir,
        .retained_path = retained_path,
        .record_max = 512,
        .retained_len = IOF_RETAINED_BYTES(IOF_FLAG_COUNT),
        .unknown_reboot = IOF_POSIX_UNKNOWN_IS_POWER_CUT,
        .reset_cause = board_cause,
        .boot_id_path = boot_id_path,
    };
    struct iof_posix *port = iof_posix_open(&c);
    if (port == NULL)
        return NULL;
    platform = *iof_posix_platform(port);
    platform.verify_p256 = accept_signature;
    struct iof_config config = {&platform, "d", "1.0.0", "r1", &key_1, 1};
    return iof_init(&config) == 0 ? port : NULL;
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
    pid_t pid = fork();
    CHECK(pid >= 0);
    if (pid == 0) {
        struct rlimit no_core = {0, 0};
        setrlimit(RLIMIT_CORE, &no_core);
        struct iof_posix *port = start();
        if (port == NULL || deliver_set() != 0)
            _exit(1);
        if (read && !iof_flag_is_on(IOF_FLAG_NEW_FILTER))
            _exit(2);
        if (end == DIE)
            abort();
        _exit(iof_posix_shutdown(port) == 0 ? 0 : 3);
    }
    int status = 0;
    CHECK(waitpid(pid, &status, 0) == pid);
    if (end == DIE)
        CHECK(WIFSIGNALED(status) && WTERMSIG(status) == SIGABRT);
    else
        CHECK(WIFEXITED(status) && WEXITSTATUS(status) == 0);
}

static void new_device(void)
{
    snprintf(root, sizeof root, "/tmp/iof-posix-agent-XXXXXX");
    CHECK(mkdtemp(root) != NULL);
    snprintf(state_dir, sizeof state_dir, "%s/state", root);
    snprintf(retained_path, sizeof retained_path, "%s/retained", root);
    snprintf(boot_id_path, sizeof boot_id_path, "%s/boot_id", root);
    FILE *f = fopen(boot_id_path, "w");
    CHECK(f != NULL);
    if (f != NULL) {
        fputs("boot-1\n", f);
        fclose(f);
    }
    cause = IOF_POSIX_RESET_UNKNOWN;
}

/* Starts the agent again, as a restart of the board with the given cause when `reboot` is
 * set, and returns whether new-filter reads on. */
static bool flag_reads_on_after(bool reboot, enum iof_posix_reset why)
{
    if (reboot) {
        FILE *f = fopen(boot_id_path, "w");
        CHECK(f != NULL);
        if (f != NULL) {
            fputs("boot-2\n", f);
            fclose(f);
        }
        unlink(retained_path);
        cause = why;
    }
    struct iof_posix *port = start();
    CHECK(port != NULL);
    bool on = iof_flag_is_on(IOF_FLAG_NEW_FILTER);
    iof_posix_free(port);
    return on;
}

static void forget_device(void)
{
    char cmd[128];
    snprintf(cmd, sizeof cmd, "rm -rf %s", root);
    CHECK(system(cmd) == 0);
}

int main(void)
{
    /* A process that dies after reading a flag on trial: the flag reverts. */
    new_device();
    run(true, DIE);
    CHECK(!flag_reads_on_after(false, IOF_POSIX_RESET_UNKNOWN));
    forget_device();

    /* One that dies without having read it: the flag stays on trial. */
    new_device();
    run(false, DIE);
    CHECK(flag_reads_on_after(false, IOF_POSIX_RESET_UNKNOWN));
    forget_device();

    /* A clean shutdown after a read reverts nothing. */
    new_device();
    run(true, EXIT_CLEAN);
    CHECK(flag_reads_on_after(false, IOF_POSIX_RESET_UNKNOWN));
    forget_device();

    /* A clean restart of the board too, whatever cause the board then names. */
    new_device();
    run(true, EXIT_CLEAN);
    CHECK(flag_reads_on_after(true, IOF_POSIX_RESET_WATCHDOG));
    forget_device();

    /* A power cut after a read reverts nothing (IOF-26). */
    new_device();
    run(true, DIE);
    CHECK(flag_reads_on_after(true, IOF_POSIX_RESET_POWER_ON));
    forget_device();

    /* A kernel panic or a watchdog reset loses the retained memory on a board whose
     * file system is in RAM, so the reads can't be told and every flag on trial
     * reverts, as IOF-133 says, read or not. */
    new_device();
    run(true, DIE);
    CHECK(!flag_reads_on_after(true, IOF_POSIX_RESET_PANIC));
    forget_device();

    new_device();
    run(false, DIE);
    CHECK(!flag_reads_on_after(true, IOF_POSIX_RESET_WATCHDOG));
    forget_device();

    if (failures == 0)
        printf("posix_agent_test: all passed\n");
    return failures == 0 ? 0 : 1;
}
