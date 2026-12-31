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

# Browsers keep their logins under many names, so what counts is the file and not the folder: a database of
# cookies or passwords. A name alone could be anybody's file.
logins() {
  find "$HOME" -xdev -type f \( -name Cookies -o -name 'Login Data' -o -name cookies.sqlite -o -name logins.json \) -print0 |
    while IFS= read -r -d '' file; do
      if [ "${file##*/}" = logins.json ]; then
        grep -q '"encryptedPassword"\|"nextId"' "$file" || continue
      else
        [ "$(head -c 15 "$file" | tr -d '\0')" = "SQLite format 3" ] || continue
      fi
      printf '%s\0' "$file"
    done
}

if [ "${1:-}" != --look ]; then
  logins | while IFS= read -r -d '' file; do
    [ -e "$file" ] || continue # Its browser is gone already.
    folder=$(dirname "$file") above=$(dirname "$file")
    # All profiles of a browser lie in one folder, beside a file that lists them.
    while [ "$above" != "$HOME" ] && [ "$above" != / ]; do
      if [ -e "$above/Local State" ] || [ -e "$above/profiles.ini" ]; then folder=$above; fi
      above=$(dirname "$above")
    done
    if [ "$folder" = "$HOME" ]; then rm -f "$file" && continue; fi
    # A browser that still runs with it would write it anew.
    pkill -f -- "$folder" || true
    rm -rf "$folder"
  done
fi

left=$(logins | tr '\0' '\n')
if [ -n "$left" ]; then
  printf 'refusing: a browser has its logins here:\n%s\n' "$left" >&2
  exit 1
fi
