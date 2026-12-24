#!/usr/bin/env bash
# Takes what the Dockerfile's Rust builds keep between runs out of Docker, and puts it back,
# so that CI, whose every job starts with an empty Docker, can cache it: the dependencies'
# builds, which are most of the time an image takes. The Dockerfile builds in cache mounts
# (`--mount=type=cache`), which no image holds and `docker cp` cannot reach, so a build of its
# own reads or writes them.
#
#   scripts/docker-build-cache.sh save <folder>      writes <folder>/<name>.tar.gz for each
#   scripts/docker-build-cache.sh restore <folder>   puts them back; with none, does nothing
#
# cargo builds IoF's own crates again each time, as the Dockerfile marks their sources new.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
usage() { echo "usage: scripts/docker-build-cache.sh save|restore <folder>" >&2; exit 2; }
[ $# = 2 ] || usage
dir=$2
# The image the programs are built in, which has tar, and is on the machine by then.
image="$(sed -n 's/^FROM \(rust:[^ ]*\) AS sources$/\1/p' Dockerfile)"
[ -n "$image" ] || { echo "docker-build-cache: the Dockerfile has no stage sources on a rust image" >&2; exit 1; }
# Each cache mount of the Dockerfile that a cargo build writes its output to.
targets=(/src/server/target /src/server/plugins/target)
for target in "${targets[@]}"; do
  grep -qF "type=cache,target=$target," Dockerfile ||
    { echo "docker-build-cache: the Dockerfile has no cache mount $target" >&2; exit 1; }
done
dockerfile="$(mktemp)"
trap 'rm -f "$dockerfile"' EXIT
# An argument no earlier build had, so that Docker runs the step again. `--no-cache` would
# too, but it empties the cache mounts first.
run="$(date +%s%N)-$$"
name_of() { local name=${1#/src/}; echo "${name//\//-}"; }

case $1 in
save)
  mkdir -p "$dir"
  for target in "${targets[@]}"; do
    docker build -q --build-arg RUN="$run" --output "type=local,dest=$dir" - >/dev/null <<EOF
FROM $image AS pack
ARG RUN
# Empty, there would be nothing to save: the Dockerfile builds elsewhere.
RUN --mount=type=cache,target=$target,sharing=locked [ -n "\$(ls -A $target)" ] && tar -C $target -czf /$(name_of "$target").tar.gz .
FROM scratch
COPY --from=pack /$(name_of "$target").tar.gz /
EOF
  done
  ;;
restore)
  for target in "${targets[@]}"; do
    file="$(name_of "$target").tar.gz"
    [ -f "$dir/$file" ] || { echo "docker-build-cache: no $file to restore"; continue; }
    # From a file, not stdin, which a second try would find read.
    cat >"$dockerfile" <<EOF
FROM $image
ARG RUN
RUN --mount=type=cache,target=$target,sharing=locked --mount=type=bind,source=$file,target=/$file tar -C $target -xzf /$file
EOF
    scripts/retry.sh docker build -q --build-arg RUN="$run" -f "$dockerfile" "$dir" >/dev/null
  done
  ;;
*) usage ;;
esac
