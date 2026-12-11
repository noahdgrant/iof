/* The application scripts/footprint.sh linux measures; see CMakeLists.txt. */
#define _GNU_SOURCE
#include <stdio.h>

#ifdef IOF_AGENT
#include <time.h>

#include "agent.h"
#include "iof/posix_port.h"
#include "vector.h"

static int run_agent(void)
{
    static const struct iof_posix_config posix = {
        .state_dir = "state",
        .retained_path = "retained",
        .record_max = 269,
        .retained_len = 64,
        .unknown_reboot = IOF_POSIX_UNKNOWN_IS_CRASH,
    };
    struct iof_posix *port = iof_posix_open(&posix);

    if (port == NULL)
        return 1;
    platform = *iof_posix_platform(port);
    use_agent();
    printf("example-flag %s\n", iof_flag_is_on(IOF_FLAG_EXAMPLE) ? "on" : "off");
#ifdef IOF_TIME
    struct timespec from, to;
    clock_gettime(CLOCK_MONOTONIC, &from);
    int rc = footprint_verify(iof_posix_verify_p256, NULL);
    clock_gettime(CLOCK_MONOTONIC, &to);
    if (rc != 0) {
        puts("footprint verify failed");
        return 1;
    }
    printf("footprint verify_us=%ld\n", (long)((to.tv_sec - from.tv_sec) * 1000000 +
                                               (to.tv_nsec - from.tv_nsec) / 1000));
#endif
    return iof_posix_shutdown(port) == 0 ? 0 : 1;
}
#endif

int main(void)
{
    puts("footprint application");
#ifdef IOF_AGENT
    return run_agent();
#else
    return 0;
#endif
}
