/* Prints the sizes of two reports from the agent core, with its own encoder: the full
 * report a device sends on its first start, with every declared flag, and the report
 * after it takes the flag set in <set-file>, which lists each flag changed. The device
 * runs firmware 1.2.3 on hardware rev-b and holds key 1. The signature check accepts
 * every set: the set's signature is 64 zero bytes, and its size is all that matters.
 *
 * Usage: report <device-id> <set-file>    prints "<full report> <report after the set>" */
#include <stdio.h>
#include <stdlib.h>

#include "iof/core.h"
#include "iof/iof.h"
#include "iof/linux_port.h"

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
	(void)flag;
	(void)reason;
}

void iof_app_restart_pending(enum iof_flag flag, enum iof_reason reason)
{
	(void)flag;
	(void)reason;
}

void iof_app_report_ready(void)
{
}

static int accept_signature(void *ctx, const uint8_t *key, const struct iof_part *parts,
			    size_t count, const uint8_t *signature)
{
	(void)ctx, (void)key, (void)parts, (void)count, (void)signature;
	return 0;
}

static uint8_t set[65536];
static uint8_t report[65536];

static size_t take(void)
{
	size_t len = 0;
	uint32_t sequence;
	if (iof_core_report_take(report, sizeof report, &len, &sequence) != 0) {
		fprintf(stderr, "report: no report to take\n");
		exit(1);
	}
	iof_core_report_delivered(sequence);
	return len;
}

int main(int argc, char **argv)
{
	if (argc != 3) {
		fprintf(stderr, "usage: report <device-id> <set-file>\n");
		return 2;
	}
	FILE *f = fopen(argv[2], "rb");
	if (f == NULL) {
		fprintf(stderr, "report: cannot open %s\n", argv[2]);
		return 1;
	}
	size_t set_len = fread(set, 1, sizeof set, f);
	fclose(f);

	static const uint8_t point[65] = {0x04};
	static const struct iof_key key = {1, point};
	struct iof_linux *port = iof_linux_new(512, IOF_RETAINED_BYTES(IOF_FLAG_COUNT));
	struct iof_platform platform = *iof_linux_platform(port);
	platform.verify_p256 = accept_signature;
	struct iof_config config = {&platform, argv[1], "1.2.3", "rev-b", &key, 1};
	if (iof_init(&config) != 0) {
		fprintf(stderr, "report: the agent did not start\n");
		return 1;
	}
	size_t full = take();
	int rc = iof_core_receive(set, set_len);
	if (rc != 0) {
		fprintf(stderr, "report: the set was not taken (%d)\n", rc);
		return 1;
	}
	printf("%zu %zu\n", full, take());
	return 0;
}
