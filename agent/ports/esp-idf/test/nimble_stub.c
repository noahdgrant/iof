/* The stand-ins for NimBLE and FreeRTOS of the BLE transport's host test. */
#include <setjmp.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "freertos/semphr.h"
#include "freertos/task.h"
#include "nimble_stub.h"

#define NOTIFIED_MAX 64

static const struct ble_gatt_svc_def *services;
static bool fail_registration;
static uint16_t next_handle;

static TaskFunction_t task_fn;
static void *task_arg;
static UBaseType_t task_priority;
static uint32_t task_stack_depth;
static StaticTask_t *task_handle;
static unsigned notifications, takes;
static TickType_t waited;
static jmp_buf task_waits;
static int lock_depth;

static uint16_t mtu;
static bool encrypted;
static unsigned fail_mbuf, fail_notify;
static struct os_mbuf mbuf;
static struct {
    struct os_mbuf om;
    uint16_t conn, handle;
} notified[NOTIFIED_MAX];
static size_t notified_count;
static uint16_t terminated;
static struct stub_advertising advertising;
static int fail_adv_fields;

void stub_reset(void)
{
    services = NULL;
    fail_registration = false;
    next_handle = 10;
    notifications = 0;
    fail_mbuf = fail_notify = 0;
    notified_count = 0;
    mtu = 23;
    encrypted = false;
    terminated = BLE_HS_CONN_HANDLE_NONE;
    memset(&advertising, 0, sizeof(advertising));
    fail_adv_fields = 0;
}

const struct ble_gatt_svc_def *stub_services(void) { return services; }
void stub_fail_registration(bool fail) { fail_registration = fail; }

int ble_gatts_count_cfg(const struct ble_gatt_svc_def *defs)
{
    (void)defs;
    return fail_registration ? BLE_HS_ENOMEM : 0;
}

int ble_gatts_add_svcs(const struct ble_gatt_svc_def *svcs)
{
    services = svcs;
    /* NimBLE gives each value handle when the host starts. */
    for (const struct ble_gatt_chr_def *c = svcs->characteristics; c->uuid != NULL;
         c++, next_handle++)
        if (c->val_handle != NULL)
            *c->val_handle = next_handle;
    return 0;
}

/* The test is one thread, so every take is by the task that holds the mutex: a second
 * take of a plain one, or a plain call on a recursive one, hangs or asserts on a device. */
static void require(bool ok, const char *what)
{
    if (!ok) {
        printf("mutex: %s\n", what);
        fflush(stdout);
        abort();
    }
}

static SemaphoreHandle_t create(StaticSemaphore_t *storage, int recursive)
{
    storage->depth = 0;
    storage->recursive = recursive;
    return storage;
}

static int lock(SemaphoreHandle_t h, int recursive)
{
    require(h->recursive == recursive, "the take does not match its kind");
    require(recursive || h->depth == 0, "taken again by the task that holds it");
    h->depth++;
    lock_depth++;
    return pdTRUE;
}

static int unlock(SemaphoreHandle_t h, int recursive)
{
    require(h->recursive == recursive, "the give does not match its kind");
    require(h->depth > 0, "given while not held");
    h->depth--;
    lock_depth--;
    return pdTRUE;
}

SemaphoreHandle_t xSemaphoreCreateMutexStatic(StaticSemaphore_t *storage)
{
    return create(storage, 0);
}

int xSemaphoreTake(SemaphoreHandle_t h, TickType_t ticks)
{
    (void)ticks;
    return lock(h, 0);
}

int xSemaphoreGive(SemaphoreHandle_t h) { return unlock(h, 0); }

SemaphoreHandle_t xSemaphoreCreateRecursiveMutexStatic(StaticSemaphore_t *storage)
{
    return create(storage, 1);
}

int xSemaphoreTakeRecursive(SemaphoreHandle_t h, TickType_t ticks)
{
    (void)ticks;
    return lock(h, 1);
}

int xSemaphoreGiveRecursive(SemaphoreHandle_t h) { return unlock(h, 1); }

bool stub_lock_held(void) { return lock_depth != 0; }

TaskHandle_t xTaskCreateStatic(TaskFunction_t fn, const char *name, uint32_t stack_depth,
                               void *arg, UBaseType_t priority, StackType_t *stack,
                               StaticTask_t *storage)
{
    (void)name;
    (void)stack;
    task_fn = fn;
    task_arg = arg;
    task_stack_depth = stack_depth;
    task_priority = priority;
    task_handle = storage;
    return storage;
}

