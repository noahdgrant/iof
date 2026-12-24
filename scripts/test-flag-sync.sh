#!/usr/bin/env bash
# The flag sync a firmware repository's CI runs (ci/flag-sync, IOF-374 to IOF-377), against a
# test iof-server and a stand-in for GitHub's comments API and GitLab's merge request notes
# API: a dry run on a change request creates nothing and comments what it found, once however
# often it runs, on GitHub and on GitLab, and a sync creates
# the new flags off, with their descriptions and minimum firmware, and changes no other.
#
#   test-flag-sync.sh                      the whole test, with the Action's and the GitLab file's scripts run here
#
# The flag-sync CI job runs the Action itself between these, in .github/workflows/
# check-flag-sync.yml:
#
#   test-flag-sync.sh start <dir>          the server, the firmware's flags and the stand-in;
#                                          what the Action needs goes to <dir>/env, and to
#                                          GITHUB_ENV when set
#   test-flag-sync.sh dry-run-done <dir> <report>
#   test-flag-sync.sh synced <dir> <report>
#   test-flag-sync.sh stop <dir>
#
# It uses server/target/debug/iof-server and iof, which the whole test builds first, and
# needs python3, curl and jq.
# The report's lines hold Markdown's backticks, not commands.
# shellcheck disable=SC2016
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

iof_server=$PWD/server/target/debug/iof-server
iof=$PWD/server/target/debug/iof

fail() {
  echo "test-flag-sync: $1" >&2
  exit 1
}

# wait_for <file> <text> <pid>: waits until the file holds the text, failing if pid ends.
wait_for() {
  until grep -q "$2" "$1" 2>/dev/null; do
    kill -0 "$3" 2>/dev/null || { cat "$1" >&2; fail "$1 ended before it printed: $2"; }
    # pause: a file tells no shell when it grows.
    sleep 0.1
  done
}

# admin <iof arguments...>: iof as the system admin.
admin() {
  IOF_SERVER="$(cat "$dir/url")" IOF_KEY="$(cat "$dir/operator-key")" "$iof" "$@"
}

start() {
  dir=$1
  mkdir -p "$dir/flags"
  cp protocol/vectors/keys/key-1-private.pem "$dir/signing-key.pem"
  chmod 600 "$dir/signing-key.pem"
  cat >"$dir/iof.toml" <<EOF
listen = "127.0.0.1:0"
database = "$dir/iof.db"
insecure_http = true
max_body_bytes = 65536
request_timeout_seconds = 30
database_wait_ms = 10000
rate_limit_requests = 10000
rate_limit_window_seconds = 60

[signer]
kind = "file"
path = "$dir/signing-key.pem"
key_id = 1
EOF
  "$iof_server" init "$dir/iof.toml" root >"$dir/operator-key" 2>/dev/null
  "$iof_server" serve "$dir/iof.toml" >/dev/null 2>"$dir/iof-server.log" &
  echo $! >"$dir/server.pid"
  wait_for "$dir/iof-server.log" serving "$!"
  sed -n 's/.*serving \(http:[^ ]*\).*/\1/p' "$dir/iof-server.log" | head -n 1 >"$dir/url"
  [ -s "$dir/url" ] || fail "iof-server did not say where it serves: $(cat "$dir/iof-server.log")"

  # The firmware's CI has an editor's key, which creates flags and changes only its own
  # (docs/ci.md).
  admin key create firmware-ci editor | jq -r .key >"$dir/ci-key"
  # A flag the firmware has had, one closed as kept that it still declares, and one it no
  # longer declares.
  for flag in shipped kept-one old-one; do
    admin flag create "$flag" --description "Made by hand" >/dev/null
  done
  admin flag set shipped on >/dev/null
  admin flag close kept-one --kept --yes 2>/dev/null
  touch "$dir/flags/shipped.live" "$dir/flags/kept-one.live" "$dir/flags/new-led.live"
  printf '# Uses the new radio profile.\nconfirm-after-boots 3\n' >"$dir/flags/new-radio.restart"
  admin flag list >"$dir/flags-before.json"

  # GitHub's comments API, for one pull request, keeping its comments in comments.json, and
  # GitLab's notes API, for one merge request, keeping its notes in notes.json. The merge
  # request starts with a note GitLab wrote, as one does when a commit is pushed.
  python3 -I - "$dir" >"$dir/github.log" 2>&1 <<'PY' &
import http.server, json, os, re, sys
store = os.path.join(sys.argv[1], "comments.json")
json.dump([], open(store, "w"))
note_store = os.path.join(sys.argv[1], "notes.json")
json.dump([{"id": 1, "body": "added 1 commit", "system": True}], open(note_store, "w"))
notes_path = "/projects/42/merge_requests/7/notes"

class Comments(http.server.BaseHTTPRequestHandler):
    def answer(self, status, body):
        data = json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def gitlab(self, method):
        if self.headers.get("PRIVATE-TOKEN") != "test-token":
            return self.answer(401, {"message": "401 Unauthorized"})
        notes = json.load(open(note_store))
        if method == "GET":
            if self.path == notes_path + "?per_page=100&sort=asc":
                return self.answer(200, notes)
            return self.answer(404, {"message": "404 Not Found"})
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))["body"]
        if method == "POST" and self.path == notes_path:
            note = {"id": max(one["id"] for one in notes) + 1, "body": body, "system": False}
            notes.append(note)
        else:
            found = re.fullmatch(re.escape(notes_path) + r"/(\d+)", self.path)
            ids = [one["id"] for one in notes]
            if method != "PUT" or not found or int(found[1]) not in ids:
                return self.answer(404, {"message": "404 Not Found"})
            note = notes[ids.index(int(found[1]))]
            note["body"] = body
        json.dump(notes, open(note_store, "w"))
        self.answer(201 if method == "POST" else 200, note)

    def do_GET(self):
        if self.path.startswith("/projects/"):
            return self.gitlab("GET")
        if self.headers.get("Authorization") != "Bearer test-token":
            return self.answer(401, {"message": "Bad credentials"})
        if re.fullmatch(r"/repos/firmware/app/issues/7/comments\?per_page=100", self.path):
            return self.answer(200, json.load(open(store)))
        self.answer(404, {"message": "Not Found"})

    def write(self, method):
        if self.headers.get("Authorization") != "Bearer test-token":
            return self.answer(401, {"message": "Bad credentials"})
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))["body"]
        comments = json.load(open(store))
        if method == "POST" and self.path == "/repos/firmware/app/issues/7/comments":
            comment = {"id": len(comments) + 1, "body": body}
            comments.append(comment)
        else:
            found = re.fullmatch(r"/repos/firmware/app/issues/comments/(\d+)", self.path)
            ids = [one["id"] for one in comments]
            if method != "PATCH" or not found or int(found[1]) not in ids:
                return self.answer(404, {"message": "Not Found"})
            comment = comments[ids.index(int(found[1]))]
            comment["body"] = body
        json.dump(comments, open(store, "w"))
        self.answer(201 if method == "POST" else 200, comment)

    def do_POST(self):
        if self.path.startswith("/projects/"):
            return self.gitlab("POST")
        self.write("POST")

    def do_PATCH(self):
        self.write("PATCH")

    def do_PUT(self):
        self.gitlab("PUT")

