#include <stdio.h>
#define ESP_LOGW(tag, format, ...) printf("%s: " format "\n", tag, __VA_ARGS__)
