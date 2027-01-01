# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- Changed `runex precache --shell pwsh` to omit U+0085, U+2028, and
  U+2029 from printed values, causing affected `when_command_exists`
  names to miss the cache and be looked up again.

### Fixed

- In nu, pressing Space after a flag, a joined emoji or a combining mark
  put the space too far left, inside the word, and the rule did not
  expand. runex counted characters, while nu counts grapheme clusters
  (what a reader sees as one character). The nu script needs no new
  `runex init nu`.
- In clink, pressing Space on a line with a non-ASCII character before the
  cursor put the cursor in the wrong place. It could land in the middle of
  a character, so the next typed text broke that character. Typing
  `echo あ gst` gave a damaged line. With the cursor inside the line, the
  space itself could go in the wrong place. runex read and wrote clink's
  cursor as a character count, while clink counts bytes. Lines containing
  only ASCII were unaffected. The clink script needs no new
  `runex init clink`.
- On X11, nu users with wl-clipboard installed can paste through the
  next provider when `wl-paste` cannot reach Wayland. It used to treat
  that failure as an empty clipboard and paste nothing.
- `runex add` names the rule it refuses by the number it would get,
  counted from 1: `runex add "" x` on a config with one rule says
  `abbr rule #2: key is empty`. It used to say `abbr rule #0` whatever
  the config held. On a missing or unloadable config, `add` now reports
  that before checking the key, expand or `--when` values.
- `runex remove` refuses a read-only config (mode 444) with
  "Permission denied", as `runex add` does. It used to rewrite the file
  and leave it writable (mode 644). On a writable config the rewritten
  file now keeps its permission bits, so a mode-600 config stays 600.
- `runex init <shell>` with a shell name runex does not support (e.g.
  `runex init fish`) fails before asking about or creating the config
  file. It used to create the config first and then fail, leaving the
  file behind.
- `runex init` no longer prints "Try `gst<Space>` — it should expand"
  and a reload step when the user declined the shell-integration
  prompt. It says integration was not installed and to run
  `runex init <shell>` again.
- Every `runex doctor` row that names an `[[abbr]]` rule counts rules
  from 1, as its own message (`rule #1`) and the config reference do.
  These rows counted from 0, so one run could call the first rule
  `abbr[1]` in one row and `abbr[0]` in another. Scripts that match
  `runex doctor --json` names need the new numbers:
  - `abbr[N].empty_key` → `abbr[N+1].empty_key`
  - `abbr[N].self_loop` → `abbr[N+1].self_loop`
  - `abbr[N].blank_expand` → `abbr[N+1].blank_expand`
  - `strict.unreachable.abbr[N]` → `strict.unreachable.abbr[N+1]`
  - `strict.unknown_field.abbr[N].<field>` →
    `strict.unknown_field.abbr[N+1].<field>`

  `config_validation.abbr[N].<field>` already counted from 1 and is
  unchanged.
- `runex which <key>` prints `<key>  [skipped: expand is blank]` when
  the only matching rule's expansion is empty once `{}` is removed.
  It printed `<key>: no rule found`, as if no rule matched.
- `runex which` lists the missing `when_command_exists` commands in
  the order the config gives them. The order changed from one run to
  the next.
- On Windows, the reload line `runex init bash` and `runex init zsh`
  print can be pasted into the shell: `source C:/Users/me/.bashrc`.
  It was written with backslashes, which bash removes, so the file
  was not found. A path with a space or another special character is
  quoted.
- `runex doctor` pads each status tag to the width of `[ERROR]` followed
  by one space, so check names start in one column. The colour codes
  were counted in the width, so no padding was applied.
- `runex init pwsh` prints a reload step that dot-sources the profile
  file it wrote, as a quoted path. It used to print `. $PROFILE`,
  which names a different file in Windows PowerShell 5.1 or when the
  Documents folder is redirected; that file may not exist.
- runex doubles the curly single quotes U+2018, U+2019, U+201A and
  U+201B, as it doubles the ASCII quote, when it writes a path inside a
  PowerShell single-quoted string: the cache path in the pwsh profile
  line and the runex binary path in the pwsh integration script.
  PowerShell ends a single-quoted string at those characters too, so a
  path containing one, such as a home folder named `o’neil`, broke those
  lines. `runex init` does not rewrite a profile line it wrote before; to
  repair one, delete the `# runex-init` line and the line after it from
  the pwsh profile, then run `runex init pwsh` again.
- Fixed `runex precache --shell pwsh` to double curly single quotes
  U+2018, U+2019, U+201A, and U+201B in printed values, matching ASCII
  quote escaping and preventing syntax errors for such command names in
  `when_command_exists`.
- A failed command prints `error: <message>` on stderr. It printed
  Rust's debug form instead, such as `Error: "failed to load config
  …"` with quotes, or `Error: Store(Io(Os { code: 13, … }))` for a
  config file runex could not write.
- `runex config type`, `runex doctor --verbose` and a failed command's
  error drop a carriage return that does not end a CRLF line, so text
  in the config file cannot overwrite what the terminal already shows.
  CRLF files print unchanged.
- `runex export nu` no longer panics when `[keybind.trigger]` sets
  `nu = "shift-space"`, the setting the recipes suggest for pasting in
  nu. It built the bash, zsh, pwsh and clink bindings too, and their
  key tables had no entry for Shift+Space.
- A `"shift-space"` trigger for pwsh binds Shift+Space, as the docs
  say it does; `runex export pwsh` panicked. For bash, zsh and clink,
  which cannot name the key, the export binds no trigger and
  `runex doctor` warns under `keybind.trigger`; those exports panicked
  too.
- Text that runex places into one shell's script, such as a `--bin`
  path or an abbreviation's expansion in the bash script, keeps another
  shell's template placeholder (for example `{NU_BIN}`) as written.
  It was replaced a second time.
- From Git Bash, runex detects bash. It detected pwsh: Git Bash passes
  `$SHELL` to Windows programs as a path ending in `bash.exe`, the name
  did not match, and detection fell back to `PSModulePath`. This
  changes `runex init` without a shell name, which set up pwsh, and
  `expand`, `which`, `list` and `timings` without `--shell`, which
  applied pwsh's rules. A pwsh started from inside Git Bash inherits
  `$SHELL` and is now detected as bash; name the shell there
  (`runex init pwsh`).
- `runex init nu` writes to the `env.nu` nushell loads. On Windows and
  macOS without `XDG_CONFIG_HOME` it wrote to
  `~/.config/nushell/env.nu`, which nushell does not load there, so the
  integration never loaded. The file is now `env.nu` in `$XDG_CONFIG_HOME/nushell` when
  that variable holds an absolute path, else in `%APPDATA%\nushell` on
  Windows, `~/Library/Application Support/nushell` on macOS and
  `~/.config/nushell` elsewhere. `runex doctor` checks the same file,
  and warns under `integration:nu:former_location` when the old file
  still holds the runex lines.
- The line `runex init nu` writes no longer stops nushell from loading
  `env.nu` when the cache file is missing. Nushell resolves `source`
  while it parses the file, so the `if (… | path exists)` around it
  guarded nothing. The new line checks in a `const` and sources `null`
  when the cache is absent, which needs nushell 0.102 or later.
  `runex init` does not rewrite a line it wrote before: `runex doctor`
  warns under `integration:nu` when the old line is present and prints
  its replacement.
- `runex doctor --strict` accepts `[keybind.paste_intercept]`. It
  reported the table, which the reference documents, as an unknown
  field.

### Docs

