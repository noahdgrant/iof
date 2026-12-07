/* Linux and NuttX both give the POSIX 2008 calls and CLOCK_BOOTTIME; C99 mode hides them. */
#define _GNU_SOURCE

#include "iof/posix_port.h"

#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>

/* Signatures are checked with OpenSSL 3, or with mbedTLS 3 when the build defines
 * IOF_POSIX_MBEDTLS, as it does on NuttX (design: posix v1.2). */
#ifdef IOF_POSIX_MBEDTLS
#include <mbedtls/bignum.h>
#include <mbedtls/ecdsa.h>
#include <mbedtls/ecp.h>
#include <mbedtls/sha256.h>
#else
#include <openssl/bn.h>
#include <openssl/core_names.h>
#include <openssl/ecdsa.h>
#include <openssl/evp.h>
#include <openssl/params.h>
#endif

/* Time the board has been on, suspend included, where the system has the clock. */
#ifdef CLOCK_BOOTTIME
#define UPTIME_CLOCK CLOCK_BOOTTIME
#else
#define UPTIME_CLOCK CLOCK_MONOTONIC
#endif
#define DEFAULT_BOOT_ID "/proc/sys/kernel/random/boot_id"
#define DEFAULT_WATCHDOG "/sys/class/watchdog/watchdog0/bootstatus"
#define WDIOF_CARDRESET 0x20
#define RUN_NAME "run"
#define BOOT_ID_MAX 64

/* A file holds a 12-byte header, then the record: "IOF1", its length and the CRC-32 of
 * the record, so a torn or damaged file is never read as a record. */
#define HEADER_LEN 12
static const char magic[4] = {'I', 'O', 'F', '1'};

enum { IO_FAILED = -1, IO_MISSING = -2 };

struct iof_posix {
    struct iof_platform platform;
    char *dir;
    char boot_id[BOOT_ID_MAX];
    void *map;
    bool map_owned; /* mapped by the port, not the firmware's */
    bool crash;
    time_t start_s;
    pthread_mutex_t mutex;
};

static uint32_t crc32(const uint8_t *data, size_t len)
{
    uint32_t crc = 0xffffffffu;
    for (size_t i = 0; i < len; i++) {
        crc ^= data[i];
        for (int bit = 0; bit < 8; bit++)
            crc = (crc >> 1) ^ (0xedb88320u & (0u - (crc & 1u)));
    }
    return ~crc;
}

static void put_u32(uint8_t *out, uint32_t v)
{
    for (int i = 0; i < 4; i++)
        out[i] = (uint8_t)(v >> (8 * i));
}

static uint32_t get_u32(const uint8_t *in)
{
    return (uint32_t)in[0] | (uint32_t)in[1] << 8 | (uint32_t)in[2] << 16 |
           (uint32_t)in[3] << 24;
}

static char *path_of(const struct iof_posix *p, const char *name, const char *suffix)
{
    size_t n = strlen(p->dir) + strlen(name) + strlen(suffix) + 2;
    char *path = malloc(n);
    if (path != NULL)
        snprintf(path, n, "%s/%s%s", p->dir, name, suffix);
    return path;
}

static bool write_all(int fd, const void *data, size_t len)
{
    const uint8_t *bytes = data;
    while (len > 0) {
        ssize_t n = write(fd, bytes, len);
        if (n < 0 && errno == EINTR)
            continue;
        if (n <= 0)
            return false;
        bytes += n;
        len -= (size_t)n;
    }
    return true;
}

static int sync_dir(const char *dir)
{
    int fd = open(dir, O_RDONLY | O_DIRECTORY);
    if (fd < 0)
        return -1;
    int rc = fsync(fd);
    close(fd);
    return rc;
}

/* Writes the file whole or not at all: to a temporary name, flushed, then renamed over
 * the old file, then the directory is flushed. A cut before the rename leaves the old
 * file; the temporary one is removed at the next open. */
static int record_file_put(struct iof_posix *p, const char *name, const void *data, size_t len)
{
    char *tmp = path_of(p, name, ".tmp"), *final = path_of(p, name, ".rec");
    int rc = -1;
    uint8_t header[HEADER_LEN];
    memcpy(header, magic, 4);
    put_u32(header + 4, (uint32_t)len);
    put_u32(header + 8, crc32(data, len));
    if (tmp != NULL && final != NULL) {
        int fd = open(tmp, O_WRONLY | O_CREAT | O_TRUNC, 0600);
        if (fd >= 0) {
            bool ok = write_all(fd, header, sizeof header) && write_all(fd, data, len) &&
                      fsync(fd) == 0;
            ok = close(fd) == 0 && ok;
            if (ok && rename(tmp, final) == 0 && sync_dir(p->dir) == 0)
                rc = 0;
            else
                (void)unlink(tmp);
        }
    }
    free(tmp);
    free(final);
    return rc;
}

