/* The envelope of the MQTT transport's shadow and twin modes (design/aws-shadow.md,
 * design/azure-twin.md): a JSON document with one string under a path of keys, whose value is
 * base64. It knows nothing of AWS or Azure: the transport gives it each mode's paths. Portable C with no
 * heap; a path is an array of keys ended by NULL, from the document's root, and a key holds
 * no '"', '\' or control character. */
#ifndef IOF_ZEPHYR_DOCUMENT_H
#define IOF_ZEPHYR_DOCUMENT_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

/* Whether `key` can be a key of a path: not empty, with no '"', '\' or control character. */
bool iof_document_key_ok(const char *key);

/* Finds the string at `path` in the JSON object of `len` bytes at `doc`. Returns 0 and sets
 * `*text` and `*text_len` to the string's text between its quotes, escapes as they are;
 * -ENOENT when nothing is at the path, or what is there is not a string; -EINVAL when the
 * document is not JSON as far as the path goes. */
int iof_document_find(const uint8_t *doc, size_t len, const char *const *path,
		      const uint8_t **text, size_t *text_len);

/* Decodes the text of a string, as iof_document_find gives it, from its JSON escapes and
 * then base64, with padding, into `out`, which may be the text itself: the bytes are never
 * written ahead of the text still to read. Returns 0 and sets `*out_len`; -EINVAL when it is
 * not base64; -ENOMEM when the bytes would pass `cap`. */
int iof_document_decode(const uint8_t *text, size_t text_len, uint8_t *out, size_t cap,
			size_t *out_len);

/* Writes {"<path[0]>":{...{"<last>":"<base64 of bytes>"}...},"<member>":"<value>"} into
 * `buf`, the member left out when `member` is NULL, or with `inside` put beside the last
 * key instead, {"<path[0]>":{...{"<last>":"<base64>","<member>":"<value>"}...}}; `value`
 * holds no character a JSON string must escape. Returns 0 and sets `*out_len`, or -ENOMEM
 * when it would pass `cap`. */
int iof_document_write(uint8_t *buf, size_t cap, const char *const *path, const uint8_t *bytes,
		       size_t len, const char *member, const char *value, bool inside,
		       size_t *out_len);

#endif
