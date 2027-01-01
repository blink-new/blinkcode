#!/usr/bin/env bash
# Fetches public skills and plugins and runs every one through the real program, with a scripted model.
# Their files are only touched as the user `tester`, who has no logins, and without any of our variables.
# usage: run.sh [folder for the files] [folder for the tables]    needs: cargo, python3 with yaml, sudo
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
to=${1:-/var/tmp/blinkcode-real}
cd "$here/../.."
bash "$here/fetch.sh" "$to"
python3 -I "$here/expect.py" "$to"
cp "$here/known.tsv" "$to/known.tsv"
id tester >/dev/null 2>&1 || sudo useradd -m -s /bin/bash tester
built=$(cargo test --locked -p blinkcode --test real --no-run --message-format=json 2>/dev/null |
  python3 -Ic 'import json, sys
for line in sys.stdin:
    one = json.loads(line)
    if one.get("executable") and one["target"]["name"] == "real": print(one["executable"])')
# The user `tester` has to reach the program, which lies in a folder of ours.
for folder in "$built" "$PWD/target/debug/blinkcode"; do
  while [ "$folder" != / ]; do sudo chmod o+rx "$folder"; folder=$(dirname "$folder"); done
done
out=$(sudo -u tester mktemp -d /tmp/blinkcode-real.XXXXXX)
code=0
(cd / && sudo -u tester env -i HOME=/home/tester USER=tester PATH=/usr/local/bin:/usr/bin:/bin TMPDIR="$out" \
  BLINKCODE_REAL="$to" "$built" --ignored --nocapture) || code=$?
if [ -n "${2:-}" ]; then
  mkdir -p "$2"
  for table in places skills plugins; do sudo cat "$out/real-$table.tsv" > "$2/real-$table.tsv" || true; done
  sudo rm -rf "$out"
  out=$2
fi
echo "tables in $out"
exit "$code"
