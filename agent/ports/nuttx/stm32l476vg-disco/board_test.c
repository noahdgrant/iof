/* The agent's crash and power-cut tests on a real board running NuttX: the STM32L476
 * Discovery kit (design: posix v1.2; IOF-25, IOF-26, IOF-152, IOF-153, IOF-154), driven by
 * scripts/test-board-nuttx.sh through the board's console. It is the system's first
 * program. Each start it mounts tmpfs for the boot marker and the flash's last 64 KB as a
 * littlefs for the agent's state, starts the independent watchdog and the agent in a task,
 * delivers a flag set that puts new-filter on trial, reads it, and prints
 *
 *   nuttx: start reset=<what the board says ended the last run> new-filter=<on|off>
 *
 * and then takes commands, one per line, that end the run:
 *   die       the agent's task is deleted with no shutdown, and a new one starts at once
 *   panic     an assertion, which resets the board
 *   watchdog  the watchdog is no longer fed, and resets the board
 *   clean     the agent shuts down and the firmware asks for a restart
 *   power     prints that it waits; the Pi cuts the board's power
 *   start     prints the start line again
 * A signature is accepted by a stand-in, as in posix_agent_test. */
#include <nuttx/config.h>

#include <errno.h>
#include <fcntl.h>
#include <nuttx/fs/fs.h>
#include <nuttx/mtd/mtd.h>
#include <nuttx/sched.h>
#include <nuttx/timers/watchdog.h>
#include <stdio.h>
#include <string.h>
#include <sys/boardctl.h>
#include <sys/ioctl.h>
#include <sys/mount.h>
#include <sys/stat.h>
#include <unistd.h>

#include "board.h"
#include "flag_set_support.h"
#include "iof/core.h"
#include "iof/posix_port.h"

/* The architecture's own, which NuttX declares in a header outside the include path. */
void stm32_iwdginitialize(const char *devpath, uint32_t lsifreq);

/* The store: the flash's last 64 KB (0x080f0000), the partition the Zephyr tests use too,
 * which a mass erase clears. */
#define STORE_BLOCKS 32
#define STORE_MOUNT "/mnt/iof"
#define STATE_DIR STORE_MOUNT "/agent"
#define MARKER "/tmp/iof-boot"
#define WATCHDOG_MS 3000

static struct iof_board_cause boot_cause;
static struct iof_posix *port;
static volatile int feeding = 1;
static volatile int agent_pid;
static char start_line[96];
static struct iof_platform platform;
static const uint8_t point[65] = {0x04};
static const struct iof_key key_1 = {1, point};

static enum iof_posix_reset board_cause(void *ctx)
{
    (void)ctx;
    return boot_cause.cause;
}

static int accept_signature(void *ctx, const uint8_t *key, const struct iof_part *parts,
                            size_t count, const uint8_t *signature)
{
    (void)ctx, (void)key, (void)parts, (void)count, (void)signature;
    return 0;
}

static void say(const char *line)
{
    printf("nuttx: %s\n", line);
    fflush(stdout);
}

static void fatal(const char *what)
{
    printf("nuttx: error %s errno=%d\n", what, errno);
    fflush(stdout);
    for (;;)
        sleep(1);
}

static int feeder(int argc, char *argv[])
{
    (void)argc, (void)argv;
    int fd = open("/dev/watchdog0", O_RDWR);
    if (fd < 0)
        fatal("open watchdog");
    ioctl(fd, WDIOC_SETTIMEOUT, (unsigned long)WATCHDOG_MS);
    ioctl(fd, WDIOC_START, 0);
    while (feeding) {
        ioctl(fd, WDIOC_KEEPALIVE, 0);
        usleep(200 * 1000);
    }
    for (;;)
        sleep(1); /* the watchdog resets the board */
}

