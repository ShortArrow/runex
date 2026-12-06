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
//! Each name is a check name or a prefix of one.

use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

const DOCS: &[&str] = &[
    "README.md",
    "docs/README.ja.md",
    "docs/recipes.md",
    "docs/recipes.ja.md",
    "docs/config-reference.md",
];

const SHELLS: &[&str] = &["bash", "zsh", "pwsh", "clink", "nu"];

/// Examples that are wrong today, each with the defect it shows. The
/// test fails if one of them starts passing, so the entry goes with
/// the fix.
const KNOWN_BROKEN: &[(&str, usize, &str)] = &[
    ("README.md", 138, "self_insert default = shift-space warns for bash and zsh"),
    ("docs/README.ja.md", 138, "self_insert default = shift-space warns for bash and zsh"),
    ("docs/config-reference.md", 71, "self_insert default = shift-space warns for bash and zsh"),
    ("docs/config-reference.md", 95, "doctor --strict calls paste_intercept unknown"),
    ("docs/recipes.md", 183, "doctor --strict calls paste_intercept unknown"),
    ("docs/recipes.ja.md", 145, "doctor --strict calls paste_intercept unknown"),
    ("docs/recipes.md", 218, "a shift-space trigger panics export"),
    ("docs/recipes.ja.md", 163, "a shift-space trigger panics export"),
];

struct Example {
    doc: &'static str,
    line: usize,
    toml: String,
    expected: Vec<String>,
}

fn examples() -> Vec<Example> {
    let mut out = Vec::new();
    for doc in DOCS {
        let src = std::fs::read_to_string(repo_root().join(doc)).unwrap();
        let lines: Vec<&str> = src.lines().collect();
        let mut i = 0;
        while i < lines.len() {
            if lines[i].trim() == "```toml" {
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
                out.push(Example { doc, line: start, toml, expected });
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

/// What is wrong with one example, or `None` when it behaves as its
/// document says.
fn check(example: &Example) -> Option<String> {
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
            if !example.expected.iter().any(|e| name.starts_with(e.as_str())) {
                let row = rows.iter().find(|r| r["name"] == name.as_str()).unwrap();
                problems.push(format!("unexpected {} {name}: {}", row["status"], row["detail"]));
            }
        }
        for e in &example.expected {
            if !flagged.iter().any(|n| n.starts_with(e.as_str())) {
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
                String::from_utf8_lossy(&out.stderr).lines().find(|l| !l.trim().is_empty()).unwrap_or("")
            )),
            Some(0) => {}
            code if loads => problems.push(format!("export {shell} exited {code:?}")),
            _ => {}
        }
    }

    (!problems.is_empty()).then(|| problems.join("\n    "))
}

#[test]
fn every_toml_example_behaves_as_its_document_says() {
    let mut unexpected = Vec::new();
    let mut fixed = Vec::new();
    for example in examples() {
        let known = KNOWN_BROKEN.iter().find(|(d, l, _)| *d == example.doc && *l == example.line);
        match (check(&example), known) {
            (Some(p), None) => unexpected.push(format!("{}:{}:\n    {p}", example.doc, example.line)),
            (None, Some((d, l, why))) => fixed.push(format!("{d}:{l} ({why}) now passes; drop it from KNOWN_BROKEN")),
            _ => {}
        }
    }
    let mut report = unexpected;
    report.extend(fixed);
    assert!(report.is_empty(), "{}", report.join("\n"));
}

#[test]
fn the_examples_are_found() {
    let found = examples();
    for doc in DOCS {
        assert!(found.iter().any(|e| e.doc == *doc), "no ```toml block found in {doc}");
    }
}
