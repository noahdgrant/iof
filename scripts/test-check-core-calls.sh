#!/usr/bin/env bash
# Tests scripts/check-core-calls.sh: it must pass a header and design that agree, and
# fail each way they can differ.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
check=scripts/check-core-calls.sh
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
status=0

# expect pass|fail "<header>" "<table rows>" [<older design's rows>]
expect() {
  rm -rf "$work/d" && mkdir "$work/d"
  printf '%s\n' "$2" > "$work/core.h"
  printf '# D\n\n#### Agent core and transport\n\n| Call | Direction | Meaning |\n|---|---|---|\n%s\n\n#### Next\n\n| `iof_core_later(x)` | | |\n' "$3" > "$work/d/v1.10.md"
  printf '#### Agent core and transport\n\n%s\n' "${4:-}" > "$work/d/v1.9.md"
  if "$check" "$work/core.h" "$work/d" >/dev/null 2>&1; then got=pass; else got=fail; fi
  if [ "$got" != "$1" ]; then echo "expected $1, got $got: $2 / $3"; status=1; fi
}

cite='/* What the transport calls (protocol v1.10, Agent core and transport). */'
h="$cite
"'int iof_core_take(uint8_t *buf, size_t cap);
void iof_core_contact(void);'
rows='| `iof_core_take(buf, cap)` | Transport to core | Take |
| `iof_core_contact()` | Transport to core | Contact |'
expect pass "$h" "$rows"
expect fail "$h" '| `iof_core_take(buf, len, cap)` | | |
| `iof_core_contact()` | | |'
expect fail "$h" '| `iof_core_take(buf, cap)` | | |'
expect fail "$cite
"'int iof_core_take(uint8_t *buf, size_t cap);' "$rows"
# The header cites the newest design, and no other.
expect fail "${h/v1.10/v1.9}" "$rows"
expect fail "${h/v1.10/v1.1}" "$rows"
expect fail "${h/(protocol v1.10, /(}" "$rows"
# Only the newest design counts, by version number, not by name order.
expect fail "$h" '| `iof_core_take(buf)` | | |
| `iof_core_contact()` | | |' "$rows"
# Nothing to compare fails.
expect fail '' ''
expect fail "$h" ''

# The real header agrees with the real design.
"$check" >/dev/null || { echo "agent/core/include/iof/core.h differs from the newest protocol design"; status=1; }
exit $status
