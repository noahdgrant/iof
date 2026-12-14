#include "iof/ble_link.h"

#include <string.h>

#include "iof/core.h"

#define FIRST 0x01
#define LAST 0x02

void iof_ble_link_init(struct iof_ble_link *link, uint8_t *set, size_t set_cap, uint8_t *report,
                       size_t report_cap)
{
    memset(link, 0, sizeof(*link));
    link->set = set;
    link->set_cap = set_cap;
    link->report = report;
    link->report_cap = report_cap;
    link->report_done = true;
}

int iof_ble_link_flag_set_chunk(struct iof_ble_link *link, const uint8_t *chunk, size_t len)
{
    if (link->checking) {
        return IOF_BLE_LINK_ERR_BUSY;
    }
    if (len == 0 || (chunk[0] & ~(FIRST | LAST)) != 0) {
        link->set_open = false;
        return IOF_BLE_LINK_ERR_INVALID;
    }
    if (chunk[0] & FIRST) {
        link->set_len = 0;
        link->set_open = true;
    }
    if (!link->set_open) {
        return IOF_BLE_LINK_ERR_INVALID;
    }
    if (len - 1 > link->set_cap - link->set_len) {
        link->set_open = false;
        return IOF_BLE_LINK_ERR_INVALID;
    }
    memcpy(&link->set[link->set_len], &chunk[1], len - 1);
    link->set_len += len - 1;
    if (chunk[0] & LAST) {
        link->set_open = false;
        link->checking = true;
        return IOF_BLE_LINK_SET_COMPLETE;
    }
    return 0;
}

int iof_ble_link_check_set(struct iof_ble_link *link)
{
    int rc = iof_core_receive(link->set, link->set_len);

    link->checking = false;
    /* A set the core holds was signed for this device, so it came from IoF. One it
     * refuses may be anyone's, and the report carries the reason. */
    if (rc == 0) {
        iof_core_contact();
    }
    return rc;
}

int iof_ble_link_control(struct iof_ble_link *link, const uint8_t *data, size_t len)
{
    if (len != 1) {
        return IOF_BLE_LINK_ERR_INVALID;
    }
    switch (data[0]) {
    case IOF_BLE_CONTROL_DELIVERED:
        if (link->in_flight) {
            link->in_flight = false;
            iof_core_report_delivered(link->report_sequence);
        }
        iof_core_contact();
        return 0;
    case IOF_BLE_CONTROL_REFUSED:
        /* The report stays pending in the core. */
        link->in_flight = false;
        return 0;
    case IOF_BLE_CONTROL_CONTACT:
        iof_core_contact();
        return 0;
    default:
        return IOF_BLE_LINK_ERR_INVALID;
    }
}

static int begin(struct iof_ble_link *link, bool empty_ok)
{
    size_t len = 0;
    uint32_t sequence = 0;
    int rc = iof_core_report_take(link->report, link->report_cap, &len, &sequence);

    link->report_sent = 0;
    link->report_done = false;
    if (rc == IOF_ERR_NO_REPORT && empty_ok) {
        link->report_len = 0;
        return 0;
    }
    if (rc != 0) {
        link->report_len = 0;
        link->report_done = true;
        return rc;
    }
    link->report_len = len;
    link->report_sequence = sequence;
    link->in_flight = true;
    return 0;
}

int iof_ble_link_begin_check_in(struct iof_ble_link *link)
{
    /* A new contact: whatever the last one left unanswered is pending in the core. */
    link->in_flight = false;
    return begin(link, true);
}

int iof_ble_link_begin_report(struct iof_ble_link *link)
{
    if (link->in_flight) {
        return IOF_ERR_BUSY;
    }
    return begin(link, false);
}

size_t iof_ble_link_next_chunk(struct iof_ble_link *link, uint8_t *chunk, size_t payload)
{
    size_t left = link->report_len - link->report_sent;
    size_t piece = left < payload ? left : payload;

    /* A message of no bytes is one chunk, and so is the last of any other. */
    if (link->report_done || (payload == 0 && left > 0)) {
        return 0;
    }
    chunk[0] = (link->report_sent == 0 ? FIRST : 0) | (piece == left ? LAST : 0);
    memcpy(&chunk[1], &link->report[link->report_sent], piece);
    link->report_sent += piece;
    link->report_done = piece == left;
    return piece + 1;
}

void iof_ble_link_disconnected(struct iof_ble_link *link)
{
    link->set_open = false;
    link->in_flight = false;
    link->report_len = 0;
    link->report_sent = 0;
    link->report_done = true;
}
