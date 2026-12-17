/* The flag set check, case by case, with a platform whose signature check the test
 * sets (IOF-36 to IOF-38, IOF-90, IOF-111). The shared vectors run in
 * flag_set_vector_test.c. Then what an accepted set says about one flag. Takes the path
 * of protocol/iof.cddl. */
#include <stdlib.h>

#include "check.h"
#include "flag_set_support.h"

static const uint8_t point[65] = {0x04};

/* Bytes from hex such as "a1 01 02". */
static size_t hex(const char *text, uint8_t *out)
{
    size_t n = 0;
    unsigned byte;
    int used;
    while (sscanf(text, " %2x%n", &byte, &used) == 1) {
        out[n++] = (uint8_t)byte;
        text += used;
    }
    return n;
}

/* Device "d", holding key 1 and set 5, with 1024 bytes for the set. */
static struct iof_set_rules rules_for(const struct iof_key *keys, size_t key_count)
{
    struct iof_set_rules rules = {"d", keys, key_count, true, 5, 1024};
    return rules;
}

static const struct iof_key key_1 = {1, point};

/* Checks a whole message with key 1 held. */
static enum iof_set_outcome check_message(const char *message_hex, bool signature_valid,
                                          unsigned *verify_calls)
{
    uint8_t message[512];
    size_t len = hex(message_hex, message);
    struct iof_set_rules rules = rules_for(&key_1, 1);
    struct fake_verify verify;
    struct iof_set set;
    fake_verify_init(&verify, signature_valid);
    enum iof_set_outcome got = iof_set_check(&verify.platform, &rules, message, len, &set);
    if (verify_calls != NULL)
        *verify_calls = verify.calls;
    return got;
}

/* Checks a payload, signed validly with key 1, against `rules`. */
static enum iof_set_outcome check_payload_with(const char *payload_hex,
                                               const struct iof_set_rules *rules,
                                               struct iof_set *set)
{
    uint8_t payload[256], message[512];
    size_t len = cose_wrap(message, esp256_kid_1, sizeof esp256_kid_1, payload,
                           hex(payload_hex, payload));
    struct fake_verify verify;
    fake_verify_init(&verify, true);
    return iof_set_check(&verify.platform, rules, message, len, set);
}

static enum iof_set_outcome check_payload(const char *payload_hex)
{
    struct iof_set_rules rules = rules_for(&key_1, 1);
    struct iof_set set;
    return check_payload_with(payload_hex, &rules, &set);
}

/* {0: [1, 0], 1: "d", 2: 6, 3: [], 4: []}, signed with key 1, signature all zeros. */
#define PROTECTED "46 a2 01 28 04 41 01"
#define PAYLOAD "4e a5 00 82 01 00 01 61 64 02 06 03 80 04 80"
#define SIGNATURE                                                               \
    "58 40 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00"   \
    " 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00"  \
    " 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00"

/* The refusal values are the reason-* rules of protocol/iof.cddl. */
static void test_reasons_match_the_schema(const char *cddl_path)
{
    static const struct { const char *name; enum iof_set_outcome outcome; } reasons[] = {
        {"signature", IOF_SET_REFUSED_SIGNATURE}, {"device", IOF_SET_REFUSED_DEVICE},
        {"older", IOF_SET_REFUSED_OLDER},         {"too-large", IOF_SET_REFUSED_TOO_LARGE},
        {"version", IOF_SET_REFUSED_VERSION},     {"malformed", IOF_SET_REFUSED_MALFORMED},
    };
    FILE *f = fopen(cddl_path, "r");
    char line[256], name[64];
    int value;
    size_t found = 0, rules = 0;
    CHECK(f != NULL);
    if (f == NULL)
        return;
    while (fgets(line, sizeof line, f) != NULL) {
        if (sscanf(line, "reason-%63s = %d", name, &value) != 2)
            continue;
        rules++;
        for (size_t i = 0; i < sizeof reasons / sizeof reasons[0]; i++)
            if (strcmp(reasons[i].name, name) == 0 && (int)reasons[i].outcome == value)
                found++;
    }
    fclose(f);
    CHECK(rules == 6);
    CHECK(found == 6);
}

