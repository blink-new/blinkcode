#!/usr/bin/env bash
# Removes the logins of every browser below the home folder, and fails when one is left. With --look it only looks.
# NEVER FOR YOUR OWN COMPUTER. It is for machines on which agents are tried out: none of them may find an account to
# act on. A machine that has slept gets it again before anything else, so it asks for nothing but what every Linux has.
set -euo pipefail

if [ ! -f /etc/throwaway-machine ]; then
  echo "no-browser-logins.sh deletes the cookies, the saved passwords and the whole profiles of all browsers on the machine it runs on." >&2
  echo "Nothing was changed, because this machine isn't marked as one to throw away; only for such a machine, mark it with: sudo touch /etc/throwaway-machine" >&2
  exit 1
fi

# A login can lie in a folder that is closed to this user, so everything runs as root where that asks for no password.
# Nothing here may read the input: it is the list of files, or this script itself when it comes through a pipe.
root() {
  if [ "$(id -u)" != 0 ] && sudo -n true 2> /dev/null < /dev/null; then sudo -n "$@"; else "$@"; fi < /dev/null
}

# What can't be read could hide a login, so it is refused by name. What is gone by the time it is read can't.
search() {
  local missed
  {
    missed=$(root env LC_ALL=C find "$HOME" -xdev -type f \
      \( -name Cookies -o -name 'Login Data' -o -name cookies.sqlite -o -name logins.json \) -print0 2>&1 >&3) && return
  } 3>&1
  missed=$(grep -v ': No such file or directory$' <<< "$missed") || return 0
  printf "refusing: a browser could have its logins where this can't look; delete it if nobody needs it:\n%s\n" "$missed" >&2
  return 1
}

# Browsers keep their logins under many names, so what counts is the file and not the folder: a database of
# cookies or passwords. A name alone could be anybody's file.
logins() {
  search |
    while IFS= read -r -d '' file; do
      if [ "${file##*/}" = logins.json ]; then
        root grep -q '"encryptedPassword"\|"nextId"' "$file" || continue
      else
        [ "$(root head -c 15 "$file" | tr -d '\0')" = "SQLite format 3" ] || continue
      fi
      printf '%s\0' "$file"
    done
}

if [ "${1:-}" != --look ]; then
  logins | while IFS= read -r -d '' file; do
    root test -e "$file" || continue # Its browser is gone already.
    folder=$(dirname "$file") above=$(dirname "$file")
    # All profiles of a browser lie in one folder, beside a file that lists them.
    while [ "$above" != "$HOME" ] && [ "$above" != / ]; do
      if root test -e "$above/Local State" || root test -e "$above/profiles.ini"; then folder=$above; fi
      above=$(dirname "$above")
    done
    if [ "$folder" = "$HOME" ]; then root rm -f "$file" && continue; fi
    # A browser that still runs with it would write it anew.
    root pkill -f -- "$folder" || true
    root rm -rf "$folder"
  done
fi

left=$(logins | tr '\0' '\n')
if [ -n "$left" ]; then
  printf 'refusing: a browser has its logins here:\n%s\n' "$left" >&2
  exit 1
fi
