#include "server.h"

#include <string.h>

#include <zephyr/net/socket.h>
#include <zephyr/sys/util.h>
#include <zephyr/ztest.h>

#define OBJECT_ID STRINGIFY(CONFIG_IOF_LWM2M_OBJECT_ID)
#define WAIT_MS 10000
#define FORMAT_OPAQUE 42
#define PAYLOAD_MARKER 0xff

static int sock = -1;
static struct sockaddr client_addr;
static socklen_t client_addr_len;
static uint8_t observe_token[] = {0x0b, 0x5e};

/* Host sockets on native_sim can't name the port the host gave, so the server takes the
 * first free one of these, and tests that run at once each get their own. */
#define FIRST_PORT 47000
#define PORTS 1000

uint16_t server_start(void)
{
	sock = zsock_socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP);
	zassert_true(sock >= 0);
	for (uint16_t port = FIRST_PORT; port < FIRST_PORT + PORTS; port++) {
		struct sockaddr_in addr = {.sin_family = AF_INET, .sin_port = htons(port)};

		zsock_inet_pton(AF_INET, "127.0.0.1", &addr.sin_addr);
		if (zsock_bind(sock, (struct sockaddr *)&addr, sizeof(addr)) == 0) {
			return port;
		}
	}
	zassert_unreachable("no free port");
	return 0;
}

/* Waits for the next message from the client. */
static void receive(struct server_message *m)
{
	struct zsock_pollfd fd = {.fd = sock, .events = ZSOCK_POLLIN};

	zassert_equal(zsock_poll(&fd, 1, WAIT_MS), 1, "the client sent nothing");
	client_addr_len = sizeof(client_addr);
	ssize_t n = zsock_recvfrom(sock, m->data, sizeof(m->data), 0, &client_addr,
				   &client_addr_len);

	zassert_true(n > 0);
	/* Zephyr answers a read of an empty resource with a payload marker and no payload,
	 * which RFC 7252 calls a format error and Leshan accepts. So does this server. */
	if (coap_packet_parse(&m->packet, m->data, (uint16_t)n, NULL, 0) != 0 &&
	    m->data[n - 1] == PAYLOAD_MARKER) {
		n--;
	}
	zassert_ok(coap_packet_parse(&m->packet, m->data, (uint16_t)n, NULL, 0));
	m->token_len = coap_header_get_token(&m->packet, m->token);
}

static void transmit(const struct coap_packet *p)
{
	zassert_equal(zsock_sendto(sock, p->data, p->offset, 0, &client_addr, client_addr_len),
		      p->offset);
}

static void path_is(const struct server_message *m, const char *const *segments, size_t count)
{
	struct coap_option options[4];
	int n = coap_find_options(&m->packet, COAP_OPTION_URI_PATH, options, ARRAY_SIZE(options));

	zassert_equal(n, (int)count);
	for (size_t i = 0; i < count; i++) {
		zassert_equal(options[i].len, strlen(segments[i]));
		zassert_mem_equal(options[i].value, segments[i], options[i].len);
	}
}

/* Answers a request from the client with a piggybacked response. */
static void answer(const struct server_message *request, uint8_t code,
		   const char *const *location, size_t location_count)
{
	uint8_t buf[128];
	struct coap_packet p;

	zassert_ok(coap_packet_init(&p, buf, sizeof(buf), COAP_VERSION_1, COAP_TYPE_ACK,
				    request->token_len, request->token, code,
				    coap_header_get_id(&request->packet)));
	for (size_t i = 0; i < location_count; i++) {
		zassert_ok(coap_packet_append_option(&p, COAP_OPTION_LOCATION_PATH,
						     location[i], strlen(location[i])));
	}
	transmit(&p);
}

void server_register(void)
{
	static const char *const rd[] = {"rd"};
	static const char *const location[] = {"rd", "1"};
	struct server_message m;

	receive(&m);
	zassert_equal(coap_header_get_code(&m.packet), COAP_METHOD_POST);
	path_is(&m, rd, ARRAY_SIZE(rd));
	answer(&m, COAP_RESPONSE_CODE_CREATED, location, ARRAY_SIZE(location));
}

void server_update(void)
{
	static const char *const location[] = {"rd", "1"};
	struct server_message m;

	receive(&m);
	zassert_equal(coap_header_get_code(&m.packet), COAP_METHOD_POST);
	path_is(&m, location, ARRAY_SIZE(location));
	answer(&m, COAP_RESPONSE_CODE_CHANGED, NULL, 0);
}

/* Starts a confirmable request from the server. */
static void request(struct coap_packet *p, uint8_t *buf, size_t cap, uint8_t method,
		    const uint8_t *token, uint8_t token_len)
{
	zassert_ok(coap_packet_init(p, buf, (uint16_t)cap, COAP_VERSION_1, COAP_TYPE_CON,
				    token_len, token, method, coap_next_id()));
}

