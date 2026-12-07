/* The serial example's agent transport for a firmware with no operating system, run from
 * its main loop (docs/custom-protocol.md; IOF-146, IOF-148). It carries flag sets and
 * reports in the frames connectors/serial-example/README.md defines. It knows no chip and
 * no HAL: the firmware gives it a way to write the UART, hands it each byte received and
 * polls it.
 *
 * It is built with the bare metal layer (iof/baremetal.h), which applies the flag sets
 * and ticks the core. The build sets, besides that layer's settings,
 * IOF_SERIAL_REPORT_SIZE: the most bytes of report it sends. It has no default. A flag set
 * is at most IOF_RECEIVE_BUFFER_SIZE.
 *
 * Everything here but iof_serial_receive is for the main loop only. There is one link per
 * firmware. */
#ifndef IOF_SERIAL_BAREMETAL_H
#define IOF_SERIAL_BAREMETAL_H

#include <stddef.h>
#include <stdint.h>

struct iof_serial_config {
    /* The device ID the firmware gives the agent; the HELLO frame names it. Kept, not
     * copied. */
    const char *device_id;
    /* Writes the bytes to the UART, and returns once they are on their way. */
    void (*write)(const uint8_t *bytes, size_t len);
    /* A check-in with nothing to report goes this often, in seconds: the longest a flag
     * change waits to reach the device. Above 0. */
    uint32_t checkin_period_s;
    /* How long to wait for the connector's ACK of a frame before the device sends the
     * next, in milliseconds. Above 0. */
    uint32_t ack_timeout_ms;
};

/* What iof_serial_report_send returns besides 0 and the codes of iof_core_report_take. */
enum { IOF_SERIAL_ERR_BUSY = -5 };

/* Starts the transport, after iof_init succeeded. The next poll sends HELLO, and its ACK
 * is the first server contact (iof_core_contact); every ACK after it is another. Returns
 * 0, or IOF_ERR_CONFIG, leaving the transport stopped, for a missing or zero field, a
 * check-in period of more than 4294967 seconds, or a device ID that is empty or longer
 * than IOF_SERIAL_REPORT_SIZE. */
int iof_serial_start(const struct iof_serial_config *config);

/* A byte arrived on the UART. May be called from the receive interrupt, from one context
 * only. It keeps room for the largest flag set's frame and one ACK, so a main loop that
 * is busy checking a signature loses nothing; a byte with no room is dropped, which the
 * frame's CRC then catches. Bytes before the start are dropped. */
void iof_serial_receive(uint8_t byte);

/* Call on every pass of the main loop, before iof_baremetal_poll, with the same count of
 * milliseconds. It takes the bytes received, hands a flag set to iof_baremetal_deliver,
 * and sends the next frame when one is due: HELLO, then a report that is waiting, else a
 * CHECKIN each period. It does not wait for anything but `write`. */
void iof_serial_poll(uint32_t now_ms);

/* Takes the pending report, for a later poll to send as a REPORT frame, delivered when
 * the connector ACKs it. The firmware calls it when its own policy says (IOF-101). A
 * report whose ACK does not come stays pending for the next call.
 *
 * Returns 0 once the report is on its way; IOF_SERIAL_ERR_BUSY while the last one waits
 * to be sent or ACKed; IOF_ERR_CONFIG before the start; or a code of
 * iof_core_report_take, such as IOF_ERR_NO_REPORT when nothing waits, which sends
 * nothing (IOF-19). A report larger than IOF_SERIAL_REPORT_SIZE gives
 * IOF_ERR_TOO_SMALL. */
int iof_serial_report_send(void);

#endif
