/* The Zephyr gateway's radio (design: ble v1, "The gateways"). It is a GATT client: it
 * scans for the IoF service, connects to one device at a time, reads its ID, subscribes to
 * its reports, and relays between the radio and a host over the UART the devicetree chosen
 * node `iof,gateway-uart` names, in the frames the design lists. The host program
 * (connectors/ble-gateway-example, given --board-file) holds the connector key and calls
 * IoF; this board only relays bytes it cannot read.
 *
 * A host frame that writes to the device is answered with Done once the device has taken
 * the write, or Failed, so the host sends one write at a time. */
#include <errno.h>
#include <string.h>

#include <zephyr/bluetooth/bluetooth.h>
#include <zephyr/bluetooth/conn.h>
#include <zephyr/bluetooth/gatt.h>
#include <zephyr/bluetooth/uuid.h>
#include <zephyr/device.h>
#include <zephyr/drivers/uart.h>
#include <zephyr/kernel.h>
#include <zephyr/sys/ring_buffer.h>

#define IOF_UUID(n) BT_UUID_128_ENCODE(0x6f1f0000 + (n), 0x5a3c, 0x4c1e, 0x9b7a, 0x2d4e8c0a1f00)
static struct bt_uuid_128 service_uuid = BT_UUID_INIT_128(IOF_UUID(1));
static struct bt_uuid_128 device_id_uuid = BT_UUID_INIT_128(IOF_UUID(2));
static struct bt_uuid_128 flag_set_uuid = BT_UUID_INIT_128(IOF_UUID(3));
static struct bt_uuid_128 report_uuid = BT_UUID_INIT_128(IOF_UUID(4));
static struct bt_uuid_128 control_uuid = BT_UUID_INIT_128(IOF_UUID(5));

/* The frames: a 16-bit big-endian length of what follows, a type, a body. */
enum {
	CONNECTED = 1,
	REPORT_CHUNK = 2,
	DISCONNECTED = 3,
	DONE = 4,
	FAILED = 5,
	FLAG_SET_CHUNK = 129,
	CONTROL = 130,
	DISCONNECT = 131,
};

/* The consumer sets both (Kconfig). */
#define MAX_FRAME CONFIG_IOF_GATEWAY_MAX_FRAME
#define STEP_TIMEOUT K_MSEC(CONFIG_IOF_GATEWAY_STEP_TIMEOUT_MS)

static const struct device *const uart = DEVICE_DT_GET(DT_CHOSEN(iof_gateway_uart));
RING_BUF_DECLARE(rx_ring, CONFIG_IOF_GATEWAY_RX_BUFFER_SIZE);
static K_SEM_DEFINE(rx_ready, 0, 1);
static K_MUTEX_DEFINE(tx_lock);

static void uart_isr(const struct device *dev, void *data)
{
	uint8_t byte[16];

	ARG_UNUSED(data);
	while (uart_irq_update(dev) && uart_irq_rx_ready(dev)) {
		int n = uart_fifo_read(dev, byte, sizeof(byte));

		if (n <= 0) {
			break;
		}
		ring_buf_put(&rx_ring, byte, n);
	}
	k_sem_give(&rx_ready);
}

/* Reads `len` bytes of the host's stream, or fails after `timeout` with nothing more. */
static int read_bytes(uint8_t *out, size_t len, k_timeout_t timeout)
{
	while (len > 0) {
		uint32_t n = ring_buf_get(&rx_ring, out, len);

		out += n;
		len -= n;
		if (len > 0 && k_sem_take(&rx_ready, timeout) != 0) {
			return -ETIMEDOUT;
		}
	}
	return 0;
}

static void send_frame(uint8_t kind, const uint8_t *body, size_t len)
{
	uint8_t head[3] = {(len + 1) >> 8, (len + 1) & 0xff, kind};

	k_mutex_lock(&tx_lock, K_FOREVER);
	for (size_t i = 0; i < sizeof(head); i++) {
		uart_poll_out(uart, head[i]);
	}
	for (size_t i = 0; i < len; i++) {
		uart_poll_out(uart, body[i]);
	}
	k_mutex_unlock(&tx_lock);
}

