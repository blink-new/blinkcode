#!/usr/bin/env bash
# Makes the release on GitHub: scripts/github-release.sh <folder with its files> <version> <commit> <file with the notes>
#
# Nobody can change a release once it is public. So it is filled as a draft, loaded back and compared, and only then
# made public. Started again after it broke off, it begins with a new draft. A public one is left as it is.
# GITHUB_REPOSITORY says where. DRY_RUN=true stops before it is public, and takes the draft away.
set -euo pipefail
FOLDER=$1 VERSION=$2 COMMIT=$3 NOTES=$4 TAG=v$2 REPOSITORY=${GITHUB_REPOSITORY:-blink-new/blinkcode}

drafts() { gh api --paginate "repos/$REPOSITORY/releases" --jq ".[] | select(.tag_name == \"$TAG\" and .draft) | .id"; }
forget_drafts() { for ID in $(drafts); do gh api -X DELETE "repos/$REPOSITORY/releases/$ID"; done; }

if [ "$(gh api "repos/$REPOSITORY/releases/tags/$TAG" --jq .draft 2> /dev/null)" = false ]; then
  echo "$TAG is public already."
  exit 0
fi
(cd "$FOLDER" && sha256sum --check --quiet --strict SHA256SUMS)
forget_drafts

# A tag with a message, on the commit that was built. One that is there has to be on the same.
if FOUND=$(gh api "repos/$REPOSITORY/commits/$TAG" --jq .sha 2> /dev/null); then
  [ "$FOUND" = "$COMMIT" ] || { echo "::error::$TAG is on $FOUND and not on $COMMIT"; exit 1; }
elif [ "${DRY_RUN:-}" != true ]; then
  ID=$(gh api "repos/$REPOSITORY/git/tags" -f tag="$TAG" -f message="Blink Code $VERSION" -f object="$COMMIT" -f type=commit --jq .sha)
  gh api "repos/$REPOSITORY/git/refs" -f ref="refs/tags/$TAG" -f sha="$ID" > /dev/null
fi

PREVIEW=()
[[ $VERSION != *-* ]] || PREVIEW=(--prerelease)
gh release create "$TAG" --repo "$REPOSITORY" --draft --target "$COMMIT" --title "Blink Code $VERSION" \
  --notes-file "$NOTES" ${PREVIEW[@]+"${PREVIEW[@]}"}
# One by one, because a line that breaks off takes only one file with it then.
for FILE in "$FOLDER"/*; do
  for TRY in 1 2 3 4 5 6; do
    gh release upload "$TAG" "$FILE" --repo "$REPOSITORY" --clobber && continue 2
    echo "$(basename "$FILE"): try $TRY broke off"
    sleep 5
  done
  echo "::error::$(basename "$FILE") could not be sent. Nothing is public."
  exit 1
done
ID=$(drafts)
[ "$(wc -w <<< "$ID")" -eq 1 ] || { echo "::error::There are $(wc -w <<< "$ID") drafts for $TAG"; exit 1; }

# What GitHub has now, and not what we meant to send.
BACK=$(mktemp -d)
gh api "repos/$REPOSITORY/releases/$ID" --jq '.assets[] | "\(.id) \(.name)"' | while read -r ASSET NAME; do
  gh api -H 'Accept: application/octet-stream' "repos/$REPOSITORY/releases/assets/$ASSET" > "$BACK/$NAME"
done
diff -r "$FOLDER" "$BACK" || { echo "::error::GitHub has other files than we sent. The draft stays, for a look."; exit 1; }

if [ "${DRY_RUN:-}" = true ]; then
  forget_drafts
  echo "Everything fits. Nothing was made public."
  exit 0
fi
gh api -X PATCH "repos/$REPOSITORY/releases/$ID" -F draft=false -f make_latest=legacy --jq '"Public: \(.html_url), immutable: \(.immutable)"'
