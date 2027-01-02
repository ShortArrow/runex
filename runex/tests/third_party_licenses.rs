//! `THIRD_PARTY_LICENSES.md` restates three things that live elsewhere:
//! the license of runex itself (`Cargo.toml`), the crates a dependency is
//! reached through (`Cargo.lock`), and the license texts of the crates a
//! released executable contains (their own packages).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

const NOTICES_HEADING: &str = "## License texts";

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

fn release_targets() -> Vec<String> {
    let targets: Vec<String> = read(".github/workflows/release.yml")
        .lines()
        .filter_map(|l| l.trim().trim_start_matches("- ").strip_prefix("target: ").map(str::to_string))
        .collect();
    assert!(!targets.is_empty(), "release.yml names no target");
    targets
}

fn metadata(target: &str) -> Value {
    let out = Command::new(env!("CARGO"))
        .args(["metadata", "--locked", "--format-version", "1", "--filter-platform", target])
        .current_dir(repo_root())
        .output()
        .expect("run cargo metadata");
    assert!(out.status.success(), "cargo metadata: {}", String::from_utf8_lossy(&out.stderr));
    serde_json::from_slice(&out.stdout).expect("cargo metadata prints JSON")
}

struct Krate {
    license: String,
    dir: PathBuf,
}

/// Every crate compiled into the executable of some release target.
/// Build scripts, macros and test dependencies run at build time only.
fn linked_crates() -> BTreeMap<(String, String), Krate> {
    let mut linked = BTreeMap::new();
    for target in release_targets() {
        let meta = metadata(&target);
        let by_id = |list: &Value| -> BTreeMap<String, Value> {
            list.as_array().unwrap().iter().map(|v| (v["id"].as_str().unwrap().to_string(), v.clone())).collect()
        };
        let packages = by_id(&meta["packages"]);
        let nodes = by_id(&meta["resolve"]["nodes"]);
        let root = packages.iter().find(|(_, p)| p["name"] == "runex").expect("the workspace holds runex").0.clone();
        let mut seen = BTreeSet::new();
        let mut open = vec![root.clone()];
        while let Some(id) = open.pop() {
            let package = &packages[&id];
            let is_macro = package["targets"].as_array().unwrap().iter().any(|t| t["kind"][0] == "proc-macro");
            if is_macro || !seen.insert(id.clone()) {
                continue;
            }
            for dep in nodes[&id]["deps"].as_array().unwrap() {
                if dep["dep_kinds"].as_array().unwrap().iter().any(|k| k["kind"].is_null()) {
                    open.push(dep["pkg"].as_str().unwrap().to_string());
                }
            }
            if id != root {
                let text = |key: &str| package[key].as_str().unwrap_or_default().to_string();
                let dir = Path::new(&text("manifest_path")).parent().unwrap().to_path_buf();
                linked.insert((text("name"), text("version")), Krate { license: text("license"), dir });
            }
        }
    }
    linked
}

/// The files whose text goes with the executable: the MIT text where the
/// crate offers MIT as a choice, else every license file, and always a
/// copyright or notice file.
fn chosen_files(license: &str, names: &[String]) -> Vec<String> {
    let named = |stems: &[&str]| -> Vec<String> {
        names.iter().filter(|n| stems.iter().any(|s| n.to_lowercase().starts_with(s))).cloned().collect()
    };
    let mit = named(&["license-mit"]);
    let mut chosen = if license.contains("MIT") && !license.contains(" AND ") && !mit.is_empty() { mit } else { named(&["license"]) };
    chosen.extend(named(&["copyright", "notice"]));
    chosen
}

#[test]
fn a_license_that_must_be_met_beside_mit_keeps_its_text() {
    let names: Vec<String> = ["LICENSE-APACHE", "LICENSE-MIT", "LICENSE-UNICODE"].map(String::from).to_vec();
    assert_eq!(chosen_files("MIT OR Apache-2.0", &names), ["LICENSE-MIT"]);
    assert_eq!(chosen_files("(MIT OR Apache-2.0) AND Unicode-3.0", &names), names);
}

fn notice_files(krate: &Krate) -> Vec<PathBuf> {
    let mut names: Vec<String> = std::fs::read_dir(&krate.dir)
        .unwrap_or_else(|e| panic!("read {}: {e}", krate.dir.display()))
        .map(|entry| entry.unwrap())
        .filter(|entry| entry.path().is_file())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let chosen = chosen_files(&krate.license, &names);
    assert!(!chosen.is_empty(), "{} holds no license file", krate.dir.display());
    chosen.iter().map(|name| krate.dir.join(name)).collect()
}

fn license_texts() -> String {
    let mut crates_by_text: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for ((name, version), krate) in linked_crates() {
        for file in notice_files(&krate) {
            let raw = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("read {}: {e}", file.display()));
            let text = raw.lines().map(str::trim_end).collect::<Vec<_>>().join("\n");
            crates_by_text
                .entry(text.trim_matches('\n').to_string())
                .or_default()
                .push(format!("- {name} {version} ({})", krate.license));
        }
    }
    let mut groups: Vec<(Vec<String>, String)> = crates_by_text.into_iter().map(|(t, c)| (c, t)).collect();
    groups.sort();
    groups.iter().map(|(crates, text)| format!("\n{}\n\n````text\n{text}\n````\n", crates.join("\n"))).collect()
}

fn split_at_texts(notice: &str) -> (String, String) {
    let notice = notice.replace("\r\n", "\n");
    let start = notice.find(&format!("\n{NOTICES_HEADING}\n")).expect("the notice has a heading for the license texts");
    let first_item = start + notice[start..].find("\n\n- ").expect("the license texts start with a list of crates") + 1;
    (notice[..first_item].to_string(), notice[first_item..].to_string())
}

/// MIT asks for the copyright and permission notice in every copy, and the
/// other licenses ask for the like, so an executable travels with the text
/// of each crate inside it.
#[test]
fn holds_the_license_text_of_every_crate_in_a_released_executable() {
    let (_, held) = split_at_texts(&read("THIRD_PARTY_LICENSES.md"));
    let wanted = license_texts();
    if held != wanted {
        let line = held.lines().zip(wanted.lines()).position(|(h, w)| h != w);
        let at = line.unwrap_or_else(|| held.lines().count().min(wanted.lines().count()));
        panic!(
            "the license texts are out of date, first at {:?}, which should be {:?}; \
             run `cargo test -p runex --test third_party_licenses -- --ignored`",
            held.lines().nth(at),
            wanted.lines().nth(at)
        );
    }
}

/// The crate published on crates.io holds only what is under `runex/`, and
/// `runex licenses` prints these files.
#[test]
fn the_crate_holds_the_same_license_files_as_the_repository() {
    for file in ["LICENSE", "THIRD_PARTY_LICENSES.md"] {
        assert!(read(file) == read(&format!("runex/{file}")), "runex/{file} differs from {file}");
    }
}

#[test]
#[ignore = "rewrites THIRD_PARTY_LICENSES.md; run it after a dependency changes"]
fn rewrite_the_license_texts() {
    let (before, _) = split_at_texts(&read("THIRD_PARTY_LICENSES.md"));
    let notice = before + &license_texts();
    for file in ["THIRD_PARTY_LICENSES.md", "runex/THIRD_PARTY_LICENSES.md"] {
        std::fs::write(repo_root().join(file), &notice).unwrap();
    }
}
