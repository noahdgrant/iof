#define IOF_CORE_
#include "iof/core.h"

#include <string.h>

#include "flag_set.h"
#include "store.h"

/* Build settings. IoF supplies no default (IOF-31, IOF-130). */
#if defined(IOF_CONTACT_LIMIT_S) && defined(IOF_CONTACT_LIMIT_NEVER)
#error "Define only one of IOF_CONTACT_LIMIT_S and IOF_CONTACT_LIMIT_NEVER"
#elif !defined(IOF_CONTACT_LIMIT_S) && !defined(IOF_CONTACT_LIMIT_NEVER)
#error "Define IOF_CONTACT_LIMIT_S, the most seconds without server contact, or IOF_CONTACT_LIMIT_NEVER"
#elif defined(IOF_CONTACT_LIMIT_S)
#if IOF_CONTACT_LIMIT_S <= 0
#error "IOF_CONTACT_LIMIT_S must be more than 0"
#elif !defined(IOF_CONTACT_SAVE_S)
#error "Define IOF_CONTACT_SAVE_S, how often in seconds powered-on time without contact is saved"
#elif IOF_CONTACT_SAVE_S <= 0
#error "IOF_CONTACT_SAVE_S must be more than 0"
#elif IOF_CONTACT_SAVE_S >= IOF_CONTACT_LIMIT_S
#error "IOF_CONTACT_SAVE_S must be shorter than IOF_CONTACT_LIMIT_S"
#endif
#endif

/* A condition on which the agent confirms a flag itself (IOF-292): for every flag, as
 * these two settings, or for one flag, as its file says (IOF_FLAG_CONFIRMS, written with
 * the flag header). IoF supplies no default. */
#if defined(IOF_CONFIRM_AFTER_S) && IOF_CONFIRM_AFTER_S <= 0
#error "IOF_CONFIRM_AFTER_S must be more than 0"
#endif
#if defined(IOF_CONFIRM_AFTER_BOOTS) && IOF_CONFIRM_AFTER_BOOTS <= 0
#error "IOF_CONFIRM_AFTER_BOOTS must be more than 0"
#endif
#if defined(IOF_CONFIRM_AFTER_S) || defined(IOF_CONFIRM_AFTER_BOOTS) || defined(IOF_FLAG_CONFIRMS)
#define IOF_CONFIRMS
#if !defined(IOF_CONFIRM_SAVE_S)
#error "Define IOF_CONFIRM_SAVE_S, how often in seconds the time a flag's condition counts is saved"
#elif IOF_CONFIRM_SAVE_S <= 0
#error "IOF_CONFIRM_SAVE_S must be more than 0"
#endif
#endif

/* Each restart flag's handler, stored by iof_init. The store is volatile so that no
 * optimiser or removal of unused sections drops it: a firmware that starts the agent
 * with a restart flag and no iof_app_restart_pending fails to link (IOF-106). */
static void (*volatile restart_pending)(enum iof_flag flag, enum iof_reason reason);

/* Revert reasons, numbered as in the report. */
#define REVERT_RESET 1
#define REVERT_FAILURE 2
#define REVERT_LOST_CONTACT 3

/* Retained memory, in 4-byte words: a tag and the ID of the flag list that wrote the
 * rest, the startup word, then one read mark per flag (design/agent.md, Crash
 * detection and read marks). A mark or startup word with any other value than its
 * patterns is unreadable. */
#define WORD_TAG 0
#define WORD_LIST 1
#define WORD_STARTUP 2
#define WORD_MARKS 3
#if IOF_RETAINED_BYTES(0) != WORD_MARKS * 4
#error "IOF_RETAINED_BYTES must match the retained memory's layout"
#endif
#define RETAINED_TAG 0x496f4631u /* "IoF1" */
#define MARK_READ 0xa5c3965au
#define MARK_UNREAD 0x5a3c69a5u
#define STARTUP_RUNNING 0x3c96a55au
#define STARTUP_DONE 0xc3695aa5u

/* What the boot before left of a flag's read mark. */
enum mark { UNREAD, READ, UNREADABLE };

/* No call to the firmware is waiting for the flag; else the reason plus one. */
#define NO_CALL 0

/* The marks of no field values, and of values that can't be told. */
#define FIELDS_NONE 0u
#define FIELDS_UNKNOWN 1u

/* What a report carries, item by item: each declared flag's state, then the full
 * report, then the outcome of the last set received, then the states of flags no
 * longer declared, which do not change while the firmware runs. */
#define ITEM_FULL IOF_FLAG_COUNT
#define ITEM_SET (IOF_FLAG_COUNT + 1)
#define ITEM_UNDECLARED (IOF_FLAG_COUNT + 2)
#define ITEMS (IOF_FLAG_COUNT + 3)
/* How the report last taken holds an item: not at all, as it is now, or as it was
 * before a change, so a delivery can't say the server has it as it is now. */
enum taken { NOT_TAKEN, TAKEN, MIXED };

static struct {
    const struct iof_platform *p;
    struct iof_set_rules rules;
    const char *version;
    /* The flags' states, as stored. */
    struct iof_flag_record records[IOF_FLAG_COUNT];
    /* The call to the firmware each flag waits for, made once the lock is released. */
    uint8_t pending[IOF_FLAG_COUNT];
    /* Powered-on seconds without server contact: counted, and as last saved. */
    uint32_t contact_s, contact_saved_s;
    /* The uptime at the start or the last tick. */
    uint32_t uptime_s;
    /* Each flag's read mark as the boot before left it. */
    uint8_t previous[IOF_FLAG_COUNT];
#ifdef IOF_CONFIRMS
    /* The seconds of each flag's condition that its record in the store holds. */
    uint32_t ran_saved_s[IOF_FLAG_COUNT];
    /* The boot before read the flag on, in the trial and under the version it is now
     * on, so that boot counts even if it ended before a tick. */
    bool read_before[IOF_FLAG_COUNT];
#endif

