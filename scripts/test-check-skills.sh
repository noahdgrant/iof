#!/usr/bin/env bash
# Tests scripts/check-skills.py. Each case writes a small repository with one skill per
# audience, the firmware developer's skill with a reference and a guide for each platform,
# agent headers, sources and Kconfig files, then checks the checker passes it, or fails it
# naming the problem. Then the real repository must pass.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
failures=0
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
platforms='bare-metal esp-idf freertos linux nuttx rust threadx zephyr'
url=https://github.com/noahdgrant/iof/blob/v0.2.0

# put <path> <printf format> [<argument>...]: writes a file of $work/repo.
put() {
  local path=$work/repo/$1
  shift
  mkdir -p "$(dirname "$path")"
  # shellcheck disable=SC2059 # each caller's first argument is the format
  printf -- "$@" >"$path"
}

# guide_of <platform>: the path of its guide.
guide_of() { if [ "$1" = rust ]; then echo agent/rust/README.md; else echo "docs/$1.md"; fi; }

# names <platform>: what its guide and reference must name.
names() {
  case $1 in
    zephyr) echo 'CONFIG_IOF_SIZE' ;;
    esp-idf) echo 'CONFIG_IOF_ESP_SIZE' ;;
    freertos) echo 'IOF_SLOT_SIZE IOF_FREERTOS_TICK_S' ;;
    *) echo 'IOF_SLOT_SIZE' ;;
  esac
}

# repo: writes into $work/repo skills and guides that agree with the agent.
repo() {
  local platform name extra='' files=''
  rm -rf "$work/repo"
  put .release-please-manifest.json '{".": "0.2.0"}\n'
  put agent/core/include/iof/iof.h 'bool iof_flag_is_on(enum iof_flag flag);\n#define IOF_RETAINED_BYTES(n) (n)\n'
  put agent/core/src/store.c '#error "Define IOF_SLOT_SIZE, in bytes"\n'
  put agent/ports/zephyr/include/iof/zephyr.h 'void iof_record_fatal(void);\n'
  put agent/ports/zephyr/Kconfig 'menuconfig IOF\n\tbool "IoF"\n\nif IOF\n\nconfig IOF_SIZE\n\tint "Size"\n\thelp\n\t  There is no default.\n\nconfig IOF_LATER\n\tint "Later"\n\tdefault 4\n\nendif\n'
  put agent/ports/esp-idf/iof/Kconfig 'config IOF_ESP_SIZE\n\tint "Size"\n'
  put agent/ports/freertos/include/iof/freertos.h 'void iof_freertos_record_fatal(void);\n'
  put agent/ports/freertos-common/src/freertos_task.c '#ifndef IOF_FREERTOS_TICK_S\n#error "Define IOF_FREERTOS_TICK_S, the seconds between ticks"\n#endif\n'
  put docs/install.md '# Install\n\n## 1. Make a key, and keep it\n'
  put docs/firmware.md '# Every firmware\n\nSet `IOF_SLOT_SIZE`.\n'
  for name in iof-operator iof-integrator; do
    put "skills/$name/SKILL.md" '---\nname: %s\ndescription: Use it.\n---\n\n# Skill\n' "$name"
  done
  for platform in $platforms; do
    put "$(guide_of "$platform")" '# Guide\n\nSet `%s`, then:\n\n```c\niof_flag_is_on(IOF_FLAG_NEW_FILTER);\n```\n' "$(names "$platform")"
    put "skills/iof-firmware/references/$platform.md" '# %s\n\nSet `%s`.\n' "$platform" "$(names "$platform")"
    extra+="[$platform](references/$platform.md) "
  done
  put skills/iof-firmware/SKILL.md '---\nname: iof-firmware\ndescription: Use it.\n---\n\n<!-- x-release-please-start-version -->\n# Skill\n\nSet `IOF_SLOT_SIZE`, call `iof_flag_is_on`. See [install][docs/install.md#1-make-a-key-and-keep-it].\n%s\n\n[docs/install.md#1-make-a-key-and-keep-it]: %s/docs/install.md#1-make-a-key-and-keep-it\n<!-- x-release-please-end -->\n' "$extra" "$url"
  files='{"type": "generic", "path": "skills/iof-firmware/SKILL.md"}'
  put release-please-config.json '{"packages": {".": {"extra-files": [%s]}}}\n' "$files"
}