static void test_accepts_a_valid_set(void)
{
    uint8_t message[512];
    size_t len = hex("d2 84 " PROTECTED " a0 " PAYLOAD " " SIGNATURE, message);
    struct iof_set_rules rules = rules_for(&key_1, 1);
    struct fake_verify verify;
    struct iof_set set;
    fake_verify_init(&verify, true);

    CHECK(iof_set_check(&verify.platform, &rules, message, len, &set) == IOF_SET_ACCEPTED);
    CHECK(verify.calls == 1);
    CHECK(set.number == 6);
    CHECK(!set.full_report);
    CHECK(set.payload == message + 11);
    CHECK(set.payload_len == 14);

    struct iof_set full;
    CHECK(check_payload_with("a6 00 82 01 00 01 61 64 02 06 03 80 04 80 05 f5", &rules,
                             &full) == IOF_SET_ACCEPTED);
    CHECK(full.full_report);
    CHECK(check_payload_with("a6 00 82 01 00 01 61 64 02 06 03 80 04 80 05 f4", &rules,
                             &full) == IOF_SET_ACCEPTED);
    CHECK(!full.full_report);
}

/* A malformed envelope is refused before the signature is checked. */
static void test_refuses_a_malformed_envelope_without_verifying(void)
{
    static const char *const envelopes[] = {
        "",
        /* untagged, and tagged as something other than COSE_Sign1 */
        "84 " PROTECTED " a0 " PAYLOAD " " SIGNATURE,
        "d1 84 " PROTECTED " a0 " PAYLOAD " " SIGNATURE,
        /* three items, five items, and a map in place of the list */
        "d2 83 " PROTECTED " a0 " PAYLOAD,
        "d2 85 " PROTECTED " a0 " PAYLOAD " " SIGNATURE " 40",
        "d2 a2 " PROTECTED " a0 " PAYLOAD " " SIGNATURE,
        /* a byte after the message */
        "d2 84 " PROTECTED " a0 " PAYLOAD " " SIGNATURE " 00",
        /* the unprotected header is not a map, or has a key without a value */
        "d2 84 " PROTECTED " 80 " PAYLOAD " " SIGNATURE,
        "d2 84 " PROTECTED " bf 01 ff " PAYLOAD " " SIGNATURE,
        /* the payload is text */
        "d2 84 " PROTECTED " a0 6e a5 00 82 01 00 01 61 64 02 06 03 80 04 80 " SIGNATURE,
        /* a 63-byte signature */
        "d2 84 " PROTECTED " a0 " PAYLOAD " 58 3f 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00"
        " 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00"
        " 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
        /* protected headers: empty, not a map, no key ID, no algorithm, an algorithm
         * twice, a third label, an algorithm that is text, a byte after the map, a key ID
         * twice, a key ID that is not a byte string */
        "d2 84 40 a0 " PAYLOAD " " SIGNATURE,
        "d2 84 41 80 a0 " PAYLOAD " " SIGNATURE,
        "d2 84 43 a1 01 28 a0 " PAYLOAD " " SIGNATURE,
        "d2 84 44 a1 04 41 01 a0 " PAYLOAD " " SIGNATURE,
        "d2 84 48 a3 01 28 01 28 04 41 01 a0 " PAYLOAD " " SIGNATURE,
        "d2 84 49 a3 01 28 04 41 01 03 00 a0 " PAYLOAD " " SIGNATURE,
        "d2 84 49 a2 01 65 45 53 32 35 36 04 41 01 a0 " PAYLOAD " " SIGNATURE,
        "d2 84 47 a2 01 28 04 41 01 00 a0 " PAYLOAD " " SIGNATURE,
        "d2 84 49 a3 01 28 04 41 01 04 41 01 a0 " PAYLOAD " " SIGNATURE,
        "d2 84 45 a2 01 28 04 01 a0 " PAYLOAD " " SIGNATURE,
    };
    for (size_t i = 0; i < sizeof envelopes / sizeof envelopes[0]; i++) {
        unsigned calls = 99;
        enum iof_set_outcome got = check_message(envelopes[i], true, &calls);
        if (got != IOF_SET_REFUSED_MALFORMED || calls != 0)
            printf("envelope %zu: outcome %d after %u checks\n", i, (int)got, calls);
        CHECK(got == IOF_SET_REFUSED_MALFORMED);
        CHECK(calls == 0);
    }
}

