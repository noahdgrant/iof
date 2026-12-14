/* The serial example's agent transport on ThreadX (docs/custom-protocol.md; IOF-146,
 * IOF-147, IOF-332): the link of the FreeRTOS port's iof/freertos_serial.h, on the ThreadX
 * layer's transport (iof/threadx.h), whose thread gives each flag set to the core and calls
 * iof_core_tick with the link up or down. It carries the frames connectors/serial/README.md
 * defines and drives no hardware: the firmware writes the bytes out and hands in the
 * bytes that arrive.
 *
 * The firmware developer sets, beside what iof/threadx.h asks for:
 * - IOF_SERIAL_THREAD_STACK_BYTES: the link thread's stack, in bytes;
 * - IOF_SERIAL_RX_QUEUE_BYTES: the received bytes that can wait for the link thread. Each
 *   takes a ULONG of memory. A byte from an interrupt that finds the queue full is
 *   dropped, and the frame's CRC then catches it.
 * Neither has a default. IOF_RECEIVE_BUFFER_SIZE is also the largest flag set the link
 * takes, and IOF_THREADX_REPORT_SIZE the largest report it sends. */
#ifndef IOF_SERIAL_THREADX_H
#define IOF_SERIAL_THREADX_H

#include <stddef.h>
#include <stdint.h>

#include "iof/threadx.h"

struct iof_serial_config {
    /* The device ID the firmware gives the agent; the HELLO frame names it. Kept, not
     * copied. */
    const char *device_id;
    /* A check-in with nothing to report goes this often, in seconds: the longest a flag
     * change waits to reach the device. Above 0. */
    uint32_t checkin_period_s;
    /* How long to wait for the connector's ACK of a frame before the device sends the
     * next, in milliseconds. Above 0, and rounded up to whole ticks. */
    uint32_t ack_timeout_ms;
    /* Writes a frame to the serial port, on the link thread. Bytes it cannot write are
     * lost, and the missing ACK makes the link try again. */
    void (*write)(void *ctx, const uint8_t *bytes, size_t len);
    void *ctx;
};

/* Starts the ThreadX transport's thread at `agent_priority` and the link's own thread at
 * `link_priority`, where 0 is the highest, after iof_init succeeded. Call from a thread.
 * Give the link the higher priority (the smaller number): the agent's thread checks
 * signatures, and the link must keep reading while it does. The first thing the link sends
 * is HELLO, and its ACK is the first server contact (iof_core_contact); every ACK after it
 * is another.
 *
 * Returns 0; IOF_ERR_CONFIG for a config with no write, an empty or too long device ID,
 * a zero period or timeout, a priority of TX_MAX_PRIORITIES or more, or when a transport
 * is already started. */
int iof_serial_start(const struct iof_serial_config *config, UINT link_priority,
                     UINT agent_priority);

/* Asks the link thread to send the pending report as a REPORT frame, delivered when the
 * connector ACKs it. The firmware calls it when its own policy says (IOF-101), such as
 * from iof_app_report_ready, and again for a report whose ACK did not come, which stays
 * pending. With nothing pending, nothing is sent (IOF-19). Not for an interrupt. Use this
 * and never iof_threadx_report_send, whose caller would write to the port beside the
 * link thread. */
void iof_serial_report_send(void);

/* The bytes that arrive come in by one of the two calls below.
 *
 * The serial port's receive interrupt hands in each byte. It never waits. Ignored before
 * iof_serial_start. */
void iof_serial_received_from_isr(uint8_t byte);

/* A thread that reads the port from a driver's buffer hands in what it read. It waits
 * while the queue is full, so no byte is lost, and so must not be the link thread or an
 * interrupt. Ignored before iof_serial_start. */
void iof_serial_received(const uint8_t *bytes, size_t len);

#endif
