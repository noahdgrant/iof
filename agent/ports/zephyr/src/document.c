/* The envelope of the shadow and twin modes (document.h). */
#include "document.h"

#include <errno.h>
#include <string.h>

/* How deep the scanner goes into objects and arrays it skips, so a hostile document cannot
 * run the stack out. */
#define MAX_DEPTH 16

struct scan {
	const uint8_t *p;
	const uint8_t *end;
};

bool iof_document_key_ok(const char *key)
{
	if (key == NULL || key[0] == '\0') {
		return false;
	}
	for (const char *c = key; *c != '\0'; c++) {
		if (*c == '"' || *c == '\\' || (unsigned char)*c < 0x20) {
			return false;
		}
	}
	return true;
}

static void skip_space(struct scan *s)
{
	while (s->p < s->end && (*s->p == ' ' || *s->p == '\t' || *s->p == '\n' || *s->p == '\r')) {
		s->p++;
	}
}

/* Reads a string, the scan at its opening quote; gives its text between the quotes. */
static int string(struct scan *s, const uint8_t **text, size_t *len)
{
	if (s->p >= s->end || *s->p != '"') {
		return -EINVAL;
	}
	const uint8_t *start = ++s->p;

	while (s->p < s->end && *s->p != '"') {
		if (*s->p == '\\') {
			s->p++;
		}
		s->p++;
	}
	if (s->p >= s->end) {
		return -EINVAL;
	}
	*text = start;
	*len = (size_t)(s->p - start);
	s->p++;
	return 0;
}

static int skip_value(struct scan *s, int depth);

/* Skips the members of an object or the elements of an array, the scan past its opening
 * bracket. */
static int skip_items(struct scan *s, uint8_t close, bool members, int depth)
{
	skip_space(s);
	if (s->p < s->end && *s->p == close) {
		s->p++;
		return 0;
	}
	while (true) {
		if (members) {
			const uint8_t *key;
			size_t key_len;

			skip_space(s);
			if (string(s, &key, &key_len) != 0) {
				return -EINVAL;
			}
			skip_space(s);
			if (s->p >= s->end || *s->p++ != ':') {
				return -EINVAL;
			}
		}
		if (skip_value(s, depth) != 0) {
			return -EINVAL;
		}
		skip_space(s);
		if (s->p >= s->end) {
			return -EINVAL;
		}
		uint8_t c = *s->p++;

		if (c == close) {
			return 0;
		}
		if (c != ',') {
			return -EINVAL;
		}
	}
}

static int skip_value(struct scan *s, int depth)
{
	const uint8_t *text;
	size_t len;

	skip_space(s);
	if (s->p >= s->end) {
		return -EINVAL;
	}
	switch (*s->p) {
	case '"':
		return string(s, &text, &len);
	case '{':
	case '[':
	{
		bool object = *s->p == '{';

		if (depth >= MAX_DEPTH) {
			return -EINVAL;
		}
		s->p++;
		return skip_items(s, object ? '}' : ']', object, depth + 1);
	}
	default: {
		/* A number, true, false or null. */
		const uint8_t *start = s->p;

		while (s->p < s->end && *s->p != '\0' &&
		       strchr("+-.0123456789Eaeflnrstu", *s->p) != NULL) {
			s->p++;
		}
		return s->p > start ? 0 : -EINVAL;
	}
	}
}

int iof_document_find(const uint8_t *doc, size_t len, const char *const *path,
		      const uint8_t **text, size_t *text_len)
{
	struct scan s = {.p = doc, .end = doc + len};

	for (int depth = 0; *path != NULL; depth++) {
		skip_space(&s);
		if (s.p >= s.end || *s.p != '{') {
			/* Something other than an object on the path is not the path. */
			return depth == 0 ? -EINVAL : -ENOENT;
		}
		s.p++;
		skip_space(&s);
		if (s.p < s.end && *s.p == '}') {
			return -ENOENT;
		}
		while (true) {
			const uint8_t *key;
			size_t key_len;

			skip_space(&s);
			if (string(&s, &key, &key_len) != 0) {
				return -EINVAL;
			}
			skip_space(&s);
			if (s.p >= s.end || *s.p++ != ':') {
				return -EINVAL;
			}
			if (key_len == strlen(*path) && memcmp(key, *path, key_len) == 0) {
				break;
			}
			if (skip_value(&s, depth + 1) != 0) {
				return -EINVAL;
			}
			skip_space(&s);
			if (s.p >= s.end) {
				return -EINVAL;
			}
			uint8_t c = *s.p++;

			if (c == '}') {
				return -ENOENT;
			}
			if (c != ',') {
				return -EINVAL;
			}
		}
		path++;
	}
	skip_space(&s);
	if (s.p >= s.end) {
		return -EINVAL;
	}
	if (*s.p != '"') {
		return skip_value(&s, 0) == 0 ? -ENOENT : -EINVAL;
	}
	return string(&s, text, text_len);
}

