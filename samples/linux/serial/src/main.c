/* A Linux program that takes flag sets from IoF over a serial link (IOF-146, IOF-151),
 * and greets the new way while the flag new-greeting is on. The README says how to run it.
 *
 * One loop does everything: it reads the link, polls it, which also ticks the agent,
 * sends reports and prints the greeting. SIGINT and SIGTERM stop it on purpose, which
 * reverts nothing; a run that ends any other way is a crash to the next one. */
#define _GNU_SOURCE /* posix_openpt, cfmakeraw and CLOCK_BOOTTIME, hidden in C99 mode */

#include <errno.h>
#include <fcntl.h>
#include <getopt.h>
#include <poll.h>
#include <signal.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>

#include "iof/iof.h"
#include "iof/posix_port.h"
#include "serial_link.h"

/* The longest a flag change waits to reach the device, and the wait for the connector's
 * ACK. */
#define CHECKIN_PERIOD_S 2
#define ACK_TIMEOUT_MS 1000
/* How often a report that was not delivered is sent again, how often the greeting is
 * printed, and the longest the loop waits for the link. */
#define REPORT_RETRY_MS 500
#define GREETING_MS 2000
#define WAIT_MS 100

static const uint8_t operator_key[] = {
#include "operator_key.inc"
};
/* The key ID the operator gave this key in IoF's [signer]. */
static const struct iof_key key = {.id = 1, .point = operator_key};

static const char usage[] =
    "usage: iof-linux-sample [--pty] <device-id> <state-dir> <retained-file> <port>\n"
    "\n"
    "Greets on stdout, the new way while the flag new-greeting is on.\n"
    "\n"
    "  <device-id>      the name IoF knows this device by\n"
    "  <state-dir>      where the agent keeps its flags: storage that survives a power cut\n"
    "  <retained-file>  a file on a RAM file system, such as one under /dev/shm\n"
    "  <port>           the serial port to the connector, at 115200 baud\n"
    "  --pty            make a pseudo terminal instead, and link <port> to it\n"
    "\n"
    "Example: iof-linux-sample --pty linux-1 state /dev/shm/iof-linux-1 tty\n"
    "Exits 0 when stopped by SIGINT or SIGTERM, 1 when it could not record that stop,\n"
    "and 2 when it could not run.\n";

static int link_fd = -1;
static volatile sig_atomic_t stopping;

static void stop(int signal)
{
    (void)signal;
    stopping = 1;
}

static uint32_t now_ms(void)
{
    struct timespec now = {0};

    (void)clock_gettime(CLOCK_BOOTTIME, &now);
    return (uint32_t)((uint64_t)now.tv_sec * 1000 + (uint64_t)now.tv_nsec / 1000000);
}

/* Raw bytes both ways at 115200 baud, 8N1. */
static int make_raw(int fd)
{
    struct termios settings;

    if (tcgetattr(fd, &settings) != 0)
        return -1;
    cfmakeraw(&settings);
    settings.c_cflag |= CLOCAL | CREAD;
    if (cfsetispeed(&settings, B115200) != 0 || cfsetospeed(&settings, B115200) != 0)
        return -1;
    return tcsetattr(fd, TCSANOW, &settings);
}

static int open_port(const char *path)
{
    int fd = open(path, O_RDWR | O_NOCTTY | O_NONBLOCK);

    if (fd >= 0 && make_raw(fd) != 0) {
        int saved = errno;

        close(fd);
        errno = saved;
        return -1;
    }
    return fd;
}

/* Makes a pseudo terminal and links `path` to the end the connector opens. A link left by
 * an earlier run is replaced; anything else at `path` is left alone. The connector's end
 * stays open here, so that the terminal stays up while no connector has it. */
static int open_pty(const char *path)
{
    struct stat at;
    const char *name;
    int fd = posix_openpt(O_RDWR | O_NOCTTY);

    if (fd < 0 || grantpt(fd) != 0 || unlockpt(fd) != 0 || (name = ptsname(fd)) == NULL ||
        open_port(name) < 0 || fcntl(fd, F_SETFL, O_NONBLOCK) != 0)
        return -1;
    if (lstat(path, &at) == 0 && S_ISLNK(at.st_mode))
        (void)unlink(path);
    return symlink(name, path) == 0 ? fd : -1;
}

/* What does not fit is dropped: the frame's CRC then fails, and it is sent again. */
static void write_link(const uint8_t *bytes, size_t len)
{
    while (link_fd >= 0 && len > 0) {
        ssize_t n = write(link_fd, bytes, len);

        if (n <= 0)
            return;
        bytes += n;
        len -= (size_t)n;
    }
}

/* Waits a moment for bytes from the connector and gives them to the link. A port that is
 * gone is closed, and the program runs on: the agent then counts the time without server
 * contact. */
static void read_link(void)
{
    struct pollfd wait = {.fd = link_fd, .events = POLLIN};
    uint8_t bytes[512];
    ssize_t n;

    if (poll(&wait, 1, WAIT_MS) <= 0)
        return;
    n = read(link_fd, bytes, sizeof bytes);
    if (n > 0) {
        serial_link_receive(bytes, (size_t)n);
    } else if (n == 0 || (errno != EAGAIN && errno != EINTR)) {
        fprintf(stderr, "iof-linux-sample: the link is gone; start again to reconnect\n");
        close(link_fd);
        link_fd = -1;
    }
}

