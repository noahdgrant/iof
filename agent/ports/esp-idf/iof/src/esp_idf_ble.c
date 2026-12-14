/* The BLE transport of the ESP-IDF component (design/ble.md). The rules are in the core's
 * ble_link.c; this file is the NimBLE GATT service, the connection around it and the task
 * that has the core check each flag set, off the NimBLE host task. */
#include "iof/esp_idf_ble.h"

#include <stdbool.h>
#include <string.h>

#include "esp_log.h"
#include "freertos/semphr.h"
#include "freertos/task.h"
#include "host/ble_hs.h"

#include "iof/ble_link.h"

#ifndef IOF_BLE_TASK_STACK
#error "Define IOF_BLE_TASK_STACK, the BLE transport task's stack (see iof/esp_idf_ble.h)"
#endif
#ifndef IOF_BLE_REPORT_SIZE
#error "Define IOF_BLE_REPORT_SIZE, the largest report in bytes (see iof/esp_idf_ble.h)"
#endif
#ifndef IOF_RECEIVE_BUFFER_SIZE
#error "Define IOF_RECEIVE_BUFFER_SIZE, the largest flag set in bytes (see iof/esp_idf_ble.h)"
#endif
#ifndef IOF_FREERTOS_TICK_S
#error "Define IOF_FREERTOS_TICK_S, the seconds between iof_core_tick calls (see iof/esp_idf_ble.h)"
#endif

#define TICK_PERIOD ((TickType_t)IOF_FREERTOS_TICK_S * configTICK_RATE_HZ)

#ifdef IOF_BLE_REQUIRE_ENCRYPTION
#define READ_FLAGS (BLE_GATT_CHR_F_READ | BLE_GATT_CHR_F_READ_ENC)
#define WRITE_FLAGS (BLE_GATT_CHR_F_WRITE | BLE_GATT_CHR_F_WRITE_ENC)
#else
#define READ_FLAGS BLE_GATT_CHR_F_READ
#define WRITE_FLAGS BLE_GATT_CHR_F_WRITE
#endif

static const char *const TAG = "iof_ble";

/* The UUIDs of design/ble.md, 6f1f000N-5a3c-4c1e-9b7a-2d4e8c0a1f00, last byte first. They
 * are fixed, because every gateway has to find every device. */
#define IOF_UUID(n)                                                                           \
    BLE_UUID128_INIT(0x00, 0x1f, 0x0a, 0x8c, 0x4e, 0x2d, 0x7a, 0x9b, 0x1e, 0x4c, 0x3c, 0x5a, \
                     (n), 0x00, 0x1f, 0x6f)
static const ble_uuid128_t service_uuid = IOF_UUID(1);
static const ble_uuid128_t device_id_uuid = IOF_UUID(2);
static const ble_uuid128_t flag_set_uuid = IOF_UUID(3);
static const ble_uuid128_t report_uuid = IOF_UUID(4);
static const ble_uuid128_t control_uuid = IOF_UUID(5);

static const char *device_id;
static uint16_t report_handle;

static uint8_t set_buffer[IOF_RECEIVE_BUFFER_SIZE];
static uint8_t report_buffer[IOF_BLE_REPORT_SIZE];
static struct iof_ble_link link;

/* Guards link and everything down to message_number. It is not held while the core checks
 * a set. It is held while a write to Control goes to the core, which may call the firmware
 * there, and the firmware may call iof_ble_report_send: so it is recursive. */
static StaticSemaphore_t lock_storage;
static SemaphoreHandle_t lock;
/* The gateway being served, whether it has asked for notifications of Report, and
 * whether it gets them. */
static uint16_t active = BLE_HS_CONN_HANDLE_NONE;
static bool notifying;
static bool serving;
/* From the last chunk of a set until the task has had the core check it. */
static bool checking;
/* Rises when a message begins and when the gateway goes, so that a chunk not yet sent
 * does not outlive its message. */
static uint32_t message_number;

static StaticTask_t task_storage;
static StackType_t task_stack[IOF_BLE_TASK_STACK] __attribute__((aligned(16)));
static TaskHandle_t task;

static void take(void)
{
    (void)xSemaphoreTakeRecursive(lock, portMAX_DELAY);
}

static void give(void)
{
    (void)xSemaphoreGiveRecursive(lock);
}

static void wake(void)
{
    (void)xTaskNotifyGive(task);
}

/* Has the core check a whole set. It runs without the lock, so that NimBLE's host task
 * goes on answering: while `checking` is set no write touches the set. */
static void check_set(void)
{
    take();
    bool due = checking;
    give();
    if (!due)
        return;
    (void)iof_ble_link_check_set(&link);
    take();
    checking = false;
    give();
}

/* Notifies the chunks of the message begun. False when NimBLE has no buffer for one,
 * which is kept and sent again. */
