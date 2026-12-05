/* The agent's crash and power-cut tests on the board of the hardware tests (IOF-25,
 * IOF-26, IOF-27, IOF-50; agent design 1.4, Crash detection and read marks), the
 * STM32L476 Discovery kit. scripts/test-board-crashes.sh drives it through its console.
 *
 * Each start prints "crash: start reset=<causes> flag-a=<state> flag-b=<state>", the
 * chip's reset cause and each flag's state as the agent's report gives it (off, trial,
 * confirmed or reverted), so printing them reads no flag. It then takes a flag set that
 * puts flag-a and flag-b on trial, which changes nothing once it holds that set, reads
 * flag-a, starts the independent watchdog and feeds it, and prints "crash: ready". Then
 * each line read from its console, through its receive interrupt, is a command:
 *
 * - start: prints the start line again, for a console opened after the start;
 * - confirm: confirms flag-a;
 * - watchdog: stops feeding the watchdog;
 * - lockup: locks up the core, which this chip does not reset: the watchdog does;
 * - fatal: raises a fatal error, whose handler calls iof_record_fatal and restarts;
 * - power: waits, feeding the watchdog, for its power to be cut.
 *
 * The flag set is not signed: the test checks crashes, not signatures. */
#include <string.h>

#include <zephyr/drivers/hwinfo.h>
#include <zephyr/drivers/uart.h>
#include <zephyr/drivers/watchdog.h>
#include <zephyr/fatal.h>
#include <zephyr/kernel.h>
#include <zephyr/sys/printk.h>
#include <zephyr/sys/reboot.h>
#include <zcbor_decode.h>

#include "iof/core.h"
#include "iof/iof.h"
#include "iof/zephyr.h"

/* The watchdog's period, and how long the loop waits for a character between feeds. */
#define WATCHDOG_MS 1000
#define POLL_MS 10

/* The characters the console's receive interrupt takes. The USART holds one received
 * byte, so polling it loses the rest of a line written at once; the interrupt takes each
 * byte as it arrives. A character that finds the queue full is dropped. */
K_MSGQ_DEFINE(console_chars, 1, 64, 1);

static void console_isr(const struct device *dev, void *user_data)
{
	uint8_t c;

	ARG_UNUSED(user_data);
	while (uart_irq_update(dev) > 0 && uart_irq_rx_ready(dev) > 0) {
		while (uart_fifo_read(dev, &c, 1) == 1) {
			(void)k_msgq_put(&console_chars, &c, K_NO_WAIT);
		}
	}
}

void k_sys_fatal_error_handler(unsigned int reason, const struct arch_esf *esf)
{
	ARG_UNUSED(reason);
	ARG_UNUSED(esf);
	printk("crash: in the fatal error handler\n");
	iof_record_fatal();
	printk("crash: restarting\n");
	sys_reboot(SYS_REBOOT_COLD);
}

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
	ARG_UNUSED(flag);
	ARG_UNUSED(reason);
}

void iof_app_report_ready(void)
{
}

static int accept_signature(void *ctx, const uint8_t *key, const struct iof_part *parts,
			    size_t count, const uint8_t *signature)
{
	ARG_UNUSED(ctx);
	ARG_UNUSED(key);
	ARG_UNUSED(parts);
	ARG_UNUSED(count);
	ARG_UNUSED(signature);
	return 0;
}

/* COSE_Sign1 (ESP256, key ID 1) holding the flag set {0: [1, 0], 1: "d", 2: 1,
 * 3: [{0: "flag-a"}, {0: "flag-b"}], 4: []}, with a signature of zeros. */
static const uint8_t flag_set[] = {
	0xd2, 0x84, 0x46, 0xa2, 0x01, 0x28, 0x04, 0x41, 0x01, 0xa0, 0x58, 0x20,
	0xa5, 0x00, 0x82, 0x01, 0x00, 0x01, 0x61, 0x64, 0x02, 0x01, 0x03, 0x82,
	0xa1, 0x00, 0x66, 'f', 'l', 'a', 'g', '-', 'a',
	0xa1, 0x00, 0x66, 'f', 'l', 'a', 'g', '-', 'b',
	0x04, 0x80,
	0x58, 0x40,
	0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
	0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
	0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
	0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
};

