#!/usr/bin/env bash
# Installs what the sandbox needs on Ubuntu, and lets bubblewrap make user namespaces, which
# Ubuntu forbids programs since 23.10. This is what `blinkcode` tells a person to do there.
set -euo pipefail

sudo apt-get update -qq
sudo apt-get install -y -qq bubblewrap apparmor-profiles python3-pytest >/dev/null
if [ "$(cat /proc/sys/kernel/apparmor_restrict_unprivileged_userns 2>/dev/null)" = 1 ]; then
  sudo ln -sf /usr/share/apparmor/extra-profiles/bwrap-userns-restrict /etc/apparmor.d/
  sudo systemctl reload apparmor
fi
bwrap --version
