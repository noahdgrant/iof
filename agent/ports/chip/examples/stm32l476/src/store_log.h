/* The record store of the STM32L476 example: a log in two halves of flash, over a few
 * functions that program and erase it. The chip file wires them to ST's HAL; the host
 * test wires them to RAM, so the log's recovery runs without a board (IOF-16, IOF-17). */
#ifndef STORE_LOG_H
#define STORE_LOG_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define STORE_HALF_SIZE 8192u
#define STORE_RECORD_MAX 512u

/* What the log needs of the flash. Offsets count from the start of the store: half 0 is
 * at 0, half 1 at STORE_HALF_SIZE. */
struct store_flash {
    const uint8_t *base;                                 /* the store, readable in place */
    int (*program)(void *ctx, uint32_t offset, const uint8_t dword[8]); /* one double word, 8-aligned, 0 or -1 */
    int (*erase)(void *ctx, unsigned half);              /* a whole half, 0 or -1 */
    void *ctx;
};

struct store {
    const struct store_flash *flash;
    unsigned active;
    uint32_t seq;
    uint32_t end;   /* where the next entry goes, as an offset in the active half */
    bool dirty;     /* an entry failed to write: the next write copies the half first */
    bool open;
};

/* Opens the store, erasing and starting it fresh when it holds nothing of ours, and
 * copying the half when damage ends its scan. Returns 0, or -1 when the flash fails. */
int store_open(struct store *s, const struct store_flash *flash);

/* The same contracts as the chip struct's store members. */
int store_read(struct store *s, uint32_t id, void *buf, size_t cap, size_t *len);
int store_write(struct store *s, uint32_t id, const void *data, size_t len);
int store_delete(struct store *s, uint32_t id);

#endif
