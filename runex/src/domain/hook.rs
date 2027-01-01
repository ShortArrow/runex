//! Per-keystroke hook logic shared by every shell. Shells provide a
//! thin "buffer + cursor in, eval-able string out" adapter and all the real
//! expansion logic — command-position detection, token extraction, cursor
//! placeholder handling, shell escaping — lives here in Rust.

use crate::domain::expand::expand;
use crate::domain::model::{Config, ExpandResult, Shell};
use crate::domain::shell::{bash_quote_buffer, lua_quote_string, pwsh_double_quote_string};

/// Outcome of a hook call — what the shell adapter should do to its buffer.
///
/// `line` is the full new buffer text and `cursor` is the new cursor
/// position as a **byte offset** from the start of `line`. The byte
/// offset is the domain layer's internal unit; conversion to / from the
/// shell-native unit (char count for bash/zsh, grapheme cluster count
/// for nu, UTF-16 code units
/// for pwsh, bytes for clink) is the caller's responsibility via
/// `app::hook::shell_cursor_to_byte` on the way in and `app::hook::render`
/// on the way out (issue #6). Shells are expected to replace their
/// buffer and cursor with these values atomically.
///
/// Invariant: `cursor` is measured against `line` as it is here, so a
/// renderer must reproduce `line` character for character — any
/// character it drops or rewrites moves the cursor (issue #21).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum HookAction {
    /// The token at the cursor expanded; shell should replace the buffer.
    Replace { line: String, cursor: usize },
    /// No expansion happened; shell should just insert a literal space at the
    /// cursor (the conventional trigger fallback).
    InsertSpace { line: String, cursor: usize },
}

/// Core hook entry point, shell-agnostic.
///
/// `line` is the shell's current buffer, `cursor` is the byte offset of the
/// caret. If a known abbreviation ends at the cursor and the prefix is a
/// command position, expand it; otherwise fall back to inserting a space.
pub(crate) fn hook<F>(
    config: &Config,
    shell: Shell,
    line: &str,
    cursor: usize,
    command_exists: F,
) -> HookAction
where
    F: Fn(&str) -> bool,
{
    let cursor = cursor.min(line.len());

    // If the cursor is not at a space boundary (mid-word), treat this like any
    // other printable key: insert a space at the cursor and don't try to
    // expand.
    if cursor < line.len() && !line[cursor..].starts_with(' ') {
        return insert_space(line, cursor);
    }

    let left = &line[..cursor];
    let Some(token_start) = token_start_of(left) else {
        return insert_space(line, cursor);
    };
    let token = &left[token_start..];
    if token.is_empty() {
        return insert_space(line, cursor);
    }

    let prefix = &line[..token_start];
    if !is_command_position(prefix) {
        return insert_space(line, cursor);
    }

    if !is_known_token(config, token) {
        return insert_space(line, cursor);
    }

    match expand(config, token, shell, command_exists) {
        ExpandResult::Expanded { text, cursor_offset } => {
            let right = &line[cursor..];
            let mut new_line = String::with_capacity(prefix.len() + text.len() + right.len() + 1);
            new_line.push_str(prefix);
            new_line.push_str(&text);
            // When the expansion declares a cursor placeholder, suppress the
            // trigger space and park the cursor exactly where the rule asked
            // for. Without a placeholder, replay the trigger space so the
            // typing flow matches what an ordinary key press would have done.
            let (cursor_after_expand, suppress_trigger_space) = match cursor_offset {
                Some(off) => (token_start + off, true),
                None => (token_start + text.len(), false),
            };
            if !suppress_trigger_space {
                new_line.insert(cursor_after_expand, ' ');
            }
            new_line.push_str(right);
            let final_cursor = if suppress_trigger_space {
                cursor_after_expand
            } else {
                cursor_after_expand + 1
            };
            HookAction::Replace {
                line: new_line,
                cursor: final_cursor,
            }
        }
        ExpandResult::PassThrough(_) => insert_space(line, cursor),
    }
}

fn insert_space(line: &str, cursor: usize) -> HookAction {
    let mut new_line = String::with_capacity(line.len() + 1);
    new_line.push_str(&line[..cursor]);
    new_line.push(' ');
    new_line.push_str(&line[cursor..]);
    HookAction::InsertSpace {
        line: new_line,
        cursor: cursor + 1,
    }
}

