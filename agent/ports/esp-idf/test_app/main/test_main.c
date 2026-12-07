/* The agent on a real ESP-IDF (design: esp-idf v1; IOF-61), run on QEMU by
 * scripts/check-esp-idf.sh and on a board the same way. Flag sets signed with the shared
 * test key 1 (protocol/vectors/keys) reach the agent through the FreeRTOS transport, on
 * NVS, mbedTLS and RTC memory. One run is six boots, each ended the way the next stage
 * needs; a stage number in NVS says which boot this is, since it must outlive a power cut:
 *   0  the layer's store, signature check and platform; set 10 turns three flags on trial,
 *      the firmware reads two and confirms one; then abort
 *   1  after the panic: esp_restart before the layer or the agent starts
 *   2  after that restart, with the panic not yet handled: the flag read on trial is
 *      reverted, the unread and the confirmed ones are on (IOF-25, IOF-27). Set 11 retries
 *      it; read it; then a hang that the task watchdog ends
 *   3  after the watchdog: both flags read on trial are reverted. Set 12 retries one; read
 *      it; then esp_restart
 *   4  after the restart: nothing reverted. Prints CUT THE POWER and waits
 *   5  after the power cut: nothing reverted, and the trial goes on (IOF-26). Done.
 * The last line printed is TEST PASSED or TEST FAILED. To run it again on a board, erase
 * the flash first. */
#include <stdio.h>
#include <string.h>

#include "esp_system.h"
#include "esp_task_wdt.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/semphr.h"
#include "freertos/task.h"
#include "nvs.h"
#include "nvs_flash.h"

#include "iof/esp_idf.h"
#include "iof/freertos.h"
#include "iof/iof.h"

#define STAGES 6

static const uint8_t key[65] = {
    0x04,0x2c,0x13,0xf9,0xb0,0x70,0xe4,0x30,
    0xaa,0x83,0x15,0xfd,0x79,0x41,0xb5,0xdf,
    0xb4,0x7f,0x93,0xa6,0xfa,0x9f,0xb5,0x86,
    0x69,0x9b,0xd7,0x97,0x48,0xed,0xfb,0x0f,
    0x4f,0x2a,0x56,0xf3,0x3e,0xe9,0x9f,0x43,
    0xd4,0x34,0xbd,0x39,0x36,0x6b,0x1c,0xa4,
    0x95,0x7c,0xf3,0x24,0xc5,0x69,0xf5,0x18,
    0x35,0x2c,0x32,0x41,0xf7,0xd8,0xcc,0x7c,
    0xcf,
};
static const uint8_t signature[64] = {
    0x6e,0x1a,0x86,0x67,0x98,0xf4,0x8d,0x2b,
    0xc2,0xc3,0x7a,0x2b,0xa7,0x21,0xbc,0x2c,
    0xaa,0x13,0xcf,0x78,0xa5,0x26,0xcd,0xbc,
    0x81,0xf1,0x9b,0x57,0x52,0xab,0x01,0x0f,
    0x66,0xb8,0x86,0x06,0x0e,0x8f,0xde,0x43,
    0xbb,0x6e,0x5b,0x64,0xc7,0xd6,0xb3,0xc9,
    0x58,0x72,0x1f,0x70,0x15,0x90,0x9a,0x86,
    0x3f,0x6f,0x1b,0x83,0x22,0xd9,0x1d,0xf0,
};
static const uint8_t other_key[65] = {
    0x04, 0xd8, 0xcd, 0x12, 0xea, 0x5c, 0x67, 0xf2,
    0xf8, 0xa0, 0x0c, 0x11, 0x24, 0x89, 0x3e, 0xdc,
    0xfa, 0x67, 0x54, 0xc4, 0xd6, 0xce, 0xde, 0x6b,
    0xe1, 0x3b, 0xdf, 0x22, 0x95, 0xc8, 0x10, 0xa9,
    0x7f, 0xa5, 0xa8, 0x9d, 0x2d, 0x2a, 0x36, 0x0c,
    0x0c, 0xa9, 0xa4, 0xd6, 0xc7, 0xc9, 0xed, 0x4b,
    0x28, 0xd3, 0xe1, 0x99, 0xd6, 0x62, 0x7f, 0x2e,
    0x69, 0x6d, 0x68, 0x9c, 0x31, 0x0a, 0x5b, 0x0f,
    0x48,
};

