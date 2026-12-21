/* What the program does with its flags, which main.c's loop calls on every pass. */
#ifndef BEHAVIOUR_H
#define BEHAVIOUR_H

#include <stdint.h>

/* Runs the program's behaviour at `now_ms`, with or without each flag, and ends the trial
 * of a flag that is on: confirmed, or failed as `fail_file` says, the file --fail-file
 * names, which is NULL when it was not given. */
void behave(uint32_t now_ms, const char *fail_file);

#endif
