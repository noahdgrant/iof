/* The device of the serial transport's end-to-end test on NuttX's simulator (IOF-331;
 * scripts/test-nuttx-serial.sh): the agent on the POSIX platform layer with the port's
 * serial transport on /dev/ttySIM0, which the simulator gives a pseudo terminal of the
 * host. It prints whether the flag green-led is on whenever that changes, and confirms it
 * once it is. It is the system's first program and runs until the test stops the
 * simulator. */
#include <nuttx/config.h>

#include <errno.h>
#include <fcntl.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>

#include "iof/core.h"
#include "iof/posix_port.h"
#include "iof/posix_serial.h"

static const uint8_t operator_key[] = {
#include "operator_key.inc"
};
static const struct iof_key key = {.id = 1, .point = operator_key};

static struct iof_platform platform;
static const struct iof_config config = {
    .platform = &platform,
    .device_id = "nuttx-1",
    .firmware_version = "1.0.0",
    .hardware_revision = "r1",
    .keys = &key,
    .key_count = 1,
};

static uint32_t now_ms(void)
{
    struct timespec t;

    clock_gettime(CLOCK_MONOTONIC, &t);
    return (uint32_t)t.tv_sec * 1000u + (uint32_t)(t.tv_nsec / 1000000);
}

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag;
    (void)reason;
}

void iof_app_report_ready(void)
{
    iof_posix_serial_report_send();
}

/* The agent on the POSIX platform layer, its records on the tmpfs the simulator mounts at
 * /tmp: the test never restarts it. */
static int start_agent(void)
{
    const struct iof_posix_config port_config = {
        .state_dir = "/tmp/iof",
        .record_max = 1024,
        .retained_len = IOF_RETAINED_BYTES(IOF_FLAG_COUNT),
        .unknown_reboot = IOF_POSIX_UNKNOWN_IS_POWER_CUT,
        .boot_marker_path = "/tmp/iof-boot",
        .retained_path = "/tmp/iof-retained",
    };
    struct iof_posix *port = iof_posix_open(&port_config);

    if (port == NULL)
        return -1;
    platform = *iof_posix_platform(port);
    return iof_init(&config);
}

static int start_link(void)
{
    struct iof_posix_serial_config link = {
        .device_id = config.device_id,
        .checkin_period_s = 1,
        .ack_timeout_ms = 1000,
        .now_ms = now_ms,
    };
    struct termios raw;

    link.fd = open("/dev/ttySIM0", O_RDWR | O_NONBLOCK);
    if (link.fd < 0 || tcgetattr(link.fd, &raw) != 0)
        return -1;
    cfmakeraw(&raw);
    if (tcsetattr(link.fd, TCSANOW, &raw) != 0)
        return -1;
    return iof_posix_serial_start(&link);
}

int iof_serial_device_main(int argc, char *argv[])
{
    uint32_t reported_ms = 0;
    int shown = -1;

    (void)argc;
    (void)argv;
    if (start_agent() != 0) {
        printf("iof_serial_device: the agent did not start: errno %d\n", errno);
        return 1;
    }
    if (start_link() != 0) {
        printf("iof_serial_device: the link did not start: errno %d\n", errno);
        return 1;
    }
    for (;;) {
        bool on;

        if (iof_posix_serial_step(100) != 0) {
            printf("iof_serial_device: the link failed\n");
            return 1;
        }
        if (now_ms() - reported_ms >= 500) {
            reported_ms = now_ms();
            iof_posix_serial_report_send();
        }
        on = iof_flag_is_on(IOF_FLAG_GREEN_LED);
        if ((int)on != shown) {
            shown = on;
            printf("green-led: %s\n", on ? "on" : "off");
            fflush(stdout);
        }
        if (on)
            iof_flag_confirm(IOF_FLAG_GREEN_LED);
    }
}
