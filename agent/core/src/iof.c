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

/* Read marks in flash are not built yet: a build that asks for them fails, rather than
 * keep them only in memory a watchdog reset may clear (design: agent v1, Crash
 * detection and read marks). */
#ifdef IOF_READ_MARKS_IN_FLASH
#error "IOF_READ_MARKS_IN_FLASH is not supported yet: read marks are kept only in retained memory"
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
 * rest, the startup word, then one read mark per flag (design: agent v1, Crash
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

static bool is_on(enum iof_flag_state state)
{
    return state == IOF_STATE_TRIAL || state == IOF_STATE_CONFIRMED;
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
    if (state != IOF_STATE_REVERTED) {
        r->revert_reason = 0;
        r->revert_number = 0;
    }
    if (state == IOF_STATE_TRIAL) {
        r->read_since_on = false;
        read_mark[i] = 0;
    }
    if (save)
        (void)iof_store_flag_write(i, r);
    if (!started || was_on == is_on(state))
        return;
    if (iof_flag_table[i].kind == IOF_LIVE) {
        /* A crash reverts a live flag only for reads since its value last turned on. A
         * restart flag's value holds for the boot, so a read of it still counts. */
        if (is_on(state))
            retained[WORD_MARKS + i] = MARK_UNREAD;
        value[i] = is_on(state);
    }
    st.pending[i] = (uint8_t)(reason + 1);
}

/* Brings flag `i` in line with `set`, or with no set (protocol v1.1, Flag states). A
 * record that fails to save is put right by the next start, which applies the held
 * set again. */
static void apply(size_t i, const struct iof_set *set)
{
    struct iof_set_flag f;
    if (set == NULL || !iof_set_flag_find(set, names[i], st.version, &f))
        memset(&f, 0, sizeof f);
    bool wanted = f.listed && !f.killed && f.in_limits;
    enum iof_reason reason = f.killed ? IOF_REASON_KILL : IOF_REASON_CHANGE;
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
}

static bool config_valid(const struct iof_config *c)
{
    return c != NULL && iof_platform_valid(c->platform) && c->device_id != NULL &&
           c->firmware_version != NULL && c->keys != NULL && c->key_count > 0 &&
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

/* Startup step 1 (design: agent v1.3, Startup): keeps what the boot before left in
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

/* Startup step 3 (design: agent v1.3, Startup), after a crash: reverts each flag that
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
    }
    started = false;
    memset(&st, 0, sizeof st);
    if (!config_valid(config))
        return IOF_ERR_CONFIG;
    st.p = config->platform;
    st.version = config->firmware_version;
    st.rules.device_id = config->device_id;
    st.rules.keys = config->keys;
    st.rules.key_count = config->key_count;
    retained = st.p->retained;

    /* The startup sequence (design: agent v1.3, Startup). Every flag reads off until it
     * ends. Step 1. The crash test is asked here, and acted on at step 3, because only
     * an unhandled crash keeps the marks; asking changes nothing until reset_handled. */
    bool crashed = st.p->reset_was_crash(st.p->ctx);
    bool previous_starting = read_previous_boot(crashed);

    /* Step 2. */
    struct iof_store_config store = {st.p, &st.rules, st.version, names, IOF_FLAG_COUNT};
    struct iof_held held;
    enum iof_store_result loaded = iof_store_start(&store, st.records, &held);
    if (loaded == IOF_STORE_ERR_CONFIG)
        return IOF_ERR_CONFIG;
    if (loaded == IOF_STORE_ERR_IO)
        return IOF_ERR_STORE;
    st.rules.holds_set = held.holds_set;
    st.rules.held_number = held.set.number;
    /* Only powered-on time counts: from what was saved, and from this start's uptime. */
    st.contact_s = st.contact_saved_s = held.contact_s;
    st.uptime_s = st.p->uptime_s(st.p->ctx);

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
    if (iof_store_new_version(st.records) != IOF_STORE_OK)
        return IOF_ERR_STORE;

    /* Step 5. The held set applies again, under the version now running, so version
     * limits hold with no server contact (IOF-80) and a cut apply is finished. */
    for (size_t i = 0; i < IOF_FLAG_COUNT; i++)
        apply(i, held.holds_set ? &held.set : NULL);

    /* Step 6, and step 5's publishing: reads return off until step 6 completes, so the
     * values are published after it and no read of this boot is lost to the clearing.
     * A crash during the last start publishes every flag as off for this boot, so a
     * fault in applying flags can't restart the device forever. */
    for (size_t i = 0; i < IOF_FLAG_COUNT; i++)
        retained[WORD_MARKS + i] = MARK_UNREAD;
    retained[WORD_STARTUP] = STARTUP_DONE;
    bool all_off = crashed && previous_starting;
    for (size_t i = 0; i < IOF_FLAG_COUNT; i++)
        value[i] = !all_off && is_on(st.records[i].state);
    started = true;
    return 0;
}

bool iof_flag_is_on(enum iof_flag flag)
{
    if ((unsigned)flag >= IOF_FLAG_COUNT || value[flag] == 0)
        return false;
    read_mark[flag] = 1;
    /* A read is marked only when it returns on (design: agent v1, Crash detection). */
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
    if (on_trial(flag) && value[flag]) {
        struct iof_flag_record confirmed = st.records[flag];
        confirmed.state = IOF_STATE_CONFIRMED;
        confirmed.awaiting_report = true;
        if (iof_store_flag_write(flag, &confirmed) == IOF_STORE_OK)
            st.records[flag] = confirmed;
    }
    st.p->unlock(st.p->ctx);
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
#ifdef IOF_CONTACT_LIMIT_S
    if (!started)
        return;
    st.p->lock(st.p->ctx);
    uint32_t now = st.p->uptime_s(st.p->ctx);
    st.contact_s += now - st.uptime_s;
    st.uptime_s = now;
    save_count();
    for (size_t i = 0; i < IOF_FLAG_COUNT; i++) {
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
    st.p->unlock(st.p->ctx);
    call_firmware();
    return result;
}
