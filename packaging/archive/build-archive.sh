#!/usr/bin/env bash
# Pack a built executable for a GitHub release, together with the
# license files that must go with it.
#
# Usage: build-archive.sh <executable> <target> <output directory>
#
# Writes runex-<target>.zip for an .exe and runex-<target>.tar.gz for any
# other executable, and prints the path. The files sit at the top of the
# archive: installers look for the executable there.
set -euo pipefail

executable="$1" target="$2" out="$3"
repo="$(cd "$(dirname "$0")/../.." && pwd)"
if [ ! -f "$executable" ]; then
  echo "build-archive.sh: no executable at $executable" >&2
  exit 1
fi

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
cp "$repo/LICENSE" "$repo/THIRD_PARTY_LICENSES.md" "$stage/"
mkdir -p "$out"

case "$executable" in
  *.exe)
    archive="$out/runex-$target.zip"
    cp "$executable" "$stage/runex.exe"
    (cd "$stage" && pwsh -NoProfile -Command 'Compress-Archive -Path * -DestinationPath packed.zip')
    mv "$stage/packed.zip" "$archive"
    ;;
  *)
    archive="$out/runex-$target.tar.gz"
    install -m 0755 "$executable" "$stage/runex"
    tar -C "$stage" -czf "$archive" runex LICENSE THIRD_PARTY_LICENSES.md
    ;;
esac
echo "$archive"
