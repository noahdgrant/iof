/* A stand-in for the parts of NimBLE's GAP that the BLE transport uses, with NimBLE's
 * values (nimble_stub.c implements it). */
#ifndef STUB_BLE_GAP_H
#define STUB_BLE_GAP_H
#include <stdint.h>

#define BLE_HS_CONN_HANDLE_NONE 0xffff
#define BLE_HS_FOREVER INT32_MAX
#define BLE_HS_EINVAL 3
#define BLE_HS_ENOMEM 6
#define BLE_HS_ENOTCONN 7
#define BLE_ERR_REM_USER_CONN_TERM 0x13

#define BLE_GAP_EVENT_CONNECT 0
#define BLE_GAP_EVENT_DISCONNECT 1
#define BLE_GAP_EVENT_ENC_CHANGE 10
#define BLE_GAP_EVENT_SUBSCRIBE 14

struct ble_gap_sec_state {
    unsigned encrypted : 1;
};

struct ble_gap_conn_desc {
    struct ble_gap_sec_state sec_state;
    uint16_t conn_handle;
};

struct ble_gap_event {
    uint8_t type;
    union {
        struct {
            int status;
            uint16_t conn_handle;
        } connect;
        struct {
            int reason;
            struct ble_gap_conn_desc conn;
        } disconnect;
        struct {
            int status;
            uint16_t conn_handle;
        } enc_change;
        struct {
            uint16_t conn_handle;
            uint16_t attr_handle;
            uint8_t cur_notify : 1;
        } subscribe;
    };
};

typedef int ble_gap_event_fn(struct ble_gap_event *event, void *arg);

struct ble_gap_adv_params {
    uint8_t conn_mode;
    uint8_t disc_mode;
    uint16_t itvl_min;
    uint16_t itvl_max;
};

int ble_gap_conn_find(uint16_t handle, struct ble_gap_conn_desc *out);
int ble_gap_terminate(uint16_t conn_handle, uint8_t hci_reason);
int ble_gap_adv_start(uint8_t own_addr_type, const void *direct_addr, int32_t duration_ms,
                      const struct ble_gap_adv_params *params, ble_gap_event_fn *cb, void *arg);
int ble_gap_adv_stop(void);
#endif
