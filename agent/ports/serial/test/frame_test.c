/* The serial example's framing (connectors/serial-example/README.md, The serial protocol). Its
 * vectors are the same as the connector's tests use, so the two ends agree. */
#include <string.h>

#include "check.h"
#include "iof/serial_frame.h"

/* Feeds `len` bytes; returns the result of the last one, and counts frames and bad
 * frames on the way. */
static int feed(struct iof_frame_decoder *d, const uint8_t *bytes, size_t len, int *ready,
                int *bad)
{
    int last = IOF_FRAME_NONE;

    for (size_t i = 0; i < len; i++) {
        last = iof_frame_push(d, bytes[i]);
        *ready += last == IOF_FRAME_READY;
        *bad += last == IOF_FRAME_BAD;
    }
    return last;
}

static void encodes_a_frame(void)
{
    const uint8_t payload[] = {'a', 'b'};
    const uint8_t want[] = {0x7e, 0x03, 0x05, 0x00, 0x02, 'a', 'b', 0xf9, 0x38};
    uint8_t out[16];
    size_t n = iof_frame_encode(0x03, 5, payload, sizeof(payload), out, sizeof(out));

    CHECK(n == sizeof(want));
    CHECK(memcmp(out, want, sizeof(want)) == 0);
}

static void escapes_delimiter_and_escape_bytes(void)
{
    const uint8_t payload[] = {0x7e, 0x7d};
    const uint8_t want[] = {0x7e, 0x82, 0x01, 0x00, 0x02, 0x7d, 0x5e, 0x7d, 0x5d, 0x11, 0x2d};
    uint8_t out[16];
    size_t n = iof_frame_encode(0x82, 1, payload, sizeof(payload), out, sizeof(out));

    CHECK(n == sizeof(want));
    CHECK(memcmp(out, want, sizeof(want)) == 0);
}

static void refuses_a_buffer_too_small(void)
{
    uint8_t out[8];

    CHECK(iof_frame_encode(0x03, 0, (const uint8_t *)"abc", 3, out, sizeof(out)) == 0);
}

static void decodes_what_it_encodes(void)
{
    uint8_t buf[32];
    uint8_t out[32];
    struct iof_frame_decoder d;
    uint8_t payload[] = {0x7e, 0x00, 0x7d, 0xff};
    int ready = 0, bad = 0;

    iof_frame_decoder_init(&d, buf, sizeof(buf));
    size_t n = iof_frame_encode(0x82, 7, payload, sizeof(payload), out, sizeof(out));
    CHECK(feed(&d, out, n, &ready, &bad) == IOF_FRAME_READY);
    CHECK(ready == 1 && bad == 0);
    CHECK(d.type == 0x82 && d.number == 7 && d.len == sizeof(payload));
    CHECK(memcmp(d.payload, payload, sizeof(payload)) == 0);
}

static void decodes_an_empty_frame(void)
{
    uint8_t buf[16];
    uint8_t out[16];
    struct iof_frame_decoder d;
    int ready = 0, bad = 0;

    iof_frame_decoder_init(&d, buf, sizeof(buf));
    size_t n = iof_frame_encode(0x81, 9, NULL, 0, out, sizeof(out));
    CHECK(n == 7);
    feed(&d, out, n, &ready, &bad);
    CHECK(ready == 1 && d.type == 0x81 && d.number == 9 && d.len == 0);
}

static void drops_a_damaged_frame_and_takes_the_next(void)
{
    uint8_t buf[32];
    uint8_t good[16];
    uint8_t damaged[16];
    struct iof_frame_decoder d;
    int ready = 0, bad = 0;

    iof_frame_decoder_init(&d, buf, sizeof(buf));
    size_t n = iof_frame_encode(0x03, 1, (const uint8_t *)"xyz", 3, damaged, sizeof(damaged));
    damaged[5] ^= 0x01;
    feed(&d, damaged, n, &ready, &bad);
    CHECK(ready == 0 && bad == 1);
    n = iof_frame_encode(0x03, 2, (const uint8_t *)"xyz", 3, good, sizeof(good));
    feed(&d, good, n, &ready, &bad);
    CHECK(ready == 1 && d.number == 2);
}

static void drops_a_frame_too_long_for_the_buffer(void)
{
    uint8_t buf[8];
    uint8_t out[32];
    struct iof_frame_decoder d;
    int ready = 0, bad = 0;

    iof_frame_decoder_init(&d, buf, sizeof(buf));
    size_t n = iof_frame_encode(0x03, 1, (const uint8_t *)"0123456789", 10, out, sizeof(out));
    feed(&d, out, n, &ready, &bad);
    CHECK(ready == 0 && bad == 1);
    /* It takes the next frame that fits. */
    n = iof_frame_encode(0x03, 2, (const uint8_t *)"ab", 2, out, sizeof(out));
    feed(&d, out, n, &ready, &bad);
    CHECK(ready == 1 && d.number == 2 && d.len == 2);
}

static void resynchronises_on_a_delimiter_inside_a_frame(void)
{
    uint8_t buf[32];
    uint8_t out[16];
    struct iof_frame_decoder d;
    const uint8_t stub[] = {0x7e, 0x03, 0x01, 0x00, 0x05, 'a'};
    int ready = 0, bad = 0;

    iof_frame_decoder_init(&d, buf, sizeof(buf));
    feed(&d, stub, sizeof(stub), &ready, &bad);
    size_t n = iof_frame_encode(0x03, 2, (const uint8_t *)"ok", 2, out, sizeof(out));
    feed(&d, out, n, &ready, &bad);
    CHECK(ready == 1 && d.number == 2 && d.len == 2);
}

static void ignores_noise_before_a_frame(void)
{
    uint8_t buf[32];
    uint8_t out[16];
    struct iof_frame_decoder d;
    const uint8_t noise[] = {0x00, 0xff, 0x41, 0x7d};
    int ready = 0, bad = 0;

    iof_frame_decoder_init(&d, buf, sizeof(buf));
    feed(&d, noise, sizeof(noise), &ready, &bad);
    CHECK(ready == 0 && bad == 0);
    size_t n = iof_frame_encode(0x02, 3, NULL, 0, out, sizeof(out));
    feed(&d, out, n, &ready, &bad);
    CHECK(ready == 1 && d.type == 0x02);
}

int main(void)
{
    encodes_a_frame();
    escapes_delimiter_and_escape_bytes();
    refuses_a_buffer_too_small();
    decodes_what_it_encodes();
    decodes_an_empty_frame();
    drops_a_damaged_frame_and_takes_the_next();
    drops_a_frame_too_long_for_the_buffer();
    resynchronises_on_a_delimiter_inside_a_frame();
    ignores_noise_before_a_frame();
    return failures == 0 ? 0 : 1;
}
