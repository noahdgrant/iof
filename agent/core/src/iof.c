#define IOF_CORE_
#include "iof/iof.h"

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

int iof_init(const struct iof_config *config)
{
    for (int i = 0; i < IOF_FLAG_COUNT; i++) {
        if (iof_flag_table[i].kind == IOF_RESTART)
            restart_pending = iof_flag_table[i].restart_pending;
    }
    if (config == NULL || !iof_platform_valid(config->platform))
        return IOF_ERR_CONFIG;
    return 0;
}

/* Nothing applies a flag set yet, so every flag is off and none is on trial. */
bool iof_flag_is_on(enum iof_flag flag)
{
    (void)flag;
    return false;
}

void iof_flag_confirm(enum iof_flag flag)
{
    (void)flag;
}

void iof_flag_fail(enum iof_flag flag)
{
    (void)flag;
}
