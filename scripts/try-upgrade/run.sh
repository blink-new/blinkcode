#!/usr/bin/env bash
# Tries a program with what an earlier version from npm has left, and the earlier one with what the new one leaves:
#   scripts/try-upgrade/run.sh <program> [0.1.3]
# Only as a fresh user of a machine to throw away: it installs the earlier version, writes settings and ends programs.
# It needs npm, python3 and tmux. The model is a scripted one on this machine, and nobody signs in.
set -uo pipefail
NEW=$(realpath "$1") OLD=${2:-0.1.3} HERE=$(dirname "$(realpath "$0")")
DATA=~/.local/share/blinkcode SETTINGS=~/.config/blinkcode/settings.json ASKED=$(mktemp) KEPT=$(mktemp -d) FAILED=0
[ ! -e "$DATA" ] && [ ! -e "$SETTINGS" ] || { echo "This user has used Blink Code already. Take a fresh one."; exit 2; }
# A build for tests asks before it touches the keychain.
export PATH=~/.local/bin:$PATH OWN_KEY=k TERM=xterm-256color LANG=C.UTF-8 BLINKCODE_TEST_KEYCHAIN=none
npm config set prefix ~/.local && npm install -g "blinkcode@$OLD" > /dev/null || exit 2
mkdir -p ~/.config/blinkcode ~/work && cd ~/work
echo '{"model": "own:test", "providers": {"own": {"baseUrl": "http://127.0.0.1:18413/v1", "protocol": "chat", "apiKeyEnv": "OWN_KEY"}}}' > "$SETTINGS"
python3 "$HERE/model.py" "$ASKED" &
trap 'kill %1; tmux kill-server 2> /dev/null' EXIT
sleep 1

check() { # <what> <command …>: says whether the command finds it
  local WHAT=$1; shift
  if "$@" > /dev/null; then echo "ok      $WHAT"; else echo "FAILED  $WHAT"; FAILED=1; fi
}
asks() { timeout 40 "$@" 2>&1 | tail -n 3; } # one prompt without a screen
was_sent() { # <word …>: the last request has all of them
  local WORD
  for WORD in "$@"; do tail -n 1 "$ASKED" | grep -qF "$WORD" || return 1; done
}
keep() { rm -rf "$KEPT/data"; cp -r "$DATA" "$KEPT/data"; }
back() { rm -rf "$DATA"; cp -r "$KEPT/data" "$DATA"; }
screen() { # <program> [argument]: starts it, and waits until it stands still
  tmux -f /dev/null new-session -d -s trial -x 110 -y 40 "'$1' ${2:-}; sleep 60"; sleep 5
}
types() { tmux send-keys -t trial -l "$1"; sleep .5; tmux send-keys -t trial Enter; sleep 1.5; }
shows() { tmux capture-pane -p -t trial | grep -F "$1"; }
ends() { types /exit; tmux kill-server 2> /dev/null; sleep 1; }

asks blinkcode -p "the older work" > /dev/null; keep
check "-p --continue goes on with a session of $OLD" grep -F "Went on." <<< "$(asks "$NEW" -p --continue "once more")"
check "with what was said in it" was_sent "once more" "the older work"
back; screen "$NEW" --continue
check "the screen goes on with it" shows "the older work"
check "and speaks of no other model" bash -c '! tmux capture-pane -p -t trial | grep -E "as before, but|not signed in"'
ends; back

screen blinkcode; types "the newer work, be killed"; tmux kill-server 2> /dev/null; sleep 1; keep
check "$OLD was killed in the middle of a session" grep -rlF "the newer work" "$DATA/sessions"
asks blinkcode -p --continue "once more" > /dev/null
echo "        $OLD itself, without a screen: $(was_sent "once more" "the newer work" && echo "finds it" || echo "loses it")"
back; screen blinkcode --continue
echo "        $OLD itself, on the screen: $(shows "the newer work" > /dev/null && echo "finds it" || echo "loses it")"; ends
back; asks "$NEW" -p --continue "once more" > /dev/null
check "--continue goes on with the session that was killed" was_sent "once more" "the newer work"
back; check "the list has both" bash -c "'$NEW' sessions list | grep -F 'the newer work' && '$NEW' sessions list | grep -F 'the older work'"

rm -rf "$DATA"; asks "$NEW" -p "made by the new one" > /dev/null
screen "$NEW" --continue; types "said on the screen"; types "/rename my trial"; types "/mode plan"; types "!echo hello"; types "/fork"; types "said in the copy"; ends
LINES=$(cat "$DATA"/sessions/*/*.jsonl | wc -l); keep
asks blinkcode -p --continue "said by $OLD" > /dev/null
check "$OLD goes on with a session of the new one" was_sent "said by $OLD" "said in the copy"
check "and has added to it, and taken nothing away" test "$(cat "$DATA"/sessions/*/*.jsonl | wc -l)" -gt "$LINES"
screen blinkcode --continue; check "its screen shows all of it" shows "said in the copy"; ends
asks "$NEW" -p --continue "said at the end" > /dev/null
check "and the new one goes on once more" was_sent "said at the end" "said by $OLD"

# At Blink the new one names the provider in the file, and 0.1.3 never did.
rm -rf "$DATA"; echo '{}' > "$SETTINGS"
export BLINK_API_KEY=blnk_ak_$(printf 'a%.0s' {1..32}) BLINK_APIS_URL=http://127.0.0.1:18413 BLINK_APP_URL=http://127.0.0.1:18413
asks "$NEW" -p "asked at Blink" > /dev/null; keep
check "the new one names Blink in the file" grep -rE '"provider": ?"blink"' "$DATA/sessions"
asks blinkcode -p --continue "said by $OLD" > /dev/null
check "$OLD goes on with a session at Blink" was_sent "said by $OLD" "asked at Blink"
back; screen blinkcode --continue
check "its screen shows it" shows "asked at Blink"
types "said on its screen"; check "and goes on with it" was_sent "said on its screen" "asked at Blink"; ends
asks "$NEW" -p --continue "said at the end" > /dev/null
check "and the new one goes on once more at Blink" was_sent "said at the end" "said on its screen"
exit "$FAILED"
