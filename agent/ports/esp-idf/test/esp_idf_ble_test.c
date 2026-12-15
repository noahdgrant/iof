/* The ESP-IDF BLE transport (design/ble.md, design/transports.md; IOF-329), on the host
 * against stand-ins for NimBLE and FreeRTOS and the real agent core on the test platform:
 * a gateway's contact as NimBLE passes it on. Built a second time with
 * IOF_BLE_REQUIRE_ENCRYPTION. Takes the path of protocol/vectors.
 *
 * The transport is one for the program, so each test runs in a process of its own. */
#include <stdbool.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

#include "check.h"
#include "iof/ble_link.h"
#include "iof/esp_idf_ble.h"
#include "iof/test_platform.h"
#include "nimble_stub.h"

#define GATEWAY 1
#define OTHER 2
/* The handles the stand-ins give the characteristics, in the service's order. */
#define REPORT_HANDLE 12
#define TICK (IOF_FREERTOS_TICK_S * configTICK_RATE_HZ)

/* The shared vector protocol/vectors/signed-flag-set/ok-large: 406 bytes for device dev-1,
 * signed with key 1, that turns on thirty flags. */
static uint8_t ok_large[512];
static size_t ok_large_len;
static uint8_t key_1_point[65];
static const struct iof_key key_1 = {1, key_1_point};

/* Reads `vectors`/`name`.hex: hex bytes, and lines starting with `#` are comments.
 * Returns the number of bytes, at most `cap`. */
static size_t read_vector(const char *vectors, const char *name, uint8_t *out, size_t cap)
{
    char path[1024], line[512];
    size_t len = 0;

    snprintf(path, sizeof path, "%s/%s.hex", vectors, name);
    FILE *f = fopen(path, "r");
    CHECK(f != NULL);
    while (f != NULL && fgets(line, sizeof line, f) != NULL) {
        unsigned byte;
        int used;
        const char *p = line;
        while (*line != '#' && len < cap && sscanf(p, " %2x%n", &byte, &used) == 1) {
            out[len++] = (uint8_t)byte;
            p += used;
        }
    }
    if (f != NULL)
        fclose(f);
    return len;
}

/* What the firmware's callbacks saw, and what they are to do. */
static unsigned ready_calls;
static bool write_during_check;
static int write_during_check_result;
static bool lock_held_during_check;
static bool send_when_ready;
static int send_when_ready_result;

static int write_chunk(uint16_t conn, const uint8_t *chunk, size_t len);

void iof_app_report_ready(void)
{
    ready_calls++;
    /* As the header tells a firmware to, and the sample does. */
    if (send_when_ready)
        send_when_ready_result = iof_ble_report_send();
}

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    static const uint8_t next[] = {0x03, 1};

    (void)reason;
    /* The core is checking a set on the transport's task, and NimBLE's host task has
     * another write. */
    if (write_during_check && flag == IOF_FLAG_F00) {
        lock_held_during_check = stub_lock_held();
        write_during_check_result = write_chunk(GATEWAY, next, sizeof next);
    }
}

static struct iof_test_platform *port;
static struct iof_platform platform;

static const struct ble_gatt_chr_def *characteristic(size_t i)
{
    return &stub_services()->characteristics[i];
}

enum { DEVICE_ID, FLAG_SET, REPORT, CONTROL };

/* What NimBLE's host task does with a write: returns the ATT error, or 0. */
static int write_to(size_t chr, uint16_t conn, const uint8_t *data, size_t len)
{
    struct os_mbuf om = {.len = (uint16_t)len};
    struct ble_gatt_access_ctxt ctxt = {.op = BLE_GATT_ACCESS_OP_WRITE_CHR, .om = &om};

    memcpy(om.data, data, len);
    return characteristic(chr)->access_cb(conn, 0, &ctxt, characteristic(chr)->arg);
}

