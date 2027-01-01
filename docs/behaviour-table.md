# Behaviour table

Every action a user can take, against the states that change its outcome, written as Given / When / Then as the user expects it.
"Then" comes from README.md and docs/; "unspecified" marks a cell the docs leave open.
"Pinned by" names the test that asserts the cell today, or "none"; `[unix]` before a test marks one that runs on Linux and macOS only.
tools/check-behaviour-table.sh checks that each named test is one `cargo test` runs on the platform.
"Today" records what the binary did when probed.

## Cells where today's behaviour differs from Then

None. The four cells that differed when the table was written were fixed on main: D-11 by #132, M-28 by #133, M-29 by #134 and M-15 by #135.


| ID | Given | When | Then (expected) | Source of Then | Pinned by | Today |
|---|---|---|---|---|---|---|
| E-01 | rule `ls`→`ls --color=auto` | `expand --token ls` | prints `ls --color=auto` | PRD §6.1 | tests/cli_integration.rs::expand_known_token | matches |
| E-02 | no rule for `xyz` | `expand --token xyz` | prints `xyz` unchanged (pass-through) | PRD §6.1 "Fallback" | tests/cli_integration.rs::expand_unknown_token_passthrough | matches |
| E-03 | rule 1 `ls` needs a missing command, rule 2 `ls` has no condition | `expand --token ls --dry-run` | trace: rule #1 skipped (NOT FOUND), matched rule #2, `result: expanded -> ls --color=auto` | CR "Debugging" | tests/cli_integration.rs::dry_run_shows_condition_failed | matches |
| E-04 | no rule for `xyz` | `expand --token xyz --dry-run` | `no rule matched 'xyz'`, `result: pass-through` | CR "Debugging" | tests/cli_integration.rs::dry_run_no_match | matches |
| E-05 | rule `loop`→`loop` (self-loop) only | `expand --token loop` | rule skipped, token passes through | CR "Self-loop guard", PRD §6.1 | src/domain/expand.rs::key_eq_expand_passes_through | matches |
| E-06 | self-loop rule then real rule, same key | `expand` / `which --why` | the second rule expands; --why shows the self-loop skip | CR "Evaluation order" step 2 | tests/cli_integration.rs::expand_duplicate_key_self_loop_then_real, ::which_duplicate_key_shows_skipped_and_final | matches |
| E-07 | `loop`→`loop` only | `which loop --why` | says no expansion, reports the self-loop skip | CR "which --why" | tests/cli_integration.rs::given_only_a_self_loop_rule_when_which_why_runs_then_it_says_no_expansion_and_names_the_skip | matches (`loop [no-op: key and expansion are identical]`) |
| E-08 | two rules `dup`→first, `dup`→second, both unconditional | `expand --token dup` | first rule in file wins | PRD §6.1 "first passing rule wins"; DS precedence | tests/cli_integration.rs::given_two_unconditional_rules_for_one_key_when_expand_runs_then_the_first_wins | matches (`first`) |
| E-09 | per-shell `expand = {default="rm -i", pwsh="Remove-Item"}` | `expand --token rmf --shell pwsh` / `--shell bash` | `Remove-Item` / `rm -i` (bash falls back to default) | CR "Per-shell form" | src/domain/expand.rs::expand_per_shell_pwsh_uses_pwsh_expand | matches |
| E-10 | per-shell table without `default` and without the shell's entry | `expand --shell <that shell>` | unspecified by CR beyond "falls back to default"; rule skipped | CR "Per-shell form" (silent on no default) | src/domain/expand.rs::expand_per_shell_skips_when_no_shell_entry | not probed |
| E-11 | any config | `expand --token rmf --shell fish` | unspecified (docs list five shells; no message wording) | — | tests/cli_integration.rs::given_any_config_when_expand_names_an_unknown_shell_then_it_lists_the_supported_ones | not probed beyond: `error: unknown shell 'fish' (expected: bash, zsh, pwsh, clink, nu)`, exit 1 |
| E-12 | rule with `when_command_exists=["fakecmd"]`, fakecmd absent | `which fk --why` | rule skipped, `NOT FOUND` named | CR `when_command_exists` | tests/cli_integration.rs::which_skipped_shows_missing_command | matches |
| E-13 | same, `fakecmd.exe` in dir D | `--path-prepend D which fk --why` / `hook` | rule matches; hook expands | CR "--path-prepend" | tests/cli_integration.rs::which_with_path_prepend_resolves_condition, ::expand_condition_passes_with_path_prepend, ::given_a_condition_command_in_a_prepended_dir_when_the_hook_runs_then_it_expands | matches |
| E-14 | per-shell `when_command_exists = {pwsh=[]}` | expand in pwsh | empty list = no condition, always expand | RC §8 | tests/cli_integration.rs::given_an_empty_per_shell_condition_when_expand_runs_for_that_shell_then_the_rule_expands | matches |
| E-15 | `when_command_exists` entry has a path separator | expand | treated as not satisfied / rejected at load | CR "command names only" | tests/cli_integration.rs::expand_when_command_exists_with_path_separator_not_satisfied | not probed |
| E-16 | rule `gcam`→`git commit -am '{}'` | `hook --shell bash --line=gcam --cursor 4` | line `git commit -am ''`, cursor between the quotes | CR "Cursor placeholder", RC §4 | src/domain/expand.rs::expand_with_cursor_placeholder; shell PTY tests | matches (`READLINE_POINT=16`) |
| E-17 | rule `gcam` with `{}` | `--json expand --token gcam` | expansion without `{}` | CR "Cursor placeholder" | tests/cli_integration.rs::expand_json_expanded (no `{}` case) | matches (`"expansion": "git commit -am ''"`) |
| E-18 | rule `gcam` with `{}` | `expand --token gcam` (plain text) | unspecified: docs do not say how the cursor position appears in plain output | — | tests/cli_integration.rs::given_a_cursor_placeholder_when_expand_prints_plain_text_then_it_ends_with_unit_separator_and_cursor | observed: `git commit -am ''` + byte 0x1F + `16`, no newline (internal template format, see src/cmd/expand.rs:52). Not a differs: docs silent. |
| E-19 | first rule `bl`→`" {} "` (blank once `{}` removed), second `bl`→`fallback` | `expand` / `which --why` / `hook` | blank rule skipped, `fallback` used; --why reports the blank skip | DS "blank expansion" | src/domain/expand.rs::exact_rule_that_renders_blank_is_skipped_for_the_next_one, ::which_reports_a_blank_expansion_as_its_own_skip_reason | matches |
| E-20 | only rule `only`→`{}` | `hook --line=only` | plain space inserted | DS "blank expansion" | src/domain/expand.rs::exact_rule_that_renders_blank_is_skipped_for_the_next_one (domain only) | matches (`READLINE_LINE='only '`) |
| E-21 | `expand` contains U+200B | any command loading config | config rejected with a message naming the rule | CR "Rejected characters" | src/domain/sanitize.rs::is_deceptive_unicode_detects_zwsp (parse level); tests/cli_integration.rs::list_rejects_config_with_control_char_in_expansion (control chars, not ZWSP) | matches (`abbr rule #3: expand contains a Unicode visual-deception character`) |
| E-22 | `version = 1`, no rules | `expand --token ls` / `list` / `which ls` | pass-through / empty list / no rule found | PRD §6.1 fallback | tests/cli_integration.rs::given_a_config_with_no_rules_when_expand_list_and_which_run_then_nothing_matches | matches |
| E-23 | `--config` points to a missing file | `expand` / `list` / `which` / `timings` | unspecified wording; failure expected | — | tests/cli_integration.rs::expand_with_missing_explicit_config_exits_nonzero, ::which_with_missing_explicit_config_exits_nonzero, ::given_a_missing_explicit_config_when_list_or_timings_runs_then_it_fails | matches (error, exit 1) |
| E-24 | `--config` points to a missing file | `hook --shell bash --line=ls --cursor 2` | silent: inserts the trigger key (space) | CR "How shell integration works" ("Failures (missing config, …) are silent") | tests/cli_integration.rs::given_a_missing_config_when_hook_runs_then_it_silently_inserts_a_space | matches (`READLINE_LINE='ls '; READLINE_POINT=3`) |
| E-25 | rule `ls` | `hook --line=ls --cursor 2` (cursor at end) | expands, trailing space, cursor after it | CR hook section; README "First expand" | [unix] tests/*_pty_integration.rs::space_triggers_expand_for_known_token | matches |
| E-26 | rule `ls` | `hook --line=ls --cursor 1` (mid-word) | unspecified in docs; nu test treats mid-word as no expand | — | [unix] tests/nu_integration.rs::midword_cursor_does_not_expand (nu only) | observed bash: `READLINE_LINE='l s'` (space inserted, no expand) |
| E-27 | rule `ls` | `hook --line=ls --cursor 99` (past end) | unspecified; clamp to end | — | tests/cli_integration.rs::hook_clamps_excessive_cursor_for_multibyte_line | observed: expands as at end |
| E-28 | rule `apt-update` | `hook --line="sudo apt-update"` | `sudo apt update ` | RC §9 | [unix] tests/bash_integration.rs::test_sudo_position_expands, [unix] tests/zsh_integration.rs::expands_after_sudo, tests/pwsh_integration.rs::expands_after_sudo | matches |
| E-29 | rule `ls` | `hook --line="ls \| ls"` | second `ls` expands (after `\|`) | RC §9 | [unix] tests/bash_integration.rs::test_expand_after_separator | matches |
| E-30 | rule `ls` | `hook --line="echo ls"` | no expand in argument position, space inserted | README §"With trigger=space" (command position) | [unix] tests/bash_pty_integration.rs::space_does_not_expand_after_echo_argument_position | matches |
| E-31 | rule `ls` | `hook --line=ls --cursor 2 --paste-pending` | no expand while a paste is in flight, plain space | RC §6b ("pwsh sets a paste-pending flag"); hidden flag | tests/cli_integration.rs::given_a_paste_in_flight_when_hook_runs_then_it_inserts_a_space_without_expanding | matches (`READLINE_LINE='ls '`) |
| E-32 | any | `hook --shell fish …` | hidden subcommand; templates never pass it; docs silent | CR hook section | tests/cli_integration.rs::given_any_config_when_hook_names_an_unknown_shell_then_it_fails | observed: error, exit 1 (unspecified) |
| E-33 | any | `hook --line-hex=zz` | hidden; templates always send valid hex; docs say "malformed buffer" is silent but templates cannot produce this | CR hook section | tests/cli_integration.rs::hook_rejects_malformed_line_hex | observed: `error: --line-hex contains a non-hex digit`, exit 1 (pinned as intended; not counted as differs) |
| E-34 | empty buffer | `hook --line= --cursor 0` | inserts space | DS (empty buffer reaches runex on pwsh) | src/domain/hook.rs::hook_inserts_space_on_empty_line | matches (`READLINE_LINE=' '`) |
| E-35 | buffer already ends with space | `hook --line="dup " --cursor 4` (repeated Space) | no expansion of an already-expanded/blank token, space inserted | unspecified | tests/cli_integration.rs::given_a_buffer_ending_in_a_space_when_hook_runs_then_it_inserts_another_space | observed: `'dup  '` |
| E-36 | same rule, five shells | `hook --shell zsh/nu/clink/pwsh` | shell-specific directive per CR table | CR hook output table | tests/cli_integration.rs::hook_zsh_splits_japanese_line_at_char_boundary, ::hook_nu_returns_the_cursor_after_the_space_for_multibyte_line, ::hook_clink_accepts_hex_encoded_line, ::hook_pwsh_handles_emoji_surrogate_pair | matches |
| E-37 | config with rules | `list` / `list ls` / `list nope` | all rules / only exact key / no output exit 0 | PRD §6.2, RC §13 | tests/cli_integration.rs::list_shows_all_abbrs, ::list_filter_shows_only_matching_key, ::list_filter_no_match_is_empty_success | matches |
| E-38 | per-shell rule | `list` without `--shell` on Windows | unspecified which shell's value is shown | — | src/domain/expand.rs::list_with_shell_filters_per_shell | observed: shows `Remove-Item` (pwsh) without --shell; `rm -i` with `--shell bash` |
| E-39 | config | `--json list ls`, `--json which ls`, `--json expand --dry-run` | valid JSON, 1-based indices | README, PRD global flags | tests/cli_integration.rs::list_filter_with_json_emits_filtered_array, ::which_json_rule_index_is_one_based, ::dry_run_json_rule_index_is_one_based | matches |
| E-40 | config | `timings ls --shell bash` | phase table config_load / shell_resolve / expand / command_exists rows / Total | CR "runex timings" | src/cmd/format.rs::format_timings_table_shows_phases; tests/cli_untested_commands.rs::timings_prints_a_table_with_the_load_and_resolve_phases_and_a_total | matches |
| E-41 | config | `timings` (no key) | all keys timed | CR "runex timings" | tests/cli_integration.rs::given_two_keys_one_repeated_when_timings_runs_without_a_key_then_one_expand_row_per_unique_key | matches: one `expand` row per unique key; the rows do not name their key |
| E-42 | config | `--json timings zzz` | machine-readable JSON | CR, PRD | src/cmd/format.rs::format_timings_json_structure; tests/cli_untested_commands.rs::timings_json_reports_each_command_lookup_of_the_timed_key | matches |
| E-43 | missing config | `timings` | failure | — | tests/cli_integration.rs::given_a_missing_config_when_timings_runs_then_it_fails | matches (error, exit 1) |
| E-44 | `[keybind.trigger]` omitted entirely | shell integration | no key bound; `runex expand --token` still works | CR `[keybind]` | src/app/shell_export.rs::no_keybinds_means_no_handlers; tests/cli_integration.rs::expand_known_token | not probed |
| E-45 | `[[abbr]]` edited by hand | next hook call | change applies on next key press without restart (not Git Bash) | CR hook section | tests/cli_integration.rs::given_a_rule_edited_by_hand_when_the_next_hook_runs_then_the_edit_applies (hook level; the Git Bash static cache is excluded) | matches |

## Probe evidence (selected)

```
runex --config c1.toml expand --token gcam   (stdout bytes)
67 69 74 20 63 6F 6D 6D 69 74 20 2D 61 6D 20 27 27 1F 31 36   "git commit -am ''\x1f16"

runex --config nonexist.toml hook --shell bash --line=ls --cursor 2
READLINE_LINE='ls '; READLINE_POINT=3   [exit 0]

runex --config c1.toml hook --shell bash --line=ls --cursor 1
READLINE_LINE='l s'; READLINE_POINT=2

runex --config c1.toml hook --shell bash --line=ls --cursor 2 --paste-pending
READLINE_LINE='ls '; READLINE_POINT=3

runex --config c2.toml which bl --why
bl  ->  fallback
  rule #1 skipped: expand is blank once {} is removed
  rule #2 matched, no conditions

runex --config c1.toml which loop --why
loop  [no-op: key and expansion are identical]
  rule #4 skipped: key == expand (self-loop)
```

No cell differs from a documented Then.

| ID | Given | When | Then (expected) | Source of Then | Pinned by | Today |
|---|---|---|---|---|---|---|
| M-01 | no config file | `runex add gcm "git commit -m"` | unspecified (README: "Add a rule to the config file") | README.md:121 | tests/cli_integration.rs::failed_add_prints_the_io_message_not_the_error_enums; src/app/config.rs::append_abbr_rejects_missing_config_file | matches-unspecified: exit 1, `error: IO error: No such file or directory (os error 2)`, no file created, no `runex init` hint (config type/show do give one) |
| M-02 | existing valid config | `runex add k v` | rule appended; every existing cache rewritten | config-reference.md:613-615; setup.md:77 | src/app/config.rs::append_abbr_preserves_existing; src/cmd/add_remove.rs::handle_add_refreshes_existing_bash_cache | matches |
| M-03 | existing config, no cache for zsh | `runex add k v` | caches that do not exist are not created | setup.md:77 ("already exists") | src/cmd/add_remove.rs::handle_add_does_not_create_caches_for_uninitialized_shells | not probed |
| M-04 | config already has key `gst` | `runex add gst "git stash"` twice | unspecified | — | tests/cli_integration.rs::given_a_key_already_present_when_add_runs_again_then_the_rule_is_appended_and_the_first_still_wins | matches-unspecified: both succeed `Added: gst -> git stash`, 3 `gst` rules in file; first one wins at expand time |
| M-05 | config with comments, trailing comments, blank lines | `runex add cc ...` | existing content left intact | unspecified in docs (code docstring only) | src/app/config.rs::append_abbr_preserves_existing | matches (comments kept) |
| M-06 | config with a comment above and a trailing comment on rule `aa` | `runex remove aa` | unspecified | — | src/app/config.rs::remove_abbr_deletes_matching_key | unspecified: the `# rule A` comment above and the trailing comment go with the rule; file-header comment kept |
| M-07 | rule `nope` absent | `runex remove nope` | unspecified | — | src/app/config.rs::remove_abbr_returns_zero_for_missing_key; src/cmd/add_remove.rs::handle_remove_zero_match_does_not_touch_cache | `No rule found for 'nope'`, exit 0 |
| M-08 | key present 3 times | `runex remove gst` | unspecified | — | tests/cli_integration.rs::given_a_key_present_three_times_when_remove_runs_then_every_rule_for_it_goes | removes all: `Removed 3 rule(s) for 'gst'` |
| M-09 | no config file | `runex remove x` | unspecified | — | tests/cli_integration.rs::given_no_config_when_remove_runs_then_it_fails_without_creating_one | exit 1, `IO error: No such file or directory` |
| M-10 | unparsable config | `runex add zz z` | unspecified; file must not be damaged further | — | tests/cli_integration.rs::given_an_unparsable_config_when_add_runs_then_it_fails_and_leaves_the_file | exit 1 with TOML parse error, file unchanged |
| M-11 | unparsable config | `runex remove x` | file not rewritten | code only | src/app/config.rs::remove_abbr_refuses_a_file_runex_would_not_load | matches (exit 1, unchanged) |
| M-12 | config `version = 2` | `runex add a b` | rejected (only version 1) | config-reference (version field) | src/app/config.rs::parse_config_rejects_version_2 (parse only) | exit 1 `unsupported config version 2`, file unchanged |
| M-13 | config with unknown top-level field | `runex add a b` | unspecified (doctor --strict warns) | config-reference.md:588 | tests/cli_integration.rs::given_a_config_with_an_unknown_top_level_field_when_add_runs_then_the_field_is_kept | succeeds, unknown field kept |
| M-14 | read-only config (mode 444, dir writable) | `runex add rr r` | unspecified | — | [unix] tests/cli_integration.rs::given_a_read_only_config_when_add_runs_then_it_fails_and_leaves_file_and_mode (unix) | exit 1 `IO error: Permission denied (os error 13)`, file unchanged |
| M-15 | read-only config (mode 444, dir writable) | `runex remove a` | the write is refused, as `runex add` refuses it (M-14), and the file and its mode are left alone | config-reference.md:613 | [unix] tests/cli_integration.rs::given_a_read_only_config_when_remove_runs_then_it_fails_and_leaves_file_and_mode, ::given_a_mode_600_config_when_remove_runs_then_the_rewritten_file_stays_600; [unix] src/infra/config_store.rs::remove_abbr_block_refuses_mode_444_config | matches (fixed by #135). On Windows the read-only attribute already made the write fail before #135 |
| M-16 | config is a symlink into dotfiles | `runex add` / `runex remove` | edits through the link, link kept | config-reference.md:613 | src/infra/config_store.rs::append_abbr_block_writes_through_symlink_and_keeps_link; src/infra/config_store.rs::remove_abbr_block_writes_through_symlink_and_keeps_link | matches (remove probed: link kept) |
| M-17 | config hard-linked | `runex remove` | unspecified in docs; code docstring: the hard link is not preserved, the other name keeps the old content | — | [unix] tests/cli_integration.rs::given_a_hard_linked_config_when_remove_runs_then_the_other_name_keeps_the_old_rules (unix) | not probed |
| M-18 | interrupted write of config (crash mid-write) | add/remove | unspecified for config; cache: "never leaves a half-written cache" | setup.md:98 | src/infra/config_store.rs::given_a_temp_file_left_by_a_crash_when_remove_runs_then_the_config_is_rewritten_whole (remove only) | remove: matches (temp file + rename, a stale temp is replaced and removed). add appends in place, so a crash mid-append is not covered by any test |
| M-19 | `add` with empty key or empty expand | `runex add "" x` / `runex add k ""` | rejected | config-reference validation | tests/cli_integration.rs::given_an_empty_key_or_expand_when_add_runs_then_it_fails_and_writes_nothing; src/app/config.rs::parse_config_rejects_empty_key, ::parse_config_rejects_empty_expand (parse) | exit 1 with clear message; nothing written |
| M-20 | any config | `runex add ls lsd --when lsd` | rule with `when_command_exists = ["lsd"]` | config-reference.md:607 | tests/cli_integration.rs::given_any_config_when_add_runs_with_when_then_the_rule_carries_when_command_exists | matches |
| M-21 | first run, no config, no rc | `runex init bash -y` | config created with `gst` sample + Space bind, cache written, one source line appended | setup.md:9-24, README.md:55,108 | tests/cli_integration.rs::init_config_creates_file_at_given_path; tests/cli_integration.rs::init_seed_config_includes_keybind_trigger_and_gst_sample | matches |
| M-22 | config exists | `runex init bash -y` | config never overwritten, reported | setup.md:93 | tests/cli_integration.rs::init_config_already_exists_does_not_overwrite | matches (`Config already exists: …`) |
| M-23 | rc already has `# runex-init` | `runex init bash -y` again | rc left alone, cache rewritten | setup.md:32,96 | [unix] tests/cli_integration.rs::init_is_idempotent_marker_present | matches (`Source line already present`, 1 marker) |
| M-24 | rc with user lines | `runex init` | user lines untouched, block appended at end | setup.md:94 | [unix] tests/cli_integration.rs::init_preserves_existing_rcfile_lines | not probed |
| M-25 | rc is a symlink | `runex init` | not followed | setup.md:95 | [unix] tests/cli_integration.rs::init_does_not_follow_symlink_at_rc_file; [unix] tests/cli_integration.rs::init_marker_check_does_not_follow_symlink | not probed |
| M-26 | rc > 1 MB | `runex init` | marker check skipped, content intact | setup.md:97 | [unix] tests/cli_integration.rs::init_oversize_rcfile_keeps_prior_content_intact | not probed |
| M-27 | rc parent dir missing | `runex init` | unspecified | — | [unix] tests/cli_integration.rs::init_creates_rc_parent_dir_if_missing | not probed |
| M-28 | no `-y`, stdin empty/closed | `runex init bash` | each prompt defaults to No ([y/N]) | setup.md:13-15 | [unix] tests/cli_integration.rs::given_no_yes_flag_and_a_closed_stdin_when_init_bash_runs_then_it_writes_nothing_and_promises_no_expansion; tests/cli_integration.rs::init_prompt_confirm_huge_stdin_is_treated_as_no (clink); src/app/init.rs::given_declined_integration_when_init_ends_then_it_does_not_promise_expansion | matches: nothing written, and the closing message no longer promises expansion (fixed by #133) |
| M-29 | fresh state | `runex init fish -y` | an unknown shell is rejected before anything is written | setup.md:26 | src/cmd/init.rs::given_no_config_when_init_names_an_unknown_shell_then_it_fails_before_creating_the_config | matches: `error: unknown shell`, no config created (fixed by #134) |
| M-30 | `$SHELL` unsupported, `PSModulePath` set | `runex init` | picks pwsh | setup.md:26 | src/util/shell.rs::ps_module_path_means_pwsh_when_shell_var_names_no_shell (detection only; the init run itself is not spawned on Windows) | matches at the detection level |
| M-31 | clink lua exists and differs | `runex init clink` | asks before overwriting | setup.md:176 | tests/cli_integration.rs::init_clink_writes_lua_to_resolved_path; [unix] tests/cli_integration.rs::init_clink_refuses_symlink_at_install_path | not probed |
| M-32 | nu, `XDG_CONFIG_HOME` absolute | `runex init nu` | writes `$XDG_CONFIG_HOME/nushell/env.nu` | setup.md:66 | [unix] tests/nu_integration.rs::init_writes_env_nu_where_nu_loads_it; src/infra/env.rs::nu_ignores_a_relative_xdg_config_home | not probed |
| M-33 | bash cache installed, others not | `runex config reload` | one line per shell; refreshed / not installed | setup.md:81-87 | tests/cli_integration.rs::config_reload_regenerates_installed_caches; src/cmd/config.rs::reload_refreshes_installed_caches_and_reports_missing_ones | matches |
| M-34 | unparsable config | `runex config reload` | exit 1, caches untouched | setup.md:89 | tests/cli_integration.rs::config_reload_rejects_invalid_config_and_leaves_caches_alone | matches |
| M-35 | cache dir unreadable | `runex config reload` | unspecified | — | [unix] src/cmd/config.rs::reload_reports_an_unreadable_cache_dir_as_failed_and_exits_1 | not probed |
| M-36 | config missing | `runex config show` | fails with init hint | (tests) | tests/cli_integration.rs::config_show_missing_file_fails_with_init_hint; src/cmd/config.rs::show_missing_config_exits_1_without_spawning | not probed (opens a window) |
| M-37 | config exists | `runex config type` | prints contents | PRD.md:133 | tests/cli_integration.rs::config_type_prints_file_contents (+ CRLF tests) | not probed |
| M-38 | `RUNEX_CONFIG=A`, `--config B` | `runex config where` | B wins | PRD.md:142; config-reference.md:435 | src/infra/config_store.rs::default_config_path_env_override (env only) | matches (prints B) |
| M-39 | config missing | `runex config where` | prints path, fails | — | tests/cli_integration.rs::config_where_missing_file_prints_path_and_fails | not probed |
| M-40 | any | `runex export bash` / `--bin runex` | same content as cache incl. header; abs path or bare name | setup.md:106,118 | tests/cli_integration.rs::export_omitted_bin_bakes_current_exe_absolute_path; tests/cli_integration.rs::export_explicit_bin_runex_preserves_bare_name | not probed |
| M-41 | invalid / missing explicit config | `runex export bash` | unspecified | — | tests/cli_integration.rs::export_explicit_invalid_config_fails; tests/cli_integration.rs::export_explicit_missing_config_also_fails | not probed |
| M-42 | any | `runex precache --shell bash` (hidden) | unspecified (doctor flags `[precache]` as deprecated) | config-reference doctor table | tests/cli_integration.rs::given_any_config_when_hidden_precache_runs_for_bash_then_it_prints_the_cache_export | prints `export RUNEX_CMD_CACHE_V1=…`, exit 0 |
| M-43 | nu with paste_intercept | Ctrl+V → `paste-clipboard` (hidden) | unspecified | — | src/app/shell_export.rs::nu_paste_binding_invokes_runex_with_single_caret | not probed |
| M-44 | home folder name contains a curly single quote such as o’neil | `runex init pwsh`; the profile is loaded | Each single-quote character in the path is doubled in the profile line and in the integration script. | setup.md:160 | src/domain/shell.rs::pwsh_quote_string_doubles_every_single_quote_character; src/domain/integration.rs::integration_line_pwsh_doubles_a_curly_single_quote_in_path; src/app/shell_export.rs::bin_curly_single_quote_is_doubled_in_pwsh | not probed (no test runs PowerShell on such a path) |

## Probe side effect

| ID | Given | When | Then (expected) | Source of Then | Pinned by | Today |
|---|---|---|---|---|---|---|
| D-01 | valid config `version=1` + one rule | `doctor` | `[OK]    config_file: found`, `[OK]    config_parse: config loaded successfully`, exit 0 | SU:185-198 | tests/cli_integration.rs::doctor_passes_with_valid_config | matches |
| D-02 | `--config` names a missing file | `doctor` | config_file reported as not found, non-zero exit | CHANGELOG ~349, SU:89 | tests/cli_integration.rs::doctor_fails_with_missing_config, tests/cli_integration.rs::doctor_with_missing_explicit_config_marks_config_file_error | matches (`[ERROR] config_file: not found`, exit 1) |
| D-03 | `RUNEX_CONFIG` = missing path, no `--config` | `doctor` | same as D-02 for that path | CR:8, CR:435 | tests/cli_integration.rs::given_runex_config_names_a_missing_file_when_doctor_runs_then_config_file_is_an_error | matches |
| D-04 | `RUNEX_CONFIG` = missing, `--config` = valid | `doctor` | `--config` wins, config loads | CR:435 "Overridden by `--config`", PRD:141 | tests/cli_integration.rs::given_runex_config_missing_and_config_valid_when_doctor_runs_then_config_wins | matches (OK, exit 0) |
| D-05 | empty file | `doctor` | config rejected (`version` is required), ERROR config_parse, exit 1 | CR:20 | tests/cli_integration.rs::given_an_empty_config_file_when_doctor_runs_then_config_parse_is_an_error | matches; plain mode says only "TOML parse error at line 1, column 1", `--verbose` adds "missing field `version`" |
| D-06 | syntactically invalid TOML | `doctor` | ERROR config_parse with location, exit 1 | CR:543 | tests/cli_integration.rs::doctor_reports_parse_error_via_json_contract, tests/cli_integration.rs::doctor_verbose_shows_multiline_parse_error | matches |
| D-07 | `version = "1"` (wrong type) | `doctor` | rejected at load | CR:20 | tests/cli_integration.rs::given_version_as_a_string_when_doctor_runs_then_config_parse_is_an_error | matches (parse error, exit 1) |
| D-08 | `version = 2` | `doctor` | rejected: only 1 supported | CR:20 | tests/cli_integration.rs::doctor_parse_error_unsupported_version | matches |
| D-09 | no `version` line (older/hand-written config) | `doctor` | rejected (`version` required) | CR:20 | tests/cli_integration.rs::given_no_version_line_when_doctor_runs_then_config_parse_is_an_error | matches; message as D-05 |
| D-10 | `[[abr]]` table + `expad` beside `expand` | `doctor` (no --strict) | loads; typos silently ignored; `config loaded successfully` | CR:12 | tests/cli_integration.rs::given_typos_in_table_and_field_names_when_doctor_runs_without_strict_then_the_config_loads | matches |
| D-11 | same as D-10 | `doctor --strict` | `[WARN]  strict.unknown_field.abr ...` and `[WARN]  strict.unknown_field.abbr[1].expad: unknown field 'expad' in abbr[1] (did you mean 'expand'?)` — 1-based index | CR:588-596, CR:555 | src/app/doctor.rs::unknown_abbr_field_row_numbers_the_first_rule_as_one, ::every_rule_indexed_row_counts_rules_from_one | matches (fixed by #132) |
| D-12 | rule with `expad` and no `expand` | `doctor` | ERROR config_parse naming the problem; CR:543 says every rejected rule listed | CR:543 | tests/cli_integration.rs::given_a_rule_with_expad_and_no_expand_when_doctor_runs_then_config_parse_is_an_error | matches for exit/ERROR; plain mode shows only "TOML parse error at line 5, column 1", no config_rejected_rules row (docs' example covers per-field validation, missing field arguably out of scope → not counted as differs) |
| D-13 | config path is a directory | `doctor` | unspecified | — | tests/cli_integration.rs::given_the_config_path_is_a_directory_when_doctor_runs_then_config_parse_is_an_error | `[OK]    config_file: found` then `[ERROR] config_parse: IO error: Access is denied. (os error 5)` — misleading but docs silent |
| D-14 | unreadable file (no read permission) | `doctor` | unspecified (fails to load, exit 1 per SU:89) | SU:89 | [unix] tests/cli_integration.rs::given_an_unreadable_config_when_doctor_runs_then_config_parse_is_an_error (unix, skipped as root) | matches (WSL, uid 1000) |
| D-15 | non-UTF-8 bytes in config | `doctor` | unspecified; load fails | — | tests/cli_integration.rs::given_non_utf8_bytes_in_the_config_when_doctor_runs_then_config_parse_is_an_error | `[ERROR] config_parse: IO error: stream did not contain valid UTF-8`, exit 1 |
| D-16 | very large config (>10,000 rules) | `doctor` | rejected at the 10,001st rule | CHANGELOG ~371 | tests/cli_integration.rs::given_ten_thousand_and_one_rules_when_doctor_runs_then_config_parse_is_an_error | matches |
| D-17 | `[precache]` section present | `doctor --strict` | WARN precache deprecation | CR:137 | src/app/doctor.rs::precache_deprecation_warns_when_section_is_present | not probed |
| D-18 | invalid rule fields (empty key, etc.) | `doctor` | ERROR config_parse first error + WARN config_rejected_rules + one WARN per field | CR:543-553 | tests/cli_integration.rs::given_rules_with_invalid_fields_when_doctor_runs_then_it_reports_the_parse_error_and_each_rejected_field | matches |
| D-19 | rc file lacks marker | `doctor` | WARN `integration:<shell>: marker missing ... run runex init <shell>` | CR:568, SU:120 | src/infra/integration_check.rs::rcfile_marker_absent_returns_missing | matches (nu row observed) |
| D-20 | rc file uses pre-0.1.16 `runex export` line | `doctor` | WARN outdated, names fix | CR:568 | src/infra/integration_check.rs::outdated_when_only_legacy_eval_present | matches (bash/zsh rows observed) |
| D-21 | cache with older schema version | `doctor` | WARN `integration:<shell>:cache`, run `runex init` | CR:570, design.md:16 | tests/cli_integration.rs::given_a_cache_of_an_older_schema_when_doctor_runs_then_it_warns_to_rerun_init | matches ("version 2 but this runex expects version 3") |
| D-22 | no cache | `doctor` | OK row naming `runex init <shell>` | CR:569 | src/infra/integration_check.rs::skipped_when_cache_does_not_exist | matches |
| D-23 | clink lua differs from current output | `doctor` | WARN `integration:clink: outdated` | CR:572, SU:217 | src/infra/integration_check.rs::clink_lua_drift_returns_outdated | matches |
| D-24 | any state | `doctor` | never edits a file | SU:81, SU:209 | tests/cli_integration.rs::given_a_config_and_stale_caches_when_doctor_runs_then_no_file_changes (redirected home only) | matches |
| D-25 | shell alias equals an abbr key | `doctor` (aliases on) | WARN about collision | CHANGELOG ~92 | src/app/shell_alias_conflicts.rs::collect_shell_alias_conflicts_reports_pwsh_and_bash | not probed (spawns shells) |
| D-26 | same | `doctor --no-shell-aliases` | alias checks skipped, no shells spawned | PRD:119 | tests/cli_integration.rs::doctor_no_shell_aliases_skips_external_shells | matches (no alias rows) |
| D-27 | valid config | `doctor --json` | JSON array of {name,status,detail} | RM:127, PRD:144 | tests/cli_integration.rs::doctor_json_is_valid_json_array, tests/cli_integration.rs::json_doctor_contract_pins_name_and_status_enum | matches |
| D-28 | parse error | `doctor --verbose` | full multi-line error | PRD:121 | tests/cli_integration.rs::doctor_verbose_shows_multiline_parse_error | matches |
| D-29 | any | `version` | `runex <ver> (<commit>)`, exit 0 | PRD:138 | tests/cli_integration.rs::version_shows_version_string | matches |
| D-30 | any | `version --json` | `{version, commit}` | RM:127 | tests/cli_integration.rs::version_json_has_version_field, tests/cli_integration.rs::json_version_has_required_fields | matches |
| D-31 | — | `runex` with no subcommand | unspecified (usage) | — | tests/cli_integration.rs::given_no_subcommand_when_runex_runs_then_usage_goes_to_stderr_with_exit_2 | usage to stderr, exit 2 |
| D-32 | — | `runex bogus` | unspecified | — | tests/cli_integration.rs::given_an_unknown_subcommand_when_runex_runs_then_it_names_it_with_exit_2 | `error: unrecognized subcommand 'bogus'`, exit 2 |
| D-33 | — | `runex doctor --bogus` | unspecified | — | tests/cli_integration.rs::given_an_unknown_doctor_flag_when_runex_runs_then_it_names_it_with_exit_2 | `error: unexpected argument '--bogus' found`, exit 2 |
| D-34 | — | `runex --help` | lists every subcommand | RM:127 | tests/cli_integration.rs::given_any_state_when_help_runs_then_every_public_subcommand_is_listed_and_hidden_ones_are_not | matches (expand,list,doctor,version,export,which,timings,add,remove,config,init; hook/paste-clipboard hidden per PRD) |
