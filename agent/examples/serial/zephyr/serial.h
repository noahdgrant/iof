/* An agent transport over a UART, as an example of one for a protocol of your own
 * (docs/custom-protocol.md; IOF-83, IOF-146). It carries flag sets and reports in the
 * frames connectors/serial-example/README.md defines, and calls the agent core as
 * agent/core/include/iof/core.h says, with no change to the core.
 *
 * The firmware developer sets, before the build includes serial.c:
 * - IOF_SERIAL_RECEIVE_SIZE: the most bytes of flag set it takes. Match
 *   CONFIG_IOF_RECEIVE_BUFFER_SIZE;
 * - IOF_SERIAL_REPORT_SIZE: the most bytes of report it sends.
 * Neither has a default. The UART needs CONFIG_UART_INTERRUPT_DRIVEN. */
#ifndef IOF_SERIAL_H
#define IOF_SERIAL_H

#include <stdint.h>

#include <zephyr/device.h>

struct iof_serial_config {
	/* The UART the connector is on the other end of. */
	const struct device *uart;
	/* The device ID the firmware gives the agent; the HELLO frame names it. */
	const char *device_id;
	/* A check-in with nothing to report goes this often, in seconds: the longest a flag
	 * change waits to reach the device. Above 0, and in a build with a limit on time
	 * without server contact, shorter than CONFIG_IOF_CONTACT_SAVE_S: the transport
	 * calls iof_core_tick once a check-in, and that call saves the count. */
	uint32_t checkin_period_s;
	/* How long to wait for the connector's ACK of a frame before the device sends the
	 * next, in milliseconds. Above 0. */
	uint32_t ack_timeout_ms;
};

/* What iof_serial_report_send returns besides 0 and the codes of iof_core_report_take. */
enum { IOF_SERIAL_ERR_BUSY = -5 };

/* Starts the transport on two threads of its own, after iof_init succeeded. The first
 * thing it sends is HELLO, and its ACK is the first server contact (iof_core_contact).
 * Every ACK after it is another. A flag set the connector sends is given to the core
 * (iof_core_receive) on the receive thread, so the firmware's flag callbacks run there. A
 * flag reverted for lost contact calls them on the send thread (iof_core_tick).
 *
 * Returns 0; -EINVAL for a config with no UART, an empty or too long device ID or a zero
 * period or timeout; -ENODEV when the UART is not ready; or the UART's own error. */
int iof_serial_start(const struct iof_serial_config *config);

/* Sends the pending report as a REPORT frame, delivered when the connector ACKs it. The
 * firmware calls it when its own policy says (IOF-101), such as from
 * iof_app_report_ready. A report whose ACK does not come stays pending for the next call.
 *
 * Returns 0 once the report is on its way; IOF_SERIAL_ERR_BUSY while the last one waits
 * for its ACK; or a code of iof_core_report_take, such as IOF_ERR_NO_REPORT when nothing
 * waits, which sends nothing (IOF-19). A report larger than IOF_SERIAL_REPORT_SIZE
 * gives IOF_ERR_TOO_SMALL. */
int iof_serial_report_send(void);

#endif
