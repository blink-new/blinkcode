#!/usr/bin/env bash
# Publishes the packed packages from the one job that may: scripts/npm-release.sh <folder>
# npm trades the run's identity for a token that lives minutes (trusted publishing), so none is stored.
# The job holds these files and nothing that was installed: an install script there could publish in our name.
# What npm has already is left out, so a run that broke off can be started again.
# DRY_RUN=true goes as far as npm accepting this workflow for each package, and sends nothing.
set -euo pipefail
cd "$1"
sha256sum --check --strict SHA256SUMS
MAIN=blinkdotnew-blinkcode-[0-9]*.tgz
NAME=blinkcode-[0-9]*.tgz
# The programs first: nobody may find a version that has none for their system. The bare name comes last.
shopt -s nullglob
PROGRAMS=(blinkdotnew-blinkcode-{darwin,linux,win32}-*.tgz)
[ "${#PROGRAMS[@]}" = 6 ] || { echo "::error::There are ${#PROGRAMS[@]} programs and not 6"; exit 1; }

LOG=$(mktemp)
for FILE in "${PROGRAMS[@]}" $MAIN $NAME; do
  ID=$(tar -xzOf "$FILE" package/package.json | node -p 'const p = JSON.parse(require("fs").readFileSync(0, "utf8")); `${p.name}@${p.version}`')
  if [ "${DRY_RUN:-false}" = true ]; then
    # --force skips only npm's own check that the version is new.
    npm publish "./$FILE" --ignore-scripts --access public --dry-run --force --loglevel verbose > "$LOG" 2>&1 || { grep "npm error" "$LOG"; exit 1; }
    grep -q "oidc Successfully retrieved and set token" "$LOG" || {
      grep "npm verbose oidc" "$LOG" || true
      echo "::error::npm does not accept this workflow for $ID. Repository, workflow file and environment must match its trusted publisher exactly."
      exit 1
    }
    echo "npm accepts this workflow for $ID. Nothing was published."
  elif npm view "$ID" version > /dev/null 2>&1; then
    echo "$ID is on npm already."
  else
    npm publish "./$FILE" --ignore-scripts --access public
  fi
done
