/* The serial example's agent transport on FreeRTOS (docs/custom-protocol.md; IOF-60,
 * IOF-146): the link of the Zephyr port's iof/serial.h, on the FreeRTOS layer's
 * transport (iof/freertos.h), whose task gives each flag set to the core and calls
 * iof_core_tick with the link up or down. It carries the frames connectors/serial/README.md
 * defines and drives no hardware: the firmware writes the bytes out and hands in the
 * bytes that arrive.
 *
 * The firmware developer sets, beside what iof/freertos.h asks for:
 * - IOF_SERIAL_TASK_STACK_WORDS: the link task's stack, in words;
 * - IOF_SERIAL_RX_QUEUE_BYTES: the received bytes that can wait for the link task. A
 *   byte from an interrupt that finds the queue full is dropped, and the frame's CRC then
 *   catches it.
 * Neither has a default. IOF_RECEIVE_BUFFER_SIZE is also the largest flag set the link
 * takes, and IOF_FREERTOS_REPORT_SIZE the largest report it sends. */
#ifndef IOF_SERIAL_FREERTOS_H
#define IOF_SERIAL_FREERTOS_H

#include <stddef.h>
#include <stdint.h>

#include "iof/freertos.h"

struct iof_serial_config {
    /* The device ID the firmware gives the agent; the HELLO frame names it. Kept, not
     * copied. */
    const char *device_id;
    /* A check-in with nothing to report goes this often, in seconds: the longest a flag
     * change waits to reach the device. Above 0. */
    uint32_t checkin_period_s;
    /* How long to wait for the connector's ACK of a frame before the device sends the
     * next, in milliseconds. At least one tick. */
    uint32_t ack_timeout_ms;
    /* Writes a frame to the serial port, on the link task. Bytes it cannot write are
     * lost, and the missing ACK makes the link try again. */
    void (*write)(void *ctx, const uint8_t *bytes, size_t len);
    void *ctx;
};

/* Starts the FreeRTOS transport's task at `agent_priority` and the link's own task at
 * `link_priority`, after iof_init succeeded. Give the link the higher priority: the
 * agent's task checks signatures, and the link must keep reading while it does. The first
 * thing the link sends is HELLO, and its ACK is the first server contact
 * (iof_core_contact); every ACK after it is another.
 *
 * Returns 0; IOF_ERR_CONFIG for a config with no write, an empty or too long device ID,
 * a zero period or timeout, or when a transport is already started. */
int iof_serial_start(const struct iof_serial_config *config, UBaseType_t link_priority,
                     UBaseType_t agent_priority);

/* Asks the link task to send the pending report as a REPORT frame, delivered when the
 * connector ACKs it. The firmware calls it when its own policy says (IOF-101), such as
 * from iof_app_report_ready, and again for a report whose ACK did not come, which stays
 * pending. With nothing pending, nothing is sent (IOF-19). Not for an interrupt. Use this
 * and never iof_freertos_report_send, whose caller would write to the port beside the
 * link task. */
void iof_serial_report_send(void);

/* The bytes that arrive come in by one of the two calls below.
 *
 * The serial port's receive interrupt hands in each byte, at a priority that may call
 * FreeRTOS's FromISR functions. Sets *woken as those do. Ignored before
 * iof_serial_start. */
void iof_serial_received_from_isr(uint8_t byte, BaseType_t *woken);

/* A task that reads the port from a driver's buffer, as on ESP-IDF, hands in what it read.
 * It waits while the queue is full, so no byte is lost, and so must not be the link task
 * or an interrupt. Ignored before iof_serial_start. */
void iof_serial_received(const uint8_t *bytes, size_t len);

#endif