/* Reads the record into `buf`. Returns 0, IO_MISSING when there is no file, else
 * IO_FAILED: a damaged file, or a record longer than `cap`. */
static int record_file_get(struct iof_posix *p, const char *name, void *buf, size_t cap,
                    size_t *len)
{
    char *path = path_of(p, name, ".rec");
    if (path == NULL)
        return IO_FAILED;
    int fd = open(path, O_RDONLY);
    free(path);
    if (fd < 0)
        return errno == ENOENT ? IO_MISSING : IO_FAILED;
    uint8_t header[HEADER_LEN];
    int rc = IO_FAILED;
    ssize_t got = read(fd, header, sizeof header);
    if (got == (ssize_t)sizeof header && memcmp(header, magic, 4) == 0) {
        size_t n = get_u32(header + 4);
        struct stat st;
        if (n <= cap && fstat(fd, &st) == 0 && (size_t)st.st_size == HEADER_LEN + n) {
            size_t done = 0;
            while (done < n) {
                ssize_t r = read(fd, (uint8_t *)buf + done, n - done);
                if (r < 0 && errno == EINTR)
                    continue;
                if (r <= 0)
                    break;
                done += (size_t)r;
            }
            if (done == n && crc32(buf, n) == get_u32(header + 8)) {
                *len = n;
                rc = 0;
            }
        }
    }
    close(fd);
    return rc;
}

static void record_name(uint32_t id, char name[16])
{
    snprintf(name, 16, "r%08x", (unsigned)id);
}

static int store_read(void *ctx, uint32_t id, void *buf, size_t cap, size_t *len)
{
    char name[16];
    record_name(id, name);
    int rc = record_file_get(ctx, name, buf, cap, len);
    return rc == IO_MISSING ? IOF_ERR_NOT_FOUND : rc;
}

static int store_write(void *ctx, uint32_t id, const void *data, size_t len)
{
    struct iof_posix *p = ctx;
    char name[16];
    if (len > p->platform.store_record_max)
        return -1;
    record_name(id, name);
    return record_file_put(p, name, data, len);
}

static int store_delete(void *ctx, uint32_t id)
{
    struct iof_posix *p = ctx;
    char name[16];
    record_name(id, name);
    char *path = path_of(p, name, ".rec");
    if (path == NULL)
        return -1;
    int rc = unlink(path);
    free(path);
    if (rc != 0 && errno != ENOENT)
        return -1;
    return sync_dir(p->dir) == 0 ? 0 : -1;
}

#ifdef IOF_POSIX_MBEDTLS
int iof_posix_verify_p256(void *ctx, const uint8_t *key, const struct iof_part *parts,
                          size_t count, const uint8_t *signature)
{
    (void)ctx;
    mbedtls_ecp_group grp;
    mbedtls_ecp_point q;
    mbedtls_mpi r, s;
    mbedtls_sha256_context sha;
    unsigned char hash[32];
    mbedtls_ecp_group_init(&grp);
    mbedtls_ecp_point_init(&q);
    mbedtls_mpi_init(&r);
    mbedtls_mpi_init(&s);
    mbedtls_sha256_init(&sha);
    /* Reading the point checks that it is on the curve. */
    int ok = mbedtls_ecp_group_load(&grp, MBEDTLS_ECP_DP_SECP256R1) == 0 &&
             mbedtls_ecp_point_read_binary(&grp, &q, key, 65) == 0 &&
             mbedtls_mpi_read_binary(&r, signature, 32) == 0 &&
             mbedtls_mpi_read_binary(&s, signature + 32, 32) == 0 &&
             mbedtls_sha256_starts(&sha, 0) == 0;
    for (size_t i = 0; ok && i < count; i++)
        ok = mbedtls_sha256_update(&sha, parts[i].data, parts[i].len) == 0;
    ok = ok && mbedtls_sha256_finish(&sha, hash) == 0 &&
         mbedtls_ecdsa_verify(&grp, hash, sizeof hash, &q, &r, &s) == 0;
    mbedtls_sha256_free(&sha);
    mbedtls_mpi_free(&s);
    mbedtls_mpi_free(&r);
    mbedtls_ecp_point_free(&q);
    mbedtls_ecp_group_free(&grp);
    return ok ? 0 : -1;
}

