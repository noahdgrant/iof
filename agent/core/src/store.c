#include "store.h"

#include <string.h>

/* Build settings. The firmware developer sets each; IoF has no default (IOF-51, IOF-52). */
#if !defined(IOF_SET_SLOT_SIZE) || !defined(IOF_SET_PIECE_SIZE) ||                          \
    !defined(IOF_RECEIVE_BUFFER_SIZE)
#error "Define IOF_SET_SLOT_SIZE, IOF_SET_PIECE_SIZE and IOF_RECEIVE_BUFFER_SIZE, in bytes (see store.h)"
#elif IOF_SET_SLOT_SIZE <= 0 || IOF_SET_PIECE_SIZE <= 0 || IOF_RECEIVE_BUFFER_SIZE <= 0
#error "IOF_SET_SLOT_SIZE, IOF_SET_PIECE_SIZE and IOF_RECEIVE_BUFFER_SIZE must be more than 0"
#elif (IOF_SET_SLOT_SIZE + IOF_SET_PIECE_SIZE - 1) / IOF_SET_PIECE_SIZE > 0x3000
#error "A slot of IOF_SET_SLOT_SIZE bytes needs more than 12288 pieces: make IOF_SET_PIECE_SIZE larger"
#endif

/* Record numbers. They fit the 16 bits some stores take, and depend on no build
 * setting, so a firmware update that changes a size still finds every record. */
#define ID_COMMIT 0x0001u
#define ID_REVERTS 0x0002u
#define ID_CONTACT 0x0003u
#define ID_SEQUENCE 0x0004u
#define ID_REPORTED 0x0005u
#define ID_BOOT 0x0006u
#define ID_FIELDS 0x0007u
#define ID_TAKE 0x0008u
#define ID_SLOT(slot) (0x1000u + 0x3000u * (uint32_t)(slot))
#define ID_FLAG 0x8000u

/* Every record: format version, its own number, body length, body, CRC-32 of the rest.
 * All numbers are big-endian. */
#define FORMAT 1u
#define HEAD 9u
#define OVERHEAD (HEAD + 4u)

/* The commit record's body: slot, set length, set number. A slot of NO_SET marks a
 * store being cleared. */
#define COMMIT_LEN 13u
#define NO_SET 0xffu

/* A flag record's body: state, marks, revert reason, revert number, then the firmware
 * version and the flag name, each after a two-byte length, then, only when it has one,
 * the four-byte number of the boot its read mark was written in. A build without read
 * marks in flash writes none, and drops one it rewrites. Then, only when a condition has
 * counted something, the four-byte powered-on seconds and the four-byte boots. */
#define FLAG_FIXED 11u
#define MARK_READ 1u
#define MARK_AWAITING 2u
#define MARK_COUNTING 4u
#define MARK_BY_CONDITION 8u
#define MARK_LATE_TRIAL 16u
#define MARKS_ALL \
    (MARK_READ | MARK_AWAITING | MARK_COUNTING | MARK_BY_CONDITION | MARK_LATE_TRIAL)
#define READ_BOOT_LEN 4u
#define PROGRESS_LEN 8u
#ifdef IOF_READ_MARKS_IN_FLASH
#define READ_BOOT_MAX READ_BOOT_LEN
#else
#define READ_BOOT_MAX 0u
#endif

/* The boot record's body: this boot's number, the first boot whose read marks count
 * should this boot crash, and whether its start is done. */
#define BOOT_LEN 9u

/* A counter's body: for the revert counter the last revert number given, for the
 * contact counter the powered-on seconds since server contact, for the sequence counter
 * the sequence number of the next report, for the fields counter the mark of the field
 * values IoF last took, and for the take counter the last boot number a report was
 * taken in. The reported record's body is the firmware
 * version that the last delivered full report came from. */
#define COUNTER_LEN 4u

static struct {
    const struct iof_platform *p;
    const char *version;
    const char *const *flags;
    size_t flag_count;
    bool conditions;
    size_t records;  /* flag records, numbered from ID_FLAG with no gap */
    int active;      /* the slot of the held set, or -1 */
    uint32_t reverts; /* the last revert number given */
} st;

static uint8_t receive_buffer[IOF_RECEIVE_BUFFER_SIZE];
/* One record as read or about to be written; a name kept while another is read. */
static uint8_t scratch[IOF_SET_PIECE_SIZE + OVERHEAD];
static uint8_t *const body = scratch + HEAD;
static uint8_t kept_name[IOF_SET_PIECE_SIZE];

