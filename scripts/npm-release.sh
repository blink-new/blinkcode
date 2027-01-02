#!/usr/bin/env bash
# Publishes the packed packages from the one job that may: scripts/npm-release.sh <folder>
# npm trades the run's identity for a token that lives minutes (trusted publishing), so none is stored.
# The job holds these files and nothing that was installed: an install script there could publish in our name.
# What npm has already is left out, so a run that broke off can be started again.
# DRY_RUN=true goes as far as npm accepting this workflow for each package, and sends nothing.
set -euo pipefail
cd "$1"
sha256sum --check --strict SHA256SUMS
shopt -s nullglob
PROGRAMS=(blinkdotnew-blinkcode-{darwin,linux,win32}-*.tgz)
# With the command. The short name is the one people hear of.
STARTERS=(blinkcode-[0-9]*.tgz blinkdotnew-blinkcode-[0-9]*.tgz)
[ "${#PROGRAMS[@]}" = 6 ] || { echo "::error::There are ${#PROGRAMS[@]} programs and not 6"; exit 1; }
[ "${#STARTERS[@]}" = 2 ] || { echo "::error::There are ${#STARTERS[@]} packages with the command and not 2"; exit 1; }

REGISTRY=${REGISTRY:-https://registry.npmjs.org}
# npm's servers around the world may repeat an answer for so long (`cache-control: max-age=300`).
CACHED=${CACHED:-300}
# npm has shown a program up to a quarter of an hour late. The job has an hour.
PATIENCE=${PATIENCE:-1800}
STEP=${STEP:-10}
LOG=$(mktemp)

id_of() {
  tar -xzOf "$1" package/package.json | node -p 'const p = JSON.parse(require("fs").readFileSync(0, "utf8")); `${p.name}@${p.version}`'
}

# Whether npm itself has it, and not what one of its servers remembers: no two addresses are the same.
is_there() {
  local NAME=${1%@*} VERSION=${1##*@}
  curl -fsS --max-time 20 -H 'accept: application/vnd.npm.install-v1+json' \
    "$REGISTRY/${NAME/\//%2f}?past-the-cache=$RANDOM$RANDOM" 2> /dev/null |
    node -e 'const p = JSON.parse(require("fs").readFileSync(0, "utf8") || "{}"); process.exit(p.versions?.[process.argv[1]] ? 0 : 1)' "$VERSION"
}

send() {
  local ID
  ID=$(id_of "$1")
  if [ "${DRY_RUN:-false}" = true ]; then
    # --force skips only npm's own check that the version is new.
    npm publish "./$1" --ignore-scripts --access public --dry-run --force --loglevel verbose > "$LOG" 2>&1 || { grep "npm error" "$LOG"; exit 1; }
    grep -q "oidc Successfully retrieved and set token" "$LOG" || {
      grep "npm verbose oidc" "$LOG" || true
      echo "::error::npm does not accept this workflow for $ID. Repository, workflow file and environment must match its trusted publisher exactly."
      exit 1
    }
    echo "npm accepts this workflow for $ID. Nothing was published."
  elif is_there "$ID"; then
    echo "$ID is on npm already."
  elif npm publish "./$1" --ignore-scripts --access public > "$LOG" 2>&1; then
    echo "Sent $ID."
  else
    cat "$LOG"
    grep -qi "publish over" "$LOG" || exit 1
    echo "$ID was sent before, and npm doesn't show it yet."
  fi
}

# The programs first. An installation that finds the command and not yet its program ends well, and then
# nothing starts. So the command waits until each program is there, and until no server can still answer
# from the time before.
for FILE in "${PROGRAMS[@]}"; do send "$FILE"; done
IS_NEW=false
for FILE in "${STARTERS[@]}"; do is_there "$(id_of "$FILE")" || IS_NEW=true; done
if [ "$IS_NEW" = true ] && [ "${DRY_RUN:-false}" != true ]; then
  for FILE in "${PROGRAMS[@]}"; do
    ID=$(id_of "$FILE")
    until is_there "$ID"; do
      if [ "$SECONDS" -gt "$PATIENCE" ]; then
        echo "::error::npm doesn't give out $ID yet. Nothing with the command was published. Start this job again later."
        exit 1
      fi
      sleep "$STEP"
    done
    echo "npm gives out $ID."
  done
  echo "Waiting $CACHED seconds, until every server of npm has to look again."
  sleep "$CACHED"
fi
for FILE in "${STARTERS[@]}"; do send "$FILE"; done