#else
/* The P-256 public key at `point`, 65 bytes uncompressed, or NULL. */
static EVP_PKEY *p256_key(const uint8_t *point)
{
    OSSL_PARAM params[] = {
        OSSL_PARAM_construct_utf8_string(OSSL_PKEY_PARAM_GROUP_NAME, "prime256v1", 0),
        OSSL_PARAM_construct_octet_string(OSSL_PKEY_PARAM_PUB_KEY, (void *)point, 65),
        OSSL_PARAM_construct_end(),
    };
    EVP_PKEY_CTX *ctx = EVP_PKEY_CTX_new_from_name(NULL, "EC", NULL);
    EVP_PKEY *key = NULL;
    if (ctx == NULL || EVP_PKEY_fromdata_init(ctx) != 1 ||
        EVP_PKEY_fromdata(ctx, &key, EVP_PKEY_PUBLIC_KEY, params) != 1)
        key = NULL;
    EVP_PKEY_CTX_free(ctx);
    return key;
}

/* The 64-byte r || s signature as DER, in `der`. Returns its length, or 0. */
static int der_signature(const uint8_t *signature, unsigned char der[80])
{
    ECDSA_SIG *sig = ECDSA_SIG_new();
    BIGNUM *r = BN_bin2bn(signature, 32, NULL), *s = BN_bin2bn(signature + 32, 32, NULL);
    int len = 0;
    if (sig != NULL && r != NULL && s != NULL && ECDSA_SIG_set0(sig, r, s) == 1) {
        r = s = NULL; /* owned by sig */
        unsigned char *out = der;
        len = i2d_ECDSA_SIG(sig, &out);
    }
    BN_free(r);
    BN_free(s);
    ECDSA_SIG_free(sig);
    return len > 0 ? len : 0;
}

int iof_posix_verify_p256(void *ctx, const uint8_t *key, const struct iof_part *parts,
                          size_t count, const uint8_t *signature)
{
    (void)ctx;
    unsigned char der[80];
    int der_len = der_signature(signature, der);
    EVP_PKEY *pkey = p256_key(key);
    EVP_MD_CTX *md = EVP_MD_CTX_new();
    int ok = der_len > 0 && pkey != NULL && md != NULL &&
             EVP_DigestVerifyInit(md, NULL, EVP_sha256(), NULL, pkey) == 1;
    for (size_t i = 0; ok && i < count; i++)
        ok = EVP_DigestVerifyUpdate(md, parts[i].data, parts[i].len) == 1;
    ok = ok && EVP_DigestVerifyFinal(md, der, (size_t)der_len) == 1;
    EVP_MD_CTX_free(md);
    EVP_PKEY_free(pkey);
    return ok ? 0 : -1;
}

#endif

enum iof_posix_reset iof_posix_watchdog_reset_cause(void *ctx)
{
    FILE *f = fopen(ctx != NULL ? (const char *)ctx : DEFAULT_WATCHDOG, "r");
    unsigned long status = 0;
    int read = f != NULL ? fscanf(f, "%li", (long *)&status) : 0;
    if (f != NULL)
        fclose(f);
    return read == 1 && (status & WDIOF_CARDRESET) ? IOF_POSIX_RESET_WATCHDOG
                                                   : IOF_POSIX_RESET_UNKNOWN;
}

/* The run record is "<state> <boot id>". */
enum { RUNNING, CRASHED, CLEAN };
static const char *const state_text[] = {"running", "crashed", "clean"};

static int run_put(struct iof_posix *p, int state)
{
    char text[BOOT_ID_MAX + 16];
    int n = snprintf(text, sizeof text, "%s %s", state_text[state], p->boot_id);
    return record_file_put(p, RUN_NAME, text, (size_t)n);
}

/* The run record as it was found at open: record_file_get's result and "<state> <boot id>". */
struct last_run {
    int rc;
    char text[BOOT_ID_MAX + 16];
};

static void read_last_run(struct iof_posix *p, struct last_run *last)
{
    size_t len = 0;
    last->rc = record_file_get(p, RUN_NAME, last->text, sizeof last->text - 1, &len);
    last->text[last->rc == 0 ? len : 0] = '\0';
}

