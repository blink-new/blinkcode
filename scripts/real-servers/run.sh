#!/usr/bin/env bash
# Tries the MCP servers people use, as the user `tester`, who owns nothing. `ONLY=git,time` tries some.
# Needs scripts/real-servers/setup.sh first. The results go to the file named by RESULTS, and a server that does
# something else than the list says is one of them. This fails only when there are none.
set -euo pipefail
cd "$(dirname "$0")/../.."
id tester >/dev/null 2>&1 || sudo useradd -m -s /bin/bash tester
# Built outside of the home folder, which stays closed to the tester.
export CARGO_TARGET_DIR=${REAL_SERVERS_TARGET:-/var/tmp/blinkcode-real-servers}
mkdir -p "$CARGO_TARGET_DIR" && chmod 755 "$CARGO_TARGET_DIR"
test=$(cargo test --locked -p blinkcode --test real_servers --no-run --message-format json 2>/dev/null |
  jq -r 'select(.target.name == "real_servers" and .executable) | .executable')
results=${RESULTS:-/tmp/real-servers.json}
sudo rm -f /tmp/real-servers-of-tester.json
cd /tmp
sudo -u tester -H env ONLY="${ONLY:-}" RESULTS=/tmp/real-servers-of-tester.json PATH="/usr/local/bin:/usr/bin:/bin" \
  "$test" --ignored --nocapture || echo "Not all did what the list says, or it broke off." >&2
sudo cp /tmp/real-servers-of-tester.json "$results"
sudo chmod a+r "$results"
