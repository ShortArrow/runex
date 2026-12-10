//! `THIRD_PARTY_LICENSES.md` restates two things that live elsewhere:
//! the license of runex itself (`Cargo.toml`) and the crates a
//! dependency is reached through (`Cargo.lock`).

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

#[test]
fn states_every_license_runex_is_offered_under() {
    let manifest = read("runex/Cargo.toml");
    let expression = manifest
        .lines()
        .find_map(|l| l.strip_prefix("license = "))
        .expect("Cargo.toml has a license field")
        .trim_matches('"');
    let notice = read("THIRD_PARTY_LICENSES.md");
    let about_runex = notice
        .lines()
        .find(|l| l.starts_with("`runex` itself"))
        .expect("the notice opens with the license of runex itself");
    for license in expression.split(" OR ") {
        assert!(about_runex.contains(license), "{about_runex:?} leaves out {license}");
    }
}

#[test]
fn usage_paths_name_crates_in_the_lockfile() {
    let lock = read("Cargo.lock");
    let notice = read("THIRD_PARTY_LICENSES.md");
    let paths: Vec<&str> = notice.lines().filter(|l| l.starts_with("- Usage path:")).collect();
    assert!(!paths.is_empty(), "the notice lists no usage path");
    for line in paths {
        let path = line.split('`').nth(1).expect("the path is in backticks");
        for krate in path.split(" -> ") {
            assert!(
                lock.contains(&format!("name = \"{krate}\"")),
                "{line:?} names {krate}, which Cargo.lock does not hold"
            );
        }
    }
}
