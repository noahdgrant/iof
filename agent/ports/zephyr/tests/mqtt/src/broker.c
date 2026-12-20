#include "broker.h"

#include <string.h>

#include <zephyr/net/socket.h>
#include <zephyr/ztest.h>

#define WAIT_MS 10000

#define CONNECT 0x10
#define CONNACK 0x20
#define PUBLISH 0x30
#define PUBACK 0x40
#define SUBSCRIBE 0x82
#define SUBACK 0x90
#define PINGREQ 0xc0
#define PINGRESP 0xd0

/* MQTT 5 adds a properties length after a packet's variable header; this broker sends
 * no properties and skips the client's. */
#if defined(CONFIG_MQTT_VERSION_5_0)
#define PROPERTIES 1
#else
#define PROPERTIES 0
#endif

static int listener = -1;
static int conn = -1;

/* Host sockets on native_sim can't name the port the host gave, so the broker takes the
 * first free one of these, and tests that run at once each get their own. */
#define FIRST_PORT 48000
#define PORTS 1000

uint16_t broker_start(void)
{
	listener = zsock_socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
	zassert_true(listener >= 0);
	for (uint16_t port = FIRST_PORT; port < FIRST_PORT + PORTS; port++) {
		struct sockaddr_in addr = {.sin_family = AF_INET, .sin_port = htons(port)};

		zsock_inet_pton(AF_INET, "127.0.0.1", &addr.sin_addr);
		if (zsock_bind(listener, (struct sockaddr *)&addr, sizeof(addr)) == 0) {
			zassert_ok(zsock_listen(listener, 1));
			return port;
		}
	}
	zassert_unreachable("no free port");
	return 0;
}

static void read_exactly(uint8_t *buf, size_t len)
{
	while (len > 0) {
		struct zsock_pollfd fd = {.fd = conn, .events = ZSOCK_POLLIN};

		zassert_equal(zsock_poll(&fd, 1, WAIT_MS), 1, "the client sent nothing");
		ssize_t n = zsock_recv(conn, buf, len, 0);

		zassert_true(n > 0, "the client closed the connection");
		buf += n;
		len -= (size_t)n;
	}
}

static void send_all(const uint8_t *buf, size_t len)
{
	zassert_equal(zsock_send(conn, buf, len, 0), (ssize_t)len);
}

void broker_receive(struct broker_packet *packet)
{
	uint8_t byte;
	size_t len = 0;

	read_exactly(&packet->type, 1);
	for (int shift = 0;; shift += 7) {
		read_exactly(&byte, 1);
		len |= (size_t)(byte & 0x7f) << shift;
		if ((byte & 0x80) == 0) {
			break;
		}
	}
	zassert_true(len <= sizeof(packet->body));
	packet->len = len;
	read_exactly(packet->body, len);
}

void broker_accept(bool session_present)
{
	struct broker_packet connect;
	struct zsock_pollfd fd = {.fd = listener, .events = ZSOCK_POLLIN};

	zassert_equal(zsock_poll(&fd, 1, WAIT_MS), 1, "the client did not connect");
	conn = zsock_accept(listener, NULL, NULL);
	zassert_true(conn >= 0);
	broker_receive(&connect);
	zassert_equal(connect.type, CONNECT);

	uint8_t connack[] = {CONNACK, 2 + PROPERTIES, session_present ? 1 : 0, 0, 0};

	send_all(connack, 2 + 2 + PROPERTIES);
}

void broker_close(void)
{
	if (conn >= 0) {
		zsock_close(conn);
		conn = -1;
	}
}

static uint16_t u16(const uint8_t *p)
{
	return (uint16_t)((p[0] << 8) | p[1]);
}

/* Skips a properties length of one byte: the client sends no properties. */
static size_t skip_properties(const uint8_t *p)
{
	if (PROPERTIES) {
		zassert_equal(p[0], 0, "the client sent properties");
	}
	return PROPERTIES;
}

static void copy_topic(char *dst, size_t cap, const uint8_t *p, size_t len)
{
	zassert_true(len < cap);
	memcpy(dst, p, len);
	dst[len] = '\0';
}

void broker_receive_subscribe(struct broker_subscribe *subscribe)
{
	struct broker_packet packet;

	broker_receive(&packet);
	zassert_equal(packet.type, SUBSCRIBE);
	const uint8_t *p = packet.body;

	subscribe->message_id = u16(p);
	p += 2;
	p += skip_properties(p);
	size_t topic_len = u16(p);

	p += 2;
	copy_topic(subscribe->topic, sizeof(subscribe->topic), p, topic_len);
	p += topic_len;
	subscribe->qos = *p & 0x03;
	p++;
	zassert_equal(p - packet.body, packet.len, "more than one topic");
}