static struct iof_platform platform;
static const uint8_t point[65] = {0x04};
static const struct iof_key key = {.id = 1, .point = point};
static const struct iof_config config = {
	.platform = &platform,
	.device_id = "d",
	.firmware_version = "1.0.0",
	.hardware_revision = "r1",
	.keys = &key,
	.key_count = 1,
};

/* The state names of protocol/iof.cddl, by value. */
static const char *const state_names[] = {"off", "trial", "confirmed", "reverted"};

/* Sets each flag's state from one state map of a report: {0: name, 1: state, ...}. */
static bool decode_state(zcbor_state_t *s, const char *states[IOF_FLAG_COUNT])
{
	struct zcbor_string name = {0};
	uint32_t key, state = UINT32_MAX;

	if (!zcbor_map_start_decode(s)) {
		return false;
	}
	while (!zcbor_array_at_end(s)) {
		if (!zcbor_uint32_decode(s, &key)) {
			return false;
		}
		bool ok = key == 0   ? zcbor_tstr_decode(s, &name)
			  : key == 1 ? zcbor_uint32_decode(s, &state)
				     : zcbor_any_skip(s, NULL);
		if (!ok) {
			return false;
		}
	}
	for (size_t i = 0; i < IOF_FLAG_COUNT; i++) {
		if (name.len == strlen(iof_flag_table[i].name) &&
		    memcmp(name.value, iof_flag_table[i].name, name.len) == 0) {
			states[i] = state < ARRAY_SIZE(state_names) ? state_names[state] : "unknown";
		}
	}
	return zcbor_map_end_decode(s);
}

/* Each flag's state in the pending report, which is full until one is delivered, and
 * none is here; "none" for a flag the report does not give. */
static void report_states(const char *states[IOF_FLAG_COUNT])
{
	static uint8_t report[256];
	size_t len;
	uint32_t sequence, key;

	for (size_t i = 0; i < IOF_FLAG_COUNT; i++) {
		states[i] = "none";
	}
	if (iof_core_report_take(report, sizeof(report), &len, &sequence) != 0) {
		return;
	}
	ZCBOR_STATE_D(s, 3, report, len, 1, 0);
	if (!zcbor_map_start_decode(s)) {
		return;
	}
	while (!zcbor_array_at_end(s) && zcbor_uint32_decode(s, &key)) {
		if (key != 5) {
			if (!zcbor_any_skip(s, NULL)) {
				return;
			}
			continue;
		}
		if (!zcbor_list_start_decode(s)) {
			return;
		}
		while (!zcbor_array_at_end(s)) {
			if (!decode_state(s, states)) {
				return;
			}
		}
		(void)zcbor_list_end_decode(s);
	}
}

/* The start line: the reset cause, read before the agent handles it, and each flag's
 * state once it has started. */
static char start_line[160];

static void make_start_line(uint32_t cause)
{
	static const struct {
		uint32_t bit;
		const char *name;
	} causes[] = {
		{RESET_POR, "power-on"},  {RESET_BROWNOUT, "brownout"},
		{RESET_PIN, "pin"},       {RESET_SOFTWARE, "software"},
		{RESET_WATCHDOG, "watchdog"}, {RESET_CPU_LOCKUP, "lockup"},
	};
	const char *states[IOF_FLAG_COUNT];
	size_t n = snprintk(start_line, sizeof(start_line), "crash: start reset=");
	const char *sep = "";

	for (size_t i = 0; i < ARRAY_SIZE(causes); i++) {
		if (cause & causes[i].bit) {
			n += snprintk(start_line + n, sizeof(start_line) - n, "%s%s", sep,
				      causes[i].name);
			sep = ",";
		}
	}
	if (*sep == '\0') {
		n += snprintk(start_line + n, sizeof(start_line) - n, "none");
	}
	report_states(states);
	for (size_t i = 0; i < IOF_FLAG_COUNT; i++) {
		n += snprintk(start_line + n, sizeof(start_line) - n, " %s=%s",
			      iof_flag_table[i].name, states[i]);
	}
}

