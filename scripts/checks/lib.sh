# shellcheck shell=bash
# What scripts/check.sh, scripts/changed-parts.sh and the parts' run scripts share.
#
# Each part of the checks is a directory of this one, named for the part, which declares it:
#
#   description  what it checks and what it needs, one line, which check.sh --list prints
#   order        a number: parts run, and are listed, from the lowest up, equal ones by name
#   paths        the files it reads: one extended regular expression a line, matched against
#                a changed file's path from the repository's root; # starts a comment line
#   run          what it runs: a bash script, run from the repository's root. A part with
#                none is another workflow's, which check.sh does not have.
#   job          only when a CI job of its own runs it instead of the Check job: its name

# parts_in <checks directory>: every part declared there, one per line, in order. Returns 2,
# saying why, when a directory does not declare its part.
parts_in() {
  local dir name file order numbered=""
  for dir in "$1"/*/; do
    dir=${dir%/}
    name=${dir##*/}
    for file in description order paths; do
      if [ ! -f "$dir/$file" ]; then
        echo "scripts/checks/$name: no $file file" >&2
        return 2
      fi
    done
    if [ "$(grep -c '' "$dir/description")" != 1 ] || ! grep -q . "$dir/description"; then
      echo "scripts/checks/$name: description must be one line" >&2
      return 2
    fi
    order="$(cat "$dir/order")"
    if [[ ! $order =~ ^[0-9]+$ ]]; then
      echo "scripts/checks/$name: order must be a number" >&2
      return 2
    fi
    numbered+="$order $name"$'\n'
  done
  printf '%s' "$numbered" | LC_ALL=C sort -k1,1n -k2,2 | cut -d' ' -f2
}

# check_jdk <directory>: in that directory, the JDK that JAVA_HOME or PATH names is the release
# its .java-version pins.
check_jdk() {
  local want java have
  want="$(sed 's/+.*//' .java-version)"
  java="${JAVA_HOME:+$JAVA_HOME/bin/}java"
  have="$("$java" -XshowSettings:properties -version 2>&1 | sed -n 's/^ *java\.version = //p')"
  case "$have" in
    "$want" | "$want".*) ;;
    *)
      echo "$1: the JDK is ${have:-missing} ($java), but .java-version pins $want" >&2
      exit 1
      ;;
  esac
}
