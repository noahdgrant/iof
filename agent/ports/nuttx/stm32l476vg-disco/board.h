/* The firmware's board glue for the STM32L476 Discovery kit (board.c). */
#ifndef IOF_BOARD_H
#define IOF_BOARD_H

#include <stddef.h>
#include <stdint.h>

#include "iof/posix_port.h"

struct iof_board_cause {
    enum iof_posix_reset cause;
    const char *name; /* what the board's flags say, for the console */
};

/* The cause of the reset that started this boot, read once from RCC_CSR and the mark an
 * assertion leaves in SRAM2; both are cleared. Call it once per boot. */
struct iof_board_cause iof_board_take_reset_cause(void);

/* Where the agent keeps its state, on a littlefs, and its boot marker, on a tmpfs. */
#define IOF_BOARD_STATE_DIR "/mnt/iof/agent"
#define IOF_BOARD_BOOT_MARKER "/tmp/iof-boot"

/* Mounts the file systems of the two paths above, once per boot. Returns NULL, or the
 * step that failed, with errno set. */
const char *iof_board_mount_storage(void);

/* `len` bytes of SRAM2 the chip keeps through a reset, for the agent's retained memory. */
uint32_t *iof_board_retained_memory(size_t len);

#endif