/* The payload is decoded only once its signature is valid. */
static void test_decodes_the_payload_only_after_verifying(void)
{
    unsigned calls;
    /* The payload is the single byte ff, which is not CBOR. */
    CHECK(check_message("d2 84 " PROTECTED " a0 41 ff " SIGNATURE, false, &calls) ==
          IOF_SET_REFUSED_SIGNATURE);
    CHECK(calls == 1);
    CHECK(check_message("d2 84 " PROTECTED " a0 41 ff " SIGNATURE, true, &calls) ==
          IOF_SET_REFUSED_MALFORMED);
    CHECK(calls == 1);
}

/* The platform is asked to verify the Sig_structure
 * ["Signature1", protected, "iof-flag-set", payload], with the payload's length in each
 * of its CBOR forms: in the head, and in one, two and four more bytes (RFC 9052, 4.4). */
static void test_signs_the_sig_structure_at_each_length_form(void)
{
    static const struct { size_t len; const char *head; } forms[] = {
        {0, "40"},         {23, "57"},          {24, "58 18"},          {255, "58 ff"},
        {256, "59 01 00"}, {65535, "59 ff ff"}, {65536, "5a 00 01 00 00"},
    };
    static uint8_t payload[65536], message[65536 + 128], got[65536 + 128], want[64];
    memset(payload, 0xab, sizeof payload);
    struct iof_set_rules rules = rules_for(&key_1, 1);
    for (size_t i = 0; i < sizeof forms / sizeof forms[0]; i++) {
        char want_hex[256];
        snprintf(want_hex, sizeof want_hex,
                 "84 6a 53 69 67 6e 61 74 75 72 65 31 46 a2 01 28 04 41 01"
                 " 4c 69 6f 66 2d 66 6c 61 67 2d 73 65 74 %s",
                 forms[i].head);
        size_t want_len = hex(want_hex, want);
        size_t len = cose_wrap(message, esp256_kid_1, sizeof esp256_kid_1, payload, forms[i].len);
        struct fake_verify verify;
        struct iof_set set;
        fake_verify_init(&verify, false);
        verify.signed_bytes = got;
        verify.signed_cap = sizeof got;

        CHECK(iof_set_check(&verify.platform, &rules, message, len, &set) ==
              IOF_SET_REFUSED_SIGNATURE);
        CHECK(verify.calls == 1);
        CHECK(verify.signed_len == want_len + forms[i].len);
        CHECK(memcmp(got, want, want_len) == 0);
        CHECK(memcmp(got + want_len, payload, forms[i].len) == 0);
        if (verify.signed_len != want_len + forms[i].len || memcmp(got, want, want_len) != 0)
            printf("payload of %zu bytes: wrong signed bytes\n", forms[i].len);
    }
}

/* Either held key verifies a set; any other key ID or algorithm is refused (IOF-36, IOF-90). */
static void test_refuses_a_key_or_algorithm_it_does_not_hold(void)
{
    unsigned calls;
    CHECK(check_message("d2 84 " PROTECTED " a0 " PAYLOAD " " SIGNATURE, false, &calls) ==
          IOF_SET_REFUSED_SIGNATURE);
    CHECK(calls == 1);
    /* key ID 2, not held */
    CHECK(check_message("d2 84 46 a2 01 28 04 41 02 a0 " PAYLOAD " " SIGNATURE, true, &calls) ==
          IOF_SET_REFUSED_SIGNATURE);
    CHECK(calls == 0);
    /* key ID 1 written in two bytes, which the server never writes */
    CHECK(check_message("d2 84 47 a2 01 28 04 42 00 01 a0 " PAYLOAD " " SIGNATURE, true,
                        &calls) == IOF_SET_REFUSED_SIGNATURE);
    CHECK(calls == 0);
    /* ES256 (-7), not ESP256 (-9) */
    CHECK(check_message("d2 84 46 a2 01 26 04 41 01 a0 " PAYLOAD " " SIGNATURE, true, &calls) ==
          IOF_SET_REFUSED_SIGNATURE);
    CHECK(calls == 0);

    /* Keys 1 and 0x1234 held: a set naming either is verified with that key. */
    uint8_t point_2[65] = {0x04, 0x02};
    struct iof_key keys[] = {{1, point}, {0x1234, point_2}};
    struct fake_verify verify;
    struct iof_set set;
    uint8_t message[512];
    size_t len = hex("d2 84 47 a2 01 28 04 42 12 34 a0 " PAYLOAD " " SIGNATURE, message);
    struct iof_set_rules rules = rules_for(keys, 2);
    fake_verify_init(&verify, true);
    CHECK(iof_set_check(&verify.platform, &rules, message, len, &set) == IOF_SET_ACCEPTED);
    rules = rules_for(keys, 0);
    CHECK(iof_set_check(&verify.platform, &rules, message, len, &set) ==
          IOF_SET_REFUSED_SIGNATURE);
}

