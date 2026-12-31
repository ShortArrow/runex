//! Every TOML example in the user documentation, run through the real
//! binary.
//!
//! Each ```` ```toml ```` block is written to a config file (with
//! `version = 1` prepended when the block has no `version` line, since
//! most examples show one table), then:
//!
//! - `runex doctor --strict --json` must report exactly the WARN and
//!   ERROR rows the document says it should, among the rows the config
//!   alone decides. Rows that depend on the machine (installed
//!   commands, rc files, shell aliases, the OS) are not compared.
//! - `runex export <shell>` must not panic for any shell, and must
//!   succeed when the config loads.
//!
//! A block that is meant to warn or fail says so in an HTML comment on
//! the line just above its fence, which GitHub does not render:
//!
//! ```text
//! <!-- example: expect keybind.self_insert -->
//! <!-- example: expect config_parse config_rejected_rules -->
//! ```
//!
//! Each name is the whole name of a check. An example that expects
//! `config_parse` does not load, so its exports may fail.

use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

/// The documents for users: the README and every Markdown file directly
/// in `docs/`, relative to the root.
fn docs() -> Vec<PathBuf> {
    let mut out = vec![PathBuf::from("README.md")];
    for entry in std::fs::read_dir(repo_root().join("docs")).expect("docs/ is readable") {
        let path = entry.expect("directory entry").path();
        if path.extension().is_some_and(|x| x == "md") {
            out.push(Path::new("docs").join(path.file_name().expect("a file name")));
        }
    }
    out.sort();
    out
}

const SHELLS: &[&str] = &["bash", "zsh", "pwsh", "clink", "nu"];

struct Example {
    doc: PathBuf,
    line: usize,
    toml: String,
    expected: Vec<String>,
}

fn examples() -> Vec<Example> {
    let mut out = Vec::new();
    for doc in docs() {
        let src = std::fs::read_to_string(repo_root().join(&doc)).unwrap();
        let lines: Vec<&str> = src.lines().collect();
        let mut i = 0;
        while i < lines.len() {
            if lines[i].trim().eq_ignore_ascii_case("```toml") {
                let start = i + 1;
                let mut end = start;
                while end < lines.len() && lines[end].trim() != "```" {
                    end += 1;
                }
                let expected = i
                    .checked_sub(1)
                    .and_then(|p| lines[p].trim().strip_prefix("<!-- example: expect "))
                    .and_then(|r| r.strip_suffix("-->"))
                    .map(|r| r.split_whitespace().map(str::to_string).collect())
                    .unwrap_or_default();
                let body = lines[start..end].join("\n");
                let has_version = body.lines().any(|l| l.trim_start().starts_with("version"));
                let toml = if has_version { body } else { format!("version = 1\n{body}") };
                out.push(Example { doc: doc.clone(), line: start, toml, expected });
                i = end;
            }
            i += 1;
        }
    }
    out
}

/// A check whose result depends on the machine rather than the config.
fn machine_dependent(name: &str) -> bool {
    ["integration:", "command:", "shell:"].iter().any(|p| name.starts_with(p))
        || ["effective_search_path", "config_file", "abbr.regex_git_bash"].contains(&name)
}

fn runex(dir: &Path, config: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_runex"))
        .arg("--config")
        .arg(config)
        .args(args)
        .env("HOME", dir)
        .env("USERPROFILE", dir)
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .env("LOCALAPPDATA", dir.join("local"))
        .env("APPDATA", dir.join("roaming"))
        .env_remove("RUNEX_CONFIG")
        .output()
        .expect("run runex")
}

/// What is wrong with one example, one entry per problem; empty when
/// it behaves as its document says.
fn check(example: &Example) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    std::fs::write(&config, &example.toml).unwrap();
    let mut problems = Vec::new();

    let out = runex(dir.path(), &config, &["doctor", "--strict", "--no-shell-aliases", "--json"]);
    if out.status.code() == Some(101) {
        problems.push(format!("doctor panicked: {}", String::from_utf8_lossy(&out.stderr).trim()));
    } else {
        let rows: Vec<serde_json::Value> = serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|e| panic!("doctor --json output: {e}"));
        let flagged: Vec<String> = rows
            .iter()
            .filter(|r| r["status"] != "ok")
            .map(|r| r["name"].as_str().unwrap().to_string())
            .filter(|n| !machine_dependent(n))
            .collect();
        for name in &flagged {
            if !example.expected.contains(name) {
                let row = rows.iter().find(|r| r["name"] == name.as_str()).unwrap();
                problems.push(format!("unexpected {} {name}: {}", row["status"], row["detail"]));
            }
        }
        for e in &example.expected {
            if !flagged.contains(e) {
                problems.push(format!("expected a WARN or ERROR for {e}, got none"));
            }
        }
    }

    let loads = !example.expected.iter().any(|e| e == "config_parse");
    for shell in SHELLS {
        let out = runex(dir.path(), &config, &["export", shell]);
        match out.status.code() {
            Some(101) => problems.push(format!(
                "export {shell} panicked: {}",
                // The location line, then the message line.
                String::from_utf8_lossy(&out.stderr)
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .take(2)
                    .collect::<Vec<_>>()
                    .join(" ")
            )),
            Some(0) => {}
            code if loads => problems.push(format!("export {shell} exited {code:?}")),
            _ => {}
        }
    }

    problems
}

#[test]
fn every_toml_example_behaves_as_its_document_says() {
    let examples = examples();
    assert!(!examples.is_empty(), "no ```toml block found");
    let report: Vec<String> = examples
        .iter()
        .flat_map(|e| check(e).into_iter().map(move |p| format!("{}:{}: {p}", e.doc.display(), e.line)))
        .collect();
    assert!(report.is_empty(), "{}", report.join("\n"));
}
