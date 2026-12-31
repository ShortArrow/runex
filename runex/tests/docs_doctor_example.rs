//! The `runex doctor` sample in the setup guide, English and Japanese, is
//! rebuilt from the binary.
//!
//! The sample shows one particular home directory: bash set up by
//! `runex init bash`, a pwsh profile that exists without the runex lines,
//! zsh and nu absent, and one rule that needs `lsd`. The test builds that
//! home, runs `runex doctor`, and compares the rows with each guide.
//!
//! Linux only: the paths in the sample are the Linux ones.
#![cfg(target_os = "linux")]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

fn runex(home: &Path, args: &[&str]) -> String {
    let path = format!(
        "{}:{}",
        home.join("bin").display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let out = Command::new(env!("CARGO_BIN_EXE_runex"))
        .args(args)
        .env("HOME", home)
        .env("PATH", path)
        .env("SHELL", "/bin/bash")
        .env("NO_COLOR", "1")
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("XDG_CACHE_HOME")
        .env_remove("RUNEX_CONFIG")
        .env_remove("PSModulePath")
        .env_remove("RUNEX_CLINK_LUA_PATH")
        .env_remove("LOCALAPPDATA")
        .env_remove("BASH_ENV")
        .output()
        .expect("runex runs");
    assert!(
        out.status.success(),
        "runex {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn without_ansi(text: &str) -> String {
    let mut plain = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for d in chars.by_ref() {
                if d.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            plain.push(c);
        }
    }
    plain
}

/// The lines of the code block in `guide` that starts with `$ runex doctor`.
fn documented_rows(guide: &str) -> Vec<String> {
    let doc = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(guide);
    let text = fs::read_to_string(&doc).unwrap_or_else(|e| panic!("read {guide}: {e}"));
    let rows: Vec<String> = text
        .lines()
        .skip_while(|l| l.trim() != "$ runex doctor")
        .skip(1)
        .take_while(|l| l.trim() != "```")
        .map(|l| l.trim_end().to_string())
        .collect();
    assert!(!rows.is_empty(), "{guide} has no `$ runex doctor` sample");
    rows
}

#[test]
fn the_doctor_sample_in_the_setup_guide_is_what_doctor_prints() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();

    let config_dir = home.join(".config/runex");
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(
        config_dir.join("config.toml"),
        "version = 1\n\n[[abbr]]\nkey = \"ls\"\nexpand = \"lsd\"\nwhen_command_exists = [\"lsd\"]\n",
    )
    .unwrap();

    let bin = home.join("bin");
    fs::create_dir_all(&bin).unwrap();
    fs::write(bin.join("lsd"), "#!/bin/sh\n").unwrap();
    fs::set_permissions(bin.join("lsd"), fs::Permissions::from_mode(0o755)).unwrap();

    let profile_dir = home.join(".config/powershell");
    fs::create_dir_all(&profile_dir).unwrap();
    fs::write(profile_dir.join("Microsoft.PowerShell_profile.ps1"), "").unwrap();

    runex(home, &["init", "bash", "--yes"]);

    let printed = without_ansi(&runex(home, &["doctor"])).replace(&home.display().to_string(), "~");
    let printed: Vec<String> = printed.lines().map(|l| l.trim_end().to_string()).collect();

    for guide in ["docs/setup.md", "docs/setup.ja.md"] {
        let documented = documented_rows(guide);
        assert!(
            printed == documented,
            "{guide} shows another `runex doctor` output than the binary prints for the home it \
             describes.\n\nprinted:\n{}\n\ndocumented:\n{}",
            printed.join("\n"),
            documented.join("\n")
        );
    }
}
