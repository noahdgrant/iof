/* Declaring the firmware's flags (design/agent.md, firmware interface).
 *
 * The usual way is a file for each flag, in a folder the build reads, so adding a flag
 * edits no shared list (core/iof_flags.cmake). That build writes the header below and
 * names it as IOF_FLAGS_HEADER, and uses this X-macro itself. A firmware that prefers
 * to list its flags writes the header by hand:
 *
 * The firmware writes one header that lists its flags and expands IOF_DEFINE_FLAGS,
 * and names that header to the build as IOF_FLAGS_HEADER:
 *
 *     #include "iof/flags.h"
 *     #define APP_FLAGS(X)                          \
 *         X(NEW_FILTER, "new-filter", IOF_LIVE)     \
 *         X(NEW_MODEM,  "new-modem",  IOF_RESTART)
 *     IOF_DEFINE_FLAGS(APP_FLAGS)
 *
 * Each flag gets one name, IOF_FLAG_NEW_FILTER, so a mistyped flag fails the build.
 * The core defines iof_flag_table, one row per flag. A restart flag's row refers to
 * iof_app_restart_pending and iof_init stores it, so a firmware that starts the agent
 * with a restart flag and no such handler fails to link, even when the link removes
 * unused sections. The list is plain C, so no linker feature of one platform is needed. */
#ifndef IOF_FLAGS_H
#define IOF_FLAGS_H

/* A live flag changes while the firmware runs; a restart flag waits for a restart. */
enum iof_kind { IOF_LIVE, IOF_RESTART };

/* Why a flag changed, or why a change is waiting for a restart: a new flag set turned
 * it on or off, a flag set disabled it, or the device reverted it. */
enum iof_reason { IOF_REASON_CHANGE, IOF_REASON_DISABLE, IOF_REASON_REVERT };

#define IOF_FLAG_ENUMERATOR_(id, name, kind) IOF_FLAG_##id,
#define IOF_FLAG_ROW_(id, name, kind) {name, kind, IOF_HANDLER_##kind},
#define IOF_HANDLER_IOF_LIVE 0
#define IOF_HANDLER_IOF_RESTART iof_app_restart_pending

/* The core's source defines IOF_CORE_ so that the table is defined once, there. */
#ifdef IOF_CORE_
#define IOF_FLAG_TABLE_(list)                                                   \
    const struct iof_flag_def iof_flag_table[IOF_FLAG_COUNT] = {list(IOF_FLAG_ROW_)};
#else
#define IOF_FLAG_TABLE_(list) extern const struct iof_flag_def iof_flag_table[IOF_FLAG_COUNT];
#endif

#define IOF_DEFINE_FLAGS(list)                                                  \
    enum iof_flag { list(IOF_FLAG_ENUMERATOR_) IOF_FLAG_COUNT };                \
    /* The firmware defines this when it declares a restart flag. */            \
    void iof_app_restart_pending(enum iof_flag flag, enum iof_reason reason);   \
    struct iof_flag_def {                                                       \
        const char *name;                                                       \
        enum iof_kind kind;                                                     \
        /* iof_app_restart_pending for a restart flag, else null. */            \
        void (*restart_pending)(enum iof_flag flag, enum iof_reason reason);    \
    };                                                                          \
    IOF_FLAG_TABLE_(list)

#endif
