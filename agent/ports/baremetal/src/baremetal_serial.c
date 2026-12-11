#include "iof/baremetal_serial.h"

#include <stdbool.h>
#include <string.h>

#include "iof/baremetal.h"
#include "iof/serial_frame.h"

#ifndef IOF_SERIAL_REPORT_SIZE
#error "Define IOF_SERIAL_REPORT_SIZE: IoF has no default for it (see iof/baremetal_serial.h)"
#endif

/* Device to connector, and connector to device. */
#define FRAME_HELLO 0x01
#define FRAME_CHECKIN 0x02
#define FRAME_REPORT 0x03
#define FRAME_ACK 0x81
#define FRAME_SET 0x82

/* The largest frame of a set and an ACK, encoded, and the one byte a ring leaves empty. */
#define RING_SIZE (IOF_FRAME_ENCODED_MAX(IOF_RECEIVE_BUFFER_SIZE) + IOF_FRAME_ENCODED_MAX(0) + 1)

static struct iof_serial_config config;
static volatile bool started;

/* Filled by iof_serial_receive, which may be an interrupt, and emptied by the main loop.
 * Each side writes only its own index, and the byte is stored before the index that says
 * it is there. */
static volatile uint8_t ring[RING_SIZE];
static volatile size_t ring_in, ring_out;

static uint8_t rx_frame[IOF_FRAME_OVERHEAD + IOF_RECEIVE_BUFFER_SIZE];
static struct iof_frame_decoder decoder;

static uint8_t tx_frame[IOF_FRAME_ENCODED_MAX(IOF_SERIAL_REPORT_SIZE)];

/* The report taken and not yet answered. */
static uint8_t report[IOF_SERIAL_REPORT_SIZE];
static size_t report_len;
static uint32_t report_sequence;
static bool report_held;

/* The type of the frame that waits for its ACK, or 0; its number; and when it went. */
static uint8_t awaited;
static uint8_t frame_number;
static uint32_t sent_ms;
static bool hello_needed;

int iof_serial_start(const struct iof_serial_config *given)
{
    started = false;
    if (given == NULL || given->device_id == NULL || given->device_id[0] == '\0' ||
        strlen(given->device_id) > IOF_SERIAL_REPORT_SIZE || given->write == NULL ||
        given->checkin_period_s == 0 || given->checkin_period_s > UINT32_MAX / 1000 ||
        given->ack_timeout_ms == 0)
        return IOF_ERR_CONFIG;
    config = *given;
    ring_in = ring_out = 0;
    iof_frame_decoder_init(&decoder, rx_frame, sizeof rx_frame);
    report_held = false;
    awaited = 0;
    hello_needed = true;
    started = true;
    return 0;
}

void iof_serial_receive(uint8_t byte)
{
    size_t next = (ring_in + 1) % RING_SIZE;

    if (!started || next == ring_out)
        return;
    ring[ring_in] = byte;
    ring_in = next;
}

static void handle(void)
{
    if (decoder.type == FRAME_SET) {
        /* A set that can't be taken is dropped: the next check-in offers it again. */
        (void)iof_baremetal_deliver(decoder.payload, decoder.len);
    } else if (decoder.type == FRAME_ACK && awaited != 0 && decoder.number == frame_number) {
        if (awaited == FRAME_HELLO) {
            hello_needed = false;
        } else if (awaited == FRAME_REPORT) {
            report_held = false;
            iof_core_report_delivered(report_sequence);
        }
        awaited = 0;
        iof_core_contact();
    }
}

static void send(uint8_t type, const uint8_t *payload, size_t len, uint32_t now_ms)
{
    /* Fits: no payload is longer than IOF_SERIAL_REPORT_SIZE. */
    size_t n = iof_frame_encode(type, ++frame_number, payload, len, tx_frame, sizeof tx_frame);

    awaited = type;
    sent_ms = now_ms;
    config.write(tx_frame, n);
}

void iof_serial_poll(uint32_t now_ms)
{
    if (!started)
        return;
    while (ring_out != ring_in) {
        uint8_t byte = ring[ring_out];

        ring_out = (ring_out + 1) % RING_SIZE;
        if (iof_frame_push(&decoder, byte) == IOF_FRAME_READY)
            handle();
    }
    if (awaited != 0) {
        if (now_ms - sent_ms < config.ack_timeout_ms)
            return;
        /* No ACK. The report stays pending in the core for the firmware's next call, and
         * the connector may have restarted and forgotten the device's name. */
        if (awaited == FRAME_REPORT)
            report_held = false;
        awaited = 0;
        hello_needed = true;
    }
    if (hello_needed)
        send(FRAME_HELLO, (const uint8_t *)config.device_id, strlen(config.device_id), now_ms);
    else if (report_held)
        send(FRAME_REPORT, report, report_len, now_ms);
    else if (now_ms - sent_ms >= config.checkin_period_s * 1000)
        send(FRAME_CHECKIN, NULL, 0, now_ms);
}

int iof_serial_report_send(void)
{
    int rc;

    if (!started)
        return IOF_ERR_CONFIG;
    if (report_held)
        return IOF_SERIAL_ERR_BUSY;
    rc = iof_core_report_take(report, sizeof report, &report_len, &report_sequence);
    report_held = rc == 0;
    return rc;
}
