//! The output of `precache`, `timings` and `paste-clipboard`, and the
//! two paths of `hook` that skip expansion. `tests/cli_integration.rs`
//! also runs `precache`, `timings` and both `hook` paths. The sentences behind these tests are in
//! `docs/config-reference.md`: "`[precache]` (deprecated)",
//! "`runex timings`", "`[keybind.paste_intercept]`" and "Length limits".

use std::io::Write;
use std::path::Path;
use std::process::Command;
use tempfile::{NamedTempFile, TempDir};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_runex")
}

fn write_config(toml: &str) -> NamedTempFile {
    let mut f = NamedTempFile::new().unwrap();
    f.write_all(toml.as_bytes()).unwrap();
    f.flush().unwrap();
    f
}

/// A directory holding an empty executable for each name, to stand in
/// for installed commands through `--path-prepend`. Use names no machine
/// has, or the real program is found when the directory is ignored.
fn fake_bin_dir(cmds: &[&str]) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for cmd in cmds {
        let name = if cfg!(windows) { format!("{cmd}.exe") } else { cmd.to_string() };
        let path = dir.path().join(name);
        std::fs::write(&path, b"").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    dir
}

struct Run {
    stdout: String,
    stderr: String,
    code: Option<i32>,
}

fn run(args: &[&str], config: &Path, path_prepend: Option<&Path>) -> Run {
    let mut cmd = Command::new(bin());
    cmd.arg("--config").arg(config);
    if let Some(p) = path_prepend {
        cmd.arg("--path-prepend").arg(p);
    }
    // A cache left in the environment by the caller's shell must not
    // decide what `timings` reports.
    cmd.env_remove("RUNEX_CMD_CACHE_V1");
    let out = cmd.args(args).output().unwrap();
    Run {
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        code: out.status.code(),
    }
}

const TWO_CONDITIONS: &str = r#"version = 1

[[abbr]]
key = "ls"
expand = "runex-test-tool"
when_command_exists = ["runex-test-tool"]

[[abbr]]
key = "zip"
expand = "7z a"
when_command_exists = ["7z", "runex-test-tool"]

[[abbr]]
key = "gcm"
expand = "git commit -m"
"#;

// ─── precache ────────────────────────────────────────────────────────────────

#[test]
fn precache_list_commands_prints_each_named_command_once_without_a_newline() {
    let config = write_config(TWO_CONDITIONS);
    let out = run(&["precache", "--shell", "bash", "--list-commands"], config.path(), None);
    assert_eq!(out.code, Some(0), "stderr: {}", out.stderr);
    let mut names: Vec<&str> = out.stdout.split(',').collect();
    names.sort_unstable();
    assert_eq!(names, ["7z", "runex-test-tool"], "stdout: {:?}", out.stdout);
}

#[test]
fn precache_list_commands_prints_nothing_when_path_only_is_set() {
    let config = write_config(&format!("{TWO_CONDITIONS}\n[precache]\npath_only = true\n"));
    let out = run(&["precache", "--shell", "bash", "--list-commands"], config.path(), None);
    assert_eq!(out.code, Some(0), "stderr: {}", out.stderr);
    assert_eq!(out.stdout, "");
}

/// The JSON between `prefix` and `suffix` on the one line `precache`
/// prints.
fn cache_json(stdout: &str, prefix: &str, suffix: &str) -> serde_json::Value {
    let line = stdout.trim_end_matches(['\r', '\n']);
    let body = line
        .strip_prefix(prefix)
        .and_then(|rest| rest.strip_suffix(suffix))
        .unwrap_or_else(|| panic!("expected {prefix}…{suffix}, got {line:?}"));
    serde_json::from_str(body).unwrap_or_else(|e| panic!("not JSON ({e}): {body:?}"))
}

#[test]
fn precache_resolved_takes_the_callers_word_for_which_commands_exist() {
    let config = write_config(TWO_CONDITIONS);
    let out = run(
        &["precache", "--shell", "bash", "--resolved", "runex-test-tool=1,7z=0,extra=1"],
        config.path(),
        None,
    );
    assert_eq!(out.code, Some(0), "stderr: {}", out.stderr);
    let cache = cache_json(&out.stdout, "export RUNEX_CMD_CACHE_V1='", "'");
    assert_eq!(cache["commands"], serde_json::json!({ "runex-test-tool": true, "7z": false }));
    let fingerprint = cache["fingerprint"].as_str().expect("fingerprint is a string");
    assert!(
        !fingerprint.is_empty() && fingerprint.chars().all(|c| c.is_ascii_hexdigit()),
        "fingerprint: {fingerprint:?}"
    );
}

