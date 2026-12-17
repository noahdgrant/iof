#include "flag_set.h"

#include <string.h>

#include <zcbor_decode.h>

/* COSE algorithm ESP256: ECDSA P-256 with SHA-256 (RFC 9864). */
#define ESP256 (-9)
#define COSE_HEADER_ALG 1
#define COSE_HEADER_KID 4
#define COSE_SIGN1_TAG 18
#define SIGNATURE_LEN 64
/* The protocol major versions this agent reads: 1 names each flag, 2 carries each flag's
 * identifier. A set held across a firmware update may be of either, as may the set of a
 * server that does not yet know what the device speaks. */
#define NAMES_MAJOR 1
#define IDS_MAJOR 2
/* Lists and maps open at once at the deepest point of a flag set: the set, its
 * flags, a flag, its limits, a limit and a version. */
#define BACKUPS 6

static const char external_aad[] = "iof-flag-set";

/* Writes the CBOR head of a byte string of `len` bytes, as short as it can be, as
 * COSE's Sig_structure requires (RFC 9052, section 9). Returns its length. */
static size_t bstr_head(uint8_t out[9], uint64_t len)
{
    if (len < 24) {
        out[0] = (uint8_t)(0x40 | len);
        return 1;
    }
    size_t bytes = len <= 0xff ? 1 : len <= 0xffff ? 2 : len <= 0xffffffffu ? 4 : 8;
    out[0] = (uint8_t)(0x40 | (bytes == 1 ? 24 : bytes == 2 ? 25 : bytes == 4 ? 26 : 27));
    for (size_t i = 0; i < bytes; i++)
        out[1 + i] = (uint8_t)(len >> (8 * (bytes - 1 - i)));
    return 1 + bytes;
}

/* Whether a CBOR text string is `text`. */
static bool same_text(const struct zcbor_string *s, const char *text)
{
    return s->len == strlen(text) && memcmp(s->value, text, s->len) == 0;
}

uint32_t iof_flag_id(const char *name)
{
    uint32_t hash = 0x811c9dc5u;
    for (; *name != '\0'; name++)
        hash = (hash ^ (uint8_t)*name) * 0x01000193u;
    return hash;
}

/* A flag as a set of major version `major` carries it: its name, or its identifier. */
static bool decode_name(zcbor_state_t *s, uint64_t major)
{
    struct zcbor_string name;
    uint32_t id;
    return major == NAMES_MAJOR ? zcbor_tstr_decode(s, &name) : zcbor_uint32_decode(s, &id);
}

/* Decodes a flag's name or identifier and sets `same` when it is that of `name`, whose
 * identifier is `id`. */
static bool match_name(zcbor_state_t *s, const char *name, uint32_t id, bool *same)
{
    struct zcbor_string text;
    uint32_t number;
    if (zcbor_tstr_decode(s, &text)) {
        *same = same_text(&text, name);
        return true;
    }
    if (!zcbor_uint32_decode(s, &number))
        return false;
    *same = number == id;
    return true;
}

/* Skips the rest of the map the state is in, a key and its value at a time, so that a
 * key without a value fails. */
static bool skip_map_entries(zcbor_state_t *s)
{
    while (!zcbor_array_at_end(s))
        if (!zcbor_any_skip(s, NULL) || !zcbor_any_skip(s, NULL))
            return false;
    return true;
}

struct envelope {
    struct zcbor_string protected_header, payload, signature, kid;
    int32_t alg;
};

/* The protected header: exactly the algorithm and the key ID. */
static bool parse_protected(struct envelope *e)
{
    ZCBOR_STATE_D(s, 1, e->protected_header.value, e->protected_header.len, 1, 0);
    bool alg = false, kid = false;
    if (!zcbor_map_start_decode(s))
        return false;
    while (!zcbor_array_at_end(s)) {
        uint32_t label;
        if (!zcbor_uint32_decode(s, &label))
            return false;
        if (label == COSE_HEADER_ALG && !alg)
            alg = zcbor_int32_decode(s, &e->alg);
        else if (label == COSE_HEADER_KID && !kid)
            kid = zcbor_bstr_decode(s, &e->kid);
        else
            return false;
        if (!(label == COSE_HEADER_ALG ? alg : kid))
            return false;
    }
    return alg && kid && zcbor_map_end_decode(s) &&
           s->payload == e->protected_header.value + e->protected_header.len;
}

