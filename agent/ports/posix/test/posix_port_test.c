/* The POSIX port through the platform interface: records kept in files, retained memory
 * that outlives a process, and the decision whether the last run crashed (design:
 * posix v1; IOF-16, IOF-17, IOF-25, IOF-26, IOF-133, IOF-153, IOF-154). A crash is made
 * as it happens on a device where it can be: a child process that dies abnormally, or a
 * second boot ID. A power cut is a start after an unclean end with the board's cause
 * "power on", and a kernel panic or a watchdog reset one with that cause. */
#define _GNU_SOURCE /* POSIX calls, hidden in C99 mode */
#include <errno.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>

#include "iof/posix_port.h"

#include "check.h"

static char root[64];
static char state_dir[96], retained_path[96], boot_id_path[96], watchdog_path[96];
static enum iof_posix_reset cause;
static enum iof_posix_unknown unknown = IOF_POSIX_UNKNOWN_IS_POWER_CUT;
static bool cause_asked;

static enum iof_posix_reset board_cause(void *ctx)
{
    (void)ctx;
    cause_asked = true;
    return cause;
}

static void write_text(const char *path, const char *text)
{
    FILE *f = fopen(path, "w");
    CHECK(f != NULL);
    if (f != NULL) {
        fputs(text, f);
        fclose(f);
    }
}

/* A new device: empty directories, boot "boot-1", no cause, unknown means power cut. */
static void new_device(void)
{
    snprintf(root, sizeof root, "/tmp/iof-posix-XXXXXX");
    CHECK(mkdtemp(root) != NULL);
    snprintf(state_dir, sizeof state_dir, "%s/state", root);
    snprintf(retained_path, sizeof retained_path, "%s/retained", root);
    snprintf(boot_id_path, sizeof boot_id_path, "%s/boot_id", root);
    snprintf(watchdog_path, sizeof watchdog_path, "%s/bootstatus", root);
    write_text(boot_id_path, "boot-1\n");
    cause = IOF_POSIX_RESET_UNKNOWN;
    unknown = IOF_POSIX_UNKNOWN_IS_POWER_CUT;
    cause_asked = false;
}

static void forget_device(void)
{
    char cmd[128];
    snprintf(cmd, sizeof cmd, "rm -rf %s", root);
    CHECK(system(cmd) == 0);
}

static struct iof_posix_config config(void)
{
    struct iof_posix_config c = {
        .state_dir = state_dir,
        .retained_path = retained_path,
        .record_max = 4096,
        .retained_len = 16,
        .unknown_reboot = unknown,
        .reset_cause = board_cause,
        .boot_id_path = boot_id_path,
    };
    return c;
}

static struct iof_posix *open_port(void)
{
    struct iof_posix_config c = config();
    struct iof_posix *p = iof_posix_open(&c);
    CHECK(p != NULL);
    return p;
}

static bool crashed(struct iof_posix *p)
{
    const struct iof_platform *pf = iof_posix_platform(p);
    return pf->reset_was_crash(pf->ctx);
}

/* A run that ends the way a process can: it dies by a signal. It sets the first
 * retained byte to 0x5a first. */
static void run_and_die(void)
{
    pid_t pid = fork();
    CHECK(pid >= 0);
    if (pid == 0) {
        struct rlimit no_core = {0, 0};
        setrlimit(RLIMIT_CORE, &no_core);
        struct iof_posix_config c = config();
        struct iof_posix *p = iof_posix_open(&c);
        if (p == NULL)
            _exit(1);
        ((uint8_t *)iof_posix_platform(p)->retained)[0] = 0x5a;
        abort();
    }
    int status = 0;
    CHECK(waitpid(pid, &status, 0) == pid);
    CHECK(WIFSIGNALED(status) && WTERMSIG(status) == SIGABRT);
}

static void reboot(const char *boot)
{
    char text[32];
    snprintf(text, sizeof text, "%s\n", boot);
    write_text(boot_id_path, text);
    unlink(retained_path); /* a RAM file system is empty after a restart */
}

static int read_record(struct iof_posix *p, uint32_t id, char *out, size_t cap)
{
    const struct iof_platform *pf = iof_posix_platform(p);
    size_t len = 0;
    int rc = pf->store_read(pf->ctx, id, out, cap - 1, &len);
    if (rc == 0)
        out[len] = '\0';
    return rc;
}