/* The boot ID of the run the record names, "" when it names none. */
static const char *last_boot_id(const struct last_run *last)
{
    const char *id = last->rc == 0 ? strchr(last->text, ' ') : NULL;
    return id != NULL ? id + 1 : "";
}

/* Whether the last run, as its record says, ended in a crash. */
static bool last_run_crashed(struct iof_posix *p, const struct iof_posix_config *c,
                             const struct last_run *last)
{
    const char *text = last->text;
    if (last->rc == IO_MISSING)
        return false; /* a first start */
    if (last->rc != 0)
        return true; /* a damaged record: off is the safe state */
    if (strncmp(text, state_text[CLEAN], strlen(state_text[CLEAN])) == 0)
        return false;
    if (strncmp(text, state_text[CRASHED], strlen(state_text[CRASHED])) == 0)
        return true;
    if (p->boot_id[0] != '\0' && strcmp(last_boot_id(last), p->boot_id) == 0)
        return true; /* the process died and the board stayed up */
    enum iof_posix_reset cause =
        c->reset_cause != NULL ? c->reset_cause(c->reset_cause_ctx) : IOF_POSIX_RESET_UNKNOWN;
    if (cause == IOF_POSIX_RESET_WATCHDOG || cause == IOF_POSIX_RESET_PANIC)
        return true;
    if (cause == IOF_POSIX_RESET_POWER_ON)
        return false;
    return c->unknown_reboot == IOF_POSIX_UNKNOWN_IS_CRASH;
}

static void read_boot_id(struct iof_posix *p, const char *path)
{
    p->boot_id[0] = '\0';
    FILE *f = fopen(path, "r");
    if (f == NULL)
        return;
    if (fgets(p->boot_id, sizeof p->boot_id, f) == NULL)
        p->boot_id[0] = '\0';
    fclose(f);
    p->boot_id[strcspn(p->boot_id, "\r\n")] = '\0';
}

/* Names the boot with a marker file, for a system with no boot ID. A marker found is
 * this boot's. With none, this is the first open since the board restarted: the boot is
 * named "m" and one more than the number in the last run's record, which only ever has
 * to differ from it, and the marker is made. A marker that can't be made leaves the boot
 * unnamed, which counts as another boot. */
static void read_boot_marker(struct iof_posix *p, const char *path,
                             const struct last_run *last)
{
    read_boot_id(p, path);
    if (p->boot_id[0] != '\0')
        return;
    const char *previous = last_boot_id(last);
    unsigned long n = previous[0] == 'm' ? strtoul(previous + 1, NULL, 10) : 0;
    char id[BOOT_ID_MAX];
    int len = snprintf(id, sizeof id, "m%lu", n + 1);
    FILE *f = fopen(path, "w");
    if (f == NULL)
        return;
    bool ok = fwrite(id, 1, (size_t)len, f) == (size_t)len;
    ok = fclose(f) == 0 && ok;
    if (ok)
        memcpy(p->boot_id, id, (size_t)len + 1);
    else
        (void)unlink(path);
}

/* Removes the temporary files that a cut of power during a write left. */
static void remove_stale(struct iof_posix *p)
{
    DIR *d = opendir(p->dir);
    if (d == NULL)
        return;
    struct dirent *e;
    while ((e = readdir(d)) != NULL) {
        size_t n = strlen(e->d_name);
        if (n > 4 && strcmp(e->d_name + n - 4, ".tmp") == 0) {
            char *path = path_of(p, e->d_name, "");
            if (path != NULL)
                (void)unlink(path);
            free(path);
        }
    }
    closedir(d);
}