/* Another major version is refused as such, whatever else the payload holds. */
static void test_refuses_another_major_version(void)
{
    CHECK(check_payload("a5 00 82 03 00 01 61 64 02 06 03 80 04 80") == IOF_SET_REFUSED_VERSION);
    CHECK(check_payload("a5 00 82 00 07 01 61 64 02 06 03 80 04 80") == IOF_SET_REFUSED_VERSION);
    /* version 3.0 with key 3 as text and a text key, both malformed in 1.0 */
    CHECK(check_payload("a3 61 78 01 03 61 78 00 82 03 00") == IOF_SET_REFUSED_VERSION);
    /* key 0 found after a text key, which is passed over with its value */
    CHECK(check_payload("a2 61 61 00 00 82 03 00") == IOF_SET_REFUSED_VERSION);
    /* a later minor version is read */
    CHECK(check_payload("a5 00 82 01 09 01 61 64 02 06 03 80 04 80") == IOF_SET_ACCEPTED);
}

static void test_refuses_a_malformed_payload(void)
{
    static const char *const payloads[] = {
        /* not a map */
        "85 00 01 02 03 04",
        /* no version, version not a pair, version not numbers */
        "a4 01 61 64 02 06 03 80 04 80",
        "a5 00 81 01 01 61 64 02 06 03 80 04 80",
        "a5 00 82 01 61 30 01 61 64 02 06 03 80 04 80",
        /* key 0 twice, the second time another major version */
        "a6 00 82 01 00 00 82 02 00 01 61 64 02 06 03 80 04 80",
        /* each required key missing in turn: 1, 2, 3, 4 */
        "a4 00 82 01 00 02 06 03 80 04 80",
        "a4 00 82 01 00 01 61 64 03 80 04 80",
        "a4 00 82 01 00 01 61 64 02 06 04 80",
        "a4 00 82 01 00 01 61 64 02 06 03 80",
        /* key 2 twice */
        "a6 00 82 01 00 01 61 64 02 06 02 07 03 80 04 80",
        /* a text key, a negative key */
        "a6 00 82 01 00 01 61 64 02 06 03 80 04 80 61 78 00",
        "a6 00 82 01 00 01 61 64 02 06 03 80 04 80 20 00",
        /* device ID as bytes, number negative, disabled name as a number */
        "a5 00 82 01 00 01 41 64 02 06 03 80 04 80",
        "a5 00 82 01 00 01 61 64 02 25 03 80 04 80",
        "a5 00 82 01 00 01 61 64 02 06 03 80 04 81 01",
        /* a byte after the payload map */
        "a5 00 82 01 00 01 61 64 02 06 03 80 04 80 00",
        /* flags: not a map, no name, name twice, a revert number that is negative */
        "a5 00 82 01 00 01 61 64 02 06 03 81 80 04 80",
        "a5 00 82 01 00 01 61 64 02 06 03 81 a1 02 01 04 80",
        "a5 00 82 01 00 01 61 64 02 06 03 81 a2 00 61 61 00 61 62 04 80",
        "a5 00 82 01 00 01 61 64 02 06 03 81 a2 00 61 61 02 20 04 80",
        /* limits: a range of one bound, a version of no number, a bound that is text, a
         * version holding text */
        "a5 00 82 01 00 01 61 64 02 06 03 81 a2 00 61 61 01 81 81 f6 04 80",
        "a5 00 82 01 00 01 61 64 02 06 03 81 a2 00 61 61 01 81 82 80 f6 04 80",
        "a5 00 82 01 00 01 61 64 02 06 03 81 a2 00 61 61 01 81 82 61 31 f6 04 80",
        "a5 00 82 01 00 01 61 64 02 06 03 81 a2 00 61 61 01 81 82 82 01 61 30 f6 04 80",
    };
    for (size_t i = 0; i < sizeof payloads / sizeof payloads[0]; i++) {
        enum iof_set_outcome got = check_payload(payloads[i]);
        if (got != IOF_SET_REFUSED_MALFORMED)
            printf("payload %zu: outcome %d\n", i, (int)got);
        CHECK(got == IOF_SET_REFUSED_MALFORMED);
    }
    /* open ranges, an exact limit and a revert number */
    CHECK(check_payload("a5 00 82 01 00 01 61 64 02 06 03 81 a3 00 61 61 01 83 82 f6 f6 82 83"
                        " 01 02 03 f6 63 31 2e 30 02 07 04 80") == IOF_SET_ACCEPTED);
    /* versions of one, two and four numbers, at [2, 1] */
    CHECK(check_payload("a5 00 82 02 01 01 61 64 02 06 03 81 a2 00 1a e4 0c 29 2c 01 82 82 81"
                        " 07 82 01 02 82 84 01 02 03 04 f6 04 80") == IOF_SET_ACCEPTED);
}