# say <file of the repository> <line>: adds a line to a file, inside its release markers if any.
say() {
  if grep -q 'x-release-please-end' "$work/repo/$1"; then
    awk -v line="$2" '/x-release-please-end/ { print line } { print }' "$work/repo/$1" >"$work/new"
    mv "$work/new" "$work/repo/$1"
  else
    printf '%s\n' "$2" >>"$work/repo/$1"
  fi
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

skill=skills/iof-firmware/SKILL.md
refs=skills/iof-firmware/references

repo
check 'skills that agree' pass 'skills agree: 3 skills'

repo
sed -i 's/^name: iof-operator$/name: operator/' "$work/repo/skills/iof-operator/SKILL.md"
check 'a name that is not the folder' fail "skills/iof-operator/SKILL.md: front matter name is 'operator', not the folder name 'iof-operator'"

repo
sed -i '/^description:/d' "$work/repo/skills/iof-integrator/SKILL.md"
check 'no description' fail 'skills/iof-integrator/SKILL.md: front matter has no description'

repo
put skills/Bad_Name/SKILL.md '---\nname: Bad_Name\ndescription: Use it.\n---\n'
check 'a name in the wrong form' fail "skills/Bad_Name/SKILL.md: name 'Bad_Name' is not lowercase words joined by hyphens"

repo
long=$(printf 'a%.0s' $(seq 1 65))
put "skills/$long/SKILL.md" '---\nname: %s\ndescription: Use it.\n---\n' "$long"
check 'a name over 64 characters' fail 'at most 64 characters'

repo
long=$(printf 'a%.0s' $(seq 1 1025))
sed -i "s/^description: .*/description: $long/" "$work/repo/skills/iof-operator/SKILL.md"
check 'a description over 1024 characters' fail 'skills/iof-operator/SKILL.md: description is longer than 1024 characters'

repo
mkdir "$work/repo/skills/empty"
check 'a folder with no SKILL.md' fail 'skills/empty: no SKILL.md'

repo
rm -r "$work/repo/skills"
check 'no skills' fail 'skills/: no skill'

# Every name of the agent a document gives is one its platform has.

repo
say "$refs/zephyr.md" 'Call `iof_record_crash`.'
check 'a call the agent does not have' fail "$refs/zephyr.md: iof_record_crash is no name of the agent on zephyr"

repo
printf '\n```c\niof_record_crash();\n```\n' >>"$work/repo/docs/zephyr.md"
check 'a call in a code block of a guide' fail 'docs/zephyr.md: iof_record_crash is no name of the agent on zephyr'

repo
say "$refs/linux.md" 'Call `iof_freertos_record_fatal`.'
check "another platform's call" fail "$refs/linux.md: iof_freertos_record_fatal is no name of the agent on linux"

repo
say "$skill" 'Call `iof_record_fatal`.'
check "a platform's call in the shared page" fail "$skill: iof_record_fatal is no name every platform has"

repo
say docs/firmware.md 'Call `iof_freertos_record_fatal`.'
check "a platform's call in the shared guide" fail 'docs/firmware.md: iof_freertos_record_fatal is no name every platform has'

repo
rm "$work/repo/docs/firmware.md"
check 'no shared guide' fail 'docs/firmware.md: missing'

repo
sed -i 's/config IOF_SIZE/config IOF_BYTES/' "$work/repo/agent/ports/zephyr/Kconfig"
check 'a setting Kconfig no longer has' fail "$refs/zephyr.md: CONFIG_IOF_SIZE is no name of the agent on zephyr"

repo
say docs/freertos.md 'Copy `iof/freertos.h`, set `IOF_FLAG_NEW_FILTER` and include `iof_flags.cmake`.'
printf '\n```cmake\nset(iof_mine "${iof_mine}/agent")\n```\n' >>"$work/repo/docs/freertos.md"
check 'a file name, a flag constant and a name the guide sets' pass 'skills agree'

# Every setting with no default is named for its platform.

repo
put "$refs/zephyr.md" '# Zephyr\n'
check 'a Kconfig setting a reference does not name' fail "$refs/zephyr.md: does not name CONFIG_IOF_SIZE, which has no default"

repo
put docs/esp-idf.md '# Guide\n'
check 'a Kconfig setting a guide does not name' fail 'docs/esp-idf.md: does not name CONFIG_IOF_ESP_SIZE, which has no default'

repo
printf '\nconfig IOF_NEW\n\tint "New"\n' >>"$work/repo/agent/ports/zephyr/Kconfig"
check 'a new Kconfig setting with no default' fail "$refs/zephyr.md: does not name CONFIG_IOF_NEW, which has no default"

repo
put docs/freertos.md '# Guide\n\nSet `IOF_SLOT_SIZE`.\n'
check 'a setting the build stops without, not in the guide' fail 'docs/freertos.md: does not name IOF_FREERTOS_TICK_S, which has no default'

repo
put "$refs/freertos.md" '# FreeRTOS\n'
check 'a setting the build stops without, not in the reference' fail "$refs/freertos.md: does not name IOF_FREERTOS_TICK_S, which has no default"

repo
sed -i 's/IOF_SLOT_SIZE/the slot size/' "$work/repo/$skill"
put "$refs/linux.md" '# Linux\n'
check "a core setting neither page names" fail "$refs/linux.md: does not name IOF_SLOT_SIZE, which has no default"

# Each platform has a reference the skill links, and a guide.

repo
rm "$work/repo/$refs/nuttx.md"
check 'a platform with no reference' fail "$refs/nuttx.md: missing"

repo
rm "$work/repo/docs/nuttx.md"
check 'a platform with no guide' fail 'docs/nuttx.md: missing'

repo
sed -i 's/\[nuttx\](references\/nuttx.md)//' "$work/repo/$skill"
check 'a reference the skill does not link' fail "$skill: does not link references/nuttx.md"

repo
put "$refs/plan9.md" '# Plan 9\n'
check 'a reference for no platform' fail "$refs/plan9.md: no platform of scripts/check-skills.py"

# The skill's links work once its folder is copied.

repo
say skills/iof-operator/SKILL.md '[guide](../../docs/install.md)'
check 'a link out of the operator skill' fail "skills/iof-operator/SKILL.md: ../../docs/install.md leaves the skill's folder, so it breaks in a copy"

repo
say skills/iof-integrator/SKILL.md "[guide]: $url/docs/install.md"
check 'a pinned link of the integrator skill release-please would not move' fail "skills/iof-integrator/SKILL.md: has a pinned link but is not in the extra-files of release-please-config.json"

repo
say "$skill" '[guide](../../docs/install.md)'
check 'a link out of the folder' fail "$skill: ../../docs/install.md leaves the skill's folder, so it breaks in a copy"

repo
say "$skill" "[gone]: $url/docs/gone.md"
check 'a link to a file that is gone' fail "$skill: $url/docs/gone.md: docs/gone.md does not exist"

repo
say "$skill" "[gone]: $url/docs/install.md#2-gone"
check 'a link to a heading that is gone' fail "$skill: $url/docs/install.md#2-gone: docs/install.md has no heading #2-gone"

repo
sed -i 's|blob/v0.2.0|blob/main|' "$work/repo/$skill"
check 'a link not pinned to the release' fail "not pinned to v0.2.0"

repo
printf 'cargo add --git https://github.com/noahdgrant/iof --tag v0.2.0 iof-agent\n' >>"$work/repo/$refs/rust.md"
check 'a release tag outside the markers' fail "$refs/rust.md: v0.2.0 is outside the x-release-please markers, so a release leaves it behind"

repo
say "$skill" "See the [guide]($url/docs/install.md)."
check 'a pinned link written inline' fail "$skill: $url/docs/install.md: pin a link in a reference definition"

repo
say "$skill" "See the [guide][docs/nowhere.md]."
check 'a reference with no definition' fail "$skill: [docs/nowhere.md] has no reference definition"

repo
say "$skill" "Use 0.2.0, as the [tag](https://example.net/v0.2.0) says."
check 'two versions on one line' fail "$skill: a line between the x-release-please markers holds more than one version, and a release moves only the first"

repo
say "$refs/linux.md" "[guide]: $url/docs/install.md"
check 'a pinned link release-please would not move' fail "$refs/linux.md: has a pinned link but is not in the extra-files of release-please-config.json"

repo
sed -i '/x-release-please/d' "$work/repo/$skill"
check 'a pinned link outside the release markers' fail "$skill: $url/docs/install.md#1-make-a-key-and-keep-it is outside the x-release-please markers"

repo
say "$skill" 'Needs ESP-IDF 5.3.1.'
check 'a version release-please would overwrite' fail "$skill: 5.3.1 is between the x-release-please markers, where a release overwrites it"

python3 scripts/check-skills.py >"$work/out" 2>&1 || { echo 'the repository:'; cat "$work/out"; failures=$((failures + 1)); }

if [ "$failures" -ne 0 ]; then
  echo "$failures check-skills case(s) failed"
  exit 1
fi
echo 'check-skills: all cases pass'
