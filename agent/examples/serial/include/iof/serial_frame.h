/* The framing of the serial example's link (connectors/serial-example/README.md, The
 * serial protocol). Portable C with no operating system, so a port to any chip uses it.
 *
 * A frame is 0x7E, then type, number, the payload's length (2 bytes, big-endian), the
 * payload and a CRC-16/CCITT-FALSE (2 bytes, big-endian) over type to payload. Every byte
 * after the 0x7E that is 0x7E or 0x7D is sent as 0x7D then the byte XOR 0x20. */
#ifndef IOF_SERIAL_FRAME_H
#define IOF_SERIAL_FRAME_H

#include <stddef.h>
#include <stdint.h>

#define IOF_FRAME_DELIMITER 0x7e
#define IOF_FRAME_ESCAPE 0x7d
/* Type, number, length and CRC, before escaping: the bytes a frame adds to its payload. */
#define IOF_FRAME_OVERHEAD 6

/* The most bytes encoding a payload of `len` bytes can take. */
#define IOF_FRAME_ENCODED_MAX(len) (1 + 2 * (IOF_FRAME_OVERHEAD + (len)))

/* Writes the frame to `out`, up to `cap` bytes. Returns its length, or 0 when it does not
 * fit, in which case what was written is meaningless. */
size_t iof_frame_encode(uint8_t type, uint8_t number, const uint8_t *payload, size_t len,
                        uint8_t *out, size_t cap);

/* What iof_frame_push returns. */
enum { IOF_FRAME_BAD = -1, IOF_FRAME_NONE = 0, IOF_FRAME_READY = 1 };

/* Decodes a stream of bytes into frames, in `buf`, which the caller gives and which holds
 * the largest frame it takes: IOF_FRAME_OVERHEAD plus the largest payload, unescaped. */
struct iof_frame_decoder {
    /* Set when iof_frame_push returns IOF_FRAME_READY, until the next push. */
    uint8_t type;
    uint8_t number;
    uint16_t len;
    const uint8_t *payload;
    /* Private. */
    uint8_t *buf;
    size_t cap;
    size_t count;
    int hunting;
    int escaped;
};

void iof_frame_decoder_init(struct iof_frame_decoder *d, uint8_t *buf, size_t cap);

/* Takes one received byte. Returns IOF_FRAME_READY when it ended a valid frame;
 * IOF_FRAME_BAD when it ended one whose CRC is wrong, or one too long for the buffer, which
 * is dropped; else IOF_FRAME_NONE. After a bad frame, and after a delimiter that cuts a
 * frame short, it waits for the next delimiter, so the link finds its place again. */
int iof_frame_push(struct iof_frame_decoder *d, uint8_t byte);

#endif
