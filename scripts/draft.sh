#!/usr/bin/env bash
# Keeps one draft release with the newest package: scripts/draft.sh X.Y.Z COMMIT [publish]
#
# Needs gh with GH_TOKEN and GH_REPO. Words written by hand above the mark in a draft are kept.
set -euo pipefail
cd "$(dirname "$0")/.."
version=$1 commit=$2 then=${3:-}
tag=v$version
package=dist/Kovan-$version.zip
mark='<!-- Below this line the text is written by the release workflow. -->'
new=$(mktemp)

state=$(gh release view "$tag" --json isDraft --jq .isDraft 2>/dev/null || echo none)
if [ "$state" = false ]; then
  echo "$tag is published already" >&2
  exit 1
fi

# Drafts this script made for a version that is no longer the next one. Their own words move on.
own=
while read -r old; do
  [ -n "$old" ] || continue
  body=$(gh release view "$old" --json body --jq .body | tr -d '\r')
  [[ $body == *"$mark"* ]] || continue
  own=${body%%"$mark"*}
  if [ "$old" != "$tag" ]; then
    gh release delete "$old" --yes
  fi
done <<< "$(gh release list --limit 50 --json tagName,isDraft --jq '.[] | select(.isDraft) | .tagName')"

{
  printf '%s%s\n\n' "$own" "$mark"
  bash scripts/notes.sh "$version" "$GH_REPO"
} > "$new"

if [ "$state" = true ]; then
  gh release edit "$tag" --title "Kovan $version" --target "$commit" --notes-file "$new"
  gh release upload "$tag" "$package" --clobber
else
  gh release create "$tag" "$package" --draft --title "Kovan $version" --target "$commit" --notes-file "$new"
fi
if [ "$then" = publish ]; then
  gh release edit "$tag" --draft=false --latest
fi
