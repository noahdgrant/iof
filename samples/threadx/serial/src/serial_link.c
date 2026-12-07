#include "serial_link.h"

#include <stdbool.h>
#include <string.h>

#include "iof/core.h"
#include "iof/serial_frame.h"
#include "iof/threadx.h"

/* Device to connector, and connector to device. A REFUSED, which says IoF refused a
 * report the connector had already taken, needs nothing from the device. */
#define FRAME_HELLO 0x01
#define FRAME_CHECKIN 0x02
#define FRAME_REPORT 0x03
#define FRAME_ACK 0x81
#define FRAME_SET 0x82

#define STACK_BYTES 4096
/* What waits for the thread: each a byte received, or WAKE. */
#define QUEUE_LENGTH 1024
#define WAKE 0x100u
#define NO_ACK (-1)

static struct serial_link_config config;
static bool started;

static TX_THREAD thread;
static ULONG stack[STACK_BYTES / sizeof(ULONG)];
static TX_QUEUE queue;
static ULONG queue_items[QUEUE_LENGTH];

static uint8_t rx_frame[IOF_FRAME_OVERHEAD + IOF_RECEIVE_BUFFER_SIZE];
static struct iof_frame_decoder decoder;
/* A report is the largest payload sent; the device ID is no longer. */
static uint8_t tx_frame[IOF_FRAME_ENCODED_MAX(IOF_THREADX_REPORT_SIZE)];
/* The number of the frame last sent, which its ACK echoes. */
static uint8_t number;
static bool hello_needed;
/* The tick of the last check-in or report the connector acknowledged. */
static ULONG checked_in_at;

static ULONG ticks_from_ms(uint32_t ms)
{
    return (ULONG)(((uint64_t)ms * TX_TIMER_TICKS_PER_SECOND + 999) / 1000);
}

/* Takes what the queue holds for up to `ticks`. Returns true when the ACK of frame
 * `awaited` arrived. With NO_ACK awaited it returns, false, at a WAKE too. */
static bool receive(int awaited, ULONG ticks)
{
    ULONG start = tx_time_get();
    ULONG elapsed = 0;
    ULONG item;

    while (elapsed < ticks && tx_queue_receive(&queue, &item, ticks - elapsed) == TX_SUCCESS) {
        if (item == WAKE) {
            if (awaited == NO_ACK)
                return false;
        } else if (iof_frame_push(&decoder, (uint8_t)item) == IOF_FRAME_READY) {
            if (decoder.type == FRAME_ACK && decoder.number == awaited)
                return true;
            /* A set the agent has no room for yet is dropped: IoF offers it again at the
             * next check-in. The report says whether the agent took it. */
            if (decoder.type == FRAME_SET)
                (void)iof_threadx_deliver(decoder.payload, decoder.len);
        }
        elapsed = tx_time_get() - start;
    }
    return false;
}

/* Sends a frame and waits for its ACK, which is server contact. */
static bool exchange(uint8_t type, const uint8_t *payload, size_t len)
{
    size_t n;

    number++;
    n = iof_frame_encode(type, number, payload, len, tx_frame, sizeof tx_frame);
    config.write(tx_frame, n);
    if (!receive(number, ticks_from_ms(config.ack_timeout_ms))) {
        hello_needed = true;
        return false;
    }
    iof_core_contact();
    if (type != FRAME_HELLO)
        checked_in_at = tx_time_get();
    return true;
}

static int send_report(void *ctx, const uint8_t *report, size_t len)
{
    (void)ctx;
    return exchange(FRAME_REPORT, report, len) ? 0 : -1;
}

static const struct iof_threadx_link port_link = {.send = send_report};

static void link_thread(ULONG arg)
{
    const ULONG period = (ULONG)config.checkin_period_s * TX_TIMER_TICKS_PER_SECOND;

    (void)arg;
    checked_in_at = tx_time_get();
    for (;;) {
        int rc;
        ULONG since;

        if (hello_needed) {
            if (!exchange(FRAME_HELLO, (const uint8_t *)config.device_id,
                          strlen(config.device_id)))
                continue;
            hello_needed = false;
        }
        /* The firmware's report policy (IOF-101): send as soon as one waits. */
        rc = iof_threadx_report_send();
        if (rc == 0 || rc == IOF_ERR_SEND)
            continue;
        since = tx_time_get() - checked_in_at;
        if (since >= period)
            (void)exchange(FRAME_CHECKIN, NULL, 0);
        else
            (void)receive(NO_ACK, period - since);
    }
}

int serial_link_start(const struct serial_link_config *given)
{
    static CHAR thread_name[] = "link", queue_name[] = "link-rx";

    if (started || given == NULL || given->device_id == NULL || given->device_id[0] == '\0' ||
        strlen(given->device_id) > IOF_THREADX_REPORT_SIZE || given->write == NULL ||
        given->checkin_period_s == 0 || given->ack_timeout_ms == 0 ||
        given->link_priority >= TX_MAX_PRIORITIES)
        return IOF_ERR_CONFIG;
    config = *given;
    iof_frame_decoder_init(&decoder, rx_frame, sizeof rx_frame);
    hello_needed = true;
    if (iof_threadx_transport_start(config.agent_priority, &port_link) != 0)
        return IOF_ERR_CONFIG;
    (void)tx_queue_create(&queue, queue_name, TX_1_ULONG, queue_items, sizeof queue_items);
    /* Set first: the thread may outrank the caller and run inside tx_thread_create, which
     * takes any thread whose priority is checked above, here in a thread. */
    started = true;
    (void)tx_thread_create(&thread, thread_name, link_thread, 0, stack, sizeof stack,
                           config.link_priority, config.link_priority, TX_NO_TIME_SLICE,
                           TX_AUTO_START);
    return 0;
}

static void put(ULONG item)
{
    if (started)
        (void)tx_queue_send(&queue, &item, TX_NO_WAIT);
}

void serial_link_receive(uint8_t byte) { put(byte); }

void serial_link_report_ready(void) { put(WAKE); }