static int write_chunk(uint16_t conn, const uint8_t *chunk, size_t len)
{
    return write_to(FLAG_SET, conn, chunk, len);
}

static int control(uint8_t opcode)
{
    return write_to(CONTROL, GATEWAY, &opcode, 1);
}

/* Writes `message` to Flag Set in chunks of 20 bytes, as a gateway does at the smallest
 * MTU, and returns the first ATT error, or 0. */
static int write_flag_set(const uint8_t *message, size_t len)
{
    uint8_t chunk[21];
    size_t sent = 0;
    int rc = 0;

    do {
        size_t piece = len - sent < 20 ? len - sent : 20;

        chunk[0] = (sent == 0 ? 0x01 : 0) | (sent + piece == len ? 0x02 : 0);
        memcpy(&chunk[1], &message[sent], piece);
        rc = write_chunk(GATEWAY, chunk, piece + 1);
        sent += piece;
    } while (sent < len && rc == 0);
    return rc;
}

static void event(uint8_t type, uint16_t conn, int value)
{
    struct ble_gap_event e;

    memset(&e, 0, sizeof e);
    e.type = type;
    switch (type) {
    case BLE_GAP_EVENT_CONNECT:
        e.connect.conn_handle = conn;
        e.connect.status = value;
        break;
    case BLE_GAP_EVENT_DISCONNECT:
        e.disconnect.conn.conn_handle = conn;
        break;
    case BLE_GAP_EVENT_SUBSCRIBE:
        e.subscribe.conn_handle = conn;
        e.subscribe.attr_handle = REPORT_HANDLE;
        e.subscribe.cur_notify = value != 0;
        break;
    default:
        e.enc_change.conn_handle = conn;
        e.enc_change.status = value;
        break;
    }
    iof_ble_gap_event(&e);
}

static void connect_gateway(void)
{
    event(BLE_GAP_EVENT_CONNECT, GATEWAY, 0);
}

static void subscribe(void)
{
    event(BLE_GAP_EVENT_SUBSCRIBE, GATEWAY, 1);
}

/* The message the notifications since the last call carried, checking the chunk bits.
 * Returns its length, and clears them. */
static size_t message(uint8_t *out)
{
    size_t len = 0;
    size_t n = stub_notified();

    CHECK(n > 0);
    for (size_t i = 0; i < n; i++) {
        const uint8_t *chunk = stub_notified_data(i);

        CHECK(chunk[0] == ((i == 0 ? 0x01 : 0) | (i == n - 1 ? 0x02 : 0)));
        CHECK(stub_notified_conn(i) == GATEWAY);
        CHECK(stub_notified_handle(i) == REPORT_HANDLE);
        memcpy(&out[len], &chunk[1], stub_notified_len(i) - 1);
        len += stub_notified_len(i) - 1;
    }
    stub_clear_notified();
    return len;
}

static void set_uptime(uint32_t seconds)
{
    iof_test_platform_set_uptime_s(port, seconds);
}

/* The pending report, as the core would give it. Returns its length, or 0 for none. */
static size_t pending_report(uint8_t *out, size_t cap)
{
    size_t len = 0;
    uint32_t sequence;
    int rc = iof_core_report_take(out, cap, &len, &sequence);

    CHECK(rc == 0 || rc == IOF_ERR_NO_REPORT);
    return rc == 0 ? len : 0;
}

/* The agent on an empty store, with a full report pending, as on a device's first
 * start. */
static void new_agent(void)
{
    struct iof_config config = {&platform, "dev-1", "1.0.0", "r1", &key_1, 1};

    stub_reset();
    port = iof_test_platform_new(512, 64);
    platform = *iof_test_platform_interface(port);
    CHECK(iof_init(&config) == 0);
    ready_calls = 0;
}

static void new_device(void)
{
    new_agent();
    CHECK(iof_ble_init("dev-1", 4) == 0);
}

/* A gateway connected and subscribed, over an encrypted link, with the check-in's
 * message taken. */
