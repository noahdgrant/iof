/* Firmware code that reads the flag the build names as FLAG. */
#include "iof/iof.h"

bool reads_flag(void);

bool reads_flag(void)
{
    return iof_flag_is_on(FLAG);
}
