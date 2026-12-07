#include "chip_stm32l476.h"

#include <stdbool.h>
#include <string.h>

#include "iof/iof.h"
#include "stm32l4xx_hal.h"
#include "store_log.h"

/* ---- The store -------------------------------------------------------------------------
 *
 * The log is in store_log.c. Here it sits in eight pages (16 KB) of the second bank,
 * from 0x080F0000, in two halves of four. */

#define STORE_BASE 0x080F0000u
#define PAGE_SIZE FLASH_PAGE_SIZE
#define HALF_PAGES (STORE_HALF_SIZE / PAGE_SIZE)

static int flash_program(void *ctx, uint32_t offset, const uint8_t dword[8])
{
    uint64_t value;

    (void)ctx;
    memcpy(&value, dword, sizeof value);
    return HAL_FLASH_Program(FLASH_TYPEPROGRAM_DOUBLEWORD, STORE_BASE + offset, value) == HAL_OK
               ? 0
               : -1;
}

static int flash_erase(void *ctx, unsigned half)
{
    FLASH_EraseInitTypeDef erase = {
        .TypeErase = FLASH_TYPEERASE_PAGES,
        .Banks = FLASH_BANK_2,
        .Page = (STORE_BASE + half * STORE_HALF_SIZE - FLASH_BASE - FLASH_BANK_SIZE) / PAGE_SIZE,
        .NbPages = HALF_PAGES,
    };
    uint32_t bad;

    (void)ctx;
    return HAL_FLASHEx_Erase(&erase, &bad) == HAL_OK ? 0 : -1;
}

static const struct store_flash flash = {
    .base = (const uint8_t *)STORE_BASE,
    .program = flash_program,
    .erase = flash_erase,
};
static struct store store;

/* The flash is unlocked for one call of the log and locked again after it. */
static void flash_unlock(void)
{
    HAL_FLASH_Unlock();
    __HAL_FLASH_CLEAR_FLAG(FLASH_FLAG_ALL_ERRORS);
}

int stm32l476_store_open(void)
{
    int rc;

    flash_unlock();
    rc = store_open(&store, &flash);
    HAL_FLASH_Lock();
    return rc;
}

static int chip_store_read(void *ctx, uint32_t id, void *buf, size_t cap, size_t *len)
{
    (void)ctx;
    return store_read(&store, id, buf, cap, len);
}

static int chip_store_write(void *ctx, uint32_t id, const void *data, size_t len)
{
    int rc;

    (void)ctx;
    flash_unlock();
    rc = store_write(&store, id, data, len);
    HAL_FLASH_Lock();
    return rc;
}

static int chip_store_delete(void *ctx, uint32_t id)
{
    int rc;

    (void)ctx;
    flash_unlock();
    rc = store_delete(&store, id);
    HAL_FLASH_Lock();
    return rc;
}

/* ---- Signature check --------------------------------------------------------------------
 *
 * ST's HAL has no ECDSA, and this chip has no accelerator. A developer puts a P-256
 * library here, such as p256-m, and checks the SHA-256 of the parts in order. This one
 * refuses every signature, which is safe: no flag set applies, so every flag reads off.
 * A function that returned 0 would turn on every flag any sender names. */
static int verify_p256(void *ctx, const uint8_t *key, const struct iof_part *parts, size_t count,
                       const uint8_t *signature)
{
    (void)ctx;
    (void)key;
    (void)parts;
    (void)count;
    (void)signature;
    return -1;
}

/* ---- Retained memory, reset cause and watchdog --------------------------------------- */

/* SRAM keeps its contents through a watchdog or software reset, and the linker script
 * puts .noinit where the start-up code does not clear it. A power loss leaves it random,
 * which the agent's read marks check for. */
static uint32_t retained[IOF_RETAINED_BYTES(IOF_FLAG_COUNT) / 4] __attribute__((section(".noinit")));

static uint32_t causes;
static bool causes_latched;
static bool feeding = true;
static IWDG_HandleTypeDef iwdg;

void stm32l476_chip_early(void)
{
    causes = 0;
    if (__HAL_RCC_GET_FLAG(RCC_FLAG_BORRST))
        causes |= STM32L476_RESET_BROWNOUT;
    if (__HAL_RCC_GET_FLAG(RCC_FLAG_PINRST))
        causes |= STM32L476_RESET_PIN;
    if (__HAL_RCC_GET_FLAG(RCC_FLAG_SFTRST))
        causes |= STM32L476_RESET_SOFTWARE;
    if (__HAL_RCC_GET_FLAG(RCC_FLAG_IWDGRST) || __HAL_RCC_GET_FLAG(RCC_FLAG_WWDGRST))
        causes |= STM32L476_RESET_WATCHDOG;
    /* The chip's flags add up until cleared, so clear them now: the next start sees only
     * its own reset. */
    __HAL_RCC_CLEAR_RESET_FLAGS();
    causes_latched = true;
}

uint32_t stm32l476_reset_causes(void)
{
    return causes;
}

/* A watchdog reset is a crash, and so is a cause that was never read. */
static bool reset_was_crash(void *ctx)
{
    (void)ctx;
    return !causes_latched || (causes & STM32L476_RESET_WATCHDOG) != 0;
}

/* Nothing to clear: stm32l476_chip_early did. */
static void reset_handled(void *ctx)
{
    (void)ctx;
}

/* The independent watchdog cannot be stopped, so ending the feed resets the device. */
static void watchdog_reset(void *ctx)
{
    (void)ctx;
    feeding = false;
}

static bool in_interrupt(void *ctx)
{
    (void)ctx;
    return __get_IPSR() != 0;
}

void stm32l476_watchdog_start(uint32_t ms)
{
    /* The 32 kHz LSI divided by 32 counts 1 ms per tick. */
    iwdg = (IWDG_HandleTypeDef){.Instance = IWDG,
                                .Init = {.Prescaler = IWDG_PRESCALER_32,
                                         .Window = IWDG_WINDOW_DISABLE,
                                         .Reload = ms}};
    (void)HAL_IWDG_Init(&iwdg);
}

void stm32l476_watchdog_feed(void)
{
    if (feeding)
        (void)HAL_IWDG_Refresh(&iwdg);
}

const struct iof_chip *stm32l476_chip(void)
{
    static const struct iof_chip chip = {
        .store_read = chip_store_read,
        .store_write = chip_store_write,
        .store_delete = chip_store_delete,
        .store_record_max = STORE_RECORD_MAX,
        .verify_p256 = verify_p256,
        .retained = retained,
        .retained_len = sizeof retained,
        .reset_was_crash = reset_was_crash,
        .reset_handled = reset_handled,
        .watchdog_reset = watchdog_reset,
        .in_interrupt = in_interrupt,
    };

    return &chip;
}
