#include "iof/esp_idf.h"

#include <stdio.h>
#include <stdlib.h>

#include "esp_attr.h"
#include "esp_private/startup_internal.h"
#include "esp_system.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/semphr.h"
#include "nvs.h"
#include "sdkconfig.h"

#include "iof/iof.h"
#include "latch.h"
#include "verify.h"

#ifndef IOF_STORE_RECORD_MAX
#error "Define IOF_STORE_RECORD_MAX, the largest record in bytes (see Kconfig)"
#endif
#ifndef IOF_RETAINED_SIZE
#error "Define IOF_RETAINED_SIZE, the bytes of retained memory (see Kconfig)"
#endif
#if IOF_RETAINED_SIZE % 4 != 0
#error "IOF_RETAINED_SIZE must be a multiple of 4"
#endif

#define NAMESPACE "iof"

/* A software, panic or watchdog reset keeps these; a power-on leaves them undefined. A
 * chip with no RTC memory, such as the ESP32-C2, has RTC_NOINIT_ATTR empty, which would
 * clear them at each start, so they go in RAM the startup code leaves alone. */
#if CONFIG_SOC_RTC_FAST_MEM_SUPPORTED || CONFIG_SOC_RTC_SLOW_MEM_SUPPORTED
#define KEPT_ATTR RTC_NOINIT_ATTR
#else
#define KEPT_ATTR __NOINIT_ATTR
#endif

#define CRASH_PENDING 0x63726173u
#define CRASH_KEY "crash"

static KEPT_ATTR uint32_t iof_retained[IOF_RETAINED_SIZE / 4];
static KEPT_ATTR uint32_t crash_pending;

static nvs_handle_t nvs;

/* NVS keys are at most 15 characters: "r" and the record number in hex. */
static void key_of(uint32_t id, char key[10])
{
    (void)snprintf(key, 10, "r%08lx", (unsigned long)id);
}

static int store_read(void *ctx, uint32_t id, void *buf, size_t cap, size_t *len)
{
    char key[10];
    size_t size = 0;
    esp_err_t rc;

    (void)ctx;
    key_of(id, key);
    rc = nvs_get_blob(nvs, key, NULL, &size);
    if (rc == ESP_ERR_NVS_NOT_FOUND)
        return IOF_ERR_NOT_FOUND;
    if (rc != ESP_OK || size > cap)
        return -1;
    rc = nvs_get_blob(nvs, key, buf, &size);
    if (rc != ESP_OK)
        return -1;
    *len = size;
    return 0;
}

static int store_write(void *ctx, uint32_t id, const void *data, size_t len)
{
    char key[10];

    (void)ctx;
    key_of(id, key);
    if (len > IOF_STORE_RECORD_MAX || nvs_set_blob(nvs, key, data, len) != ESP_OK)
        return -1;
    return nvs_commit(nvs) == ESP_OK ? 0 : -1;
}

static int store_delete(void *ctx, uint32_t id)
{
    char key[10];
    esp_err_t rc;

    (void)ctx;
    key_of(id, key);
    rc = nvs_erase_key(nvs, key);
    if (rc != ESP_OK && rc != ESP_ERR_NVS_NOT_FOUND)
        return -1;
    return nvs_commit(nvs) == ESP_OK ? 0 : -1;
}

/* A reason the firmware's restart or the power explains is not a crash. Everything else
 * is, including a reason ESP-IDF can't name: off is the safe state. */
void iof_esp_idf_latch_crash(void)
{
    switch (esp_reset_reason()) {
    case ESP_RST_POWERON:
        crash_pending = 0;
        break;
    case ESP_RST_BROWNOUT:
    case ESP_RST_EXT:
    case ESP_RST_SW:
    case ESP_RST_DEEPSLEEP:
        break;
    default:
        crash_pending = CRASH_PENDING;
        break;
    }
}

/* Before app_main, and after the constructors, one of which reads the reset reason. */
ESP_SYSTEM_INIT_FN(iof_latch_crash, SECONDARY, BIT(0), 100)
{
    iof_esp_idf_latch_crash();
    return ESP_OK;
}

/* Copies an unhandled crash to NVS, or takes one from it: RAM does not outlive a power
 * cut, nor deep sleep on a chip with no RTC memory. */
static int keep_crash(void)
{
    uint8_t kept;
    esp_err_t rc = nvs_get_u8(nvs, CRASH_KEY, &kept);

    if (rc == ESP_OK) {
        crash_pending = CRASH_PENDING;
        return 0;
    }
    if (rc != ESP_ERR_NVS_NOT_FOUND)
        return -1;
    if (crash_pending != CRASH_PENDING)
        return 0;
    return nvs_set_u8(nvs, CRASH_KEY, 1) == ESP_OK && nvs_commit(nvs) == ESP_OK ? 0 : -1;
}

static bool reset_was_crash(void *ctx)
{
    (void)ctx;
    return crash_pending == CRASH_PENDING;
}

/* Should NVS fail to forget it, the next start reports the crash again, which can only
 * revert a flag. */
static void reset_handled(void *ctx)
{
    (void)ctx;
    crash_pending = 0;
    if (nvs_erase_key(nvs, CRASH_KEY) == ESP_OK)
        (void)nvs_commit(nvs);
}

/* Called with interrupts off. abort ends in the panic handler, which records the panic
 * reason and reboots. */
static void watchdog_reset(void *ctx)
{
    (void)ctx;
    abort();
}

static bool in_interrupt(void *ctx)
{
    (void)ctx;
    return xPortInIsrContext() != 0;
}

int iof_esp_idf_chip(struct iof_chip *chip)
{
    if (chip == NULL)
        return IOF_ERR_CONFIG;
    if (nvs_open(NAMESPACE, NVS_READWRITE, &nvs) != ESP_OK || keep_crash() != 0)
        return IOF_ERR_STORE;
    *chip = (struct iof_chip){
        .store_read = store_read,
        .store_write = store_write,
        .store_delete = store_delete,
        .store_record_max = IOF_STORE_RECORD_MAX,
        .verify_p256 = iof_esp_idf_verify_p256,
        .retained = iof_retained,
        .retained_len = sizeof iof_retained,
        .reset_was_crash = reset_was_crash,
        .reset_handled = reset_handled,
        .watchdog_reset = watchdog_reset,
        .in_interrupt = in_interrupt,
    };
    return 0;
}

static StaticSemaphore_t lock_storage;
static SemaphoreHandle_t lock_handle;

static void lock(void *ctx)
{
    (void)ctx;
    (void)xSemaphoreTakeRecursive(lock_handle, portMAX_DELAY);
}

static void unlock(void *ctx)
{
    (void)ctx;
    (void)xSemaphoreGiveRecursive(lock_handle);
}

/* esp_timer's 64-bit microsecond count does not wrap in the life of a device. */
static uint32_t uptime_s(void *ctx)
{
    (void)ctx;
    return (uint32_t)(esp_timer_get_time() / 1000000);
}

int iof_esp_idf_platform(const struct iof_chip *chip, struct iof_platform *platform)
{
    static const struct iof_chip_os os = {lock, unlock, uptime_s};

    if (iof_chip_platform(chip, &os, platform) != 0)
        return IOF_ERR_CONFIG;
    lock_handle = xSemaphoreCreateRecursiveMutexStatic(&lock_storage);
    return 0;
}