    /* Reports (design/protocol.md, Report). A flag's change waits in its record's
     * awaiting_report; these wait in memory, as IoF offers the set again until a
     * report shows its outcome. */
    const char *hardware_revision;
    bool full_due, set_due;
    /* A flag no longer declared has a change that waits in its record. */
    bool undeclared_due;
    /* The last set refused, while set_due, with the reason. */
    bool refused;
    uint64_t refused_number;
    uint8_t refused_reason;
    /* The field values the firmware set, which are its memory, and their mark (see
     * mark_of). Until it sets them, in each boot, no report says anything of them. */
    const struct iof_field *fields;
    size_t field_count;
    bool fields_set;
    uint32_t fields_mark;
    /* The mark IoF last took, as stored, which is FIELDS_UNKNOWN while a report that
     * says other values is out; and that of the takes of the report pending, which is
     * FIELDS_UNKNOWN when they differ in what they say. */
    uint32_t fields_delivered, fields_taken;
    bool fields_carried;
    /* The sequence number of the report pending, until it is delivered. */
    uint32_t sequence;
    /* What orders the takes under one sequence number (design/protocol.md, Over a poor
     * link): this boot's number among those that took a report, 0 when it can't be
     * told; whether it is saved; how many takes in this boot said something new; and the
     * hash of what the last one said. */
    uint32_t take_boot;
    bool take_boot_saved;
    uint16_t takes;
    uint32_t take_said;
    /* Changes to each item, and how the report last taken holds it, at which count. */
    uint32_t changes[ITEMS], taken_at[ITEMS];
    uint8_t taken[ITEMS];
    bool any_taken;
    /* iof_app_report_ready is owed, once the lock is released. */
    bool ready;

#ifdef IOF_READ_MARKS_IN_FLASH
    /* This boot's record: its number, which each mark written in it holds. */
    struct iof_boot boot;
#endif
} st;

/* The retained memory, as words. Written only by a start, and once a start succeeds by
 * reads and trials, so a read in an interrupt writes one word. */
static volatile uint32_t *retained;

/* Set once a start succeeds; until then nothing changes state. */
static volatile bool started;
/* The value each flag reads. A restart flag's changes only at a start. */
static volatile uint8_t value[IOF_FLAG_COUNT];
/* Set when a flag reads on; the next tick saves it as read since the flag turned on. */
static volatile uint8_t read_mark[IOF_FLAG_COUNT];
static const char *names[IOF_FLAG_COUNT];
#ifdef IOF_READ_MARKS_IN_FLASH
/* Set while the flag reads on, is on trial and has no mark from this boot in flash:
 * its next read writes one. */
static volatile uint8_t mark_due[IOF_FLAG_COUNT];
#endif

static bool is_on(enum iof_flag_state state)
{
    return state == IOF_STATE_TRIAL || state == IOF_STATE_CONFIRMED;
}

/* Under the lock, or during a start: item `item` changed, and the report must say so. */
static void mark(size_t item)
{
    st.changes[item]++;
    if (st.taken[item] == TAKEN)
        st.taken[item] = MIXED;
    st.ready = true;
}

/* Under the lock: whether the field values wait to be reported: IoF last took others,
 * or may have. */
static bool fields_due(void)
{
    return st.fields_set && st.fields_mark != st.fields_delivered;
}

/* Under the lock: whether anything waits to be reported. */
static bool report_due(void)
{
    bool due = st.full_due || st.set_due || st.undeclared_due || fields_due();
    for (size_t i = 0; i < IOF_FLAG_COUNT; i++)
        due = due || st.records[i].awaiting_report;
    return due;
}

/* Moves flag `i` to `state`, publishes a live flag's value, and queues the firmware
 * call when the flag turns on or off. Saves the record unless `save` is false. Under
 * the lock, or during a start, which queues no call. */
static void move(size_t i, enum iof_flag_state state, enum iof_reason reason, bool save)
{
    struct iof_flag_record *r = &st.records[i];
    bool was_on = is_on(r->state);
    r->state = state;
    r->awaiting_report = true;
    r->by_condition = false;
    r->counting = false;
    r->ran_s = 0;
    r->boots = 0;
    r->late_trial = false;
#ifdef IOF_CONFIRMS
    st.ran_saved_s[i] = 0;
#endif
    mark(i);
    if (state != IOF_STATE_REVERTED) {
        r->revert_reason = 0;
        r->revert_number = 0;
    }
    if (state == IOF_STATE_TRIAL) {
        r->read_since_on = false;
        read_mark[i] = 0;
#ifdef IOF_CONFIRMS
        /* No read of the boot before was in a trial that starts now. A restart flag's
         * mark of this boot may be of the trial before. */
        if (!started)
            st.read_before[i] = false;
        r->late_trial = started && iof_flag_table[i].kind == IOF_RESTART;
#endif
#ifdef IOF_READ_MARKS_IN_FLASH
        /* As in retained memory below: a live flag's new trial counts only reads from
         * now, and a restart flag's only reads of this boot. */
        if (iof_flag_table[i].kind == IOF_LIVE || r->read_boot != st.boot.number)
            r->read_boot = 0;
#endif
    }
    if (save)
        (void)iof_store_flag_write(i, r);
    if (!started)
        return;
    bool live = iof_flag_table[i].kind == IOF_LIVE;
#ifdef IOF_READ_MARKS_IN_FLASH
    /* Before a live flag's value turns on, so that its first read finds the mark due. */
    mark_due[i] = (live ? is_on(state) : value[i] != 0) && state == IOF_STATE_TRIAL &&
                  r->read_boot != st.boot.number;
#endif
    if (was_on == is_on(state))
        return;
    if (live) {
        /* A crash reverts a live flag only for reads since its value last turned on. A
         * restart flag's value holds for the boot, so a read of it still counts. */
        if (is_on(state))
            retained[WORD_MARKS + i] = MARK_UNREAD;
        value[i] = is_on(state);
    }
    st.pending[i] = (uint8_t)(reason + 1);
}

/* Brings flag `i` in line with `set`, or with no set (design/protocol.md, Flag states). A
 * record that fails to save is put right by the next start, which applies the held
 * set again. */
static void apply(size_t i, const struct iof_set *set)
{
    struct iof_set_flag f;
    if (set == NULL || !iof_set_flag_find(set, names[i], st.version, &f))
        memset(&f, 0, sizeof f);
    bool wanted = f.listed && !f.disabled && f.in_limits;
    enum iof_reason reason = f.disabled ? IOF_REASON_DISABLE : IOF_REASON_CHANGE;
    enum iof_flag_state state = st.records[i].state;
    if (state == IOF_STATE_REVERTED) {
        if (f.has_retry && f.retry == st.records[i].revert_number)
            move(i, wanted ? IOF_STATE_TRIAL : IOF_STATE_OFF, reason, true);
    } else if (is_on(state) && !wanted) {
        move(i, IOF_STATE_OFF, reason, true);
    } else if (state == IOF_STATE_OFF && wanted) {
        move(i, IOF_STATE_TRIAL, reason, true);
    }
}

