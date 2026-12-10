#!/usr/bin/env bash
# Fails when a file under the given directory (default agent/core) uses Zephyr: an
# include of a Zephyr header, a CONFIG_ option, a kernel type, constant or call
# (k_, K_, z_, sys_, printk, irq_lock), or a Zephyr macro (LOG_, DT_, __ASSERT).
# Every file is scanned, whatever its name, and Zephyr build files (Kconfig, .conf,
# .overlay, west.yml, module.yml) fail by name. It also fails when the directory is
# missing or empty, or when grep itself fails, so that it never passes unscanned.
# Zephyr belongs in agent/ports/zephyr.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
dir="${1:-agent/core}"
if [ ! -d "$dir" ]; then
  echo "$dir is not a directory: nothing to scan" >&2
  exit 1
fi
if [ -z "$(find "$dir" -type f -print -quit)" ]; then
  echo "$dir holds no files: nothing to scan" >&2
  exit 1
fi
zephyr_files="$(find "$dir" -type f \( -name 'Kconfig*' -o -name '*.conf' -o -name '*.overlay' -o -name 'west.yml' -o -name 'module.yml' \) -print)"
if [ -n "$zephyr_files" ]; then
  echo "$zephyr_files" >&2
  echo "$dir must not hold Zephyr build files: move them to agent/ports/zephyr" >&2
  exit 1
fi
headers='zephyr[/.]|kernel\.h|autoconf\.h|sys/|drivers/|logging/|posix/|device\.h|devicetree\.h|init\.h|toolchain\.h'
pattern="#[[:space:]]*include[[:space:]]*[<\"]($headers)"
pattern="$pattern|\\bCONFIG_[A-Z0-9_]+|\\b(k_|K_|z_|Z_|sys_)[A-Za-z0-9_]+|\\b(LOG_|DT_)[A-Z0-9_]+|\\b__ASSERT|\\b(printk|irq_lock|irq_unlock)\\b"
status=0
grep -rnIE "$pattern" "$dir" || status=$?
case "$status" in
  0) echo "$dir must not use Zephyr: move that code to agent/ports/zephyr" >&2; exit 1 ;;
  1) echo "$dir has no Zephyr" ;;
  *) echo "grep failed on $dir (status $status)" >&2; exit 1 ;;
esac