static const struct device *const wdt = DEVICE_DT_GET(DT_ALIAS(watchdog0));
static int wdt_channel;

static int start_watchdog(void)
{
	const struct wdt_timeout_cfg timeout = {
		.window.max = WATCHDOG_MS,
		.flags = WDT_FLAG_RESET_SOC,
	};

	if (!device_is_ready(wdt)) {
		return -ENODEV;
	}
	wdt_channel = wdt_install_timeout(wdt, &timeout);
	if (wdt_channel < 0) {
		return wdt_channel;
	}
	return wdt_setup(wdt, 0);
}

/* Masks faults, then raises one: the HardFault can't be taken, so the core locks up. */
static void lock_up(void)
{
	__asm__ volatile("cpsid f\n\tudf #0" ::: "memory");
}

/* Runs a command; returns false when the boot ends without the watchdog fed. */
static bool run(const char *command)
{
	if (strcmp(command, "start") == 0) {
		printk("%s\n", start_line);
	} else if (strcmp(command, "confirm") == 0) {
		iof_flag_confirm(IOF_FLAG_FLAG_A);
		printk("crash: confirmed flag-a\n");
	} else if (strcmp(command, "watchdog") == 0) {
		printk("crash: no longer feeding the watchdog\n");
		return false;
	} else if (strcmp(command, "lockup") == 0) {
		printk("crash: locking up\n");
		lock_up();
	} else if (strcmp(command, "fatal") == 0) {
		printk("crash: raising a fatal error\n");
		k_oops();
	} else if (strcmp(command, "power") == 0) {
		printk("crash: waiting for the power cut\n");
	} else if (command[0] != '\0') {
		printk("crash: unknown command %s\n", command);
	}
	return true;
}

int main(void)
{
	const struct device *const console = DEVICE_DT_GET(DT_CHOSEN(zephyr_console));
	uint32_t cause = 0;
	char line[16];
	size_t len = 0;
	uint8_t c;

	(void)hwinfo_get_reset_cause(&cause);
	if (iof_zephyr_platform(&platform) != 0) {
		printk("crash: the platform layer failed to start\n");
		return 0;
	}
	platform.verify_p256 = accept_signature;
	if (iof_init(&config) != 0) {
		printk("crash: the agent failed to start\n");
		return 0;
	}
	/* The agent has handled the reset cause: the next start prints only its own. */
	(void)hwinfo_clear_reset_cause();
	make_start_line(cause);
	printk("%s\n", start_line);

	if (iof_core_receive(flag_set, sizeof(flag_set)) != 0) {
		printk("crash: the agent did not take the flag set\n");
		return 0;
	}
	printk("crash: flag-a=%s\n", iof_flag_is_on(IOF_FLAG_FLAG_A) ? "on" : "off");
	if (start_watchdog() != 0) {
		printk("crash: the watchdog did not start\n");
		return 0;
	}
	if (uart_irq_callback_user_data_set(console, console_isr, NULL) != 0) {
		printk("crash: the console has no receive interrupt\n");
		return 0;
	}
	uart_irq_rx_enable(console);
	printk("crash: ready\n");

	for (;;) {
		(void)wdt_feed(wdt, wdt_channel);
		if (k_msgq_get(&console_chars, &c, K_MSEC(POLL_MS)) != 0) {
			continue;
		}
		if (c != '\r' && c != '\n') {
			if (len < sizeof(line) - 1) {
				line[len++] = (char)c;
			}
			continue;
		}
		line[len] = '\0';
		len = 0;
		if (!run(line)) {
			k_sleep(K_FOREVER);
		}
	}
	return 0;
}
