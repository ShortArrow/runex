//! `when_command_exists` looks a name up on PATH and nowhere else, so
//! a PowerShell cmdlet named there is never found and the rule never
//! fires. The examples in the docs must not teach that.

use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the crate sits one level under the repository root")
        .to_path_buf()
}

fn doc_files() -> Vec<PathBuf> {
    let root = repo_root();
    let mut files = vec![root.join("README.md")];
    let docs = std::fs::read_dir(root.join("docs")).expect("docs/ exists");
    for entry in docs {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "md") {
            files.push(path);
        }
    }
    files
}

/// `Verb-Noun`, the shape every cmdlet has and no PATH command in the
/// examples does.
fn looks_like_a_cmdlet(name: &str) -> bool {
    let Some((verb, noun)) = name.split_once('-') else {
        return false;
    };
    let capitalized = |s: &str| s.chars().next().is_some_and(|c| c.is_ascii_uppercase());
    capitalized(verb) && capitalized(noun)
}

fn quoted_names(line: &str) -> Vec<&str> {
    line.split('"').skip(1).step_by(2).collect()
}

#[test]
fn cmdlet_shape_is_told_apart_from_path_commands() {
    assert!(looks_like_a_cmdlet("Remove-Item"));
    assert!(looks_like_a_cmdlet("Get-ChildItem"));
    assert!(!looks_like_a_cmdlet("rm"));
    assert!(!looks_like_a_cmdlet("docker-compose"));
    assert!(!looks_like_a_cmdlet("x86_64-w64-mingw32-gcc"));
}

#[test]
fn no_example_asks_when_command_exists_for_a_cmdlet() {
    let mut examples = 0;
    let mut offenders = Vec::new();
    for file in doc_files() {
        let text = std::fs::read_to_string(&file)
            .unwrap_or_else(|e| panic!("read {}: {e}", file.display()));
        for (index, line) in text.lines().enumerate() {
            if !line.trim_start().starts_with("when_command_exists") {
                continue;
            }
            examples += 1;
            for name in quoted_names(line) {
                if looks_like_a_cmdlet(name) {
                    offenders.push(format!("{}:{}: {name}", file.display(), index + 1));
                }
            }
        }
    }
    assert!(examples >= 10, "the scan found only {examples} example lines; it is reading the wrong files");
    assert!(
        offenders.is_empty(),
        "a cmdlet is not on PATH, so these rules never fire:\n{}",
        offenders.join("\n")
    );
}