/* Shared test key 1's public point. */
static const uint8_t agent_key[] = {
    0x04, 0xe7, 0x0b, 0x71, 0xe4, 0x6e, 0xdd, 0x08, 0x00, 0x67, 0x8c, 0xc8,
    0x40, 0xfb, 0xbc, 0x00, 0xc8, 0xb6, 0x6a, 0x25, 0xc5, 0x75, 0x82, 0xb8,
    0xb1, 0x89, 0x12, 0x53, 0x89, 0x2f, 0x9e, 0x67, 0xfb, 0x59, 0x9c, 0x3e,
    0xce, 0x49, 0xe5, 0x50, 0x0d, 0xcb, 0x55, 0xbd, 0x40, 0xa8, 0xad, 0x62,
    0x69, 0xa4, 0x13, 0x6e, 0xd9, 0xb9, 0x5f, 0x38, 0x1e, 0x81, 0xb3, 0x4a,
    0xc7, 0x96, 0x98, 0x15, 0xcd,
};

/* Signed with OpenSSL for device "esp32-test": set 10 lists the three flags; sets 11 and
 * 12 list them too, retrying read-live's revert 1 and revert 2. */
static const uint8_t set_10[] = {
    0xd2, 0x84, 0x46, 0xa2, 0x01, 0x28, 0x04, 0x41, 0x01, 0xa0, 0x58, 0x42,
    0xa5, 0x00, 0x82, 0x01, 0x00, 0x01, 0x6a, 0x65, 0x73, 0x70, 0x33, 0x32,
    0x2d, 0x74, 0x65, 0x73, 0x74, 0x02, 0x0a, 0x03, 0x83, 0xa1, 0x00, 0x69,
    0x72, 0x65, 0x61, 0x64, 0x2d, 0x6c, 0x69, 0x76, 0x65, 0xa1, 0x00, 0x6b,
    0x75, 0x6e, 0x72, 0x65, 0x61, 0x64, 0x2d, 0x6c, 0x69, 0x76, 0x65, 0xa1,
    0x00, 0x6e, 0x63, 0x6f, 0x6e, 0x66, 0x69, 0x72, 0x6d, 0x65, 0x64, 0x2d,
    0x6c, 0x69, 0x76, 0x65, 0x04, 0x80, 0x58, 0x40, 0xc5, 0xd9, 0xa9, 0x15,
    0xf3, 0x3e, 0x9e, 0xd1, 0xed, 0x42, 0xb2, 0x65, 0xae, 0xbc, 0x26, 0x58,
    0x9a, 0x70, 0x00, 0x07, 0xcf, 0x6a, 0x02, 0x45, 0xa1, 0x1d, 0x12, 0xab,
    0xdd, 0x85, 0xdc, 0xcc, 0x1f, 0x5b, 0x0e, 0xb3, 0xbb, 0x4d, 0x01, 0x73,
    0xfe, 0x47, 0xf2, 0xa8, 0x1c, 0x31, 0x1d, 0xa7, 0xec, 0xd3, 0x85, 0xb3,
    0x94, 0xc0, 0x1c, 0x54, 0xd3, 0xf8, 0x34, 0x71, 0x8d, 0xc6, 0x66, 0xd4,
};
static const uint8_t set_11[] = {
    0xd2, 0x84, 0x46, 0xa2, 0x01, 0x28, 0x04, 0x41, 0x01, 0xa0, 0x58, 0x44,
    0xa5, 0x00, 0x82, 0x01, 0x00, 0x01, 0x6a, 0x65, 0x73, 0x70, 0x33, 0x32,
    0x2d, 0x74, 0x65, 0x73, 0x74, 0x02, 0x0b, 0x03, 0x83, 0xa2, 0x00, 0x69,
    0x72, 0x65, 0x61, 0x64, 0x2d, 0x6c, 0x69, 0x76, 0x65, 0x02, 0x01, 0xa1,
    0x00, 0x6b, 0x75, 0x6e, 0x72, 0x65, 0x61, 0x64, 0x2d, 0x6c, 0x69, 0x76,
    0x65, 0xa1, 0x00, 0x6e, 0x63, 0x6f, 0x6e, 0x66, 0x69, 0x72, 0x6d, 0x65,
    0x64, 0x2d, 0x6c, 0x69, 0x76, 0x65, 0x04, 0x80, 0x58, 0x40, 0x0a, 0xf2,
    0xf9, 0x1d, 0x65, 0x9a, 0x01, 0x14, 0x8b, 0xbf, 0xd0, 0x59, 0xe1, 0x90,
    0x36, 0x30, 0xbb, 0x5c, 0xeb, 0xab, 0x32, 0x97, 0xcf, 0xb0, 0x02, 0x9e,
    0x09, 0x08, 0xcd, 0x47, 0x44, 0x3d, 0x03, 0x25, 0x0a, 0x00, 0xcc, 0xdd,
    0x18, 0x93, 0x0c, 0xf4, 0x35, 0x83, 0x0f, 0xfb, 0x33, 0xe2, 0x32, 0x12,
    0xfd, 0x23, 0xa5, 0x64, 0xb4, 0xb6, 0xe6, 0xd5, 0x5a, 0xb5, 0x02, 0x47,
    0x9d, 0x07,
};
static const uint8_t set_12[] = {
    0xd2, 0x84, 0x46, 0xa2, 0x01, 0x28, 0x04, 0x41, 0x01, 0xa0, 0x58, 0x44,
    0xa5, 0x00, 0x82, 0x01, 0x00, 0x01, 0x6a, 0x65, 0x73, 0x70, 0x33, 0x32,
    0x2d, 0x74, 0x65, 0x73, 0x74, 0x02, 0x0c, 0x03, 0x83, 0xa2, 0x00, 0x69,
    0x72, 0x65, 0x61, 0x64, 0x2d, 0x6c, 0x69, 0x76, 0x65, 0x02, 0x02, 0xa1,
    0x00, 0x6b, 0x75, 0x6e, 0x72, 0x65, 0x61, 0x64, 0x2d, 0x6c, 0x69, 0x76,
    0x65, 0xa1, 0x00, 0x6e, 0x63, 0x6f, 0x6e, 0x66, 0x69, 0x72, 0x6d, 0x65,
    0x64, 0x2d, 0x6c, 0x69, 0x76, 0x65, 0x04, 0x80, 0x58, 0x40, 0x90, 0x7b,
    0x5b, 0xbe, 0xac, 0xf1, 0xe5, 0x74, 0xa4, 0x2e, 0x92, 0x4a, 0x1b, 0x86,
    0x6e, 0x36, 0xa6, 0xd5, 0xbd, 0xee, 0xf4, 0x31, 0xc4, 0x4e, 0x86, 0xdf,
    0x66, 0x66, 0xfc, 0xc8, 0x7b, 0x46, 0x37, 0x6c, 0x9f, 0xf5, 0xc2, 0xe8,
    0x94, 0x47, 0x69, 0x3c, 0x57, 0xa5, 0x99, 0x8d, 0x75, 0x09, 0x64, 0x94,
    0x42, 0xb1, 0x97, 0xc8, 0x38, 0x7d, 0x5e, 0x08, 0x77, 0xb1, 0x73, 0x64,
    0x2a, 0xef,
};