static void contact(void)
{
    uint8_t out[256];

    new_device();
    stub_set_encrypted(true);
    connect_gateway();
    subscribe();
    stub_run_task();
    CHECK(message(out) > 0);
}

/* Start */

static void start_registers_the_service_and_the_task(void)
{
    static const uint8_t service[16] = {0x00, 0x1f, 0x0a, 0x8c, 0x4e, 0x2d, 0x7a, 0x9b,
                                        0x1e, 0x4c, 0x3c, 0x5a, 0x01, 0x00, 0x1f, 0x6f};
    static const uint16_t flags[] = {
#ifdef IOF_BLE_REQUIRE_ENCRYPTION
        BLE_GATT_CHR_F_READ | BLE_GATT_CHR_F_READ_ENC,
        BLE_GATT_CHR_F_WRITE | BLE_GATT_CHR_F_WRITE_ENC,
        BLE_GATT_CHR_F_NOTIFY,
        BLE_GATT_CHR_F_WRITE | BLE_GATT_CHR_F_WRITE_ENC,
#else
        BLE_GATT_CHR_F_READ,
        BLE_GATT_CHR_F_WRITE,
        BLE_GATT_CHR_F_NOTIFY,
        BLE_GATT_CHR_F_WRITE,
#endif
    };

    new_device();
    CHECK(stub_services()->type == BLE_GATT_SVC_TYPE_PRIMARY);
    CHECK(memcmp(((const ble_uuid128_t *)stub_services()->uuid)->value, service, 16) == 0);
    for (size_t i = 0; i < 4; i++) {
        uint8_t uuid[16];

        memcpy(uuid, service, 16);
        uuid[12] = (uint8_t)(2 + i);
        CHECK(memcmp(((const ble_uuid128_t *)characteristic(i)->uuid)->value, uuid, 16) == 0);
        CHECK(characteristic(i)->flags == flags[i]);
        /* NimBLE takes no characteristic without one. */
        CHECK(characteristic(i)->access_cb != NULL);
    }
    CHECK(characteristic(4)->uuid == NULL);
    CHECK(stub_services()[1].type == 0);
    CHECK(stub_task_priority() == 4);
    CHECK(stub_task_stack() == IOF_BLE_TASK_STACK);
}

static void start_refuses_a_bad_id_and_a_second_call(void)
{
    static char long_id[257];

    new_agent();
    memset(long_id, 'a', 256);
    CHECK(iof_ble_init(NULL, 4) == IOF_ERR_CONFIG);
    CHECK(iof_ble_init("", 4) == IOF_ERR_CONFIG);
    CHECK(iof_ble_init(long_id, 4) == IOF_ERR_CONFIG);
    CHECK(stub_services() == NULL);
    long_id[255] = '\0';
    CHECK(iof_ble_init(long_id, 4) == 0);
    CHECK(iof_ble_init("dev-1", 4) == IOF_ERR_CONFIG);
}

static void start_fails_when_nimble_takes_no_service(void)
{
    new_agent();
    stub_fail_registration(true);
    CHECK(iof_ble_init("dev-1", 4) == IOF_ERR_CONFIG);
    CHECK(iof_ble_report_send() == IOF_ERR_CONFIG);
}

static void calls_before_start_do_nothing(void)
{
    static const struct ble_gap_adv_params params;

    new_agent();
    CHECK(iof_ble_report_send() == IOF_ERR_CONFIG);
    CHECK(iof_ble_advertise(0, &params, (ble_gap_event_fn *)abort, NULL) == BLE_HS_EINVAL);
    CHECK(!stub_advertising()->on);
    connect_gateway();
    CHECK(stub_terminated() == BLE_HS_CONN_HANDLE_NONE);
}

