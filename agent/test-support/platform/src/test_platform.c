#include "iof/test_platform.h"

#include "iof/posix_port.h"

#include <stdlib.h>
#include <string.h>

struct record {
    uint32_t id;
    uint8_t *data;
    size_t len;
};

struct iof_test_platform {
    struct iof_platform platform;
    struct record *records;
    size_t count;
    uint32_t uptime_s;
    bool signature_valid;
    bool crashed;
    bool cut;
    unsigned writes_until_cut; /* 0 = no cut scheduled */
    bool cut_completes;
    unsigned lock_depth;
};

static struct record *find(struct iof_test_platform *l, uint32_t id)
{
    for (size_t i = 0; i < l->count; i++)
        if (l->records[i].id == id)
            return &l->records[i];
    return NULL;
}

static int put(struct iof_test_platform *l, uint32_t id, const void *data, size_t len)
{
    struct record *r = find(l, id);
    uint8_t *copy = malloc(len > 0 ? len : 1);
    if (copy == NULL)
        return -1;
    if (len > 0)
        memcpy(copy, data, len);
    if (r == NULL) {
        struct record *grown = realloc(l->records, (l->count + 1) * sizeof *grown);
        if (grown == NULL) {
            free(copy);
            return -1;
        }
        l->records = grown;
        r = &l->records[l->count++];
        r->id = id;
        r->data = NULL;
    }
    free(r->data);
    r->data = copy;
    r->len = len;
    return 0;
}

static void drop(struct iof_test_platform *l, uint32_t id)
{
    struct record *r = find(l, id);
    if (r == NULL)
        return;
    free(r->data);
    *r = l->records[--l->count];
}

/* Counts a write toward the scheduled cut. Returns true when this write is the cut. */
static bool reaches_cut(struct iof_test_platform *l)
{
    if (l->writes_until_cut == 0)
        return false;
    if (--l->writes_until_cut > 0)
        return false;
    l->cut = true;
    return true;
}

static int store_read(void *ctx, uint32_t id, void *buf, size_t cap, size_t *len)
{
    struct iof_test_platform *l = ctx;
    if (l->cut)
        return -1;
    struct record *r = find(l, id);
    if (r == NULL)
        return IOF_ERR_NOT_FOUND;
    if (r->len > cap)
        return -1;
    memcpy(buf, r->data, r->len);
    *len = r->len;
    return 0;
}

static int store_write(void *ctx, uint32_t id, const void *data, size_t len)
{
    struct iof_test_platform *l = ctx;
    if (l->cut || len > l->platform.store_record_max)
        return -1;
    if (reaches_cut(l)) {
        if (l->cut_completes)
            (void)put(l, id, data, len);
        return -1;
    }
    return put(l, id, data, len);
}

static int store_delete(void *ctx, uint32_t id)
{
    struct iof_test_platform *l = ctx;
    if (l->cut)
        return -1;
    if (reaches_cut(l)) {
        if (l->cut_completes)
            drop(l, id);
        return -1;
    }
    drop(l, id);
    return 0;
}

static int verify_p256(void *ctx, const uint8_t *key, const struct iof_part *parts,
                       size_t count, const uint8_t *signature)
{
    struct iof_test_platform *l = ctx;
    if (!l->signature_valid)
        return -1;
    return iof_posix_verify_p256(NULL, key, parts, count, signature);
}

static bool reset_was_crash(void *ctx) { return ((struct iof_test_platform *)ctx)->crashed; }
static void reset_handled(void *ctx) { ((struct iof_test_platform *)ctx)->crashed = false; }
static uint32_t uptime_s(void *ctx) { return ((struct iof_test_platform *)ctx)->uptime_s; }
static void lock(void *ctx) { ((struct iof_test_platform *)ctx)->lock_depth++; }
/* A test runs no interrupts; one that needs a read in an interrupt replaces this. */
static bool in_interrupt(void *ctx)
{
    (void)ctx;
    return false;
}
static void unlock(void *ctx)
{
    struct iof_test_platform *l = ctx;
    if (l->lock_depth > 0)
        l->lock_depth--;
}

struct iof_test_platform *iof_test_platform_new(size_t record_max, size_t retained_len)
{
    if (record_max == 0 || retained_len == 0)
        return NULL;
    struct iof_test_platform *l = calloc(1, sizeof *l);
    if (l == NULL)
        return NULL;
    void *retained = calloc(1, retained_len);
    if (retained == NULL) {
        free(l);
        return NULL;
    }
    l->signature_valid = true;
    l->platform = (struct iof_platform){
        .ctx = l,
        .store_read = store_read,
        .store_write = store_write,
        .store_delete = store_delete,
        .store_record_max = record_max,
        .verify_p256 = verify_p256,
        .retained = retained,
        .retained_len = retained_len,
        .reset_was_crash = reset_was_crash,
        .reset_handled = reset_handled,
        .uptime_s = uptime_s,
        .lock = lock,
        .unlock = unlock,
        .in_interrupt = in_interrupt,
    };
    return l;
}

void iof_test_platform_free(struct iof_test_platform *l)
{
    if (l == NULL)
        return;
    for (size_t i = 0; i < l->count; i++)
        free(l->records[i].data);
    free(l->records);
    free(l->platform.retained);
    free(l);
}

const struct iof_platform *iof_test_platform_interface(struct iof_test_platform *l) { return &l->platform; }
void iof_test_platform_set_uptime_s(struct iof_test_platform *l, uint32_t s) { l->uptime_s = s; }
void iof_test_platform_set_signature_valid(struct iof_test_platform *l, bool v) { l->signature_valid = v; }

void iof_test_platform_cut_power_at_write(struct iof_test_platform *l, unsigned n, bool completes)
{
    l->writes_until_cut = n;
    l->cut_completes = completes;
}

bool iof_test_platform_power_is_cut(const struct iof_test_platform *l) { return l->cut; }

static void restart(struct iof_test_platform *l)
{
    l->cut = false;
    l->writes_until_cut = 0;
    l->uptime_s = 0;
    l->lock_depth = 0;
}

void iof_test_platform_power_on(struct iof_test_platform *l)
{
    restart(l);
    memset(l->platform.retained, 0, l->platform.retained_len);
    l->crashed = false;
}

void iof_test_platform_crash(struct iof_test_platform *l)
{
    restart(l);
    l->crashed = true;
}

unsigned iof_test_platform_lock_depth(const struct iof_test_platform *l) { return l->lock_depth; }