static int checks;
static void fail(const char *what, int line)
{
    printf("check failed at line %d: %s\n", line, what);
    printf("TEST FAILED\n");
    for (;;) {
        vTaskDelay(pdMS_TO_TICKS(1000));
    }
}
#define CHECK(cond)             \
    do {                        \
        checks++;               \
        if (!(cond))            \
            fail(#cond, __LINE__); \
    } while (0)

/* Given when the agent has something to report, which it has after each set. */
static StaticSemaphore_t ready_storage;
static SemaphoreHandle_t ready;
static size_t sent_len;

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag, (void)reason;
}
void iof_app_report_ready(void)
{
    (void)xSemaphoreGive(ready);
}

static int send_report(void *ctx, const uint8_t *report, size_t len)
{
    (void)ctx, (void)report;
    sent_len = len;
    return 0;
}

static const struct iof_freertos_link link_to_server = {NULL, send_report};

static struct iof_chip chip;
static struct iof_platform platform;

static void store_tests(void)
{
    uint8_t out[16];
    size_t len = 0;

    CHECK(chip.store_read(chip.ctx, 1, out, sizeof out, &len) == IOF_ERR_NOT_FOUND);
    CHECK(chip.store_write(chip.ctx, 1, "flag set", 8) == 0);
    CHECK(chip.store_read(chip.ctx, 1, out, sizeof out, &len) == 0 && len == 8 &&
          memcmp(out, "flag set", 8) == 0);
    CHECK(chip.store_write(chip.ctx, 1, "new", 3) == 0);
    CHECK(chip.store_read(chip.ctx, 1, out, sizeof out, &len) == 0 && len == 3);
    CHECK(chip.store_read(chip.ctx, 1, out, 2, &len) != 0);
    CHECK(chip.store_read(chip.ctx, 1, out, 2, &len) != IOF_ERR_NOT_FOUND);
    CHECK(chip.store_write(chip.ctx, 0xfffffff0u, "kept", 4) == 0);
    CHECK(chip.store_delete(chip.ctx, 1) == 0);
    CHECK(chip.store_read(chip.ctx, 1, out, sizeof out, &len) == IOF_ERR_NOT_FOUND);
}

