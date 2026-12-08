#include "serial_link.h"

#include <stdbool.h>
#include <string.h>

#include "iof/core.h"
#include "iof/iof.h"
#include "iof/serial_frame.h"

#if !defined(IOF_SERIAL_REPORT_SIZE) || !defined(IOF_RECEIVE_BUFFER_SIZE)
#error "Define IOF_SERIAL_REPORT_SIZE and IOF_RECEIVE_BUFFER_SIZE (see serial_link.h)"
#endif

/* Device to connector, and connector to device. A REFUSED, which says IoF refused a
 * report the connector had already taken, needs nothing from the device. */
#define FRAME_HELLO 0x01
#define FRAME_CHECKIN 0x02
#define FRAME_REPORT 0x03
#define FRAME_ACK 0x81
#define FRAME_SET 0x82

static struct serial_link_config config;
static bool started;

static uint8_t rx_frame[IOF_FRAME_OVERHEAD + IOF_RECEIVE_BUFFER_SIZE];
static struct iof_frame_decoder decoder;
/* A report is the largest payload sent; the device ID is no longer. */
static uint8_t tx_frame[IOF_FRAME_ENCODED_MAX(IOF_SERIAL_REPORT_SIZE)];

/* The report taken and not yet answered. */
static uint8_t report[IOF_SERIAL_REPORT_SIZE];
static size_t report_len;
static uint32_t report_sequence;
static bool report_held;

/* The type of the frame that waits for its ACK, or 0; its number; and when it went. */
static uint8_t awaited;
static uint8_t number;
static uint32_t sent_ms;
static bool hello_needed;

int serial_link_start(const struct serial_link_config *given)
{
    started = false;
    if (given == NULL || given->device_id == NULL || given->device_id[0] == '\0' ||
        strlen(given->device_id) > IOF_SERIAL_REPORT_SIZE || given->write == NULL ||
        given->checkin_period_s == 0 || given->checkin_period_s > UINT32_MAX / 1000 ||
        given->ack_timeout_ms == 0)
        return IOF_ERR_CONFIG;
    config = *given;
    iof_frame_decoder_init(&decoder, rx_frame, sizeof rx_frame);
    report_held = false;
    awaited = 0;
    hello_needed = true;
    started = true;
    return 0;
}

static void handle(void)
{
    if (decoder.type == FRAME_SET) {
        /* A set the agent refuses is named in the report; one it can't store is offered
         * again at the next check-in. */
        (void)iof_core_receive(decoder.payload, decoder.len);
    } else if (decoder.type == FRAME_ACK && awaited != 0 && decoder.number == number) {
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

void serial_link_receive(const uint8_t *bytes, size_t len)
{
    for (size_t i = 0; started && i < len; i++) {
        if (iof_frame_push(&decoder, bytes[i]) == IOF_FRAME_READY)
            handle();
    }
}

static void send(uint8_t type, const uint8_t *payload, size_t len, uint32_t now_ms)
{
    /* Fits: no payload is longer than IOF_SERIAL_REPORT_SIZE. */
    size_t n = iof_frame_encode(type, ++number, payload, len, tx_frame, sizeof tx_frame);

    awaited = type;
    sent_ms = now_ms;
    config.write(tx_frame, n);
}

void serial_link_poll(uint32_t now_ms)
{
    if (!started)
        return;
    iof_core_tick();
    if (awaited != 0) {
        if (now_ms - sent_ms < config.ack_timeout_ms)
            return;
        /* No ACK. The report stays pending in the core for the program's next call, and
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

int serial_link_report_send(void)
{
    int rc;

    if (!started)
        return IOF_ERR_CONFIG;
    if (report_held)
        return SERIAL_LINK_ERR_BUSY;
    rc = iof_core_report_take(report, sizeof report, &report_len, &report_sequence);
    report_held = rc == 0;
    return rc;
}