/* The device being served. One at a time. `number` is the connection's number, which the
 * host starts each frame of type 129, 130 and 131 with: a frame it sent for a device that has
 * gone must not be applied to the next one. */
static struct bt_conn *conn;
static uint8_t number;
static bool connect_pending;
static bt_addr_le_t found;
static K_SEM_DEFINE(found_device, 0, 1);
static K_SEM_DEFINE(link_changed, 0, 1);
static K_SEM_DEFINE(step_done, 0, 1);
static int step_result;

static uint16_t flag_set_handle;
static uint16_t report_handle;
static uint16_t control_handle;
static uint16_t device_id_handle;
static uint16_t service_end;

static bool has_service(struct bt_data *data, void *user_data)
{
	bool *has = user_data;

	if (data->type == BT_DATA_UUID128_ALL || data->type == BT_DATA_UUID128_SOME) {
		for (size_t i = 0; i + 16 <= data->data_len; i += 16) {
			if (memcmp(&data->data[i], service_uuid.val, 16) == 0) {
				*has = true;
				return false;
			}
		}
	}
	return true;
}

static void scanned(const bt_addr_le_t *addr, int8_t rssi, uint8_t type,
		    struct net_buf_simple *ad)
{
	bool has = false;

	ARG_UNUSED(rssi);
	if (type != BT_GAP_ADV_TYPE_ADV_IND && type != BT_GAP_ADV_TYPE_ADV_DIRECT_IND) {
		return;
	}
	bt_data_parse(ad, has_service, &has);
	if (has && !connect_pending) {
		connect_pending = true;
		bt_addr_le_copy(&found, addr);
		k_sem_give(&found_device);
	}
}

static void connected(struct bt_conn *c, uint8_t err)
{
	if (err != 0) {
		bt_conn_unref(conn);
		conn = NULL;
	}
	k_sem_give(&link_changed);
}

static void disconnected(struct bt_conn *c, uint8_t reason)
{
	ARG_UNUSED(reason);
	if (conn == c) {
		k_sem_give(&link_changed);
	}
}

BT_CONN_CB_DEFINE(gateway_connection) = {
	.connected = connected,
	.disconnected = disconnected,
};

static void mtu_done(struct bt_conn *c, uint8_t err, struct bt_gatt_exchange_params *params)
{
	ARG_UNUSED(c);
	ARG_UNUSED(params);
	step_result = err;
	k_sem_give(&step_done);
}

/* One discovery step at a time: characteristics of the service. */
static uint8_t found_characteristic(struct bt_conn *c, const struct bt_gatt_attr *attr,
				    struct bt_gatt_discover_params *params)
{
	const struct bt_gatt_chrc *chrc;

	if (attr == NULL) {
		step_result = 0;
		k_sem_give(&step_done);
		return BT_GATT_ITER_STOP;
	}
	chrc = attr->user_data;
	if (bt_uuid_cmp(chrc->uuid, &device_id_uuid.uuid) == 0) {
		device_id_handle = chrc->value_handle;
	} else if (bt_uuid_cmp(chrc->uuid, &flag_set_uuid.uuid) == 0) {
		flag_set_handle = chrc->value_handle;
	} else if (bt_uuid_cmp(chrc->uuid, &report_uuid.uuid) == 0) {
		report_handle = chrc->value_handle;
	} else if (bt_uuid_cmp(chrc->uuid, &control_uuid.uuid) == 0) {
		control_handle = chrc->value_handle;
	}
	return BT_GATT_ITER_CONTINUE;
}

static uint8_t found_service(struct bt_conn *c, const struct bt_gatt_attr *attr,
			     struct bt_gatt_discover_params *params)
{
	if (attr == NULL) {
		step_result = -ENOENT;
		k_sem_give(&step_done);
		return BT_GATT_ITER_STOP;
	}
	/* Remember where the service ends, then look in it for the characteristics. */
	service_end = ((struct bt_gatt_service_val *)attr->user_data)->end_handle;
	params->start_handle = attr->handle + 1;
	params->end_handle = service_end;
	params->uuid = NULL;
	params->type = BT_GATT_DISCOVER_CHARACTERISTIC;
	params->func = found_characteristic;
	if (bt_gatt_discover(c, params) != 0) {
		step_result = -EIO;
		k_sem_give(&step_done);
	}
	return BT_GATT_ITER_STOP;
}

