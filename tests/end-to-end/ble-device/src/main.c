/* The device of the BLE end-to-end test (scripts/test-ble-end-to-end.sh): the agent and the
 * BLE transport's rules (agent/core/src/ble_link.c) on native_sim, with a simulated
 * gateway board where the radio would be. The board plays the Zephyr gateway's side of the
 * frames in design/ble.md: it listens on the host port given as the first test argument
 * (-testargs <port>), and the gateway program connects to it as it does to a real board.
 * The device's ID is its device ID.
 *
 * Like a firmware, the device reaches IoF every few seconds (the policy `advertise_every`),
 * sends its report on the open connection once the agent says one is ready, and confirms
 * its flag once it runs with it on. It logs "e2e: state flag=<on|off> report=<pending|none>"
 * each time that changes, which the test reads. */
#include <errno.h>
#include <stdio.h>
#include <string.h>

#include <zephyr/kernel.h>
#include <zephyr/logging/log.h>
#include <zephyr/net/socket.h>

#include <cmdline.h>
#include <stdlib.h>

#include "iof/ble_link.h"
#include "iof/core.h"
#include "iof/iof.h"
#include "iof/transport.h"
#include "iof/zephyr.h"

LOG_MODULE_REGISTER(e2e, LOG_LEVEL_INF);

#define DEVICE_ID "dev-1"
/* The chunk payload the simulated radio takes: small, so that sets and reports span chunks. */
#define PAYLOAD 20
/* How often the device reaches IoF, the firmware's own policy (IOF-101). */
#define ADVERTISE_EVERY K_SECONDS(2)

/* The frames between the board and the gateway program (design/ble.md, "The gateways"). */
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

static const uint8_t key_1[] = {
#include "key-1-public.inc"
};
static const struct iof_key key = {.id = 1, .point = key_1};

static struct iof_platform platform;
static const struct iof_config config = {
	.platform = &platform,
	.device_id = DEVICE_ID,
	.firmware_version = "1.0.0",
	.hardware_revision = "r1",
	.keys = &key,
	.key_count = 1,
};

/* native_sim gives no reset cause, and this device never crashes. */
static bool no_crash(void *ctx)
{
	ARG_UNUSED(ctx);
	return false;
}

static void crash_handled(void *ctx)
{
	ARG_UNUSED(ctx);
}

static uint8_t set_buffer[CONFIG_IOF_RECEIVE_BUFFER_SIZE];
static uint8_t report_buffer[512];
static struct iof_ble_link link;
/* Guards link, connected and client. */
static K_MUTEX_DEFINE(lock);
static K_MUTEX_DEFINE(send_lock);
/* The gateway program's connection, or -1, and whether a contact is open on it. */
static int client = -1;
static bool connected;
/* The connection's number, which each frame from the gateway program starts with. */
static uint8_t number;

/* The host's sockets must never block a thread in a host call, which would stop the whole
 * simulation, so every call here is a non-blocking one and a thread sleeps between tries. */
static void wait_for_socket(void)
{
	k_sleep(K_MSEC(5));
}

static int send_all(const uint8_t *data, size_t len)
{
	while (len > 0) {
		ssize_t n = zsock_send(client, data, len, ZSOCK_MSG_DONTWAIT);

		if (n < 0 && (errno == EAGAIN || errno == EINTR)) {
			wait_for_socket();
			continue;
		}
		if (n <= 0) {
			return -EIO;
		}
		data += n;
		len -= n;
	}
	return 0;
}

static int send_frame(uint8_t kind, const uint8_t *body, size_t len)
{
	uint8_t head[3] = {(len + 1) >> 8, (len + 1) & 0xff, kind};
	int rc;

	k_mutex_lock(&send_lock, K_FOREVER);
	rc = send_all(head, sizeof(head));
	if (rc == 0 && len > 0) {
		rc = send_all(body, len);
	}
	k_mutex_unlock(&send_lock);
	return rc;
}

