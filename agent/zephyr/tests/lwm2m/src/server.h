/* A fake LwM2M server on a host UDP socket, which the test drives one message at a
 * time. Each call that waits for the client fails the test if nothing comes. */
#ifndef SERVER_H
#define SERVER_H

#include <stddef.h>
#include <stdint.h>

#include <zephyr/net/coap.h>

/* A message from the client. */
struct server_message {
	uint8_t data[1280];
	struct coap_packet packet;
	uint8_t token[COAP_TOKEN_MAX_LEN];
	uint8_t token_len;
};

/* Opens the socket on 127.0.0.1 and gives its port. */
uint16_t server_start(void);

/* Takes the client's registration and answers 2.01 Created. */
void server_register(void);

/* Takes the client's registration update and answers 2.04 Changed. */
void server_update(void);

/* Writes `len` bytes to resource 0 of the object in blocks of `block` bytes, as protocol
 * v1.2 (LwM2M transport and reference connector) asks of a connector. Returns the code of
 * the answer to the last block sent: the first that is not 2.31 Continue. */
uint8_t server_write(const uint8_t *data, size_t len, size_t block);

/* Observes resource 1 of the object, as a connector does on LwM2M 1.0. */
void server_observe(void);

/* Cancels that observation. */
void server_cancel_observe(void);

/* Waits for the report: a Send on LwM2M 1.1, a notification on 1.0. */
void server_receive_report(struct server_message *report);

/* Answers the report: on 1.1 with `code`; on 1.0 with an acknowledgement when `code` is
 * 2.04 Changed, and with a reset otherwise. */
void server_answer_report(const struct server_message *report, uint8_t code);

/* Reads resource 1 and waits for the answer. The client takes messages in order, so
 * once it answers, it has handled every message the server sent before. */
void server_sync(void);

#endif