static int write_record(struct iof_posix *p, uint32_t id, const char *text)
{
    const struct iof_platform *pf = iof_posix_platform(p);
    return pf->store_write(pf->ctx, id, text, strlen(text));
}

static void test_incomplete_config_is_refused(void)
{
    new_device();
    struct iof_posix_config good = config(), c;
    c = good, c.state_dir = NULL;
    CHECK(iof_posix_open(&c) == NULL && errno == EINVAL);
    c = good, c.retained_path = NULL;
    CHECK(iof_posix_open(&c) == NULL && errno == EINVAL);
    c = good, c.record_max = 0;
    CHECK(iof_posix_open(&c) == NULL && errno == EINVAL);
    c = good, c.retained_len = 0;
    CHECK(iof_posix_open(&c) == NULL && errno == EINVAL);
    c = good, c.retained_len = 18; /* not a multiple of 4 */
    CHECK(iof_posix_open(&c) == NULL && errno == EINVAL);
    c = good, c.unknown_reboot = IOF_POSIX_UNKNOWN_UNSET; /* IoF sets no default */
    CHECK(iof_posix_open(&c) == NULL && errno == EINVAL);
    CHECK(iof_posix_open(NULL) == NULL);
    c = good, c.state_dir = "/proc/iof-no-such-directory/state"; /* can't be made */
    CHECK(iof_posix_open(&c) == NULL);
    forget_device();
}

static void test_platform_is_valid_and_records_roundtrip(void)
{
    new_device();
    struct iof_posix *p = open_port();
    const struct iof_platform *pf = iof_posix_platform(p);
    char out[64];
    CHECK(iof_platform_valid(pf));
    CHECK(pf->store_record_max == 4096 && pf->retained_len == 16);
    CHECK(((uintptr_t)pf->retained & 3) == 0);
    CHECK(read_record(p, 1, out, sizeof out) == IOF_ERR_NOT_FOUND);
    CHECK(write_record(p, 1, "old") == 0);
    CHECK(read_record(p, 1, out, sizeof out) == 0 && strcmp(out, "old") == 0);
    CHECK(write_record(p, 1, "newer") == 0);
    CHECK(read_record(p, 1, out, sizeof out) == 0 && strcmp(out, "newer") == 0);
    CHECK(write_record(p, 2, "") == 0); /* an empty record is a record */
    CHECK(read_record(p, 2, out, sizeof out) == 0 && out[0] == '\0');
    CHECK(pf->store_delete(pf->ctx, 1) == 0);
    CHECK(read_record(p, 1, out, sizeof out) == IOF_ERR_NOT_FOUND);
    CHECK(pf->store_delete(pf->ctx, 1) == 0); /* deleting what is not there */
    iof_posix_free(p);
    forget_device();
}

static void test_records_survive_a_restart_of_the_process(void)
{
    new_device();
    struct iof_posix *p = open_port();
    char out[64];
    CHECK(write_record(p, 7, "kept") == 0);
    iof_posix_free(p);
    p = open_port();
    CHECK(read_record(p, 7, out, sizeof out) == 0 && strcmp(out, "kept") == 0);
    iof_posix_free(p);
    forget_device();
}

static void test_record_limits(void)
{
    new_device();
    struct iof_posix_config c = config();
    c.record_max = 4;
    struct iof_posix *p = iof_posix_open(&c);
    char out[64];
    size_t len;
    const struct iof_platform *pf = iof_posix_platform(p);
    CHECK(write_record(p, 1, "12345") != 0); /* longer than record_max */
    CHECK(read_record(p, 1, out, sizeof out) == IOF_ERR_NOT_FOUND);
    CHECK(write_record(p, 1, "1234") == 0);
    int rc = pf->store_read(pf->ctx, 1, out, 3, &len); /* buffer too small */
    CHECK(rc != 0 && rc != IOF_ERR_NOT_FOUND);
    iof_posix_free(p);
    forget_device();
}

/* A cut during a write before the rename leaves a temporary file, and the old record. */
static void test_temporary_file_of_a_cut_write_is_dropped(void)
{
    new_device();
    struct iof_posix *p = open_port();
    char out[64], tmp[160];
    CHECK(write_record(p, 1, "old") == 0);
    iof_posix_free(p);
    snprintf(tmp, sizeof tmp, "%s/r00000001.tmp", state_dir);
    write_text(tmp, "IOF1 half a new rec");
    p = open_port();
    CHECK(read_record(p, 1, out, sizeof out) == 0 && strcmp(out, "old") == 0);
    CHECK(access(tmp, F_OK) != 0);
    iof_posix_free(p);
    forget_device();
}

