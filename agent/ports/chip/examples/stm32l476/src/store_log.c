#include "store_log.h"

#include <string.h>

#include "iof/iof.h"

/* ---- The store -------------------------------------------------------------------------
 *
 * The flash has no file system here, so the store is a log in two halves. Each record
 * written is appended to the active half; a delete appends a tombstone. A half that fills
 * is copied into the other, live records only, and the other becomes active once its
 * header is written.
 *
 * Entry: 16 bytes of header, the data padded to 8 bytes, with 0xff. The header is two
 * double words: {id, length | flags << 16}, written first, and {CRC-32 of the first
 * double word and the data, commit mark}, written last. An entry is there only when its
 * commit mark and CRC are right, so a power cut leaves the old record, or the new one.
 * The flash takes one write per double word, so the log never writes over a double word.
 * A cut that leaves an entry half written makes the next start copy the half.
 *
 * A write that fails part way leaves such an entry too, with the log's view in RAM unchanged
 * and `dirty` set: the next write copies the half before it appends, so no write that
 * returns success lies beyond damage. */

#define HEADER_SIZE 16u
#define HALF_HEAD_SIZE 8u
#define HALF_MAGIC 0x10f5e7a1u
#define COMMIT_MARK 0xc0dec0deu
#define TOMBSTONE 1u

static uint32_t half_base(unsigned half)
{
    return half * STORE_HALF_SIZE;
}

static uint32_t padded(uint32_t len)
{
    return (len + 7u) & ~7u;
}

static uint32_t crc32(uint32_t crc, const uint8_t *p, size_t n)
{
    crc = ~crc;
    while (n-- > 0) {
        crc ^= *p++;
        for (int i = 0; i < 8; i++)
            crc = (crc >> 1) ^ (0xedb88320u & (0u - (crc & 1u)));
    }
    return ~crc;
}

static uint32_t entry_crc(uint32_t id, uint32_t lenflags, const uint8_t *data, uint32_t len)
{
    uint8_t head[8];

    memcpy(head, &id, 4);
    memcpy(head + 4, &lenflags, 4);
    return crc32(crc32(0, head, sizeof head), data, len);
}

struct entry {
    uint32_t offset;
    uint32_t id;
    uint32_t len;
    bool tombstone;
    const uint8_t *data;
};

/* Programs one double word; `size` of the bytes at `bytes` are data, the rest 0xff. */
static int program(const struct store *s, uint32_t offset, const void *bytes, size_t size)
{
    uint8_t dw[8];

    memset(dw, 0xff, sizeof dw);
    memcpy(dw, bytes, size);
    return s->flash->program(s->flash->ctx, offset, dw);
}

/* Reads the next entry of `half` at `*offset`. Returns 1 for an entry, 0 at the clean end,
 * where `*offset` is the next free place, and -1 at damage, which ends the scan. */
static int next_entry(const struct store *s, unsigned half, uint32_t *offset, struct entry *e)
{
    const uint8_t *at = s->flash->base + half_base(half) + *offset;
    uint32_t id, lenflags, crc, mark, len;

    if (*offset + HEADER_SIZE > STORE_HALF_SIZE)
        return 0;
    memcpy(&id, at, 4);
    memcpy(&lenflags, at + 4, 4);
    memcpy(&crc, at + 8, 4);
    memcpy(&mark, at + 12, 4);
    if (id == 0xffffffffu && lenflags == 0xffffffffu && crc == 0xffffffffu &&
        mark == 0xffffffffu)
        return 0;
    len = lenflags & 0xffffu;
    if (len > STORE_RECORD_MAX || *offset + HEADER_SIZE + padded(len) > STORE_HALF_SIZE ||
        mark != COMMIT_MARK || crc != entry_crc(id, lenflags, at + HEADER_SIZE, len))
        return -1;
    *e = (struct entry){*offset, id, len, (lenflags >> 16) == TOMBSTONE, at + HEADER_SIZE};
    *offset += HEADER_SIZE + padded(len);
    return 1;
}

/* The last entry of `half` for `id`, or false. Stops at damage. */
static bool find(const struct store *s, unsigned half, uint32_t id, struct entry *found)
{
    uint32_t offset = HALF_HEAD_SIZE;
    struct entry e;
    bool any = false;

    while (next_entry(s, half, &offset, &e) == 1) {
        if (e.id == id) {
            *found = e;
            any = true;
        }
    }
    return any;
}

