/* The POSIX platform layer: the platform interface on a POSIX system such as Linux or
 * NuttX (design: posix v1.2). Records are files in a directory the firmware developer
 * names, retained memory is a file mapped into the process, and signatures are checked
 * with OpenSSL 3 libcrypto, or with mbedTLS 3 where the build defines IOF_POSIX_MBEDTLS. */
#ifndef IOF_POSIX_PORT_H
#define IOF_POSIX_PORT_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "iof/platform.h"

/* What the board says caused the restart that follows an unclean end. */
enum iof_posix_reset {
    IOF_POSIX_RESET_UNKNOWN = 0, /* the board can't say */
    IOF_POSIX_RESET_POWER_ON,    /* power was cut, or the board restarted by request */
    IOF_POSIX_RESET_WATCHDOG,
    IOF_POSIX_RESET_PANIC        /* a kernel panic */
};

/* What a restart that ended a run unclean, with no cause the board can name, counts as.
 * The firmware developer chooses: a cut of power must revert nothing (IOF-26) and a
 * panic must revert (IOF-25), and a board that can't tell them apart can't meet both. */
enum iof_posix_unknown {
    IOF_POSIX_UNKNOWN_UNSET = 0, /* not allowed: iof_posix_open fails */
    IOF_POSIX_UNKNOWN_IS_POWER_CUT,
    IOF_POSIX_UNKNOWN_IS_CRASH
};

struct iof_posix_config {
    /* A directory on storage that survives power cuts, kept for the agent alone. It is
     * made when missing. Holds one file per record and the record of how the last run
     * ended. */
    const char *state_dir;
    /* The file mapped as retained memory. It must survive the death of the process and
     * may lose its contents when the board restarts, so a file on a RAM file system
     * such as /run is right. Made when missing. Not needed with retained_memory. */
    const char *retained_path;
    /* The largest record the store takes, in bytes. */
    size_t record_max;
    /* At least IOF_RETAINED_BYTES(number of declared flags), a multiple of 4. */
    size_t retained_len;
    enum iof_posix_unknown unknown_reboot;
    /* Optional: asks the board why it restarted. Called once, at open, and only when
     * the boot differs from the last run's and the last run ended unclean. */
    enum iof_posix_reset (*reset_cause)(void *ctx);
    void *reset_cause_ctx;
    /* Optional: the file that names the current boot, for a test. Default
     * /proc/sys/kernel/random/boot_id. Ignored when boot_marker_path is set. */
    const char *boot_id_path;
    /* Optional, for a system with no boot ID (NuttX): a file on a RAM file system that
     * the port makes at its first open after a restart of the board and finds again at
     * every open until the next one. It stands in for the boot ID. A path on storage
     * that survives power cuts defeats it: every start then looks like the same boot
     * as the last, which reverts the flags on trial, the safe side. */
    const char *boot_marker_path;
    /* Optional: memory the firmware keeps for the port, in place of the mapped file at
     * retained_path, which is then unused. It must outlive the death of the process
     * (a task on NuttX is not a process) and need not survive a restart of the board,
     * whose power-up garbage the core takes for lost read marks. Aligned to 4 bytes and
     * at least retained_len long. */
    void *retained_memory;
};

struct iof_posix;

/* Opens the store and the retained memory and decides whether the last run ended in a
 * crash (see iof_posix_platform). Returns NULL, with errno set, when the configuration
 * is incomplete (EINVAL) or a file or directory can't be made or read. */
struct iof_posix *iof_posix_open(const struct iof_posix_config *config);

/* Releases the port without saying the run ended cleanly, as the death of the process
 * does. */
void iof_posix_free(struct iof_posix *port);

/* The firmware calls this when it shuts down or restarts on purpose: the next open
 * does not take the end of this run for a crash. Call it after the agent stops being
 * used; it returns 0, or a negative value when the record can't be written. */
int iof_posix_shutdown(struct iof_posix *port);

/* Valid until iof_posix_free. The crash test, reset_was_crash, answers true when:
 *  - the last run was cut short by the death of its process while the board stayed up
 *    (the boot is the same), or
 *  - the board restarted after an unclean run and reset_cause names a watchdog or a
 *    panic, or names nothing and unknown_reboot is IOF_POSIX_UNKNOWN_IS_CRASH, or
 *  - an earlier open decided on a crash and reset_handled was not called since.
 * It answers false for a first start, a clean shutdown and a power cut, and stays so
 * until the next open. reset_handled saves that the crash was handled.
 * `in_interrupt` is always false: a process has no interrupts. */
const struct iof_platform *iof_posix_platform(struct iof_posix *port);

/* Reads /sys/class/watchdog/watchdog0/bootstatus, or the file `ctx` names when it is
 * not NULL, as a reset_cause: a card-reset bit means the watchdog restarted the board,
 * and anything else is unknown. */
enum iof_posix_reset iof_posix_watchdog_reset_cause(void *ctx);

/* ECDSA P-256 with SHA-256 over the parts in order, with OpenSSL or mbedTLS: the platform's
 * verify_p256, also for a platform that replaces other members. `ctx` is unused. */
int iof_posix_verify_p256(void *ctx, const uint8_t *key, const struct iof_part *parts,
                          size_t count, const uint8_t *signature);

#endif