static uint32_t crc32(const uint8_t *data, size_t len)
{
    uint32_t crc = 0xffffffffu;
    for (size_t i = 0; i < len; i++) {
        crc ^= data[i];
        for (int b = 0; b < 8; b++)
            crc = (crc >> 1) ^ (0xedb88320u & (0u - (crc & 1u)));
    }
    return ~crc;
}

static void put_be(uint8_t *out, uint64_t value, size_t bytes)
{
    for (size_t i = 0; i < bytes; i++)
        out[i] = (uint8_t)(value >> (8 * (bytes - 1 - i)));
}

static uint64_t get_be(const uint8_t *in, size_t bytes)
{
    uint64_t value = 0;
    for (size_t i = 0; i < bytes; i++)
        value = (value << 8) | in[i];
    return value;
}

enum got { GOT, MISSING, DAMAGED };

/* Reads record `id` into scratch; its body is at `body`, `*len` bytes long. Only a
 * record the store does not have is missing: a read that fails, as for a record longer
 * than this build's pieces, is damage. */
static enum got read_record(uint32_t id, size_t *len)
{
    size_t got;
    int rc = st.p->store_read(st.p->ctx, id, scratch, sizeof scratch, &got);
    if (rc == IOF_ERR_NOT_FOUND)
        return MISSING;
    if (rc != 0)
        return DAMAGED;
    if (got < OVERHEAD || scratch[0] != FORMAT || get_be(scratch + 1, 4) != id ||
        get_be(scratch + 5, 4) != got - OVERHEAD ||
        get_be(scratch + got - 4, 4) != crc32(scratch, got - 4))
        return DAMAGED;
    *len = got - OVERHEAD;
    return GOT;
}

/* Writes `len` bytes at `body` as record `id`. */
static bool write_record(uint32_t id, size_t len)
{
    scratch[0] = FORMAT;
    put_be(scratch + 1, id, 4);
    put_be(scratch + 5, len, 4);
    put_be(scratch + HEAD + len, crc32(scratch, HEAD + len), 4);
    return st.p->store_write(st.p->ctx, id, scratch, len + OVERHEAD) == 0;
}

static bool write_commit(uint8_t slot, uint64_t len, uint64_t number)
{
    body[0] = slot;
    put_be(body + 1, len, 4);
    put_be(body + 5, number, 8);
    return write_record(ID_COMMIT, COMMIT_LEN);
}

/* A flag record's body as read: its fields, and where its version and name are. */
struct flag_body {
    struct iof_flag_record record;
    const uint8_t *version, *name;
    size_t version_len, name_len;
};

static bool parse_flag(size_t len, struct flag_body *f)
{
    if (len < FLAG_FIXED || body[0] > IOF_STATE_REVERTED || body[1] > MARKS_ALL)
        return false;
    f->record.state = (enum iof_flag_state)body[0];
    f->record.read_since_on = (body[1] & MARK_READ) != 0;
    f->record.awaiting_report = (body[1] & MARK_AWAITING) != 0;
    f->record.counting = (body[1] & MARK_COUNTING) != 0;
    f->record.by_condition = (body[1] & MARK_BY_CONDITION) != 0;
    f->record.late_trial = (body[1] & MARK_LATE_TRIAL) != 0;
    f->record.revert_reason = body[2];
    f->record.revert_number = (uint32_t)get_be(body + 3, 4);
    f->version_len = (size_t)get_be(body + 7, 2);
    f->version = body + 9;
    if (len < FLAG_FIXED + f->version_len)
        return false;
    f->name_len = (size_t)get_be(body + 9 + f->version_len, 2);
    f->name = body + FLAG_FIXED + f->version_len;
    size_t fixed = FLAG_FIXED + f->version_len + f->name_len;
    if (len < fixed)
        return false;
    /* The read mark and what the condition counted are each there or not. */
    size_t extra = len - fixed;
    bool marked = extra == READ_BOOT_LEN || extra == READ_BOOT_LEN + PROGRESS_LEN;
    bool counted = extra == PROGRESS_LEN || extra == READ_BOOT_LEN + PROGRESS_LEN;
    f->record.read_boot = marked ? (uint32_t)get_be(body + fixed, 4) : 0;
    f->record.ran_s = counted ? (uint32_t)get_be(body + len - PROGRESS_LEN, 4) : 0;
    f->record.boots = counted ? (uint32_t)get_be(body + len - 4, 4) : 0;
    return extra == 0 || marked || counted;
}