static void damage(const char *name, off_t cut_to, bool flip_last)
{
    char path[160];
    snprintf(path, sizeof path, "%s/%s", state_dir, name);
    if (flip_last) {
        FILE *f = fopen(path, "r+");
        CHECK(f != NULL);
        fseek(f, -1, SEEK_END);
        fputc('X', f);
        fclose(f);
    } else {
        CHECK(truncate(path, cut_to) == 0);
    }
}

/* A damaged file is a failed read, never a missing record, so the core does not take
 * damage for the end of the records (IOF-17). */
static void test_damaged_record_is_an_error_not_a_missing_record(void)
{
    const struct {
        off_t cut_to;
        bool flip_last;
    } damages[] = {{0, false}, {5, false}, {12, false}, {14, false}, {0, true}};
    for (size_t i = 0; i < sizeof damages / sizeof damages[0]; i++) {
        new_device();
        struct iof_posix *p = open_port();
        char out[64];
        CHECK(write_record(p, 1, "abcdef") == 0);
        damage("r00000001.rec", damages[i].cut_to, damages[i].flip_last);
        int rc = read_record(p, 1, out, sizeof out);
        CHECK(rc != 0 && rc != IOF_ERR_NOT_FOUND);
        iof_posix_free(p);
        forget_device();
    }
}

/* A writer killed at any point, as a cut of power stops one, leaves the old record or
 * the new one whole. The child rewrites one record with 4000 bytes of 'A', then of 'B',
 * for ever; the parent kills it after the first rewrite and reads. */
static void test_kill_during_writes_leaves_a_whole_record(void)
{
    new_device();
    struct iof_posix *p = open_port();
    iof_posix_free(p);
    int fds[2];
    CHECK(pipe(fds) == 0);
    pid_t pid = fork();
    CHECK(pid >= 0);
    if (pid == 0) {
        struct iof_posix_config c = config();
        struct iof_posix *child = iof_posix_open(&c);
        if (child == NULL)
            _exit(1);
        char big[4000];
        for (unsigned n = 0;; n++) {
            memset(big, n % 2 ? 'B' : 'A', sizeof big);
            const struct iof_platform *pf = iof_posix_platform(child);
            if (pf->store_write(pf->ctx, 1, big, sizeof big) != 0)
                _exit(2);
            if (n == 0 && write(fds[1], "x", 1) != 1)
                _exit(3);
        }
    }
    char go;
    CHECK(read(fds[0], &go, 1) == 1);
    CHECK(kill(pid, SIGKILL) == 0);
    int status = 0;
    CHECK(waitpid(pid, &status, 0) == pid && WIFSIGNALED(status));
    close(fds[0]);
    close(fds[1]);

    p = open_port();
    const struct iof_platform *pf = iof_posix_platform(p);
    char out[4096];
    size_t len = 0;
    CHECK(pf->store_read(pf->ctx, 1, out, sizeof out, &len) == 0);
    CHECK(len == 4000);
    bool whole = len == 4000 && (out[0] == 'A' || out[0] == 'B');
    for (size_t i = 0; whole && i < len; i++)
        whole = out[i] == out[0];
    CHECK(whole);
    iof_posix_free(p);
    forget_device();
}

static void test_retained_memory_outlives_the_process(void)
{
    new_device();
    struct iof_posix *p = open_port();
    const uint8_t *mem = iof_posix_platform(p)->retained;
    CHECK(mem[0] == 0 && mem[15] == 0); /* new memory is zero */
    iof_posix_free(p);
    run_and_die();
    p = open_port();
    mem = iof_posix_platform(p)->retained;
    CHECK(mem[0] == 0x5a);
    iof_posix_free(p);
    reboot("boot-2"); /* a restart empties it */
    p = open_port();
    mem = iof_posix_platform(p)->retained;
    CHECK(mem[0] == 0);
    iof_posix_free(p);
    /* A file of another length is not trusted. */
    write_text(retained_path, "ZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZ");
    p = open_port();
    mem = iof_posix_platform(p)->retained;
    CHECK(mem[0] == 0 && mem[15] == 0);
    iof_posix_free(p);
    forget_device();
}

