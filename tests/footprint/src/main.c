/* The application scripts/footprint.sh measures (IOF-288, IOF-289): built without the agent, it
 * prints a line; built with it, it also starts the agent and calls everything a
 * firmware and a transport call, so the link keeps all of the agent. The difference
 * between the two builds is the agent's flash and RAM. */
#include <stdint.h>

#include <zephyr/kernel.h>
#include <zephyr/sys/printk.h>

#ifdef CONFIG_IOF
#include "iof/core.h"
#include "iof/iof.h"
#include "iof/zephyr.h"
#ifdef IOF_TIME
#include "vector.h"
#endif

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
	ARG_UNUSED(reason);
	if (iof_flag_is_on(flag)) {
		iof_flag_confirm(flag);
	} else {
		iof_flag_fail(flag);
	}
}

void iof_app_report_ready(void)
{
}

/* A transport's buffers: a flag set as it arrives, and a report as it leaves. */
static uint8_t message[64];
static uint8_t report[256];

static void run_agent(void)
{
	size_t len;
	uint32_t sequence;

	(void)iof_zephyr_platform(&platform);
	(void)iof_init(&config);
	(void)iof_core_receive(message, sizeof message);
	iof_core_contact();
	iof_core_tick();
	if (iof_core_report_take(report, sizeof report, &len, &sequence) == 0) {
		iof_core_report_delivered(sequence);
	}
	printk("example-flag %s\n", iof_flag_is_on(IOF_FLAG_EXAMPLE) ? "on" : "off");
#ifdef IOF_TIME
	/* scripts/footprint.sh times one signature check with this build (IOF-289). */
	uint32_t from = k_cycle_get_32();
	int rc = footprint_verify(platform.verify_p256, platform.ctx);
	uint32_t taken = k_cycle_get_32() - from;

	if (rc != 0) {
		printk("footprint verify failed\n");
	} else {
		printk("footprint verify_us=%u\n", k_cyc_to_us_floor32(taken));
	}
#endif
}
#endif

int main(void)
{
	printk("footprint application\n");
#ifdef CONFIG_IOF
	run_agent();
#endif
	return 0;
}
