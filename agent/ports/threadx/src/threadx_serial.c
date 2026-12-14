/* The serial example's transport on ThreadX (iof/threadx_serial.h). One thread owns the
 * link: it alone writes to the port, decodes what arrives and waits for each frame's ACK. */
#include "iof/threadx_serial.h"

#include <stdbool.h>
#include <string.h>

#include "tx_api.h"

#include "iof/core.h"
#include "iof/serial_frame.h"

#ifndef IOF_SERIAL_THREAD_STACK_BYTES
#error "Define IOF_SERIAL_THREAD_STACK_BYTES, the link thread's stack in bytes (see iof/threadx_serial.h)"
#endif
#ifndef IOF_SERIAL_RX_QUEUE_BYTES
#error "Define IOF_SERIAL_RX_QUEUE_BYTES, the received bytes that can wait (see iof/threadx_serial.h)"
#endif

/* Device to connector, and connector to device. */
#define FRAME_HELLO 0x01
#define FRAME_CHECKIN 0x02
#define FRAME_REPORT 0x03
#define FRAME_ACK 0x81
#define FRAME_SET 0x82

/* What the queue holds: a received byte, or this, which only wakes the link thread. */
#define WAKE 0x100u

static struct iof_serial_config config;
static bool started;

static TX_THREAD thread;
static ULONG thread_stack[(IOF_SERIAL_THREAD_STACK_BYTES + sizeof(ULONG) - 1) / sizeof(ULONG)];
static TX_QUEUE queue;
static ULONG queue_items[IOF_SERIAL_RX_QUEUE_BYTES];
static volatile bool report_wanted;

static uint8_t rx_frame[IOF_FRAME_OVERHEAD + IOF_RECEIVE_BUFFER_SIZE];
static struct iof_frame_decoder decoder;
static uint8_t tx_frame[IOF_FRAME_ENCODED_MAX(IOF_THREADX_REPORT_SIZE)];

/* The number of the frame last sent, which its ACK echoes. */
static uint8_t frame_number;
/* Whether the next frame must be HELLO: at the start, and after a frame got no ACK, as the
 * connector may have restarted and forgotten the device's name. */
static bool hello_needed;

/* Waits up to `ticks` for the next item from the port, and takes it. Returns whether it
 * was the ACK of the frame last sent. */
static bool take(ULONG ticks)
{
    ULONG item;

    if (tx_queue_receive(&queue, &item, ticks) != TX_SUCCESS || item == WAKE ||
        iof_frame_push(&decoder, (uint8_t)item) != IOF_FRAME_READY)
        return false;
    if (decoder.type == FRAME_SET) {
        /* The report carries the result. A set that finds the last one still being checked
         * is dropped, and a later check-in offers it again. */
        (void)iof_threadx_deliver(decoder.payload, decoder.len);
    }
    /* A REFUSED report was ACKed already, so it is not pending. */
    return decoder.type == FRAME_ACK && decoder.number == frame_number;
}

/* Sends a frame and waits for its ACK, which is server contact. Returns whether it came
 * in time. */
static bool send_frame(uint8_t type, const uint8_t *payload, size_t len)
{
    const ULONG timeout =
        (ULONG)(((uint64_t)config.ack_timeout_ms * TX_TIMER_TICKS_PER_SECOND + 999) / 1000);
    ULONG start, waited;
    size_t n;

    frame_number++;
    n = iof_frame_encode(type, frame_number, payload, len, tx_frame, sizeof tx_frame);
    config.write(config.ctx, tx_frame, n);
    start = tx_time_get();
    while ((waited = tx_time_get() - start) < timeout) {
        if (take(timeout - waited)) {
            iof_core_contact();
            return true;
        }
    }
    hello_needed = true;
    return false;
}

/* The ThreadX transport's link: it runs on the link thread, under iof_threadx_report_send. */
static int send_report(void *ctx, const uint8_t *report, size_t len)
{
    (void)ctx;
    return send_frame(FRAME_REPORT, report, len) ? 0 : -1;
}

static const struct iof_threadx_link link = {.send = send_report};

static void link_thread(ULONG arg)
{
    const ULONG period = (ULONG)config.checkin_period_s * TX_TIMER_TICKS_PER_SECOND;
    ULONG checked_in = 0, waited;

    (void)arg;
    for (;;) {
        if (hello_needed) {
            if (send_frame(FRAME_HELLO, (const uint8_t *)config.device_id,
                           strlen(config.device_id))) {
                hello_needed = false;
                checked_in = tx_time_get();
            }
        } else if (report_wanted) {
            report_wanted = false;
            /* A report not sent stays pending for the firmware's next call. */
            (void)iof_threadx_report_send();
        } else if ((waited = tx_time_get() - checked_in) >= period) {
            checked_in = tx_time_get();
            (void)send_frame(FRAME_CHECKIN, NULL, 0);
        } else {
            (void)take(period - waited);
        }
    }
}

int iof_serial_start(const struct iof_serial_config *given, UINT link_priority,
                     UINT agent_priority)
{
    static CHAR thread_name[] = "link", queue_name[] = "link-rx";

    if (started || given == NULL || given->write == NULL || given->device_id == NULL ||
        given->device_id[0] == '\0' || strlen(given->device_id) > IOF_THREADX_REPORT_SIZE ||
        given->checkin_period_s == 0 || given->ack_timeout_ms == 0 ||
        link_priority >= TX_MAX_PRIORITIES)
        return IOF_ERR_CONFIG;
    if (iof_threadx_transport_start(agent_priority, &link) != 0)
        return IOF_ERR_CONFIG;
    config = *given;
    hello_needed = true;
    iof_frame_decoder_init(&decoder, rx_frame, sizeof rx_frame);
    (void)tx_queue_create(&queue, queue_name, TX_1_ULONG, queue_items, sizeof queue_items);
    /* Set first: the thread may outrank the caller and run inside tx_thread_create, which
     * takes any thread whose priority is checked above, here in a thread. */
    started = true;
    (void)tx_thread_create(&thread, thread_name, link_thread, 0, thread_stack,
                           sizeof thread_stack, link_priority, link_priority, TX_NO_TIME_SLICE,
                           TX_AUTO_START);
    return 0;
}

static void put(ULONG item, ULONG wait)
{
    if (started)
        (void)tx_queue_send(&queue, &item, wait);
}

void iof_serial_report_send(void)
{
    if (!started)
        return;
    report_wanted = true;
    /* With the queue full, the bytes in it wake the thread. */
    put(WAKE, TX_NO_WAIT);
}

void iof_serial_received_from_isr(uint8_t byte) { put(byte, TX_NO_WAIT); }

void iof_serial_received(const uint8_t *bytes, size_t len)
{
    for (size_t i = 0; i < len; i++)
        put(bytes[i], TX_WAIT_FOREVER);
}