#[test]
fn precache_looks_commands_up_itself_and_writes_the_statement_in_the_shells_syntax() {
    let config = write_config(TWO_CONDITIONS);
    let installed = fake_bin_dir(&["runex-test-tool"]);
    let found = serde_json::json!(true);

    let pwsh = run(&["precache", "--shell", "pwsh"], config.path(), Some(installed.path()));
    assert_eq!(pwsh.code, Some(0), "stderr: {}", pwsh.stderr);
    assert_eq!(cache_json(&pwsh.stdout, "$env:RUNEX_CMD_CACHE_V1='", "'")["commands"]["runex-test-tool"], found);

    let nu = run(&["precache", "--shell", "nu"], config.path(), Some(installed.path()));
    assert_eq!(nu.code, Some(0), "stderr: {}", nu.stderr);
    assert_eq!(cache_json(&nu.stdout, "$env.RUNEX_CMD_CACHE_V1 = '", "'")["commands"]["runex-test-tool"], found);

    let zsh = run(&["precache", "--shell", "zsh"], config.path(), Some(installed.path()));
    assert_eq!(zsh.code, Some(0), "stderr: {}", zsh.stderr);
    assert_eq!(cache_json(&zsh.stdout, "export RUNEX_CMD_CACHE_V1='", "'")["commands"]["runex-test-tool"], found);
}

#[test]
fn precache_rejects_a_shell_it_does_not_know() {
    let config = write_config(TWO_CONDITIONS);
    let out = run(&["precache", "--shell", "fish"], config.path(), None);
    assert_ne!(out.code, Some(0));
    assert_eq!(out.stdout, "");
    assert!(out.stderr.contains("fish"), "stderr: {}", out.stderr);
}

// ─── timings ─────────────────────────────────────────────────────────────────

#[test]
fn timings_prints_a_table_with_the_load_and_resolve_phases_and_a_total() {
    let config = write_config(TWO_CONDITIONS);
    let out = run(&["timings", "gcm", "--shell", "bash"], config.path(), None);
    assert_eq!(out.code, Some(0), "stderr: {}", out.stderr);
    for needle in ["Phase", "Duration", "config_load", "shell_resolve", "Total"] {
        assert!(out.stdout.contains(needle), "no {needle:?} in:\n{}", out.stdout);
    }
}

