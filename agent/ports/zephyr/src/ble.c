/* The BLE transport (design/ble.md). The rules are in the core's ble_link.c; this file is
 * the GATT service, advertising and the connection around them. */
#include "iof/ble.h"

#include "iof/ble_link.h"
#include "iof/core.h"

#include <errno.h>
#include <string.h>

#include <zephyr/bluetooth/bluetooth.h>
#include <zephyr/bluetooth/conn.h>
#include <zephyr/bluetooth/gatt.h>
#include <zephyr/bluetooth/uuid.h>
#include <zephyr/kernel.h>
#include <zephyr/logging/log.h>

LOG_MODULE_REGISTER(iof_ble, CONFIG_BT_LOG_LEVEL);

/* The UUIDs are fixed, because every gateway has to find every device. */
#define IOF_UUID(n) BT_UUID_128_ENCODE(0x6f1f0000 + (n), 0x5a3c, 0x4c1e, 0x9b7a, 0x2d4e8c0a1f00)
static struct bt_uuid_128 service_uuid = BT_UUID_INIT_128(IOF_UUID(1));
static struct bt_uuid_128 device_id_uuid = BT_UUID_INIT_128(IOF_UUID(2));
static struct bt_uuid_128 flag_set_uuid = BT_UUID_INIT_128(IOF_UUID(3));
static struct bt_uuid_128 report_uuid = BT_UUID_INIT_128(IOF_UUID(4));
static struct bt_uuid_128 control_uuid = BT_UUID_INIT_128(IOF_UUID(5));

#if defined(CONFIG_IOF_BLE_REQUIRE_ENCRYPTION)
#define PERM_READ BT_GATT_PERM_READ_ENCRYPT
#define PERM_WRITE BT_GATT_PERM_WRITE_ENCRYPT
#else
#define PERM_READ BT_GATT_PERM_READ
#define PERM_WRITE BT_GATT_PERM_WRITE
#endif

static const char *device_id;

static uint8_t set_buffer[CONFIG_IOF_RECEIVE_BUFFER_SIZE];
static uint8_t report_buffer[CONFIG_IOF_BLE_REPORT_SIZE];
static struct iof_ble_link link;
/* Guards link, active and subscribed. It is never held across a call into the stack. */
static K_MUTEX_DEFINE(lock);
/* The gateway being served, if any, and whether it has subscribed to Report. */
static struct bt_conn *active;
static bool subscribed;

static void check_flag_set(struct k_work *work)
{
	ARG_UNUSED(work);
	k_mutex_lock(&lock, K_FOREVER);
	/* The core's calls take their own locks, and a set may take a flash write. */
	(void)iof_ble_link_check_set(&link);
	k_mutex_unlock(&lock);
}
static K_WORK_DEFINE(check_work, check_flag_set);

/* Notifies the chunks of the message begun, on the system work queue: a notification
 * waits for a free buffer, which the stack's own thread must not do. */
static void notify_chunks(struct k_work *work)
{
	ARG_UNUSED(work);
	for (;;) {
		struct bt_conn *conn = NULL;
		uint8_t chunk[CONFIG_BT_L2CAP_TX_MTU];
		size_t len = 0;

		k_mutex_lock(&lock, K_FOREVER);
		if (active != NULL && subscribed) {
			conn = bt_conn_ref(active);
		}
		if (conn != NULL) {
			size_t mtu = bt_gatt_get_mtu(conn);
			/* The ATT header takes 3 bytes and the flags byte one. */
			size_t payload = mtu > 4 ? MIN(mtu - 4, sizeof(chunk) - 1) : 0;

			len = iof_ble_link_next_chunk(&link, chunk, payload);
		}
		k_mutex_unlock(&lock);
		if (conn == NULL || len == 0) {
			if (conn != NULL) {
				bt_conn_unref(conn);
			}
			return;
		}
		int rc = bt_gatt_notify_uuid(conn, &report_uuid.uuid, NULL, chunk, len);

		bt_conn_unref(conn);
		if (rc != 0) {
			LOG_WRN("report chunk not sent: %d", rc);
			return;
		}
	}
}
static K_WORK_DEFINE(notify_work, notify_chunks);

static ssize_t read_device_id(struct bt_conn *conn, const struct bt_gatt_attr *attr, void *buf,
			      uint16_t len, uint16_t offset)
{
	if (device_id == NULL) {
		return BT_GATT_ERR(BT_ATT_ERR_UNLIKELY);
	}
	return bt_gatt_attr_read(conn, attr, buf, len, offset, device_id, strlen(device_id));
}

static ssize_t write_flag_set(struct bt_conn *conn, const struct bt_gatt_attr *attr,
			      const void *buf, uint16_t len, uint16_t offset, uint8_t flags)
{
	int rc;

	ARG_UNUSED(attr);
	ARG_UNUSED(flags);
	if (offset != 0) {
		return BT_GATT_ERR(BT_ATT_ERR_INVALID_OFFSET);
	}
	k_mutex_lock(&lock, K_FOREVER);
	if (conn != active) {
		rc = IOF_BLE_LINK_ERR_INVALID;
	} else {
		rc = iof_ble_link_flag_set_chunk(&link, buf, len);
	}
	k_mutex_unlock(&lock);
	if (rc == IOF_BLE_LINK_SET_COMPLETE) {
		k_work_submit(&check_work);
	} else if (rc == IOF_BLE_LINK_ERR_BUSY) {
		return BT_GATT_ERR(BT_ATT_ERR_INSUFFICIENT_RESOURCES);
	} else if (rc < 0) {
		return BT_GATT_ERR(BT_ATT_ERR_UNLIKELY);
	}
	return len;
}