server = http.server.HTTPServer(("127.0.0.1", 0), Comments)
print(f"serving http://127.0.0.1:{server.server_port}", flush=True)
server.serve_forever()
PY
  echo $! >"$dir/github.pid"
  wait_for "$dir/github.log" serving "$!"
  sed -n 's/^serving //p' "$dir/github.log" >"$dir/github-url"

  {
    echo "FLAG_SYNC_SERVER=$(cat "$dir/url")"
    echo "FLAG_SYNC_KEY=$(cat "$dir/ci-key")"
    echo "FLAG_SYNC_FOLDER=$dir/flags"
    echo "FLAG_SYNC_GITHUB=$(cat "$dir/github-url")"
  } >"$dir/env"
  [ -z "${GITHUB_ENV:-}" ] || cat "$dir/env" >>"$GITHUB_ENV"
}

stop() {
  local pid
  for pid in "$1/server.pid" "$1/github.pid"; do
    [ ! -f "$pid" ] || kill "$(cat "$pid")" 2>/dev/null || true
  done
}

# names <file of iof flag list>: each flag as name, state, description and limits, a line each.
names() {
  jq -r '.flags[] | [.name, .state, .description, (.limits | tojson)] | join(" | ")' "$1"
}

dry_run_done() {
  dir=$1
  local report=$2
  admin flag list >"$dir/flags-now.json"
  [ "$(names "$dir/flags-now.json")" = "$(names "$dir/flags-before.json")" ] ||
    fail "the dry run changed the flags: $(names "$dir/flags-now.json")"
  grep -qx '### IoF flags: what merging this creates' "$report" || fail "no heading: $(cat "$report")"
  for line in \
    '- `new-led` (no description: give its flag file a first `#` line)' \
    '- `new-radio`: Uses the new radio profile.' \
    '- `kept-one`: closed as kept: remove its check and keep the behaviour' \
    '- `old-one`'; do
    grep -qxF -- "$line" "$report" || fail "the report does not say: $line"$'\n'"$(cat "$report")"
  done
  grep -q shipped "$report" && fail "the report names a flag with nothing to say of it"
  # One comment, which is the report.
  [ "$(jq length "$dir/comments.json")" = 1 ] || fail "comments: $(cat "$dir/comments.json")"
  [ "$(jq -r '.[0].body' "$dir/comments.json")" = "$(cat "$report")" ] ||
    fail "the comment is not the report: $(cat "$dir/comments.json")"
}

