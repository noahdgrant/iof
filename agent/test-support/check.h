#ifndef IOF_TEST_CHECK_H
#define IOF_TEST_CHECK_H

#include <stdio.h>

static int failures;
#define CHECK(cond)                                                             \
    do {                                                                        \
        if (!(cond)) {                                                          \
            printf("%s:%d: check failed: %s\n", __FILE__, __LINE__, #cond);     \
            failures++;                                                         \
        }                                                                       \
    } while (0)

#endif
