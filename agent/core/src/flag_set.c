#include "flag_set.h"

#include <string.h>

#include <zcbor_decode.h>

/* COSE algorithm ESP256: ECDSA P-256 with SHA-256 (RFC 9864). */
#define ESP256 (-9)
#define COSE_HEADER_ALG 1
#define COSE_HEADER_KID 4
#define COSE_SIGN1_TAG 18
#define SIGNATURE_LEN 64
/* The protocol major version this agent reads. */
#define SUPPORTED_MAJOR 1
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

/* version = [major: uint, minor: uint, patch: uint], or null where a range allows it. */
static bool decode_bound(zcbor_state_t *s)
{
    uint64_t part;
    if (zcbor_nil_expect(s, NULL))
        return true;
    return zcbor_list_start_decode(s) && zcbor_uint64_decode(s, &part) &&
           zcbor_uint64_decode(s, &part) && zcbor_uint64_decode(s, &part) &&
           zcbor_list_end_decode(s);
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

/* flag = {0: tstr, ? 1: [+ limit], ? 2: uint, * uint => any} */
static bool decode_flag(zcbor_state_t *s)
{
    unsigned seen = 0;
    if (!zcbor_map_start_decode(s))
        return false;
    while (!zcbor_array_at_end(s)) {
        uint64_t key, revert;
        struct zcbor_string name;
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
            ok = zcbor_tstr_decode(s, &name);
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
static bool decode_payload(const struct zcbor_string *payload, struct zcbor_string *device,
                           struct iof_set *set)
{
    ZCBOR_STATE_D(s, BACKUPS, payload->value, payload->len, 1, 0);
    unsigned seen = 0;
    set->full_report = false;
    if (!zcbor_map_start_decode(s))
        return false;
    while (!zcbor_array_at_end(s)) {
        uint64_t key, major;
        struct zcbor_string killed;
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
                ok = decode_flag(s);
            ok = ok && zcbor_list_end_decode(s);
            break;
        case 4:
            ok = zcbor_list_start_decode(s);
            while (ok && !zcbor_array_at_end(s))
                ok = zcbor_tstr_decode(s, &killed);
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

enum iof_set_outcome iof_set_check(const struct iof_platform *platform,
                                   const struct iof_set_rules *rules,
                                   const uint8_t *message, size_t len, struct iof_set *set)
{
    struct envelope e;
    memset(&e, 0, sizeof e);
    if (!parse_envelope(message, len, &e))
        return IOF_SET_REFUSED_MALFORMED;

    const struct iof_key *key = find_key(rules, &e.kid);
    if (e.alg != ESP256 || key == NULL || !signature_valid(platform, key, &e))
        return IOF_SET_REFUSED_SIGNATURE;

    /* Only a payload whose signature is valid is decoded. */
    uint64_t major;
    if (!find_major(&e.payload, &major))
        return IOF_SET_REFUSED_MALFORMED;
    if (major != SUPPORTED_MAJOR)
        return IOF_SET_REFUSED_VERSION;

    struct iof_set decoded;
    struct zcbor_string device;
    if (!decode_payload(&e.payload, &device, &decoded))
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
