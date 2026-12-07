#include "iof/threadx.h"
#ifndef IOF_THREADX_THREAD_STACK_BYTES
#error "Define IOF_THREADX_THREAD_STACK_BYTES, the transport thread's stack in bytes (see iof/threadx.h)"
#endif
#ifndef IOF_THREADX_TICK_S
#error "Define IOF_THREADX_TICK_S, the seconds between iof_core_tick calls (see iof/threadx.h)"
#endif
#ifndef IOF_THREADX_REPORT_SIZE
#error "Define IOF_THREADX_REPORT_SIZE, the largest report in bytes (see iof/threadx.h)"
#endif
#ifndef IOF_RECEIVE_BUFFER_SIZE
#error "Define IOF_RECEIVE_BUFFER_SIZE, the largest flag set in bytes (see iof/threadx.h)"
#endif

#include <stdbool.h>
#include <string.h>

#include "tx_api.h"

#define WORDS(bytes) (((bytes) + sizeof(ULONG) - 1) / sizeof(ULONG))

static const struct iof_threadx_link *the_link;
static bool started;

static TX_THREAD thread;
static ULONG thread_stack[WORDS(IOF_THREADX_THREAD_STACK_BYTES)];
/* One set at a time: `free_slot` is the right to fill `received`, and `arrived` says
 * it is filled. */
static TX_SEMAPHORE free_slot, arrived;
static uint8_t received[IOF_RECEIVE_BUFFER_SIZE];
static size_t received_len;
/* A semaphore, as a ThreadX mutex would let the thread that is sending in again. */
static TX_SEMAPHORE report_guard;
static uint8_t report[IOF_THREADX_REPORT_SIZE];

/* Checks each set that arrives, so the firmware's callbacks run here, and counts time. */
static void agent_thread(ULONG arg)
{
    (void)arg;
    for (;;) {
        if (tx_semaphore_get(&arrived, (ULONG)IOF_THREADX_TICK_S * TX_TIMER_TICKS_PER_SECOND) ==
            TX_SUCCESS) {
            (void)iof_core_receive(received, received_len);
            (void)tx_semaphore_put(&free_slot);
        }
        iof_core_tick();
    }
}

int iof_threadx_transport_start(UINT priority, const struct iof_threadx_link *l)
{
    static CHAR thread_name[] = "iof", free_name[] = "iof-free", arrived_name[] = "iof-set",
                guard_name[] = "iof-report";

    if (l == NULL || l->send == NULL || started)
        return IOF_ERR_CONFIG;
    the_link = l;
    (void)tx_semaphore_create(&free_slot, free_name, 1);
    (void)tx_semaphore_create(&arrived, arrived_name, 0);
    (void)tx_semaphore_create(&report_guard, guard_name, 1);
    /* Set first: a thread that outranks the caller runs inside tx_thread_create. */
    started = true;
    if (tx_thread_create(&thread, thread_name, agent_thread, 0, thread_stack, sizeof thread_stack,
                         priority, priority, TX_NO_TIME_SLICE, TX_AUTO_START) != TX_SUCCESS) {
        started = false;
        (void)tx_semaphore_delete(&free_slot);
        (void)tx_semaphore_delete(&arrived);
        (void)tx_semaphore_delete(&report_guard);
        return IOF_ERR_CONFIG;
    }
    return 0;
}

int iof_threadx_deliver(const uint8_t *message, size_t len)
{
    if (!started || message == NULL || len == 0)
        return IOF_ERR_CONFIG;
    if (len > IOF_RECEIVE_BUFFER_SIZE)
        return IOF_ERR_TOO_SMALL;
    if (tx_semaphore_get(&free_slot, TX_NO_WAIT) != TX_SUCCESS)
        return IOF_ERR_BUSY;
    memcpy(received, message, len);
    received_len = len;
    (void)tx_semaphore_put(&arrived);
    return 0;
}

int iof_threadx_report_send(void)
{
    size_t len;
    uint32_t sequence;
    int rc;

    if (!started)
        return IOF_ERR_CONFIG;
    if (tx_semaphore_get(&report_guard, TX_NO_WAIT) != TX_SUCCESS)
        return IOF_ERR_BUSY;
    rc = iof_core_report_take(report, sizeof report, &len, &sequence);
    if (rc == 0) {
        if (the_link->send(the_link->ctx, report, len) == 0)
            iof_core_report_delivered(sequence);
        else
            rc = IOF_ERR_SEND;
    }
    (void)tx_semaphore_put(&report_guard);
    return rc;
}
