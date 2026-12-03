/* The Linux port of the platform interface, for tests. The store and the retained
 * memory live in the process. A test can cut the power or crash the device and
 * then "restart" it, keeping what a real device would keep. */
#ifndef IOF_LINUX_PORT_H
#define IOF_LINUX_PORT_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "iof/platform.h"

struct iof_linux;

/* `record_max` is what the store takes per record; `retained_len` the retained
 * bytes. The test sets both. Returns NULL when out of memory or either is 0. */
struct iof_linux *iof_linux_new(size_t record_max, size_t retained_len);
void iof_linux_free(struct iof_linux *port);

/* Valid until iof_linux_free. */
const struct iof_platform *iof_linux_platform(struct iof_linux *port);

void iof_linux_set_uptime_s(struct iof_linux *port, uint32_t seconds);

/* verify_p256 checks each signature with OpenSSL (true), or refuses every signature
 * (false). Starts true. */
void iof_linux_set_signature_valid(struct iof_linux *port, bool valid);

/* Cut the power at the n-th store write or delete from now (n >= 1). If `completes`
 * is true the cut write lands, else it is lost: both are what an atomic write can
 * leave. After the cut every store call fails until iof_linux_power_on. */
void iof_linux_cut_power_at_write(struct iof_linux *port, unsigned n, bool completes);
bool iof_linux_power_is_cut(const struct iof_linux *port);

/* Start after a power cut: records stay, retained memory is zeroed, uptime restarts
 * and the crash test reports no crash. */
void iof_linux_power_on(struct iof_linux *port);

/* A crash that restarts the device (watchdog, lockup or fatal error): records and
 * retained memory stay, uptime restarts and the crash test reports a crash until
 * reset_handled is called. */
void iof_linux_crash(struct iof_linux *port);

/* Calls of lock without a matching unlock. */
unsigned iof_linux_lock_depth(const struct iof_linux *port);

#endif
