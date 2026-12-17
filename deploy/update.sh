#!/usr/bin/env bash
# Installs the latest RustMail when an administrator presses "Update now" in Admin → Overview.
#
# deploy/install.sh sets it up as rustmail-update.service, which runs when RustMail leaves the file
# request/update (rustmail-update.path). RustMail has no access to Docker or to this script: the file's
# content is never read, so the only thing it can ask for is "update". The result goes to
# status/result, which the container sees read-only.
#
#   update.sh STATE_DIR [compose options…] -- [services…]
#
# Logs: journalctl -u rustmail-update
set -Eeuo pipefail
export HOME="${HOME:-/root}"

# In a function so that bash has read it whole before `git pull` replaces this file.
main() {
  local state="$1" deploy opts=() services=() before after cid health=""
  shift
  while [[ $# -gt 0 && "$1" != "--" ]]; do opts+=("$1"); shift; done
  [[ $# -gt 0 ]] && shift
  services=("$@")
  deploy="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

  result() {
    printf '%s\n' "$*" > "$state/status/.result"
    chmod 644 "$state/status/.result"
    mv -f "$state/status/.result" "$state/status/result"
    echo "$*"
  }
  fail() { result "failed $*"; exit 1; }
  trap 'fail "unexpected error (journalctl -u rustmail-update)"' ERR

  # First of all: systemd would start this again if the request were still there.
  rm -rf -- "$state/request/update"
  result running

  cd "$deploy"
  git pull --ff-only --quiet || echo "The repository could not be updated (local changes?): only the images are."
  running_image() {
    local id
    id="$(docker compose ps -q rustmail)"
    [[ -z "$id" ]] || docker inspect --format '{{.Image}}' "$id"
  }
  before="$(running_image)"
  docker compose "${opts[@]}" pull --quiet || fail "the new images could not be downloaded"
  docker compose "${opts[@]}" up -d "${services[@]}" || fail "the containers could not be started"
  after="$(running_image)"
  [[ "$before" != "$after" ]] || fail "the image is the same as before: is RUSTMAIL_IMAGE pinned in deploy/.env?"
  cid="$(docker compose ps -q rustmail)"
  for _ in $(seq 1 60); do
    health="$(docker inspect --format '{{if .State.Health}}{{.State.Health.Status}}{{else}}{{.State.Status}}{{end}}' "$cid" 2>/dev/null || true)"
    [[ "$health" == "healthy" ]] && break
    sleep 3
  done
  [[ "$health" == "healthy" ]] || fail "the new version is not responding (docker compose logs rustmail)"
  result "done"
}

main "$@"
exit
