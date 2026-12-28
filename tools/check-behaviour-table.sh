#!/usr/bin/env bash
# Ties every row of docs/behaviour-table.md to tests the harness runs on
# this platform. The test list comes from `cargo test -- --list`, so a
# test inside a comment, a string or a `#[cfg]` that is off here is not
# in it; `--ignored --list` removes the ignored ones.
#
# A pin is `path::test_name` with the path relative to runex/:
#   tests/foo.rs::name      a test of the `foo` test binary
#   src/a/b.rs::name        a unit test under module `a::b` of the runex binary
#   tests/*_x.rs::name      the test in every test binary the glob matches
#   , ::other               another test in the file of the pin before
# `[unix] ` or `[windows] ` before the path limits the pin (and the `::`
# pins that follow it) to that platform; elsewhere it is not required.
#
# Fails when a pin that should run here is not in the list, or when a
# row has no pin that runs here and is not in NOT_RUN_HERE below.
#
# Usage: tools/check-behaviour-table.sh   (from anywhere in the repo)
# Extra arguments go to `cargo test` before `--`.
#
# For tools/check-behaviour-table.test.sh, these environment variables
# replace inputs; unset, the defaults above apply:
#   BT_TABLE          the table (default docs/behaviour-table.md)
#   BT_LIST_ALL       saved output of `--list`; with BT_LIST_IGNORED,
#   BT_LIST_IGNORED   saved output of `--ignored --list`; cargo is not run
#   BT_OS             unix or windows (default: from uname)
#   BT_NOT_RUN_HERE   a file replacing the NOT_RUN_HERE list
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

case "${BT_OS:+bt-$BT_OS}${BT_OS:-$(uname -s)}" in
  bt-unix*) os=unix ;;
  bt-windows*) os=windows ;;
  bt-*) echo "BT_OS must be unix or windows" >&2; exit 2 ;;
  Linux | Darwin) os=unix ;;
  MINGW* | MSYS* | CYGWIN*) os=windows ;;
  *) echo "unknown platform: $(uname -s)" >&2; exit 2 ;;
esac

