//! What `which`, `which --why`, `which --json` and `expand --dry-run`
//! print for each reason a matching rule is passed over, and what
//! `expand` prints for a per-shell expansion and for a cursor
//! placeholder. The sentences behind these tests are in
//! `docs/config-reference.md`, "Reasons a rule is skipped" and
//! "Per-shell form".

use std::io::Write;
use std::path::Path;
use std::process::Command;
use tempfile::{NamedTempFile, TempDir};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_runex")
}

/// Rule numbers in the assertions below are positions in this file.
const CONFIG: &str = r#"version = 1

[[abbr]]
key = "same"
expand = "same"

[[abbr]]
key = "po"
expand = { pwsh = "pwsh-only" }

[[abbr]]
key = "bl"
expand = "{}"

[[abbr]]
key = "ls"
expand = "never"
when_command_exists = ["runex-test-tool", "runex-no-such-command"]

[[abbr]]
key = "ls"
expand = "runex-test-tool -l"
when_command_exists = ["runex-test-tool"]

[[abbr]]
key = "cur"
expand = "git commit -m '{}'"

[[abbr]]
key = "ps"
expand = { default = "dflt", zsh = "for-zsh", nu = "for-nu" }

[[abbr]]
key = "mix"
expand = "mix"

[[abbr]]
key = "mix"
expand = { pwsh = "p" }

[[abbr]]
key = "gone"
expand = "gone"

[[abbr]]
key = "gone"
expand = "x"
when_command_exists = ["runex-no-such-command"]

[[abbr]]
key = "poblank"
expand = { pwsh = "p" }

[[abbr]]
key = "poblank"
expand = "{}"

[[abbr]]
key = "loopblank"
expand = "loopblank"

[[abbr]]
key = "loopblank"
expand = "{}"

[[abbr]]
key = "big{number}"
expand = "cd {number}"
number = "12345678901234567890123456789012"
"#;

struct Fixture {
    config: NamedTempFile,
    installed: TempDir,
}

/// `CONFIG` on disk, and a directory where `runex-test-tool` is installed.
/// No machine has a program of that name, so it is found only there.
fn fixture() -> Fixture {
    let mut config = NamedTempFile::new().unwrap();
    config.write_all(CONFIG.as_bytes()).unwrap();
    config.flush().unwrap();
    let installed = tempfile::tempdir().unwrap();
    let tool = installed.path().join(if cfg!(windows) { "runex-test-tool.exe" } else { "runex-test-tool" });
    std::fs::write(&tool, b"").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    Fixture { config, installed }
}

/// stdout of a successful `runex <args>` against the fixture, with
/// line endings as `\n`.
fn stdout(fixture: &Fixture, args: &[&str]) -> String {
    let config: &Path = fixture.config.path();
    let out = Command::new(bin())
        .arg("--config")
        .arg(config)
        .arg("--path-prepend")
        .arg(fixture.installed.path())
        .args(args)
        .env_remove("RUNEX_CMD_CACHE_V1")
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?} failed: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n")
}

fn json(fixture: &Fixture, args: &[&str]) -> serde_json::Value {
    let mut full = vec!["--json"];
    full.extend_from_slice(args);
    serde_json::from_str(&stdout(fixture, &full)).expect("--json prints JSON")
}

// ─── a rule whose expansion is its own key ───────────────────────────────────

#[test]
fn a_self_loop_is_reported_as_a_no_op() {
    let f = fixture();
    assert_eq!(
        stdout(&f, &["which", "same", "--why", "--shell", "bash"]),
        "same  [no-op: key and expansion are identical]\n  rule #1 skipped: key == expand (self-loop)\n"
    );
    assert_eq!(
        stdout(&f, &["expand", "--token", "same", "--dry-run", "--shell", "bash"]),
        "token: same\nrule #1 skipped: self-loop\nno rule for 'same' passed all conditions\nresult: pass-through\n"
    );
    assert_eq!(
        json(&f, &["which", "same", "--shell", "bash"]),
        serde_json::json!({ "result": "all_skipped", "token": "same", "skipped": [[1, { "reason": "self_loop" }]] })
    );
}

// ─── a rule with no expansion for the shell asked about ──────────────────────

#[test]
fn a_rule_without_an_entry_for_the_shell_is_skipped_and_the_token_passes_through() {
    let f = fixture();
    assert_eq!(
        stdout(&f, &["which", "po", "--why", "--shell", "bash"]),
        "po  [skipped: no entry for current shell]\n  rule #2 skipped: no expand entry for current shell\n"
    );
    assert_eq!(
        stdout(&f, &["expand", "--token", "po", "--dry-run", "--shell", "bash"]),
        "token: po\nrule #2 skipped: no entry for current shell\nno rule for 'po' passed all conditions\nresult: pass-through\n"
    );
    assert_eq!(
        json(&f, &["which", "po", "--shell", "bash"]),
        serde_json::json!({ "result": "all_skipped", "token": "po", "skipped": [[2, { "reason": "no_shell_entry" }]] })
    );
    assert_eq!(stdout(&f, &["expand", "--token", "po", "--shell", "bash"]), "po");
    assert_eq!(stdout(&f, &["expand", "--token", "po", "--shell", "pwsh"]), "pwsh-only");
}

