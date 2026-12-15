/* The test platform: the core's platform interface for tests, on Linux. The store and the
 * retained memory live in the process. A test can cut the power or crash the device and
 * then "restart" it, keeping what a real device would keep. */
#ifndef IOF_TEST_PLATFORM_H
#define IOF_TEST_PLATFORM_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "iof/platform.h"

struct iof_test_platform;

/* `record_max` is what the store takes per record; `retained_len` the retained
 * bytes. The test sets both. Returns NULL when out of memory or either is 0. */
struct iof_test_platform *iof_test_platform_new(size_t record_max, size_t retained_len);
void iof_test_platform_free(struct iof_test_platform *port);

/* Valid until iof_test_platform_free. */
const struct iof_platform *iof_test_platform_interface(struct iof_test_platform *port);

void iof_test_platform_set_uptime_s(struct iof_test_platform *port, uint32_t seconds);

/* verify_p256 checks each signature with OpenSSL (true), or refuses every signature
 * (false). Starts true. */
void iof_test_platform_set_signature_valid(struct iof_test_platform *port, bool valid);

/* Cut the power at the n-th store write or delete from now (n >= 1). If `completes`
 * is true the cut write lands, else it is lost: both are what an atomic write can
 * leave. After the cut every store call fails until iof_test_platform_power_on. */
void iof_test_platform_cut_power_at_write(struct iof_test_platform *port, unsigned n, bool completes);
bool iof_test_platform_power_is_cut(const struct iof_test_platform *port);

/* Start after a power cut: records stay, retained memory is zeroed, uptime restarts
 * and the crash test reports no crash. */
void iof_test_platform_power_on(struct iof_test_platform *port);

/* A crash that restarts the device (watchdog, lockup or fatal error): records and
 * retained memory stay, uptime restarts and the crash test reports a crash until
 * reset_handled is called. */
void iof_test_platform_crash(struct iof_test_platform *port);

/* Calls of lock without a matching unlock. */
unsigned iof_test_platform_lock_depth(const struct iof_test_platform *port);

#endif