int xTaskNotifyGive(TaskHandle_t task)
{
    if (task == task_handle)
        notifications++;
    return pdTRUE;
}

/* The first wait of a run returns, and the second leaves the task. */
uint32_t ulTaskNotifyTake(int clear, TickType_t ticks)
{
    (void)clear;
    if (takes++ == 0)
        return 1;
    waited = ticks;
    longjmp(task_waits, 1);
}

TickType_t stub_run_task(void)
{
    takes = 0;
    if (setjmp(task_waits) == 0)
        task_fn(task_arg);
    return waited;
}

unsigned stub_notifications(void) { return notifications; }
UBaseType_t stub_task_priority(void) { return task_priority; }
uint32_t stub_task_stack(void) { return task_stack_depth; }

void stub_set_mtu(uint16_t value) { mtu = value; }
void stub_set_encrypted(bool value) { encrypted = value; }
uint16_t ble_att_mtu(uint16_t conn_handle) { (void)conn_handle; return mtu; }

int os_mbuf_append(struct os_mbuf *om, const void *data, uint16_t len)
{
    if ((size_t)om->len + len > sizeof(om->data))
        return BLE_HS_ENOMEM;
    memcpy(&om->data[om->len], data, len);
    om->len += len;
    return 0;
}

struct os_mbuf *ble_hs_mbuf_from_flat(const void *buf, uint16_t len)
{
    if (fail_mbuf > 0) {
        fail_mbuf--;
        return NULL;
    }
    mbuf.len = len;
    memcpy(mbuf.data, buf, len);
    return &mbuf;
}

int ble_hs_mbuf_to_flat(const struct os_mbuf *om, void *flat, uint16_t max_len,
                        uint16_t *out_copy_len)
{
    if (om->len > max_len)
        return BLE_HS_EINVAL;
    memcpy(flat, om->data, om->len);
    *out_copy_len = om->len;
    return 0;
}

void stub_fail_mbuf(unsigned count) { fail_mbuf = count; }
void stub_fail_notify(unsigned count) { fail_notify = count; }

int ble_gatts_notify_custom(uint16_t conn_handle, uint16_t att_handle, struct os_mbuf *om)
{
    if (fail_notify > 0) {
        fail_notify--;
        return BLE_HS_ENOMEM;
    }
    if (notified_count < NOTIFIED_MAX) {
        notified[notified_count].om = *om;
        notified[notified_count].conn = conn_handle;
        notified[notified_count].handle = att_handle;
        notified_count++;
    }
    return 0;
}

size_t stub_notified(void) { return notified_count; }
size_t stub_notified_len(size_t i) { return notified[i].om.len; }
const uint8_t *stub_notified_data(size_t i) { return notified[i].om.data; }
uint16_t stub_notified_conn(size_t i) { return notified[i].conn; }
uint16_t stub_notified_handle(size_t i) { return notified[i].handle; }
void stub_clear_notified(void) { notified_count = 0; }

int ble_gap_conn_find(uint16_t handle, struct ble_gap_conn_desc *out)
{
    memset(out, 0, sizeof(*out));
    out->conn_handle = handle;
    out->sec_state.encrypted = encrypted;
    return 0;
}

int ble_gap_terminate(uint16_t conn_handle, uint8_t hci_reason)
{
    (void)hci_reason;
    terminated = conn_handle;
    return 0;
}

uint16_t stub_terminated(void) { return terminated; }

int ble_gap_adv_set_fields(const struct ble_hs_adv_fields *fields)
{
    if (fail_adv_fields != 0)
        return fail_adv_fields;
    advertising.flags = fields->flags;
    advertising.uuids = fields->num_uuids128;
    memcpy(advertising.uuid, fields->uuids128[0].value, sizeof(advertising.uuid));
    return 0;
}

void stub_fail_adv_fields(int rc) { fail_adv_fields = rc; }

int ble_gap_adv_start(uint8_t own_addr_type, const void *direct_addr, int32_t duration_ms,
                      const struct ble_gap_adv_params *params, ble_gap_event_fn *cb, void *arg)
{
    (void)direct_addr;
    advertising.on = true;
    advertising.own_addr_type = own_addr_type;
    advertising.duration_ms = duration_ms;
    advertising.params = *params;
    advertising.cb = cb;
    advertising.arg = arg;
    return 0;
}

int ble_gap_adv_stop(void)
{
    advertising.on = false;
    return 0;
}

const struct stub_advertising *stub_advertising(void) { return &advertising; }