static void test_first_start_is_no_crash(void)
{
    new_device();
    struct iof_posix *p = open_port();
    CHECK(!crashed(p));
    CHECK(!cause_asked);
    iof_posix_free(p);
    forget_device();
}

/* A process that dies abnormally while the board stays up is a crash, and the board is
 * not asked (IOF-153). Handling it ends it. */
static void test_process_death_is_a_crash(void)
{
    new_device();
    run_and_die();
    struct iof_posix *p = open_port();
    CHECK(crashed(p));
    CHECK(!cause_asked);
    const struct iof_platform *pf = iof_posix_platform(p);
    pf->reset_handled(pf->ctx);
    CHECK(!crashed(p));
    iof_posix_free(p);
    p = open_port(); /* the run that handled it was never ended cleanly either */
    CHECK(crashed(p));
    iof_posix_free(p);
    forget_device();
}

/* A crash stays until handled, though the process dies again or the board restarts
 * before the agent gets to it. */
static void test_a_crash_stays_until_handled(void)
{
    new_device();
    run_and_die();
    struct iof_posix *p = open_port();
    CHECK(crashed(p));
    iof_posix_free(p); /* the start ended before handling the crash */
    reboot("boot-2");
    cause = IOF_POSIX_RESET_POWER_ON;
    p = open_port();
    CHECK(crashed(p));
    const struct iof_platform *pf = iof_posix_platform(p);
    pf->reset_handled(pf->ctx);
    iof_posix_free(p);
    forget_device();
}

/* A clean shutdown or restart reverts nothing, whatever the board says after it
 * (IOF-154). */
static void test_clean_shutdown_is_no_crash(void)
{
    new_device();
    struct iof_posix *p = open_port();
    CHECK(iof_posix_shutdown(p) == 0);
    iof_posix_free(p);
    p = open_port();
    CHECK(!crashed(p));
    CHECK(iof_posix_shutdown(p) == 0);
    iof_posix_free(p);
    reboot("boot-2");
    cause = IOF_POSIX_RESET_WATCHDOG;
    p = open_port();
    CHECK(!crashed(p));
    CHECK(!cause_asked);
    iof_posix_free(p);
    forget_device();
}

/* After an unclean run, a new boot is a crash when the board names a watchdog or a
 * panic, no crash when it names power, and what the developer chose when it names
 * nothing (IOF-26, IOF-153, IOF-154). */
static void test_reboot_after_an_unclean_run(void)
{
    const struct {
        enum iof_posix_reset cause;
        enum iof_posix_unknown unknown;
        bool crash;
    } cases[] = {
        {IOF_POSIX_RESET_WATCHDOG, IOF_POSIX_UNKNOWN_IS_POWER_CUT, true},
        {IOF_POSIX_RESET_PANIC, IOF_POSIX_UNKNOWN_IS_POWER_CUT, true},
        {IOF_POSIX_RESET_POWER_ON, IOF_POSIX_UNKNOWN_IS_CRASH, false},
        {IOF_POSIX_RESET_POWER_ON, IOF_POSIX_UNKNOWN_IS_POWER_CUT, false},
        {IOF_POSIX_RESET_UNKNOWN, IOF_POSIX_UNKNOWN_IS_POWER_CUT, false},
        {IOF_POSIX_RESET_UNKNOWN, IOF_POSIX_UNKNOWN_IS_CRASH, true},
    };
    for (size_t i = 0; i < sizeof cases / sizeof cases[0]; i++) {
        new_device();
        struct iof_posix *p = open_port();
        iof_posix_free(p); /* the power goes, or the kernel stops */
        reboot("boot-2");
        cause = cases[i].cause;
        unknown = cases[i].unknown;
        p = open_port();
        CHECK(cause_asked);
        CHECK(crashed(p) == cases[i].crash);
        iof_posix_free(p);
        forget_device();
    }
}

/* With no cause function at all, and with no readable boot ID, the developer's choice
 * for an unknown end decides. */