/* Makes each queued call to the firmware, outside the lock, so that it may call the
 * agent; a call it causes is made before this returns. */
static void call_firmware(void)
{
    for (size_t i = 0; i < IOF_FLAG_COUNT; i++) {
        st.p->lock(st.p->ctx);
        uint8_t call = st.pending[i];
        st.pending[i] = NO_CALL;
        st.p->unlock(st.p->ctx);
        if (call == NO_CALL)
            continue;
        enum iof_reason reason = (enum iof_reason)(call - 1);
        if (iof_flag_table[i].kind == IOF_LIVE)
            iof_app_flag_changed((enum iof_flag)i, reason);
        else
            restart_pending((enum iof_flag)i, reason);
    }
    st.p->lock(st.p->ctx);
    bool ready = st.ready;
    st.ready = false;
    st.p->unlock(st.p->ctx);
    if (ready)
        iof_app_report_ready();
}

/* Whether each declared flag has an identifier of its own, so that a set can tell them
 * apart (IOF-253). A folder of flag files is refused at the build; a header written by
 * hand is refused here. */
static bool identifiers_unique(void)
{
    for (size_t i = 1; i < IOF_FLAG_COUNT; i++)
        for (size_t j = 0; j < i; j++)
            if (iof_flag_id(iof_flag_table[i].name) == iof_flag_id(iof_flag_table[j].name))
                return false;
    return true;
}

static bool config_valid(const struct iof_config *c)
{
    return c != NULL && iof_platform_valid(c->platform) && c->device_id != NULL &&
           c->firmware_version != NULL && c->hardware_revision != NULL && c->keys != NULL && c->key_count > 0 &&
           (uintptr_t)c->platform->retained % sizeof(uint32_t) == 0 &&
           c->platform->retained_len >= IOF_RETAINED_BYTES(IOF_FLAG_COUNT);
}

/* The ID of the declared flag list: FNV-1a over each name and its terminating zero, so
 * marks written under another list, as after the bootloader returns to an older image,
 * are unreadable. */
static uint32_t list_id(void)
{
    uint32_t h = 0x811c9dc5u;
    for (size_t i = 0; i < IOF_FLAG_COUNT; i++) {
        const char *c = names[i];
        do
            h = (h ^ (uint8_t)*c) * 0x01000193u;
        while (*c++ != '\0');
    }
    return h;
}

/* Startup step 1 (design/agent.md, Startup): keeps what the boot before left in
 * retained memory, then marks this start as in progress. Returns whether the boot
 * before was itself still starting.
 * Marks matter only to a crash not yet handled, which `crashed` says: without one they
 * are cleared at once, so a start that does not finish passes on no read from a boot
 * that ended well. With one, they are kept until it is handled. A list that is not this
 * one leaves every mark unreadable, here and, should this start not finish, at the next. */
static bool read_previous_boot(bool crashed)
{
    uint32_t id = list_id();
    bool ours = retained[WORD_TAG] == RETAINED_TAG && retained[WORD_LIST] == id;
    for (size_t i = 0; i < IOF_FLAG_COUNT; i++) {
        uint32_t m = retained[WORD_MARKS + i];
        st.previous[i] = !crashed ? UNREAD : !ours ? UNREADABLE : m == MARK_READ ? READ
                                           : m == MARK_UNREAD ? UNREAD : UNREADABLE;
#if defined(IOF_CONFIRMS) && !defined(IOF_READ_MARKS_IN_FLASH)
        st.read_before[i] = !crashed && ours && m == MARK_READ;
#endif
        if (!crashed)
            retained[WORD_MARKS + i] = MARK_UNREAD;
        else if (!ours)
            retained[WORD_MARKS + i] = 0;
    }
    bool starting = ours && retained[WORD_STARTUP] != STARTUP_DONE;
    retained[WORD_TAG] = RETAINED_TAG;
    retained[WORD_LIST] = id;
    retained[WORD_STARTUP] = STARTUP_RUNNING;
    return starting;
}

#ifdef IOF_READ_MARKS_IN_FLASH
/* Startup step 2 with read marks in flash (design/agent.md, Startup), once the store
 * is loaded and only after a crash: each flag's mark counts when it was written in a
 * boot from `ended.first` to `ended.number`, the boot that ended. Older marks are
 * ignored. If that boot can't be told, every mark is unreadable. */
static void read_flash_marks(bool boot_known, const struct iof_boot *ended)
{
    for (size_t i = 0; i < IOF_FLAG_COUNT; i++) {
        uint32_t b = st.records[i].read_boot;
        st.previous[i] = !boot_known                                 ? UNREADABLE
                         : b >= ended->first && b <= ended->number ? READ
                                                                     : UNREAD;
    }
}
#endif

/* Under the lock, or during a start: confirms flag `i`, on trial, saying whether its
 * condition did. A record that can't be saved leaves the flag on trial. */
static void confirm(size_t i, bool by_condition)
{
    struct iof_flag_record confirmed = st.records[i];
    confirmed.state = IOF_STATE_CONFIRMED;
    confirmed.awaiting_report = true;
    confirmed.by_condition = by_condition;
    confirmed.counting = false;
    confirmed.ran_s = 0;
    confirmed.boots = 0;
    if (iof_store_flag_write(i, &confirmed) != IOF_STORE_OK)
        return;
    st.records[i] = confirmed;
    mark(i);
#ifdef IOF_READ_MARKS_IN_FLASH
    mark_due[i] = 0;
#endif
}

#ifdef IOF_CONFIRMS
/* What a flag's condition asks; 0 asks nothing. */
struct condition {
    uint32_t after_s, after_boots;
};

#ifdef IOF_FLAG_CONFIRMS
#define OWN_CONDITION_(id, seconds, boots) [IOF_FLAG_##id] = {seconds, boots},
static const struct condition own_conditions[IOF_FLAG_COUNT] = {
    IOF_FLAG_CONFIRMS(OWN_CONDITION_)};
#endif

/* Flag `i`'s condition: its own when it has one, which wins whole over that of every
 * flag. */
static struct condition condition_of(size_t i)
{
#ifdef IOF_FLAG_CONFIRMS
    if (own_conditions[i].after_s != 0 || own_conditions[i].after_boots != 0)
        return own_conditions[i];
#else
    (void)i;
#endif
    struct condition all = {0, 0};
#ifdef IOF_CONFIRM_AFTER_S
    all.after_s = IOF_CONFIRM_AFTER_S;
#endif
#ifdef IOF_CONFIRM_AFTER_BOOTS
    all.after_boots = IOF_CONFIRM_AFTER_BOOTS;
#endif
    return all;
}