static void test_refuses_another_device(void)
{
    CHECK(check_payload("a5 00 82 01 00 01 61 65 02 06 03 80 04 80") == IOF_SET_REFUSED_DEVICE);
    CHECK(check_payload("a5 00 82 01 00 01 62 64 64 02 06 03 80 04 80") ==
          IOF_SET_REFUSED_DEVICE);
    CHECK(check_payload("a5 00 82 01 00 01 60 02 06 03 80 04 80") == IOF_SET_REFUSED_DEVICE);
}

/* The device holds set 5 (IOF-38). */
static void test_refuses_an_older_set(void)
{
    struct iof_set_rules rules = rules_for(&key_1, 1);
    struct iof_set set;
    CHECK(check_payload("a5 00 82 01 00 01 61 64 02 04 03 80 04 80") == IOF_SET_REFUSED_OLDER);
    CHECK(check_payload_with("a5 00 82 01 00 01 61 64 02 05 03 80 04 80", &rules, &set) ==
          IOF_SET_ACCEPTED);
    CHECK(set.number == 5);
    /* A device holding no set takes any number. */
    rules.holds_set = false;
    CHECK(check_payload_with("a5 00 82 01 00 01 61 64 02 00 03 80 04 80", &rules, &set) ==
          IOF_SET_ACCEPTED);
    CHECK(set.number == 0);
    /* Set numbers are 64-bit. */
    rules.holds_set = true;
    rules.held_number = 0x100000000ull;
    CHECK(check_payload_with("a5 00 82 01 00 01 61 64 02 1a ff ff ff ff 03 80 04 80", &rules,
                             &set) == IOF_SET_REFUSED_OLDER);
}

/* The whole message must fit the storage the firmware allotted. */
static void test_refuses_a_set_too_large(void)
{
    uint8_t message[512];
    size_t len = hex("d2 84 " PROTECTED " a0 " PAYLOAD " " SIGNATURE, message);
    struct iof_set_rules rules = rules_for(&key_1, 1);
    struct fake_verify verify;
    struct iof_set set;
    fake_verify_init(&verify, true);
    rules.storage = len - 1;
    CHECK(iof_set_check(&verify.platform, &rules, message, len, &set) ==
          IOF_SET_REFUSED_TOO_LARGE);
    rules.storage = len;
    CHECK(iof_set_check(&verify.platform, &rules, message, len, &set) == IOF_SET_ACCEPTED);
}

/* What a set with `payload_hex`, signed with key 1 and accepted, says about flag
 * `name` on firmware `version`. */
static struct iof_set_flag find(const char *payload_hex, const char *name, const char *version)
{
    uint8_t payload[256], message[512];
    size_t len = cose_wrap(message, esp256_kid_1, sizeof esp256_kid_1, payload,
                           hex(payload_hex, payload));
    struct iof_set_rules rules = rules_for(&key_1, 1);
    struct fake_verify verify;
    struct iof_set set;
    struct iof_set_flag flag = {true, true, true, true, 99};
    fake_verify_init(&verify, true);
    CHECK(iof_set_check(&verify.platform, &rules, message, len, &set) == IOF_SET_ACCEPTED);
    CHECK(iof_set_flag_find(&set, name, version, &flag));
    return flag;
}

