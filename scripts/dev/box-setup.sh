#!/usr/bin/env bash
# Prepares a fresh cloud Linux box for building and testing Blink Code.
# NEVER FOR YOUR OWN COMPUTER: it removes every login first, because a tested agent must never find an account to act on.
set -euo pipefail

if [ ! -f /etc/throwaway-machine ]; then
  echo "box-setup.sh deletes every login on the machine it runs on: ~/.ssh, ~/.aws, ~/.kube, ~/.config/gh, ~/.claude, ~/.codex, the cookies and passwords of all browsers, and more." >&2
  echo "Nothing was changed, because this machine isn't marked as one to throw away; only for such a machine, mark it with: sudo touch /etc/throwaway-machine" >&2
  exit 1
fi

pkill -f '[c]hrome' || true
rm -rf ~/.config/gh ~/.git-credentials ~/.netrc ~/.npmrc ~/.aws ~/.azure ~/.kube ~/.docker \
  ~/.config/gcloud ~/.vercel ~/.local/share/com.vercel.cli ~/.config/com.vercel.cli ~/.config/blink \
  ~/.claude ~/.claude.json ~/.codex ~/.gemini ~/.config/opencode ~/.local/share/opencode \
  ~/.config/google-chrome ~/.config/chromium ~/.config/op ~/.ssh
"$(dirname "$0")/no-browser-logins.sh"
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
"$(dirname "$0")/no-browser-logins.sh" --look
echo "ready: $(cargo --version), $(cargo nextest --version | head -1)"