/* Reads flag record `k`. Damage found here was not there at start: taken as a failure. */
static bool read_flag(size_t k, struct flag_body *f)
{
    size_t len;
    return read_record(ID_FLAG + (uint32_t)k, &len) == GOT && parse_flag(len, f);
}

static bool same(const uint8_t *bytes, size_t len, const char *text)
{
    return strlen(text) == len && memcmp(bytes, text, len) == 0;
}

/* The declared flag with this name, or flag_count. */
static size_t declared_index(const struct flag_body *f)
{
    size_t i = 0;
    while (i < st.flag_count && !same(f->name, f->name_len, st.flags[i]))
        i++;
    return i;
}

static void put_flag_fields(const struct iof_flag_record *r)
{
    body[0] = (uint8_t)r->state;
    body[1] = (uint8_t)((r->read_since_on ? MARK_READ : 0u) |
                        (r->awaiting_report ? MARK_AWAITING : 0u) |
                        (r->counting ? MARK_COUNTING : 0u) |
                        (r->by_condition ? MARK_BY_CONDITION : 0u) |
                        (r->late_trial ? MARK_LATE_TRIAL : 0u));
    body[2] = r->revert_reason;
    put_be(body + 3, r->revert_number, 4);
}

/* Whether the record of flag `name`, stamped with `version`, with a read mark when this
 * build keeps them and what a condition counted when it has one, fits in one piece. */
static bool flag_fits(const char *version, const char *name, bool conditions)
{
    size_t progress = conditions ? PROGRESS_LEN : 0u;
    return FLAG_FIXED + READ_BOOT_MAX + progress + strlen(version) + strlen(name) <=
           IOF_SET_PIECE_SIZE;
}

/* Writes record `k`, whose body up to its read mark is `fixed` bytes long: the mark,
 * when this build keeps them and `r` has one, then what its condition counted, when it
 * has counted something, then the record. */
static bool write_flag_body(size_t k, size_t fixed, const struct iof_flag_record *r)
{
    size_t len = fixed;
    if (READ_BOOT_MAX != 0 && r->read_boot != 0) {
        put_be(body + fixed, r->read_boot, READ_BOOT_LEN);
        len += READ_BOOT_LEN;
    }
    if (r->ran_s != 0 || r->boots != 0) {
        put_be(body + len, r->ran_s, 4);
        put_be(body + len + 4, r->boots, 4);
        len += PROGRESS_LEN;
    }
    return write_record(ID_FLAG + (uint32_t)k, len);
}

/* Writes the record of flag `name` as record `k`, stamped with the running version.
 * The caller has checked that it fits. */
static bool write_flag(size_t k, const char *name, const struct iof_flag_record *r)
{
    size_t version_len = strlen(st.version), name_len = strlen(name);
    put_flag_fields(r);
    put_be(body + 7, version_len, 2);
    memcpy(body + 9, st.version, version_len);
    put_be(body + 9 + version_len, name_len, 2);
    memcpy(body + FLAG_FIXED + version_len, name, name_len);
    return write_flag_body(k, FLAG_FIXED + version_len + name_len, r);
}

/* Rewrites flag record `k`, just read into scratch as `f`, with the fields of `f->record`.
 * Its version and name stay as stored, and its read mark, if any, was stored too, so
 * the record can't outgrow a piece. */
static bool rewrite_flag(size_t k, const struct flag_body *f)
{
    put_flag_fields(&f->record);
    return write_flag_body(k, FLAG_FIXED + f->version_len + f->name_len, &f->record);
}

/* Drops flag record `k`: the last record moves into its place, then the last is
 * deleted. A power cut between the two leaves the last record twice, which the next
 * start removes. */
static bool drop_flag(size_t k)
{
    size_t last = st.records - 1, len;
    if (k != last && (read_record(ID_FLAG + (uint32_t)last, &len) != GOT ||
                      !write_record(ID_FLAG + (uint32_t)k, len)))
        return false;
    if (st.p->store_delete(st.p->ctx, ID_FLAG + (uint32_t)last) != 0)
        return false;
    st.records--;
    return true;
}