// ─── a rule whose expansion is only the cursor placeholder ───────────────────

#[test]
fn a_rule_that_is_blank_without_its_placeholder_is_skipped() {
    let f = fixture();
    assert_eq!(
        stdout(&f, &["which", "bl", "--why", "--shell", "bash"]),
        "bl  [skipped: expand is blank]\n  rule #3 skipped: expand is blank once {} is removed\n"
    );
    assert_eq!(
        stdout(&f, &["expand", "--token", "bl", "--dry-run", "--shell", "bash"]),
        "token: bl\nrule #3 skipped: blank expansion\nno rule for 'bl' passed all conditions\nresult: pass-through\n"
    );
    assert_eq!(
        json(&f, &["which", "bl", "--shell", "bash"]),
        serde_json::json!({ "result": "all_skipped", "token": "bl", "skipped": [[3, { "reason": "blank_expansion" }]] })
    );
}

// ─── a failed condition before the rule that matches ─────────────────────────

#[test]
fn a_failed_condition_lists_found_and_missing_commands_before_the_rule_that_matched() {
    let f = fixture();
    assert_eq!(
        stdout(&f, &["which", "ls", "--why", "--shell", "bash"]),
        "ls  ->  runex-test-tool -l\n  rule #4 skipped: when_command_exists [runex-test-tool: found, runex-no-such-command: NOT FOUND]\n  rule #5 matched\n  condition: when_command_exists 'runex-test-tool' -> found\n"
    );
    assert_eq!(
        stdout(&f, &["expand", "--token", "ls", "--dry-run", "--shell", "bash"]),
        "token: ls\nrule #4 skipped: when_command_exists\n  runex-test-tool: found\n  runex-no-such-command: NOT FOUND\nmatched rule #5 (key = 'ls')\nconditions:\n  when_command_exists 'runex-test-tool': found\nresult: expanded  ->  runex-test-tool -l\n"
    );
    assert_eq!(
        json(&f, &["which", "ls", "--shell", "bash"]),
        serde_json::json!({
            "result": "expanded",
            "key": "ls",
            "expansion": "runex-test-tool -l",
            "rule_index": 5,
            "satisfied_conditions": ["runex-test-tool"],
            "skipped": [[4, {
                "reason": "condition_failed",
                "found_commands": ["runex-test-tool"],
                "missing_commands": ["runex-no-such-command"],
            }]],
        })
    );
}

// ─── two reasons for one token ───────────────────────────────────────────────

#[test]
fn a_self_loop_and_a_missing_shell_entry_share_one_headline() {
    let f = fixture();
    assert_eq!(
        stdout(&f, &["which", "mix", "--why", "--shell", "bash"]),
        "mix  [skipped: self-loop or no entry for current shell]\n  rule #8 skipped: key == expand (self-loop)\n  rule #9 skipped: no expand entry for current shell\n"
    );
}

/// The first line `which` prints when every matching rule is skipped,
/// for each row of the list in "Reasons a rule is skipped".
#[test]
fn each_combination_of_reasons_has_the_documented_first_line() {
    let f = fixture();
    for (token, rest) in [
        ("gone", "[skipped: runex-no-such-command not found]"),
        ("same", "[no-op: key and expansion are identical]"),
        ("loopblank", "[no-op: key and expansion are identical]"),
        ("big128", "[no-op: key and expansion are identical]"),
        ("po", "[skipped: no entry for current shell]"),
        ("mix", "[skipped: self-loop or no entry for current shell]"),
        ("bl", "[skipped: expand is blank]"),
        ("poblank", "[skipped: no entry for current shell]"),
    ] {
        assert_eq!(
            stdout(&f, &["which", token, "--shell", "bash"]),
            format!("{token}  {rest}\n"),
            "token: {token}"
        );
    }
}

// ─── expand ──────────────────────────────────────────────────────────────────

#[test]
fn expand_prints_the_cursor_offset_after_a_unit_separator() {
    let f = fixture();
    assert_eq!(
        stdout(&f, &["expand", "--token", "cur", "--shell", "bash"]),
        "git commit -m ''\u{1f}15",
        "the placeholder is removed and its byte offset follows U+001F"
    );
}

#[test]
fn a_per_shell_expansion_uses_the_shells_entry_and_falls_back_to_default() {
    let f = fixture();
    for (shell, expected) in [
        ("zsh", "for-zsh"),
        ("nu", "for-nu"),
        ("bash", "dflt"),
        ("pwsh", "dflt"),
        ("clink", "dflt"),
    ] {
        assert_eq!(stdout(&f, &["expand", "--token", "ps", "--shell", shell]), expected, "shell: {shell}");
    }
}
