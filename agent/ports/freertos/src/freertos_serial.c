/* The serial example's transport on FreeRTOS (iof/freertos_serial.h). One task owns the
 * link: it alone writes to the port, decodes what arrives and waits for each frame's ACK. */
#include "iof/freertos_serial.h"

#include <stdbool.h>
#include <string.h>

#include "FreeRTOS.h"
#include "queue.h"
#include "task.h"

#include "iof/core.h"
#include "iof/serial_frame.h"

#ifndef IOF_SERIAL_TASK_STACK_WORDS
#error "Define IOF_SERIAL_TASK_STACK_WORDS, the link task's stack in words (see iof/freertos_serial.h)"
#endif
#ifndef IOF_SERIAL_RX_QUEUE_BYTES
#error "Define IOF_SERIAL_RX_QUEUE_BYTES, the received bytes that can wait (see iof/freertos_serial.h)"
#endif

/* Device to connector, and connector to device. */
#define FRAME_HELLO 0x01
#define FRAME_CHECKIN 0x02
#define FRAME_REPORT 0x03
#define FRAME_ACK 0x81
#define FRAME_SET 0x82

/* What the queue holds: a received byte, or this, which only wakes the link task. */
#define WAKE 0x100u

static struct iof_serial_config config;
static bool started;

static StaticTask_t task_storage;
static StackType_t task_stack[IOF_SERIAL_TASK_STACK_WORDS] __attribute__((aligned(16)));
static StaticQueue_t queue_storage;
static uint8_t queue_bytes[IOF_SERIAL_RX_QUEUE_BYTES * sizeof(uint16_t)];
static QueueHandle_t queue;
static volatile bool report_wanted;

static uint8_t rx_frame[IOF_FRAME_OVERHEAD + IOF_RECEIVE_BUFFER_SIZE];
static struct iof_frame_decoder decoder;
static uint8_t tx_frame[IOF_FRAME_ENCODED_MAX(IOF_FREERTOS_REPORT_SIZE)];

/* The number of the frame last sent, which its ACK echoes. */
static uint8_t frame_number;
/* Whether the next frame must be HELLO: at the start, and after a frame got no ACK, as the
 * connector may have restarted and forgotten the device's name. */
static bool hello_needed;

/* Waits up to `timeout` for the next item from the port, and takes it. Returns whether it
 * was the ACK of the frame last sent. */
static bool take(TickType_t timeout)
{
    uint16_t item;

    if (xQueueReceive(queue, &item, timeout) != pdTRUE || item == WAKE ||
        iof_frame_push(&decoder, (uint8_t)item) != IOF_FRAME_READY)
        return false;
    if (decoder.type == FRAME_SET) {
        /* The report carries the result. A set that finds the last one still waiting is
         * dropped, and a later check-in offers it again. */
        (void)iof_freertos_deliver(decoder.payload, decoder.len);
    }
    /* A REFUSED report was ACKed already, so it is not pending. */
    return decoder.type == FRAME_ACK && decoder.number == frame_number;
}

/* Sends a frame and waits for its ACK, which is server contact. Returns whether it came
 * in time. */
static bool send_frame(uint8_t type, const uint8_t *payload, size_t len)
{
    const TickType_t timeout = pdMS_TO_TICKS(config.ack_timeout_ms);
    TickType_t start, waited;
    size_t n;

    frame_number++;
    n = iof_frame_encode(type, frame_number, payload, len, tx_frame, sizeof tx_frame);
    config.write(config.ctx, tx_frame, n);
    start = xTaskGetTickCount();
    while ((waited = xTaskGetTickCount() - start) < timeout) {
        if (take(timeout - waited)) {
            iof_core_contact();
            return true;
        }
    }
    hello_needed = true;
    return false;
}

/* The FreeRTOS transport's link: it runs on the link task, under iof_freertos_report_send. */
static int send_report(void *ctx, const uint8_t *report, size_t len)
{
    (void)ctx;
    return send_frame(FRAME_REPORT, report, len) ? 0 : -1;
}

static const struct iof_freertos_link link = {.send = send_report};

static void link_task(void *arg)
{
    const TickType_t period = (TickType_t)config.checkin_period_s * configTICK_RATE_HZ;
    TickType_t checked_in = 0, waited;

    (void)arg;
    for (;;) {
        if (hello_needed) {
            if (send_frame(FRAME_HELLO, (const uint8_t *)config.device_id,
                           strlen(config.device_id))) {
                hello_needed = false;
                checked_in = xTaskGetTickCount();
            }
        } else if (report_wanted) {
            report_wanted = false;
            /* A report not sent stays pending for the firmware's next call. */
            (void)iof_freertos_report_send();
        } else if ((waited = xTaskGetTickCount() - checked_in) >= period) {
            checked_in = xTaskGetTickCount();
            (void)send_frame(FRAME_CHECKIN, NULL, 0);
        } else {
            (void)take(period - waited);
        }
    }
}

int iof_serial_start(const struct iof_serial_config *given, UBaseType_t link_priority,
                     UBaseType_t agent_priority)
{
    if (started || given == NULL || given->write == NULL || given->device_id == NULL ||
        given->device_id[0] == '\0' || strlen(given->device_id) > IOF_FREERTOS_REPORT_SIZE ||
        given->checkin_period_s == 0 || pdMS_TO_TICKS(given->ack_timeout_ms) == 0)
        return IOF_ERR_CONFIG;
    if (iof_freertos_transport_start(agent_priority, &link) != 0)
        return IOF_ERR_CONFIG;
    config = *given;
    hello_needed = true;
    iof_frame_decoder_init(&decoder, rx_frame, sizeof rx_frame);
    queue = xQueueCreateStatic(IOF_SERIAL_RX_QUEUE_BYTES, sizeof(uint16_t), queue_bytes,
                               &queue_storage);
    started = true;
    (void)xTaskCreateStatic(link_task, "link", IOF_SERIAL_TASK_STACK_WORDS, NULL,
                            link_priority, task_stack, &task_storage);
    return 0;
}

void iof_serial_report_send(void)
{
    static const uint16_t wake = WAKE;

    if (!started)
        return;
    report_wanted = true;
    /* With the queue full, the bytes in it wake the task. */
    (void)xQueueSend(queue, &wake, 0);
}

void iof_serial_received_from_isr(uint8_t byte, BaseType_t *woken)
{
    uint16_t item = byte;

    if (queue != NULL)
        (void)xQueueSendFromISR(queue, &item, woken);
}

void iof_serial_received(const uint8_t *bytes, size_t len)
{
    if (queue == NULL)
        return;
    for (size_t i = 0; i < len; i++) {
        uint16_t item = bytes[i];

        (void)xQueueSend(queue, &item, portMAX_DELAY);
    }
}