/* Whether a record is worth keeping: it is reverted, awaits its report, or is the
 * record of a declared flag that is not off. */
static bool keeps(const struct iof_flag_record *r, bool declared)
{
    if (r->state == IOF_STATE_REVERTED || r->awaiting_report)
        return true;
    return declared && r->state != IOF_STATE_OFF;
}

/* What loading the flag records found. */
enum loaded { WHOLE, SOME_DAMAGED, UNREADABLE };

/* Flag record numbers stop at the end of the 16 bits some stores take. */
#define FLAG_RECORDS_MAX (0x10000u - ID_FLAG)

/* Counts the flag records and checks each one. The records run to the first missing
 * one; when none is missing in the whole range, reads are failing, not records. */
static enum loaded load_flags(void)
{
    struct flag_body f;
    size_t len;
    enum got got;
    st.records = 0;
    bool whole = true;
    while (st.records < FLAG_RECORDS_MAX &&
           (got = read_record(ID_FLAG + (uint32_t)st.records, &len)) != MISSING) {
        whole = whole && got == GOT && parse_flag(len, &f);
        st.records++;
    }
    if (st.records == FLAG_RECORDS_MAX) {
        st.records = 0;
        return UNREADABLE;
    }
    return whole ? WHOLE : SOME_DAMAGED;
}

/* Removes the last flag record if it repeats an earlier one, as a cut drop leaves it. */
static bool remove_repeat(void)
{
    struct flag_body f;
    if (st.records < 2)
        return true;
    if (!read_flag(st.records - 1, &f))
        return false;
    size_t name_len = f.name_len;
    memcpy(kept_name, f.name, name_len);
    for (size_t k = 0; k + 1 < st.records; k++) {
        if (!read_flag(k, &f))
            return false;
        if (f.name_len == name_len && memcmp(f.name, kept_name, name_len) == 0)
            return st.p->store_delete(st.p->ctx, ID_FLAG + (uint32_t)(st.records-- - 1)) == 0;
    }
    return true;
}

/* Brings every flag record in line with the declared flags, fills `records` for the
 * declared ones, and sets `undeclared` if any other awaits its report. */
static bool reconcile(struct iof_flag_record *records, bool *undeclared)
{
    size_t k = 0;
    while (k < st.records) {
        struct flag_body f;
        if (!read_flag(k, &f))
            return false;
        size_t i = declared_index(&f);
        if (!keeps(&f.record, i < st.flag_count)) {
            if (!drop_flag(k))
                return false;
            continue; /* record k is now the one that was last */
        }
        if (i < st.flag_count)
            records[i] = f.record;
        else if (f.record.awaiting_report)
            *undeclared = true;
        k++;
    }
    return true;
}

/* Loads the held set into the receive buffer and checks it again. False if the commit
 * record, a piece or the set is damaged; true with no set if there is none. */
static bool load_set(const struct iof_set_rules *given, struct iof_held *held)
{
    size_t len;
    enum got got = read_record(ID_COMMIT, &len);
    if (got == MISSING)
        return true;
    /* NO_SET is a clearing that a power cut stopped: it is finished as damage. */
    if (got == DAMAGED || len != COMMIT_LEN || body[0] > 1)
        return false;
    int slot = body[0];
    uint64_t set_len = get_be(body + 1, 4), number = get_be(body + 5, 8);
    if (set_len == 0 || set_len > sizeof receive_buffer)
        return false;

    size_t total = 0;
    for (uint32_t piece = 0; total < set_len; piece++) {
        if (read_record(ID_SLOT(slot) + piece, &len) != GOT || len == 0 || len > set_len - total)
            return false;
        memcpy(receive_buffer + total, body, len);
        total += len;
    }

    struct iof_set_rules rules = *given;
    rules.holds_set = true;
    rules.held_number = number;
    rules.storage = sizeof receive_buffer;
    if (iof_set_check(st.p, &rules, receive_buffer, total, &held->set) != IOF_SET_ACCEPTED ||
        held->set.number != number)
        return false;
    held->holds_set = true;
    st.active = slot;
    return true;
}