static uint8_t id_buffer[256];
static size_t id_len;

static uint8_t id_read(struct bt_conn *c, uint8_t err, struct bt_gatt_read_params *params,
		       const void *data, uint16_t length)
{
	if (err != 0) {
		step_result = -EIO;
		k_sem_give(&step_done);
		return BT_GATT_ITER_STOP;
	}
	if (data == NULL) {
		step_result = 0;
		k_sem_give(&step_done);
		return BT_GATT_ITER_STOP;
	}
	if (id_len + length > sizeof(id_buffer)) {
		step_result = -EFBIG;
		k_sem_give(&step_done);
		return BT_GATT_ITER_STOP;
	}
	memcpy(&id_buffer[id_len], data, length);
	id_len += length;
	return BT_GATT_ITER_CONTINUE;
}

static uint8_t notified(struct bt_conn *c, struct bt_gatt_subscribe_params *params,
			const void *data, uint16_t length)
{
	if (data == NULL) {
		return BT_GATT_ITER_STOP;
	}
	send_frame(REPORT_CHUNK, data, length);
	return BT_GATT_ITER_CONTINUE;
}

static void subscribed(struct bt_conn *c, uint8_t err, struct bt_gatt_subscribe_params *params)
{
	step_result = err;
	k_sem_give(&step_done);
}

static void written(struct bt_conn *c, uint8_t err, struct bt_gatt_write_params *params)
{
	step_result = err == 0 ? 0 : -EIO;
	k_sem_give(&step_done);
}

static int wait_step(void)
{
	if (k_sem_take(&step_done, STEP_TIMEOUT) != 0) {
		return -ETIMEDOUT;
	}
	return step_result;
}

static struct bt_gatt_exchange_params mtu_params = {.func = mtu_done};
static struct bt_gatt_discover_params discover_params;
static struct bt_gatt_read_params read_params;
static struct bt_gatt_subscribe_params subscribe_params;
static struct bt_gatt_write_params write_params;
static uint8_t write_data[MAX_FRAME];

/* Connects to the device found, learns its characteristics and ID, subscribes to Report.
 * Returns 0 when the device is ready, and has been announced to the host. */
static int open_device(void)
{
	int rc = bt_conn_le_create(&found, BT_CONN_LE_CREATE_CONN, BT_LE_CONN_PARAM_DEFAULT,
				   &conn);

	if (rc != 0) {
		return rc;
	}
	if (k_sem_take(&link_changed, STEP_TIMEOUT) != 0 || conn == NULL) {
		return -ETIMEDOUT;
	}
	device_id_handle = flag_set_handle = report_handle = control_handle = 0;
	if (bt_gatt_exchange_mtu(conn, &mtu_params) == 0) {
		(void)wait_step();
	}
	memset(&discover_params, 0, sizeof(discover_params));
	discover_params.uuid = &service_uuid.uuid;
	discover_params.func = found_service;
	discover_params.start_handle = BT_ATT_FIRST_ATTRIBUTE_HANDLE;
	discover_params.end_handle = BT_ATT_LAST_ATTRIBUTE_HANDLE;
	discover_params.type = BT_GATT_DISCOVER_PRIMARY;
	rc = bt_gatt_discover(conn, &discover_params);
	if (rc == 0) {
		rc = wait_step();
	}
	if (rc != 0 || device_id_handle == 0 || flag_set_handle == 0 || report_handle == 0 ||
	    control_handle == 0) {
		return rc != 0 ? rc : -ENOENT;
	}
	id_len = 0;
	memset(&read_params, 0, sizeof(read_params));
	read_params.func = id_read;
	read_params.handle_count = 1;
	read_params.single.handle = device_id_handle;
	rc = bt_gatt_read(conn, &read_params);
	if (rc == 0) {
		rc = wait_step();
	}
	if (rc != 0 || id_len == 0) {
		return rc != 0 ? rc : -EBADMSG;
	}
	/* The host learns of the device before the first report can reach it. */
	size_t payload = bt_gatt_get_mtu(conn) - 3 - 1;
	uint8_t body[3 + sizeof(id_buffer)] = {payload >> 8, payload & 0xff, ++number};

	memcpy(&body[3], id_buffer, id_len);
	send_frame(CONNECTED, body, 3 + id_len);
	memset(&subscribe_params, 0, sizeof(subscribe_params));
	subscribe_params.notify = notified;
	subscribe_params.subscribe = subscribed;
	subscribe_params.value_handle = report_handle;
	subscribe_params.ccc_handle = 0;
	subscribe_params.end_handle = service_end;
	subscribe_params.disc_params = &discover_params;
	subscribe_params.value = BT_GATT_CCC_NOTIFY;
	rc = bt_gatt_subscribe(conn, &subscribe_params);
	return rc == 0 ? wait_step() : rc;
}

