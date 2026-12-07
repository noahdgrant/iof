#include "esp_stub.h"

#include <string.h>

#include "esp_timer.h"
#include "freertos/semphr.h"
#include "nvs.h"

static struct blob {
    char key[16];
    uint8_t data[512];
    size_t len;
} blobs[16];
static size_t blob_total;
static esp_reset_reason_t reason;
static int64_t now_us;
static int in_isr;
static const char *failing;
static int depth;
static StaticSemaphore_t *mutex;

void stub_reset(void)
{
    memset(blobs, 0, sizeof blobs);
    blob_total = 0;
    reason = ESP_RST_POWERON;
    now_us = 0;
    in_isr = 0;
    failing = NULL;
}
void stub_set_reset_reason(esp_reset_reason_t r) { reason = r; }
void stub_set_time_us(int64_t us) { now_us = us; }
void stub_set_in_isr(int v) { in_isr = v; }
void stub_fail_next(const char *call) { failing = call; }
size_t stub_blob_count(void) { return blob_total; }
int stub_lock_depth(void) { return depth; }

static int fails(const char *call)
{
    int hit = failing != NULL && strcmp(failing, call) == 0;
    if (hit)
        failing = NULL;
    return hit;
}

static struct blob *find(const char *key)
{
    for (size_t i = 0; i < blob_total; i++)
        if (strcmp(blobs[i].key, key) == 0)
            return &blobs[i];
    return NULL;
}

esp_reset_reason_t esp_reset_reason(void) { return reason; }
int64_t esp_timer_get_time(void) { return now_us; }
int xPortInIsrContext(void) { return in_isr; }

esp_err_t nvs_open(const char *name, nvs_open_mode_t mode, nvs_handle_t *out)
{
    if (fails("open") || strcmp(name, "iof") != 0 || mode != NVS_READWRITE)
        return ESP_FAIL;
    *out = 1;
    return ESP_OK;
}

esp_err_t nvs_get_blob(nvs_handle_t h, const char *key, void *out, size_t *len)
{
    struct blob *b;
    (void)h;
    if (fails("get"))
        return ESP_FAIL;
    if (strlen(key) > 15)
        return ESP_ERR_NVS_KEY_TOO_LONG;
    b = find(key);
    if (b == NULL)
        return ESP_ERR_NVS_NOT_FOUND;
    if (out == NULL) {
        *len = b->len;
        return ESP_OK;
    }
    if (*len < b->len)
        return ESP_ERR_NVS_INVALID_LENGTH;
    memcpy(out, b->data, b->len);
    *len = b->len;
    return ESP_OK;
}

esp_err_t nvs_set_blob(nvs_handle_t h, const char *key, const void *value, size_t len)
{
    struct blob *b;
    (void)h;
    if (fails("set"))
        return ESP_FAIL;
    if (strlen(key) > 15)
        return ESP_ERR_NVS_KEY_TOO_LONG;
    b = find(key);
    if (b == NULL) {
        b = &blobs[blob_total++];
        strcpy(b->key, key);
    }
    memcpy(b->data, value, len);
    b->len = len;
    return ESP_OK;
}

esp_err_t nvs_get_u8(nvs_handle_t h, const char *key, uint8_t *out)
{
    size_t len = sizeof *out;
    return nvs_get_blob(h, key, out, &len);
}

esp_err_t nvs_set_u8(nvs_handle_t h, const char *key, uint8_t value)
{
    return nvs_set_blob(h, key, &value, sizeof value);
}

esp_err_t nvs_erase_key(nvs_handle_t h, const char *key)
{
    struct blob *b;
    (void)h;
    if (fails("erase"))
        return ESP_FAIL;
    b = find(key);
    if (b == NULL)
        return ESP_ERR_NVS_NOT_FOUND;
    *b = blobs[--blob_total];
    return ESP_OK;
}

esp_err_t nvs_commit(nvs_handle_t h)
{
    (void)h;
    return fails("commit") ? ESP_FAIL : ESP_OK;
}

SemaphoreHandle_t xSemaphoreCreateRecursiveMutexStatic(StaticSemaphore_t *storage)
{
    mutex = storage;
    depth = 0;
    return storage;
}
int xSemaphoreTakeRecursive(SemaphoreHandle_t h, uint32_t ticks)
{
    (void)ticks;
    if (h != mutex)
        return 0;
    depth++;
    return pdTRUE;
}
int xSemaphoreGiveRecursive(SemaphoreHandle_t h)
{
    if (h != mutex || depth == 0)
        return 0;
    depth--;
    return pdTRUE;
}
