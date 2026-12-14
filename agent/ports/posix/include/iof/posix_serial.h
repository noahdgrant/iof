/* The serial transport for the POSIX platform layer, on Linux and NuttX (design/transports.md;
 * IOF-323, IOF-331): the link of the serial example, in the frames
 * connectors/serial/README.md defines, over a file descriptor. It uses only POSIX, so it
 * knows no board: the firmware opens the port, sets it to raw bytes at the connector's
 * speed and hands over the descriptor.
 *
 * The firmware calls iof_posix_serial_step over and over, from a thread of its choosing.
 * The step reads the port, calls iof_core_tick each second, with the link up or down, as
 * the POSIX platform layer does not (IOF-32), and sends the next frame when one is due:
 * HELLO, then a report that was asked for, else a CHECKIN when nothing went for
 * checkin_period_s. Each ACK is server contact (iof_core_contact). A flag set goes to
 * iof_core_receive in the stepping thread, so the signature check and the firmware's
 * flag callbacks run there. After a frame gets no ACK the transport says HELLO again, in
 * case the connector restarted.
 *
 * The build adds IOF_POSIX_SERIAL_SOURCES (sources.cmake) and sets
 * IOF_RECEIVE_BUFFER_SIZE, the largest flag set in bytes, and IOF_SERIAL_REPORT_SIZE, the
 * largest report it sends. Neither has a default. There is one link per program, and
 * every call but iof_posix_serial_report_send is for the stepping thread. */
#ifndef IOF_POSIX_SERIAL_H
#define IOF_POSIX_SERIAL_H

#include <stdint.h>

struct iof_posix_serial_config {
    /* The serial port, open for reading and writing. A write the port can't take now
     * blocks the step unless it is O_NONBLOCK, and then later steps send the rest of the
     * frame as the port takes it. */
    int fd;
    /* The device ID the firmware gives the agent; the HELLO frame names it. Kept, not
     * copied. */
    const char *device_id;
    /* The longest a flag change waits to reach the device, in seconds. Above 0. */
    uint32_t checkin_period_s;
    /* How long to wait for the connector's ACK of a whole frame, in milliseconds, and for
     * a full port to take more of one before it is given up on. Above 0. */
    uint32_t ack_timeout_ms;
    /* A count of milliseconds that never goes back, but may wrap. */
    uint32_t (*now_ms)(void);
};

/* Starts the link, after iof_init succeeded; the next step says HELLO. Returns 0, or
 * IOF_ERR_CONFIG, leaving the link stopped, for a negative fd, a missing or zero field, a
 * check-in period of more than 4294967 seconds, or a device ID that is empty or longer
 * than IOF_SERIAL_REPORT_SIZE. */
int iof_posix_serial_start(const struct iof_posix_serial_config *config);

/* Waits up to wait_ms, at least 0, for bytes, handles what came, ticks the agent and
 * sends the next frame when one is due. Returns 0, or -1 when the link is not started or
 * the port failed or closed. A -1 may come at once and need not tick the agent: a
 * firmware that goes on without the port calls iof_core_tick itself and waits between
 * calls. */
int iof_posix_serial_step(int wait_ms);

/* Asks for the pending report to go: a later step sends it as a REPORT frame, delivered
 * when the connector ACKs it. The firmware calls it when its own policy says (IOF-101),
 * such as from iof_app_report_ready, and again for a report whose ACK did not come, which
 * stays pending. With nothing pending, or a report larger than IOF_SERIAL_REPORT_SIZE,
 * nothing is sent (IOF-19). May be called from any thread, and before the start. */
void iof_posix_serial_report_send(void);

#endif
