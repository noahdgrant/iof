/* The application scripts/footprint.sh nuttx measures; see CMakeLists.txt. */
#include <stdio.h>
#include <stdlib.h>

#include <sys/boardctl.h>

#ifdef IOF_BOARD
#include "board.h"
#endif

#ifdef IOF_AGENT
#include <time.h>

#include "agent.h"
#include "iof/posix_port.h"
#include "vector.h"

static void run_agent(void)
{
    static uint32_t retained[16];
    static const struct iof_posix_config posix = {
        .state_dir = "/tmp/iof",
        .record_max = 269,
        .retained_len = sizeof retained,
        .unknown_reboot = IOF_POSIX_UNKNOWN_IS_CRASH,
        .boot_marker_path = "/tmp/iof-boot",
        .retained_memory = retained,
    };
    struct iof_posix *port = iof_posix_open(&posix);

    if (port == NULL) {
        puts("footprint: the port did not open");
        return;
    }
    platform = *iof_posix_platform(port);
    use_agent();
    printf("example-flag %s\n", iof_flag_is_on(IOF_FLAG_EXAMPLE) ? "on" : "off");
#ifdef IOF_TIME
    struct timespec from, to;
    clock_gettime(CLOCK_MONOTONIC, &from);
    int rc = footprint_verify(iof_posix_verify_p256, NULL);
    clock_gettime(CLOCK_MONOTONIC, &to);
    if (rc != 0)
        puts("footprint verify failed");
    else
        printf("footprint verify_us=%ld\n", (long)((to.tv_sec - from.tv_sec) * 1000000 +
                                                   (to.tv_nsec - from.tv_nsec) / 1000));
#endif
    (void)iof_posix_shutdown(port);
}
#endif

int main(int argc, FAR char *argv[])
{
    puts("footprint application");
#ifdef IOF_BOARD
    const char *failed = iof_board_mount_storage();
    if (failed != NULL)
        printf("footprint: %s failed\n", failed);
#endif
#ifdef IOF_AGENT
    run_agent();
#endif
    fflush(stdout);
#ifdef IOF_TIME
    (void)boardctl(BOARDIOC_POWEROFF, 0);
#endif
    return 0;
}
