/* A fake MQTT broker on a host TCP socket, which the test drives one packet at a time,
 * on MQTT 3.1.1 or 5 as the build picks. Each call that waits for the client fails the
 * test if nothing comes. */
#ifndef BROKER_H
#define BROKER_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

/* A packet from the client. */
struct broker_packet {
	uint8_t type; /* The fixed header's first byte. */
	uint8_t body[1024];
	size_t len;
};

/* A PUBLISH from the client, read from a packet. */
struct broker_publish {
	char topic[64];
	uint8_t qos;
	uint16_t message_id;
	const uint8_t *payload;
	size_t payload_len;
};

/* A SUBSCRIBE from the client with one topic, read from a packet. */
struct broker_subscribe {
	uint16_t message_id;
	char topic[64];
	uint8_t qos;
};

/* Opens the listening socket on 127.0.0.1 and gives its port. */
uint16_t broker_start(void);

/* Takes the client's connection and its CONNECT, and answers CONNACK accepted, with the
 * session present or not. */
void broker_accept(bool session_present);

/* Closes the client's connection. */
void broker_close(void);

/* Waits for the client's next packet. */
void broker_receive(struct broker_packet *packet);

void broker_receive_subscribe(struct broker_subscribe *subscribe);

/* A SUBSCRIBE from the client with up to three topics, read from a packet. */
struct broker_subscription {
	uint16_t message_id;
	size_t count;
	char topics[3][64];
	uint8_t qos[3];
};

void broker_receive_subscription(struct broker_subscription *subscription);

/* Answers a SUBSCRIBE with one return code a topic. */
void broker_suback_codes(uint16_t message_id, const uint8_t *codes, size_t count);

/* Waits for a PUBLISH and reads it; `packet` holds its bytes. */
void broker_receive_publish(struct broker_packet *packet, struct broker_publish *publish);

/* Waits for a PUBACK and gives its message ID. */
uint16_t broker_receive_puback(void);

/* Answers a SUBSCRIBE with one return code: the granted QoS, or 0x80 for a refusal. */
void broker_suback(uint16_t message_id, uint8_t code);

/* Answers a PUBLISH. A reason code other than 0, sent only on MQTT 5, refuses it. */
void broker_puback(uint16_t message_id, uint8_t reason);

/* Publishes to the client at QoS 1. */
void broker_publish(const char *topic, uint16_t message_id, const uint8_t *payload, size_t len);

/* Publishes to the client at QoS 0. */
void broker_publish_qos0(const char *topic, const uint8_t *payload, size_t len);

/* Starts a QoS 1 PUBLISH of `len` bytes, sends only `sent` of them and closes the
 * connection. */
void broker_publish_cut(const char *topic, uint16_t message_id, const uint8_t *payload, size_t len,
			size_t sent);

/* Takes the client's PINGREQ, which must be its next packet, and answers it. */
void broker_pong(void);

#endif
