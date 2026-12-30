#!/usr/bin/env bash
# Feeds tools/check-behaviour-table.sh small tables and saved cargo test
# lists, and checks that it fails, naming the row, on each kind of bad
# pin, and passes on a correct table. No cargo build and no repo file
# is touched.
#
# Usage: tools/check-behaviour-table.test.sh
# BT_CHECK names another checker to test (default: the one beside this).
set -euo pipefail

check="${BT_CHECK:-$(cd "$(dirname "$0")" && pwd)/check-behaviour-table.sh}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failed=0

# The list `cargo test --color never -- --list --format terse` prints.
cat >"$work/all" <<'LIST'
     Running unittests src/main.rs (target/debug/deps/runex-0)
app::doctor::tests::doctor_unit: test
app::other::tests::other_unit: test
     Running tests/alpha.rs (target/debug/deps/alpha-0)
alpha_one: test
alpha_skipped: test
     Running tests/beta.rs (target/debug/deps/beta-0)
beta_one: test
     Running tests/gamma.rs (target/debug/deps/gamma-0)
   Doc-tests runex
LIST
printf '     Running tests/alpha.rs (target/debug/deps/alpha-0)\nalpha_skipped: test\n' >"$work/ignored"
: >"$work/none"
# The same lists as cargo prints them on Windows, with backslash paths.
sed 's|Running tests/|Running tests\\|; s|src/main.rs|src\\main.rs|' "$work/all" >"$work/all-win"
sed 's|Running tests/|Running tests\\|' "$work/ignored" >"$work/ignored-win"
# On unix, beta has a unix-only test too.
awk '{ print } /^beta_one: test$/ { print "unix_only: test" }' "$work/all" >"$work/all-unix"

table() { # rows as `ID|pins`
  printf '| ID | Given | When | Then | Source | Pinned by | Today |\n|---|---|---|---|---|---|---|\n'
  for r in "$@"; do printf '| %s | g | w | t | s | %s | matches |\n' "${r%%|*}" "${r#*|}"; done
}
good_rows=('E-01|tests/alpha.rs::alpha_one, ::alpha_one'
  'E-02|src/app/doctor.rs::doctor_unit'
  'M-01|[unix] tests/beta.rs::unix_only, [windows] tests/beta.rs::beta_one')

# expect NAME STATUS LINE -- ENV...
#   STATUS 0: the checker exits 0 and prints LINE as a whole line.
#   STATUS 1: the checker exits 1 and prints a line containing LINE.
expect() {
  local name="$1" want="$2" text="$3"; shift 4
  local out status=0 match=-qF
  [ "$want" = 0 ] && match=-qxF
  out="$(env BT_OS=windows BT_LIST_ALL="$work/all" BT_LIST_IGNORED="$work/ignored" \
    BT_NOT_RUN_HERE="$work/none" BT_TABLE="$work/table" "$@" bash "$check" 2>&1)" || status=$?
  if [ "$status" = "$want" ] && grep $match -- "$text" <<<"$out"; then
    echo "ok   $name (exit $status): $(grep -F -- "$text" <<<"$out" | head -1)"
  else
    echo "FAIL $name (exit $status, wanted $want and \"$text\"):"; sed 's/^/     /' <<<"$out"
    failed=1
  fi
}

pass="3 rows of $work/table pinned by tests that run on windows"
table "${good_rows[@]}" >"$work/table"
expect "correct table" 0 "$pass" --
expect "Running lines with Windows backslash paths" 0 "$pass" -- \
  BT_LIST_ALL="$work/all-win" BT_LIST_IGNORED="$work/ignored-win"
expect "[unix] pin that runs on unix" 0 "3 rows of $work/table pinned by tests that run on unix" -- \
  BT_OS=unix BT_LIST_ALL="$work/all-unix"
expect "[unix] pin missing from the unix list" 1 "M-01: [unix] tests/beta.rs::unix_only: not a running test here" -- \
  BT_OS=unix