/* Whether the condition `c` holds for what `r` has counted. Nothing holds for a flag
 * that never read on: its new behaviour never ran. */
static bool holds(const struct condition *c, const struct iof_flag_record *r)
{
    return r->counting && (c->after_s != 0 || c->after_boots != 0) && r->ran_s >= c->after_s &&
           r->boots >= c->after_boots;
}

/* Startup, once the held set has applied: the boot before counts for each flag it ran
 * in, if it ended with no crash and was not still starting, and a crash starts the count
 * of boots again. It ran in a flag if a tick found it read, or if it left a mark of a
 * read. A flag whose condition then holds is confirmed. */
static void count_boot(bool crashed, bool previous_starting)
{
    for (size_t i = 0; i < IOF_FLAG_COUNT; i++) {
        struct condition c = condition_of(i);
        struct iof_flag_record counted = st.records[i];
        st.ran_saved_s[i] = counted.ran_s;
        bool counts_boots = counted.state == IOF_STATE_TRIAL && c.after_boots != 0;
        counted.late_trial = false;
        if (counts_boots && crashed) {
            counted.boots = 0;
        } else if (counts_boots && !previous_starting &&
                   (counted.counting || (st.read_before[i] && !st.records[i].late_trial))) {
            counted.counting = true;
            if (counted.boots < UINT32_MAX)
                counted.boots++;
        }
        if ((counted.boots != st.records[i].boots || counted.counting != st.records[i].counting ||
             counted.late_trial != st.records[i].late_trial) &&
            iof_store_flag_write(i, &counted) == IOF_STORE_OK)
            st.records[i] = counted;
        if (counts_boots && holds(&c, &st.records[i]))
            confirm(i, true);
    }
}

/* Under the lock, at a tick `passed` seconds after the one before: adds them to flag
 * `i`'s time, if it is on trial and counting, or starts counting once it has read on.
 * The time is saved every IOF_CONFIRM_SAVE_S, so less than that is lost at a restart. */
static void count_tick(size_t i, uint32_t passed)
{
    struct condition c = condition_of(i);
    struct iof_flag_record *r = &st.records[i];
    /* A restart flag that reads off waits for its restart. */
    if (r->state != IOF_STATE_TRIAL || !value[i] || (c.after_s == 0 && c.after_boots == 0))
        return;
    bool starts = !r->counting;
    if (starts && !read_mark[i])
        return;
    struct iof_flag_record counted = *r;
    counted.counting = true;
    if (!starts && c.after_s != 0)
        counted.ran_s = passed > UINT32_MAX - r->ran_s ? UINT32_MAX : r->ran_s + passed;
    if (holds(&c, &counted)) {
        r->ran_s = counted.ran_s; /* kept should the confirmation not save */
        confirm(i, true);
    } else if (starts || counted.ran_s - st.ran_saved_s[i] >= IOF_CONFIRM_SAVE_S) {
        if (iof_store_flag_write(i, &counted) == IOF_STORE_OK) {
            *r = counted;
            st.ran_saved_s[i] = counted.ran_s;
        } else if (!starts) {
            r->ran_s = counted.ran_s; /* saved at a later tick */
        }
    } else {
        *r = counted;
    }
}
#endif

/* Startup step 3 (design/agent.md, Startup), after a crash: reverts each flag that
 * was on trial in the boot that crashed and was read as on then (IOF-25). If any mark
 * can't be read, none is trusted and every flag on trial reverts (IOF-133). It comes
 * before step 4, so a flag confirmed then is still confirmed and stays (IOF-27).
 * Returns false if a revert could not be saved. */
static bool revert_after_crash(void)
{
    bool trust_marks = true;
    for (size_t i = 0; i < IOF_FLAG_COUNT; i++)
        if (st.previous[i] == UNREADABLE)
            trust_marks = false;
    for (size_t i = 0; i < IOF_FLAG_COUNT; i++) {
        struct iof_flag_record *r = &st.records[i];
        if (r->state != IOF_STATE_TRIAL || (trust_marks && st.previous[i] == UNREAD))
            continue;
        uint32_t number;
        if (iof_store_next_revert(&number) != IOF_STORE_OK)
            return false;
        move(i, IOF_STATE_REVERTED, IOF_REASON_REVERT, false);
        r->revert_reason = REVERT_RESET;
        r->revert_number = number;
        if (iof_store_flag_write(i, r) != IOF_STORE_OK)
            return false;
    }
    return true;
}

