/* An application on NuttX on the STM32L476 Discovery kit that takes flag sets from IoF
 * over its serial port (IOF-146, IOF-152), and lights the green LED (LD5) while the flag
 * green-led is on. The README says how to run it.
 *
 * It is the system's first program, and one loop: it feeds the watchdog, steps the link
 * to the connector (iof/posix_serial.h), runs the LED and confirms the flag once it has
 * worked. The link carries frames only, so the firmware prints nothing. */
#include <nuttx/config.h>

#include <nuttx/board.h>
#include <nuttx/timers/watchdog.h>
#include <fcntl.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <sys/ioctl.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>

#include <arch/board/board.h>

#include "board.h"
#include "iof/core.h"
#include "iof/posix_port.h"
#include "iof/posix_serial.h"

/* The architecture's own, which NuttX declares in a header outside the include path. */
void stm32_iwdginitialize(const char *devpath, uint32_t lsifreq);

/* USART2 on PD5 and PD6, the ST-Link's serial port. The build gives it no console. */
#define LINK_DEVICE "/dev/ttyS0"
/* Longer than the agent takes to check a signature and store a set, which holds up this
 * loop. */
#define WATCHDOG_MS 20000
#define POLL_MS 100
/* The longest a flag change waits to reach the device, and the wait for the connector's
 * ACK. */
#define CHECKIN_PERIOD_S 2
#define ACK_TIMEOUT_MS 1000
/* How often the loop asks for a report again, for one that was not delivered. */
#define REPORT_RETRY_MS 500

/* The chip's registers, read directly: NuttX keeps their names inside the
 * architecture's own folder. */
#define UNIQUE_ID ((const volatile uint32_t *)0x1fff7590)
#define GPIOE_IDR (*(const volatile uint32_t *)0x48001010)
#define LD5_PIN (1u << 8) /* PE8, green */

static const uint8_t operator_key[] = {
#include "operator_key.inc"
};
/* The key ID the operator gave this key in IoF's [signer]. */
static const struct iof_key key = {.id = 1, .point = operator_key};

/* The device ID: the chip's unique ID in hex. */
static char device_id[3 * 8 + 1];

static struct iof_board_cause boot_cause;
static struct iof_platform platform;
static const struct iof_config config = {
    .platform = &platform,
    .device_id = device_id,
    .firmware_version = "1.0.0",
    .hardware_revision = "r1",
    .keys = &key,
    .key_count = 1,
};

static enum iof_posix_reset reset_cause(void *ctx)
{
    (void)ctx;
    return boot_cause.cause;
}

static uint32_t now_ms(void)
{
    struct timespec t;

    clock_gettime(CLOCK_MONOTONIC, &t);
    return (uint32_t)t.tv_sec * 1000u + (uint32_t)(t.tv_nsec / 1000000);
}

/* The loop reads its flag each time round, so it needs no telling. */
void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag;
    (void)reason;
}

/* The report policy (IOF-101): as soon as a report waits. The loop asks again too. */
void iof_app_report_ready(void)
{
    iof_posix_serial_report_send();
}

/* Returns the watchdog's descriptor, which is negative when there is none. */
static int watchdog_start(void)
{
    int fd;

    stm32_iwdginitialize("/dev/watchdog0", 32000);
    fd = open("/dev/watchdog0", O_RDWR);
    if (fd >= 0) {
        ioctl(fd, WDIOC_SETTIMEOUT, (unsigned long)WATCHDOG_MS);
        ioctl(fd, WDIOC_START, 0);
    }
    return fd;
}

/* The agent on the POSIX platform layer: its records on the littlefs, its boot marker on
 * the tmpfs, its read marks in SRAM2, and the board's own reset cause. */
static int start_agent(void)
{
    const struct iof_posix_config port_config = {
        .state_dir = IOF_BOARD_STATE_DIR,
        .record_max = 1024,
        .retained_len = IOF_RETAINED_BYTES(IOF_FLAG_COUNT),
        /* A cause the board can't name is taken for a crash: off is the safe state. */
        .unknown_reboot = IOF_POSIX_UNKNOWN_IS_CRASH,
        .reset_cause = reset_cause,
        .boot_marker_path = IOF_BOARD_BOOT_MARKER,
        .retained_memory = iof_board_retained_memory(IOF_RETAINED_BYTES(IOF_FLAG_COUNT)),
    };
    struct iof_posix *port;

    if (iof_board_mount_storage() != NULL)
        return -1;
    port = iof_posix_open(&port_config);
    if (port == NULL)
        return -1;
    platform = *iof_posix_platform(port);
    return iof_init(&config);
}

static int start_link(void)
{
    struct iof_posix_serial_config link = {
        .device_id = device_id,
        .checkin_period_s = CHECKIN_PERIOD_S,
        .ack_timeout_ms = ACK_TIMEOUT_MS,
        .now_ms = now_ms,
    };
    struct termios raw;

    link.fd = open(LINK_DEVICE, O_RDWR);
    if (link.fd < 0 || tcgetattr(link.fd, &raw) != 0)
        return -1;
    cfmakeraw(&raw);
    cfsetspeed(&raw, B115200);
    if (tcsetattr(link.fd, TCSANOW, &raw) != 0)
        return -1;
    return iof_posix_serial_start(&link);
}

int iof_sample_main(int argc, char *argv[])
{
    uint32_t reported_ms = 0;
    int watchdog;

    (void)argc;
    (void)argv;
    boot_cause = iof_board_take_reset_cause();
    board_userled_initialize();
    board_userled(BOARD_LED_GRN, false);
    /* Before the agent, so that a hang anywhere after is a watchdog reset, which the next
     * start takes for a crash. */
    watchdog = watchdog_start();
    (void)snprintf(device_id, sizeof device_id, "%08lx%08lx%08lx", (unsigned long)UNIQUE_ID[0],
                   (unsigned long)UNIQUE_ID[1], (unsigned long)UNIQUE_ID[2]);
    /* When either fails, the link stays stopped. Every flag reads off when the agent
     * did not start. */
    if (start_agent() == 0)
        (void)start_link();

    for (;;) {
        bool on;

        ioctl(watchdog, WDIOC_KEEPALIVE, 0);
        if (iof_posix_serial_step(POLL_MS) != 0) {
            /* With no link, a flag on trial must still revert in time (IOF-32). */
            iof_core_tick();
            usleep(POLL_MS * 1000);
        }
        if (now_ms() - reported_ms >= REPORT_RETRY_MS) {
            reported_ms = now_ms();
            iof_posix_serial_report_send();
        }
        on = iof_flag_is_on(IOF_FLAG_GREEN_LED);
        /* The new behaviour. */
        board_userled(BOARD_LED_GRN, on);
        /* It worked, so its trial ends. A firmware confirms once its new behaviour has
         * proved itself: here, once the pin of the lit LED reads high. */
        if (on && (GPIOE_IDR & LD5_PIN) != 0)
            iof_flag_confirm(IOF_FLAG_GREEN_LED);
    }
}
