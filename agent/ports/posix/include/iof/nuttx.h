/* The POSIX platform layer's NuttX part (design: posix v1.2): the board's reset cause
 * from NuttX's boardctl. Builds only on NuttX, with CONFIG_BOARDCTL_RESET_CAUSE. */
#ifndef IOF_NUTTX_H
#define IOF_NUTTX_H

#include "iof/posix_port.h"

/* A reset_cause for iof_posix_config, from boardctl(BOARDIOC_RESET_CAUSE), which the
 * board's board_reset_cause() answers. A watchdog reset is IOF_POSIX_RESET_WATCHDOG; a
 * software reset that says it followed an assert or a panic is IOF_POSIX_RESET_PANIC; a
 * power-on, brown-out, pin or low-power reset, and a software reset the firmware asked
 * for, are IOF_POSIX_RESET_POWER_ON. Anything else, a board that does not answer
 * included, is IOF_POSIX_RESET_UNKNOWN. `ctx` is unused. */
enum iof_posix_reset iof_nuttx_reset_cause(void *ctx);

#endif
