/* The program's behaviour: a greeting every two seconds, the new one while the flag
 * new-greeting is on. */
#include <stdbool.h>
#include <stdio.h>
#include <unistd.h>

#include "iof/iof.h"

#include "behaviour.h"

/* How often the greeting is printed. */
#define GREETING_MS 2000

const char behaviour_program[] = "iof-linux-sample";
const char behaviour_summary[] = "Greets on stdout, the new way while the flag new-greeting is on.";
const char behaviour_fail_file[] =
    "while <file> exists, fail new-greeting's trial in place of\n"
    "                      confirming it, as a bug would, so the flag reverts";

void behave(uint32_t now_ms, const char *fail_file)
{
    static bool greeted, greeted_new;
    static uint32_t greeted_ms;
    bool on = iof_flag_is_on(IOF_FLAG_NEW_GREETING);

    if (greeted && on == greeted_new && now_ms - greeted_ms < GREETING_MS)
        return;
    greeted = true;
    greeted_new = on;
    greeted_ms = now_ms;
    bool written = puts(on ? "greeting: hello, this is the new greeting"
                           : "greeting: hello") >= 0;
    /* Its trial ends. A program confirms once its new behaviour has proved itself: here,
     * once the new greeting is written out. While the fail file exists it fails instead,
     * and the agent turns the flag off and reports why. */
    if (on && written && fflush(stdout) == 0) {
        if (fail_file != NULL && access(fail_file, F_OK) == 0)
            iof_flag_fail(IOF_FLAG_NEW_GREETING);
        else
            iof_flag_confirm(IOF_FLAG_NEW_GREETING);
    }
}