int iof_init(const struct iof_config *config)
{
    for (int i = 0; i < IOF_FLAG_COUNT; i++) {
        if (iof_flag_table[i].kind == IOF_RESTART)
            restart_pending = iof_flag_table[i].restart_pending;
        names[i] = iof_flag_table[i].name;
        value[i] = 0;
        read_mark[i] = 0;
#ifdef IOF_READ_MARKS_IN_FLASH
        mark_due[i] = 0;
#endif
    }
    started = false;
    memset(&st, 0, sizeof st);
    if (!config_valid(config) || !identifiers_unique())
        return IOF_ERR_CONFIG;
    st.p = config->platform;
    st.version = config->firmware_version;
    st.rules.device_id = config->device_id;
    st.rules.keys = config->keys;
    st.rules.key_count = config->key_count;
    st.hardware_revision = config->hardware_revision;
    retained = st.p->retained;

    /* The startup sequence (design/agent.md, Startup). Every flag reads off until it
     * ends. Step 1. The crash test is asked here, and acted on at step 3, because only
     * an unhandled crash keeps the marks; asking changes nothing until reset_handled. */
    bool crashed = st.p->reset_was_crash(st.p->ctx);
    bool previous_starting = read_previous_boot(crashed);

    /* Step 2. */
    bool conditions = false;
#ifdef IOF_CONFIRMS
    for (size_t i = 0; i < IOF_FLAG_COUNT; i++) {
        struct condition c = condition_of(i);
        conditions = conditions || c.after_s != 0 || c.after_boots != 0;
    }
#endif
    struct iof_store_config store = {st.p,  &st.rules,      st.version,
                                     names, IOF_FLAG_COUNT, conditions};
    struct iof_held held;
    enum iof_store_result loaded = iof_store_start(&store, st.records, &held);
    if (loaded == IOF_STORE_ERR_CONFIG)
        return IOF_ERR_CONFIG;
    if (loaded == IOF_STORE_ERR_IO)
        return IOF_ERR_STORE;
    st.rules.holds_set = held.holds_set;
    st.rules.held_number = held.set.number;
    st.full_due = held.full_report;
    st.undeclared_due = held.undeclared;
    st.sequence = held.sequence;
    /* A damaged number, UINT32_MAX, gives 0 for this boot, which is then saved. */
    st.take_boot = held.take_boot + 1;
    st.fields_delivered = held.fields;
    /* Only powered-on time counts: from what was saved, and from this start's uptime. */
    st.contact_s = st.contact_saved_s = held.contact_s;
    st.uptime_s = st.p->uptime_s(st.p->ctx);
#ifdef IOF_READ_MARKS_IN_FLASH
    /* This boot's number, one higher, saved as starting before any crash is handled,
     * with the first boot whose marks count should it crash: the boot that crashed,
     * until handled, or one before whose start did not finish carries its own. A crash
     * of a start that did not finish publishes every flag off, as the startup word does
     * in retained memory, which a watchdog reset may clear. Marks are not erased: those
     * of older boots are ignored. A number that can't be saved fails the start, as
     * marks written under it would not be found. When the boot that ended can't be
     * told, numbers start again; an old mark that matches one then can only revert a
     * flag. */
    struct iof_boot ended;
    bool boot_known = iof_store_boot(&ended) == IOF_STORE_OK;
    if (crashed)
        read_flash_marks(boot_known, &ended);
    previous_starting = previous_starting || !boot_known || !ended.done;
    st.boot.number = boot_known ? ended.number + 1 : 1;
    st.boot.first = !crashed || !boot_known ? st.boot.number
                    : ended.done             ? ended.number
                                             : ended.first;
    st.boot.done = false;
#ifdef IOF_CONFIRMS
    /* A mark in flash outlasts a power cut, so it tells of the boot that read it. */
    for (size_t i = 0; i < IOF_FLAG_COUNT; i++)
        st.read_before[i] = !crashed && boot_known && st.records[i].read_boot == ended.number;
#endif
    if (iof_store_boot_save(&st.boot) != IOF_STORE_OK)
        return IOF_ERR_STORE;
#endif

    /* Step 3. A revert that can't be saved fails the start, and leaves the marks and
     * the crash for the next. */
    if (crashed) {
        if (!revert_after_crash())
            return IOF_ERR_STORE;
        st.p->reset_handled(st.p->ctx);
        /* The crash is handled, so its marks no longer count, even if this start does
         * not finish. */
        for (size_t i = 0; i < IOF_FLAG_COUNT; i++)
            retained[WORD_MARKS + i] = MARK_UNREAD;
    }

    /* Step 4 (IOF-29). */
    bool updated[IOF_FLAG_COUNT] = {false};
    if (iof_store_new_version(st.records, updated) != IOF_STORE_OK)
        return IOF_ERR_STORE;
#ifdef IOF_CONFIRMS
    for (size_t i = 0; i < IOF_FLAG_COUNT; i++)
        if (updated[i])
            st.read_before[i] = false;
#endif

    /* Step 5. The held set applies again, under the version now running, so version
     * limits hold with no server contact (IOF-80) and a cut apply is finished. */
    for (size_t i = 0; i < IOF_FLAG_COUNT; i++)
        apply(i, held.holds_set ? &held.set : NULL);
#ifdef IOF_CONFIRMS
    count_boot(crashed, previous_starting);
#endif

    /* Step 6, and step 5's publishing: reads return off until step 6 completes, so the
     * values are published after it and no read of this boot is lost to the clearing.
     * A crash during the last start publishes every flag as off for this boot, so a
     * fault in applying flags can't restart the device forever. A read may write its
     * mark once the values are published, so they are published under the lock, which
     * that read waits for until the start's last store write is done. */
    for (size_t i = 0; i < IOF_FLAG_COUNT; i++)
        retained[WORD_MARKS + i] = MARK_UNREAD;
    retained[WORD_STARTUP] = STARTUP_DONE;
    st.p->lock(st.p->ctx);
    bool all_off = crashed && previous_starting;
    for (size_t i = 0; i < IOF_FLAG_COUNT; i++) {
        bool on = !all_off && is_on(st.records[i].state);
#ifdef IOF_READ_MARKS_IN_FLASH
        mark_due[i] = on && st.records[i].state == IOF_STATE_TRIAL;
#endif
        value[i] = on;
    }
#ifdef IOF_READ_MARKS_IN_FLASH
    /* The start is done, once flags are published. Should this write fail, a crash in
     * this boot is taken as one during startup: every flag reads off for the next. */
    st.boot.first = st.boot.number;
    st.boot.done = true;
    (void)iof_store_boot_save(&st.boot);
#endif
    st.p->unlock(st.p->ctx);
    started = true;
    st.ready = false;
    if (report_due())
        iof_app_report_ready();
    return 0;
}

#ifdef IOF_READ_MARKS_IN_FLASH
/* The first read of flag `flag` on trial in a boot writes its mark to flash, in its
 * record, under the lock, so the read may block. False, having written nothing, when
 * the read runs in an interrupt or the write fails: the read then returns off, so no
 * crash follows a read that went unrecorded (design/agent.md, Crash detection and read marks). */
static bool write_mark(enum iof_flag flag)
{
    if (st.p->in_interrupt(st.p->ctx))
        return false;
    st.p->lock(st.p->ctx);
    bool written = !mark_due[flag];
    if (!written) {
        struct iof_flag_record marked = st.records[flag];
        marked.read_boot = st.boot.number;
        written = iof_store_flag_write(flag, &marked) == IOF_STORE_OK;
        if (written) {
            st.records[flag] = marked;
            mark_due[flag] = 0;
        }
    }
    st.p->unlock(st.p->ctx);
    return written;
}
#endif

bool iof_flag_is_on(enum iof_flag flag)
{
    if ((unsigned)flag >= IOF_FLAG_COUNT || value[flag] == 0)
        return false;
#ifdef IOF_READ_MARKS_IN_FLASH
    if (mark_due[flag] && !write_mark(flag))
        return false;
#endif
    read_mark[flag] = 1;
    /* A read is marked only when it returns on (design/agent.md, Crash detection). */
    retained[WORD_MARKS + flag] = MARK_READ;
    return true;
}

/* Under the lock: whether the firmware may give its verdict on flag `flag`. */
static bool on_trial(enum iof_flag flag)
{
    return started && (unsigned)flag < IOF_FLAG_COUNT &&
           st.records[flag].state == IOF_STATE_TRIAL;
}

