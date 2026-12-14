/* The device of the serial transport's end-to-end test on ThreadX's Linux port (IOF-332;
 * scripts/test-threadx-serial.sh): the agent on the ThreadX port with its serial transport
 * (iof/threadx_serial.h). Its UART is a pseudo terminal it opens and names, and its chip is
 * the POSIX layer's store, crash test and signature check. It prints whether the flag
 * green-led is on whenever that changes, and confirms it once it is. It runs until the
 * test stops it.
 *
 * Usage: iof-threadx-serial-device <state-dir> <retained-file> */
#include <fcntl.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <termios.h>
#include <unistd.h>

#include "tx_api.h"

#include "iof/iof.h"
#include "iof/posix_port.h"
#include "iof/threadx_serial.h"

/* A smaller number is a higher priority. */
#define LINK_PRIORITY 8
#define AGENT_PRIORITY 9
#define APP_PRIORITY 10
#define STACK_BYTES 16384
#define LOOP_TICKS (TX_TIMER_TICKS_PER_SECOND / 10)
#define REPORT_RETRY_TICKS (TX_TIMER_TICKS_PER_SECOND / 2)

static const uint8_t operator_key[] = {
#include "operator_key.inc"
};
static const struct iof_key key = {.id = 1, .point = operator_key};

static struct iof_chip chip;
static struct iof_platform platform;
static const struct iof_config config = {
    .platform = &platform,
    .device_id = "threadx-1",
    .firmware_version = "1.0.0",
    .hardware_revision = "r1",
    .keys = &key,
    .key_count = 1,
};

/* The device's end of the pseudo terminal. */
static int port_fd = -1;
static char **paths;

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag;
    (void)reason;
}

void iof_app_report_ready(void)
{
    iof_serial_report_send();
}

/* The stand-in for the watchdog resetting the device. */
static void watchdog_reset(void *ctx)
{
    (void)ctx;
    abort();
}

static int start_agent(void)
{
    const struct iof_posix_config posix = {
        .state_dir = paths[0],
        .retained_path = paths[1],
        .record_max = 1024,
        .retained_len = IOF_RETAINED_BYTES(IOF_FLAG_COUNT),
        .unknown_reboot = IOF_POSIX_UNKNOWN_IS_POWER_CUT,
    };
    struct iof_posix *port = iof_posix_open(&posix);

    if (port == NULL)
        return -1;
    const struct iof_platform *p = iof_posix_platform(port);

    chip = (struct iof_chip){
        .ctx = p->ctx,
        .store_read = p->store_read,
        .store_write = p->store_write,
        .store_delete = p->store_delete,
        .store_record_max = p->store_record_max,
        .verify_p256 = p->verify_p256,
        .retained = p->retained,
        .retained_len = p->retained_len,
        .reset_was_crash = p->reset_was_crash,
        .reset_handled = p->reset_handled,
        .watchdog_reset = watchdog_reset,
        .in_interrupt = p->in_interrupt,
    };
    if (iof_threadx_platform(&chip, &platform) != 0)
        return -1;
    return iof_init(&config);
}

/* What the port has no room for is lost, and the missing ACK sends the frame again. */
static void port_write(void *ctx, const uint8_t *bytes, size_t len)
{
    (void)ctx;
    ssize_t n = write(port_fd, bytes, len);

    (void)n;
}

/* Opens the pseudo terminal, raw, and prints its path. Its other end is kept open, so
 * reads do not fail while the connector has not opened it. */
static int open_port(void)
{
    struct termios raw;
    int other;

    port_fd = posix_openpt(O_RDWR | O_NOCTTY | O_NONBLOCK);
    if (port_fd < 0 || grantpt(port_fd) != 0 || unlockpt(port_fd) != 0)
        return -1;
    other = open(ptsname(port_fd), O_RDWR | O_NOCTTY);
    if (other < 0 || tcgetattr(other, &raw) != 0)
        return -1;
    cfmakeraw(&raw);
    if (tcsetattr(other, TCSANOW, &raw) != 0)
        return -1;
    printf("port: %s\n", ptsname(port_fd));
    return 0;
}

/* Never blocks in a system call, which would hold up the kernel's threads. */
static void read_thread(ULONG arg)
{
    static uint8_t bytes[256];

    (void)arg;
    for (;;) {
        ssize_t n = read(port_fd, bytes, sizeof bytes);

        if (n > 0)
            iof_serial_received(bytes, (size_t)n);
        else
            (void)tx_thread_sleep(1);
    }
}

static void app_thread(ULONG arg)
{
    static const struct iof_serial_config serial = {
        .device_id = "threadx-1",
        .checkin_period_s = 1,
        .ack_timeout_ms = 1000,
        .write = port_write,
    };
    static TX_THREAD reader;
    static ULONG reader_stack[STACK_BYTES / sizeof(ULONG)];
    static CHAR reader_name[] = "read";
    ULONG reported = 0;
    int shown = -1;

    (void)arg;
    if (start_agent() != 0 || open_port() != 0 ||
        iof_serial_start(&serial, LINK_PRIORITY, AGENT_PRIORITY) != 0 ||
        tx_thread_create(&reader, reader_name, read_thread, 0, reader_stack, sizeof reader_stack,
                         APP_PRIORITY, APP_PRIORITY, TX_NO_TIME_SLICE,
                         TX_AUTO_START) != TX_SUCCESS) {
        printf("the device did not start\n");
        exit(1);
    }
    for (;;) {
        bool on = iof_flag_is_on(IOF_FLAG_GREEN_LED);

        if ((int)on != shown) {
            shown = on;
            printf("green-led: %s\n", on ? "on" : "off");
        }
        if (on)
            iof_flag_confirm(IOF_FLAG_GREEN_LED);
        if (tx_time_get() - reported >= REPORT_RETRY_TICKS) {
            reported = tx_time_get();
            iof_serial_report_send();
        }
        (void)tx_thread_sleep(LOOP_TICKS);
    }
}

void tx_application_define(void *first_unused_memory)
{
    static TX_THREAD app;
    static ULONG stack[STACK_BYTES / sizeof(ULONG)];
    static CHAR name[] = "app";

    (void)first_unused_memory;
    (void)tx_thread_create(&app, name, app_thread, 0, stack, sizeof stack, APP_PRIORITY,
                           APP_PRIORITY, TX_NO_TIME_SLICE, TX_AUTO_START);
}

int main(int argc, char **argv)
{
    if (argc != 3) {
        fprintf(stderr, "usage: %s <state-dir> <retained-file>\n", argv[0]);
        return 2;
    }
    setvbuf(stdout, NULL, _IOLBF, 0);
    paths = &argv[1];
    tx_kernel_enter();
    return 0; /* not reached: the kernel never returns */
}
