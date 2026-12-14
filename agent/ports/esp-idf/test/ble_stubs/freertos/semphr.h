#include "freertos/FreeRTOS.h"
SemaphoreHandle_t xSemaphoreCreateMutexStatic(StaticSemaphore_t *storage);
int xSemaphoreTake(SemaphoreHandle_t h, TickType_t ticks);
int xSemaphoreGive(SemaphoreHandle_t h);
SemaphoreHandle_t xSemaphoreCreateRecursiveMutexStatic(StaticSemaphore_t *storage);
int xSemaphoreTakeRecursive(SemaphoreHandle_t h, TickType_t ticks);
int xSemaphoreGiveRecursive(SemaphoreHandle_t h);