/* The loop reads its flag on every pass, so it needs no telling. */
void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag;
    (void)reason;
}

/* Called from inside the agent's calls: it sets a mark, and the loop sends. */
static bool report_waiting;

void iof_app_report_ready(void)
{
    report_waiting = true;
}

/* Starts the agent on `port` and the link. When the agent does not start, every flag reads
 * off. Returns whether it started. */
static bool start_agent(struct iof_posix *port, const char *device_id)
{
    static struct iof_config config = {
        .firmware_version = "1.0.0",
        .hardware_revision = "r1",
        .keys = &key,
        .key_count = 1,
    };
    const struct serial_link_config link = {
        .device_id = device_id,
        .write = write_link,
        .checkin_period_s = CHECKIN_PERIOD_S,
        .ack_timeout_ms = ACK_TIMEOUT_MS,
    };

    if (port == NULL) {
        fprintf(stderr, "iof-linux-sample: no agent, every flag reads off: %s\n",
                strerror(errno));
        return false;
    }
    config.platform = iof_posix_platform(port);
    config.device_id = device_id;
    if (iof_init(&config) != 0) {
        fprintf(stderr, "iof-linux-sample: the agent did not start, every flag reads off\n");
        return false;
    }
    if (serial_link_start(&link) != 0)
        fprintf(stderr, "iof-linux-sample: the link did not start: is the device ID too long?\n");
    return true;
}

int main(int argc, char **argv)
{
    static const struct option options[] = {
        {"help", no_argument, NULL, 'h'},
        {"pty", no_argument, NULL, 'p'},
        {NULL, 0, NULL, 0},
    };
    bool pty = false, greeted_new = false, started;
    uint32_t greeted_ms = 0, reported_ms = 0;
    struct sigaction on_stop = {.sa_handler = stop};
    int option, status = 0;

    while ((option = getopt_long(argc, argv, "", options, NULL)) != -1) {
        if (option == 'h') {
            fputs(usage, stdout);
            return 0;
        }
        if (option != 'p') {
            fputs(usage, stderr);
            return 2;
        }
        pty = true;
    }
    if (argc - optind != 4) {
        fputs(usage, stderr);
        return 2;
    }
    const char *device_id = argv[optind], *state_dir = argv[optind + 1];
    const char *retained = argv[optind + 2], *path = argv[optind + 3];

    setvbuf(stdout, NULL, _IOLBF, 0);
    (void)sigaction(SIGINT, &on_stop, NULL);
    (void)sigaction(SIGTERM, &on_stop, NULL);
    link_fd = pty ? open_pty(path) : open_port(path);
    if (link_fd < 0) {
        fprintf(stderr, "iof-linux-sample: cannot open %s: %s\n", path, strerror(errno));
        return 2;
    }
    fprintf(stderr, "iof-linux-sample: the link is ready at %s\n", path);

    /* The platform: each choice here depends on the product. */
    const struct iof_posix_config platform = {
        .state_dir = state_dir,
        .retained_path = retained,
        .record_max = 1024,
        .retained_len = IOF_RETAINED_BYTES(IOF_FLAG_COUNT),
        /* The watchdog names its own resets. A restart nothing names counts as a cut of
         * power, which reverts nothing; a kernel panic the board can't name does too. */
        .unknown_reboot = IOF_POSIX_UNKNOWN_IS_POWER_CUT,
        .reset_cause = iof_posix_watchdog_reset_cause,
    };
    struct iof_posix *port = iof_posix_open(&platform);
    started = start_agent(port, device_id);

    for (uint32_t pass = 0; !stopping; pass++) {
        read_link();
        uint32_t now = now_ms();
        serial_link_poll(now);

        /* The report policy (IOF-101): as soon as a report waits, and again until it is
         * delivered. A call with nothing to send does nothing. */
        if (report_waiting || now - reported_ms >= REPORT_RETRY_MS) {
            report_waiting = false;
            reported_ms = now;
            (void)serial_link_report_send();
        }

        /* The new behaviour. */
        bool on = iof_flag_is_on(IOF_FLAG_NEW_GREETING);
        if (pass == 0 || on != greeted_new || now - greeted_ms >= GREETING_MS) {
            greeted_new = on;
            greeted_ms = now;
            bool written = puts(on ? "greeting: hello, this is the new greeting"
                                   : "greeting: hello") >= 0;
            /* It worked, so its trial ends. A program confirms once its new behaviour has
             * proved itself: here, once the new greeting is written out. */
            if (on && written && fflush(stdout) == 0)
                iof_flag_confirm(IOF_FLAG_NEW_GREETING);
        }
    }

    /* Stopped on purpose, so the next start takes no crash from this run. Only a run whose
     * agent started says so: one that did not has handled no earlier crash. */
    if (started && iof_posix_shutdown(port) != 0) {
        fprintf(stderr, "iof-linux-sample: the clean stop was not recorded\n");
        status = 1;
    }
    iof_posix_free(port);
    if (pty)
        (void)unlink(path);
    return status;
}
