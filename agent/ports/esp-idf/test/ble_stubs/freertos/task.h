#include "freertos/FreeRTOS.h"
typedef void (*TaskFunction_t)(void *);
typedef StaticTask_t *TaskHandle_t;
TaskHandle_t xTaskCreateStatic(TaskFunction_t fn, const char *name, uint32_t stack_depth,
                               void *arg, UBaseType_t priority, StackType_t *stack,
                               StaticTask_t *storage);
int xTaskNotifyGive(TaskHandle_t task);
uint32_t ulTaskNotifyTake(int clear, TickType_t ticks);
