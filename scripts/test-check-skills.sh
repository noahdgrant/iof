#!/usr/bin/env bash
# Tests scripts/check-skills.py. Each case writes a small repository with one skill per
# audience, an agent header and a Kconfig, then checks the checker passes it, or fails it
# naming the problem. Then the real repository must pass.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
failures=0
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# repo: writes into $work/repo skills that agree with the agent's header and Kconfig.
repo() {
  rm -rf "$work/repo"
  mkdir -p "$work/repo/agent/core/include/iof" "$work/repo/agent/ports/zephyr/include/iof"
  printf 'bool iof_flag_is_on(int flag);\n#define IOF_RETAINED_BYTES(n) (n)\n' \
    >"$work/repo/agent/core/include/iof/iof.h"
  printf 'void iof_record_fatal(void);\n' >"$work/repo/agent/ports/zephyr/include/iof/zephyr.h"
  printf 'menuconfig IOF\n\tbool "IoF"\n\nif IOF\n\nconfig IOF_SIZE\n\tint "Size"\n\thelp\n\t  There is no default.\n\nconfig IOF_LATER\n\tint "Later"\n\tdefault 4\n\nendif\n' \
    >"$work/repo/agent/ports/zephyr/Kconfig"
  for name in iof-operator iof-integrator; do
    mkdir -p "$work/repo/skills/$name"
    printf -- '---\nname: %s\ndescription: Use it.\n---\n\n# Skill\n' "$name" >"$work/repo/skills/$name/SKILL.md"
  done
  mkdir -p "$work/repo/skills/iof-firmware"
  printf -- '---\nname: iof-firmware\ndescription: Use it.\n---\n\n# Skill\n\nSet `CONFIG_IOF` and `CONFIG_IOF_SIZE`, call `iof_flag_is_on`, `IOF_RETAINED_BYTES` and `iof_record_fatal`.\n\n```c\niof_not_checked_in_a_block();\n```\n' \
    >"$work/repo/skills/iof-firmware/SKILL.md"
}

# check <case> <want pass|fail> <text the output must contain>
check() {
  local name=$1 want=$2 expected=$3 got
  if python3 scripts/check-skills.py "$work/repo" >"$work/out" 2>&1; then got=pass; else got=fail; fi
  if [ "$got" != "$want" ]; then
    echo "$name: expected $want, got $got"; cat "$work/out"
    failures=$((failures + 1))
  elif ! grep -qF -- "$expected" "$work/out"; then
    echo "$name: output lacks '$expected'"; cat "$work/out"
    failures=$((failures + 1))
  fi
}

repo
check 'skills that agree' pass 'skills agree: 3 skills'

repo
sed -i 's/^name: iof-operator$/name: operator/' "$work/repo/skills/iof-operator/SKILL.md"
check 'a name that is not the folder' fail "skills/iof-operator/SKILL.md: front matter name is 'operator', not the folder name 'iof-operator'"

repo
sed -i '/^description:/d' "$work/repo/skills/iof-integrator/SKILL.md"
check 'no description' fail 'skills/iof-integrator/SKILL.md: front matter has no description'

repo
mkdir "$work/repo/skills/Bad_Name"
printf -- '---\nname: Bad_Name\ndescription: Use it.\n---\n' >"$work/repo/skills/Bad_Name/SKILL.md"
check 'a name in the wrong form' fail "skills/Bad_Name/SKILL.md: name 'Bad_Name' is not lowercase words joined by hyphens"

repo
long=$(printf 'a%.0s' $(seq 1 65))
mkdir "$work/repo/skills/$long"
printf -- '---\nname: %s\ndescription: Use it.\n---\n' "$long" >"$work/repo/skills/$long/SKILL.md"
check 'a name over 64 characters' fail 'at most 64 characters'

repo
long=$(printf 'a%.0s' $(seq 1 1025))
sed -i "s/^description: .*/description: $long/" "$work/repo/skills/iof-operator/SKILL.md"
check 'a description over 1024 characters' fail 'skills/iof-operator/SKILL.md: description is longer than 1024 characters'

repo
mkdir -p "$work/repo/design/protocol"
touch "$work/repo/design/protocol/v1.md" "$work/repo/design/protocol/v1.2.md" "$work/repo/design/protocol/v1.10.md"
printf '\nSee [design](../../design/protocol/v1.2.md).\n' >>"$work/repo/skills/iof-integrator/SKILL.md"
check 'a link to a superseded design' fail 'skills/iof-integrator/SKILL.md: links design/protocol/v1.2.md, but the newest is v1.10.md'

repo
mkdir -p "$work/repo/design/protocol"
touch "$work/repo/design/protocol/v1.md" "$work/repo/design/protocol/v1.2.md"
printf '\nSee [design](../../design/protocol/v1.2.md).\n' >>"$work/repo/skills/iof-integrator/SKILL.md"
check 'a link to the newest design' pass 'skills agree'

repo
mkdir "$work/repo/skills/empty"
check 'a folder with no SKILL.md' fail 'skills/empty: no SKILL.md'

repo
rm -r "$work/repo/skills"
check 'no skills' fail 'skills/: no skill'

repo
sed -i 's/void iof_record_fatal/void iof_record_crash/' "$work/repo/agent/ports/zephyr/include/iof/zephyr.h"
check 'a function the agent no longer has' fail 'skills/iof-firmware/SKILL.md: `iof_record_fatal` is declared in no header of the agent'

repo
sed -i 's/config IOF_SIZE/config IOF_BYTES/' "$work/repo/agent/ports/zephyr/Kconfig"
check 'a setting Kconfig no longer has' fail 'skills/iof-firmware/SKILL.md: `CONFIG_IOF_SIZE` is no setting of agent/ports/zephyr/Kconfig'

repo
printf '\nconfig IOF_NEW\n\tint "New"\n' >>"$work/repo/agent/ports/zephyr/Kconfig"
check 'a setting with no default the skill does not name' fail 'skills/iof-firmware/SKILL.md: does not name CONFIG_IOF_NEW, which has no default'

python3 scripts/check-skills.py >"$work/out" 2>&1 || { echo 'the repository:'; cat "$work/out"; failures=$((failures + 1)); }

if [ "$failures" -ne 0 ]; then
  echo "$failures check-skills case(s) failed"
  exit 1
fi
echo 'check-skills: all cases pass'
