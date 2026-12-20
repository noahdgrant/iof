#!/usr/bin/env bash
# Records the README's terminal recording, docs/assets/quickstart.gif, by running the
# quickstart of this checkout: scripts/quickstart-tape.py writes what is typed from
# docs/quickstart.md, and VHS (https://github.com/charmbracelet/vhs) records it. The tape
# it recorded goes beside it, docs/assets/quickstart.tape, which scripts/test-quickstart-tape.sh
# holds to the guide's commands. A failed run leaves both as they were. Run it again after
# the commands or their output change.
#
# VHS runs in a container, with tmux for the two panes and Docker's command-line tool,
# which reaches the quickstart through this computer's Docker socket.
# Needs Docker with Compose, its socket at /var/run/docker.sock, and python3.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
export COMPOSE_PROJECT_NAME=iof-quickstart-recording
compose=(docker compose -f samples/quickstart/compose.yaml)
image=iof-quickstart-recorder
recorder="$COMPOSE_PROJECT_NAME-vhs"
out=docs/assets/quickstart.gif
work="$(mktemp -d)"
# The recorder's Dockerfile, out of $work, which is copied into the recorder.
dockerfile="$(mktemp)"
trap 'docker rm -f "$recorder" >/dev/null 2>&1 || true
  "${compose[@]}" down >/dev/null 2>&1 || true
  rm -rf "$work" "$dockerfile"' EXIT

scripts/quickstart-tape.py docs/quickstart.md "$work"

# Its base images are downloaded, so the build is tried again as scripts/retry.sh says.
cat >"$dockerfile" <<'EOF'
FROM docker:29-cli@sha256:69ef79e95fbdeeabd2f67a8876030ec5c2742b2a7c7f1c066634d09d05c2c08c AS docker
FROM ghcr.io/charmbracelet/vhs:v0.10.0@sha256:e88ed3faa06183a197fd44ded83e706098d9e4038b72da94bcdb9cb9b67e3527
COPY --chmod=755 apt-install.sh /usr/local/bin/
# The base's package sources say "stable", which is now a later Debian than the base.
RUN sed -i '/^Suites:/s/stable/bookworm/g' /etc/apt/sources.list.d/debian.sources \
    && apt-install.sh tmux \
    && rm -rf /var/lib/apt/lists/*
COPY --from=docker /usr/local/bin/docker /usr/local/bin/
COPY --from=docker /usr/local/libexec/docker/cli-plugins/docker-compose /usr/local/libexec/docker/cli-plugins/
EOF
scripts/retry.sh docker build -q -t "$image" -f "$dockerfile" scripts >/dev/null

# The quickstart's image, built first, where a download that fails is tried again, so the
# recorded build finds it in the cache.
scripts/retry.sh "${compose[@]}" build --quiet
# A new device, with no flag from an earlier run.
"${compose[@]}" down
bash "$work/up.sh"

# Files go in and out with `docker cp`, so none of them is left owned by root.
docker create --name "$recorder" --network none -e COMPOSE_PROJECT_NAME -e LANG=C.UTF-8 \
  -v /var/run/docker.sock:/var/run/docker.sock -v "$PWD:/repo:ro" \
  --entrypoint bash "$image" -c 'bash /work/setup.sh && vhs /work/quickstart.tape' >/dev/null
docker cp "$work/." "$recorder:/work"
docker start -a "$recorder"
docker cp "$recorder:/work/quickstart.gif" "$work/quickstart.gif"
mv "$work/quickstart.gif" "$out"
cp "$work/quickstart.tape" docs/assets/quickstart.tape
echo "record-quickstart: wrote $out ($(wc -c <"$out") bytes) and docs/assets/quickstart.tape"
