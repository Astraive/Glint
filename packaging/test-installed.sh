#!/usr/bin/env bash
# Uses an installed Glint the way its user does (COR-008, REL-004, REL-005):
# first start, the entry for the sign-in, opting out, uninstalling. Linux and
# macOS. It changes the account that runs it, so it is for a throwaway one.
#
#   test-installed.sh PROGRAMS ENTRY CONFIG DATA SIGN_IN [ARGUMENT...]
#
# PROGRAMS is the directory of the programs, ENTRY the file that starts Glint
# at sign-in, CONFIG and DATA are Glint's directories, and SIGN_IN is a command
# that starts ENTRY like the desktop does.
set -euo pipefail

programs=$1 entry=$2 config=$3 data=$4
shift 4
sign_in=("$@")
unset GLINT_HOME
log=$(mktemp)

fail() {
  echo "FAILED: $*"
  cat "$log"
  exit 1
}

running() { "$programs/glint" --require-core theme list >/dev/null 2>&1; }

wait_for_core() {
  for _ in $(seq 100); do
    running && return
    sleep 0.2
  done
  fail 'the core did not start'
}

start() {
  "$programs/glint-daemon" </dev/null >"$log" 2>&1 &
  wait_for_core
}

[ "$(id -u)" != 0 ] || fail 'run it as an ordinary user'
[ ! -e "$entry" ] || fail 'there is an entry before the first start'

start
grep -F "$programs/glint-daemon" "$entry" >/dev/null || fail 'the entry does not start this program'
echo "ok: the first start adds $entry"
"$programs/glint-daemon" --stop
running && fail 'the core still runs'

"${sign_in[@]}"
wait_for_core
owner=$(ps -axo uid=,comm= | awk '$2 ~ /glint-daemon$/ {print $1}')
[ "$owner" = "$(id -u)" ] || fail "the core runs as user $owner"
echo "ok: the entry starts one core, as user $owner"
"$programs/glint-daemon" --stop

mkdir -p "$config"
printf '[app]\nstartup = "manual"\n' >"$config/config.toml"
start
[ ! -e "$entry" ] || fail 'the entry is still there with startup = "manual"'
echo 'ok: startup = "manual" removes the entry'
"$programs/glint-daemon" --stop
rm "$config/config.toml"

start
[ -e "$entry" ] || fail 'the entry did not come back'
"$programs/glint-daemon" --uninstall
[ ! -e "$entry" ] || fail '--uninstall left the entry'
running && fail '--uninstall left the core running'
[ -f "$data/glint.sqlite3" ] || fail '--uninstall removed the user data'
echo 'ok: --uninstall stops the core, removes the entry and keeps the user data'

# What packaging/README.md says for a user who wants these gone as well.
chmod -R u+w "$data"
rm -r "$data"
rm -rf "$config"
[ ! -e "$data" ] || fail 'the user data is still there'
echo 'ok: the themes and settings go too when the user wants that'
