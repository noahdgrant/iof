#include "iof/platform.h"

bool iof_platform_valid(const struct iof_platform *p)
{
    return p != NULL && p->store_read != NULL && p->store_write != NULL &&
           p->store_delete != NULL && p->store_record_max > 0 &&
           p->verify_p256 != NULL && p->retained != NULL && p->retained_len > 0 &&
           p->reset_was_crash != NULL && p->reset_handled != NULL &&
           p->uptime_s != NULL && p->lock != NULL && p->unlock != NULL
#ifdef IOF_READ_MARKS_IN_FLASH
           && p->in_interrupt != NULL
#endif
        ;
}