/* Loads counter `id` into `value`. False if it is damaged; a missing counter is 0. */
static bool load_counter(uint32_t id, uint32_t *value)
{
    size_t len;
    enum got got = read_record(id, &len);
    *value = 0;
    if (got == MISSING)
        return true;
    if (got == DAMAGED || len != COUNTER_LEN)
        return false;
    *value = (uint32_t)get_be(body, COUNTER_LEN);
    return true;
}

static bool write_counter(uint32_t id, uint32_t value)
{
    put_be(body, value, COUNTER_LEN);
    return write_record(id, COUNTER_LEN);
}

/* Whether the last full report delivered came from the running firmware version. A
 * record that is missing or damaged says no, so a full report is due. */
static bool reported_is_running(void)
{
    size_t len;
    return read_record(ID_REPORTED, &len) == GOT && same(body, len, st.version);
}

/* Clears the store so that every flag is off: marks the commit record, deletes the
 * record of the version last fully reported, so a full report is due until one is
 * delivered, then the flag records from the last, then each damaged counter, then the commit record. A
 * counter that reads whole is kept, so no revert number is given twice. */
static bool clear(bool reverts_damaged, bool contact_damaged)
{
    if (!write_commit(NO_SET, 0, 0) || st.p->store_delete(st.p->ctx, ID_REPORTED) != 0)
        return false;
    while (st.records > 0)
        if (st.p->store_delete(st.p->ctx, ID_FLAG + (uint32_t)--st.records) != 0)
            return false;
    if (reverts_damaged && st.p->store_delete(st.p->ctx, ID_REVERTS) != 0)
        return false;
    if (contact_damaged && st.p->store_delete(st.p->ctx, ID_CONTACT) != 0)
        return false;
    return st.p->store_delete(st.p->ctx, ID_COMMIT) == 0;
}

/* Whether the store can take the config: a piece fits in one record and so does each
 * declared flag's record. */
static bool config_fits(const struct iof_store_config *c)
{
    if (c == NULL || c->platform == NULL || c->rules == NULL || c->firmware_version == NULL ||
        c->platform->store_record_max < IOF_SET_PIECE_SIZE + OVERHEAD)
        return false;
    for (size_t i = 0; i < c->flag_count; i++)
        if (!flag_fits(c->firmware_version, c->flags[i], c->conditions))
            return false;
    return true;
}

enum iof_store_result iof_store_start(const struct iof_store_config *config,
                                      struct iof_flag_record *records, struct iof_held *held)
{
    memset(&st, 0, sizeof st);
    st.active = -1;
    memset(held, 0, sizeof *held);
    held->full_report = true;
    size_t count = config != NULL ? config->flag_count : 0;
    if (records != NULL)
        memset(records, 0, count * sizeof *records);
    if (!config_fits(config))
        return IOF_STORE_ERR_CONFIG;
    st.p = config->platform;
    st.version = config->firmware_version;
    st.flags = config->flags;
    st.flag_count = count;
    st.conditions = config->conditions;

    enum loaded loaded = load_flags();
    bool reverts_damaged = loaded != UNREADABLE && !load_counter(ID_REVERTS, &st.reverts);
    uint32_t contact_s = 0;
    bool contact_damaged = loaded != UNREADABLE && !load_counter(ID_CONTACT, &contact_s);
    /* A store that can't be read is not cleared: it may be read at the next start. */
    if (loaded == SOME_DAMAGED || reverts_damaged || contact_damaged ||
        (loaded == WHOLE && !load_set(config->rules, held))) {
        memset(held, 0, sizeof *held);
        held->full_report = true;
        held->contact_s = contact_s;
        st.active = -1;
        if (clear(reverts_damaged, contact_damaged))
            return IOF_STORE_DAMAGED;
    } else if (loaded == WHOLE) {
        held->full_report = !reported_is_running();
        held->contact_s = contact_s;
        /* A sequence number that can't be read starts again at 0, and the full report
         * that is then due is taken at any sequence number. */
        if (!load_counter(ID_SEQUENCE, &held->sequence))
            held->full_report = true;
        /* Boot numbers that can't be read start again: 0 says so. */
        if (!load_counter(ID_TAKE, &held->take_boot))
            held->take_boot = UINT32_MAX;
        /* A mark that can't be read has the values sent again. */
        if (!load_counter(ID_FIELDS, &held->fields))
            held->fields = 1;
        if (remove_repeat() && reconcile(records, &held->undeclared))
            return IOF_STORE_OK;
    }
    /* A failed start leaves work for the next: until it runs, every flag is off, no
     * set is held and the store takes no other call. */
    if (records != NULL)
        memset(records, 0, count * sizeof *records);
    memset(held, 0, sizeof *held);
    held->full_report = true;
    st.p = NULL;
    return IOF_STORE_ERR_IO;
}

