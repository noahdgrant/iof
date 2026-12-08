/* The sample's link to IoF: the serial protocol of the custom protocol example
 * (connectors/serial-example/README.md), polled from one loop. It frames with
 * agent/examples/serial and does no I/O of its own: the program gives it a way to write
 * the port, hands it what it reads and polls it.
 *
 * It says HELLO, then sends the report serial_link_report_send took, and a CHECKIN when
 * nothing went for checkin_period_s. Each ACK is server contact (iof_core_contact). A
 * flag set goes to iof_core_receive. After a frame gets no ACK it says HELLO again, in
 * case the connector restarted.
 *
 * The build sets IOF_RECEIVE_BUFFER_SIZE, the largest flag set in bytes, and
 * IOF_SERIAL_REPORT_SIZE, the most bytes of report it sends. Neither has a default. Call
 * everything here from one thread. The link is one per program. */
#ifndef SERIAL_LINK_H
#define SERIAL_LINK_H

#include <stddef.h>
#include <stdint.h>

struct serial_link_config {
    /* The device ID the program gives the agent. Kept, not copied. */
    const char *device_id;
    /* Writes the bytes to the port. Bytes it can't write may be dropped: the frame's CRC
     * then fails and it is sent again. */
    void (*write)(const uint8_t *bytes, size_t len);
    /* The longest a flag change waits to reach the device, in seconds. Above 0. */
    uint32_t checkin_period_s;
    /* How long to wait for the connector's ACK of a frame, in milliseconds. Above 0. */
    uint32_t ack_timeout_ms;
};

/* What serial_link_report_send returns besides 0 and the codes of iof/core.h. */
enum { SERIAL_LINK_ERR_BUSY = -5 };

/* Starts the link, after iof_init succeeded; the next poll says HELLO. Returns 0, or
 * IOF_ERR_CONFIG, leaving the link stopped, for a missing or zero field, a check-in
 * period of more than 4294967 seconds, or a device ID that is empty or longer than
 * IOF_SERIAL_REPORT_SIZE. */
int serial_link_start(const struct serial_link_config *config);

/* Bytes read from the port. Ignored before the start. */
void serial_link_receive(const uint8_t *bytes, size_t len);

/* Call on every pass of the loop, with a count of milliseconds that wraps at 32 bits. It
 * ticks the core, with the link up or down, so a device that loses contact reverts its
 * flags on trial (IOF-32), and sends the next frame when one is due. Does nothing before
 * the start. */
void serial_link_poll(uint32_t now_ms);

/* Takes the pending report, for a later poll to send. The program calls it when its own
 * policy says (IOF-101). A report whose ACK does not come stays pending for the next
 * call. Returns 0 once the report is on its way; SERIAL_LINK_ERR_BUSY while the last one
 * waits; IOF_ERR_CONFIG before the start; or a code of iof_core_report_take, such as
 * IOF_ERR_NO_REPORT when nothing waits, which sends nothing (IOF-19). */
int serial_link_report_send(void);

#endif
