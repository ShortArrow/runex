#!/usr/bin/env bash
# Open a release archive and fail unless it holds the executable and the
# repository's license files.
#
# Usage: check-archive.sh <archive>
set -euo pipefail

archive="$1"
repo="$(cd "$(dirname "$0")/../.." && pwd)"
opened="$(mktemp -d)"
trap 'rm -rf "$opened"' EXIT

case "$archive" in
  *.zip)
    executable=runex.exe
    # Git Bash on the Windows runner has no unzip.
    cp "$archive" "$opened/packed.zip"
    (cd "$opened" && pwsh -NoProfile -Command 'Expand-Archive -Path packed.zip -DestinationPath .')
    ;;
  *)
    executable=runex
    tar -C "$opened" -xzf "$archive"
    ;;
esac

status=0
fail() {
  echo "$archive: $1" >&2
  status=1
}
[ -s "$opened/$executable" ] || fail "$executable is missing or empty"
case "$executable" in
  *.exe) ;;
  *) [ -x "$opened/$executable" ] || fail "$executable is not executable" ;;
esac
for file in LICENSE THIRD_PARTY_LICENSES.md; do
  if [ ! -s "$opened/$file" ]; then
    fail "$file is missing or empty"
  elif ! cmp -s "$repo/$file" "$opened/$file"; then
    fail "$file differs from the repository's"
  fi
done
exit "$status"
