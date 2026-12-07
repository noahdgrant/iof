/* A stand-in for ESP-IDF's header, for the host test of the layer: the function is not
 * run at startup, and the test stands for the start itself. */
#include "nvs.h"

#define BIT(n) (1u << (n))
#define ESP_SYSTEM_INIT_FN(f, stage, cores, priority) \
    __attribute__((unused)) static esp_err_t f(void)