static void device_id_is_read(void)
{
    struct os_mbuf om = {0};
    struct ble_gatt_access_ctxt ctxt = {.op = BLE_GATT_ACCESS_OP_READ_CHR, .om = &om};

    new_device();
    CHECK(characteristic(DEVICE_ID)->access_cb(GATEWAY, 0, &ctxt, NULL) == 0);
    CHECK(om.len == 5 && memcmp(om.data, "dev-1", 5) == 0);
    om.len = sizeof(om.data);
    CHECK(characteristic(DEVICE_ID)->access_cb(GATEWAY, 0, &ctxt, NULL) ==
          BLE_ATT_ERR_INSUFFICIENT_RES);
    /* Report is notified only. */
    CHECK(characteristic(REPORT)->access_cb(GATEWAY, 0, &ctxt, NULL) == BLE_ATT_ERR_UNLIKELY);
}

/* Advertising */

static int on_event(struct ble_gap_event *e, void *arg)
{
    (void)e;
    (void)arg;
    return 0;
}

static void advertising_starts_and_stops_with_the_firmware_parameters(void)
{
    static const struct ble_gap_adv_params params = {2, 2, 160, 320};
    int arg;

    new_device();
    CHECK(iof_ble_advertise(1, &params, on_event, &arg) == 0);
    CHECK(stub_advertising()->on);
    CHECK(stub_advertising()->own_addr_type == 1);
    CHECK(stub_advertising()->duration_ms == BLE_HS_FOREVER);
    CHECK(stub_advertising()->params.itvl_min == 160);
    CHECK(stub_advertising()->params.itvl_max == 320);
    CHECK(stub_advertising()->cb == on_event);
    CHECK(stub_advertising()->arg == &arg);
    CHECK(stub_advertising()->flags == (BLE_HS_ADV_F_DISC_GEN | BLE_HS_ADV_F_BREDR_UNSUP));
    CHECK(stub_advertising()->uuids == 1);
    CHECK(stub_advertising()->uuid[0] == 0x00 && stub_advertising()->uuid[12] == 0x01 &&
          stub_advertising()->uuid[15] == 0x6f);
    CHECK(iof_ble_advertise_stop() == 0);
    CHECK(!stub_advertising()->on);
}

static void advertising_needs_parameters_and_a_callback(void)
{
    static const struct ble_gap_adv_params params;

    new_device();
    CHECK(iof_ble_advertise(0, NULL, on_event, NULL) == BLE_HS_EINVAL);
    CHECK(iof_ble_advertise(0, &params, NULL, NULL) == BLE_HS_EINVAL);
    stub_fail_adv_fields(BLE_HS_ENOMEM);
    CHECK(iof_ble_advertise(0, &params, on_event, NULL) == BLE_HS_ENOMEM);
    CHECK(!stub_advertising()->on);
}

/* One contact */

static void subscription_is_the_check_in_with_the_pending_report(void)
{
    uint8_t pending[256];
    uint8_t sent[256];

    new_device();
    stub_set_encrypted(true);
    size_t len = pending_report(pending, sizeof pending);
    connect_gateway();
    CHECK(stub_notifications() == 0);
    subscribe();
    CHECK(stub_notifications() == 1);
    CHECK(stub_run_task() == TICK);
    /* More than one chunk at the smallest MTU of 23: 20 bytes of ATT payload, one of them
     * the chunk's flags. */
    CHECK(stub_notified() == (len + 18) / 19 && stub_notified() > 1);
    CHECK(stub_notified_len(0) == 20);
    CHECK(message(sent) == len);
    CHECK(memcmp(sent, pending, len) == 0);
}

static void check_in_with_nothing_pending_is_a_message_of_no_bytes(void)
{
    uint8_t out[256];

    contact();
    CHECK(control(IOF_BLE_CONTROL_DELIVERED) == 0);
    CHECK(pending_report(out, sizeof out) == 0);
    event(BLE_GAP_EVENT_DISCONNECT, GATEWAY, 0);
    connect_gateway();
    subscribe();
    stub_run_task();
    CHECK(message(out) == 0);
}