static void store_kept_tests(void)
{
    uint8_t out[16];
    size_t len = 0;

    CHECK(chip.store_read(chip.ctx, 0xfffffff0u, out, sizeof out, &len) == 0 && len == 4 &&
          memcmp(out, "kept", 4) == 0);
}

/* The signature check, with literal values made by another implementation. */
static void signature_tests(void)
{
    const char *whole = "iof flag set, in two parts";
    struct iof_part one[] = {{(const uint8_t *)whole, strlen(whole)}};
    struct iof_part two[] = {{(const uint8_t *)whole, 13}, {(const uint8_t *)whole + 13, 13}};
    uint8_t altered[26];
    uint8_t bad[64];
    struct iof_part changed[] = {{altered, sizeof altered}};

    CHECK(chip.verify_p256(chip.ctx, key, one, 1, signature) == 0);
    CHECK(chip.verify_p256(chip.ctx, key, two, 2, signature) == 0);
    memcpy(altered, whole, sizeof altered);
    altered[0] ^= 1;
    CHECK(chip.verify_p256(chip.ctx, key, changed, 1, signature) != 0);
    memcpy(bad, signature, sizeof bad);
    bad[40] ^= 1;
    CHECK(chip.verify_p256(chip.ctx, key, one, 1, bad) != 0);
    CHECK(chip.verify_p256(chip.ctx, other_key, one, 1, signature) != 0);
    memset(bad, 0, sizeof bad);
    CHECK(chip.verify_p256(chip.ctx, key, one, 1, bad) != 0);
}

static void platform_tests(void)
{
    CHECK(iof_platform_valid(&platform));
    CHECK(((uintptr_t)platform.retained & 3) == 0);
    platform.lock(platform.ctx);
    platform.lock(platform.ctx);
    platform.unlock(platform.ctx);
    platform.unlock(platform.ctx);
    CHECK(platform.uptime_s(platform.ctx) < 60);
    CHECK(!platform.in_interrupt(platform.ctx));
}

/* Starts the agent and its transport, as a firmware does at each boot. */
static void start_agent(void)
{
    static const struct iof_key keys[] = {{1, agent_key}};
    static const struct iof_config config = {
        .platform = &platform,
        .device_id = "esp32-test",
        .firmware_version = "1.0.0",
        .hardware_revision = "esp32",
        .keys = keys,
        .key_count = 1,
    };

    CHECK(iof_init(&config) == 0);
    CHECK(iof_freertos_transport_start(tskIDLE_PRIORITY + 2, &link_to_server) == 0);
}

/* Delivers a set through the transport and waits until its task has applied it; the
 * timeout only ends a test that would hang. */
static void deliver(const uint8_t *set, size_t len)
{
    (void)xSemaphoreTake(ready, 0);
    CHECK(iof_freertos_deliver(set, len) == 0);
    CHECK(xSemaphoreTake(ready, pdMS_TO_TICKS(60000)) == pdTRUE);
}

static void done(const char *what)
{
    printf("%s ok, %d checks so far\n", what, checks);
}

static void hang(void)
{
    /* The task watchdog resets the device (CONFIG_ESP_TASK_WDT_PANIC) if this task does
     * not feed it. */
    esp_task_wdt_add(NULL);
    for (;;) {
    }
}

static nvs_handle_t test_nvs;

static void save_stage(uint32_t stage)
{
    CHECK(nvs_set_u32(test_nvs, "stage", stage) == ESP_OK);
    CHECK(nvs_commit(test_nvs) == ESP_OK);
}

/* The stage this boot is. A device with no run under way, or with a finished one, starts
 * from an erased partition, which is the test's own. */
