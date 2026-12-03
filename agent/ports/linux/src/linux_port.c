#include "iof/linux_port.h"

#include <stdlib.h>
#include <string.h>

#include <openssl/bn.h>
#include <openssl/core_names.h>
#include <openssl/ecdsa.h>
#include <openssl/evp.h>
#include <openssl/params.h>

struct record {
    uint32_t id;
    uint8_t *data;
    size_t len;
};

struct iof_linux {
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

static struct record *find(struct iof_linux *l, uint32_t id)
{
    for (size_t i = 0; i < l->count; i++)
        if (l->records[i].id == id)
            return &l->records[i];
    return NULL;
}

static int put(struct iof_linux *l, uint32_t id, const void *data, size_t len)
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

static void drop(struct iof_linux *l, uint32_t id)
{
    struct record *r = find(l, id);
    if (r == NULL)
        return;
    free(r->data);
    *r = l->records[--l->count];
}

/* Counts a write toward the scheduled cut. Returns true when this write is the cut. */
static bool reaches_cut(struct iof_linux *l)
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
    struct iof_linux *l = ctx;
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
    struct iof_linux *l = ctx;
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
    struct iof_linux *l = ctx;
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

static int verify_p256(void *ctx, const uint8_t *key, const struct iof_part *parts,
                       size_t count, const uint8_t *signature)
{
    struct iof_linux *l = ctx;
    if (!l->signature_valid)
        return -1;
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

static bool reset_was_crash(void *ctx) { return ((struct iof_linux *)ctx)->crashed; }
static void reset_handled(void *ctx) { ((struct iof_linux *)ctx)->crashed = false; }
static uint32_t uptime_s(void *ctx) { return ((struct iof_linux *)ctx)->uptime_s; }
static void lock(void *ctx) { ((struct iof_linux *)ctx)->lock_depth++; }
/* A test runs no interrupts; one that needs a read in an interrupt replaces this. */
static bool in_interrupt(void *ctx)
{
    (void)ctx;
    return false;
}
static void unlock(void *ctx)
{
    struct iof_linux *l = ctx;
    if (l->lock_depth > 0)
        l->lock_depth--;
}

struct iof_linux *iof_linux_new(size_t record_max, size_t retained_len)
{
    if (record_max == 0 || retained_len == 0)
        return NULL;
    struct iof_linux *l = calloc(1, sizeof *l);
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

void iof_linux_free(struct iof_linux *l)
{
    if (l == NULL)
        return;
    for (size_t i = 0; i < l->count; i++)
        free(l->records[i].data);
    free(l->records);
    free(l->platform.retained);
    free(l);
}

const struct iof_platform *iof_linux_platform(struct iof_linux *l) { return &l->platform; }
void iof_linux_set_uptime_s(struct iof_linux *l, uint32_t s) { l->uptime_s = s; }
void iof_linux_set_signature_valid(struct iof_linux *l, bool v) { l->signature_valid = v; }

void iof_linux_cut_power_at_write(struct iof_linux *l, unsigned n, bool completes)
{
    l->writes_until_cut = n;
    l->cut_completes = completes;
}

bool iof_linux_power_is_cut(const struct iof_linux *l) { return l->cut; }

static void restart(struct iof_linux *l)
{
    l->cut = false;
    l->writes_until_cut = 0;
    l->uptime_s = 0;
    l->lock_depth = 0;
}

void iof_linux_power_on(struct iof_linux *l)
{
    restart(l);
    memset(l->platform.retained, 0, l->platform.retained_len);
    l->crashed = false;
}

void iof_linux_crash(struct iof_linux *l)
{
    restart(l);
    l->crashed = true;
}

unsigned iof_linux_lock_depth(const struct iof_linux *l) { return l->lock_depth; }