/* 18([protected: bstr, unprotected: map, payload: bstr, signature: bstr]), and nothing after. */
static bool parse_envelope(const uint8_t *message, size_t len, struct envelope *e)
{
    ZCBOR_STATE_D(s, 2, message, len, 1, 0);
    return zcbor_tag_expect(s, COSE_SIGN1_TAG) && zcbor_list_start_decode(s) &&
           zcbor_bstr_decode(s, &e->protected_header) && zcbor_map_start_decode(s) &&
           skip_map_entries(s) && zcbor_map_end_decode(s) && zcbor_bstr_decode(s, &e->payload) &&
           zcbor_bstr_decode(s, &e->signature) && zcbor_list_end_decode(s) &&
           s->payload == message + len && e->signature.len == SIGNATURE_LEN &&
           parse_protected(e);
}

/* The held key the key ID names. The server writes a key ID as its number in the
 * fewest big-endian bytes, at least one. */
static const struct iof_key *find_key(const struct iof_set_rules *rules,
                                      const struct zcbor_string *kid)
{
    for (size_t i = 0; i < rules->key_count; i++) {
        uint64_t id = rules->keys[i].id;
        size_t bytes = 1;
        while (bytes < 8 && (id >> (8 * bytes)) != 0)
            bytes++;
        bool match = kid->len == bytes;
        for (size_t b = 0; match && b < bytes; b++)
            match = kid->value[b] == (uint8_t)(id >> (8 * (bytes - 1 - b)));
        if (match)
            return &rules->keys[i];
    }
    return NULL;
}

/* Checks the signature over the Sig_structure
 * ["Signature1", protected, "iof-flag-set", payload], passed in pieces. */
static bool signature_valid(const struct iof_platform *platform, const struct iof_key *key,
                            const struct envelope *e)
{
    uint8_t head[2 + 10 + 9], middle[1 + 12 + 9];
    size_t head_len = 0, middle_len = 0;
    head[head_len++] = 0x84;
    head[head_len++] = 0x6a;
    memcpy(head + head_len, "Signature1", 10);
    head_len += 10;
    head_len += bstr_head(head + head_len, e->protected_header.len);
    middle_len += bstr_head(middle, sizeof external_aad - 1);
    memcpy(middle + middle_len, external_aad, sizeof external_aad - 1);
    middle_len += sizeof external_aad - 1;
    middle_len += bstr_head(middle + middle_len, e->payload.len);

    const struct iof_part parts[] = {
        {head, head_len},
        {e->protected_header.value, e->protected_header.len},
        {middle, middle_len},
        {e->payload.value, e->payload.len},
    };
    return platform->verify_p256(platform->ctx, key->point, parts, 4, e->signature.value) == 0;
}

/* [major: uint, minor: uint] */
static bool decode_version(zcbor_state_t *s, uint64_t *major)
{
    uint64_t minor;
    return zcbor_list_start_decode(s) && zcbor_uint64_decode(s, major) &&
           zcbor_uint64_decode(s, &minor) && zcbor_list_end_decode(s);
}

/* The major version under key 0 of the payload map, read before anything else in the
 * payload, because another major version may change everything else. Keys of any type
 * are passed over. */
static bool find_major(const struct zcbor_string *payload, uint64_t *major)
{
    ZCBOR_STATE_D(s, BACKUPS, payload->value, payload->len, 1, 0);
    bool found = false;
    if (!zcbor_map_start_decode(s))
        return false;
    while (!zcbor_array_at_end(s)) {
        uint64_t key;
        bool uint_key = zcbor_uint64_decode(s, &key);
        if (uint_key && key == 0) {
            if (found || !decode_version(s, major))
                return false;
            found = true;
        } else if (!(uint_key || zcbor_any_skip(s, NULL)) || !zcbor_any_skip(s, NULL)) {
            return false;
        }
    }
    return found;
}

