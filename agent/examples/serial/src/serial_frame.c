#include "iof/serial_frame.h"

static uint16_t crc_step(uint16_t crc, uint8_t byte)
{
    crc ^= (uint16_t)((uint16_t)byte << 8);
    for (int i = 0; i < 8; i++) {
        crc = (crc & 0x8000) ? (uint16_t)((crc << 1) ^ 0x1021) : (uint16_t)(crc << 1);
    }
    return crc;
}

static size_t put(uint8_t byte, uint8_t *out, size_t cap, size_t n)
{
    if (byte == IOF_FRAME_DELIMITER || byte == IOF_FRAME_ESCAPE) {
        if (n + 2 > cap) {
            return 0;
        }
        out[n++] = IOF_FRAME_ESCAPE;
        out[n++] = (uint8_t)(byte ^ 0x20);
        return n;
    }
    if (n + 1 > cap) {
        return 0;
    }
    out[n++] = byte;
    return n;
}

size_t iof_frame_encode(uint8_t type, uint8_t number, const uint8_t *payload, size_t len,
                        uint8_t *out, size_t cap)
{
    if (len > 0xffff || cap < 1) {
        return 0;
    }
    uint8_t head[4] = {type, number, (uint8_t)(len >> 8), (uint8_t)len};
    uint16_t crc = 0xffff;
    size_t n = 0;

    out[n++] = IOF_FRAME_DELIMITER;
    for (size_t i = 0; i < sizeof(head); i++) {
        crc = crc_step(crc, head[i]);
        if ((n = put(head[i], out, cap, n)) == 0) {
            return 0;
        }
    }
    for (size_t i = 0; i < len; i++) {
        crc = crc_step(crc, payload[i]);
        if ((n = put(payload[i], out, cap, n)) == 0) {
            return 0;
        }
    }
    if ((n = put((uint8_t)(crc >> 8), out, cap, n)) == 0) {
        return 0;
    }
    return put((uint8_t)crc, out, cap, n);
}

void iof_frame_decoder_init(struct iof_frame_decoder *d, uint8_t *buf, size_t cap)
{
    d->buf = buf;
    d->cap = cap;
    d->count = 0;
    d->hunting = 1;
    d->escaped = 0;
    d->len = 0;
    d->payload = buf;
}

int iof_frame_push(struct iof_frame_decoder *d, uint8_t byte)
{
    if (byte == IOF_FRAME_DELIMITER) {
        /* A frame starts here, whatever came before. */
        d->count = 0;
        d->hunting = 0;
        d->escaped = 0;
        return IOF_FRAME_NONE;
    }
    if (d->hunting) {
        return IOF_FRAME_NONE;
    }
    if (d->escaped) {
        byte ^= 0x20;
        d->escaped = 0;
    } else if (byte == IOF_FRAME_ESCAPE) {
        d->escaped = 1;
        return IOF_FRAME_NONE;
    }
    if (d->count >= d->cap) {
        d->hunting = 1;
        return IOF_FRAME_BAD;
    }
    d->buf[d->count++] = byte;
    if (d->count < 4) {
        return IOF_FRAME_NONE;
    }
    size_t len = ((size_t)d->buf[2] << 8) | d->buf[3];
    if (len + IOF_FRAME_OVERHEAD > d->cap) {
        d->hunting = 1;
        return IOF_FRAME_BAD;
    }
    if (d->count < len + IOF_FRAME_OVERHEAD) {
        return IOF_FRAME_NONE;
    }
    d->hunting = 1;
    uint16_t crc = 0xffff;
    for (size_t i = 0; i < len + 4; i++) {
        crc = crc_step(crc, d->buf[i]);
    }
    if (crc != (uint16_t)(((uint16_t)d->buf[len + 4] << 8) | d->buf[len + 5])) {
        return IOF_FRAME_BAD;
    }
    d->type = d->buf[0];
    d->number = d->buf[1];
    d->len = (uint16_t)len;
    d->payload = &d->buf[4];
    return IOF_FRAME_READY;
}
