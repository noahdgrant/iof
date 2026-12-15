/* A firmware whose hand-written header lists two flags with one identifier: the start is
 * refused, since a flag set could not tell the two apart (IOF-253). A folder of flag
 * files is refused at the build instead (flags_files.cmake). */
#include "check.h"
#include "iof/iof.h"
#include "iof/test_platform.h"

void iof_app_report_ready(void)
{
}

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag;
    (void)reason;
}

int main(void)
{
    static const uint8_t point[65] = {0x04};
    static const struct iof_key key = {1, point};
    struct iof_test_platform *port = iof_test_platform_new(128, 64);
    struct iof_config config = {iof_test_platform_interface(port), "d", "1.0", "r1", &key, 1};

    CHECK(iof_init(&config) == IOF_ERR_CONFIG);

    iof_test_platform_free(port);
    return failures != 0;
}
