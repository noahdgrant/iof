/* The demo device's behaviour (../../serial/src/main.c calls it): a greeting every
 * two seconds, more of the log while verbose-logging is on, and a line for each flag as it
 * turns on and off. It has no radio, sensor or network, so the other flags change that line
 * alone; IoF sends, tries, confirms and reverts them as it would on a product. */
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "iof/iof.h"

#include "behaviour.h"

/* How often the greeting is printed. */
#define GREETING_MS 2000

/* How many trials of `flag` fail on this device: `<flag> <times>`, or `<flag> always`, a
 * line of the fail file. */
static unsigned long trials_failing(const char *fail_file, const char *flag)
{
    char line[96], name[65], times[16];
    unsigned long failing = 0;
    FILE *file = fail_file == NULL ? NULL : fopen(fail_file, "r");

    if (file == NULL)
        return 0;
    while (fgets(line, sizeof line, file) != NULL)
        if (sscanf(line, "%64s %15s", name, times) == 2 && strcmp(name, flag) == 0)
            failing = strcmp(times, "always") == 0 ? ~0ul : strtoul(times, NULL, 10);
    fclose(file);
    return failing;
}

const char behaviour_program[] = "iof-demo-device";
const char behaviour_summary[] = "Runs the demo's flags, each as the demo guide says.";
const char behaviour_fail_file[] =
    "fail the trials its lines name, \"<flag> <times>\" or\n"
    "                      \"<flag> always\", in place of confirming them, so they revert";

void behave(uint32_t now_ms, const char *fail_file)
{
    static bool greeted, was_on[IOF_FLAG_COUNT];
    static unsigned long failed[IOF_FLAG_COUNT];
    static uint32_t greeted_ms;

    for (int i = 0; i < IOF_FLAG_COUNT; i++) {
        enum iof_flag flag = (enum iof_flag)i;
        const char *name = iof_flag_table[i].name;
        bool on = iof_flag_is_on(flag);

        if (on != was_on[i])
            printf("%s: %s\n", name, on ? "on" : "off");
        if (on && !was_on[i] && failed[i] < trials_failing(fail_file, name)) {
            /* The new behaviour failed, so the agent turns the flag off and reports why.
             * A flag that was confirmed before stays on, and no trial was failed. */
            iof_flag_fail(flag);
            on = iof_flag_is_on(flag);
            if (!on) {
                failed[i]++;
                printf("%s: failed, so off again\n", name);
            }
        }
        /* It worked. A flag that is not on trial is left as it is. */
        if (on)
            iof_flag_confirm(flag);
        was_on[i] = on;
    }

    if (greeted && now_ms - greeted_ms < GREETING_MS)
        return;
    greeted = true;
    greeted_ms = now_ms;
    puts(iof_flag_is_on(IOF_FLAG_NEW_GREETING) ? "greeting: hello, this is the new greeting"
                                               : "greeting: hello");
    if (iof_flag_is_on(IOF_FLAG_VERBOSE_LOGGING))
        printf("log: up %lu s\n", (unsigned long)(now_ms / 1000));
}
