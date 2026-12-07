/* What the board crash test applications share, whatever the operating system: the flag
 * set they take, and the reading of each flag's state from the agent's report. Included
 * by one source file. */
#ifndef CRASH_COMMON_H
#define CRASH_COMMON_H

#include <stdbool.h>
#include <string.h>

#include <zcbor_decode.h>

#include "iof/core.h"
#include "iof/iof.h"

#ifndef ARRAY_SIZE
#define ARRAY_SIZE(a) (sizeof(a) / sizeof((a)[0]))
#endif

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

#endif
