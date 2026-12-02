#!/usr/bin/env bash
# Tests scripts/check-core-no-zephyr.sh: it must pass clean code and fail each kind of use.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
scan=scripts/check-core-no-zephyr.sh
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
status=0

expect() { # expect pass|fail "<line>"
  rm -rf "$work/c" && mkdir "$work/c"
  printf '%s\n' "$2" > "$work/c/x.c"
  if "$scan" "$work/c" >/dev/null 2>&1; then got=pass; else got=fail; fi
  if [ "$got" != "$1" ]; then echo "expected $1, got $got: $2"; status=1; fi
}

expect pass 'int add(int a, int b) { return a + b; }'
expect pass 'int skip(int a) { return a; } /* not a kernel call */'
expect fail '#include <zephyr/kernel.h>'
expect fail '#include "zephyr/device.h"'
expect fail '  #  include <zephyr.h>'
expect fail '#if CONFIG_FOO'
expect fail 'void f(void) { k_sleep(K_MSEC(1)); }'
expect fail 'void f(void) { z_impl_x (); }'
expect fail 'void f(void) { printk("x"); }'
expect fail 'void f(void) { sys_reboot(0); }'
expect fail 'void f(void) { irq_lock(); }'

expect fail '#include <kernel.h>'
expect fail '#include <autoconf.h>'
expect fail '#include <sys/util.h>'
expect fail 'struct k_mutex m;'
expect fail 'int t = K_FOREVER;'
expect fail 'x = K_MSEC(5);'
expect fail 'LOG_INF("x");'
expect fail '__ASSERT(x, "y");'
expect fail 'int d = DT_NODELABEL(x);'

# expect_file fail|pass <name> "<line>": the same, in a file with that name
expect_file() {
  rm -rf "$work/c" && mkdir "$work/c"
  printf '%s\n' "$3" > "$work/c/$2"
  if "$scan" "$work/c" >/dev/null 2>&1; then got=pass; else got=fail; fi
  if [ "$got" != "$1" ]; then echo "expected $1, got $got: $2: $3"; status=1; fi
}
expect_file fail CMakeLists.txt 'set(CONFIG_FOO y)'
expect_file fail iof.cmake 'if(CONFIG_FOO)'
expect_file fail Kconfig 'config FOO'
expect_file fail prj.conf 'CONFIG_FOO=y'
expect_file pass CMakeLists.txt 'add_library(iof_core core.c)'

# A scan that cannot scan fails
if "$scan" "$work/missing" >/dev/null 2>&1; then echo "missing directory passed"; status=1; fi
rm -rf "$work/c" && mkdir "$work/c"
if "$scan" "$work/c" >/dev/null 2>&1; then echo "empty directory passed"; status=1; fi

# The real core passes, and has files to scan
"$scan" agent/core >/dev/null || { echo "agent/core has Zephyr or cannot be scanned"; status=1; }
[ -n "$(find agent/core -type f -name '*.h' -print -quit)" ] || { echo "agent/core has no header"; status=1; }
exit $status