void iof_flag_confirm(enum iof_flag flag)
{
    if (!started)
        return;
    st.p->lock(st.p->ctx);
    /* A restart flag that reads off waits for its restart: its new behaviour never ran. */
    if (on_trial(flag) && value[flag])
        confirm(flag, false);
    st.p->unlock(st.p->ctx);
    call_firmware();
}

/* Under the lock: reverts flag `i`, on trial, for `why`. Off is the safe state: the
 * flag reverts now even if it can't be saved, and its record is saved only with a
 * revert number that was. */
static void revert(size_t i, uint8_t why)
{
    uint32_t number;
    bool saved = iof_store_next_revert(&number) == IOF_STORE_OK;
    move(i, IOF_STATE_REVERTED, IOF_REASON_REVERT, false);
    st.records[i].revert_reason = why;
    st.records[i].revert_number = number;
    if (saved)
        (void)iof_store_flag_write(i, &st.records[i]);
}

void iof_flag_fail(enum iof_flag flag)
{
    if (!started)
        return;
    st.p->lock(st.p->ctx);
    if (on_trial(flag))
        revert(flag, REVERT_FAILURE);
    st.p->unlock(st.p->ctx);
    call_firmware();
}

/* Whether each field has a name and a value, and no name comes twice. */
static bool fields_valid(const struct iof_field *fields, size_t count)
{
    if (count > 0 && fields == NULL)
        return false;
    for (size_t i = 0; i < count; i++) {
        if (fields[i].name == NULL || fields[i].value == NULL)
            return false;
        for (size_t j = 0; j < i; j++)
            if (strcmp(fields[i].name, fields[j].name) == 0)
                return false;
    }
    return true;
}

/* A mark that tells one set of values from another, whatever their order: the sum of
 * each field's 32-bit FNV-1a hash of its name, a zero byte and its value. */
static uint32_t mark_of(const struct iof_field *fields, size_t count)
{
    if (count == 0)
        return FIELDS_NONE;
    uint32_t sum = 0;
    for (size_t i = 0; i < count; i++) {
        uint32_t hash = 0x811c9dc5u;
        const char *parts[] = {fields[i].name, fields[i].value};
        for (size_t part = 0; part < 2; part++) {
            const char *c = parts[part];
            do
                hash = (hash ^ (uint8_t)*c) * 0x01000193u;
            while (*c++ != '\0');
        }
        sum += hash;
    }
    return sum > FIELDS_UNKNOWN ? sum : sum + 2;
}

int iof_set_fields(const struct iof_field *fields, size_t count)
{
    if (!started || !fields_valid(fields, count))
        return IOF_ERR_CONFIG;
    uint32_t values = mark_of(fields, count);
    st.p->lock(st.p->ctx);
    bool changed = !st.fields_set || values != st.fields_mark;
    st.fields = fields;
    st.field_count = count;
    st.fields_set = true;
    st.fields_mark = values;
    st.ready = st.ready || (changed && fields_due());
    st.p->unlock(st.p->ctx);
    call_firmware();
    return 0;
}

#ifdef IOF_CONTACT_LIMIT_S
/* Under the lock: saves the count when IOF_CONTACT_SAVE_S seconds have passed since
 * the last save, or when contact lowered it, as after a save that failed. */
static void save_count(void)
{
    if (st.contact_s >= st.contact_saved_s &&
        st.contact_s - st.contact_saved_s < IOF_CONTACT_SAVE_S)
        return;
    if (iof_store_contact_save(st.contact_s) == IOF_STORE_OK)
        st.contact_saved_s = st.contact_s;
}
#endif

void iof_core_tick(void)
{
#if defined(IOF_CONTACT_LIMIT_S) || defined(IOF_CONFIRMS)
    if (!started)
        return;
    st.p->lock(st.p->ctx);
    uint32_t now = st.p->uptime_s(st.p->ctx);
    uint32_t passed = now - st.uptime_s;
    st.uptime_s = now;
#ifdef IOF_CONTACT_LIMIT_S
    st.contact_s += passed;
    save_count();
#endif
    for (size_t i = 0; i < IOF_FLAG_COUNT; i++) {
#ifdef IOF_CONTACT_LIMIT_S
        struct iof_flag_record *r = &st.records[i];
        if (r->state != IOF_STATE_TRIAL)
            continue;
        if (read_mark[i] && !r->read_since_on) {
            struct iof_flag_record read = *r;
            read.read_since_on = true;
            if (iof_store_flag_write(i, &read) == IOF_STORE_OK)
                *r = read;
        }
        if (st.contact_s > IOF_CONTACT_LIMIT_S && (r->read_since_on || read_mark[i]))
            revert(i, REVERT_LOST_CONTACT);
#endif
#ifdef IOF_CONFIRMS
        /* After lost contact: a condition replaces the confirm call and no other
         * safety (IOF-293). */
        count_tick(i, passed);
#endif
    }
    st.p->unlock(st.p->ctx);
    call_firmware();
#endif
}

void iof_core_contact(void)
{
#ifdef IOF_CONTACT_LIMIT_S
    if (!started)
        return;
    st.p->lock(st.p->ctx);
    st.contact_s = 0;
    if (st.contact_saved_s != 0)
        save_count();
    st.p->unlock(st.p->ctx);
#endif
}

int iof_core_receive(const uint8_t *message, size_t len)
{
    if (!started)
        return IOF_ERR_CONFIG;
    st.p->lock(st.p->ctx);
    struct iof_set_rules rules = st.rules;
    rules.storage = iof_store_set_max();
    struct iof_set set;
    int result = (int)iof_set_check(st.p, &rules, message, len, &set);
    /* A request for a full report is saved before the set it came in, so no power cut
     * leaves the set held with the request lost; a cut between the two costs at most an
     * extra full report. A request that can't be saved fails the receive, even of the
     * set already held, so the set is not reported held and IoF offers it again. */
    if (result == IOF_SET_ACCEPTED && set.full_report &&
        iof_store_full_report_due() != IOF_STORE_OK)
        result = IOF_ERR_STORE;
    if (result == IOF_SET_ACCEPTED && !(st.rules.holds_set && set.number == st.rules.held_number)) {
        if (iof_store_save_set(message, len, set.number) != IOF_STORE_OK) {
            result = IOF_ERR_STORE;
        } else {
            st.rules.holds_set = true;
            st.rules.held_number = set.number;
            for (size_t i = 0; i < IOF_FLAG_COUNT; i++)
                apply(i, &set);
        }
    }
    /* Each set received is reported: the number held after it, a refusal and its
     * reason, so IoF stops offering it, even the set already held (IOF-114). */
    if (result != IOF_ERR_STORE) {
        st.set_due = true;
        mark(ITEM_SET);
    }
    if (result > 0) {
        st.refused = true;
        st.refused_number = set.number;
        st.refused_reason = (uint8_t)result;
    } else if (result == IOF_SET_ACCEPTED) {
        /* The report now says the set is held, and no longer that one was refused. */
        st.refused = false;
        if (set.full_report) {
            st.full_due = true;
            mark(ITEM_FULL);
        }
    }
    st.p->unlock(st.p->ctx);
    call_firmware();
    return result;
}