/* Appends an entry to `half` at `*end`, which moves past it once it is committed. */
static int append(const struct store *s, unsigned half, uint32_t *end, uint32_t id,
                  const void *data, uint32_t len, uint32_t flags)
{
    uint32_t address = half_base(half) + *end;
    uint32_t lenflags = len | flags << 16;
    uint32_t tail[2] = {entry_crc(id, lenflags, data, len), COMMIT_MARK};
    uint32_t first[2] = {id, lenflags};
    const uint8_t *p = data;
    uint32_t i;

    if (program(s, address, first, sizeof first) != 0)
        return -1;
    for (i = 0; i < len; i += 8) {
        if (program(s, address + HEADER_SIZE + i, p + i, len - i < 8 ? len - i : 8) != 0)
            return -1;
    }
    /* The commit goes last. */
    if (program(s, address + 8, tail, sizeof tail) != 0)
        return -1;
    *end += HEADER_SIZE + padded(len);
    return 0;
}

/* Copies the live records into the other half, which becomes the active one only once
 * its header is written: a failure before that leaves the store as it was. */
static int collect(struct store *s)
{
    unsigned from = s->active, to = 1u - s->active;
    uint32_t offset = HALF_HEAD_SIZE, end = HALF_HEAD_SIZE, seq = s->seq + 1u;
    uint32_t header[2] = {HALF_MAGIC, seq};
    struct entry e, last;

    if (s->flash->erase(s->flash->ctx, to) != 0)
        return -1;
    while (next_entry(s, from, &offset, &e) == 1) {
        if (!find(s, from, e.id, &last) || last.offset != e.offset || e.tombstone)
            continue;
        if (append(s, to, &end, e.id, e.data, e.len, 0) != 0)
            return -1;
    }
    if (program(s, half_base(to), header, sizeof header) != 0)
        return -1;
    s->active = to;
    s->seq = seq;
    s->end = end;
    s->dirty = false;
    /* A stale old half is harmless: the next start takes the newer, and erases this one. */
    return s->flash->erase(s->flash->ctx, from);
}

int store_open(struct store *s, const struct store_flash *flash)
{
    uint32_t head[2][2];
    bool valid[2];
    struct entry e;
    uint32_t offset;
    int r;

    memset(s, 0, sizeof *s);
    s->flash = flash;
    for (unsigned h = 0; h < 2; h++) {
        memcpy(head[h], flash->base + half_base(h), sizeof head[h]);
        valid[h] = head[h][0] == HALF_MAGIC;
    }
    if (!valid[0] && !valid[1]) {
        /* Nothing of ours: start fresh. */
        uint32_t header[2] = {HALF_MAGIC, 1};

        if (flash->erase(flash->ctx, 0) != 0 || flash->erase(flash->ctx, 1) != 0 ||
            program(s, half_base(0), header, 8) != 0)
            return -1;
        s->seq = 1;
        s->end = HALF_HEAD_SIZE;
        s->open = true;
        return 0;
    }
    if (valid[0] && valid[1])
        s->active = (int32_t)(head[0][1] - head[1][1]) > 0 ? 0 : 1;
    else
        s->active = valid[0] ? 0 : 1;
    s->seq = head[s->active][1];
    if (valid[0] && valid[1] && flash->erase(flash->ctx, 1u - s->active) != 0)
        return -1;
    offset = HALF_HEAD_SIZE;
    while ((r = next_entry(s, s->active, &offset, &e)) == 1) {
    }
    s->end = offset;
    s->open = true;
    /* Damage, such as an entry cut short by power loss, ends the scan: copy the half. */
    return r < 0 ? collect(s) : 0;
}

int store_read(struct store *s, uint32_t id, void *buf, size_t cap, size_t *len)
{
    struct entry e;

    if (!s->open)
        return -1;
    if (!find(s, s->active, id, &e) || e.tombstone)
        return IOF_ERR_NOT_FOUND;
    if (e.len > cap)
        return -2;
    memcpy(buf, e.data, e.len);
    *len = e.len;
    return 0;
}

static int write_entry(struct store *s, uint32_t id, const void *data, size_t len,
                       uint32_t flags)
{
    uint32_t need = HEADER_SIZE + padded((uint32_t)len);
    int rc = 0;

    if (!s->open || len > STORE_RECORD_MAX)
        return -1;
    if (s->dirty || s->end + need > STORE_HALF_SIZE)
        rc = collect(s);
    if (rc == 0 && s->end + need > STORE_HALF_SIZE)
        rc = -1;
    if (rc == 0) {
        rc = append(s, s->active, &s->end, id, data, (uint32_t)len, flags);
        /* The entry may be part written, and `end` has not moved past it. */
        if (rc != 0)
            s->dirty = true;
    }
    return rc;
}

int store_write(struct store *s, uint32_t id, const void *data, size_t len)
{
    return write_entry(s, id, data, len, 0);
}

int store_delete(struct store *s, uint32_t id)
{
    struct entry e;

    if (!s->open)
        return -1;
    if (!find(s, s->active, id, &e) || e.tombstone)
        return 0;
    return write_entry(s, id, NULL, 0, TOMBSTONE);
}