/* Names /OBJECT_ID/0/resource. */
static void uri(struct coap_packet *p, const char *resource)
{
	zassert_ok(coap_packet_append_option(p, COAP_OPTION_URI_PATH, OBJECT_ID,
					     strlen(OBJECT_ID)));
	zassert_ok(coap_packet_append_option(p, COAP_OPTION_URI_PATH, "0", 1));
	zassert_ok(coap_packet_append_option(p, COAP_OPTION_URI_PATH, resource, 1));
}

/* Waits for the client's answer to the request `p`. */
static uint8_t answered(const struct coap_packet *p, struct server_message *m)
{
	receive(m);
	zassert_equal(coap_header_get_type(&m->packet), COAP_TYPE_ACK);
	zassert_equal(coap_header_get_id(&m->packet), coap_header_get_id(p));
	return coap_header_get_code(&m->packet);
}

uint8_t server_write(const uint8_t *data, size_t len, size_t block)
{
	static const uint8_t token[] = {0x77};
	uint8_t szx = (uint8_t)(LOG2(block) - 4);
	uint8_t code = COAP_RESPONSE_CODE_CONTINUE;

	for (size_t num = 0; num * block < len && code == COAP_RESPONSE_CODE_CONTINUE; num++) {
		uint8_t buf[256];
		struct coap_packet p;
		struct server_message m;
		size_t offset = num * block;
		size_t piece = MIN(block, len - offset);
		bool more = offset + piece < len;

		request(&p, buf, sizeof(buf), COAP_METHOD_PUT, token, sizeof(token));
		uri(&p, "0");
		zassert_ok(coap_append_option_int(&p, COAP_OPTION_CONTENT_FORMAT, FORMAT_OPAQUE));
		zassert_ok(coap_append_option_int(&p, COAP_OPTION_BLOCK1,
						  (num << 4) | (more << 3) | szx));
		zassert_ok(coap_append_option_int(&p, COAP_OPTION_SIZE1, len));
		zassert_ok(coap_packet_append_payload_marker(&p));
		zassert_ok(coap_packet_append_payload(&p, data + offset, piece));
		transmit(&p);
		code = answered(&p, &m);
	}
	return code;
}

static void observe(int value)
{
	uint8_t buf[64];
	struct coap_packet p;
	struct server_message m;

	request(&p, buf, sizeof(buf), COAP_METHOD_GET, observe_token, sizeof(observe_token));
	zassert_ok(coap_append_option_int(&p, COAP_OPTION_OBSERVE, value));
	uri(&p, "1");
	zassert_ok(coap_append_option_int(&p, COAP_OPTION_ACCEPT, FORMAT_OPAQUE));
	transmit(&p);
	zassert_equal(answered(&p, &m), COAP_RESPONSE_CODE_CONTENT);
}

void server_observe(void)
{
	observe(0);
}

void server_cancel_observe(void)
{
	observe(1);
}

void server_receive_report(struct server_message *report)
{
	receive(report);
	zassert_equal(coap_header_get_type(&report->packet), COAP_TYPE_CON);
#if defined(CONFIG_LWM2M_VERSION_1_1)
	static const char *const dp[] = {"dp"};

	zassert_equal(coap_header_get_code(&report->packet), COAP_METHOD_POST);
	path_is(report, dp, ARRAY_SIZE(dp));
#else
	zassert_equal(coap_header_get_code(&report->packet), COAP_RESPONSE_CODE_CONTENT);
	zassert_equal(report->token_len, sizeof(observe_token));
	zassert_mem_equal(report->token, observe_token, sizeof(observe_token));
#endif
}

void server_answer_report(const struct server_message *report, uint8_t code)
{
#if defined(CONFIG_LWM2M_VERSION_1_1)
	answer(report, code, NULL, 0);
#else
	uint8_t buf[16];
	struct coap_packet p;
	bool ack = code == COAP_RESPONSE_CODE_CHANGED;

	zassert_ok(coap_packet_init(&p, buf, sizeof(buf), COAP_VERSION_1,
				    ack ? COAP_TYPE_ACK : COAP_TYPE_RESET, 0, NULL, COAP_CODE_EMPTY,
				    coap_header_get_id(&report->packet)));
	transmit(&p);
#endif
}

void server_sync(void)
{
	static const uint8_t token[] = {0x5c};
	uint8_t buf[64];
	struct coap_packet p;
	struct server_message m;

	request(&p, buf, sizeof(buf), COAP_METHOD_GET, token, sizeof(token));
	uri(&p, "1");
	zassert_ok(coap_append_option_int(&p, COAP_OPTION_ACCEPT, FORMAT_OPAQUE));
	transmit(&p);
	zassert_equal(answered(&p, &m), COAP_RESPONSE_CODE_CONTENT);
}
