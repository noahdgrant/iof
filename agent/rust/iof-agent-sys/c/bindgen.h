/* What tests/bindings.rs gives bindgen: every header of the core, under a flag list with
 * no flags. The flags differ by firmware, so the bindings leave them out and src/lib.rs
 * declares them from IOF_FLAGS. */
#define IOF_FLAGS_HEADER "bindgen_flags.h"
#include "iof/core.h"