/* version = [+ uint], or null where a range allows it. */
static bool decode_bound(zcbor_state_t *s)
{
    uint64_t part;
    if (zcbor_nil_expect(s, NULL))
        return true;
    bool ok = zcbor_list_start_decode(s) && zcbor_uint64_decode(s, &part);
    while (ok && !zcbor_array_at_end(s))
        ok = zcbor_uint64_decode(s, &part);
    return ok && zcbor_list_end_decode(s);
}

/* limit = tstr / [min: version / null, max: version / null] */
static bool decode_limit(zcbor_state_t *s)
{
    struct zcbor_string exact;
    if (zcbor_tstr_decode(s, &exact))
        return true;
    return zcbor_list_start_decode(s) && decode_bound(s) && decode_bound(s) &&
           zcbor_list_end_decode(s);
}

/* flag = {0: tstr or flag-id, ? 1: [+ limit], ? 2: uint, * uint => any} */
static bool decode_flag(zcbor_state_t *s, uint64_t major)
{
    unsigned seen = 0;
    if (!zcbor_map_start_decode(s))
        return false;
    while (!zcbor_array_at_end(s)) {
        uint64_t key, revert;
        bool ok;
        if (!zcbor_uint64_decode(s, &key))
            return false;
        if (key <= 2) {
            if (seen & (1u << key))
                return false;
            seen |= 1u << key;
        }
        switch (key) {
        case 0:
            ok = decode_name(s, major);
            break;
        case 1:
            ok = zcbor_list_start_decode(s) && !zcbor_array_at_end(s);
            while (ok && !zcbor_array_at_end(s))
                ok = decode_limit(s);
            ok = ok && zcbor_list_end_decode(s);
            break;
        case 2:
            ok = zcbor_uint64_decode(s, &revert);
            break;
        default:
            ok = zcbor_any_skip(s, NULL);
        }
        if (!ok)
            return false;
    }
    return (seen & 1u) && zcbor_map_end_decode(s);
}

/* The flag set in protocol/iof.cddl, with nothing after it. */
static bool decode_payload(const struct zcbor_string *payload, uint64_t version,
                           struct zcbor_string *device, struct iof_set *set)
{
    ZCBOR_STATE_D(s, BACKUPS, payload->value, payload->len, 1, 0);
    unsigned seen = 0;
    set->full_report = false;
    if (!zcbor_map_start_decode(s))
        return false;
    while (!zcbor_array_at_end(s)) {
        uint64_t key, major;
        bool ok;
        if (!zcbor_uint64_decode(s, &key))
            return false;
        if (key <= 5) {
            if (seen & (1u << key))
                return false;
            seen |= 1u << key;
        }
        switch (key) {
        case 0:
            ok = decode_version(s, &major);
            break;
        case 1:
            ok = zcbor_tstr_decode(s, device);
            break;
        case 2:
            ok = zcbor_uint64_decode(s, &set->number);
            break;
        case 3:
            ok = zcbor_list_start_decode(s);
            while (ok && !zcbor_array_at_end(s))
                ok = decode_flag(s, version);
            ok = ok && zcbor_list_end_decode(s);
            break;
        case 4:
            ok = zcbor_list_start_decode(s);
            while (ok && !zcbor_array_at_end(s))
                ok = decode_name(s, version);
            ok = ok && zcbor_list_end_decode(s);
            break;
        case 5:
            ok = zcbor_bool_decode(s, &set->full_report);
            break;
        default:
            ok = zcbor_any_skip(s, NULL);
        }
        if (!ok)
            return false;
    }
    return (seen & 0x1fu) == 0x1fu && zcbor_map_end_decode(s) &&
           s->payload == payload->value + payload->len;
}

/* Reads the uint under key 2 of a payload map, whatever else the map holds. Returns
 * false, with `number` 0, if the map can't be read or has no such number. */