static const char alphabet[] = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/* A base64 character's value, or -1. */
static int sextet(uint8_t c)
{
	const char *at = c == '\0' ? NULL : strchr(alphabet, c);

	return at == NULL ? -1 : (int)(at - alphabet);
}

int iof_document_decode(const uint8_t *text, size_t text_len, uint8_t *out, size_t cap,
			size_t *out_len)
{
	uint32_t bits = 0;
	int have = 0;
	size_t n = 0;
	size_t chars = 0;
	size_t padding = 0;

	for (size_t i = 0; i < text_len; i++) {
		uint8_t c = text[i];

		if (c == '\\') {
			/* Of JSON's escapes only "\/" can stand for a base64 character. */
			if (i + 1 >= text_len || text[i + 1] != '/') {
				return -EINVAL;
			}
			c = text[++i];
		}
		chars++;
		if (c == '=') {
			padding++;
			continue;
		}
		int v = sextet(c);

		if (v < 0 || padding > 0) {
			return -EINVAL;
		}
		bits = (bits << 6) | (uint32_t)v;
		have += 6;
		if (have >= 8) {
			have -= 8;
			if (n >= cap) {
				return -ENOMEM;
			}
			out[n++] = (uint8_t)(bits >> have);
		}
	}
	/* Whole groups of four, and only the padding a short last group needs. */
	if (chars % 4 != 0 || padding > 2 || (padding > 0 && (chars - padding) % 4 + padding != 4)) {
		return -EINVAL;
	}
	*out_len = n;
	return 0;
}

struct writer {
	uint8_t *buf;
	size_t cap;
	size_t len;
	bool full;
};

static void put(struct writer *w, const void *bytes, size_t n)
{
	if (w->full || w->cap - w->len < n) {
		w->full = true;
		return;
	}
	memcpy(w->buf + w->len, bytes, n);
	w->len += n;
}

static void put_text(struct writer *w, const char *text)
{
	put(w, text, strlen(text));
}

static void put_key(struct writer *w, const char *key)
{
	put_text(w, "\"");
	put_text(w, key);
	put_text(w, "\":");
}

static void put_base64(struct writer *w, const uint8_t *bytes, size_t len)
{
	for (size_t i = 0; i < len; i += 3) {
		uint32_t group = (uint32_t)bytes[i] << 16;
		size_t left = len - i;

		if (left > 1) {
			group |= (uint32_t)bytes[i + 1] << 8;
		}
		if (left > 2) {
			group |= bytes[i + 2];
		}
		char quad[4] = {
			alphabet[(group >> 18) & 0x3f],
			alphabet[(group >> 12) & 0x3f],
			left > 1 ? alphabet[(group >> 6) & 0x3f] : '=',
			left > 2 ? alphabet[group & 0x3f] : '=',
		};

		put(w, quad, sizeof(quad));
	}
}

/* ,"<member>":"<value>" */
static void put_member(struct writer *w, const char *member, const char *value)
{
	put_text(w, ",");
	put_key(w, member);
	put_text(w, "\"");
	put_text(w, value);
	put_text(w, "\"");
}

int iof_document_write(uint8_t *buf, size_t cap, const char *const *path, const uint8_t *bytes,
		       size_t len, const char *member, const char *value, bool inside,
		       size_t *out_len)
{
	struct writer w = {.buf = buf, .cap = cap};
	size_t depth = 0;

	put_text(&w, "{");
	for (; path[depth + 1] != NULL; depth++) {
		put_key(&w, path[depth]);
		put_text(&w, "{");
	}
	put_key(&w, path[depth]);
	put_text(&w, "\"");
	put_base64(&w, bytes, len);
	put_text(&w, "\"");
	if (member != NULL && inside) {
		put_member(&w, member, value);
	}
	for (size_t i = 0; i < depth; i++) {
		put_text(&w, "}");
	}
	if (member != NULL && !inside) {
		put_member(&w, member, value);
	}
	put_text(&w, "}");
	if (w.full) {
		return -ENOMEM;
	}
	*out_len = w.len;
	return 0;
}
