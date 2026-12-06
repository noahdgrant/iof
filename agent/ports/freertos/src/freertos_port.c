#include "iof/freertos.h"

#include "FreeRTOS.h"
#include "semphr.h"
#include "task.h"

#include "ticks.h"

static StaticSemaphore_t lock_storage;
static SemaphoreHandle_t lock_handle;
static struct iof_ticks ticks;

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

static uint32_t uptime_s(void *ctx)
{
    (void)ctx;
    taskENTER_CRITICAL();
    uint64_t t = iof_ticks_extend(&ticks, xTaskGetTickCount(), 8 * sizeof(TickType_t));
    taskEXIT_CRITICAL();
    return (uint32_t)(t / configTICK_RATE_HZ);
}

int iof_freertos_platform(const struct iof_chip *chip, struct iof_platform *platform)
{
    static const struct iof_chip_os os = {lock, unlock, uptime_s};
    int rc = iof_chip_platform(chip, &os, platform);

    if (rc != 0)
        return IOF_ERR_CONFIG;
    lock_handle = xSemaphoreCreateRecursiveMutexStatic(&lock_storage);
    ticks = (struct iof_ticks){0, 0};
    return 0;
}

void iof_freertos_record_fatal(void)
{
    taskDISABLE_INTERRUPTS();
    iof_chip_watchdog_reset();
    for (;;) {
    }
}
