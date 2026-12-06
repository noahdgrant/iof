/* The agent transport over a UART (serial.h). */
#include "serial.h"

#include "iof/core.h"
#include "iof/serial_frame.h"

#include <errno.h>
#include <string.h>

#include <zephyr/drivers/uart.h>
#include <zephyr/kernel.h>
#include <zephyr/logging/log.h>
#include <zephyr/sys/atomic.h>
#include <zephyr/sys/ring_buffer.h>

#ifndef IOF_SERIAL_RECEIVE_SIZE
#error "Define IOF_SERIAL_RECEIVE_SIZE: IoF has no default for it (see serial.h)"
#endif
#ifndef IOF_SERIAL_REPORT_SIZE
#error "Define IOF_SERIAL_REPORT_SIZE: IoF has no default for it (see serial.h)"
#endif

LOG_MODULE_REGISTER(iof_serial, LOG_LEVEL_INF);

/* Device to connector, and connector to device. */
#define FRAME_HELLO 0x01
#define FRAME_CHECKIN 0x02
#define FRAME_REPORT 0x03
#define FRAME_ACK 0x81
#define FRAME_SET 0x82
#define FRAME_REFUSED 0x83

/* Bytes the UART's interrupt holds for the receive thread. A full ring drops bytes, which
 * the CRC then catches. */
#define RING_SIZE 256
#define RX_STACK 4096
#define TX_STACK 2048

static struct iof_serial_config config;

static uint8_t ring_storage[RING_SIZE];
static struct ring_buf ring;
static K_SEM_DEFINE(rx_ready, 0, 1);

static uint8_t rx_frame[IOF_FRAME_OVERHEAD + IOF_SERIAL_RECEIVE_SIZE];
static struct iof_frame_decoder decoder;

static uint8_t tx_frame[IOF_FRAME_ENCODED_MAX(IOF_SERIAL_REPORT_SIZE)];
static uint8_t report[IOF_SERIAL_REPORT_SIZE];
static size_t report_len;

/* The number of the frame last sent, which its ACK echoes, and the semaphore that ACK
 * gives. Only the transmit thread sends, so one frame waits at a time. */
static uint8_t frame_number;
static atomic_t awaited_number;
static K_SEM_DEFINE(acked, 0, 1);

/* A report taken and not yet acknowledged, and its sequence number. */
static struct k_spinlock lock;
static bool in_flight;
static uint32_t in_flight_sequence;
static K_SEM_DEFINE(wake, 0, 1);

static K_THREAD_STACK_DEFINE(rx_stack, RX_STACK);
static K_THREAD_STACK_DEFINE(tx_stack, TX_STACK);
static struct k_thread rx_thread;
static struct k_thread tx_thread;

static void uart_isr(const struct device *dev, void *user_data)
{
	uint8_t chunk[32];

	ARG_UNUSED(user_data);
	while (uart_irq_update(dev) && uart_irq_is_pending(dev)) {
		if (!uart_irq_rx_ready(dev)) {
			continue;
		}
		int n = uart_fifo_read(dev, chunk, sizeof(chunk));

		if (n > 0) {
			(void)ring_buf_put(&ring, chunk, (uint32_t)n);
			k_sem_give(&rx_ready);
		}
	}
}

static void handle(const struct iof_frame_decoder *frame)
{
	switch (frame->type) {
	case FRAME_ACK:
		if (frame->number == (uint8_t)atomic_get(&awaited_number)) {
			k_sem_give(&acked);
		}
		break;
	case FRAME_SET:
		/* The report carries the result, whether the core took the set or refused it. */
		(void)iof_core_receive(frame->payload, frame->len);
		break;
	case FRAME_REFUSED:
		/* The connector already ACKed the report, so it is not pending; IoF refused it. */
		LOG_WRN("IoF refused a report");
		break;
	default:
		LOG_WRN("a frame of type 0x%02x was ignored", frame->type);
		break;
	}
}

static void rx_main(void *a, void *b, void *c)
{
	uint8_t chunk[32];

	ARG_UNUSED(a);
	ARG_UNUSED(b);
	ARG_UNUSED(c);
	while (true) {
		(void)k_sem_take(&rx_ready, K_FOREVER);
		uint32_t n;

		while ((n = ring_buf_get(&ring, chunk, sizeof(chunk))) > 0) {
			for (uint32_t i = 0; i < n; i++) {
				int result = iof_frame_push(&decoder, chunk[i]);

				if (result == IOF_FRAME_READY) {
					handle(&decoder);
				} else if (result == IOF_FRAME_BAD) {
					LOG_WRN("a damaged or too long frame was dropped");
				}
			}
		}
	}
}