static bool read_number(const struct zcbor_string *payload, uint64_t *number)
{
    *number = 0;
    ZCBOR_STATE_D(s, BACKUPS, payload->value, payload->len, 1, 0);
    if (!zcbor_map_start_decode(s))
        return false;
    while (!zcbor_array_at_end(s)) {
        uint64_t key;
        bool uint_key = zcbor_uint64_decode(s, &key);
        if (uint_key && key == 2) {
            if (zcbor_uint64_decode(s, number))
                return true;
            *number = 0;
            return false;
        }
        if (!(uint_key || zcbor_any_skip(s, NULL)) || !zcbor_any_skip(s, NULL))
            return false;
    }
    return false;
}

enum iof_set_outcome iof_set_check(const struct iof_platform *platform,
                                   const struct iof_set_rules *rules,
                                   const uint8_t *message, size_t len, struct iof_set *set)
{
    struct envelope e;
    memset(&e, 0, sizeof e);
    memset(set, 0, sizeof *set);
    if (!parse_envelope(message, len, &e))
        return IOF_SET_REFUSED_MALFORMED;

    const struct iof_key *key = find_key(rules, &e.kid);
    if (e.alg != ESP256 || key == NULL || !signature_valid(platform, key, &e))
        return IOF_SET_REFUSED_SIGNATURE;

    /* Only a payload whose signature is valid is decoded, so a refusal names only a
     * number its signer wrote. */
    (void)read_number(&e.payload, &set->number);
    uint64_t major;
    if (!find_major(&e.payload, &major))
        return IOF_SET_REFUSED_MALFORMED;
    if (major != NAMES_MAJOR && major != IDS_MAJOR)
        return IOF_SET_REFUSED_VERSION;

    struct iof_set decoded;
    struct zcbor_string device;
    if (!decode_payload(&e.payload, major, &device, &decoded))
        return IOF_SET_REFUSED_MALFORMED;
    if (device.len != strlen(rules->device_id) ||
        memcmp(device.value, rules->device_id, device.len) != 0)
        return IOF_SET_REFUSED_DEVICE;
    if (rules->holds_set && decoded.number < rules->held_number)
        return IOF_SET_REFUSED_OLDER;
    if (len > rules->storage)
        return IOF_SET_REFUSED_TOO_LARGE;

    decoded.payload = e.payload.value;
    decoded.payload_len = e.payload.len;
    *set = decoded;
    return IOF_SET_ACCEPTED;
}

/* Reads the number that starts `*text` into `number` and moves `*text` past it and the
 * dot after it. Returns false when no digit starts it, it does not fit 64 bits, or it is
 * followed by anything but a dot or the end, or by a dot and then the end. */
static bool next_number(const char **text, uint64_t *number)
{
    const char *c = *text;
    if (*c < '0' || *c > '9')
        return false;
    *number = 0;
    for (; *c >= '0' && *c <= '9'; c++) {
        uint64_t digit = (uint64_t)(*c - '0');
        if (*number > (UINT64_MAX - digit) / 10)
            return false;
        *number = *number * 10 + digit;
    }
    if (*c == '.')
        c++;
    else if (*c != '\0')
        return false;
    *text = c;
    return true;
}

/* Whether `text` is one or more dot-separated numbers, each fitting 64 bits (IOF-98). */
static bool is_dotted(const char *text)
{
    uint64_t number;
    do {
        if (!next_number(&text, &number))
            return false;
    } while (*text != '\0');
    return text[-1] != '.';
}

/* The firmware version a set's limits are matched against. */
struct firmware {
    const char *text;
    bool is_dotted;
};

/* One end of a range: true when the version is on the allowed side of it. `sign` is 1
 * for the lower end and -1 for the upper. A null end allows any version; the caller
 * checks the version is dotted. The end's numbers are compared with the version's as
 * they are read, number by number from the left, a missing number counting as 0. */
