/* The firmware scripts/footprint.sh measures on a chip struct layer; see CMakeLists.txt.
 * It is built to be measured, not run on a board. */
#include "stm32l4xx_hal.h"

#ifdef IOF_OS_FREERTOS
#include "FreeRTOS.h"
#include "task.h"
#elif defined(IOF_OS_THREADX)
#include "tx_api.h"
#endif

#ifdef IOF_AGENT
#include "agent.h"
#include "chip_stm32l476.h"
#include "verify.h"
#ifdef IOF_OS_FREERTOS
#include "iof/freertos.h"
#elif defined(IOF_OS_THREADX)
#include "iof/threadx.h"
#else
#include "iof/baremetal.h"
#endif

static void run_agent(void)
{
    static struct iof_chip chip;

    stm32l476_chip_early();
    chip = *stm32l476_chip();
    chip.verify_p256 = sample_verify_p256;
    if (stm32l476_store_open() != 0)
        return;
    stm32l476_watchdog_start(10000);
    stm32l476_watchdog_feed();
#ifdef IOF_OS_FREERTOS
    (void)iof_freertos_platform(&chip, &platform);
#elif defined(IOF_OS_THREADX)
    (void)iof_threadx_platform(&chip, &platform);
#else
    (void)iof_baremetal_platform(&chip, &platform);
#endif
    use_agent();
#if !defined(IOF_OS_FREERTOS) && !defined(IOF_OS_THREADX)
    (void)iof_baremetal_deliver(message, sizeof message);
    iof_baremetal_poll(HAL_GetTick());
#endif
}
#endif

static volatile int ran;

static void body(void)
{
#ifdef IOF_AGENT
    run_agent();
    ran = iof_flag_is_on(IOF_FLAG_EXAMPLE);
#else
    ran = 1;
#endif
}

#ifdef IOF_OS_FREERTOS
static StaticTask_t task;
static StackType_t stack[1024];

void app_fatal(void)
{
#ifdef IOF_AGENT
    iof_freertos_record_fatal();
#endif
    for (;;) {
    }
}

void vApplicationStackOverflowHook(TaskHandle_t handle, char *name)
{
    (void)handle;
    (void)name;
    app_fatal();
}

static void app_task(void *arg)
{
    (void)arg;
    body();
    vTaskSuspend(NULL);
}
#elif defined(IOF_OS_THREADX)
static TX_THREAD thread;
static UCHAR stack[4096];

static void app_thread(ULONG arg)
{
    (void)arg;
    body();
}

void tx_application_define(void *first_unused_memory)
{
    (void)first_unused_memory;
    (void)tx_thread_create(&thread, "app", app_thread, 0, stack, sizeof stack, 8, 8,
                           TX_NO_TIME_SLICE, TX_AUTO_START);
}
#else
void SysTick_Handler(void)
{
    HAL_IncTick();
}
#endif

int main(void)
{
    HAL_Init();
    SystemCoreClockUpdate();
#ifdef IOF_OS_FREERTOS
    (void)xTaskCreateStatic(app_task, "app", sizeof stack / sizeof stack[0], NULL, 1, stack, &task);
    vTaskStartScheduler();
#elif defined(IOF_OS_THREADX)
    tx_kernel_enter();
#else
    body();
#endif
    for (;;) {
    }
}