static uint32_t open_stage(void)
{
    uint32_t stage = STAGES;

    if (nvs_flash_init() == ESP_OK && nvs_open("iof_test", NVS_READWRITE, &test_nvs) == ESP_OK)
        (void)nvs_get_u32(test_nvs, "stage", &stage);
    if (stage < STAGES)
        return stage;
    (void)nvs_flash_deinit();
    CHECK(nvs_flash_erase() == ESP_OK);
    CHECK(nvs_flash_init() == ESP_OK);
    CHECK(nvs_open("iof_test", NVS_READWRITE, &test_nvs) == ESP_OK);
    save_stage(0);
    return 0;
}

void app_main(void)
{
    uint32_t stage;

    ready = xSemaphoreCreateBinaryStatic(&ready_storage);
    stage = open_stage();
    if (stage == 1) {
        CHECK(esp_reset_reason() == ESP_RST_PANIC);
        save_stage(2);
        esp_restart();
    }
    CHECK(iof_esp_idf_chip(&chip) == 0);
    CHECK(iof_esp_idf_platform(&chip, &platform) == 0);
    printf("stage %u, reset reason %d\n", (unsigned)stage, (int)esp_reset_reason());

    switch (stage) {
    case 0:
        CHECK(!chip.reset_was_crash(chip.ctx));
        store_tests();
        done("store");
        signature_tests();
        done("signature");
        platform_tests();
        done("platform");
        start_agent();
        /* IOF-2: no flag set has been applied. */
        CHECK(!iof_flag_is_on(IOF_FLAG_READ_LIVE));
        deliver(set_10, sizeof set_10);
        CHECK(iof_flag_is_on(IOF_FLAG_READ_LIVE));
        CHECK(iof_flag_is_on(IOF_FLAG_CONFIRMED_LIVE));
        iof_flag_confirm(IOF_FLAG_CONFIRMED_LIVE);
        CHECK(iof_freertos_report_send() == 0 && sent_len > 0);
        done("flag set");
        save_stage(1);
        abort();
    case 2:
        CHECK(esp_reset_reason() == ESP_RST_SW);
        CHECK(chip.reset_was_crash(chip.ctx));
        store_kept_tests();
        start_agent();
        CHECK(!iof_flag_is_on(IOF_FLAG_READ_LIVE));
        CHECK(iof_flag_is_on(IOF_FLAG_UNREAD_LIVE));
        CHECK(iof_flag_is_on(IOF_FLAG_CONFIRMED_LIVE));
        deliver(set_11, sizeof set_11);
        CHECK(iof_flag_is_on(IOF_FLAG_READ_LIVE));
        done("after panic");
        save_stage(3);
        hang();
    case 3:
        CHECK(esp_reset_reason() == ESP_RST_TASK_WDT);
        CHECK(chip.reset_was_crash(chip.ctx));
        store_kept_tests();
        start_agent();
        CHECK(!iof_flag_is_on(IOF_FLAG_READ_LIVE));
        CHECK(!iof_flag_is_on(IOF_FLAG_UNREAD_LIVE));
        CHECK(iof_flag_is_on(IOF_FLAG_CONFIRMED_LIVE));
        deliver(set_12, sizeof set_12);
        CHECK(iof_flag_is_on(IOF_FLAG_READ_LIVE));
        done("after watchdog");
        save_stage(4);
        esp_restart();
    case 4:
        CHECK(esp_reset_reason() == ESP_RST_SW);
        CHECK(!chip.reset_was_crash(chip.ctx));
        store_kept_tests();
        start_agent();
        CHECK(iof_flag_is_on(IOF_FLAG_READ_LIVE));
        CHECK(!iof_flag_is_on(IOF_FLAG_UNREAD_LIVE));
        CHECK(iof_flag_is_on(IOF_FLAG_CONFIRMED_LIVE));
        done("after restart");
        save_stage(5);
        printf("CUT THE POWER\n");
        break;
    case 5:
        CHECK(esp_reset_reason() == ESP_RST_POWERON);
        CHECK(!chip.reset_was_crash(chip.ctx));
        store_kept_tests();
        start_agent();
        CHECK(iof_flag_is_on(IOF_FLAG_READ_LIVE));
        CHECK(iof_flag_is_on(IOF_FLAG_CONFIRMED_LIVE));
        /* Still on trial: a failure reverts it. */
        iof_flag_fail(IOF_FLAG_READ_LIVE);
        CHECK(!iof_flag_is_on(IOF_FLAG_READ_LIVE));
        done("after power cut");
        save_stage(STAGES);
        printf("TEST PASSED\n");
        break;
    default:
        CHECK(!"a stage the test does not have");
    }
}
