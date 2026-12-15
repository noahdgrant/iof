/* The BLE transport of the ESP-IDF component, on NimBLE (design/transports.md, "BLE on
 * ESP-IDF"; IOF-329). It adds the GATT service of design/ble.md, which a gateway in radio
 * range uses to carry flag sets and reports (the design's "The service"):
 * - Device ID, read: the ID given to iof_ble_init;
 * - Flag Set, write: a flag set in chunks. Once all of it has arrived the write is
 *   answered and the transport's task has the core check it, so the firmware's flag
 *   callbacks run there. Acceptance or refusal comes in the report. A write that breaks
 *   the chunk rules, or that arrives while the core still checks the last set, is
 *   answered with an ATT error;
 * - Report, notify: the report in chunks;
 * - Control, write: one opcode (Delivered, Refused, Contact).
 *
 * It is built only with CONFIG_IOF_BLE, on NimBLE; Bluedroid is not supported. The
 * application owns the NimBLE host: it starts it, and sets its security. It:
 * - calls iof_ble_init after iof_init, nimble_port_init and ble_svc_gap_init or the like,
 *   and before nimble_port_freertos_init, because NimBLE takes no service once the host
 *   runs;
 * - calls iof_ble_advertise once the host has synced, with a GAP event callback of its
 *   own, which passes each event to iof_ble_gap_event;
 * - calls iof_ble_report_send when its own policy says, such as from
 *   iof_app_report_ready.
 *
 * Your flag callbacks and iof_app_report_ready run on the transport's task as it has a set
 * checked, and can run on NimBLE's host task as it handles a write to Control. There the
 * transport holds its lock: iof_ble_report_send may be called, but a callback must not wait
 * for anything another task holds while that task calls the transport.
 *
 * The task also calls iof_core_tick, each CONFIG_IOF_TICK_S seconds, so a firmware
 * that reaches IoF only over BLE does not start the one of iof/freertos_task.h. The calls the
 * NimBLE host task makes into the agent write to NVS, so its stack
 * (CONFIG_BT_NIMBLE_HOST_TASK_STACK_SIZE) carries them.
 *
 * The transport serves one gateway at a time and disconnects any other whose events it is
 * given. A flag set longer than CONFIG_IOF_RECEIVE_BUFFER_SIZE is dropped. */
#ifndef IOF_ESP_IDF_BLE_H
#define IOF_ESP_IDF_BLE_H

#include <stdint.h>

#include "host/ble_gap.h"

#include "iof/freertos_task.h"

/* Registers the service with NimBLE, starts the transport's task at `priority`, with a
 * stack of CONFIG_IOF_BLE_TASK_STACK, and keeps `device_id`, which must outlive the
 * transport and be the ID given to iof_init. Call it once. Returns 0, or IOF_ERR_CONFIG
 * for a null or empty ID or one longer than 255 bytes, for a second call, or when NimBLE
 * takes no service. */
int iof_ble_init(const char *device_id, UBaseType_t priority);

/* Starts advertising the IoF service with `params`, which the firmware makes connectable,
 * until iof_ble_advertise_stop or a connection. It sets the advertising data: the
 * flags and the service's UUID. `on_event` is the firmware's GAP event callback, which
 * NimBLE calls with `arg` for the advertising and the connection it leads to. The
 * firmware calls this when its own policy says a device should reach IoF (IOF-101); a
 * gateway that sees the advertisement connects and the contact begins: on its
 * subscription to Report the transport notifies the pending report, or a message of no
 * bytes when none waits. Returns 0, BLE_HS_EINVAL for a missing argument or before
 * iof_ble_init, or what NimBLE's calls return. */
int iof_ble_advertise(uint8_t own_addr_type, const struct ble_gap_adv_params *params,
                      ble_gap_event_fn *on_event, void *arg);

/* Stops advertising. Returns 0, or what ble_gap_adv_stop returns. */
int iof_ble_advertise_stop(void);

/* A GAP event of a connection, for the firmware's callback to pass on: the transport acts
 * on a connection, a disconnection, a subscription and a change of encryption, and
 * ignores the rest. */
void iof_ble_gap_event(const struct ble_gap_event *event);

/* Notifies the pending report on the open connection, for the firmware to call when its
 * own policy says, after the gateway has answered the first message. A report that is
 * never answered with Delivered stays pending, and goes again at the next contact.
 *
 * Returns 0 once the report is on its way; IOF_ERR_BUSY while the last one waits for
 * Delivered or Refused; IOF_ERR_SEND when no gateway is connected and subscribed, or
 * before the link is encrypted when CONFIG_IOF_BLE_REQUIRE_ENCRYPTION is set;
 * IOF_ERR_CONFIG before iof_ble_init; or a code of iof_core_report_take, such as
 * IOF_ERR_NO_REPORT when nothing waits, which sends nothing. A report larger than
 * CONFIG_IOF_BLE_REPORT_SIZE gives IOF_ERR_TOO_SMALL. */
int iof_ble_report_send(void);

#endif