/// Returns the byte index where the last whitespace-delimited token starts
/// in `left` (i.e. the candidate abbreviation to expand). Returns `None` when
/// `left` is empty.
fn token_start_of(left: &str) -> Option<usize> {
    if left.is_empty() {
        return None;
    }
    Some(left.rfind(' ').map_or(0, |i| i + 1))
}

fn is_known_token(config: &Config, token: &str) -> bool {
    config
        .abbr
        .iter()
        .any(|abbr| crate::domain::expand::match_rule(abbr, token).is_some())
}

/// Render a `HookAction` into a shell-specific eval-able string. The shell
/// integration script consumes this verbatim via `eval` (or equivalent).
///
/// ## Why a `match` instead of a trait
///
/// A textbook DIP refactor would introduce a `Renderer` trait with one
/// impl per shell. We deliberately don't: there are five shells, the
/// rendering logic for each is a single `format!`, and the shell list
/// is closed (we wouldn't add a sixth at runtime). A trait would
/// fragment five trivial format strings across five files without
/// improving testability — the existing per-shell unit tests in this
/// module already exercise each arm independently.
pub(crate) fn render_action(shell: Shell, action: &HookAction) -> String {
    let (line, cursor) = match action {
        HookAction::Replace { line, cursor } | HookAction::InsertSpace { line, cursor } => {
            (line, cursor)
        }
    };
    match shell {
        Shell::Bash => format!(
            "READLINE_LINE={}; READLINE_POINT={}",
            bash_quote_buffer(line),
            cursor,
        ),
        Shell::Zsh => {
            let (lb, rb) = line.split_at(*cursor);
            format!("LBUFFER={}; RBUFFER={}", bash_quote_buffer(lb), bash_quote_buffer(rb))
        }
        Shell::Pwsh => format!(
            "$__RUNEX_LINE = {}\n$__RUNEX_CURSOR = {}",
            pwsh_double_quote_string(line),
            cursor,
        ),
        Shell::Clink => format!(
            "return {{ line = {}, cursor = {} }}",
            lua_quote_string(line),
            cursor,
        ),
        // nu has no safe `eval`; the bootstrap reads the emitted JSON object
        // with `from json` and applies the replace/set-cursor itself. Two
        // fields, machine-parsable, no string escaping inside nu.
        Shell::Nu => format!(
            "{{\"line\": {}, \"cursor\": {}}}",
            serde_json::to_string(line).unwrap_or_else(|_| "\"\"".into()),
            cursor,
        ),
    }
}

/// Returns `true` when the characters to the left of the token we're about to
/// consider represent a position where a fresh command name is expected.
///
/// Command position is:
/// - the very start of the line (after trimming trailing spaces), or
/// - immediately after a pipeline / list operator (`|`, `||`, `&&`, `;`), or
/// - immediately after `sudo ` that is itself in command position (e.g.
///   `sudo gcm` should still expand `gcm`).
///
/// Anything else (mid-arguments, after `=`, inside a command's arguments) is
/// treated as non-command-position and abbreviations should not expand.
pub(crate) fn is_command_position(prefix: &str) -> bool {
    let trimmed = trim_trailing_spaces(prefix);

    if trimmed.is_empty() {
        return true;
    }

    if ends_with_pipeline_operator(trimmed) {
        return true;
    }

    if let Some(before_sudo) = strip_trailing_sudo(trimmed) {
        let before_sudo = trim_trailing_spaces(before_sudo);
        if before_sudo.is_empty() {
            return true;
        }
        return ends_with_pipeline_operator(before_sudo);
    }

    false
}

fn trim_trailing_spaces(s: &str) -> &str {
    s.trim_end_matches(' ')
}

fn ends_with_pipeline_operator(s: &str) -> bool {
    // Order matters: check two-char operators before one-char `|`.
    s.ends_with("&&")
        || s.ends_with("||")
        || s.ends_with('|')
        || s.ends_with(';')
}

