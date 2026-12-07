/* A stand-in for ESP-IDF's FreeRTOS, for the host test of the layer. */
#ifndef STUB_FREERTOS_H
#define STUB_FREERTOS_H
#include <stdint.h>
#define portMAX_DELAY 0xffffffffu
#define pdTRUE 1
typedef struct { int depth; } StaticSemaphore_t;
typedef StaticSemaphore_t *SemaphoreHandle_t;
int xPortInIsrContext(void);
#endif