# The GitLab CI file's dry run job, after sync.sh: post-gitlab.sh on merge request 7.
gitlab_note() {
  local report=$1
  IOF_NOTE_TOKEN=test-token CI_API_V4_URL="$(cat "$dir/github-url")" CI_PROJECT_ID=42 \
    ci/flag-sync/post-gitlab.sh "$report" 7
  # GitLab's own note, and one note that is the report.
  [ "$(jq length "$dir/notes.json")" = 2 ] || fail "notes: $(cat "$dir/notes.json")"
  [ "$(jq -r '.[1].body' "$dir/notes.json")" = "$(cat "$report")" ] ||
    fail "the note is not the report: $(cat "$dir/notes.json")"
}

synced() {
  dir=$1
  local report=$2
  admin flag list >"$dir/flags-now.json"
  local expected
  expected=$(
    cat <<'EOF'
kept-one | kept | Made by hand | {"firmware":[],"hardware":[]}
new-led | active |  | {"firmware":[{"min":"2.4.0"}],"hardware":[]}
new-radio | active | Uses the new radio profile. | {"firmware":[{"min":"2.4.0"}],"hardware":[]}
old-one | active | Made by hand | {"firmware":[],"hardware":[]}
shipped | active | Made by hand | {"firmware":[],"hardware":[]}
EOF
  )
  [ "$(names "$dir/flags-now.json")" = "$expected" ] ||
    fail "after the sync the flags are: $(names "$dir/flags-now.json")"
  # New flags are off: they have no setting.
  [ "$(jq -c '[.flags[] | select(.name | startswith("new-")) | .settings]' "$dir/flags-now.json")" = \
    '[{"all_devices":null,"devices":{},"groups":{}},{"all_devices":null,"devices":{},"groups":{}}]' ] ||
    fail "a new flag has a setting: $(cat "$dir/flags-now.json")"
  [ "$(jq -c '.flags[] | select(.name == "shipped") | .settings.all_devices' "$dir/flags-now.json")" = '"on"' ] ||
    fail "the sync changed shipped"
  grep -qx '### IoF flags: synced' "$report" || fail "no heading: $(cat "$report")"
  grep -qxF -- '- `new-radio`: Uses the new radio profile.' "$report" || fail "$(cat "$report")"
}

# The Action's step, as action.yml runs it, without GitHub Actions.
action() {
  local mode=$1
  (
    set -a
    # shellcheck source=/dev/null
    . "$dir/env"
    set +a
    export IOF="$iof" IOF_SERVER="$FLAG_SYNC_SERVER" IOF_KEY="$FLAG_SYNC_KEY"
    export IOF_FLAGS_FOLDER="$FLAG_SYNC_FOLDER" IOF_MIN_FIRMWARE=2.4.0
    export IOF_SYNC_REPORT="$dir/$mode.md"
    ci/flag-sync/sync.sh "$mode" >"$dir/$mode.log" 2>&1 || { cat "$dir/$mode.log" >&2; exit 1; }
    if [ "$mode" = dry-run ]; then
      IOF_GITHUB_TOKEN=test-token IOF_GITHUB_REPOSITORY=firmware/app \
        IOF_GITHUB_API="$FLAG_SYNC_GITHUB" ci/flag-sync/post-github.sh "$IOF_SYNC_REPORT" 7
    fi
  )
}

case "${1:-}" in
  start) start "$2" ;;
  dry-run-done) dry_run_done "$2" "$3" ;;
  synced) synced "$2" "$3" ;;
  stop) stop "$2" ;;
  "")
    (cd server && cargo build --locked -p iof-server -p iof-cli)
    dir=$(mktemp -d)
    trap 'stop "$dir"; rm -rf "$dir"' EXIT
    start "$dir"
    action dry-run
    dry_run_done "$dir" "$dir/dry-run.md"
    gitlab_note "$dir/dry-run.md"
    # Run again, it changes its comment and its note rather than adding one, to a report
    # that differs from the first.
    rm "$dir/flags/new-led.live"
    action dry-run
    grep -q new-led "$dir/dry-run.md" && fail "the second report names new-led"
    gitlab_note "$dir/dry-run.md"
    [ "$(jq length "$dir/comments.json")" = 1 ] || fail "comments: $(cat "$dir/comments.json")"
    [ "$(jq -r '.[0].body' "$dir/comments.json")" = "$(cat "$dir/dry-run.md")" ] ||
      fail "the comment is not the second report: $(cat "$dir/comments.json")"
    touch "$dir/flags/new-led.live"
    action sync
    synced "$dir" "$dir/sync.md"
    # A sync with nothing new creates nothing.
    action sync
    grep -qxF 'No flag in `'"$dir/flags"'` is new to the project.' "$dir/sync.md" ||
      fail "a second sync found new flags: $(cat "$dir/sync.md")"
    echo "flag sync: passed"
    ;;
  *)
    echo "usage: test-flag-sync.sh [start|dry-run-done|synced|stop] ..." >&2
    exit 2
    ;;
esac
