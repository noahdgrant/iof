/* Checks, on the firmware's own target, what the Rust bindings assume of the core
 * (design/rust-bindings.md, Bindings). A failure stops the build. */
#include "iof/core.h"

/* The bindings declare each enum the core passes by value as an unsigned int. */
_Static_assert(sizeof(enum iof_flag) == sizeof(unsigned int),
               "enum iof_flag is not an unsigned int; build the core with -fno-short-enums");
_Static_assert(sizeof(enum iof_reason) == sizeof(unsigned int),
               "enum iof_reason is not an unsigned int; build the core with -fno-short-enums");

/* The Rust crate sizes the firmware's retained memory with its own copy of the formula. */
_Static_assert(IOF_RETAINED_BYTES(IOF_FLAG_COUNT) == IOF_RUST_RETAINED_BYTES,
               "iof-agent-sys's RETAINED_BYTES differs from IOF_RETAINED_BYTES");

/* ISO C forbids an empty translation unit. */
typedef int iof_rust_checked;