static void test_no_cause_function_and_no_boot_id(void)
{
    new_device();
    struct iof_posix *p = open_port();
    iof_posix_free(p);
    reboot("boot-2");
    struct iof_posix_config c = config();
    c.reset_cause = NULL;
    c.unknown_reboot = IOF_POSIX_UNKNOWN_IS_CRASH;
    p = iof_posix_open(&c);
    CHECK(p != NULL && crashed(p));
    iof_posix_shutdown(p);
    iof_posix_free(p);
    forget_device();

    new_device();
    c = config();
    c.boot_id_path = "/nonexistent/boot_id";
    p = iof_posix_open(&c);
    iof_posix_free(p);
    cause = IOF_POSIX_RESET_POWER_ON;
    p = iof_posix_open(&c); /* the run can't be told from an earlier boot's */
    CHECK(p != NULL && !crashed(p) && cause_asked);
    iof_posix_free(p);
    forget_device();
}

/* A run record that can't be read, after an unclean run, is a crash: the port can't tell
 * how the run ended, and off is the safe state (IOF-25, IOF-153). */
static void test_damaged_run_record_is_a_crash(void)
{
    const struct {
        off_t cut_to;
        bool flip_last;
    } damages[] = {{0, false}, {5, false}, {0, true}};
    for (size_t i = 0; i < sizeof damages / sizeof damages[0]; i++) {
        new_device();
        struct iof_posix *p = open_port();
        iof_posix_free(p); /* the run never ended cleanly */
        damage("run.rec", damages[i].cut_to, damages[i].flip_last);
        p = open_port();
        CHECK(crashed(p));
        iof_posix_free(p);
        forget_device();
    }
}

static void test_watchdog_reset_cause(void)
{
    new_device();
    write_text(watchdog_path, "0x20\n");
    CHECK(iof_posix_watchdog_reset_cause(watchdog_path) == IOF_POSIX_RESET_WATCHDOG);
    write_text(watchdog_path, "32\n");
    CHECK(iof_posix_watchdog_reset_cause(watchdog_path) == IOF_POSIX_RESET_WATCHDOG);
    write_text(watchdog_path, "0\n");
    CHECK(iof_posix_watchdog_reset_cause(watchdog_path) == IOF_POSIX_RESET_UNKNOWN);
    write_text(watchdog_path, "0x2\n");
    CHECK(iof_posix_watchdog_reset_cause(watchdog_path) == IOF_POSIX_RESET_UNKNOWN);
    write_text(watchdog_path, "nonsense\n");
    CHECK(iof_posix_watchdog_reset_cause(watchdog_path) == IOF_POSIX_RESET_UNKNOWN);
    CHECK(iof_posix_watchdog_reset_cause("/nonexistent/bootstatus") ==
          IOF_POSIX_RESET_UNKNOWN);
    forget_device();
}

static void test_lock_nests_and_uptime_runs(void)
{
    new_device();
    struct iof_posix *p = open_port();
    const struct iof_platform *pf = iof_posix_platform(p);
    pf->lock(pf->ctx);
    pf->lock(pf->ctx); /* the core may take it again inside a callback */
    pf->unlock(pf->ctx);
    pf->unlock(pf->ctx);
    CHECK(pf->uptime_s(pf->ctx) < 5);
    CHECK(!pf->in_interrupt(pf->ctx));
    iof_posix_free(p);
    forget_device();
}

/* A key that is no point on the curve, and a zero signature, are refused. */
static void test_bad_signature_is_refused(void)
{
    const uint8_t key[65] = {0x04};
    const uint8_t sig[64] = {0};
    const struct iof_part part = {(const uint8_t *)"abc", 3};
    CHECK(iof_posix_verify_p256(NULL, key, &part, 1, sig) != 0);
}

int main(void)
{
    test_incomplete_config_is_refused();
    test_platform_is_valid_and_records_roundtrip();
    test_records_survive_a_restart_of_the_process();
    test_record_limits();
    test_temporary_file_of_a_cut_write_is_dropped();
    test_damaged_record_is_an_error_not_a_missing_record();
    test_kill_during_writes_leaves_a_whole_record();
    test_retained_memory_outlives_the_process();
    test_first_start_is_no_crash();
    test_process_death_is_a_crash();
    test_a_crash_stays_until_handled();
    test_clean_shutdown_is_no_crash();
    test_reboot_after_an_unclean_run();
    test_no_cause_function_and_no_boot_id();
    test_watchdog_reset_cause();
    test_damaged_run_record_is_a_crash();
    test_lock_nests_and_uptime_runs();
    test_bad_signature_is_refused();
    if (failures == 0)
        printf("posix_port_test: all passed\n");
    return failures == 0 ? 0 : 1;
}
