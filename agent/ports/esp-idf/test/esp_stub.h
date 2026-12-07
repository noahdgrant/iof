/* What the host test sets and reads in the stand-ins for ESP-IDF. */
#ifndef ESP_STUB_H
#define ESP_STUB_H
#include <stddef.h>
#include <stdint.h>

#include "esp_system.h"

void stub_reset(void);
void stub_set_reset_reason(esp_reset_reason_t reason);
void stub_set_time_us(int64_t us);
void stub_set_in_isr(int in_isr);
/* The next call of the named kind fails: "open", "get", "set", "erase" or "commit". */
void stub_fail_next(const char *call);
size_t stub_blob_count(void);
int stub_lock_depth(void);
#endif
