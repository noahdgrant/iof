/* The STM32L476's struct iof_chip, filled in with ST's HAL (design: platforms v1;
 * IOF-149, IOF-150). This is the worked example of the chip struct: a firmware developer
 * copies it and changes what their chip needs. */
#ifndef CHIP_STM32L476_H
#define CHIP_STM32L476_H

#include <stdint.h>

#include "iof/chip.h"

/* The reset causes, as the bits of stm32l476_reset_causes. */
#define STM32L476_RESET_BROWNOUT (1u << 0) /* also set by a power-on reset */
#define STM32L476_RESET_PIN (1u << 1)
#define STM32L476_RESET_SOFTWARE (1u << 2)
#define STM32L476_RESET_WATCHDOG (1u << 3)

/* Latches the reset cause and clears the chip's reset flags. Call first in main, before
 * anything else reads them. Without it, reset_was_crash reports a crash: off is the safe state. */
void stm32l476_chip_early(void);

/* The chip's struct for the agent. The store is 16 KB of the second flash bank, from 0x080F0000;
 * verify_p256 refuses every signature, so a flag set never applies until the developer
 * puts their own check there. */
const struct iof_chip *stm32l476_chip(void);

/* Opens the store, erasing and starting it fresh when it holds nothing of ours. Call
 * once the HAL's tick counts, as its flash timeouts need it: under a kernel, once the
 * kernel runs. Returns 0. */
int stm32l476_store_open(void);

/* The causes of the reset this start followed, as STM32L476_RESET_ bits. */
uint32_t stm32l476_reset_causes(void);

/* Starts the independent watchdog with a period of `ms` milliseconds. It cannot be
 * stopped. */
void stm32l476_watchdog_start(uint32_t ms);

/* Feeds the watchdog, unless watchdog_reset has stopped the feed. */
void stm32l476_watchdog_feed(void);

#endif