static bool bound_allows(zcbor_state_t *s, const struct firmware *fw, int sign, bool *ok)
{
    if (zcbor_nil_expect(s, NULL))
        return true;
    const char *text = fw->is_dotted ? fw->text : "";
    int compared = 0;
    size_t count = 0;
    *ok = zcbor_list_start_decode(s);
    while (*ok && !zcbor_array_at_end(s)) {
        uint64_t end = 0, ours = 0;
        *ok = zcbor_uint64_decode(s, &end);
        if (!*ok)
            break;
        if (*text != '\0')
            (void)next_number(&text, &ours);
        if (compared == 0 && ours != end)
            compared = ours < end ? -1 : 1;
        count++;
    }
    *ok = *ok && count > 0 && zcbor_list_end_decode(s);
    /* Numbers of the version past the end's: any but 0 puts it after the end. */
    for (uint64_t ours; compared == 0 && *text != '\0';)
        if (next_number(&text, &ours) && ours != 0)
            compared = 1;
    return *ok && fw->is_dotted && sign * compared >= 0;
}

/* One limit: whether the firmware version matches it (IOF-98, IOF-99). */
static bool limit_matches(zcbor_state_t *s, const struct firmware *fw, bool *ok)
{
    struct zcbor_string exact;
    if (zcbor_tstr_decode(s, &exact))
        return same_text(&exact, fw->text);
    if (!zcbor_list_start_decode(s)) {
        *ok = false;
        return false;
    }
    bool min = bound_allows(s, fw, 1, ok);
    bool max = *ok && bound_allows(s, fw, -1, ok);
    *ok = *ok && zcbor_list_end_decode(s);
    return min && max && fw->is_dotted;
}

/* One flag entry. Sets `flag` when it is that of `name`, whose identifier is `id`. */
static bool find_in_flag(zcbor_state_t *s, const char *name, uint32_t id,
                         const struct firmware *fw, struct iof_set_flag *flag)
{
    struct iof_set_flag entry = {false, false, true, false, 0};
    bool named = false, ok = zcbor_map_start_decode(s);
    while (ok && !zcbor_array_at_end(s)) {
        uint64_t key;
        if (!zcbor_uint64_decode(s, &key))
            return false;
        if (key == 0) {
            ok = match_name(s, name, id, &named);
        } else if (key == 1) {
            entry.in_limits = false;
            ok = zcbor_list_start_decode(s);
            while (ok && !zcbor_array_at_end(s))
                entry.in_limits = limit_matches(s, fw, &ok) || entry.in_limits;
            ok = ok && zcbor_list_end_decode(s);
        } else if (key == 2) {
            ok = zcbor_uint64_decode(s, &entry.retry);
            entry.has_retry = true;
        } else {
            ok = zcbor_any_skip(s, NULL);
        }
    }
    if (!ok || !zcbor_map_end_decode(s))
        return false;
    if (named && !flag->listed) {
        entry.listed = true;
        entry.disabled = flag->disabled;
        *flag = entry;
    }
    return true;
}

bool iof_set_flag_find(const struct iof_set *set, const char *name, const char *version,
                       struct iof_set_flag *flag)
{
    ZCBOR_STATE_D(s, BACKUPS, set->payload, set->payload_len, 1, 0);
    struct firmware fw = {version, is_dotted(version)};
    uint32_t id = iof_flag_id(name);
    memset(flag, 0, sizeof *flag);
    bool ok = zcbor_map_start_decode(s);
    while (ok && !zcbor_array_at_end(s)) {
        uint64_t key;
        if (!zcbor_uint64_decode(s, &key)) {
            ok = false;
        } else if (key == 3) {
            ok = zcbor_list_start_decode(s);
            while (ok && !zcbor_array_at_end(s))
                ok = find_in_flag(s, name, id, &fw, flag);
            ok = ok && zcbor_list_end_decode(s);
        } else if (key == 4) {
            ok = zcbor_list_start_decode(s);
            while (ok && !zcbor_array_at_end(s)) {
                bool disabled = false;
                ok = match_name(s, name, id, &disabled);
                flag->disabled = flag->disabled || disabled;
            }
            ok = ok && zcbor_list_end_decode(s);
        } else {
            ok = zcbor_any_skip(s, NULL);
        }
    }
    if (!ok)
        memset(flag, 0, sizeof *flag);
    return ok;
}