# Rows allowed to have no pin that runs on a platform: `ID platform reason`,
# platform `all`, `unix` or `windows`.
NOT_RUN_HERE='
E-25 windows the PTY harnesses run on unix only
E-26 windows the nu integration tests run on unix only
E-29 windows the bash integration tests run on unix only
E-30 windows the PTY harnesses run on unix only
M-14 windows mode 444 is a unix permission
M-15 windows mode 444 and 600 are unix permissions
M-17 windows the hard-link test is unix only
M-23 windows init tests that edit an rc file would reach the real profile on Windows (#37)
M-24 windows init tests that edit an rc file would reach the real profile on Windows (#37)
M-25 windows init tests that edit an rc file would reach the real profile on Windows (#37)
M-26 windows init tests that edit an rc file would reach the real profile on Windows (#37)
M-27 windows init tests that edit an rc file would reach the real profile on Windows (#37)
M-35 windows an unreadable directory needs unix modes
D-14 windows an unreadable file needs unix modes
'

table="${BT_TABLE:-$root/docs/behaviour-table.md}"
if [ -n "${BT_LIST_ALL:-}" ] || [ -n "${BT_LIST_IGNORED:-}" ]; then
  cp "${BT_LIST_ALL:?BT_LIST_ALL is needed with BT_LIST_IGNORED}" "$work/all"
  cp "${BT_LIST_IGNORED:?BT_LIST_IGNORED is needed with BT_LIST_ALL}" "$work/ignored"
else
  (cd "$root" &&
    cargo test --locked --color never "$@" -- --list --format terse >"$work/all" 2>&1 &&
    cargo test --locked --color never "$@" -- --list --format terse --ignored >"$work/ignored" 2>&1)
fi

# One line per running test: `<source of its binary> <test path>`.
list_tests() {
  awk '
    /^ *Running / {
      src = ($2 == "unittests") ? $3 : $2
      gsub(/\\/, "/", src)
      next
    }
    / *Doc-tests / { src = "doc"; next }
    /: test$/ { sub(/: test$/, ""); print src " " $0 }
  ' "$1" | sort -u
}
list_tests "$work/all" >"$work/all.tests"
list_tests "$work/ignored" >"$work/ignored.tests"
comm -23 "$work/all.tests" "$work/ignored.tests" >"$work/running"
# Every test binary, those with no test on this platform too.
awk '/^ *Running / { s = ($2 == "unittests") ? $3 : $2; gsub(/\\/, "/", s); print s }' \
  "$work/all" | sort -u >"$work/sources"
if [ ! -s "$work/running" ]; then
  echo "cargo test --list produced no tests:" >&2
  cat "$work/all" >&2
  exit 2
fi

if [ -n "${BT_NOT_RUN_HERE:-}" ]; then
  cp "$BT_NOT_RUN_HERE" "$work/allow"
else
  printf '%s\n' "$NOT_RUN_HERE" >"$work/allow"
fi

awk -v os="$os" -v label="${BT_TABLE:-docs/behaviour-table.md}" -v allowfile="$work/allow" '
  function glob_to_re(g,   re) {
    re = g
    gsub(/\./, "\\.", re)
    gsub(/\*/, "[^/]*", re)
    return "^" re "$"
  }
  # Is test `name` from pin file `file` in the running list?
  # Sets `matched` to the number of binaries the file names.
  function runs(file, name,   mod, found, re, s, t, k, p) {
    matched = 0
    if (file ~ /^src\//) {
      matched = 1
      mod = file
      sub(/^src\//, "", mod)
      sub(/\.rs$/, "", mod)
      sub(/\/mod$/, "", mod)
      gsub(/\//, "::", mod)
      for (k in exact) {
        split(k, p, SUBSEP)
        if (p[1] != "src/main.rs") continue
        t = p[2]
        if (index(t, mod "::") == 1 && (t == mod "::" name || t ~ ("::" name "$")))
          return 1
      }
      return 0
    }
    re = glob_to_re(file)
    found = 1
    for (s in sources) {
      if (s !~ re) continue
      matched++
      if (!((s, name) in exact) && !has_suffix(s, name)) found = 0
    }
    return matched > 0 && found
  }
  function has_suffix(s, name,   k, p) {
    for (k in exact) {
      split(k, p, SUBSEP)
      if (p[1] == s && p[2] ~ ("::" name "$")) return 1
    }
    return 0
  }
  FILENAME == allowfile {
    if (NF == 0) next
    if (NF < 3 || $2 !~ /^(all|unix|windows)$/) { print "NOT_RUN_HERE: want `ID platform reason`: " $0; bad++; next }
    allow[$1, $2] = 1
    allowed_id[$1] = 1
    next
  }
  FILENAME ~ /sources$/ { sources[$1] = 1; next }
  FILENAME ~ /running$/ {
    exact[$1, $2] = 1
    next
  }
  # docs/behaviour-table.md
  /^(```|~~~)/ { fence = !fence; next }
  fence { next }
  /^\| [EMD]-[0-9][0-9] \|/ {
    line = $0
    gsub(/\\\|/, "\001", line)
    n = split(line, cell, "|")
    id = cell[2]; gsub(/ /, "", id)
    pins = cell[7]
    file = ""; mark = ""; here = 0
    while ((at = index(pins, "::")) > 0) {
      before = substr(pins, 1, at - 1)
      if (match(before, /[A-Za-z0-9_\/.*-]+$/)) {
        file = substr(before, RSTART)
        lead = substr(before, 1, RSTART - 1)
        mark = ""
        if (lead ~ /\[unix\] $/) mark = "unix"
        else if (lead ~ /\[windows\] $/) mark = "windows"
      }
      pins = substr(pins, at + 2)
      match(pins, /^[A-Za-z0-9_]*/)
      name = substr(pins, 1, RLENGTH)
      if (file == "" || name == "") {
        print id ": a pin without a file or a test name: " file "::" name
        bad++
        continue
      }
      if (mark != "" && mark != os) continue
      if (runs(file, name)) {
        here++
      } else {
        why = matched ? "not a running test here" : "no test binary has this source"
        print id ": " (mark ? "[" mark "] " : "") file "::" name ": " why
        bad++
      }
    }
    if (!here && !((id, "all") in allow) && !((id, os) in allow)) {
      print id ": no pin runs on " os " and the row is not in NOT_RUN_HERE"
      bad++
    }
    if (here && ((id, "all") in allow || (id, os) in allow)) {
      print id ": has a pin that runs on " os "; take it out of NOT_RUN_HERE"
      bad++
    }
    rows++
    seen[id] = 1
    next
  }
  END {
    for (a in allowed_id) if (!(a in seen)) { print "NOT_RUN_HERE names " a ", which is not a row"; bad++ }
    if (bad) {
      print bad " problem(s) in " label " on " os
      print "fix: edit the \"Pinned by\" cell of each row named above in " label ", or list the row in NOT_RUN_HERE in tools/check-behaviour-table.sh with a reason"
      exit 1
    }
    print rows " rows of " label " pinned by tests that run on " os
  }
' "$work/allow" "$work/sources" "$work/running" "$table"