- The install guide and README describe installing from the APT
  repository at `pkg.shortarrow.jp`, which serves runex 0.1.21 and
  later for amd64 and arm64 (#65).
- `docs/prior-art.md` describes the fish and zsh-abbr abbreviations
  that runex reinvents, and what it adds to them.
- `docs/design.md` states the reasons behind the shell integration
  cache, the hex buffer transport, pattern keys, blank expansions and
  the Linux CI image in the present tense, and the user guides, PRD
  and source comments point there instead of at the decision records.

### Internal

- CI lints the Dockerfiles with hadolint. Both Dockerfiles run their
  `RUN` steps under `pipefail`, so a failed download fails the build,
  and the VHS demo image is pinned to v0.12.1.
- Every module sits in one of the source layers, and an architecture
  test fails on a file outside them. Shell alias reading moved to
  `infra::shell_alias`, the doctor check that reports a key colliding
  with an alias to `app::shell_alias_conflicts`, the Windows PATH
  probe to `infra::win_path`, and the output formatting to
  `cmd::format`.
- CI builds the API docs, private items included, on Linux, macOS and
  Windows, and fails on a doc link to an item that does not exist.

## [0.1.21] - 2026-10-20

### Changed

- **A rule whose expansion is blank no longer erases the token (#52).**
  An `expand` that is empty or only whitespace once the cursor
  placeholder is removed, such as `"{}"` or `" {} "`, used to replace
  the typed token with nothing on every shell but Git Bash. Such a rule
  is now skipped in every phase: the next rule with a matching key is
  tried, and otherwise the trigger key inserts a plain space. This also
  covers a `{number}` rule whose unit is whitespace and a glob or regex
  rule whose captures are whitespace. `runex doctor` warns about a rule
  that is blank for every token it matches (`abbr[N].blank_expand`),
  and `runex which --why` says when a rule was skipped because its
  expansion is blank. ADR 0006 records the decision.
- **Documentation rewritten against the current behaviour.**
  `docs/setup.md` now describes the static-cache layout that `runex
  init` actually writes (the versioned header, Windows and Unix cache
  paths, the PowerShell 7 profile path, `runex config reload`, the
  `integration:<shell>:cache` doctor rows) instead of the pre-0.1.16
  `eval "$(runex export <shell>)"` form; `docs/config-reference.md`
  shows the pwsh hook output as the double-quoted literal it became
  in #21, dates the `[precache]` deprecation to 0.1.12, and lists the
  `XDG_*` / `RUNEX_CLINK_LUA_PATH` variables; the README and PRD
  roadmaps drop the distribution channels that have shipped and
  record the PTY tests as done; the PRD's "<1 ms" claim now carries
  its measurement. The Japanese pages (`README.ja`, `setup.ja`,
  `recipes.ja`, `PRD.ja`, `install.ja`) were rewritten from the same
  facts and now carry the sections they were missing (recipes 6b and
  6c, badges, the cache layout). `runex config --help` mentions
  `reload`.
- **`docs/config-reference.md` says how Git Bash checks
  `when_command_exists` (#53).** Git Bash uses bash's `type -P` for the
  session, so a `.cmd`-only command counts as missing there and an
  extensionless `#!` script as found, the reverse of pwsh. Each answer
  matches what that shell can run.

### Added

- **Debian packages (#65).** Each release attaches
  `runex_<version>-1_amd64.deb` and `runex_<version>-1_arm64.deb`,
  built from the musl binaries with no `Depends`, and a `SHA256SUMS`
  covering every asset. The release workflow installs each package with
  apt, from a signed repository and as a lone file, on Debian 12,
  Ubuntu 22.04 and Ubuntu 24.04 before publishing; CI does the same on
  every pull request. These packages are what the APT repository at
  pkg.shortarrow.jp will serve.
- **Regex keys: `match = "regex"` (#20).** A rule can read its `key`
  as a regular expression, compiled with the regex-lite crate and
  anchored so it must match the whole token (`^(?:key)$`).
  In `expand`, `{1}` to `{9}` receive the numbered groups and `{name}`
  a named group; a key that does not compile (alone or anchored), has
  more than 16 groups or compiles past 64 KiB, or an `expand` that
  names a group number the key lacks, fails to load. Regex rules are
  tried after exact, `{number}` and glob rules. Ten typical regex
  rules added 50–115 µs per key press over ten exact rules (difference
  of the median `runex timings` totals in twelve comparisons of 10 runs
  each, tokens `zzz` and `kgp`, Windows 11, release build, 2026-10-01).
  They do not expand on the Git Bash bake path, and `runex doctor` on
  Windows warns when the config has one.
- **Glob keys: `match = "glob"` (#19).** A rule can read its `key` as
  a pattern where `*` matches zero or more characters and `?` exactly
  one; `{*}` in `expand` receives what the `*` matched
  (`key = "k.*"`, `expand = "kubectl {*}"` turns `k.gp` into
  `kubectl gp`). Exact and `{number}` rules are still tried first,
  whatever their position. Works on every shell, including the Git
  Bash bake path, where `?` follows bash: one byte under the C locale,
  and emoji count as two characters. Glob keys allow at most one `*`
  and reject `[ ] { } ( ) \`. `match` is now a recognised field: an `[[abbr]]` table that already
  carried an unrelated `match = ...` key, silently ignored until now,
  fails to load unless the value is `"glob"`. Decision recorded in
  ADR 0005, which also fixes the syntax for regex keys (#20).
- **`runex config reload` (#30).** Regenerates the installed shell
  integration caches (`<XDG_CACHE_HOME>/runex/integration.<ext>` for
  bash / zsh / pwsh / nu) from the config file, for the case where
  config.toml was edited by hand rather than through `runex add` /
  `remove` (which already refresh them). Reports each shell as
  refreshed, not installed, or failed; a config that does not load
  exits 1 and leaves every cache untouched. clink keeps its static
  lua file, refreshed by `runex init clink`.

### Fixed

- **Linux release binaries that start on Ubuntu 22.04 and Debian 12
  (#64).** The `linux-gnu` archives are built on a runner with glibc
  2.39 and refused to start on older distributions with ``version
  `GLIBC_2.39' not found``. Each release now also ships statically
  linked `x86_64-unknown-linux-musl` and `aarch64-unknown-linux-musl`
  archives, which start on any distribution. CI runs both on Ubuntu
  22.04 and Debian 12 and fails on any loader message. The Homebrew
  tap installs the musl archives on Linux.
- **bash, zsh, nu: a line that starts with `-` expands (#50).** The
  templates passed the buffer as `--line <buffer>`, so `runex hook` read
  a leading `-` as an option, failed, and the shell inserted a plain
  space. `-x; gst` and a rule whose key is `-n` now expand. The buffer
  is passed as one `--line=<buffer>` argument.
- **bash, zsh: a tab or a line separator in the line survives a key
  press (#51).** `runex hook` dropped ASCII control characters and
  U+2028/U+2029 from the line it wrote back but kept the cursor
  measured on the original line, so `echo<Tab>gst` became `echogst`
  and the cursor landed past the end. Control characters are now
  written as `$'\xHH'` and every other character is kept.
- **Git Bash: exact and `{number}` rules follow the same rules as the
  other shells (#47).** The bake path kept only the last rule per exact key
  and shared one condition list between all rules with that key, so a
  skipped rule (self-loop or missing command) did not fall through
  to the next one with the same key; an exact rule whose
  `when_command_exists` only listed other shells expanded anyway, and
  `{number}` rules ignored `when_command_exists` altogether. A `&` in
  a `number` unit was replaced by the matched `{number}` under bash
  5.2, and the 4096 cap on a `{number}` rule counted characters
  instead of bytes. A count with a leading zero is now decimal, as
  elsewhere: `up010` repeats the unit ten times instead of eight, and
  `up08` eight times instead of none. A `{number}` key with no prefix
  (`{number}x`) now matches on Git Bash too. `when_command_exists`
  looks only at PATH there as everywhere else (a bash builtin no longer
  counts), each command is looked up once per key press, and
  `shopt -s nocasematch` no longer affects matching. Known remaining
  difference: under the C locale Git Bash counts the cursor in bytes,
  so a line with multibyte text before the cursor can still land the
  cursor differently.
- **clink: a buffer containing a zero-width or bidi character keeps
  it, and the cursor stays in place (#36).** `lua_quote_string` dropped
  NUL, the Unicode line separators (U+0085, U+2028, U+2029) and the
  deceptive-Unicode set (RLO, BOM, ZWSP and friends) from the lua
  literal the hook writes the buffer back with. The cursor that travels
  with it is a char count taken on the buffer runex received, so every
  dropped character shortened the line while the cursor kept pointing
  at the old offset — one past the end of a line ending in such a
  character. The plain-space path was affected as much as an expansion,
  making any keystroke after a pasted zero-width space move the caret
  wrong. Those characters are now escaped as their UTF-8 bytes in
  three-digit decimal `\DDD`, the form the ASCII controls already used
  and the only one clink's Lua 5.2 accepts.
- **`runex add` now edits a symlinked config through the link on Linux
  (#34).** With `~/.config/runex/config.toml` a symlink into a dotfiles
  repository, `runex add` failed with `Too many levels of symbolic
  links` and exit 1, leaving the repository copy untouched. The append
  path applied `O_NOFOLLOW` to the path as given, while the reads and
  `runex remove` resolve the path first (the same symptom #29 reported
  for `remove`). The append now canonicalises the path before opening,
  falling back to the given path when it does not exist yet so a fresh
  config is still created.

- **PTY integration tests for zsh, nu and pwsh were passing without
  running.** The shared `expectrl` harness sent `\n` to submit a line
  and never answered the cursor-position (DSR) query that reedline and
  PSReadLine emit and block on. So `PtySession::spawn` timed out for
  every shell except bash, each test hit its `let Some(..) else`
  runtime-skip, and the suite reported green while exercising nothing
  (each file finished in exactly the 5 s timeout). The harness now
  answers DSR, submits with `\r`, serialises each bootstrap line
  against a runtime-only sync token, and matches expansion output as a
  literal substring. All four shells' keystroke tests now drive the
  real integration end to end (verified against a negative control:
  an empty config produces no expansion). Test-only change.
- **clink: a `"` in the buffer no longer breaks the hook (#22, #23).**
  The lua template embedded the raw buffer in the cmd.exe command line
  behind `io.popen`, escaping `"` as `\"`. cmd.exe has no quote escape,
  so the embedded quote closed the argument early and `2>&1` reached
  runex as an argument: every Space after a `"` (typed or pasted)
  printed a clap usage error into the prompt, and once the quote
  parity was off cmd.exe treated the rest of the buffer as a
  pipeline and ran it. The buffer now travels as `--line-hex <hex of
  the UTF-8 bytes>`, an alphabet cmd.exe passes through untouched.
  The old `%` / `!` rejection gate is gone for the same reason, so
  buffers containing those characters now expand too. The template
  gives up (literal space) above 8000 assembled characters — cmd.exe
  runs at most 8158 after `cmd /c`, measured — and does not spawn for
  an empty buffer. Pre-0.1.21 `runex init clink` output must be
  regenerated (`runex doctor` reports it). Decision recorded in ADR
  0003.
- **pwsh: a buffer starting with `~` no longer loses the cursor on
  Space (#18).** PowerShell rewrites a native-command argument that
  begins with `~` to `$HOME` even when the value comes from a
  variable, so `runex hook` received `C:\Users\me\.local\bin\claude.exe`
  while `--cursor` still counted `~\.local\bin\claude.exe`, and the
  space landed mid-path. The bootstrap now passes the buffer as one
  `--line=<value>` token, whose first character can never be `~`.
  Superseded within this release by the hex transport below (#35),
  which covers the same case.
- **pwsh: a buffer containing `"` now expands under Windows PowerShell
  5.1 (#35).** 5.1 re-quotes each native-command argument when it
  builds the child command line, and an unbalanced `"` inside the
  value breaks the parity, so the child's CRT split `--line=echo "a b"
  c` again and clap rejected the leftover `b c`. The hook exited
  non-zero and the trigger key fell back to inserting a literal space,
  which silently cost 5.1 users the expansion on most quoted lines; a
  buffer such as `echo "" c` came back with a quote missing and the
  cursor off by one. The bootstrap now sends the buffer as
  `--line-hex=<hex of the UTF-8 bytes>`, the same wire form clink uses
  (#22, #23), whose `[0-9A-F]` alphabet neither host rewrites. The
  value stays joined with `=` because 5.1 drops a separate empty
  argument. PowerShell 7 behaviour is unchanged and now has a
  regression test of its own. Decision recorded in ADR 0004.
  The cache schema version is bumped 2 → 3 so `runex doctor` reports
  every pre-existing cache as outdated and `runex init <shell>` writes
  the new template; without the bump an upgraded binary keeps running
  the old pwsh bootstrap from the cache and 5.1 users never get the fix.
- **pwsh: a multi-line buffer no longer loses its line break and
  cursor on Space (#21).** The eval text sent back to PSReadLine
  dropped every newline from the buffer (a pasted path that wraps, or
  Shift+Enter), so the replaced line was one character shorter than
  the cursor runex had computed. The line is now emitted as a
  double-quoted PowerShell literal with `` `n `` / `` `r `` escapes,
  and the typographic quotes U+201C / U+201D / U+201E, which
  PowerShell's tokenizer also treats as string delimiters, are
  escaped as well. The literal itself round-trips on Windows
  PowerShell 5.1 too, but 5.1's native-argument passing strips a `"`
  from the buffer before `runex hook` receives it, so a buffer
  containing `"` still comes back without it there; that is a
  pre-existing 5.1 limitation upstream of this fix. Fixed within this
  release by the hex transport (#35) below.
- **`runex remove` now edits a symlinked config in place (#29).**
  The atomic rewrite (temp file + rename) renamed over the config
  path itself, so when `~/.config/runex/config.toml` was a symlink
  into a dotfiles repository the link was replaced by a regular file
  holding the edited copy while the repository file kept the rule —
  from the user's side, `remove` had no effect on config.toml, and
  the two copies then drifted. The write now resolves the path first
  and renames next to the link's target, so the repository copy
  changes and the link survives. Reads already followed the symlink
  for the same dotfiles idiom. `remove` now also loads the file as a
  runex config before rewriting it, as `add` always did, so a link
  that points at a file runex would not accept is left alone. Hard
  links are not preserved (the rename replaces one name); use a
  symlink.

### Internal

- `cargo update` clears RUSTSEC-2026-0190 (anyhow) and
  RUSTSEC-2026-0205 (scc, dropped with serial_test 3.5.0).
- CI fails on clippy warnings on Linux, macOS and Windows, and the
  existing warnings are fixed.
- The ungated `init` tests no longer append to the developer's real
  `~/.bashrc` on Windows (#37).
- The PTY tests for zsh, Nushell and PowerShell now run their
  keystrokes for real, wait for the shell's prompt instead of a fixed
  600 ms, say which bootstrap step failed, and pin that a return
  reaches a slow shell as CR (#58).
- Release tags are signed (`git tag -s`).

## [0.1.20] - 2026-07-09

### Added

- **`runex config <show|type|where>` subcommands (#15).** Locate and
  inspect the active config file. Naming mirrors the OS commands
  users already know: `config where` prints the resolved config path
  (`--config` / `RUNEX_CONFIG` / default order; the path prints even
  when the file is missing, exit code 1 flags the absence, `--json`
  emits `{path, exists}`), `config type` streams the file contents
  to stdout (Windows `type` / Unix `cat` semantics, through the same
  symlink/size-cap read policy as config loading), and `config show`
  opens the file with the OS-associated application (`explorer.exe`
  / `open` / `xdg-open`, spawned detached).

### Fixed

- **`runex export` no longer rejects binary paths containing
  spaces.** `--bin` defaults to `current_exe()`, but the validator
  required every character to be printable-ASCII-non-space — so an
  install under `C:\Program Files\...` or a `C:\Users\John Doe\...`
  home made `runex export` exit 1 (while `runex init`, which never
  validated, baked the same path fine). The ASCII space is now
  allowed; control characters and non-ASCII stay rejected. Every
  shell template quotes the bin placeholder, so the space is safe to
  embed.

- **`runex add` can no longer write a config the next load
  rejects.** The append path validated the new rule's fields but not
  the aggregate constraints: a `--when` list over 64 entries, a
  10,001st rule, or an append onto a missing / `version`-less file
  (which silently created an unloadable config) all succeeded at
  write time and then failed wholesale at the next load — surfacing
  as every keypress silently falling back to a literal space. All
  three now fail up front with a specific error and leave the file
  untouched; config creation stays owned by `runex init`.

- **`runex --config <path> init <shell>` now generates the
  integration cache from `<path>`.** The non-clink install path
  resolved its config independently and ignored the `--config`
  override, so the cache body (bash bake dispatcher table, trigger
  keybinds) silently came from the default config while the seed
  file was written to `<path>`. The baked hook still resolves its
  config at runtime via `RUNEX_CONFIG` / the default path; `--config`
  at init time shapes the static parts.

### Internal

- All clippy warnings under Rust 1.91 cleared (let-chain collapses,
  `std::slice::from_ref`, cfg-gating the unix-only
  `ClipboardError::Timeout` variant, test-module placement).
- `CONTRIBUTING.md` Architecture section rewritten around the actual
  single-crate module layering (`cmd → app → domain`,
  `infra → domain`) instead of the pre-0.1.14 two-crate split.

## [0.1.19] - 2026-06-01

### Fixed

- **Git Bash bake path: argument-position tokens no longer expand
  (#9).** 0.1.17 introduced the bake-mode dispatcher to fix the
  cygwin signal loss after `bind -x` (#7), but as a carved-out
  interim trade-off the bake path expanded any trailing token that
  matched an abbreviation regardless of whether the prefix was a
  command position. Linux bash / WSL bash / zsh / pwsh / nu refused
  to expand `echo gst<Space>` because `echo ` is not a command
  position; Git Bash expanded it.

  The bake dispatcher now reproduces `domain::hook::is_command_position`
  in pure bash — a `case` statement over the four pipeline operators
  (`&&`, `||`, `|`, `;`) plus a trailing-`sudo` recursion that
  defers to the same operator check — so the bake path produces the
  same buffer rewrite as the exec path for every input. The 0.1.17
  documented trade-off no longer applies.

### Internal

- `app::bash_static_dispatcher::generate_cygwin_dispatcher` now emits
  a helper `__runex_cyg_is_command_position` and invokes it from
  `__runex_cyg_expand` before the abbreviation lookup. The trade-off
  docstring at the top of the module is replaced with a parity note
  that maps each Rust branch (`trim_trailing_spaces`,
  `ends_with_pipeline_operator`, `strip_trailing_sudo`) to its bash
  counterpart.

- The bake expand function's `prefix` computation switches from
  `${left%$token}` to a substring slice
  (`${left:0:$((${#left} - ${#token}))}`). The old form treated the
  token as a `%` glob pattern, so a token containing `?` / `*` / `[`
  would strip an unintended portion of the left side. The substring
  form is byte-faithful regardless of the token's contents.

### Tests

- 5 new unit tests in `app::bash_static_dispatcher::tests` pin
  structural invariants of the generated dispatcher (helper function
  present, every pipeline-op `case` pattern present, sudo word check
  present, command-position check runs before lookup, the prefix
  uses the substring slice rather than the `%` glob).
- 5 new Linux PTY tests in `tests/bash_cygwin_bake_pty.rs` cover
  argument position (`echo gst<Space>` does not expand) and each
  command-position prefix (`sudo`, `|`, `&&`, `;`). The 0.1.17
  trade-off pin (`cygwin_bake_expands_even_when_token_is_not_in_command_position`)
  is replaced by a positive `cygwin_bake_skips_expansion_after_echo`
  test — same input buffer, opposite expectation.
- 4 new Windows-local smoke tests in `tests/bash_gitbash_smoke.rs`
  drive `__runex_expand` with `READLINE_LINE` directly on every
  cygwin-family bash installed (Git Bash, MSYS2, optionally upstream
  Cygwin) and assert the rewritten buffer matches the exec-path
  output.
- 1 new Linux exec-path PTY test
  (`bash_pty_integration::space_does_not_expand_after_echo_argument_position`)
  mirrors the bake-path counterpart so the parity is visible in a
  single diff.

### Docs

- `docs/setup.md` / `docs/setup.ja.md` troubleshooting item 7
  ("Git Bash 0.1.17 interim trade-off") is removed — the trade-off
  no longer applies.

## [0.1.18] - 2026-05-31

### Fixed

- **Multi-byte (UTF-8) input corrupted by `runex hook` cursor
  mismatch (#6).** Every shell sends `--cursor` in its own native
  unit — bash, zsh, clink, and nu count Unicode scalar values
  (= chars); pwsh counts UTF-16 code units. The Rust hook used the
  raw value as a byte offset, which agreed by accident on pure ASCII
  but split mid-character on Japanese, emoji, or any other non-ASCII
  input. The reporter's PoC: typing `ls ./おはよう ./test1` with the
  cursor at char 10 and pressing Space inserted the space between
  「は」 and 「よ」 instead of after 「う」, and pressing Space
  repeatedly grew that misplaced gap. The same misalignment was
  surfacing as silent corruption in any expansion that ran with a
  multi-byte buffer.

  `cmd::hook` now converts the incoming cursor into a byte offset
  exactly once at the cmd/app boundary (via
  `app::hook::shell_cursor_to_byte`), and `app::hook::render`
  converts back to the shell's native unit on the way out. pwsh's
  UTF-16 path uses a separate helper so cursors landing right after
  an emoji (a surrogate pair = 2 code units) round-trip
  byte-for-byte. zsh keeps splitting `LBUFFER`/`RBUFFER` by byte
  because that's what zsh's renderer needs; the conversion only
  applies where a cursor *number* crosses the shell boundary.

  The Git Bash bake-mode dispatcher introduced in 0.1.17 is
  unaffected — it slices `${READLINE_LINE:0:READLINE_POINT}` in
  pure bash, which is char-based, so the bake path was correct
  to begin with.

### Internal

- `app::hook` gained four conversion helpers (`char_cursor_to_byte`,
  `byte_cursor_to_char`, `utf16_cursor_to_byte`, `byte_cursor_to_utf16`)
  and a dispatcher (`shell_cursor_to_byte`) used at the cmd/app
  boundary. Each is unit-tested for ASCII identity, Japanese (BMP
  3-byte), emoji (surrogate-pair / 4-byte), combining marks, RTL
  marks, NUL, empty line, past-end clamping, and round-trip
  symmetry against its inverse.

- `cmd::hook::handle` lost three near-identical `let cursor_safe =
  cursor.min(line.len()); let mut s = String::with_capacity(...);
  s.push_str(&line[..cursor_safe]); ...` blocks. The shared shape now
  lives behind `app::hook::insert_space_action(line, byte_cursor)`,
  which the oversize-line / paste-pending / config-load-failure
  short-circuits call. Tidy First refactor that ships in the same PR
  as the fix.

### Tests

- 28 new unit tests in `app::hook` (= the four conversion helpers,
  plus round-trip property tests against their inverses).
- 7 new e2e tests in `tests/cli_integration.rs::hook_*` running
  `runex hook --shell <s> --line <multibyte> --cursor <N>` for each
  of bash / zsh / pwsh / clink / nu and asserting the shell-correct
  cursor unit comes back. The bash case is the issue reporter's PoC
  verbatim; the pwsh case exercises the emoji surrogate-pair path.

## [0.1.17] - 2026-05-31

### Fixed

- **Git Bash: Ctrl+C is lost after an expansion (#7).** Under Git Bash
  (cygwin/msys bash) the readline `bind -x` handler is invoked on top
  of the cygwin signal layer. Spawning a Win32 `.exe` from inside that
  handler — which is exactly what every `runex hook` call did at
  trigger time — caused the very next `SIGINT` to be lost, so the
  user's reflexive `Ctrl+C` after an unwanted expansion no longer
  cleared the line buffer, and pressing `Enter` ran the stale
  expanded command. Reproduced on Windows 11 + Git Bash 2.50 with
  every abbreviation, regardless of cursor position or whether the
  subprocess output was consumed via `$(...)` or a temp file. The
  root cause is the spawn itself, not how the output is read.

  The bash integration cache now ships a **bake-mode dispatcher**
  selected at source time by `case "${OSTYPE-}"`. Under
  `msys*`/`cygwin*` the trigger handler resolves the abbreviation
  from a static table baked into the cache file (associative
  arrays for exact + condition + pattern rules, plus a tiny
  pure-bash renderer for `{}` cursor placement and `{number}`
  repetition). No subprocess is spawned, so the next `SIGINT`
  reaches the shell as it should and `Ctrl+C` clears the line as
  on every other platform.

### Changed

- **Shell taxonomy: `Shell::CygwinBash` variant dropped from the
  plan.** The 0.1.16 CHANGELOG mentioned that 0.1.17 would
  introduce a `Shell::CygwinBash` enum variant. After PoC we found
  the difference is purely a runtime-environment quirk, not a
  language-level shell distinction, and that taxonomy expansion
  would have pushed across the enum, config, export, init, and
  infra layers for a problem that fits in one runtime `case`
  block. The shipping approach keeps `Shell` unchanged and routes
  through `$OSTYPE` inside the cache file instead. Linux bash,
  WSL bash, zsh, pwsh, and nu users see no change.

- **Bash integration cache version bumped 1 → 2.** Caches written
  by 0.1.16 still source cleanly under 0.1.17 (the legacy exec
  path is still the `*)` arm of the `case`), but `runex doctor`
  now flags v1 caches as stale so users get nudged into
  `runex init bash` to pick up the bake dispatcher on Git Bash.

### Known interim trade-off (tracked for closure in 0.1.18)

- **Git Bash only: argument-position tokens also expand in 0.1.17.**
  The exec-path hook understood that `echo gst` does not expand
  `gst` because it is in argument position, not command position.
  The 0.1.17 bake path skips that check — re-implementing the
  state machine in pure bash is straightforward but adds enough
  surface that it was carved out into 0.1.18 so the Ctrl+C fix
  could ship first. Until 0.1.18 lands, the bake path expands
  any trailing token that matches an abbreviation regardless of
  the preceding word. Note that `docs/recipes.md`'s explicit
  command-position rules (`sudo gst`, tokens after `|`/`||`/
  `&&`/`;`) keep working on both paths because those positions
  *are* command positions. Documented in `docs/setup.{md,ja.md}`
  and pinned by a regression test
  (`tests/bash_cygwin_bake_pty.rs::cygwin_bake_expands_even_when_token_is_not_in_command_position`)
  so the 0.1.18 fix is a deliberate behaviour change, not a
  stealth regression. Workarounds while 0.1.17 is current:
  quote literals you don't want expanded (`echo "gst"`) or pick
  abbreviation keys that won't collide with English words. Every
  other shell (including Linux bash and WSL bash) retains full
  command-position detection.

## [0.1.16] - 2026-05-23

### Fixed

- **Misleading `sudo` recipe in docs (#4).** `docs/recipes.md` and its
  Japanese translation showed `apt-up = "apt update && apt upgrade"`
  paired with `sudo apt-up<Space>` — but `sudo` only applies to the
  command immediately after it, so the `apt upgrade` half ran as the
  unprivileged user and silently failed. The section now spells out
  the pitfall, shows the correct multi-command form
  (`aptup = "sudo apt update && sudo apt upgrade"`, called without a
  leading `sudo`), and gives a clear rule of thumb for when to bake
  `sudo` into the expansion vs. typing it on the command line.

- **Trigger space leaks into cursor placeholders (#3).** When an
  abbreviation's `expand` contained `{}` (the cursor placeholder),
  the trigger space that fired the expansion was also inserted at
  the placeholder position. `gca<Space>` with
  `expand = "git commit -am '{}'"` yielded
  `git commit -am ' '` with the cursor after the stray space,
  instead of `git commit -am ''` with the cursor between the
  quotes. The trigger space is now suppressed whenever the
  expansion declares a placeholder, so the rule author's chosen
  cursor position is preserved.

### Added

- **`{number}` placeholder for numeric repetition (#1).** New named
  placeholder lets a single rule capture trailing digits in the
  token and repeat a unit string that many times in the expansion:

  ```toml
  [[abbr]]
  key    = "up{number}"
  expand = "cd {number}"
  number = "../"
  ```

  Typing `up3<Space>` then expands to `cd ../../../`. Exact rules
  still win when both could match the same token (e.g. `up2` exact
  beats `up{number}`), so adding a pattern rule never weakens the
  existing exact ones. Bounded by `MAX_NUMERIC_REPEAT = 128` and a
  32-byte unit cap, so a dynamic expansion can never exceed what a
  hand-written 4096-byte `expand` could already produce.

- **`runex list <FILTER>` exact-key filter (#2).** `runex list` now
  accepts an optional positional argument that narrows the output to
  the single rule whose key matches exactly. Works for both the TSV
  default output and `--json`. A no-match filter is a normal exit-0
  with empty output (or an empty JSON array), so the command stays
  scriptable. Match is case-sensitive and literal — no prefix /
  substring / glob expansion; reach for `runex which <token>` when
  you want the full per-shell + when_command_exists picture.

- **Static shell integration cache (per-keystroke latency fix).** `runex init <shell>`
  for bash/zsh/pwsh/nu now writes a static script to
  `<XDG_CACHE_HOME>/runex/integration.<ext>` (matching clink's
  long-standing pattern) and appends a one-line `source` to the
  user's rcfile/profile. The cache file has the absolute
  `current_exe()` path baked in, so per-keystroke hook
  invocations no longer re-resolve `runex` through `$PATH`.
  This removes the ~470 ms-per-keystroke latency users on WSL
  with a `mise` shim ahead of `~/.cargo/bin/runex` were seeing
  (mise startup overhead × every Space press in `bind -x`-style
  callbacks).
  - **Versioned cache header.** Each cache file starts with
    `# runex-integration-version: 1` plus a `# runex-bin: <abs>`
    line and a "do not edit" notice. Bumping the format in a
    future release will be a one-line change here that doctor
    surfaces as "outdated cache, re-run `runex init <shell>`".
  - **Interactive guard inside the cache.** Templates now
    early-return when sourced by a non-interactive shell
    (`bash -c '...'`, CI scripts, plugin sandboxes), so
    integration installs leave no side effects on those paths.
  - **Auto-refresh on `runex add` / `runex remove`.** Existing
    caches for shells the user has already installed get
    silently regenerated when config changes, so new
    abbreviations are picked up by the next shell start without
    needing an explicit re-init. Shells without a cache are
    skipped (no opt-in side effect).
  - **`runex doctor` cache freshness check.** New
    `integration:<shell>:cache` row per shell flags missing
    binaries, version mismatches, and legacy
    `eval "$(runex export bash)"`-style content. Clink keeps
    its existing byte-compare freshness probe.
- **`runex export <shell>` defaults `--bin` to `current_exe()`.**
  Omitting `--bin` (the recommended path) bakes the absolute
  binary path into the generated script. Passing `--bin runex`
  explicitly keeps the legacy bare-name behaviour for power
  users hand-managing dotfiles that source the same exported
  script across multiple machines with different installations.
  Also: `runex export <shell>` (non-clink) now prepends the
  same versioned header as the cache file, so the byte stream
  is interchangeable.

### Changed

- **`lua_quote_string` drops Unicode visual-deception
  characters (RLO, BOM, ZWSP, etc.).** Previously these were
  passed through unchanged because clink's only consumer
  (`--bin`) restricted input to printable ASCII via
  `validate_bin`. With the new static-cache layout, the clink
  install path also flows through `lua_quote_string`, so the
  quoter is now hardened in isolation rather than relying on
  upstream validation.

### Internal

- **New module `infra::integration_cache`.** Owns the cache
  path resolution, atomic write (sibling-temp + fsync +
  rename), and header generation. Generalises the pattern that
  was inline in `cmd::init::install_clink_lua` since 0.1.13.
- **New `infra::env::xdg_cache_home_with`.** Mirrors the
  existing `xdg_config_home_with`: `$XDG_CACHE_HOME` →
  `$LOCALAPPDATA` (Windows) → `~/.cache` (non-Windows) →
  `~/AppData/Local` (Windows fallback). Resolver-injectable for
  hermetic tests.
- **Cleaned up `app::init`.** Removed the inline `nu_quote_path`
  helper (replaced by `domain::shell::nu_quote_string` now that
  cache paths flow through there). The `nu_quote_path_escaping`
  / `nu_quote_path_deceptive` test mods were re-pinned against
  the new public API surface (`integration_line(Shell::Nu, …)`)
  so the security regression coverage stays intact through the
  refactor.

### Tests

- New `tests/shell_integration.rs` with five subprocess pins
  against bash 4+ (Linux only): non-interactive guard works,
  interactive subshell defines `__runex_expand`, header
  contains version + bin lines, rcfile gains a `source` line
  pointing at the cache, init cleans up a stale `.tmp` from a
  simulated previous crash.
- `infra::integration_cache::tests` (7 tests on Windows + 9 on
  Linux): cache_path resolution per shell, XDG fallback, atomic
  write, parent-dir auto-creation, symlink reject (Unix), header
  format pinning.
- `infra::integration_check::tests::cache_freshness` (7 tests):
  every doctor branch (Skipped × 2, Ok × 2, Outdated × 4)
  including the bare-`runex` opt-out path.
- `cmd::add_remove::tests` (3 tests): silent refresh on add,
  no-op preservation on zero-match remove, no auto-creation
  for shells without a pre-existing cache.
- `cli_integration` gains 3 new tests for `runex export bash`
  default vs explicit `--bin`, and an env-isolation fix for
  `init_cmd_in_dir` so parallel tests no longer race on the
  real `~/.cache`.

### Docs

- New ADR
  [`docs/decisions/0001-static-integration-cache.md`](docs/decisions/0001-static-integration-cache.md)
  records the design rationale, considered alternatives
  (doctor-WARN-only, rcfile-baked absolute path,
  current_exe-default-only, lazy bind via PROMPT_COMMAND), and
  the long-term implementation contract.
- New ADR
  [`docs/decisions/0002-containerized-linux-ci.md`](docs/decisions/0002-containerized-linux-ci.md)
  captures the containerised Linux CI design: why Linux CI runs
  inside a pinned GHCR image, why macOS / Windows stay native, and
  the digest-pin bump procedure.
- `CONTRIBUTING.md` documents the dev-container hand-check
  command and how to roll a new `runex-ci` image digest into
  `.github/workflows/ci.yml`.

### CI

- **Containerised Linux CI.** `test-linux` in
  `.github/workflows/ci.yml` now runs inside the pinned
  `ghcr.io/shortarrow/runex-ci@sha256:...` image instead of
  installing zsh / pwsh / nu / xclip / wl-clipboard / xsel
  ad-hoc on each run. The image is built and pushed by
  `.github/workflows/build-ci-image.yml`
  (Dockerfile: `containers/ci/ubuntu.Dockerfile`,
  sanity check: `containers/ci/sanity.sh`). Bumping the digest
  is a one-line commit so a re-built image cannot silently
  change what the gate runs against. macOS and Windows jobs
  stay on native runners.
- **Build-time reproducibility hardening.** `ubuntu:24.04` is
  pinned by manifest-list digest; `NU_VERSION`,
  `RUST_TOOLCHAIN`, and `NODE_MAJOR` are explicit `ARG`s so
  bumps show up in `git log -p`; `cargo test --locked` on every
  job (linux/macos/windows) makes Cargo.lock drift fail loudly.
- **Workflow security tightening.** All `actions/checkout`
  steps in `ci.yml` and `build-ci-image.yml` now set
  `persist-credentials: false`, matching `release.yml`.
  `build-ci-image.yml` also runs as a build-only check on
  `pull_request` (no GHCR push, no `packages: write` use), so a
  broken Dockerfile fails CI before it can land on `develop`.

### Docs

- `docs/setup.md` (and the Japanese translation) rewrites the
  PowerShell section for the static-cache install path, calls out
  the PSReadLine dependency explicitly, and documents two PS5-
  specific traps surfaced during 0.1.16 hand-checks: the default
  `Restricted` execution policy refusing to dot-source the cache
  file, and the `AllSigned` policy plus a newer PSReadLine in
  `Documents\PowerShell\Modules` triggering an untrusted-publisher
  prompt. The Troubleshooting list grows two pwsh-specific rows
  pointing at the same conditions.

### Migration

Users on 0.1.14 with `eval "$(runex export bash)"` (or the
shell-equivalent `Invoke-Expression (& 'runex' export pwsh | ...)`)
in their rcfile see no immediate functional change — that form
keeps working. But they don't get the static-cache speedup until
they (a) delete the legacy line and (b) re-run
`runex init <shell>`.

`runex doctor` now detects this case explicitly. After upgrading
to 0.1.16 the `integration:<shell>` row reports `Outdated` with
the rcfile path, the cache path, and a remediation hint, e.g.:

```
[WARN] integration:bash: marker found in ~/.bashrc but rcfile uses
       still calls `runex export bash` directly instead of sourcing the
       cache at ~/.cache/runex/integration.bash
       is unused — delete the old line and re-run `runex init bash`
```

If both the new cache-source line and the legacy `export <shell>`
line are present (rare — usually because `init` was re-run before
the legacy line was removed), the same row reports `Outdated` with
a slightly different message asking to delete the duplicate.

Doctor leaves the rcfile untouched. The fix is one line in the
user's rcfile; runex deliberately does not auto-edit shell startup
files.

### Known issues

- **Git Bash + cursor placeholder + Ctrl+C** (cygwin/msys readline
  limitation). On Windows Git Bash (the cygwin/msys port of bash
  used by Git for Windows), expanding an abbreviation whose
  `expand` contains `{}` leaves the cursor in the middle of the
  line. Pressing `Ctrl+C` right after the expansion does **not**
  clear the line buffer — the next `Enter` will then run the
  stale expanded command (e.g. an unintended empty
  `git commit -am ''`). The same flow works correctly on Linux
  bash, WSL bash, zsh, pwsh, and nu — only Git Bash's cygwin
  readline backend is affected. As a workaround, press
  `Backspace` (or any character key) before `Ctrl+C`, or just
  delete the line manually. Runex 0.1.16 will treat cygwin/msys
  bash as a distinct `Shell::CygwinBash` variant so the bash
  template can apply a workaround tailored to that backend.

## [0.1.14] - 2026-05-06

### Added

- **`runex paste-clipboard` (hidden subcommand) and nu Ctrl+V paste
  binding.** Reads the system clipboard text and writes it to stdout;
  the nu integration uses it to inject paste content via
  `commandline edit --insert`, sidestepping nu's per-keystroke
  abbreviation trigger. Enable by adding to `config.toml`:
  ```toml
  [keybind.paste_intercept]
  nu = "ctrl-v"
  ```
  Provider chain: Windows uses native `OpenClipboard` /
  `GetClipboardData(CF_UNICODETEXT)` via `windows-sys`; Linux tries
  `wl-paste` → `xclip -selection clipboard -o` → `xsel --clipboard
  --output`; WSL falls back to `powershell.exe Get-Clipboard` when
  no Linux clipboard daemon is available; macOS uses `pbpaste`.
  Cap is 1 MiB; per-provider timeout is 500 ms. The paste_intercept
  binding is not generated when the config does not opt in, so
  existing nu setups are unaffected.
- **Config schema: `[keybind.paste_intercept]` and `TriggerKey::ctrl-v`.**
  Currently only `nu = "ctrl-v"` is supported. Setting `ctrl-v` as a
  regular trigger or self-insert binding is rejected with
  `CtrlVAsTrigger` / `CtrlVAsSelfInsert`; setting paste_intercept on
  bash/zsh/pwsh is rejected with `PasteInterceptUnsupportedShell`
  (those shells either have no trigger-on-paste race, or
  short-circuit via `paste_pending`).

### Known limitations

- **nu (`nushell` 0.111): pasting content that contains the trigger
  space drops everything after the first triggering space — UNLESS
  you opt into the `[keybind.paste_intercept] nu = "ctrl-v"` binding
  added in this release.** Without paste_intercept, nu's reedline
  delivers paste characters one keystroke at a time, and the
  `executehostcommand` event the runex space binding uses resets the
  command line at fire time, so paste content arriving after the
  triggering space is lost. Workarounds, in order of preference:
  1. **(Recommended)** Configure the Ctrl+V paste binding:
     ```toml
     [keybind.paste_intercept]
     nu = "ctrl-v"
     ```
     Then paste with Ctrl+V — runex reads the clipboard and inserts
     it without the abbr binding ever seeing the spaces. Mouse
     middle-click and terminal right-click paste still go through
     the keymap and remain affected.
  2. Switch nu's trigger to a chord paste streams cannot contain:
     ```toml
     [keybind.trigger]
     nu = "shift-space"
     ```
  3. Quote/escape paste content, or paste it in pieces.
  This is upstream behaviour for every nu keymap binding, not just
  runex; bash/zsh/pwsh/clink are unaffected (no trigger-on-paste
  race, `paste_pending` short-circuit, or standalone-keypress-only
  bindings respectively).
- **Windows Terminal swallows `Ctrl+V` (and several other chords)
  before nu sees them.** This breaks the new
  `[keybind.paste_intercept] nu = "ctrl-v"` workaround on Windows
  Terminal even when the runex binding is correctly registered
  (verified via reedline `keybindings list`). Workarounds:
  1. Use a terminal that does not intercept Ctrl+V — WezTerm and
     Alacritty pass it through to nu unchanged.
  2. Remap or disable Ctrl+V in Windows Terminal settings (the
     `paste` binding) so the chord reaches the shell.
  3. Fall back to `[keybind.trigger] nu = "shift-space"` (Known
     limitation entry above), which sidesteps the trigger-on-paste
     issue without needing a Ctrl+V binding at all.
  bash/zsh/pwsh/clink are unaffected because they don't use
  paste_intercept.
  *Needs investigation:* during hand-check, `Ctrl+Shift+V` (the
  alternative paste chord on many Windows setups) also failed to
  reach a registered nu binding under both Windows Terminal and
  WezTerm. The root cause was not pinned down — it could be the
  terminal emulator, reedline's modifier name parsing, or nu's
  bracketed-paste handling. Until that's investigated, treat
  `Ctrl+Shift+V` as not a viable alternative chord and stick with
  the workarounds listed above.

### Security

- **clink (cmd.exe) integration: rejected `%` and `!` in shell buffer
  content to block cmd.exe injection.** The clink template's
  `runex_is_safe_line` gate previously rejected only ASCII control
  characters. cmd.exe expands `%FOO%` even inside double-quoted
  argv, and `!FOO!` when SETLOCAL ENABLEDELAYEDEXPANSION is in
  effect anywhere upstream — so a buffer containing `%PATH%` or
  worse `%X%" & calc & "%Y%` was rewritten by cmd before runex hook
  saw it, including being able to inject extra commands. The gate
  now drops on either of those metacharacters; users typing literal
  `%` or `!` lose the runex expansion on that keypress (the trigger
  key's plain literal-space fallback applies instead) but cmd
  itself still executes the typed command normally.
- **`runex init clink` now writes the lua via atomic-temp + rename**
  and refuses to follow a symlink at the install path. Previously a
  pre-existing symlink would silently redirect the export to
  whatever the symlink pointed at, and a crash mid-write left a
  half-written lua file that clink would parse-fail on the next cmd
  window.
- **`runex init`'s rcfile marker check now uses `O_NOFOLLOW`** on
  Unix, matching the policy of the rcfile write side. Previously
  the read could decide "marker already present" by following a
  symlink target while the write would refuse to follow — confusing
  at minimum and potentially usable for information leakage about
  the target file's contents via init's stdout.
- **Windows registry `Environment\Path` reads are now bounded** to
  64 KiB and 256 entries per hive, preventing an attacker (or a
  runaway installer) who can write to HKCU from making every
  `runex hook` keystroke spend extra CPU on a giant PATH walk.
- **Documented why `read_config_source` allows symlinks at the final
  path component** — the dotfiles pattern
  (`~/.config/runex/config.toml -> ~/dotfiles/...`) is widely used
  and a deliberate trade-off; the previous docstring claimed
  stricter behaviour than the code delivered.

### Internal

Phase B refactor — internal-only restructure, **no user-visible
behaviour change**: config schema, hook output format, and `runex
doctor --json` are all unchanged from 0.1.13.

- **`runex/src/main.rs` split into per-subcommand handlers under
  `runex/src/cmd/`** (one file per `Commands` enum variant). The
  pre-Phase-B 1542-line `main.rs` shrinks to dispatch + `Cli` /
  `Commands` derives + the runtime builder. Each handler is now
  unit-testable from inside the process — `cmd::which::handle("a"
  .repeat(1025), …)` returns `CmdOutcome::ExitCode(1)` instead of
  killing the test process.
- **`std::process::exit` calls collapsed from 8 sites to 1.**
  Handlers report failures by returning `Ok(CmdOutcome::ExitCode(n))`
  through the new `CmdResult` type; only `main()` ever calls
  `process::exit`.
- **`AppContext` runtime builder** centralises the
  `resolve_config + resolve_shell + compute_precache_fingerprint
  + make_command_exists` four-line dance that used to be open-
  coded in five handlers. `AppContext::build` for the strict
  path; `AppContext::build_optional` (returning `OptionalContext`)
  for hook / doctor where missing config is non-fatal.
- **Leaf utilities extracted to `runex/src/util/`**
  (`shell` / `path` / `prompt`). Command-specific policy stays
  with the owning handler — `validate_bin` in `cmd/export.rs`,
  `install_rcfile_integration` in `cmd/init.rs`, etc.
- **Shared PTY/subprocess test harness** at
  `runex/tests/support/`. `PtySession::spawn(PtyShell::Bash | Zsh
  | Pwsh, …)` factors out the per-shell launch flags and prompt
  setup that were previously open-coded in each shell test.
- **`runex-core::env::HomeDirResolver`** — new resolver trait with
  `SystemHomeDir` (production) and `EnvHomeDir` (test, closure-
  driven) implementations. `_with` variants of `rc_file_for`,
  `xdg_config_home`, and `default_clink_lua_paths` accept a
  resolver so init-handler tests can be hermetic without touching
  process env. The non-`_with` variants remain as thin wrappers
  over `SystemHomeDir`; **public API is additive only**.

### Tests

- New `bash_pty_integration.rs` (rewritten via the support
  harness — 1 scenario), `zsh_pty_integration.rs` (1 scenario),
  `pwsh_pty_integration.rs` (1 scenario). Linux only: expectrl's
  Windows ConPTY backend is still flagged unstable in the dep
  declaration, so Windows continues to rely on the existing
  `*_integration.rs` subprocess tests.
- `tests::handler_outcomes` (7 unit tests) pin the new
  `CmdOutcome::ExitCode(1)` contract for `handle_which`,
  `handle_expand`, and `validate_bin`.
- `tests::app_context` (3 unit tests) pin fingerprint stability
  (same args → same fingerprint) and the missing-config branches
  for both builder variants.
- 18 new unit tests in `runex-core` covering the
  `HomeDirResolver` trait and the `_with` variants
  (`rc_file_for_with`, `default_clink_lua_paths_with`,
  `xdg_config_home_with`).

### Changed

Phase C refactor — workspace single-crate switch, **no user-visible
behaviour change**: config schema, hook output format, and `runex
doctor --json` are all unchanged from 0.1.13. `cargo install runex`
keeps working exactly as before.

- **`runex-core` absorbed into `runex`.** The two-crate workspace
  the project shipped since 0.1.0 collapses to a single crate.
  Every module that lived under `runex-core/src/` is now under
  `runex/src/{domain,app,infra}/`:
  - `domain/` (pure logic, no I/O): `model`, `expand`, `hook`,
    `sanitize`, `timings`, `shell` (+ embedded shell-script
    templates).
  - `app/` (orchestration / parse / validate / generate):
    `config`, `doctor`, `init`, `precache`.
  - `infra/` (file / registry / env access): `env` (with
    `HomeDirResolver`), `integration_check`.
  Rationale: `runex-core` had zero external reverse dependencies
  on crates.io but was published every release because `cargo
  publish` requires version-pinned path-deps to be on the index.
  The internal `pub` boundary it carried was inappropriate (the
  crate was always internal-only — see the
  "Not a public API" disclaimer the 0.1.13 docstring carried).
  Folding the modules into the bin crate removes the publish
  ceremony and lets the dependency direction (`cmd → app →
  domain`, `cmd → util/infra`, `infra → domain`) be enforced by
  module visibility instead of crate boundaries.
- **crates.io publish reduced to one crate.** The release
  workflow's `publish-crates` job no longer publishes
  `runex-core`; only `runex` ships. The Trusted Publisher
  registration for `runex-core` on crates.io is left in place
  (harmless), and `runex-core 0.1.13` (the last published
  version) stays on crates.io un-yanked for any cargo lockfile
  that still pins it.

### Refactor

Phase D — strict Clean Architecture cleanup on top of the Phase C
single-crate layout. **No user-visible behaviour change**: config
schema, hook output, and `runex doctor --json` remain identical to
0.1.13.

- **`infra → app` import cycle removed.** `RUNEX_INIT_MARKER` and
  `rc_file_for*` moved out of `app::init` into
  `infra::integration_check` and `infra::env` respectively. The
  former cycle (`app::doctor → infra::integration_check →
  app::init`) is now gone.
- **`domain::shell` split.** Orchestration symbols
  (`export_script`, `trigger_for`, `*_bind_lines`, etc.) moved to
  `app::shell_export`. `domain::shell` retains only the `Shell`
  enum and pure quoting helpers — no `Config` dependency.
- **`app::config` file I/O moved to `infra::config_store`.**
  `default_config_path`, `read_config_source`, `load_config`'s
  body, `append_abbr_block`, `remove_abbr_block`, and the atomic
  write/symlink-reject helpers all live under `infra/` now.
  `app::config` keeps parse + validate; thin wrappers preserve the
  call-site API.
- **`app::expand` and `app::hook` use-case wrappers added.** Every
  `cmd/*` handler that used to import `crate::domain::expand` or
  `crate::domain::hook` now goes through `app/`. The
  `HookAction` type is re-exported from `app::hook` so cmd code
  doesn't reach into `domain` for it either.
- **`HomeDirResolver` injection wired to the production
  `cmd::init::handle` path.** The handler now accepts
  `&dyn HomeDirResolver`; main dispatch passes `&SystemHomeDir`.
  Inline `cmd::init::tests` drive the handler with `EnvHomeDir` for
  hermetic end-to-end coverage. The standalone `_with` /
  resolver-less helper variants are removed in favour of the single
  resolver-injectable form.
- **Architecture rules pinned in CI.**
  `runex/tests/architecture.rs` adds four compile-time-ish tests:
  `no_infra_to_app_imports` (with a small exempt list for
  type-only imports), `no_domain_to_anyone_else_imports`,
  `no_cmd_to_domain_behavior_imports`,
  `no_filesystem_calls_in_app_layer`. Future regressions surface
  in CI rather than in code review.

### Internal

- **Visibility tightened crate-wide: every `pub` item is now
  `pub(crate)`.** `runex` is bin-only; there is no library API to
  preserve. The narrower visibility makes accidental cross-layer
  reach harder and shrinks the surface clippy needs to lint.
- **Dropped unused `IntegrationCheck::{name, detail}` accessors.**
  Every consumer destructures via `match`; the methods had zero
  callers and were carried over from the dropped runex-core public
  surface.
- **`Cargo.toml` `[lib] deferred` comment removed**, replaced with
  the actual bin-only contract (no `[lib]` is intentional).
- **`util/`, `cmd/`, `infra/env`, `app/` module docstrings updated**
  to describe the post-Phase-D layering instead of the
  Phase-C-future tense they were written in. `main.rs` crate-root
  docstring documents the layering diagram and points at the
  architecture test.

## [0.1.13] - 2026-05-04

### Added
- **`runex init <shell>`** — `init` now accepts an optional shell
  positional argument so users can target a specific shell (e.g.
  `runex init pwsh`, `runex init clink`) instead of relying on
  `$SHELL` auto-detection. Plain `runex init` keeps the existing
  detect-and-do-one-shell behaviour. Closes the documentation /
  implementation mismatch where `runex doctor` and the docs were
  recommending `runex init <shell>` against a CLI that didn't accept
  shell arguments.
- **`runex init clink` writes `%LOCALAPPDATA%\clink\runex.lua`** for
  you. The lua file is generated from `runex export clink` against
  the current config, written under `%LOCALAPPDATA%\clink\runex.lua`
  by default (override with `RUNEX_CLINK_LUA_PATH`). Drift with the
  on-disk file is detected and confirmed before overwriting; identical
  content is a no-op. This replaces the manual
  `runex export clink > %LOCALAPPDATA%\clink\runex.lua` step that
  every clink user previously had to run by hand and re-run after
  every upgrade.
- **Next-steps guidance after `runex init`.** Each successful init
  prints a four-step blurb tailored to the target shell (how to
  reload, the seed `gst<Space>` demo, the recipes link, and `runex
  doctor` for verification).
- **Seed config now includes a working sample.** `runex init` writes a
  `[keybind.trigger] default = "space"` block plus a `gst → git
  status` `[[abbr]]` rule so a fresh install demonstrates expansion
  immediately. Existing configs are untouched (`init` still uses
  `OpenOptions::create_new` and refuses to overwrite).
- **`docs/recipes.md` cookbook** — 12 use-case-driven, copy-pasteable
  `config.toml` snippets covering Git shortcuts, per-shell command
  variants (the `expand = { default = …, pwsh = … }` table form),
  three-step fallback chains, cursor placeholders for fill-in-the-blank
  templates, `[keybind.self_insert]` for skip-expansion-this-once,
  Docker/kubectl bundles, and doctor-driven troubleshooting recipes.
  Cross-linked from README and `docs/config-reference.md`. Japanese
  mirror at `docs/recipes.ja.md`.

### Changed
- **`release.yml` gates binary build on `cargo test --workspace`**
  passing across ubuntu/windows/macOS. Previously, `build` started
  in parallel with whatever CI workflow the bump commit had triggered,
  so a tag push could in principle ship binaries from a commit whose
  tests never finished. The new `test` job is `needs:`-required by
  `build`, closing that race.
- **README & docs/setup explicitly document rcfile-write safety.** New
  "What `runex init` will and won't do" section in `docs/setup.md`
  (and the Japanese mirror) lists the append-only / `O_NOFOLLOW` /
  marker-idempotent / size-cap properties so users can confidently
  run `init` without fearing for their existing rcfile.
- **crates.io publish moved into CI via OIDC Trusted Publishing.**
  The `publish-crates` job in `release.yml` exchanges the workflow's
  GitHub OIDC token for a short-lived crates.io token
  (`rust-lang/crates-io-auth-action@v1.0.4`), publishes `runex-core`,
  waits for the sparse index to propagate, then publishes `runex`.
  No long-lived `CARGO_REGISTRY_TOKEN` is stored as a repository
  secret or kept on a developer laptop. One-time per-crate Trusted
  Publisher setup is required on crates.io — see
  `CONTRIBUTING.md` `### crates.io (OIDC Trusted Publishing)`.
  Skip the publish on a particular tag by including `[skip publish]`
  in the bump commit message.

## [0.1.12] - 2026-04-30

> Release-time reminder: bump the AUR `runex-bin` PKGBUILD alongside any
> hook/CLI surface change. Older binaries (e.g. AUR 0.1.11 pre-hook) on
> a user's `PATH` make rcfile-driven integrations silently fall back to
> "literal space" because `runex hook` errors out as an unknown
> subcommand. The shell template safe-fails by design, so this isn't a
> bug to fix in the code — it's an operations note.

### Added
- **`runex doctor` now reports shell-integration health.** New
  `integration:<shell>` rows tell the user whether each shell's rcfile
  contains the `runex-init` marker (so a forgotten `runex init <shell>`
  is visible at a glance) and, for clink specifically, whether the
  `runex.lua` file on disk has drifted from what `runex export clink`
  would emit today. The clink check catches the most common upgrade
  pitfall — bash/zsh/pwsh/nu re-source their integration on shell
  start, but clink keeps a static copy that has to be refreshed by
  re-running `runex init clink`. A missing clink lua file is treated
  as "user doesn't run clink" and is silently skipped rather than
  warned about. New module `runex-core/src/integration_check.rs`
  houses the comparison logic.
- **`runex doctor` now reports every rejected abbreviation rule with
  its field path.** `parse_config` still stops at the first invalid
  field (so `config_parse` shows one error), but doctor walks the
  TOML source and surfaces every `config_validation.abbr[N].<field>`
  failure in one pass. Lets users fix all the typos in one edit
  instead of running doctor in a loop.
- **AUR `runex-bin` and Homebrew tap (`shortarrow/runex`) packaging.**
  `packaging/aur-bin/` and `packaging/homebrew/` ship the manifests
  plus release-helper scripts that fetch tarball sha256s from a tag's
  GitHub Release artifacts and stage commits for both downstream
  clones. See `CONTRIBUTING.md#publish-to-package-registries`.

### Changed
- **License: dual-licensed under MIT OR Apache-2.0** (was MIT only in
  0.1.11). Follows the Rust-ecosystem convention of letting recipients
  pick whichever fits their project. The `LICENSE` file now contains
  both texts, `Cargo.toml` declares `license = "MIT OR Apache-2.0"`,
  and the README sections (English + Japanese) are updated. No code
  change; this only affects the legal terms under which 0.1.12+
  binaries and source can be redistributed.
- **Shell integration rewritten as thin wrappers around the new `runex hook`
  subcommand.** The script emitted by `runex export <shell>` is now a small
  bootstrap (~16 lines for bash, ~95 for pwsh) that calls `runex hook`
  on every trigger keypress. Command-position detection, token extraction,
  cursor placeholder handling and shell escaping have all moved into the
  Rust core. After upgrading, re-run `runex init` (or
  `runex export <shell>`) — the existing `eval` line in your rc file keeps
  working but the *contents* it sources change.

### Deprecated
- `[precache]` config section is now a no-op. Existing configs continue to
  parse without errors, but the `path_only` field has no run-time effect
  since the hook bootstrap consults the config (and `which`) per keypress.
  `runex doctor --strict` warns when the section is present so you can
  remove it at your leisure.
- `runex precache` subcommand is hidden from `--help` and is no longer
  invoked by any shell integration. It remains available for one
  additional release for backward compatibility and may be removed in a
  future version.

### Removed
- Per-shell embedded `case` / `switch` token tables in exported scripts.
  Abbreviation keys are no longer baked into shell code at export time;
  the hook reads them from config at keypress time.
- `bash_quote_pattern` and the `*_known_cases` helpers used to render those
  tables. Internal API only — no user-visible impact.

### Fixed
- **clink shell integration mis-quoted argv0 for cmd.exe**, causing
  `'runex' is not recognized` on every keypress when the binary path
  reached io.popen. POSIX single-quote wrapping is interpreted
  literally by cmd, so the template now uses cmd's own double-quote
  wrapping. Subsumed (and re-validated) by the hook migration that
  rewrote the clink template wholesale.
- **clink (cmd.exe) integration: abbreviations failed to expand when the
  cmd host process had a degraded PATH.** When clink injected into a
  cmd.exe whose PATH lacked the User-scope entries from the registry
  (e.g. `~/.cargo/bin`, `~/AppData/Local/Microsoft/WinGet/Links`),
  `runex hook`'s `which::which` lookups would fail and
  `when_command_exists` rules silently evaluated false, producing a
  no-op space insertion instead of expansion. `runex hook` now augments
  command resolution with HKCU/HKLM `Environment\Path` on Windows so
  binaries installed under the User PATH stay reachable regardless of
  how the parent process was launched. `runex doctor` also reports an
  `effective_search_path: N entries (process=…, +user=…, +system=…)`
  line so this kind of degradation is visible at a glance. See
  `runex/src/win_path.rs` and the regression test
  `runex/tests/windows_path_isolation.rs`.
- `runex export clink` now embeds the absolute path of the running
  executable when called with the default `--bin runex`, sidestepping
  the same PATH-inheritance issue for clink's lua side.

## [0.1.11] - 2026-04-18

Initial public release.

### Added
- Cross-shell abbreviation engine for bash, zsh, PowerShell, cmd/Clink and
  Nushell.
- `runex add` / `runex remove` for in-place config edits.
- `runex doctor` with strict-mode validation, unknown-field detection, and
  per-rule rejection diagnostics.
- `runex timings` for per-phase expand profiling.
- Cursor placeholder (`{}`) support inside expansions.
- Distribution: winget (PR submitted), AUR (`runex-bin`), Homebrew tap
  (`shortarrow/runex`).
