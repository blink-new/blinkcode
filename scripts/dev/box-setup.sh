#!/usr/bin/env bash
# Prepares a fresh cloud Linux box for building and testing Blink Code.
# Removes every login first: a tested agent must never find an account to act on.
set -euo pipefail

pkill -f '[c]hrome' || true
rm -rf ~/.config/gh ~/.git-credentials ~/.netrc ~/.npmrc ~/.aws ~/.azure ~/.kube ~/.docker \
  ~/.config/gcloud ~/.vercel ~/.local/share/com.vercel.cli ~/.config/com.vercel.cli ~/.config/blink \
  ~/.claude ~/.claude.json ~/.codex ~/.gemini ~/.config/opencode ~/.local/share/opencode \
  ~/.config/google-chrome ~/.config/chromium ~/.config/op ~/.ssh
# Browsers keep their logins under many names, so what counts is the file and not the folder: a database of
# cookies or passwords. A name alone could be anybody's file.
browser_logins() {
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
browser_logins | while IFS= read -r -d '' file; do
  [ -e "$file" ] || continue # Its browser is gone already.
  folder=$(dirname "$file") above=$(dirname "$file")
  # All profiles of a browser lie in one folder, beside a file that lists them.
  while [ "$above" != "$HOME" ] && [ "$above" != / ]; do
    if [ -e "$above/Local State" ] || [ -e "$above/profiles.ini" ]; then folder=$above; fi
    above=$(dirname "$above")
  done
  if [ "$folder" = "$HOME" ]; then rm -f "$file"; else rm -rf "$folder"; fi
done
git config --global --unset-all credential.helper || true
git config --global --remove-section 'credential.https://github.com' 2>/dev/null || true
git config --global --remove-section 'credential.https://gist.github.com' 2>/dev/null || true

sudo apt-get update -qq
sudo apt-get install -y -qq build-essential golang-go pkg-config clang mold cmake musl-tools bubblewrap socat tmux ripgrep jq hyperfine python3 python3-pytest >/dev/null

if ! command -v cargo >/dev/null && [ ! -x ~/.cargo/bin/cargo ]; then
  curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal -c rustfmt -c clippy >/dev/null
fi
. ~/.cargo/env
command -v cargo-nextest >/dev/null || curl -fsSL https://get.nexte.st/latest/linux | tar xz -C ~/.cargo/bin
command -v cargo-insta >/dev/null || curl -fsSL https://github.com/mitsuhiko/insta/releases/latest/download/cargo-insta-x86_64-unknown-linux-gnu.tar.xz | tar xJ --strip-components=1 -C ~/.cargo/bin --wildcards '*/cargo-insta'

# The user a live agent runs as: empty home, no sudo, no logins.
id tester >/dev/null 2>&1 || sudo useradd -m -s /bin/bash tester
for tool in gh vercel npm; do
  if sudo -u tester -H bash -lc "command -v $tool >/dev/null && { [ $tool = gh ] && gh auth status || $tool whoami; }" >/dev/null 2>&1; then
    echo "refusing: $tool is signed in for the tester user" >&2; exit 1
  fi
done
left=$(browser_logins | tr '\0' '\n')
if [ -n "$left" ]; then
  printf 'refusing: a browser still has its logins here:\n%s\n' "$left" >&2; exit 1
fi
echo "ready: $(cargo --version), $(cargo nextest --version | head -1)"