/* Writes CBOR into a buffer, counting past its end so that a report too large is seen. */
struct writer {
    uint8_t *buf;
    size_t cap, len;
};

/* A CBOR head of the given major type and argument, as short as it can be. */
static void put_head(struct writer *w, uint8_t major, uint64_t arg)
{
    uint8_t head[9];
    size_t n = 1;
    size_t bytes = arg < 24 ? 0 : arg <= 0xff ? 1 : arg <= 0xffff ? 2 : arg <= 0xffffffffu ? 4 : 8;
    uint8_t info = bytes == 0 ? (uint8_t)arg : bytes == 1 ? 24 : bytes == 2 ? 25 : bytes == 4 ? 26 : 27;
    head[0] = (uint8_t)(major << 5) | info;
    for (size_t i = 0; i < bytes; i++)
        head[n++] = (uint8_t)(arg >> (8 * (bytes - 1 - i)));
    if (w->len + n <= w->cap)
        memcpy(w->buf + w->len, head, n);
    w->len += n;
}

static void put_uint(struct writer *w, uint64_t value)
{
    put_head(w, 0, value);
}

static void put_text_n(struct writer *w, const uint8_t *text, size_t n)
{
    put_head(w, 3, n);
    if (w->len + n <= w->cap)
        memcpy(w->buf + w->len, text, n);
    w->len += n;
}

static void put_text(struct writer *w, const char *text)
{
    put_text_n(w, (const uint8_t *)text, strlen(text));
}

static void put_bool(struct writer *w, bool value)
{
    put_head(w, 7, value ? 21 : 20);
}

/* A flag's state = {0: name, 1: state, ? 2: true, ? 3: reason, ? 4: revert number,
 * ? 5: true}. */
static void put_state(struct writer *w, const uint8_t *name, size_t name_len,
                      const struct iof_flag_record *r, bool waiting)
{
    bool reverted = r->state == IOF_STATE_REVERTED;
    bool by_condition = r->state == IOF_STATE_CONFIRMED && r->by_condition;
    put_head(w, 5, 2 + waiting + 2 * reverted + by_condition);
    put_uint(w, 0);
    put_text_n(w, name, name_len);
    put_uint(w, 1);
    put_uint(w, r->state);
    if (waiting) {
        put_uint(w, 2);
        put_bool(w, true);
    }
    if (reverted) {
        put_uint(w, 3);
        put_uint(w, r->revert_reason);
        put_uint(w, 4);
        put_uint(w, r->revert_number);
    }
    if (by_condition) {
        put_uint(w, 5);
        put_bool(w, true);
    }
}

/* Under the lock: whether declared flag `i` waits for a restart: its value, which for
 * a restart flag holds for the boot, is not what its state says (IOF-88). */
static bool waits_for_restart(size_t i)
{
    return iof_flag_table[i].kind == IOF_RESTART && (value[i] != 0) != is_on(st.records[i].state);
}

/* Under the lock: declared flag `i`'s state. */
static void put_declared(struct writer *w, size_t i)
{
    put_state(w, (const uint8_t *)names[i], strlen(names[i]), &st.records[i], waits_for_restart(i));
}

/* Under the lock: counts the states of flags no longer declared whose change waits,
 * and writes them to `w` unless it is NULL. False if the store can't be read. */
static bool put_undeclared(struct writer *w, size_t *count)
{
    *count = 0;
    if (!st.undeclared_due)
        return true;
    size_t k = 0;
    struct iof_undeclared u;
    bool found;
    while (iof_store_undeclared_next(&k, &u, &found) == IOF_STORE_OK) {
        if (!found)
            return true;
        if (w != NULL)
            put_state(w, u.name, u.name_len, &u.record, false);
        (*count)++;
    }
    return false;
}

/* Under the lock: the report in protocol/iof.cddl. A full report lists every declared
 * flag; otherwise the flags whose change waits. Either lists each flag no longer
 * declared whose change waits. False if the store can't be read. */
static bool put_report(struct writer *w)
{
    bool full = st.full_due;
    size_t states = 0;
    if (!put_undeclared(NULL, &states))
        return false;
    for (size_t i = 0; i < IOF_FLAG_COUNT; i++)
        states += full || st.records[i].awaiting_report;
    bool keys = full || (st.refused && st.refused_reason == IOF_SET_REFUSED_SIGNATURE);
    /* A full report with no field values says there are none, so it leaves them out. */
    bool values = fields_due() || (full && st.fields_set && st.field_count > 0);
    bool take = st.take_boot != 0;
    put_head(w, 5, 3 + st.rules.holds_set + full + (states > 0) + st.refused + keys + values +
                       take);
    put_uint(w, 0);
    put_head(w, 4, 2);
    /* The protocol version this agent speaks: [2, 1], which reads range ends of any
     * number of numbers. */
    put_uint(w, 2);
    put_uint(w, 1);
    put_uint(w, 1);
    put_text(w, st.rules.device_id);
    put_uint(w, 2);
    put_uint(w, st.sequence);
    if (st.rules.holds_set) {
        put_uint(w, 3);
        put_uint(w, st.rules.held_number);
    }
    if (full) {
        put_uint(w, 4);
        put_head(w, 5, 3);
        put_uint(w, 0);
        put_text(w, st.version);
        put_uint(w, 1);
        put_text(w, st.hardware_revision);
        put_uint(w, 2);
        put_head(w, 4, IOF_FLAG_COUNT);
        for (size_t i = 0; i < IOF_FLAG_COUNT; i++) {
            put_head(w, 4, 2);
            put_text(w, names[i]);
            put_bool(w, iof_flag_table[i].kind == IOF_RESTART);
        }
    }
    if (states > 0) {
        put_uint(w, 5);
        put_head(w, 4, states);
        for (size_t i = 0; i < IOF_FLAG_COUNT; i++)
            if (full || st.records[i].awaiting_report)
                put_declared(w, i);
        size_t undeclared;
        if (!put_undeclared(w, &undeclared))
            return false;
    }
    if (st.refused) {
        put_uint(w, 6);
        put_head(w, 4, 2);
        put_uint(w, st.refused_number);
        put_uint(w, st.refused_reason);
    }
    if (keys) {
        put_uint(w, 7);
        put_head(w, 4, st.rules.key_count);
        for (size_t k = 0; k < st.rules.key_count; k++)
            put_uint(w, st.rules.keys[k].id);
    }
    if (values) {
        put_uint(w, 8);
        put_head(w, 5, st.field_count);
        for (size_t i = 0; i < st.field_count; i++) {
            put_text(w, st.fields[i].name);
            put_text(w, st.fields[i].value);
        }
    }
    return true;
}