static void mount_storage(void)
{
    mkdir("/tmp", 0777);
    if (mount(NULL, "/tmp", "tmpfs", 0, NULL) < 0)
        fatal("mount tmpfs");
    struct mtd_dev_s *mtd = progmem_initialize();
    struct mtd_geometry_s geo;
    if (mtd == NULL || MTD_IOCTL(mtd, MTDIOC_GEOMETRY, (unsigned long)&geo) < 0)
        fatal("progmem");
    printf("nuttx: flash %lu blocks of %lu\n", (unsigned long)geo.neraseblocks,
           (unsigned long)geo.erasesize);
    struct mtd_dev_s *part = mtd_partition(mtd, geo.neraseblocks - STORE_BLOCKS, STORE_BLOCKS);
    if (part == NULL || register_mtddriver("/dev/iofstore", part, 0755, NULL) < 0)
        fatal("partition");
    mkdir("/mnt", 0777);
    mkdir(STORE_MOUNT, 0777);
    if (mount("/dev/iofstore", STORE_MOUNT, "littlefs", 0, "autoformat") < 0)
        fatal("mount littlefs");
    if (mkdir(STATE_DIR, 0700) < 0 && errno != EEXIST)
        fatal("mkdir state");
}

/* Delivers set 10 for device "d", which lists new-filter. A set the agent already holds,
 * or one it refused for a flag it reverted, changes nothing. */
static void deliver_set(void)
{
    static const uint8_t payload[] = {
        0xa5, 0x00, 0x82, 0x01, 0x00, 0x01, 0x61, 0x64, 0x02, 0x0a, 0x03, 0x81,
        0xa1, 0x00, 0x6a, 'n',  'e',  'w',  '-',  'f',  'i',  'l',  't',  'e',
        'r',  0x04, 0x80};
    uint8_t message[256];
    (void)iof_core_receive(message, cose_wrap(message, esp256_kid_1, sizeof esp256_kid_1,
                                              payload, sizeof payload));
}

/* The agent's task: starts the agent, says how the start went, and idles. */
static int agent_task(int argc, char *argv[])
{
    (void)argc, (void)argv;
    struct iof_posix_config c = {
        .state_dir = STATE_DIR,
        .record_max = 512,
        .retained_len = IOF_RETAINED_BYTES(IOF_FLAG_COUNT),
        .unknown_reboot = IOF_POSIX_UNKNOWN_IS_CRASH,
        .reset_cause = board_cause,
        .boot_marker_path = MARKER,
        .retained_memory = iof_board_retained_memory(IOF_RETAINED_BYTES(IOF_FLAG_COUNT)),
    };
    port = iof_posix_open(&c);
    if (port == NULL)
        fatal("iof_posix_open");
    platform = *iof_posix_platform(port);
    platform.verify_p256 = accept_signature;
    struct iof_config config = {&platform, "d", "1.0.0", "r1", &key_1, 1};
    if (iof_init(&config) != 0)
        fatal("iof_init");
    deliver_set();
    snprintf(start_line, sizeof start_line, "start reset=%s new-filter=%s", boot_cause.name,
             iof_flag_is_on(IOF_FLAG_NEW_FILTER) ? "on" : "off");
    say(start_line);
    for (;;)
        sleep(1);
}

static void start_agent(void)
{
    agent_pid = task_create("iofagent", 100, 16384, agent_task, NULL);
    if (agent_pid < 0)
        fatal("task_create");
}

int iof_board_test_main(int argc, char *argv[])
{
    (void)argc, (void)argv;
    setvbuf(stdout, NULL, _IOLBF, 0);
    boot_cause = iof_board_take_reset_cause();
    stm32_iwdginitialize("/dev/watchdog0", 32000);
    if (task_create("iofdog", 110, 2048, feeder, NULL) < 0)
        fatal("task_create feeder");
    mount_storage();
    start_agent();

    char line[32];
    while (fgets(line, sizeof line, stdin) != NULL) {
        line[strcspn(line, "\r\n")] = '\0';
        if (strcmp(line, "start") == 0) {
            say(start_line);
        } else if (strcmp(line, "die") == 0) {
            /* The agent's task ends with no shutdown; its port is dropped and a new task
             * starts the agent, as a supervisor would. */
            say("die");
            task_delete(agent_pid);
            iof_posix_free(port);
            strcpy(start_line, "start reset=none new-filter=?");
            boot_cause.name = "none";
            start_agent();
        } else if (strcmp(line, "panic") == 0) {
            say("panic");
            PANIC();
        } else if (strcmp(line, "watchdog") == 0) {
            say("watchdog");
            feeding = 0;
        } else if (strcmp(line, "clean") == 0) {
            say("clean");
            if (iof_posix_shutdown(port) != 0)
                fatal("shutdown");
            boardctl(BOARDIOC_RESET, 0);
        } else if (strcmp(line, "power") == 0) {
            say("waiting for the power cut");
        }
    }
    return 0;
}
