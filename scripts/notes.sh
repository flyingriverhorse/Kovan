#!/usr/bin/env bash
# What changed since the last release, as the text of the next one: scripts/notes.sh X.Y.Z owner/name
set -euo pipefail
cd "$(dirname "$0")/.."
version=$1 repository=$2
last=$(git describe --tags --abbrev=0 --match 'v[0-9]*' 2>/dev/null || true)

echo "## Download"
echo
echo "**[Kovan-$version.zip](https://github.com/$repository/releases/download/v$version/Kovan-$version.zip)** for Windows 10 and 11."
echo "Unpack it anywhere and open \`kovan.exe\`. If you have Kovan already, it offers this version by itself."
echo
if [ -z "$last" ]; then
  echo "The first release."
  exit 0
fi
echo "## Changes"
echo
git log --no-merges --format='- %s' "$last..HEAD"
echo
echo "[Everything since $last](https://github.com/$repository/compare/$last...v$version)"