enum iof_store_result iof_store_save_set(const uint8_t *message, size_t len, uint64_t number)
{
    if (st.p == NULL)
        return IOF_STORE_ERR_CONFIG;
    if (len == 0 || len > IOF_SET_SLOT_SIZE || len > sizeof receive_buffer)
        return IOF_STORE_ERR_TOO_LARGE;
    int slot = st.active == 0 ? 1 : 0;
    for (size_t at = 0, piece = 0; at < len; at += IOF_SET_PIECE_SIZE, piece++) {
        size_t n = len - at < IOF_SET_PIECE_SIZE ? len - at : IOF_SET_PIECE_SIZE;
        memcpy(body, message + at, n);
        if (!write_record(ID_SLOT(slot) + (uint32_t)piece, n))
            return IOF_STORE_ERR_IO;
    }
    if (!write_commit((uint8_t)slot, len, number))
        return IOF_STORE_ERR_IO;
    st.active = slot;
    return IOF_STORE_OK;
}

enum iof_store_result iof_store_flag_write(size_t flag, const struct iof_flag_record *record)
{
    if (st.p == NULL || flag >= st.flag_count || !flag_fits(st.version, st.flags[flag], st.conditions))
        return IOF_STORE_ERR_CONFIG;
    size_t k = 0;
    struct flag_body f;
    for (; k < st.records; k++) {
        if (!read_flag(k, &f))
            return IOF_STORE_ERR_IO;
        if (same(f.name, f.name_len, st.flags[flag]))
            break;
    }
    if (!keeps(record, true)) {
        if (k < st.records && !drop_flag(k))
            return IOF_STORE_ERR_IO;
        return IOF_STORE_OK;
    }
    if (!write_flag(k, st.flags[flag], record))
        return IOF_STORE_ERR_IO;
    if (k == st.records)
        st.records++;
    return IOF_STORE_OK;
}

enum iof_store_result iof_store_new_version(struct iof_flag_record *records, bool *updated)
{
    if (st.p == NULL)
        return IOF_STORE_ERR_CONFIG;
    for (size_t k = 0; k < st.records; k++) {
        struct flag_body f;
        if (!read_flag(k, &f))
            return IOF_STORE_ERR_IO;
        bool confirmed = f.record.state == IOF_STATE_CONFIRMED;
        bool counted = f.record.counting || f.record.ran_s != 0 || f.record.boots != 0;
        size_t i = declared_index(&f);
        /* With conditions, a record on trial says which version last started on it, so
         * that no read under another one counts. */
        bool stamped = st.conditions && i < st.flag_count &&
                       (confirmed || f.record.state == IOF_STATE_TRIAL);
        if ((!confirmed && !counted && !stamped) || same(f.version, f.version_len, st.version))
            continue;
        if (confirmed) {
            f.record.state = IOF_STATE_TRIAL;
            /* A new trial: no read before it counts. */
            f.record.read_boot = 0;
        }
        /* A condition counts again under the new firmware (IOF-29, IOF-293). */
        f.record.by_condition = false;
        f.record.counting = false;
        f.record.ran_s = 0;
        f.record.boots = 0;
        if (!(stamped ? write_flag(k, st.flags[i], &f.record) : rewrite_flag(k, &f)))
            return IOF_STORE_ERR_IO;
        if (i < st.flag_count) {
            records[i] = f.record;
            if (stamped)
                updated[i] = true;
        }
    }
    return IOF_STORE_OK;
}

size_t iof_store_set_max(void)
{
    return IOF_SET_SLOT_SIZE < IOF_RECEIVE_BUFFER_SIZE ? IOF_SET_SLOT_SIZE
                                                       : IOF_RECEIVE_BUFFER_SIZE;
}

enum iof_store_result iof_store_next_revert(uint32_t *number)
{
    if (st.p == NULL)
        return IOF_STORE_ERR_CONFIG;
    *number = ++st.reverts;
    return write_counter(ID_REVERTS, st.reverts) ? IOF_STORE_OK : IOF_STORE_ERR_IO;
}