/* A report larger than CONFIG_IOF_BLE_REPORT_SIZE is not sent, and stays pending. */
static void a_report_too_large_is_no_check_in(void)
{
    static char value[300];
    static const struct iof_field field = {"site", value};

    new_device();
    stub_set_encrypted(true);
    memset(value, 'x', sizeof value - 1);
    CHECK(iof_set_fields(&field, 1) == 0);
    connect_gateway();
    subscribe();
    stub_run_task();
    CHECK(stub_notified() == 0);
    CHECK(iof_ble_report_send() == IOF_ERR_SEND);
}

static void a_large_mtu_fills_the_chunks(void)
{
    uint8_t out[256];

    new_device();
    stub_set_encrypted(true);
    stub_set_mtu(517);
    connect_gateway();
    subscribe();
    stub_run_task();
    CHECK(stub_notified() == 1);
    CHECK(message(out) > 20);
}

static void a_connection_with_no_mtu_sends_nothing(void)
{
    new_device();
    stub_set_encrypted(true);
    stub_set_mtu(0);
    connect_gateway();
    subscribe();
    stub_run_task();
    CHECK(stub_notified() == 0);
}

static void a_chunk_with_no_buffer_is_sent_again(void)
{
    uint8_t pending[256];
    uint8_t sent[256];

    new_device();
    stub_set_encrypted(true);
    size_t len = pending_report(pending, sizeof pending);
    connect_gateway();
    subscribe();
    stub_fail_mbuf(1);
    CHECK(stub_run_task() == 1);
    CHECK(stub_notified() == 0);
    stub_fail_notify(1);
    CHECK(stub_run_task() == 1);
    CHECK(stub_notified() == 0);
    CHECK(stub_run_task() == TICK);
    CHECK(message(sent) == len);
    CHECK(memcmp(sent, pending, len) == 0);
}

static void a_chunk_not_sent_does_not_reach_the_next_contact(void)
{
    uint8_t out[256];

    new_device();
    stub_set_encrypted(true);
    connect_gateway();
    subscribe();
    stub_fail_notify(1);
    stub_run_task();
    event(BLE_GAP_EVENT_DISCONNECT, GATEWAY, 0);
    stub_run_task();
    CHECK(stub_notified() == 0);
    connect_gateway();
    subscribe();
    stub_run_task();
    CHECK(message(out) > 0);
}

static void a_flag_set_in_chunks_is_checked_on_the_task(void)
{
    contact();
    CHECK(control(IOF_BLE_CONTROL_DELIVERED) == 0);
    unsigned before = stub_notifications();

    CHECK(write_flag_set(ok_large, ok_large_len) == 0);
    CHECK(stub_notifications() == before + 1);
    CHECK(!iof_flag_is_on(IOF_FLAG_F00));
    stub_run_task();
    CHECK(iof_flag_is_on(IOF_FLAG_F00));
    CHECK(iof_flag_is_on(IOF_FLAG_F29));
    CHECK(ready_calls == 1);
}

static void a_write_during_a_check_is_answered_with_an_error(void)
{
    static const uint8_t next[] = {0x03, 1};

    contact();
    write_during_check = true;
    CHECK(write_flag_set(ok_large, ok_large_len) == 0);
    stub_run_task();
    CHECK(write_during_check_result == BLE_ATT_ERR_INSUFFICIENT_RES);
    CHECK(!lock_held_during_check);
    CHECK(!stub_lock_held());
    /* Once the check is done the next set is taken. */
    write_during_check = false;
    CHECK(write_chunk(GATEWAY, next, sizeof next) == 0);
}

