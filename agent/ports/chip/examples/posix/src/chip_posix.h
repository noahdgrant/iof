/* The chip struct (iof/chip.h) for a computer: what a chip's drivers give on a device, the
 * POSIX port's platform layer (iof/posix_port.h) gives here. */
#ifndef CHIP_POSIX_H
#define CHIP_POSIX_H

#include "iof/chip.h"

/* Fills `chip`. Records are files in `state_dir`, and `retained_path` is the file that
 * stands for the RAM a reset keeps. Call once. Returns 0, or -1 with errno set. */
int chip_posix_open(struct iof_chip *chip, const char *state_dir, const char *retained_path);

#endif