void broker_receive_subscription(struct broker_subscription *subscription)
{
	struct broker_packet packet;

	broker_receive(&packet);
	zassert_equal(packet.type, SUBSCRIBE);
	const uint8_t *p = packet.body;
	const uint8_t *end = packet.body + packet.len;

	subscription->message_id = u16(p);
	p += 2;
	p += skip_properties(p);
	subscription->count = 0;
	while (p < end) {
		size_t i = subscription->count++;

		zassert_true(i < ARRAY_SIZE(subscription->topics), "more than three topics");
		size_t topic_len = u16(p);

		p += 2;
		copy_topic(subscription->topics[i], sizeof(subscription->topics[i]), p, topic_len);
		p += topic_len;
		subscription->qos[i] = *p & 0x03;
		p++;
	}
	zassert_equal(p, end);
}

void broker_suback_codes(uint16_t message_id, const uint8_t *codes, size_t count)
{
	uint8_t suback[2 + 2 + PROPERTIES + 3] = {SUBACK, (uint8_t)(2 + PROPERTIES + count),
						  message_id >> 8, message_id & 0xff};

	zassert_true(count <= 3);
	memcpy(&suback[4 + PROPERTIES], codes, count);
	send_all(suback, 4 + PROPERTIES + count);
}

void broker_receive_publish(struct broker_packet *packet, struct broker_publish *publish)
{
	broker_receive(packet);
	zassert_equal(packet->type & 0xf0, PUBLISH);
	publish->qos = (packet->type >> 1) & 0x03;
	const uint8_t *p = packet->body;
	size_t topic_len = u16(p);

	p += 2;
	copy_topic(publish->topic, sizeof(publish->topic), p, topic_len);
	p += topic_len;
	publish->message_id = 0;
	if (publish->qos > 0) {
		publish->message_id = u16(p);
		p += 2;
	}
	p += skip_properties(p);
	publish->payload = p;
	publish->payload_len = packet->len - (size_t)(p - packet->body);
}

uint16_t broker_receive_puback(void)
{
	struct broker_packet packet;

	broker_receive(&packet);
	zassert_equal(packet.type, PUBACK);
	zassert_true(packet.len >= 2);
	return u16(packet.body);
}

void broker_suback(uint16_t message_id, uint8_t code)
{
	uint8_t suback[] = {SUBACK, 3 + PROPERTIES, message_id >> 8, message_id & 0xff, 0, 0};

	suback[4 + PROPERTIES] = code;
	send_all(suback, 2 + 3 + PROPERTIES);
}

void broker_puback(uint16_t message_id, uint8_t reason)
{
	uint8_t puback[] = {PUBACK, 2, message_id >> 8, message_id & 0xff, reason};

	if (reason != 0) {
		zassert_true(PROPERTIES, "a PUBACK has a reason code only on MQTT 5");
		puback[1] = 3;
	}
	send_all(puback, 2 + puback[1]);
}

/* Sends a PUBLISH of `len` bytes of payload, of which only `sent` follow. */
static void publish_to_client(const char *topic, uint8_t qos, uint16_t message_id,
			      const uint8_t *payload, size_t len, size_t sent)
{
	size_t topic_len = strlen(topic);
	size_t remaining = 2 + topic_len + (qos > 0 ? 2 : 0) + PROPERTIES + len;
	uint8_t header[16];
	size_t n = 0;

	header[n++] = PUBLISH | (uint8_t)(qos << 1);
	do {
		uint8_t byte = remaining & 0x7f;

		remaining >>= 7;
		header[n++] = remaining > 0 ? (byte | 0x80) : byte;
	} while (remaining > 0);
	header[n++] = (uint8_t)(topic_len >> 8);
	header[n++] = (uint8_t)topic_len;
	send_all(header, n);
	send_all((const uint8_t *)topic, topic_len);

	if (qos > 0) {
		uint8_t id[] = {message_id >> 8, message_id & 0xff};

		send_all(id, sizeof(id));
	}
	if (PROPERTIES) {
		static const uint8_t none;

		send_all(&none, 1);
	}
	if (sent > 0) {
		send_all(payload, sent);
	}
}

void broker_publish(const char *topic, uint16_t message_id, const uint8_t *payload, size_t len)
{
	publish_to_client(topic, 1, message_id, payload, len, len);
}

void broker_publish_qos0(const char *topic, const uint8_t *payload, size_t len)
{
	publish_to_client(topic, 0, 0, payload, len, len);
}

void broker_publish_cut(const char *topic, uint16_t message_id, const uint8_t *payload, size_t len,
			size_t sent)
{
	publish_to_client(topic, 1, message_id, payload, len, sent);
	broker_close();
}

void broker_pong(void)
{
	struct broker_packet packet;
	static const uint8_t pingresp[] = {PINGRESP, 0};

	broker_receive(&packet);
	zassert_equal(packet.type, PINGREQ, "the client sent 0x%02x before its ping", packet.type);
	send_all(pingresp, sizeof(pingresp));
}