table "${good_rows[@]}" 'E-03|tests/alpha.rs::only_in_a_comment' >"$work/table"
expect "pin absent from the list" 1 "E-03: tests/alpha.rs::only_in_a_comment: not a running test here" --
expect "a failure says which cell to edit" 1 "fix: edit the \"Pinned by\" cell of each row named above in $work/table" --

table "${good_rows[@]}" 'E-03|tests/alpha.rs::alpha_skipped' >"$work/table"
expect "pin only in the ignored list" 1 "E-03: tests/alpha.rs::alpha_skipped: not a running test here" --

table "${good_rows[@]}" 'E-03|tests/beta.rs::alpha_one' >"$work/table"
expect "pin in the wrong binary" 1 "E-03: tests/beta.rs::alpha_one: not a running test here" --

table "${good_rows[@]}" 'E-03|tests/nope.rs::alpha_one' >"$work/table"
expect "pin in no binary" 1 "E-03: tests/nope.rs::alpha_one: no test binary has this source" --

table "${good_rows[@]}" 'E-03|src/app/doctor.rs::other_unit' >"$work/table"
expect "src pin in another module" 1 "E-03: src/app/doctor.rs::other_unit: not a running test here" --

table "${good_rows[@]}" 'E-03|tests/beta.rs::unix_only' >"$work/table"
expect "unix-only test without [unix] on windows" 1 "E-03: tests/beta.rs::unix_only: not a running test here" --

table "${good_rows[@]}" 'E-03|[unix] tests/beta.rs::unix_only' >"$work/table"
expect "row with no pin on this OS" 1 "E-03: no pin runs on windows and the row is not in NOT_RUN_HERE" --
printf 'E-03 windows a reason\n' >"$work/allow"
expect "same row listed in NOT_RUN_HERE" 0 "4 rows of $work/table pinned by tests that run on windows" -- BT_NOT_RUN_HERE="$work/allow"

table "${good_rows[@]}" >"$work/table"
printf 'E-01 all\n' >"$work/allow"
expect "NOT_RUN_HERE entry without reason" 1 'NOT_RUN_HERE: want `ID platform reason`: E-01 all' -- BT_NOT_RUN_HERE="$work/allow"
printf 'E-99 all no test yet\n' >"$work/allow"
expect "NOT_RUN_HERE entry for a missing row" 1 "NOT_RUN_HERE names E-99, which is not a row" -- BT_NOT_RUN_HERE="$work/allow"
printf 'E-01 windows no test here\n' >"$work/allow"
expect "NOT_RUN_HERE entry for a row that runs" 1 "E-01: has a pin that runs on windows" -- BT_NOT_RUN_HERE="$work/allow"

# Coloured `Running` lines: cargo colours them unless told `--color never`.
# A fake cargo colours exactly then, so the checker passes only if it
# asks for no colour.
mkdir "$work/bin"
cat >"$work/bin/cargo" <<SH
#!/usr/bin/env bash
src="$work/all"; case " \$* " in *" --ignored "*) src="$work/ignored" ;; esac
case " \$* " in *" --color never "*) cat "\$src" ;;
  *) e="\$(printf '\\033')"
    sed "s/^\\( *\\)\\(Running\\)/\$e[1m\$e[92m\\1\\2\$e[0m/; s/^\\( *\\)\\(Doc-tests\\)/\$e[1m\$e[92m\\1\\2\$e[0m/" "\$src" ;; esac
SH
chmod +x "$work/bin/cargo"
table "${good_rows[@]}" >"$work/table"
expect "checker run with cargo, which colours unless --color never" 0 "$pass" -- \
  BT_LIST_ALL= BT_LIST_IGNORED= PATH="$work/bin:$PATH"
"$work/bin/cargo" test -- --list >"$work/coloured"
"$work/bin/cargo" test -- --list --ignored >"$work/coloured-ignored"
expect "coloured Running lines" 1 "E-01: tests/alpha.rs::alpha_one: no test binary has this source" -- \
  BT_LIST_ALL="$work/coloured" BT_LIST_IGNORED="$work/coloured-ignored"

exit "$failed"
