#!/usr/bin/env bash
# Behaviour examples for build-archive.sh and check-archive.sh, run
# against a stand-in executable. The zip needs pwsh and unzip.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failures=0

# expect <description> <expected exit code> <command...>
expect() {
  local description="$1" expected="$2"
  shift 2
  local actual=0
  "$@" >"$work/out" 2>"$work/err" || actual=$?
  if [ "$actual" -ne "$expected" ]; then
    echo "FAIL: $description (exit $actual, expected $expected)"
    sed 's/^/  stderr: /' "$work/err"
    failures=$((failures + 1))
  else
    echo "ok: $description"
  fi
}

check() {
  local description="$1"
  shift
  if "$@" >/dev/null 2>&1; then
    echo "ok: $description"
  else
    echo "FAIL: $description"
    failures=$((failures + 1))
  fi
}

# refused <description> <reason> <archive>: check-archive.sh exits 1 and
# names the reason
refused() {
  expect "$1" 1 bash "$here/check-archive.sh" "$3"
  check "  and the message says: $2" grep -qF "$2" "$work/err"
}

mkdir "$work/bin"
printf '#!/bin/sh\necho stand-in\n' >"$work/bin/runex"
cp "$work/bin/runex" "$work/bin/runex.exe"
chmod 0755 "$work/bin/runex"

for case in "runex tar.gz" "runex.exe zip"; do
  read -r executable extension <<<"$case"
  archive="$work/dist/runex-some-target.$extension"
  expect "$executable is packed into a $extension" 0 \
    bash "$here/build-archive.sh" "$work/bin/$executable" some-target "$work/dist"
  check "build-archive.sh prints the archive's path" grep -qxF "$archive" "$work/out"
  expect "the $extension holds $executable and both license files" 0 \
    bash "$here/check-archive.sh" "$archive"
done

# pack <name> <file...>: a tar.gz of files in $work/parts
mkdir "$work/parts"
cp "$work/bin/runex" "$repo/LICENSE" "$repo/THIRD_PARTY_LICENSES.md" "$work/parts/"
pack() {
  local name="$1"
  shift
  tar -C "$work/parts" -czf "$work/$name.tar.gz" "$@"
}

pack no-license runex THIRD_PARTY_LICENSES.md
refused "an archive without LICENSE is refused" "LICENSE is missing or empty" "$work/no-license.tar.gz"
pack no-notice runex LICENSE
refused "an archive without THIRD_PARTY_LICENSES.md is refused" \
  "THIRD_PARTY_LICENSES.md is missing or empty" "$work/no-notice.tar.gz"
pack no-executable LICENSE THIRD_PARTY_LICENSES.md
refused "an archive without the executable is refused" "runex is missing or empty" "$work/no-executable.tar.gz"
printf 'no interpreter line\n' >"$work/parts/runex"
chmod 0644 "$work/parts/runex"
pack not-executable runex LICENSE THIRD_PARTY_LICENSES.md
refused "an archive whose runex cannot be run is refused" "runex is not executable" "$work/not-executable.tar.gz"
: >"$work/parts/runex"
pack empty-executable runex LICENSE THIRD_PARTY_LICENSES.md
refused "an archive with an empty executable is refused" "runex is missing or empty" "$work/empty-executable.tar.gz"
cp "$work/bin/runex" "$work/parts/runex"
: >"$work/parts/LICENSE"
pack empty-license runex LICENSE THIRD_PARTY_LICENSES.md
refused "an archive with an empty LICENSE is refused" "LICENSE is missing or empty" "$work/empty-license.tar.gz"
cp "$repo/LICENSE" "$work/parts/LICENSE"
echo "changed" >>"$work/parts/LICENSE"
pack other-text runex LICENSE THIRD_PARTY_LICENSES.md
refused "a license file that differs from the repository's is refused" \
  "LICENSE differs" "$work/other-text.tar.gz"

expect "a missing executable is not packed" 1 \
  bash "$here/build-archive.sh" "$work/bin/absent" some-target "$work/absent"
check "and leaves no archive" test ! -e "$work/absent/runex-some-target.tar.gz"

# The release workflow runs only on a tag, so what it calls is read here.
release="$repo/.github/workflows/release.yml"
check "the release workflow packs with build-archive.sh" \
  grep -qE '^ *archive="\$\(bash packaging/archive/build-archive\.sh ' "$release"
check "the release workflow opens each archive with check-archive.sh" \
  grep -qE '^ *bash packaging/archive/check-archive\.sh ' "$release"

if [ "$failures" -ne 0 ]; then
  echo "$failures check(s) failed"
  exit 1
fi
echo "all checks passed"