static ssize_t write_control(struct bt_conn *conn, const struct bt_gatt_attr *attr,
			     const void *buf, uint16_t len, uint16_t offset, uint8_t flags)
{
	int rc;

	ARG_UNUSED(attr);
	ARG_UNUSED(flags);
	if (offset != 0) {
		return BT_GATT_ERR(BT_ATT_ERR_INVALID_OFFSET);
	}
	k_mutex_lock(&lock, K_FOREVER);
	rc = conn == active ? iof_ble_link_control(&link, buf, len) : IOF_BLE_LINK_ERR_INVALID;
	k_mutex_unlock(&lock);
	return rc < 0 ? BT_GATT_ERR(BT_ATT_ERR_UNLIKELY) : len;
}

static void report_subscribed(const struct bt_gatt_attr *attr, uint16_t value)
{
	ARG_UNUSED(attr);
	k_mutex_lock(&lock, K_FOREVER);
	subscribed = active != NULL && value == BT_GATT_CCC_NOTIFY;
	if (subscribed) {
		/* The gateway's subscription is the check-in: it gets the pending report, or a
		 * message of no bytes. */
		int rc = iof_ble_link_begin_check_in(&link);

		if (rc != 0) {
			LOG_WRN("no report for the check-in: %d", rc);
			subscribed = false;
		}
	}
	k_mutex_unlock(&lock);
	if (subscribed) {
		k_work_submit(&notify_work);
	}
}

BT_GATT_SERVICE_DEFINE(iof_service, BT_GATT_PRIMARY_SERVICE(&service_uuid),
	BT_GATT_CHARACTERISTIC(&device_id_uuid.uuid, BT_GATT_CHRC_READ, PERM_READ, read_device_id,
			       NULL, NULL),
	BT_GATT_CHARACTERISTIC(&flag_set_uuid.uuid, BT_GATT_CHRC_WRITE, PERM_WRITE, NULL,
			       write_flag_set, NULL),
	BT_GATT_CHARACTERISTIC(&report_uuid.uuid, BT_GATT_CHRC_NOTIFY, BT_GATT_PERM_NONE, NULL,
			       NULL, NULL),
	BT_GATT_CCC(report_subscribed, PERM_READ | PERM_WRITE),
	BT_GATT_CHARACTERISTIC(&control_uuid.uuid, BT_GATT_CHRC_WRITE, PERM_WRITE, NULL,
			       write_control, NULL));

static void connected(struct bt_conn *conn, uint8_t err)
{
	if (err != 0) {
		return;
	}
	k_mutex_lock(&lock, K_FOREVER);
	if (active == NULL) {
		active = bt_conn_ref(conn);
		subscribed = false;
		iof_ble_link_disconnected(&link);
		k_mutex_unlock(&lock);
		return;
	}
	k_mutex_unlock(&lock);
	/* One gateway at a time. */
	(void)bt_conn_disconnect(conn, BT_HCI_ERR_REMOTE_USER_TERM_CONN);
}

static void disconnected(struct bt_conn *conn, uint8_t reason)
{
	struct bt_conn *ended = NULL;

	ARG_UNUSED(reason);
	k_mutex_lock(&lock, K_FOREVER);
	if (conn == active) {
		ended = active;
		active = NULL;
		subscribed = false;
		iof_ble_link_disconnected(&link);
	}
	k_mutex_unlock(&lock);
	if (ended != NULL) {
		bt_conn_unref(ended);
	}
}

BT_CONN_CB_DEFINE(iof_connection) = {
	.connected = connected,
	.disconnected = disconnected,
};

int iof_ble_init(const char *id)
{
	if (id == NULL || id[0] == '\0' || strlen(id) > 255) {
		return -EINVAL;
	}
	device_id = id;
	iof_ble_link_init(&link, set_buffer, sizeof(set_buffer), report_buffer,
			  sizeof(report_buffer));
	return 0;
}

int iof_ble_advertise(const struct bt_le_adv_param *param)
{
	static const uint8_t flags[] = {BT_LE_AD_GENERAL | BT_LE_AD_NO_BREDR};
	const struct bt_data ad[] = {
		BT_DATA(BT_DATA_FLAGS, flags, sizeof(flags)),
		BT_DATA(BT_DATA_UUID128_ALL, service_uuid.val, sizeof(service_uuid.val)),
	};

	return bt_le_adv_start(param, ad, ARRAY_SIZE(ad), NULL, 0);
}

int iof_ble_advertise_stop(void)
{
	return bt_le_adv_stop();
}

int iof_ble_report_send(void)
{
	int rc;

	k_mutex_lock(&lock, K_FOREVER);
	if (active == NULL || !subscribed) {
		rc = IOF_ERR_SEND;
	} else {
		rc = iof_ble_link_begin_report(&link);
	}
	k_mutex_unlock(&lock);
	if (rc == 0) {
		k_work_submit(&notify_work);
	}
	return rc;
}
