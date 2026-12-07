/* A stand-in for ESP-IDF's FreeRTOS, for the host test of the layer: a recursive mutex
 * that counts its depth, so the test sees that each lock is unlocked. */
#include "freertos/FreeRTOS.h"
SemaphoreHandle_t xSemaphoreCreateRecursiveMutexStatic(StaticSemaphore_t *storage);
int xSemaphoreTakeRecursive(SemaphoreHandle_t h, uint32_t ticks);
int xSemaphoreGiveRecursive(SemaphoreHandle_t h);
