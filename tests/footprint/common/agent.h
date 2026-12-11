/* What a firmware and a transport call of the agent, so that the link keeps all of it:
 * the same calls as tests/footprint/src/main.c on Zephyr. Each application that includes
 * this builds `platform` for its system first. */
#ifndef IOF_FOOTPRINT_AGENT_H
#define IOF_FOOTPRINT_AGENT_H

#include <stdint.h>

#include "iof/core.h"
#include "iof/iof.h"

static const uint8_t key_point[65] = {0x04};
static const struct iof_key key = {.id = 1, .point = key_point};
static struct iof_platform platform;
static const struct iof_config config = {
    .platform = &platform,
    .device_id = "dev-1",
    .firmware_version = "1.0.0",
    .hardware_revision = "r1",
    .keys = &key,
    .key_count = 1,
};

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)reason;
    if (iof_flag_is_on(flag))
        iof_flag_confirm(flag);
    else
        iof_flag_fail(flag);
}

void iof_app_report_ready(void)
{
}

/* A transport's buffers: a flag set as it arrives, and a report as it leaves. */
static uint8_t message[64];
static uint8_t report[256];

static void use_agent(void)
{
    size_t len;
    uint32_t sequence;

    (void)iof_init(&config);
    (void)iof_core_receive(message, sizeof message);
    iof_core_contact();
    iof_core_tick();
    if (iof_core_report_take(report, sizeof report, &len, &sequence) == 0)
        iof_core_report_delivered(sequence);
}

#endif