static bool send_chunks(void)
{
    static uint8_t chunk[BLE_ATT_ATTR_MAX_LEN];
    static size_t len;
    static uint32_t chunk_message;

    for (;;) {
        uint16_t conn = BLE_HS_CONN_HANDLE_NONE;

        take();
        if (chunk_message != message_number)
            len = 0;
        if (serving) {
            conn = active;
            if (len == 0) {
                uint16_t mtu = ble_att_mtu(conn);
                /* The ATT header takes 3 bytes and the flags byte one. */
                size_t payload = mtu > 4 ? (size_t)mtu - 4 : 0;

                if (payload > sizeof(chunk) - 1)
                    payload = sizeof(chunk) - 1;
                len = iof_ble_link_next_chunk(&link, chunk, payload);
                chunk_message = message_number;
            }
        }
        give();
        if (conn == BLE_HS_CONN_HANDLE_NONE || len == 0)
            return true;
        struct os_mbuf *om = ble_hs_mbuf_from_flat(chunk, (uint16_t)len);

        /* NimBLE frees om, sent or not. */
        if (om == NULL || ble_gatts_notify_custom(conn, report_handle, om) != 0)
            return false;
        len = 0;
    }
}

/* Checks each set that arrives, so the firmware's callbacks run here, sends the report's
 * chunks, and counts time. */
static void agent_task(void *arg)
{
    TickType_t wait = TICK_PERIOD;

    (void)arg;
    for (;;) {
        (void)ulTaskNotifyTake(pdTRUE, wait);
        check_set();
        wait = send_chunks() ? TICK_PERIOD : 1;
        iof_core_tick();
    }
}

static int read_device_id(uint16_t conn, uint16_t attr, struct ble_gatt_access_ctxt *ctxt,
                          void *arg)
{
    (void)conn;
    (void)attr;
    (void)arg;
    return os_mbuf_append(ctxt->om, device_id, (uint16_t)strlen(device_id)) == 0
               ? 0
               : BLE_ATT_ERR_INSUFFICIENT_RES;
}

/* A write's bytes, and their number: none for a value longer than any ATT value, which
 * the link refuses. Only NimBLE's host task calls it. */
static const uint8_t *written(const struct ble_gatt_access_ctxt *ctxt, size_t *len)
{
    static uint8_t value[BLE_ATT_ATTR_MAX_LEN];
    uint16_t copied = 0;

    if (ble_hs_mbuf_to_flat(ctxt->om, value, sizeof(value), &copied) != 0)
        copied = 0;
    *len = copied;
    return value;
}

static int write_flag_set(uint16_t conn, uint16_t attr, struct ble_gatt_access_ctxt *ctxt,
                          void *arg)
{
    size_t len;
    const uint8_t *chunk = written(ctxt, &len);
    int rc;

    (void)attr;
    (void)arg;
    take();
    if (conn != active) {
        rc = IOF_BLE_LINK_ERR_INVALID;
    } else if (checking) {
        rc = IOF_BLE_LINK_ERR_BUSY;
    } else {
        rc = iof_ble_link_flag_set_chunk(&link, chunk, len);
        checking = rc == IOF_BLE_LINK_SET_COMPLETE;
    }
    give();
    if (rc == IOF_BLE_LINK_SET_COMPLETE)
        wake();
    else if (rc == IOF_BLE_LINK_ERR_BUSY)
        return BLE_ATT_ERR_INSUFFICIENT_RES;
    else if (rc < 0)
        return BLE_ATT_ERR_UNLIKELY;
    return 0;
}

/* Report is notified only, but NimBLE takes no characteristic without a callback. */
static int access_report(uint16_t conn, uint16_t attr, struct ble_gatt_access_ctxt *ctxt,
                         void *arg)
{
    (void)conn;
    (void)attr;
    (void)ctxt;
    (void)arg;
    return BLE_ATT_ERR_UNLIKELY;
}

static int write_control(uint16_t conn, uint16_t attr, struct ble_gatt_access_ctxt *ctxt,
                         void *arg)
{
    size_t len;
    const uint8_t *value = written(ctxt, &len);

    (void)attr;
    (void)arg;
    take();
    int rc = conn == active ? iof_ble_link_control(&link, value, len) : IOF_BLE_LINK_ERR_INVALID;
    give();
    return rc < 0 ? BLE_ATT_ERR_UNLIKELY : 0;
}

static const struct ble_gatt_chr_def characteristics[] = {
    {.uuid = &device_id_uuid.u, .access_cb = read_device_id, .flags = READ_FLAGS},
    {.uuid = &flag_set_uuid.u, .access_cb = write_flag_set, .flags = WRITE_FLAGS},
    /* NimBLE cannot require encryption to subscribe, so serve() does. */
    {.uuid = &report_uuid.u,
     .access_cb = access_report,
     .flags = BLE_GATT_CHR_F_NOTIFY,
     .val_handle = &report_handle},
    {.uuid = &control_uuid.u, .access_cb = write_control, .flags = WRITE_FLAGS},
    {0},
};

