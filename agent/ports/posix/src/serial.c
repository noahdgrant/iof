/* The serial transport on a file descriptor (iof/posix_serial.h). */
#include "iof/posix_serial.h"

#include <errno.h>
#include <poll.h>
#include <stdbool.h>
#include <string.h>
#include <unistd.h>

#include "iof/core.h"
#include "iof/serial_frame.h"

#ifndef IOF_SERIAL_REPORT_SIZE
#error "Define IOF_SERIAL_REPORT_SIZE, the largest report sent (see iof/posix_serial.h)"
#endif
#ifndef IOF_RECEIVE_BUFFER_SIZE
#error "Define IOF_RECEIVE_BUFFER_SIZE, the largest flag set (see iof/posix_serial.h)"
#endif

/* Device to connector, and connector to device. A REFUSED, which says IoF refused a
 * report the connector had already taken, needs nothing from the device. */
#define FRAME_HELLO 0x01
#define FRAME_CHECKIN 0x02
#define FRAME_REPORT 0x03
#define FRAME_ACK 0x81
#define FRAME_SET 0x82

#define TICK_MS 1000

static struct iof_posix_serial_config config;
static bool started;

static uint8_t rx_frame[IOF_FRAME_OVERHEAD + IOF_RECEIVE_BUFFER_SIZE];
static struct iof_frame_decoder decoder;
/* A report is the largest payload sent; the device ID is no longer. */
static uint8_t tx_frame[IOF_FRAME_ENCODED_MAX(IOF_SERIAL_REPORT_SIZE)];
/* The frame's length, and how much of it the port has taken. */
static size_t tx_len, tx_done;
static uint8_t report[IOF_SERIAL_REPORT_SIZE];
static uint32_t report_sequence;
/* Whether the firmware asked for a report. Set from any thread. */
static bool report_wanted;

/* The type of the frame that waits for its ACK, or 0; its number; and when the port
 * last took bytes of it. */
static uint8_t awaited;
static uint8_t number;
static uint32_t sent_ms;
static uint32_t ticked_ms;
static bool hello_needed;

int iof_posix_serial_start(const struct iof_posix_serial_config *given)
{
    started = false;
    if (given == NULL || given->fd < 0 || given->device_id == NULL ||
        given->device_id[0] == '\0' || strlen(given->device_id) > IOF_SERIAL_REPORT_SIZE ||
        given->checkin_period_s == 0 || given->checkin_period_s > UINT32_MAX / 1000 ||
        given->ack_timeout_ms == 0 || given->now_ms == NULL)
        return IOF_ERR_CONFIG;
    config = *given;
    iof_frame_decoder_init(&decoder, rx_frame, sizeof rx_frame);
    awaited = 0;
    tx_len = tx_done = 0;
    hello_needed = true;
    ticked_ms = config.now_ms();
    started = true;
    return 0;
}

void iof_posix_serial_report_send(void)
{
    __atomic_store_n(&report_wanted, true, __ATOMIC_RELEASE);
}

static void handle(void)
{
    if (decoder.type == FRAME_SET) {
        /* The report says whether the agent took it. One it could not store is offered
         * again at the next check-in. */
        (void)iof_core_receive(decoder.payload, decoder.len);
    } else if (decoder.type == FRAME_ACK && awaited != 0 && decoder.number == number) {
        if (awaited == FRAME_HELLO) {
            hello_needed = false;
        } else if (awaited == FRAME_REPORT) {
            iof_core_report_delivered(report_sequence);
        }
        awaited = 0;
        iof_core_contact();
    }
}

/* Reads once, so that input that never stops can't keep the caller from its other work.
 * Returns 0, or -1 when the device failed or closed. */
static int receive(int wait_ms)
{
    /* Also wakes when the port has room for the rest of a frame. Only a non-blocking
     * port leaves one, so the read below then returns EAGAIN rather than block. */
    struct pollfd p = {.fd = config.fd,
                       .events = (short)(tx_done < tx_len ? POLLIN | POLLOUT : POLLIN)};
    uint8_t bytes[256];
    int ready = poll(&p, 1, wait_ms);
    ssize_t n;

    if (ready <= 0)
        return ready < 0 && errno != EINTR ? -1 : 0;
    n = read(config.fd, bytes, sizeof bytes);
    if (n <= 0)
        return n < 0 && (errno == EINTR || errno == EAGAIN) ? 0 : -1;
    for (ssize_t i = 0; i < n; i++) {
        if (iof_frame_push(&decoder, bytes[i]) == IOF_FRAME_READY)
            handle();
    }
    return 0;
}

/* Writes what is left of the frame, as far as the port takes it: a non-blocking port
 * that is full takes the rest in later steps. Returns 0, or -1 when the port failed. */
static int flush_frame(void)
{
    while (tx_done < tx_len) {
        ssize_t wrote = write(config.fd, tx_frame + tx_done, tx_len - tx_done);

        if (wrote > 0) {
            tx_done += (size_t)wrote;
            sent_ms = config.now_ms();
        } else if (wrote < 0 && errno == EAGAIN) {
            break;
        } else if (wrote == 0 || errno != EINTR) {
            return -1;
        }
    }
    return 0;
}

static int send_frame(uint8_t type, const uint8_t *payload, size_t len)
{
    /* Fits: no payload is longer than IOF_SERIAL_REPORT_SIZE. */
    tx_len = iof_frame_encode(type, ++number, payload, len, tx_frame, sizeof tx_frame);
    tx_done = 0;
    awaited = type;
    sent_ms = config.now_ms();
    return flush_frame();
}

static int send_due(void)
{
    uint32_t now;
    size_t len;

    if (awaited != 0) {
        if (flush_frame() != 0)
            return -1;
        if (config.now_ms() - sent_ms < config.ack_timeout_ms)
            return 0;
        /* No ACK, or a port that stayed full: the next frame replaces this one. The report
         * stays pending in the agent for the firmware's next call, and the connector may
         * have restarted and forgotten the device's name. */
        awaited = 0;
        hello_needed = true;
    }
    now = config.now_ms();
    if (hello_needed)
        return send_frame(FRAME_HELLO, (const uint8_t *)config.device_id,
                          strlen(config.device_id));
    if (__atomic_exchange_n(&report_wanted, false, __ATOMIC_ACQ_REL) &&
        iof_core_report_take(report, sizeof report, &len, &report_sequence) == 0)
        return send_frame(FRAME_REPORT, report, len);
    if (now - sent_ms >= config.checkin_period_s * 1000)
        return send_frame(FRAME_CHECKIN, NULL, 0);
    return 0;
}

int iof_posix_serial_step(int wait_ms)
{
    int rc;

    if (!started)
        return -1;
    rc = receive(wait_ms);
    if (config.now_ms() - ticked_ms >= TICK_MS) {
        ticked_ms = config.now_ms();
        iof_core_tick();
    }
    if (rc == 0)
        rc = send_due();
    return rc;
}
