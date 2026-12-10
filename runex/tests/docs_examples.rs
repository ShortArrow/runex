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

/// Defects the examples show today. Each is named by a piece of the
/// problem text it produces, so an entry excuses that problem and no
/// other in the same example, and survives the example moving. The
/// test fails once no example shows an entry, so the entry goes with
/// the fix.
const KNOWN_DEFECTS: &[(&str, &str)] = &[
    ("unexpected \"warn\" keybind.self_insert", "self_insert default = shift-space warns for bash and zsh"),
    ("strict.unknown_field.keybind.paste_intercept", "doctor --strict calls paste_intercept unknown"),
    ("ShiftSpace cannot be used as a trigger", "a shift-space trigger panics export"),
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
    let mut report = Vec::new();
    let mut shown = vec![false; KNOWN_DEFECTS.len()];
    for example in examples() {
        for problem in check(&example) {
            match KNOWN_DEFECTS.iter().position(|(needle, _)| problem.contains(needle)) {
                Some(i) => shown[i] = true,
                None => report.push(format!("{}:{}: {problem}", example.doc, example.line)),
            }
        }
    }
    for ((needle, why), shown) in KNOWN_DEFECTS.iter().zip(shown) {
        if !shown {
            report.push(format!("no example shows {needle:?} ({why}) any more; drop it from KNOWN_DEFECTS"));
        }
    }
    assert!(report.is_empty(), "{}", report.join("\n"));
}

#[test]
fn the_examples_are_found() {
    let found = examples();
    for doc in DOCS {
        assert!(found.iter().any(|e| e.doc == *doc), "no ```toml block found in {doc}");
    }
}