/* Key 4 before key 3: a disabled name still reaches the flag listed after it. */
static void test_set_flag_find_disable_before_the_flags(void)
{
    const char *payload = "a5 00 82 01 00 01 61 64 02 06 04 81 61 61 03 82 a1 00 61 61"
                          " a1 00 61 62";
    struct iof_set_flag a = find(payload, "a", "1.0.0");
    CHECK(a.listed && a.disabled && a.in_limits && !a.has_retry);
    struct iof_set_flag b = find(payload, "b", "1.0.0");
    CHECK(b.listed && !b.disabled && b.in_limits);
    struct iof_set_flag c = find(payload, "c", "1.0.0");
    CHECK(!c.listed && !c.disabled && !c.in_limits && !c.has_retry);
}

/* A name listed twice: the first entry counts, in either order. */
static void test_set_flag_find_first_entry_counts(void)
{
    /* "a" limited to "1.0", then "a" with no limits and retrying 7 */
    struct iof_set_flag f = find("a5 00 82 01 00 01 61 64 02 06 03 82 a2 00 61 61 01 81 63 31"
                                 " 2e 30 a2 00 61 61 02 07 04 80",
                                 "a", "2.0");
    CHECK(f.listed && !f.in_limits && !f.has_retry);
    /* the same two entries the other way round */
    f = find("a5 00 82 01 00 01 61 64 02 06 03 82 a2 00 61 61 02 07 a2 00 61 61 01 81 63 31"
             " 2e 30 04 80",
             "a", "2.0");
    CHECK(f.listed && f.in_limits && f.has_retry && f.retry == 7);
}

/* Keys the agent does not know are skipped, in the set and in a flag entry. */
static void test_set_flag_find_skips_unknown_keys(void)
{
    /* key 6 = [1, 2] in the set; key 9 = {1: 2} in the entry, before its name */
    struct iof_set_flag f = find("a6 06 82 01 02 00 82 01 00 01 61 64 02 06 03 81 a3 09 a1 01"
                                 " 02 00 61 61 02 07 04 80",
                                 "a", "1.0.0");
    CHECK(f.listed && !f.disabled && f.in_limits && f.has_retry && f.retry == 7);
}

/* A payload cut short reads as nothing listed, so the flag is off. */
static void test_set_flag_find_payload_cut_short(void)
{
    uint8_t payload[256], message[512];
    size_t len = cose_wrap(message, esp256_kid_1, sizeof esp256_kid_1, payload,
                           hex("a5 00 82 01 00 01 61 64 02 06 03 81 a1 00 61 61 04 81 61 61",
                               payload));
    struct iof_set_rules rules = rules_for(&key_1, 1);
    struct fake_verify verify;
    struct iof_set set;
    struct iof_set_flag flag = {true, true, true, true, 99};
    fake_verify_init(&verify, true);
    CHECK(iof_set_check(&verify.platform, &rules, message, len, &set) == IOF_SET_ACCEPTED);
    set.payload_len--;
    CHECK(!iof_set_flag_find(&set, "a", "1.0.0", &flag));
    CHECK(!flag.listed && !flag.disabled && !flag.in_limits && !flag.has_retry && flag.retry == 0);
}

/* The number a check of `payload_hex`, signed with key 1, gives in its set, and its
 * outcome in `outcome`. */
static uint64_t number_of(const char *payload_hex, bool signature_valid,
                          enum iof_set_outcome *outcome)
{
    uint8_t payload[256], message[512];
    size_t len = cose_wrap(message, esp256_kid_1, sizeof esp256_kid_1, payload,
                           hex(payload_hex, payload));
    struct iof_set_rules rules = rules_for(&key_1, 1);
    struct fake_verify verify;
    struct iof_set set;
    memset(&set, 0xff, sizeof set);
    fake_verify_init(&verify, signature_valid);
    *outcome = iof_set_check(&verify.platform, &rules, message, len, &set);
    return set.number;
}

