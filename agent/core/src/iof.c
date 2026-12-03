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

/* Each restart flag's handler, stored by iof_init. The store is volatile so that no
 * optimiser or removal of unused sections drops it: a firmware that starts the agent
 * with a restart flag and no iof_app_restart_pending fails to link (IOF-106). */
static void (*volatile restart_pending)(enum iof_flag flag, enum iof_reason reason);

/* The revert reason of a reported failure, numbered as in the report. */
#define REVERT_FAILURE 2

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
} st;

/* Set once a start succeeds; until then nothing changes state. */
static volatile bool started;
/* The value each flag reads. A restart flag's changes only at a start. */
static volatile uint8_t value[IOF_FLAG_COUNT];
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
    if (state == IOF_STATE_TRIAL)
        r->read_since_on = false;
    if (save)
        (void)iof_store_flag_write(i, r);
    if (!started || was_on == is_on(state))
        return;
    if (iof_flag_table[i].kind == IOF_LIVE)
        value[i] = is_on(state);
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
           c->firmware_version != NULL && c->keys != NULL && c->key_count > 0;
}

int iof_init(const struct iof_config *config)
{
    for (int i = 0; i < IOF_FLAG_COUNT; i++) {
        if (iof_flag_table[i].kind == IOF_RESTART)
            restart_pending = iof_flag_table[i].restart_pending;
        names[i] = iof_flag_table[i].name;
        value[i] = 0;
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

    struct iof_store_config store = {st.p, &st.rules, st.version, names, IOF_FLAG_COUNT};
    struct iof_held held;
    enum iof_store_result loaded = iof_store_start(&store, st.records, &held);
    if (loaded == IOF_STORE_ERR_CONFIG)
        return IOF_ERR_CONFIG;
    if (loaded == IOF_STORE_ERR_IO)
        return IOF_ERR_STORE;
    st.rules.holds_set = held.holds_set;
    st.rules.held_number = held.set.number;

    /* The held set applies again, under the version now running, so version limits
     * hold with no server contact (IOF-80) and a cut apply is finished. */
    for (size_t i = 0; i < IOF_FLAG_COUNT; i++) {
        apply(i, held.holds_set ? &held.set : NULL);
        value[i] = is_on(st.records[i].state);
    }
    started = true;
    return 0;
}

bool iof_flag_is_on(enum iof_flag flag)
{
    return (unsigned)flag < IOF_FLAG_COUNT && value[flag] != 0;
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

void iof_flag_fail(enum iof_flag flag)
{
    if (!started)
        return;
    st.p->lock(st.p->ctx);
    if (on_trial(flag)) {
        uint32_t number;
        /* Off is the safe state: the flag reverts now even if it can't be saved, and
         * its record is saved only with a revert number that was. */
        bool saved = iof_store_next_revert(&number) == IOF_STORE_OK;
        move(flag, IOF_STATE_REVERTED, IOF_REASON_REVERT, false);
        st.records[flag].revert_reason = REVERT_FAILURE;
        st.records[flag].revert_number = number;
        if (saved)
            (void)iof_store_flag_write(flag, &st.records[flag]);
    }
    st.p->unlock(st.p->ctx);
    call_firmware();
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
