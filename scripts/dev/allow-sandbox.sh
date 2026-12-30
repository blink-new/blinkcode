#!/usr/bin/env bash
# Installs what the sandbox needs on Ubuntu, and lets bubblewrap make user namespaces, which
# Ubuntu forbids programs since 23.10. This is what `blinkcode` tells a person to do there.
set -euo pipefail

sudo apt-get update -qq
sudo apt-get install -y -qq bubblewrap apparmor-profiles python3-pytest >/dev/null 2>&1
works() { bwrap --unshare-user --unshare-net --ro-bind / / true; }
if ! works; then
  profile=/etc/apparmor.d/bwrap-userns-restrict
  [ -e "$profile" ] || sudo ln -s /usr/share/apparmor/extra-profiles/bwrap-userns-restrict "$profile"
  sudo apparmor_parser -r "$profile"
  works
fi
echo "$(bwrap --version) works on $(. /etc/os-release && echo "$PRETTY_NAME"), Linux $(uname -r)"
