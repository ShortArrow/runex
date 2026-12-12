//! The release workflow is where the build targets are decided.
//! CONTRIBUTING lists them in a table and the PRD counts them.

use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the crate sits one level under the repository root")
        .to_path_buf()
}

fn read(relative: &str) -> String {
    let path = repo_root().join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

fn release_targets() -> Vec<String> {
    let workflow = read(".github/workflows/release.yml");
    let targets: Vec<String> = workflow
        .lines()
        .filter_map(|l| l.trim_start().strip_prefix("- target: "))
        .map(|t| t.trim().to_string())
        .collect();
    assert!(targets.len() >= 6, "release.yml matrix not found: {targets:?}");
    targets
}

#[test]
fn contributing_lists_every_release_target() {
    let contributing = read("CONTRIBUTING.md");
    for target in release_targets() {
        assert!(
            contributing.lines().any(|l| l.starts_with(&format!("| {target} "))),
            "CONTRIBUTING.md has no table row for {target}"
        );
    }
}

#[test]
fn the_prd_counts_the_release_targets() {
    const WORDS: [&str; 10] =
        ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"];
    let count = release_targets().len();
    let english = format!("GitHub Releases for {} targets", WORDS[count]);
    assert!(read("docs/PRD.md").contains(&english), "docs/PRD.md lacks {english:?}");
    let japanese = format!("{count} ターゲットの GitHub Releases");
    assert!(read("docs/PRD.ja.md").contains(&japanese), "docs/PRD.ja.md lacks {japanese:?}");
}
