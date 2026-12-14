/* A stand-in for ESP-IDF's FreeRTOS, for the host test of the BLE transport
 * (nimble_stub.c implements it). */
#ifndef STUB_BLE_FREERTOS_H
#define STUB_BLE_FREERTOS_H
#include <stddef.h>
#include <stdint.h>
typedef uint32_t TickType_t;
typedef unsigned UBaseType_t;
typedef int BaseType_t;
typedef uint8_t StackType_t;
typedef struct { int unused; } StaticTask_t;
typedef struct { int depth; int recursive; } StaticSemaphore_t;
typedef StaticSemaphore_t *SemaphoreHandle_t;
#define portMAX_DELAY 0xffffffffu
#define pdTRUE 1
#define configTICK_RATE_HZ 100
#endif