static void a_chunk_that_breaks_the_rules_is_answered_with_an_error(void)
{
    static const uint8_t orphan[] = {0x02, 1};
    static const uint8_t first[] = {0x01, 1};
    static uint8_t huge[BLE_ATT_ATTR_MAX_LEN + 1];

    contact();
    CHECK(write_chunk(GATEWAY, orphan, sizeof orphan) == BLE_ATT_ERR_UNLIKELY);
    /* A chunk longer than any ATT value drops the set it was for. */
    CHECK(write_chunk(GATEWAY, first, sizeof first) == 0);
    CHECK(write_chunk(GATEWAY, huge, sizeof huge) == BLE_ATT_ERR_UNLIKELY);
    CHECK(write_chunk(GATEWAY, orphan, sizeof orphan) == BLE_ATT_ERR_UNLIKELY);
}

/* Control opcodes */

static void delivered_ends_the_report(void)
{
    uint8_t out[256];

    contact();
    CHECK(control(IOF_BLE_CONTROL_DELIVERED) == 0);
    CHECK(pending_report(out, sizeof out) == 0);
    CHECK(iof_ble_report_send() == IOF_ERR_NO_REPORT);
}

static void refused_leaves_the_report_pending(void)
{
    uint8_t out[256];

    contact();
    CHECK(iof_ble_report_send() == IOF_ERR_BUSY);
    CHECK(control(IOF_BLE_CONTROL_REFUSED) == 0);
    CHECK(iof_ble_report_send() == 0);
    stub_run_task();
    CHECK(message(out) > 0);
}

static void contact_opcode_is_server_contact(void)
{
    contact();
    CHECK(write_flag_set(ok_large, ok_large_len) == 0);
    stub_run_task();
    CHECK(iof_flag_is_on(IOF_FLAG_F00));
    set_uptime(IOF_CONTACT_LIMIT_S - 1);
    stub_run_task();
    CHECK(control(IOF_BLE_CONTROL_CONTACT) == 0);
    set_uptime(IOF_CONTACT_LIMIT_S + 1);
    stub_run_task();
    CHECK(iof_flag_is_on(IOF_FLAG_F00));
}

/* The transport's own task counts the time without server contact, with the FreeRTOS task
 * (iof/freertos_task.h) not started. */
static void the_task_ticks_the_core(void)
{
    contact();
    CHECK(write_flag_set(ok_large, ok_large_len) == 0);
    stub_run_task();
    CHECK(iof_flag_is_on(IOF_FLAG_F00));
    set_uptime(IOF_CONTACT_LIMIT_S + 1);
    stub_run_task();
    CHECK(!iof_flag_is_on(IOF_FLAG_F00));
}

static void an_opcode_it_does_not_know_is_answered_with_an_error(void)
{
    static const uint8_t two[] = {IOF_BLE_CONTROL_CONTACT, 0};
    static uint8_t huge[BLE_ATT_ATTR_MAX_LEN + 1];

    contact();
    CHECK(control(4) == BLE_ATT_ERR_UNLIKELY);
    CHECK(write_to(CONTROL, GATEWAY, two, sizeof two) == BLE_ATT_ERR_UNLIKELY);
    CHECK(write_to(CONTROL, GATEWAY, huge, sizeof huge) == BLE_ATT_ERR_UNLIKELY);
}

/* Reports the firmware sends */

/* A change made while a report waits for Delivered makes the core call the firmware from
 * that write, on NimBLE's host task, and the firmware sends the next report from there. */
static void a_report_is_sent_from_the_call_that_delivered_causes(void)
{
    uint8_t out[256];

    contact();
    CHECK(control(IOF_BLE_CONTROL_DELIVERED) == 0);
    CHECK(write_flag_set(ok_large, ok_large_len) == 0);
    stub_run_task();
    CHECK(iof_ble_report_send() == 0);
    stub_run_task();
    CHECK(message(out) > 0);
    iof_flag_confirm(IOF_FLAG_F00);
    send_when_ready = true;
    send_when_ready_result = -1;
    CHECK(control(IOF_BLE_CONTROL_DELIVERED) == 0);
    CHECK(send_when_ready_result == 0);
    CHECK(!stub_lock_held());
    stub_run_task();
    CHECK(message(out) > 0);
}