static const struct ble_gatt_svc_def services[] = {
    {.type = BLE_GATT_SVC_TYPE_PRIMARY,
     .uuid = &service_uuid.u,
     .characteristics = characteristics},
    {0},
};

/* Under the lock: the gateway's subscription is the check-in, once the link is as private
 * as the firmware requires. It gets the pending report, or a message of no bytes. True
 * when that message has begun. */
static bool serve(void)
{
    if (!notifying || serving)
        return false;
#ifdef IOF_BLE_REQUIRE_ENCRYPTION
    struct ble_gap_conn_desc desc;

    if (ble_gap_conn_find(active, &desc) != 0 || !desc.sec_state.encrypted)
        return false;
#endif
    int rc = iof_ble_link_begin_check_in(&link);

    if (rc != 0) {
        ESP_LOGW(TAG, "no report for the check-in: %d", rc);
        return false;
    }
    message_number++;
    serving = true;
    return true;
}

/* Under the lock: whatever the gateway had is gone, and what it never answered stays
 * pending in the core. */
static void forget(void)
{
    notifying = false;
    serving = false;
    message_number++;
    iof_ble_link_disconnected(&link);
}

static void connected(uint16_t conn)
{
    take();
    bool taken = active == BLE_HS_CONN_HANDLE_NONE;
    if (taken) {
        active = conn;
        forget();
    }
    give();
    /* One gateway at a time. */
    if (!taken)
        (void)ble_gap_terminate(conn, BLE_ERR_REM_USER_CONN_TERM);
}

void iof_ble_gap_event(const struct ble_gap_event *event)
{
    if (lock == NULL)
        return;
    if (event->type == BLE_GAP_EVENT_CONNECT) {
        if (event->connect.status == 0)
            connected(event->connect.conn_handle);
        return;
    }
    bool begun = false;

    take();
    switch (event->type) {
    case BLE_GAP_EVENT_DISCONNECT:
        if (event->disconnect.conn.conn_handle == active) {
            active = BLE_HS_CONN_HANDLE_NONE;
            forget();
        }
        break;
    case BLE_GAP_EVENT_SUBSCRIBE:
        if (event->subscribe.conn_handle == active &&
            event->subscribe.attr_handle == report_handle) {
            notifying = event->subscribe.cur_notify;
            if (!notifying)
                serving = false;
            begun = serve();
        }
        break;
    case BLE_GAP_EVENT_ENC_CHANGE:
        if (event->enc_change.conn_handle == active)
            begun = serve();
        break;
    default:
        break;
    }
    give();
    if (begun)
        wake();
}

int iof_ble_init(const char *id, UBaseType_t priority)
{
    if (lock != NULL || id == NULL || id[0] == '\0' || strlen(id) > 255)
        return IOF_ERR_CONFIG;
    if (ble_gatts_count_cfg(services) != 0 || ble_gatts_add_svcs(services) != 0)
        return IOF_ERR_CONFIG;
    device_id = id;
    iof_ble_link_init(&link, set_buffer, sizeof(set_buffer), report_buffer,
                      sizeof(report_buffer));
    lock = xSemaphoreCreateRecursiveMutexStatic(&lock_storage);
    task = xTaskCreateStatic(agent_task, "iof_ble", IOF_BLE_TASK_STACK, NULL, priority,
                             task_stack, &task_storage);
    return 0;
}

int iof_ble_advertise(uint8_t own_addr_type, const struct ble_gap_adv_params *params,
                      ble_gap_event_fn *on_event, void *arg)
{
    struct ble_hs_adv_fields fields = {
        .flags = BLE_HS_ADV_F_DISC_GEN | BLE_HS_ADV_F_BREDR_UNSUP,
        .uuids128 = &service_uuid,
        .num_uuids128 = 1,
        .uuids128_is_complete = 1,
    };

    if (lock == NULL || params == NULL || on_event == NULL)
        return BLE_HS_EINVAL;
    int rc = ble_gap_adv_set_fields(&fields);

    if (rc != 0)
        return rc;
    return ble_gap_adv_start(own_addr_type, NULL, BLE_HS_FOREVER, params, on_event, arg);
}

int iof_ble_advertise_stop(void)
{
    return ble_gap_adv_stop();
}

int iof_ble_report_send(void)
{
    if (lock == NULL)
        return IOF_ERR_CONFIG;
    take();
    int rc = serving ? iof_ble_link_begin_report(&link) : IOF_ERR_SEND;
    if (rc == 0)
        message_number++;
    give();
    if (rc == 0)
        wake();
    return rc;
}
