/* Times one signature check on QEMU's mps2-an386 with SysTick, and prints it through
 * semihosting; see CMakeLists.txt. */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "vector.h"
#include "verify.h"

#define SYSTICK_CSR (*(volatile uint32_t *)0xe000e010u)
#define SYSTICK_RVR (*(volatile uint32_t *)0xe000e014u)
#define SYSTICK_CVR (*(volatile uint32_t *)0xe000e018u)
#define CPACR (*(volatile uint32_t *)0xe000ed88u)
/* The board's processor clock, which SysTick counts. */
#define CLOCK_HZ 25000000u
#define PERIOD 0x1000000u

extern uint32_t __stack, __data_start__, __data_end__, __data_load__;
extern void _start(void);

static volatile uint32_t wraps;

static void tick(void)
{
    wraps++;
}

static void fault(void)
{
    for (;;) {
    }
}

void reset_handler(void)
{
    CPACR |= 0xfu << 20; /* the FPU */
    memcpy(&__data_start__, &__data_load__,
           (size_t)((char *)&__data_end__ - (char *)&__data_start__));
    _start();
}

__attribute__((section(".vectors"), used)) static const uintptr_t vectors[16] = {
    (uintptr_t)&__stack, (uintptr_t)reset_handler, (uintptr_t)fault, (uintptr_t)fault,
    (uintptr_t)fault,    (uintptr_t)fault,         (uintptr_t)fault, 0,
    0,                   0,                        0,                (uintptr_t)fault,
    (uintptr_t)fault,    0,                        (uintptr_t)fault, (uintptr_t)tick};

static uint64_t cycles(void)
{
    uint32_t seen, left;

    do {
        seen = wraps;
        left = SYSTICK_CVR;
    } while (seen != wraps);
    return (uint64_t)seen * PERIOD + (PERIOD - 1u - left);
}

int main(void)
{
    SYSTICK_RVR = PERIOD - 1u;
    SYSTICK_CVR = 0;
    SYSTICK_CSR = 7;
    while (SYSTICK_CVR == 0) { /* until the first reload */
    }
    uint64_t from = cycles();
    int rc = footprint_verify(sample_verify_p256, NULL);
    uint64_t to = cycles();

    if (rc != 0) {
        puts("footprint verify failed");
        exit(1);
    }
    printf("footprint verify_us=%lu\n", (unsigned long)((to - from) / (CLOCK_HZ / 1000000u)));
    exit(0);
}