static int recv_all(uint8_t *data, size_t len)
{
	while (len > 0) {
		ssize_t n = zsock_recv(client, data, len, ZSOCK_MSG_DONTWAIT);

		if (n < 0 && (errno == EAGAIN || errno == EINTR)) {
			wait_for_socket();
			continue;
		}
		if (n <= 0) {
			return -EIO;
		}
		data += n;
		len -= n;
	}
	return 0;
}

/* Notifies the chunks of the message begun. Called with `lock` held. */
static void send_chunks(void)
{
	uint8_t chunk[PAYLOAD + 1];
	size_t n;

	while ((n = iof_ble_link_next_chunk(&link, chunk, PAYLOAD)) > 0) {
		if (send_frame(REPORT_CHUNK, chunk, n) != 0) {
			return;
		}
	}
}

/* A device in range connects, and its first message is its pending report or none, as when
 * a gateway subscribes. Called with `lock` held. */
static void contact(void)
{
	uint8_t body[3 + sizeof(DEVICE_ID) - 1] = {0, PAYLOAD, ++number};

	memcpy(&body[3], DEVICE_ID, sizeof(DEVICE_ID) - 1);
	iof_ble_link_disconnected(&link);
	if (send_frame(CONNECTED, body, sizeof(body)) != 0) {
		return;
	}
	connected = true;
	if (iof_ble_link_begin_check_in(&link) == 0) {
		send_chunks();
	}
}

static void check_flag_set(struct k_work *work)
{
	ARG_UNUSED(work);
	k_mutex_lock(&lock, K_FOREVER);
	(void)iof_ble_link_check_set(&link);
	k_mutex_unlock(&lock);
}
static K_WORK_DEFINE(check_work, check_flag_set);

/* Handles one frame from the gateway program, and answers it. Returns false when the
 * stream has ended. */
static bool handle_frame(void)
{
	uint8_t head[3];
	uint8_t body[PAYLOAD + 8];
	int rc = 0;

	if (recv_all(head, 2) != 0) {
		return false;
	}
	size_t len = ((size_t)head[0] << 8 | head[1]);

	if (len == 0 || len - 1 > sizeof(body) || recv_all(&head[2], 1) != 0 ||
	    recv_all(body, len - 1) != 0) {
		return false;
	}
	k_mutex_lock(&lock, K_FOREVER);
	if (len < 2 || body[0] != number) {
		/* A frame for a connection that has ended is not for this one. */
		k_mutex_unlock(&lock);
		return true;
	}
	switch (head[2]) {
	case FLAG_SET_CHUNK:
		rc = iof_ble_link_flag_set_chunk(&link, body + 1, len - 2);
		if (rc == IOF_BLE_LINK_SET_COMPLETE) {
			k_work_submit(&check_work);
			rc = 0;
		}
		break;
	case CONTROL:
		rc = iof_ble_link_control(&link, body + 1, len - 2);
		break;
	case DISCONNECT:
		connected = false;
		iof_ble_link_disconnected(&link);
		k_mutex_unlock(&lock);
		(void)send_frame(DISCONNECTED, NULL, 0);
		return true;
	default:
		rc = -EINVAL;
	}
	k_mutex_unlock(&lock);
	(void)send_frame(rc == 0 ? DONE : FAILED, NULL, 0);
	return true;
}

static int listen_on(uint16_t port)
{
	struct sockaddr_in address = {
		.sin_family = AF_INET,
		.sin_port = htons(port),
	};
	int one = 1;
	int fd = zsock_socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);

	zsock_inet_pton(AF_INET, "127.0.0.1", &address.sin_addr);
	if (fd < 0 || zsock_setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &one, sizeof(one)) != 0 ||
	    zsock_bind(fd, (struct sockaddr *)&address, sizeof(address)) != 0 ||
	    zsock_listen(fd, 1) != 0 ||
	    zsock_fcntl(fd, ZVFS_F_SETFL, zsock_fcntl(fd, ZVFS_F_GETFL, 0) | ZVFS_O_NONBLOCK) < 0) {
		return -1;
	}
	return fd;
}