/// If `prefix` ends with the whitespace-separated word `sudo`, returns the
/// slice before it (including any trailing whitespace that preceded `sudo`).
/// Returns `None` otherwise.
fn strip_trailing_sudo(prefix: &str) -> Option<&str> {
    // Previous word is whatever follows the last space (or the whole prefix
    // when there is no space).
    let prev_word_start = prefix.rfind(' ').map_or(0, |i| i + 1);
    let prev_word = &prefix[prev_word_start..];
    if prev_word == "sudo" {
        Some(&prefix[..prev_word_start])
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_position_empty_prefix_is_true() {
        assert!(is_command_position(""));
    }

    #[test]
    fn command_position_only_spaces_is_true() {
        assert!(is_command_position("    "));
    }

    #[test]
    fn command_position_after_pipe_is_true() {
        assert!(is_command_position("ls | "));
        assert!(is_command_position("ls |"));
    }

    #[test]
    fn command_position_after_logical_or_is_true() {
        assert!(is_command_position("foo || "));
    }

    #[test]
    fn command_position_after_logical_and_is_true() {
        assert!(is_command_position("foo && "));
    }

    #[test]
    fn command_position_after_semicolon_is_true() {
        assert!(is_command_position("foo; "));
    }

    #[test]
    fn command_position_after_sudo_at_start_is_true() {
        assert!(is_command_position("sudo "));
    }

    #[test]
    fn command_position_after_sudo_following_pipe_is_true() {
        assert!(is_command_position("ls | sudo "));
    }

    #[test]
    fn command_position_after_sudo_mid_args_is_false() {
        // `sudo` as an argument to another command is NOT command position.
        assert!(!is_command_position("echo sudo "));
    }

    #[test]
    fn command_position_middle_of_args_is_false() {
        assert!(!is_command_position("ls -la "));
        assert!(!is_command_position("git commit -m "));
    }

    #[test]
    fn command_position_not_fooled_by_substring_sudo() {
        // "pseudo" ends in "sudo" but isn't the word sudo.
        assert!(!is_command_position("pseudo "));
    }

    #[test]
    fn command_position_does_not_expand_after_assignment() {
        // `VAR=value cmd` – after `VAR=` we're not in command position here
        // (the whole `VAR=value` is a preceding assignment, but our simple
        // model intentionally treats this as non-command-position; abbrevs
        // shouldn't fire for the RHS of an assignment).
        assert!(!is_command_position("VAR="));
    }

    // ---- hook() behaviour ----

    use crate::app::config::parse_config;

    fn sample_config() -> Config {
        parse_config(
            r#"
            version = 1
            [[abbr]]
            key = "gcm"
            expand = "git commit -m"

            [[abbr]]
            key = "gca"
            expand = "git commit -am '{}'"

            [[abbr]]
            key = "ls"
            expand = "lsd"
            when_command_exists = ["lsd"]
            "#,
        )
        .unwrap()
    }

    fn always_exists(_: &str) -> bool { true }
    fn never_exists(_: &str) -> bool { false }

    #[test]
    fn hook_inserts_space_on_empty_line() {
        let config = sample_config();
        let action = hook(&config, Shell::Bash, "", 0, always_exists);
        assert_eq!(action, HookAction::InsertSpace { line: " ".into(), cursor: 1 });
    }

    #[test]
    fn hook_inserts_space_for_unknown_token() {
        let config = sample_config();
        let action = hook(&config, Shell::Bash, "nope", 4, always_exists);
        assert_eq!(action, HookAction::InsertSpace { line: "nope ".into(), cursor: 5 });
    }

    #[test]
    fn hook_inserts_space_when_not_in_command_position() {
        let config = sample_config();
        // `echo gcm` - gcm is an argument to echo, not a command name.
        let action = hook(&config, Shell::Bash, "echo gcm", 8, always_exists);
        assert_eq!(action, HookAction::InsertSpace { line: "echo gcm ".into(), cursor: 9 });
    }

    #[test]
    fn hook_inserts_space_without_expanding_when_cursor_is_mid_word() {
        let config = sample_config();
        // The left part `gcm` is a known key, but the cursor sits before `x`.
        let action = hook(&config, Shell::Bash, "gcmx", 3, always_exists);
        assert_eq!(action, HookAction::InsertSpace { line: "gcm x".into(), cursor: 4 });
    }

    #[test]
    fn hook_clamps_a_cursor_past_the_end_of_the_line() {
        let config = sample_config();
        let action = hook(&config, Shell::Bash, "gcm", 99, always_exists);
        assert_eq!(
            action,
            HookAction::Replace { line: "git commit -m ".into(), cursor: 14 }
        );
    }

    #[test]
    fn hook_expands_known_token_at_command_position() {
        let config = sample_config();
        let action = hook(&config, Shell::Bash, "gcm", 3, always_exists);
        // Expanded "git commit -m" (13 chars) then the triggering space.
        assert_eq!(
            action,
            HookAction::Replace { line: "git commit -m ".into(), cursor: 14 }
        );
    }

    fn glob_config() -> Config {
        let mut config = sample_config();
        config.abbr.push(crate::domain::model::Abbr {
            key: "g*".into(),
            expand: crate::domain::model::PerShellString::All("git {*}".into()),
            when_command_exists: None,
            number: None,
            match_kind: Some(crate::domain::model::MatchKind::Glob),
        });
        config
    }

    /// The hook must treat a token that only a glob rule matches as
    /// known; otherwise it inserts a space before `expand` is consulted
    /// (issue #19).
    #[test]
    fn hook_expands_a_token_matched_only_by_a_glob_rule() {
        let action = hook(&glob_config(), Shell::Bash, "sudo gco", 8, always_exists);
        assert_eq!(action, HookAction::Replace { line: "sudo git co ".into(), cursor: 12 });
    }

    #[test]
    fn hook_prefers_the_exact_rule_over_a_glob_rule() {
        let action = hook(&glob_config(), Shell::Bash, "gcm", 3, always_exists);
        assert_eq!(action, HookAction::Replace { line: "git commit -m ".into(), cursor: 14 });
    }

    #[test]
    fn hook_expands_token_after_sudo() {
        let config = sample_config();
        let action = hook(&config, Shell::Bash, "sudo gcm", 8, always_exists);
        assert_eq!(
            action,
            HookAction::Replace { line: "sudo git commit -m ".into(), cursor: 19 }
        );
    }

    #[test]
    fn hook_handles_cursor_placeholder() {
        let config = sample_config();
        // Rule: `expand = "git commit -am '{}'"`. After expansion the `{}` is
        // removed and the cursor lands at that position. The trigger space is
        // suppressed because the placeholder author already chose where the
        // cursor should rest — inserting a space would push the cursor away
        // from the intended spot (issue #3).
        let action = hook(&config, Shell::Bash, "gca", 3, always_exists);
        if let HookAction::Replace { line, cursor } = action {
            assert_eq!(line, "git commit -am ''");
            assert_eq!(cursor, 16);
        } else {
            panic!("expected Replace, got {:?}", action);
        }
    }

    #[test]
    fn hook_respects_when_command_exists_failure() {
        let config = sample_config();
        // `ls` rule requires `lsd` to exist; with never_exists() it should skip.
        let action = hook(&config, Shell::Bash, "ls", 2, never_exists);
        assert_eq!(action, HookAction::InsertSpace { line: "ls ".into(), cursor: 3 });
    }

    #[test]
    fn hook_preserves_text_right_of_cursor() {
        let config = sample_config();
        // Buffer: "gcm xyz", cursor at 3 (right after "gcm").
        let action = hook(&config, Shell::Bash, "gcm xyz", 3, always_exists);
        if let HookAction::Replace { line, cursor } = action {
            assert_eq!(line, "git commit -m  xyz");
            assert_eq!(cursor, 14);
        } else {
            panic!("expected Replace, got {:?}", action);
        }
    }

    // ---- render_action() ----

    #[test]
    fn render_bash_quotes_single_quotes_in_expansion() {
        let action = HookAction::Replace {
            line: "git commit -am '' ".into(),
            cursor: 17,
        };
        let out = render_action(Shell::Bash, &action);
        // bash_quote_buffer wraps in single quotes and escapes embedded ones
        // with the `'\''` pattern.
        assert!(out.starts_with("READLINE_LINE="));
        assert!(out.contains("'\\''"), "render output should escape quotes: {}", out);
        assert!(out.ends_with("; READLINE_POINT=17"));
    }

    /// A PSReadLine buffer can hold a newline (multi-line paste, Shift+Enter).
    /// The eval text must carry it as an escape rather than dropping it:
    /// the cursor is measured against the full line, so a shortened line
    /// lands the cursor past the end (issue #21).
    #[test]
    fn render_pwsh_keeps_embedded_newline() {
        let action = HookAction::InsertSpace {
            line: "scp a\nb ".into(),
            cursor: 8,
        };
        let out = render_action(Shell::Pwsh, &action);
        assert_eq!(out, "$__RUNEX_LINE = \"scp a`nb \"\n$__RUNEX_CURSOR = 8");
    }

    #[test]
    fn render_zsh_splits_lbuffer_rbuffer() {
        let action = HookAction::Replace {
            line: "git commit -m  xyz".into(),
            cursor: 14,
        };
        let out = render_action(Shell::Zsh, &action);
        assert!(out.contains("LBUFFER="));
        assert!(out.contains("RBUFFER="));
    }
}