/* A flag's identifier is the 32-bit FNV-1a hash of its name (IOF-252): the published
 * values for "a" and "foobar". */
static void test_flag_id(void)
{
    CHECK(iof_flag_id("a") == 0xe40c292cu);
    CHECK(iof_flag_id("foobar") == 0xbf9cf968u);
}

/* At major version 2 a set carries identifiers, matched to the declared names. */
static void test_set_flag_find_by_identifier(void)
{
    /* "a" on, retrying 7; "b" disabled */
    const char *payload = "a5 00 82 02 00 01 61 64 02 06 03 81 a2 00 1a e4 0c 29 2c 02 07"
                          " 04 81 1a e7 0c 2d e5";
    struct iof_set_flag a = find(payload, "a", "1.0.0");
    CHECK(a.listed && !a.disabled && a.in_limits && a.has_retry && a.retry == 7);
    struct iof_set_flag b = find(payload, "b", "1.0.0");
    CHECK(!b.listed && b.disabled);
    struct iof_set_flag c = find(payload, "c", "1.0.0");
    CHECK(!c.listed && !c.disabled);
}

/* A refusal of a validly signed set names it by the number under payload key 2, read
 * whatever else the payload holds (IOF-111). */
static void test_refusal_names_a_signed_number(void)
{
    enum iof_set_outcome got;
    CHECK(number_of("a5 00 82 01 00 01 61 65 02 06 03 80 04 80", true, &got) == 6);
    CHECK(got == IOF_SET_REFUSED_DEVICE);
    /* Read past other keys of any type, and from a payload that is otherwise wrong. */
    CHECK(number_of("a3 61 78 01 00 82 03 00 02 1b 00 00 00 01 00 00 00 00", true, &got) ==
          0x100000000u);
    CHECK(got == IOF_SET_REFUSED_VERSION);
    CHECK(number_of("a1 02 08", true, &got) == 8);
    CHECK(got == IOF_SET_REFUSED_MALFORMED);
    /* No number, a number that is not a uint, a payload that is not a map or is cut short. */
    CHECK(number_of("a1 01 61 64", true, &got) == 0);
    CHECK(number_of("a1 02 61 38", true, &got) == 0);
    CHECK(number_of("82 02 08", true, &got) == 0);
    CHECK(number_of("a2 01", true, &got) == 0);
}

/* A refusal for the signature never names the number in the message, which anyone could
 * have written; nor does a message whose envelope can't be read. */
static void test_signature_refusal_names_no_number(void)
{
    enum iof_set_outcome got;
    CHECK(number_of("a5 00 82 01 00 01 61 64 02 08 03 80 04 80", false, &got) == 0);
    CHECK(got == IOF_SET_REFUSED_SIGNATURE);
    uint8_t junk[] = {0x00};
    struct iof_set_rules rules = rules_for(&key_1, 1);
    struct fake_verify verify;
    struct iof_set set;
    memset(&set, 0xff, sizeof set);
    fake_verify_init(&verify, true);
    CHECK(iof_set_check(&verify.platform, &rules, junk, sizeof junk, &set) ==
          IOF_SET_REFUSED_MALFORMED);
    CHECK(set.number == 0);
}

int main(int argc, char **argv)
{
    if (argc != 2) {
        printf("usage: flag_set_test <path to protocol/iof.cddl>\n");
        return 2;
    }
    test_reasons_match_the_schema(argv[1]);
    test_accepts_a_valid_set();
    test_refuses_a_malformed_envelope_without_verifying();
    test_decodes_the_payload_only_after_verifying();
    test_signs_the_sig_structure_at_each_length_form();
    test_refuses_a_key_or_algorithm_it_does_not_hold();
    test_refuses_another_major_version();
    test_refuses_a_malformed_payload();
    test_refuses_another_device();
    test_refuses_an_older_set();
    test_refuses_a_set_too_large();
    test_set_flag_find_disable_before_the_flags();
    test_set_flag_find_first_entry_counts();
    test_set_flag_find_skips_unknown_keys();
    test_set_flag_find_payload_cut_short();
    test_flag_id();
    test_set_flag_find_by_identifier();
    test_refusal_names_a_signed_number();
    test_signature_refusal_names_no_number();
    return failures != 0;
}