/* Sends a frame and waits for its ACK. Returns whether it came in time. */
static bool send_frame(uint8_t type, const uint8_t *payload, size_t len)
{
	frame_number++;
	size_t n = iof_frame_encode(type, frame_number, payload, len, tx_frame, sizeof(tx_frame));

	if (n == 0) {
		return false;
	}
	k_sem_reset(&acked);
	atomic_set(&awaited_number, frame_number);
	for (size_t i = 0; i < n; i++) {
		uart_poll_out(config.uart, tx_frame[i]);
	}
	return k_sem_take(&acked, K_MSEC(config.ack_timeout_ms)) == 0;
}

/* The report in flight got its answer: delivered or not. */
static void finish(bool delivered)
{
	k_spinlock_key_t key = k_spin_lock(&lock);
	bool was_in_flight = in_flight;
	uint32_t sequence = in_flight_sequence;

	in_flight = false;
	k_spin_unlock(&lock, key);
	if (was_in_flight && delivered) {
		iof_core_report_delivered(sequence);
	}
}

static void tx_main(void *a, void *b, void *c)
{
	bool hello_needed = true;

	ARG_UNUSED(a);
	ARG_UNUSED(b);
	ARG_UNUSED(c);
	while (true) {
		/* The Zephyr platform layer does not tick the core. First in the loop, so that
		 * it runs while the link is dead and only HELLO is tried. */
		iof_core_tick();
		if (hello_needed) {
			if (!send_frame(FRAME_HELLO, (const uint8_t *)config.device_id,
					strlen(config.device_id))) {
				continue;
			}
			hello_needed = false;
			iof_core_contact();
		}
		bool woken = k_sem_take(&wake, K_SECONDS(config.checkin_period_s)) == 0;
		bool ok;

		if (woken && in_flight) {
			ok = send_frame(FRAME_REPORT, report, report_len);
			finish(ok);
		} else {
			ok = send_frame(FRAME_CHECKIN, NULL, 0);
		}
		if (ok) {
			iof_core_contact();
		} else {
			/* The connector may have restarted and forgotten the device's name. */
			hello_needed = true;
		}
	}
}

int iof_serial_start(const struct iof_serial_config *given)
{
	if (given == NULL || given->uart == NULL || given->device_id == NULL ||
	    given->device_id[0] == '\0' || strlen(given->device_id) > IOF_SERIAL_REPORT_SIZE ||
	    given->checkin_period_s == 0 || given->ack_timeout_ms == 0) {
		return -EINVAL;
	}
	if (!device_is_ready(given->uart)) {
		return -ENODEV;
	}
	config = *given;
	ring_buf_init(&ring, sizeof(ring_storage), ring_storage);
	iof_frame_decoder_init(&decoder, rx_frame, sizeof(rx_frame));
	int rc = uart_irq_callback_user_data_set(config.uart, uart_isr, NULL);

	if (rc != 0) {
		return rc;
	}
	uart_irq_rx_enable(config.uart);
	k_thread_create(&rx_thread, rx_stack, K_THREAD_STACK_SIZEOF(rx_stack), rx_main, NULL, NULL,
			NULL, K_PRIO_PREEMPT(8), 0, K_NO_WAIT);
	k_thread_create(&tx_thread, tx_stack, K_THREAD_STACK_SIZEOF(tx_stack), tx_main, NULL, NULL,
			NULL, K_PRIO_PREEMPT(9), 0, K_NO_WAIT);
	return 0;
}

int iof_serial_report_send(void)
{
	k_spinlock_key_t key = k_spin_lock(&lock);

	if (in_flight) {
		k_spin_unlock(&lock, key);
		return IOF_SERIAL_ERR_BUSY;
	}
	in_flight = true;
	k_spin_unlock(&lock, key);

	size_t len;
	uint32_t sequence;
	int rc = iof_core_report_take(report, sizeof(report), &len, &sequence);

	if (rc != 0) {
		finish(false);
		return rc;
	}
	/* Recorded before the transmit thread wakes, so its answer finds them. */
	report_len = len;
	key = k_spin_lock(&lock);
	in_flight_sequence = sequence;
	k_spin_unlock(&lock, key);
	k_sem_give(&wake);
	return 0;
}