static void a_report_needs_a_subscribed_gateway(void)
{
    new_device();
    stub_set_encrypted(true);
    CHECK(iof_ble_report_send() == IOF_ERR_SEND);
    connect_gateway();
    CHECK(iof_ble_report_send() == IOF_ERR_SEND);
    subscribe();
    event(BLE_GAP_EVENT_SUBSCRIBE, GATEWAY, 0);
    CHECK(iof_ble_report_send() == IOF_ERR_SEND);
    stub_run_task();
    CHECK(stub_notified() == 0);
}

static void a_subscription_to_another_characteristic_is_ignored(void)
{
    struct ble_gap_event e;

    new_device();
    stub_set_encrypted(true);
    connect_gateway();
    memset(&e, 0, sizeof e);
    e.type = BLE_GAP_EVENT_SUBSCRIBE;
    e.subscribe.conn_handle = GATEWAY;
    e.subscribe.attr_handle = REPORT_HANDLE + 40;
    e.subscribe.cur_notify = 1;
    iof_ble_gap_event(&e);
    CHECK(iof_ble_report_send() == IOF_ERR_SEND);
}

static void a_second_subscribe_event_does_not_start_the_message_again(void)
{
    contact();
    subscribe();
    stub_run_task();
    CHECK(stub_notified() == 0);
}

/* Connections */

static void a_second_gateway_is_disconnected_and_not_served(void)
{
    static const uint8_t whole[] = {0x03, 1};
    static const uint8_t contact_opcode = IOF_BLE_CONTROL_CONTACT;
    uint8_t out[256];

    new_device();
    stub_set_encrypted(true);
    connect_gateway();
    event(BLE_GAP_EVENT_CONNECT, OTHER, 0);
    CHECK(stub_terminated() == OTHER);
    CHECK(write_chunk(OTHER, whole, sizeof whole) == BLE_ATT_ERR_UNLIKELY);
    CHECK(write_to(CONTROL, OTHER, &contact_opcode, 1) == BLE_ATT_ERR_UNLIKELY);
    event(BLE_GAP_EVENT_SUBSCRIBE, OTHER, 1);
    stub_run_task();
    CHECK(stub_notified() == 0);
    /* Its going leaves the first one served. */
    event(BLE_GAP_EVENT_DISCONNECT, OTHER, 0);
    subscribe();
    stub_run_task();
    CHECK(message(out) > 0);
}

static void a_connection_that_failed_is_ignored(void)
{
    new_device();
    event(BLE_GAP_EVENT_CONNECT, OTHER, BLE_HS_ENOTCONN);
    connect_gateway();
    CHECK(stub_terminated() == BLE_HS_CONN_HANDLE_NONE);
}

static void a_disconnect_leaves_the_report_for_the_next_contact(void)
{
    uint8_t first[256];
    uint8_t again[256];

    new_device();
    stub_set_encrypted(true);
    connect_gateway();
    subscribe();
    stub_run_task();
    size_t len = message(first);
    event(BLE_GAP_EVENT_DISCONNECT, GATEWAY, 0);
    CHECK(iof_ble_report_send() == IOF_ERR_SEND);
    connect_gateway();
    subscribe();
    stub_run_task();
    CHECK(message(again) == len);
}

/* A flag set cut off by a disconnect does not join the next gateway's chunks. */
static void a_disconnect_drops_a_partial_flag_set(void)
{
    static const uint8_t first[] = {0x01, 1};
    static const uint8_t last[] = {0x02, 1};

    contact();
    CHECK(write_chunk(GATEWAY, first, sizeof first) == 0);
    event(BLE_GAP_EVENT_DISCONNECT, GATEWAY, 0);
    connect_gateway();
    CHECK(write_chunk(GATEWAY, last, sizeof last) == BLE_ATT_ERR_UNLIKELY);
}

/* Encryption */

