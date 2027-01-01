#!/usr/bin/env bash
# Fetches the public skills and plugins of skills.tsv and plugins.tsv into a folder, each at its commit.
# They are files from strangers: run this only on a machine without logins, and what they bring only
# as the user `tester`. usage: fetch.sh <folder>
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$1/repos" "$1/skills"
to=$(cd "$1" && pwd)
export GIT_TERMINAL_PROMPT=0 GIT_LFS_SKIP_SMUDGE=1 GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null

# One repository: only the folders with skills, or everything when a plugin of it is wanted.
one() {
  local repo=$1 commit=$2 folder="$to/repos/${1/\//__}"
  [ "$(git -C "$folder" rev-parse HEAD 2>/dev/null)" = "$commit" ] && return
  rm -rf "$folder" && git init -q "$folder" && cd "$folder"
  git remote add origin "https://github.com/$repo"
  if ! grep -q "^$repo	" "$here/plugins.tsv"; then
    awk -F'\t' -v repo="$repo" '$1 == repo { print "/" $3 "/" }' "$here/skills.tsv" > .git/wanted
    git config remote.origin.promisor true
    git config remote.origin.partialclonefilter blob:none
    git sparse-checkout set --no-cone --stdin < .git/wanted
    git fetch -q --depth 1 --filter=blob:none origin "$commit"
  else
    git fetch -q --depth 1 origin "$commit"
  fi
  git -c advice.detachedHead=false checkout -q FETCH_HEAD
}
export -f one; export here to
cat "$here/skills.tsv" "$here/plugins.tsv" | grep -v '^#' | cut -f1,2 | sort -u |
  xargs -P 8 -L 1 bash -c 'one "$0" "$1" || { echo "not fetched: $0" >&2; exit 1; }'

grep -v '^#' "$here/skills.tsv" | while IFS=$'\t' read -r repo _ folder; do
  name=$(basename "$folder")
  [ -d "$to/skills/$name" ] || cp -a "$to/repos/${repo/\//__}/$folder" "$to/skills/$name"
done
echo "$(ls "$to/skills" | wc -l) skills, $(grep -vc '^#' "$here/plugins.tsv") plugins"
