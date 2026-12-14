/* What the BLE transport's host test sets and reads in the stand-ins for NimBLE and
 * FreeRTOS. */
#ifndef NIMBLE_STUB_H
#define NIMBLE_STUB_H
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "freertos/FreeRTOS.h"
#include "host/ble_hs.h"

/* Clears what the stand-ins recorded and what the test set. */
void stub_reset(void);

/* The GATT services registered, or NULL. Registering fails while `fail` is set. */
const struct ble_gatt_svc_def *stub_services(void);
void stub_fail_registration(bool fail);

/* Runs the task once around its loop: it wakes, does its work and waits again. Returns
 * the ticks it asked to wait for. */
TickType_t stub_run_task(void);
/* How often the task was notified, and what it was created with. */
unsigned stub_notifications(void);
UBaseType_t stub_task_priority(void);
uint32_t stub_task_stack(void);
/* Whether the transport holds its mutex. */
bool stub_lock_held(void);

void stub_set_mtu(uint16_t mtu);
void stub_set_encrypted(bool encrypted);
/* The next `count` notifications fail for want of a buffer: at the allocation, or at the
 * send. */
void stub_fail_mbuf(unsigned count);
void stub_fail_notify(unsigned count);
/* The notifications sent since the last call of stub_reset or stub_clear_notified. */
size_t stub_notified(void);
size_t stub_notified_len(size_t i);
const uint8_t *stub_notified_data(size_t i);
uint16_t stub_notified_conn(size_t i);
uint16_t stub_notified_handle(size_t i);
void stub_clear_notified(void);

/* The last connection the transport terminated, or BLE_HS_CONN_HANDLE_NONE. */
uint16_t stub_terminated(void);

/* What the last advertising was started and set up with. */
struct stub_advertising {
    bool on;
    uint8_t own_addr_type;
    int32_t duration_ms;
    struct ble_gap_adv_params params;
    ble_gap_event_fn *cb;
    void *arg;
    uint8_t flags;
    uint8_t uuid[16];
    uint8_t uuids;
};
const struct stub_advertising *stub_advertising(void);
void stub_fail_adv_fields(int rc);
#endif