enum iof_store_result iof_store_contact_save(uint32_t seconds)
{
    if (st.p == NULL)
        return IOF_STORE_ERR_CONFIG;
    return write_counter(ID_CONTACT, seconds) ? IOF_STORE_OK : IOF_STORE_ERR_IO;
}

enum iof_store_result iof_store_full_report_due(void)
{
    if (st.p == NULL)
        return IOF_STORE_ERR_CONFIG;
    return st.p->store_delete(st.p->ctx, ID_REPORTED) == 0 ? IOF_STORE_OK : IOF_STORE_ERR_IO;
}

enum iof_store_result iof_store_report_delivered(uint32_t next_sequence, bool full)
{
    if (st.p == NULL)
        return IOF_STORE_ERR_CONFIG;
    if (!write_counter(ID_SEQUENCE, next_sequence))
        return IOF_STORE_ERR_IO;
    if (!full)
        return IOF_STORE_OK;
    size_t version_len = strlen(st.version);
    if (version_len > IOF_SET_PIECE_SIZE)
        return IOF_STORE_ERR_CONFIG;
    memcpy(body, st.version, version_len);
    if (!write_record(ID_REPORTED, version_len))
        return IOF_STORE_ERR_IO;
    return IOF_STORE_OK;
}

enum iof_store_result iof_store_take_boot(uint32_t number)
{
    if (st.p == NULL)
        return IOF_STORE_ERR_CONFIG;
    return write_counter(ID_TAKE, number) ? IOF_STORE_OK : IOF_STORE_ERR_IO;
}

enum iof_store_result iof_store_fields_delivered(uint32_t mark)
{
    if (st.p == NULL)
        return IOF_STORE_ERR_CONFIG;
    return write_counter(ID_FIELDS, mark) ? IOF_STORE_OK : IOF_STORE_ERR_IO;
}

enum iof_store_result iof_store_undeclared_next(size_t *k, struct iof_undeclared *u, bool *found)
{
    *found = false;
    if (st.p == NULL)
        return IOF_STORE_ERR_CONFIG;
    for (; *k < st.records; (*k)++) {
        struct flag_body f;
        if (!read_flag(*k, &f))
            return IOF_STORE_ERR_IO;
        if (!f.record.awaiting_report || declared_index(&f) < st.flag_count)
            continue;
        u->record = f.record;
        u->name = f.name;
        u->name_len = f.name_len;
        (*k)++;
        *found = true;
        return IOF_STORE_OK;
    }
    return IOF_STORE_OK;
}

enum iof_store_result iof_store_undeclared_reported(void)
{
    if (st.p == NULL)
        return IOF_STORE_ERR_CONFIG;
    size_t k = 0;
    while (k < st.records) {
        struct flag_body f;
        if (!read_flag(k, &f))
            return IOF_STORE_ERR_IO;
        if (!f.record.awaiting_report || declared_index(&f) < st.flag_count) {
            k++;
            continue;
        }
        f.record.awaiting_report = false;
        if (!keeps(&f.record, false)) {
            if (!drop_flag(k))
                return IOF_STORE_ERR_IO;
            continue;
        }
        if (!rewrite_flag(k, &f))
            return IOF_STORE_ERR_IO;
        k++;
    }
    return IOF_STORE_OK;
}

enum iof_store_result iof_store_boot(struct iof_boot *boot)
{
    memset(boot, 0, sizeof *boot);
    if (st.p == NULL)
        return IOF_STORE_ERR_CONFIG;
    size_t len;
    if (read_record(ID_BOOT, &len) != GOT || len != BOOT_LEN)
        return IOF_STORE_DAMAGED;
    boot->number = (uint32_t)get_be(body, 4);
    boot->first = (uint32_t)get_be(body + 4, 4);
    boot->done = body[8] != 0;
    return IOF_STORE_OK;
}

enum iof_store_result iof_store_boot_save(const struct iof_boot *boot)
{
    if (st.p == NULL)
        return IOF_STORE_ERR_CONFIG;
    put_be(body, boot->number, 4);
    put_be(body + 4, boot->first, 4);
    body[8] = boot->done ? 1 : 0;
    return write_record(ID_BOOT, BOOT_LEN) ? IOF_STORE_OK : IOF_STORE_ERR_IO;
}