/* Under the lock: appends the take number, key 9, which put_report counted, to the
 * report written: one higher than the last take's when this one says something else
 * (design/protocol.md, Over a poor link). A report that did not fit is only measured. */
static void put_take(struct writer *w)
{
    if (st.take_boot == 0)
        return;
    uint32_t said = 0x811c9dc5u; /* FNV-1a */
    for (size_t i = 0; i < w->len && i < w->cap; i++)
        said = (said ^ w->buf[i]) * 0x01000193u;
    uint16_t takes = st.takes;
    if (takes == 0 || (said != st.take_said && takes < UINT16_MAX))
        takes++;
    put_uint(w, 9);
    put_uint(w, (uint64_t)st.take_boot << 16 | takes);
    if (w->len <= w->cap) {
        st.takes = takes;
        st.take_said = said;
    }
}

/* Under the lock: whether item `item` waits to be reported. */
static bool item_due(size_t item)
{
    return item == ITEM_FULL         ? st.full_due
           : item == ITEM_SET        ? st.set_due
           : item == ITEM_UNDECLARED ? st.undeclared_due
                                     : st.records[item].awaiting_report;
}

int iof_core_report_take(uint8_t *buf, size_t cap, size_t *len, uint32_t *sequence)
{
    if (!started)
        return IOF_ERR_CONFIG;
    st.p->lock(st.p->ctx);
    int result = IOF_ERR_NO_REPORT;
    struct writer w = {buf, cap, 0};
    bool says_fields = st.full_due || fields_due();
    if (report_due()) {
        if (!put_report(&w)) {
            result = IOF_ERR_STORE;
        } else {
            put_take(&w);
            result = w.len <= cap ? 0 : IOF_ERR_TOO_SMALL;
        }
    }
    /* A full report says there are none until the firmware sets them. */
    uint32_t said = st.fields_set ? st.fields_mark : FIELDS_NONE;
    bool differs = says_fields && said != st.fields_delivered;
    /* IoF may take what a report says though no delivery says so, as when the device
     * restarts first: that is saved before the report leaves. */
    if (result == 0 && differs && st.fields_delivered != FIELDS_UNKNOWN) {
        if (iof_store_fields_delivered(FIELDS_UNKNOWN) == IOF_STORE_OK)
            st.fields_delivered = FIELDS_UNKNOWN;
        else
            result = IOF_ERR_STORE;
    }
    /* A boot's number is saved before its first report leaves, so that every later
     * boot takes under a higher one. */
    if (result == 0 && !st.take_boot_saved) {
        if (iof_store_take_boot(st.take_boot) == IOF_STORE_OK)
            st.take_boot_saved = true;
        else
            result = IOF_ERR_STORE;
    }
    if (result == 0) {
        *len = w.len;
        *sequence = st.sequence;
        bool retake = st.any_taken;
        /* An item that an earlier take under this sequence number left out is mixed too:
         * the delivery may be of that take. */
        for (size_t item = 0; item < ITEMS; item++) {
            if (!item_due(item))
                continue;
            if (st.taken[item] == NOT_TAKEN && !st.any_taken) {
                st.taken[item] = TAKEN;
                st.taken_at[item] = st.changes[item];
            } else if (st.taken[item] == NOT_TAKEN || st.taken_at[item] != st.changes[item]) {
                st.taken[item] = MIXED;
            }
        }
        st.any_taken = true;
        if (says_fields) {
            /* An earlier take that said nothing of them may be the one delivered. */
            bool mixed = st.fields_carried ? st.fields_taken != said : retake && differs;
            st.fields_taken = mixed ? FIELDS_UNKNOWN : said;
            st.fields_carried = true;
        }
    }
    st.p->unlock(st.p->ctx);
    return result;
}

void iof_core_report_delivered(uint32_t sequence)
{
    if (!started)
        return;
    st.p->lock(st.p->ctx);
    if (st.any_taken && sequence == st.sequence) {
        bool full = false;
        for (size_t item = 0; item < ITEMS; item++) {
            bool delivered = st.taken[item] == TAKEN && st.taken_at[item] == st.changes[item];
            st.taken[item] = NOT_TAKEN;
            if (!delivered)
                continue;
            if (item == ITEM_FULL) {
                full = true;
                st.full_due = false;
            } else if (item == ITEM_SET) {
                st.set_due = false;
                st.refused = false;
            } else if (item == ITEM_UNDECLARED) {
                /* Records that can't be saved as reported are reported again. */
                if (iof_store_undeclared_reported() == IOF_STORE_OK)
                    st.undeclared_due = false;
            } else {
                /* A record that can't be saved stays awaiting, and is reported again.
                 * A restart flag reported as waiting awaits the report that shows it
                 * no longer waits: its record is saved as awaiting, so the next start
                 * reports it, and only this boot holds it as reported (IOF-88). Each
                 * change to it this boot goes through move, which marks it awaiting. */
                struct iof_flag_record r = st.records[item];
                r.awaiting_report = waits_for_restart(item);
                if (iof_store_flag_write(item, &r) == IOF_STORE_OK) {
                    r.awaiting_report = false;
                    st.records[item] = r;
                }
            }
        }
        /* A mark that can't be saved leaves the values due, and they are sent again.
         * One that has not changed is not written. */
        if (st.fields_carried && st.fields_taken != st.fields_delivered &&
            iof_store_fields_delivered(st.fields_taken) == IOF_STORE_OK)
            st.fields_delivered = st.fields_taken;
        st.fields_carried = false;
        st.any_taken = false;
        st.sequence++;
        /* A sequence number that can't be saved is given again after a restart, which
         * IoF accepts; a full report not saved as delivered is made again. */
        (void)iof_store_report_delivered(st.sequence, full);
        st.ready = st.ready || report_due();
    }
    st.p->unlock(st.p->ctx);
    call_firmware();
}
