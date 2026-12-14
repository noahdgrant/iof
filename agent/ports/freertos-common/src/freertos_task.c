#include "iof/freertos_task.h"

#include "FreeRTOS.h"
#include "message_buffer.h"
#include "semphr.h"
#include "task.h"

#ifndef IOF_FREERTOS_TASK_STACK_WORDS
#error "Define IOF_FREERTOS_TASK_STACK_WORDS, the task's stack in words (see iof/freertos_task.h)"
#endif
#ifndef IOF_FREERTOS_TICK_S
#error "Define IOF_FREERTOS_TICK_S, the seconds between iof_core_tick calls (see iof/freertos_task.h)"
#endif
#ifndef IOF_FREERTOS_REPORT_SIZE
#error "Define IOF_FREERTOS_REPORT_SIZE, the largest report in bytes (see iof/freertos_task.h)"
#endif
#ifndef IOF_RECEIVE_BUFFER_SIZE
#error "Define IOF_RECEIVE_BUFFER_SIZE, the largest flag set in bytes (see iof/freertos_task.h)"
#endif

/* A message buffer holds each message and its length, and one byte more than it is told. */
#define MESSAGE_STORAGE (IOF_RECEIVE_BUFFER_SIZE + sizeof(size_t) + 1)

static const struct iof_freertos_link *the_link;
static bool started;

static StaticTask_t task_storage;
static StackType_t task_stack[IOF_FREERTOS_TASK_STACK_WORDS] __attribute__((aligned(16)));
static StaticMessageBuffer_t message_storage;
static uint8_t message_bytes[MESSAGE_STORAGE];
static MessageBufferHandle_t messages;
static uint8_t received[IOF_RECEIVE_BUFFER_SIZE];
static StaticSemaphore_t deliver_storage, report_storage;
static SemaphoreHandle_t deliver_guard, report_guard;
static uint8_t report[IOF_FREERTOS_REPORT_SIZE];

/* Checks each set that arrives, so the firmware's callbacks run here, and counts time. */
static void agent_task(void *arg)
{
    (void)arg;
    for (;;) {
        size_t n = xMessageBufferReceive(messages, received, sizeof received,
                                         (TickType_t)IOF_FREERTOS_TICK_S * configTICK_RATE_HZ);
        if (n > 0)
            (void)iof_core_receive(received, n);
        iof_core_tick();
    }
}

int iof_freertos_task_start(UBaseType_t priority, const struct iof_freertos_link *l)
{
    if (l == NULL || l->send == NULL || started)
        return IOF_ERR_CONFIG;
    the_link = l;
    messages = xMessageBufferCreateStatic(sizeof message_bytes, message_bytes, &message_storage);
    deliver_guard = xSemaphoreCreateMutexStatic(&deliver_storage);
    report_guard = xSemaphoreCreateMutexStatic(&report_storage);
    started = true;
    (void)xTaskCreateStatic(agent_task, "iof", IOF_FREERTOS_TASK_STACK_WORDS, NULL, priority,
                            task_stack, &task_storage);
    return 0;
}

int iof_freertos_deliver(const uint8_t *message, size_t len)
{
    if (!started || message == NULL || len == 0)
        return IOF_ERR_CONFIG;
    if (len > IOF_RECEIVE_BUFFER_SIZE)
        return IOF_ERR_TOO_SMALL;
    /* A message buffer takes one writer at a time. */
    if (xSemaphoreTake(deliver_guard, 0) != pdTRUE)
        return IOF_ERR_BUSY;
    size_t sent = xMessageBufferSend(messages, message, len, 0);
    (void)xSemaphoreGive(deliver_guard);
    return sent == len ? 0 : IOF_ERR_BUSY;
}

int iof_freertos_report_send(void)
{
    size_t len;
    uint32_t sequence;
    int rc;

    if (!started)
        return IOF_ERR_CONFIG;
    if (xSemaphoreTake(report_guard, 0) != pdTRUE)
        return IOF_ERR_BUSY;
    rc = iof_core_report_take(report, sizeof report, &len, &sequence);
    if (rc == 0) {
        if (the_link->send(the_link->ctx, report, len) == 0)
            iof_core_report_delivered(sequence);
        else
            rc = IOF_ERR_SEND;
    }
    (void)xSemaphoreGive(report_guard);
    return rc;
}
