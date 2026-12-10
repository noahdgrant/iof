/* The BLE transport of the Zephyr package (design: ble v1; IOF-83, IOF-142 to IOF-144). It
 * uses the application's own Bluetooth stack: the application calls bt_enable, and the
 * transport adds one GATT service, which a gateway in radio range uses to carry flag sets
 * and reports (the design's "The service"):
 * - Device ID, read: the ID given to iof_ble_init;
 * - Flag Set, write: a flag set in chunks. Once all of it has arrived the write is
 *   answered and the core checks it on the system work queue, so the firmware's flag
 *   callbacks run there. Acceptance or refusal comes in the report. A write that breaks
 *   the chunk rules, or that arrives while the core still checks the last set, is
 *   answered with an ATT error and the set it belongs to is dropped;
 * - Report, notify: the report in chunks;
 * - Control, write: one opcode (Delivered, Refused, Contact).
 *
 * The transport serves one gateway at a time and disconnects any other that connects.
 * A flag set longer than CONFIG_IOF_RECEIVE_BUFFER_SIZE is dropped. */
#ifndef IOF_BLE_H
#define IOF_BLE_H

#include <zephyr/bluetooth/bluetooth.h>

#include "iof/transport.h"

/* Registers the transport's connection callbacks and keeps `device_id`, which must outlive
 * the transport and be the ID given to iof_init. Call it once, after iof_init and
 * bt_enable. Returns 0, or -EINVAL for a null or empty ID or one longer than 255 bytes. */
int iof_ble_init(const char *device_id);

/* Starts advertising the IoF service, connectable, with `param`. The firmware calls it when
 * its own policy says a device should reach IoF (IOF-101); a gateway that sees the
 * advertisement connects and the contact begins: on its subscription to Report the
 * transport notifies the pending report, or a message of no bytes when none waits. Returns
 * 0, or what bt_le_adv_start returns. */
int iof_ble_advertise(const struct bt_le_adv_param *param);

/* Stops advertising. Returns 0, or what bt_le_adv_stop returns. */
int iof_ble_advertise_stop(void);

/* Notifies the pending report on the open connection, for the firmware to call when its
 * own policy says, such as from iof_app_report_ready, after the gateway has answered the
 * first message. A report that is never answered with Delivered stays pending, and goes
 * again at the next contact.
 *
 * Returns 0 once the report is on its way; IOF_ERR_BUSY while the last one waits for
 * Delivered or Refused; IOF_ERR_SEND when no gateway is connected and subscribed; or a code
 * of iof_core_report_take, such as IOF_ERR_NO_REPORT when nothing waits, which sends
 * nothing. A report larger than CONFIG_IOF_BLE_REPORT_SIZE gives IOF_ERR_TOO_SMALL. */
int iof_ble_report_send(void);

#endif
