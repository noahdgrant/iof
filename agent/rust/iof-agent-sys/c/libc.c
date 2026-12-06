/* The one C library function the core uses that Rust's compiler builtins do not give a
 * bare-metal target. Weak, so a firmware that links a C library uses that one. */
#include <stddef.h>

size_t strnlen(const char *s, size_t max);

__attribute__((weak)) size_t strnlen(const char *s, size_t max)
{
    size_t n = 0;
    while (n < max && s[n] != '\0')
        n++;
    return n;
}