/* Writes a host frame's body to a characteristic, with a response. */
static int write_to_device(uint16_t handle, const uint8_t *body, size_t len)
{
	memcpy(write_data, body, len);
	memset(&write_params, 0, sizeof(write_params));
	write_params.func = written;
	write_params.handle = handle;
	write_params.data = write_data;
	write_params.length = len;
	int rc = bt_gatt_write(conn, &write_params);

	return rc == 0 ? wait_step() : rc;
}

/* Relays the host's frames to the device until the device goes or the host asks to end. */
static void serve_device(void)
{
	for (;;) {
		uint8_t head[3];
		uint8_t body[MAX_FRAME];

		if (k_sem_take(&link_changed, K_NO_WAIT) == 0) {
			break;
		}
		if (ring_buf_size_get(&rx_ring) == 0) {
			k_sleep(K_MSEC(5));
			continue;
		}
		if (read_bytes(head, 2, K_SECONDS(1)) != 0) {
			continue;
		}
		size_t len = ((size_t)head[0] << 8) | head[1];

		if (len == 0 || len - 1 > sizeof(body) ||
		    read_bytes(&head[2], 1, K_SECONDS(1)) != 0 ||
		    read_bytes(body, len - 1, K_SECONDS(1)) != 0) {
			continue;
		}
		if (len < 2 || body[0] != number) {
			/* For a device that has gone: not for this one, and not answered. */
			continue;
		}
		if (head[2] == DISCONNECT) {
			break;
		}
		int rc = -EINVAL;

		if (head[2] == FLAG_SET_CHUNK) {
			rc = write_to_device(flag_set_handle, body + 1, len - 2);
		} else if (head[2] == CONTROL) {
			rc = write_to_device(control_handle, body + 1, len - 2);
		}
		send_frame(rc == 0 ? DONE : FAILED, NULL, 0);
	}
}

int main(void)
{
	if (!device_is_ready(uart) || bt_enable(NULL) != 0) {
		return 1;
	}
	uart_irq_callback_user_data_set(uart, uart_isr, NULL);
	uart_irq_rx_enable(uart);
	for (;;) {
		static const struct bt_le_scan_param scan = {
			.type = BT_LE_SCAN_TYPE_ACTIVE,
			.options = BT_LE_SCAN_OPT_NONE,
			.interval = BT_GAP_SCAN_FAST_INTERVAL,
			.window = BT_GAP_SCAN_FAST_WINDOW,
		};

		connect_pending = false;
		if (bt_le_scan_start(&scan, scanned) != 0) {
			k_sleep(K_SECONDS(1));
			continue;
		}
		k_sem_take(&found_device, K_FOREVER);
		(void)bt_le_scan_stop();
		k_sem_reset(&link_changed);
		if (open_device() == 0) {
			serve_device();
		}
		if (conn != NULL) {
			(void)bt_conn_disconnect(conn, BT_HCI_ERR_REMOTE_USER_TERM_CONN);
			bt_conn_unref(conn);
			conn = NULL;
		}
		send_frame(DISCONNECTED, NULL, 0);
	}
	return 0;
}
