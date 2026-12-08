/* The sample's link to IoF: the serial protocol of the custom protocol example
 * (connectors/serial-example/README.md) over a file descriptor, such as a NuttX serial
 * device the firmware has opened and set to raw bytes. It frames with
 * agent/examples/serial and uses only POSIX, so it knows no board.
 *
 * The firmware calls serial_link_step from its main loop. The link says HELLO, then sends
 * the pending report as soon as one waits (the sample's report policy, IOF-101), and a
 * CHECKIN when nothing went for checkin_period_s. Each ACK is server contact
 * (iof_core_contact). A flag set goes to iof_core_receive, in the caller's thread, so the
 * signature check runs there. The step also calls iof_core_tick, with the link up or
 * down, since the POSIX platform layer does not (IOF-32). After a frame gets no ACK the
 * link says HELLO again, in case the connector restarted.
 *
 * The build sets IOF_RECEIVE_BUFFER_SIZE, the largest flag set, and
 * IOF_SERIAL_REPORT_SIZE, the largest report. Neither has a default. Call everything
 * here, serial_link_report_ready too, from one thread. There is one link per firmware. */
#ifndef SERIAL_LINK_H
#define SERIAL_LINK_H

#include <stdint.h>

struct serial_link_config {
    /* The serial device, open for reading and writing. */
    int fd;
    /* The device ID the firmware gives the agent. Kept, not copied. */
    const char *device_id;
    /* The longest a flag change waits to reach the device, in seconds. Above 0. */
    uint32_t checkin_period_s;
    /* How long to wait for the connector's ACK, in milliseconds. Above 0. */
    uint32_t ack_timeout_ms;
    /* A count of milliseconds that never goes back, but may wrap. */
    uint32_t (*now_ms)(void);
};

/* Starts the link, after iof_init succeeded; the next step says HELLO. Returns 0, or
 * IOF_ERR_CONFIG, leaving the link stopped, for a negative fd, a missing or zero field, a
 * check-in period of more than 4294967 seconds, or a device ID that is empty or longer
 * than IOF_SERIAL_REPORT_SIZE. */
int serial_link_start(const struct serial_link_config *config);

/* Waits up to wait_ms for bytes, handles what came, ticks the agent each second and sends
 * the next frame when one is due. Returns 0, or -1 when the link is not started or the
 * device failed or closed, which may return at once: wait before the next step. */
int serial_link_step(int wait_ms);

/* Call from iof_app_report_ready: the next step sends the report. */
void serial_link_report_ready(void);

#endif
