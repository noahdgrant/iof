#ifndef IOF_TEST_ESP_LOG_H
#define IOF_TEST_ESP_LOG_H
#include <stdio.h>
#define ESP_LOGW(tag, ...) (printf("W %s: ", tag), printf(__VA_ARGS__), printf("\n"))
#endif
