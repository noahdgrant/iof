/* The sample's link to IoF: the serial protocol of the custom protocol example
 * (connectors/serial-example/README.md) on a ThreadX thread, over the ThreadX port's
 * transport. It frames with agent/examples/serial, and knows no chip: the firmware gives
 * it a way to write the UART and hands it each byte received.
 *
 * The thread says HELLO, then sends the pending report as soon as one waits, and a
 * CHECKIN when nothing went for checkin_period_s. Each ACK is server contact
 * (iof_core_contact). A flag set goes to the port's iof_threadx_deliver, whose thread
 * applies it and calls iof_core_tick, with the link up or down (IOF-32). After a frame
 * gets no ACK the thread says HELLO again, in case the connector restarted.
 *
 * The build sets IOF_RECEIVE_BUFFER_SIZE and IOF_THREADX_REPORT_SIZE, as for the port
 * (iof/threadx.h). The link is one per firmware. */
#ifndef SERIAL_LINK_H
#define SERIAL_LINK_H

#include <stddef.h>
#include <stdint.h>

#include "tx_api.h"

struct serial_link_config {
    /* The device ID the firmware gives the agent. Kept, not copied. */
    const char *device_id;
    /* Writes the bytes to the UART, on the link's thread, and returns once they are on
     * their way. */
    void (*write)(const uint8_t *bytes, size_t len);
    /* The longest a flag change waits to reach the device, in seconds. Above 0. */
    uint32_t checkin_period_s;
    /* How long to wait for the connector's ACK, in milliseconds. Above 0. */
    uint32_t ack_timeout_ms;
    /* The priorities of the link's thread and of the port's transport thread. Give the
     * link's the higher (the smaller number), so it takes bytes while a set is checked. */
    UINT link_priority;
    UINT agent_priority;
};

/* Starts the port's transport and the link's thread. Call from a thread, after iof_init
 * succeeded. Returns 0, or IOF_ERR_CONFIG for a missing or zero field, a device ID that
 * is empty or longer than IOF_THREADX_REPORT_SIZE, a second start, or a priority
 * ThreadX refuses. */
int serial_link_start(const struct serial_link_config *config);

/* A byte arrived on the UART. For the receive interrupt, or a thread. Bytes before the
 * start, and bytes the thread has no room for, are dropped: the frame's CRC then fails
 * and it is sent again. */
void serial_link_receive(uint8_t byte);

/* Call from iof_app_report_ready: the thread sends the report at once. */
void serial_link_report_ready(void);

#endif