/* Serves the gateway program, one connection after another. */
static void board(void *listener, void *unused1, void *unused2)
{
	ARG_UNUSED(unused1);
	ARG_UNUSED(unused2);
	for (;;) {
		int fd = zsock_accept((int)(intptr_t)listener, NULL, NULL);

		if (fd < 0) {
			k_sleep(K_MSEC(20));
			continue;
		}
		k_mutex_lock(&lock, K_FOREVER);
		client = fd;
		k_mutex_unlock(&lock);
		printf("e2e: gateway connected\n");
		while (handle_frame()) {
		}
		k_mutex_lock(&lock, K_FOREVER);
		client = -1;
		connected = false;
		iof_ble_link_disconnected(&link);
		k_mutex_unlock(&lock);
		zsock_close(fd);
	}
}
K_THREAD_STACK_DEFINE(board_stack, 4096);
static struct k_thread board_thread;

static void flag_changed(struct k_work *work)
{
	ARG_UNUSED(work);
	/* The firmware ran with the flag on, and it works. */
	if (iof_flag_is_on(IOF_FLAG_E2E_FLAG)) {
		iof_flag_confirm(IOF_FLAG_E2E_FLAG);
	}
}
static K_WORK_DEFINE(confirm_work, flag_changed);

/* Wakes the loop in main, which sends the reports. */
static K_SEM_DEFINE(report_ready, 0, 1);

void iof_app_report_ready(void)
{
	k_sem_give(&report_ready);
}

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
	ARG_UNUSED(flag);
	ARG_UNUSED(reason);
	k_work_submit(&confirm_work);
}

int main(void)
{
	int argc;
	char **argv;

	native_get_test_cmd_line_args(&argc, &argv);
	if (argc < 1) {
		LOG_ERR("give the gateway port: -testargs <port>");
		return 1;
	}
	int rc = iof_zephyr_platform(&platform);

	if (rc != 0 && rc != -ENOTSUP) {
		LOG_ERR("the platform layer failed to start");
		return 1;
	}
	platform.reset_was_crash = no_crash;
	platform.reset_handled = crash_handled;
	if (iof_init(&config) != 0) {
		LOG_ERR("the agent failed to start");
		return 1;
	}
	iof_ble_link_init(&link, set_buffer, sizeof(set_buffer), report_buffer,
			  sizeof(report_buffer));

	int listener = listen_on((uint16_t)atoi(argv[0]));

	if (listener < 0) {
		LOG_ERR("cannot listen on port %s", argv[0]);
		return 1;
	}
	k_thread_create(&board_thread, board_stack, K_THREAD_STACK_SIZEOF(board_stack), board,
			(void *)(intptr_t)listener, NULL, NULL, 5, 0, K_NO_WAIT);
	printf("e2e: listening\n");

	bool was_on = false;
	bool was_pending = false;
	bool first = true;
	int64_t last_contact = -ADVERTISE_EVERY.ticks;

	while (true) {
		uint8_t peek[sizeof(report_buffer)];
		size_t len;
		uint32_t sequence;
		bool on = iof_flag_is_on(IOF_FLAG_E2E_FLAG);
		bool pending = iof_core_report_take(peek, sizeof(peek), &len, &sequence) !=
			       IOF_ERR_NO_REPORT;

		if (first || on != was_on || pending != was_pending) {
			printf("e2e: state flag=%s report=%s\n", on ? "on" : "off",
			       pending ? "pending" : "none");
			first = false;
			was_on = on;
			was_pending = pending;
		}
		k_mutex_lock(&lock, K_FOREVER);
		if (client >= 0 && !connected && k_uptime_get() - last_contact >= 2000) {
			/* The firmware's policy: reach IoF every two seconds. */
			last_contact = k_uptime_get();
			contact();
		} else if (connected && pending && iof_ble_link_begin_report(&link) == 0) {
			/* The report waits for the open connection, once the agent says it is
			 * ready. */
			send_chunks();
		}
		k_mutex_unlock(&lock);
		(void)k_sem_take(&report_ready, K_MSEC(200));
	}
	return 0;
}