#[test]
fn timings_json_reports_each_command_lookup_of_the_timed_key() {
    let config = write_config(TWO_CONDITIONS);
    let installed = fake_bin_dir(&["runex-test-tool"]);
    let out = run(&["--json", "timings", "ls", "--shell", "bash"], config.path(), Some(installed.path()));
    assert_eq!(out.code, Some(0), "stderr: {}", out.stderr);
    let v: serde_json::Value = serde_json::from_str(&out.stdout).expect("timings --json prints JSON");
    let phases: Vec<&str> = v["phases"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect();
    assert!(phases.starts_with(&["config_load", "shell_resolve"]), "phases: {phases:?}");
    assert!(v["total_us"].is_number());
    let calls = v["command_exists_calls"].as_array().unwrap();
    assert_eq!(calls.len(), 1, "calls: {calls:?}");
    assert_eq!(calls[0]["command"], "runex-test-tool");
    assert_eq!(calls[0]["found"], true);
}

#[test]
fn timings_without_a_key_times_every_key_in_the_config() {
    let config = write_config(TWO_CONDITIONS);
    let out = run(&["--json", "timings", "--shell", "bash"], config.path(), None);
    assert_eq!(out.code, Some(0), "stderr: {}", out.stderr);
    let v: serde_json::Value = serde_json::from_str(&out.stdout).expect("timings --json prints JSON");
    let mut looked_up: Vec<&str> = v["command_exists_calls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["command"].as_str().unwrap())
        .collect();
    looked_up.sort_unstable();
    looked_up.dedup();
    assert_eq!(looked_up, ["7z", "runex-test-tool"], "the conditions of `ls` and `zip` are both evaluated");
}

#[test]
fn timings_refuses_a_key_longer_than_a_token_may_be() {
    let config = write_config(TWO_CONDITIONS);
    let key = "k".repeat(1025);
    let out = run(&["timings", &key, "--shell", "bash"], config.path(), None);
    assert_eq!(out.code, Some(1));
    assert_eq!(out.stdout, "");
    assert!(
        out.stderr.contains("key is too long (1025 bytes); maximum is 1024"),
        "stderr: {}",
        out.stderr
    );
}

// ─── hook: the paths that skip expansion ─────────────────────────────────────

const MARKED: &str = "version = 1\n\n[[abbr]]\nkey = \"gcm\"\nexpand = \"EXPANSION_MARK\"\n";

#[test]
fn hook_expands_the_token_this_file_uses_as_its_control() {
    let config = write_config(MARKED);
    let out = run(&["hook", "--shell", "bash", "--line", "gcm", "--cursor", "3"], config.path(), None);
    assert_eq!(out.code, Some(0), "stderr: {}", out.stderr);
    assert!(out.stdout.contains("EXPANSION_MARK"), "stdout: {}", out.stdout);
}

#[test]
fn hook_inserts_a_plain_space_while_a_paste_is_pending() {
    let config = write_config(MARKED);
    let out = run(
        &["hook", "--shell", "pwsh", "--line", "gcm", "--cursor", "3", "--paste-pending"],
        config.path(),
        None,
    );
    assert_eq!(out.code, Some(0), "stderr: {}", out.stderr);
    assert!(!out.stdout.contains("EXPANSION_MARK"), "stdout: {}", out.stdout);
    assert!(out.stdout.contains("gcm "), "the buffer comes back with the space in it: {}", out.stdout);
}

#[test]
fn hook_inserts_a_plain_space_into_a_line_over_sixteen_kibibytes() {
    let config = write_config(MARKED);
    // 16 KiB of other words, then the token at a command position.
    let mut line = "x ".repeat(8 * 1024);
    line.push_str("; gcm");
    assert!(line.len() > 16 * 1024);
    let cursor = line.chars().count().to_string();
    let out = run(&["hook", "--shell", "bash", "--line", &line, "--cursor", &cursor], config.path(), None);
    assert_eq!(out.code, Some(0), "stderr: {}", out.stderr);
    assert!(!out.stdout.contains("EXPANSION_MARK"), "an oversize line is not expanded");
    assert!(out.stdout.contains("; gcm "), "the buffer comes back with the space in it");
}

// ─── paste-clipboard ─────────────────────────────────────────────────────────
//
// Unix only: there the clipboard is read through a program found on
// PATH, which a test can stand in for. On Windows the command reads
// the real clipboard, which a test must not depend on.

#[cfg(unix)]
mod paste_clipboard {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// The first provider runex tries on this platform.
    const PROVIDER: &str = if cfg!(target_os = "macos") { "pbpaste" } else { "wl-paste" };

    /// A directory whose only program is a `PROVIDER` that runs `script`.
    fn provider_dir(script: &str) -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(PROVIDER);
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        dir
    }

    /// A directory whose programs are the given Linux providers.
    #[cfg(not(target_os = "macos"))]
    fn providers_dir(scripts: &[(&str, &str)]) -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (name, script) in scripts {
            let path = dir.path().join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        dir
    }

    fn paste(path: &Path) -> std::process::Output {
        Command::new(bin()).arg("paste-clipboard").env("PATH", path).output().unwrap()
    }

    #[test]
    fn prints_the_clipboard_text_byte_for_byte() {
        let dir = provider_dir(r"printf 'one\ntwo  '");
        let out = paste(dir.path());
        assert_eq!(out.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(out.stdout, b"one\ntwo  ", "no newline added, no trailing space dropped");
    }

    #[test]
    fn drops_a_leading_byte_order_mark() {
        let dir = provider_dir(r"printf '\357\273\277text'");
        let out = paste(dir.path());
        assert_eq!(out.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(out.stdout, b"text");
    }

    #[test]
    fn says_what_to_install_when_no_provider_is_on_path() {
        let empty = tempfile::tempdir().unwrap();
        let out = paste(empty.path());
        assert_eq!(out.status.code(), Some(1));
        assert_eq!(out.stdout, b"");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("no clipboard provider found"), "stderr: {stderr}");
    }

    /// `wl-paste` exits non-zero when the Wayland clipboard holds
    /// nothing, so its failure reads as an empty clipboard when no later
    /// provider succeeds. Without a failed `wl-paste`, another provider's
    /// failure is an error.
    #[test]
    fn a_failing_provider_is_an_empty_clipboard_for_wl_paste_and_an_error_otherwise() {
        let dir = provider_dir("exit 3");
        let out = paste(dir.path());
        assert_eq!(out.stdout, b"");
        let stderr = String::from_utf8_lossy(&out.stderr);
        if PROVIDER == "wl-paste" {
            assert_eq!(out.status.code(), Some(0), "stderr: {stderr}");
            assert_eq!(stderr, "");
        } else {
            assert_eq!(out.status.code(), Some(1));
            assert!(stderr.starts_with("runex paste-clipboard: "), "stderr: {stderr}");
        }
    }

    /// On an X11 session with wl-clipboard installed, `wl-paste` cannot
    /// reach a Wayland server and the text is where `xclip` reads it.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_failing_wl_paste_hands_over_to_the_next_provider() {
        for (next, others) in [("xclip", vec![]), ("xsel", vec![("xclip", "exit 1")])] {
            let mut scripts = vec![("wl-paste", "exit 1"), (next, "printf 'from the next one'")];
            scripts.extend(others);
            let out = paste(providers_dir(&scripts).path());
            assert_eq!(out.status.code(), Some(0), "{next}, stderr: {}", String::from_utf8_lossy(&out.stderr));
            assert_eq!(String::from_utf8_lossy(&out.stdout), "from the next one", "{next}");
        }
    }

    /// `xclip` fails on an empty clipboard too, and `xsel` fails without
    /// an X server, so failures after `wl-paste`'s still count as an
    /// empty clipboard.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_clipboard_is_empty_when_every_provider_after_a_failing_wl_paste_fails() {
        let dir = providers_dir(&[("wl-paste", "exit 1"), ("xclip", "exit 1"), ("xsel", "exit 1")]);
        let out = paste(dir.path());
        assert_eq!(out.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(out.stdout, b"");
        assert_eq!(out.stderr, b"");
    }

    /// A `wl-paste` that hangs says nothing about the clipboard: the next
    /// provider is tried, and its failure is an error.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_wl_paste_that_times_out_is_followed_by_the_next_provider_and_never_reads_as_empty() {
        let hangs = ("wl-paste", "exec /bin/sleep 30");
        let found = paste(providers_dir(&[hangs, ("xclip", "printf x11")]).path());
        assert_eq!(found.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&found.stderr));
        assert_eq!(found.stdout, b"x11");

        let failed = paste(providers_dir(&[hangs, ("xclip", "exit 1")]).path());
        assert_eq!(failed.status.code(), Some(1));
        assert_eq!(failed.stdout, b"");
        let stderr = String::from_utf8_lossy(&failed.stderr);
        assert!(stderr.starts_with("runex paste-clipboard: "), "stderr: {stderr}");
    }

    /// A `wl-paste` that succeeds is the answer, whatever `xclip` holds.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_wl_paste_that_succeeds_is_not_followed_by_another_provider() {
        let dir = providers_dir(&[("wl-paste", "printf wayland"), ("xclip", "printf x11")]);
        assert_eq!(paste(dir.path()).stdout, b"wayland");
    }

    /// The real programs on an X11 display with no Wayland server. Runs
    /// in the CI job `clipboard-x11`; by hand, under `xvfb-run -a` with
    /// `-- --ignored`.
    #[cfg(not(target_os = "macos"))]
    #[test]
    #[ignore = "needs an X11 display without Wayland, wl-paste, xclip and xsel"]
    fn text_copied_on_x11_is_pasted_though_the_real_wl_paste_fails() {
        let copied = "git status  # from X11";
        let mut xclip = Command::new("xclip")
            .args(["-selection", "clipboard", "-in"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("xclip starts");
        xclip.stdin.take().unwrap().write_all(copied.as_bytes()).unwrap();
        assert!(xclip.wait().unwrap().success(), "xclip puts the text on the clipboard");

        let wl_paste = Command::new("wl-paste").env("WAYLAND_DISPLAY", "runex-no-such-display").output().expect("wl-paste starts");
        assert_eq!(wl_paste.status.code(), Some(1), "wl-paste cannot reach a Wayland server");

        for next in ["xclip", "xsel"] {
            let dir = tempfile::tempdir().unwrap();
            for program in ["wl-paste", next] {
                let real = which::which(program).unwrap();
                std::os::unix::fs::symlink(real, dir.path().join(program)).unwrap();
            }
            let out = Command::new(bin())
                .arg("paste-clipboard")
                .env("PATH", dir.path())
                .env("WAYLAND_DISPLAY", "runex-no-such-display")
                .output()
                .unwrap();
            assert_eq!(out.status.code(), Some(0), "{next}, stderr: {}", String::from_utf8_lossy(&out.stderr));
            assert_eq!(String::from_utf8_lossy(&out.stdout), copied, "{next}");
        }
    }
}