static void *map_retained(const char *path, size_t len)
{
    int fd = open(path, O_RDWR | O_CREAT, 0600);
    if (fd < 0)
        return NULL;
    struct stat st;
    void *map = NULL;
    /* A file of another size is not ours to trust: it is made new and zeroed. */
    if (fstat(fd, &st) == 0 && ((size_t)st.st_size == len || ftruncate(fd, 0) == 0) &&
        ftruncate(fd, (off_t)len) == 0) {
        map = mmap(NULL, len, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
        if (map == MAP_FAILED)
            map = NULL;
    }
    close(fd);
    return map;
}

static bool reset_was_crash(void *ctx) { return ((struct iof_posix *)ctx)->crash; }

static void reset_handled(void *ctx)
{
    struct iof_posix *p = ctx;
    /* When the record can't be written, the crash is handled again at the next open,
     * which is safe: it reverts only what is on trial. */
    if (p->crash && run_put(p, RUNNING) == 0)
        p->crash = false;
}

static uint32_t uptime_s(void *ctx)
{
    struct timespec now;
    if (clock_gettime(UPTIME_CLOCK, &now) != 0)
        return 0;
    time_t start = ((struct iof_posix *)ctx)->start_s;
    return now.tv_sec > start ? (uint32_t)(now.tv_sec - start) : 0;
}

static void lock(void *ctx) { pthread_mutex_lock(&((struct iof_posix *)ctx)->mutex); }
static void unlock(void *ctx) { pthread_mutex_unlock(&((struct iof_posix *)ctx)->mutex); }

static bool in_interrupt(void *ctx)
{
    (void)ctx;
    return false;
}

struct iof_posix *iof_posix_open(const struct iof_posix_config *c)
{
    if (c == NULL || c->state_dir == NULL ||
        (c->retained_path == NULL && c->retained_memory == NULL) || c->record_max == 0 || c->retained_len == 0 || c->retained_len % 4 != 0 ||
        c->unknown_reboot == IOF_POSIX_UNKNOWN_UNSET ||
        c->unknown_reboot > IOF_POSIX_UNKNOWN_IS_CRASH ||
        (uintptr_t)c->retained_memory % sizeof(uint32_t) != 0) {
        errno = EINVAL;
        return NULL;
    }
    struct iof_posix *p = calloc(1, sizeof *p);
    if (p == NULL)
        return NULL;
    p->dir = strdup(c->state_dir);
    if (p->dir == NULL)
        goto fail;
    if (mkdir(p->dir, 0700) != 0 && errno != EEXIST)
        goto fail;
    pthread_mutexattr_t attr;
    pthread_mutexattr_init(&attr);
    pthread_mutexattr_settype(&attr, PTHREAD_MUTEX_RECURSIVE);
    int rc = pthread_mutex_init(&p->mutex, &attr);
    pthread_mutexattr_destroy(&attr);
    if (rc != 0)
        goto fail_mutex;
    p->map = c->retained_memory != NULL ? c->retained_memory
                                        : map_retained(c->retained_path, c->retained_len);
    if (p->map == NULL)
        goto fail_map;
    p->map_owned = c->retained_memory == NULL;
    struct timespec now;
    clock_gettime(UPTIME_CLOCK, &now);
    p->start_s = now.tv_sec;
    remove_stale(p);
    struct last_run last;
    read_last_run(p, &last);
    if (c->boot_marker_path != NULL)
        read_boot_marker(p, c->boot_marker_path, &last);
    else
        read_boot_id(p, c->boot_id_path != NULL ? c->boot_id_path : DEFAULT_BOOT_ID);
    p->crash = last_run_crashed(p, c, &last);
    /* A crash stays on record until it is handled, so a start that ends before that
     * (or a restart of the board) does not lose it. */
    if (run_put(p, p->crash ? CRASHED : RUNNING) != 0)
        goto fail_run;
    p->platform = (struct iof_platform){
        .ctx = p,
        .store_read = store_read,
        .store_write = store_write,
        .store_delete = store_delete,
        .store_record_max = c->record_max,
        .verify_p256 = iof_posix_verify_p256,
        .retained = p->map,
        .retained_len = c->retained_len,
        .reset_was_crash = reset_was_crash,
        .reset_handled = reset_handled,
        .uptime_s = uptime_s,
        .lock = lock,
        .unlock = unlock,
        .in_interrupt = in_interrupt,
    };
    return p;
fail_run:
    if (p->map_owned)
        munmap(p->map, c->retained_len);
fail_map:
    pthread_mutex_destroy(&p->mutex);
fail_mutex:
fail:
    {
        int saved = errno;
        free(p->dir);
        free(p);
        errno = saved;
    }
    return NULL;
}

void iof_posix_free(struct iof_posix *p)
{
    if (p == NULL)
        return;
    if (p->map_owned)
        munmap(p->map, p->platform.retained_len);
    pthread_mutex_destroy(&p->mutex);
    free(p->dir);
    free(p);
}

int iof_posix_shutdown(struct iof_posix *p) { return run_put(p, CLEAN); }

const struct iof_platform *iof_posix_platform(struct iof_posix *p) { return &p->platform; }