static void an_unencrypted_subscription_is_served_only_when_allowed(void)
{
    uint8_t out[256];

    new_device();
    connect_gateway();
    subscribe();
    stub_run_task();
#ifdef IOF_BLE_REQUIRE_ENCRYPTION
    CHECK(stub_notified() == 0);
    CHECK(iof_ble_report_send() == IOF_ERR_SEND);
    /* Pairing that fails leaves it so. */
    event(BLE_GAP_EVENT_ENC_CHANGE, GATEWAY, BLE_HS_ENOTCONN);
    stub_run_task();
    CHECK(stub_notified() == 0);
    stub_set_encrypted(true);
    event(BLE_GAP_EVENT_ENC_CHANGE, GATEWAY, 0);
    stub_run_task();
    CHECK(message(out) > 0);
#else
    CHECK(message(out) > 0);
    stub_set_encrypted(true);
    event(BLE_GAP_EVENT_ENC_CHANGE, GATEWAY, 0);
    stub_run_task();
    CHECK(stub_notified() == 0);
#endif
}

static void run(void (*test)(void), const char *name)
{
    int status = 0;

    fflush(stdout);
    pid_t pid = fork();
    if (pid == 0) {
        failures = 0;
        test();
        fflush(stdout);
        _exit(failures != 0);
    }
    if (pid < 0 || waitpid(pid, &status, 0) != pid || !WIFEXITED(status) ||
        WEXITSTATUS(status) != 0) {
        printf("%s failed\n", name);
        failures++;
    }
}
#define RUN(test) run(test, #test)

int main(int argc, char **argv)
{
    if (argc != 2)
        return 2;
    ok_large_len = read_vector(argv[1], "signed-flag-set/ok-large", ok_large, sizeof ok_large);
    CHECK(ok_large_len == 406);
    CHECK(read_vector(argv[1], "keys/key-1-public", key_1_point, sizeof key_1_point) == 65);

    RUN(start_registers_the_service_and_the_task);
    RUN(start_refuses_a_bad_id_and_a_second_call);
    RUN(start_fails_when_nimble_takes_no_service);
    RUN(calls_before_start_do_nothing);
    RUN(device_id_is_read);
    RUN(advertising_starts_and_stops_with_the_firmware_parameters);
    RUN(advertising_needs_parameters_and_a_callback);
    RUN(subscription_is_the_check_in_with_the_pending_report);
    RUN(check_in_with_nothing_pending_is_a_message_of_no_bytes);
    RUN(a_report_too_large_is_no_check_in);
    RUN(a_large_mtu_fills_the_chunks);
    RUN(a_connection_with_no_mtu_sends_nothing);
    RUN(a_chunk_with_no_buffer_is_sent_again);
    RUN(a_chunk_not_sent_does_not_reach_the_next_contact);
    RUN(a_flag_set_in_chunks_is_checked_on_the_task);
    RUN(a_write_during_a_check_is_answered_with_an_error);
    RUN(a_chunk_that_breaks_the_rules_is_answered_with_an_error);
    RUN(delivered_ends_the_report);
    RUN(refused_leaves_the_report_pending);
    RUN(contact_opcode_is_server_contact);
    RUN(the_task_ticks_the_core);
    RUN(an_opcode_it_does_not_know_is_answered_with_an_error);
    RUN(a_report_is_sent_from_the_call_that_delivered_causes);
    RUN(a_report_needs_a_subscribed_gateway);
    RUN(a_subscription_to_another_characteristic_is_ignored);
    RUN(a_second_subscribe_event_does_not_start_the_message_again);
    RUN(a_second_gateway_is_disconnected_and_not_served);
    RUN(a_connection_that_failed_is_ignored);
    RUN(a_disconnect_leaves_the_report_for_the_next_contact);
    RUN(a_disconnect_drops_a_partial_flag_set);
    RUN(an_unencrypted_subscription_is_served_only_when_allowed);
    return failures != 0;
}
