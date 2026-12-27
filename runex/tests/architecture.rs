//! Compile-time-ish architecture rules for the `runex` crate.
//!
//! Walks `runex/src/` from inside the cargo test runner and checks
//! the `use` lines of `domain` and `cmd` and every production line of
//! `infra` and `util` against the layer dependencies listed at the top
//! of `runex/src/main.rs`, and the `std::fs` calls in `app`.
//!
//! ## Why a test instead of `cargo deny`
//!
//! The single-process test runs in <30 ms, has zero external
//! dependencies, and shows up in the same green-bar / red-bar gate
//! as the rest of the suite. `cargo deny` would need a separate
//! config file and a CI step.
//!
//! ## How rules are expressed
//!
//! Each rule is a triple of `(layer_we_check, forbidden_use_prefix,
//! human-readable rationale)`. The `domain` and `cmd` rules inspect
//! only `use` lines, so a fully-qualified path inside a function body
//! passes them; the `infra` and `util` rules inspect every production
//! line. Every rule reads one line at a time, so a grouped
//! `use crate::{…}` import is caught only on the line that names the
//! forbidden module after `crate::`.

use std::fs;
use std::path::{Path, PathBuf};

/// Return every non-comment, non-test-mod source line in `content`
/// (`use` lines included) together with its 1-indexed number.
/// Mirrors `use_lines`'s `#[cfg(test)] mod` skipping so layering
/// rules apply only to the production code that ships in the binary.
///
/// Comment-only lines and lines whose first non-whitespace token is
/// `//` are dropped. Trailing `// foo` comments stay in the line — the
/// substring rules below check for the *call site* (`std::fs::write(`)
/// which won't appear inside a comment by accident. A `#[cfg(test)]`
/// item that is not a `mod` (a test-only function) counts as
/// production code.
fn production_lines(content: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut depth: usize = 0;
    let mut test_mod_depths: Vec<usize> = Vec::new();
    let mut prev_line_marks_test_mod = false;
    for (i, raw_line) in content.lines().enumerate() {
        let line = raw_line;
        let trimmed = line.trim_start();
        let attr_marks_test = trimmed.starts_with("#[cfg(test)]")
            || trimmed.starts_with("#[cfg(any(test")
            || trimmed.starts_with("#[cfg(all(test");
        if test_mod_depths.is_empty() && !trimmed.starts_with("//") {
            out.push((i + 1, line.to_string()));
        }
        for (col, ch) in line.char_indices() {
            if ch == '/' && line.as_bytes().get(col + 1) == Some(&b'/') {
                break;
            }
            match ch {
                '{' => {
                    depth += 1;
                    if prev_line_marks_test_mod
                        && (trimmed.starts_with("mod ") || trimmed.contains(" mod "))
                    {
                        test_mod_depths.push(depth);
                        prev_line_marks_test_mod = false;
                    }
                }
                '}' => {
                    if let Some(&top) = test_mod_depths.last()
                        && depth == top {
                            test_mod_depths.pop();
                        }
                    depth = depth.saturating_sub(1);
                }
                _ => {}
            }
        }
        if attr_marks_test {
            if trimmed.contains("mod ") && trimmed.contains('{') {
                test_mod_depths.push(depth);
            } else {
                prev_line_marks_test_mod = true;
            }
        } else if !attr_marks_test
            && !trimmed.is_empty()
            && !trimmed.starts_with("//")
            && !trimmed.starts_with("#[")
        {
            prev_line_marks_test_mod = false;
        }
    }
    out
}

/// Recursively collect every `.rs` file under `dir`, returning
/// `(repo-relative path, contents)` pairs.
fn collect_rs_files(dir: &Path) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return out,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(collect_rs_files(&path));
        } else if path.extension().is_some_and(|e| e == "rs")
            && let Ok(content) = fs::read_to_string(&path) {
                out.push((path, content));
            }
    }
    out
}

/// Return every `use crate::…;` line in `content` outside any
/// `#[cfg(test)] mod …` block, together with its 1-indexed line
/// number.
///
/// Comments and string literals that happen to contain `use crate::`
/// are ignored — we only consider lines where the `use` is the first
/// non-whitespace token.
///
/// Test modules are skipped because layering rules apply to
/// production code; an inline `mod tests` may legitimately reach
/// across layers to wire up a fixture (e.g. `domain::hook` tests
/// importing `app::config::parse_config` to build a sample config).
/// The rule of thumb is "what gets compiled into the binary must
/// obey the layering"; test-only code is exempt.
fn use_lines(content: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut depth: usize = 0;            // depth of `{ }` we're nested in
    let mut test_mod_depths: Vec<usize> = Vec::new();
    let mut prev_line_marks_test_mod = false;
    for (i, raw_line) in content.lines().enumerate() {
        let line = raw_line;
        let trimmed = line.trim_start();

        // Detect `#[cfg(test)]` (possibly on its own line, possibly
        // followed by `pub` or attributes); we don't try to parse the
        // attribute fully — the `mod foo {` opener on the *next* line
        // is what we use to mark the depth.
        let attr_marks_test = trimmed.starts_with("#[cfg(test)]")
            || trimmed.starts_with("#[cfg(any(test")
            || trimmed.starts_with("#[cfg(all(test");

        // Walk braces *before* extracting the use line so the depth
        // accounting is correct for the current line.
        if !test_mod_depths.is_empty() {
            // Currently inside a test mod: track nested braces so we
            // exit at the right depth.
        }

        // Capture `use crate::…` lines that aren't inside a test mod.
        if (trimmed.starts_with("use crate::") || trimmed.starts_with("pub use crate::"))
            && test_mod_depths.is_empty() {
                out.push((i + 1, line.to_string()));
            }

        // Naive brace counter that ignores braces inside string /
        // char literals and `//` comments. Good enough for this
        // crate; if we hit a corner case the test failure will be
        // obvious.
        for (col, ch) in line.char_indices() {
            // Skip past `//` comment to end of line.
            if ch == '/' && line.as_bytes().get(col + 1) == Some(&b'/') {
                break;
            }
            match ch {
                '{' => {
                    depth += 1;
                    if prev_line_marks_test_mod
                        && (trimmed.starts_with("mod ") || trimmed.contains(" mod "))
                    {
                        test_mod_depths.push(depth);
                        prev_line_marks_test_mod = false;
                    }
                }
                '}' => {
                    if let Some(&top) = test_mod_depths.last()
                        && depth == top {
                            test_mod_depths.pop();
                        }
                    depth = depth.saturating_sub(1);
                }
                _ => {}
            }
        }

        // Mark "next opening `mod` belongs to a test mod" when this
        // line is `#[cfg(test)]`. The brace that follows might be on
        // the same line (`#[cfg(test)] mod tests { … }`) or the next.
        if attr_marks_test {
            if trimmed.contains("mod ") && trimmed.contains('{') {
                test_mod_depths.push(depth); // already opened in same line
            } else {
                prev_line_marks_test_mod = true;
            }
        } else if !attr_marks_test
            && !trimmed.is_empty()
            && !trimmed.starts_with("//")
            && !trimmed.starts_with("#[")
        {
            // Any non-attribute, non-comment line resets the
            // "next mod is test" flag.
            prev_line_marks_test_mod = false;
        }
    }
    out
}

/// Crate root for the runex package, derived from `CARGO_MANIFEST_DIR`.
/// `runex/tests/architecture.rs` runs with the cargo manifest pointed
/// at `runex/Cargo.toml`, so `src/` is right next to us.
fn src_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")
}

/// `infra` must not reach into `app`, not even for a type: a type
/// `infra` returns is defined in `infra` (or `domain`), and `app`
/// wraps it. `RUNEX_INIT_MARKER`, `rc_file_for*`, the config file I/O
/// and its `ConfigStoreError` live in `infra/` so this rule can hold.
///
/// Every production line is checked, not only `use` lines, so a
/// fully-qualified `crate::app::…` call in a function body is a
/// violation too.
#[test]
fn no_infra_to_app_imports() {
    let infra_dir = src_root().join("infra");
    let mut violations = Vec::new();
    for (path, content) in collect_rs_files(&infra_dir) {
        for (lineno, line) in production_lines(&content) {
            if !line.contains("crate::app") {
                continue;
            }
            violations.push(format!(
                "{}:{lineno}: {}",
                path.strip_prefix(src_root().parent().unwrap())
                    .unwrap_or(&path)
                    .display(),
                line.trim()
            ));
        }
    }
    assert!(
        violations.is_empty(),
        "infra/ must not import from app/. Found:\n  {}",
        violations.join("\n  ")
    );
}

/// `util` holds helpers shared by `cmd/*` and must not reach into
/// `app`: a helper that needs app behaviour takes its result as an
/// argument instead. Every production line is checked, so a
/// fully-qualified `crate::app::…` call is a violation as well as a
/// `use crate::app…` line.
#[test]
fn no_util_to_app_imports() {
    let util_dir = src_root().join("util");
    let mut violations = Vec::new();
    for (path, content) in collect_rs_files(&util_dir) {
        for (lineno, line) in production_lines(&content) {
            if line.contains("crate::app") {
                violations.push(format!(
                    "{}:{lineno}: {}",
                    path.strip_prefix(src_root().parent().unwrap())
                        .unwrap_or(&path)
                        .display(),
                    line.trim()
                ));
            }
        }
    }
    assert!(
        violations.is_empty(),
        "util/ must not depend on app/. Found:\n  {}",
        violations.join("\n  ")
    );
}

/// `domain` must not import from any sibling layer. Domain is the
/// bottom of the stack — any `use crate::{app,infra,cmd,util}` in
/// here is a hint that orchestration leaked into pure logic.
#[test]
fn no_domain_to_anyone_else_imports() {
    let domain_dir = src_root().join("domain");
    let forbidden = ["crate::app", "crate::infra", "crate::cmd", "crate::util"];
    let mut violations = Vec::new();
    for (path, content) in collect_rs_files(&domain_dir) {
        for (lineno, line) in use_lines(&content) {
            for needle in forbidden {
                if line.contains(needle) {
                    violations.push(format!(
                        "{}:{lineno}: {}",
                        path.strip_prefix(src_root().parent().unwrap())
                            .unwrap_or(&path)
                            .display(),
                        line.trim()
                    ));
                }
            }
        }
    }
    assert!(
        violations.is_empty(),
        "domain/ must not import from app/infra/cmd/util. Found:\n  {}",
        violations.join("\n  ")
    );
}

/// `cmd` must not import behavior modules of `domain` directly —
/// it should go through `app::*` use-cases instead. DTO imports
/// (`domain::model`, `domain::shell::Shell`, `domain::sanitize`)
/// stay legal because cmd needs the type names to pass values
/// around.
///
/// Forbidden: `crate::domain::expand`, `crate::domain::hook`, and
/// `crate::domain::shell::export_script`. `export_script` is an
/// orchestration symbol and lives in `app::shell_export`; the
/// needle keeps cmd from importing it from `domain::shell`.
#[test]
fn no_cmd_to_domain_behavior_imports() {
    let cmd_dir = src_root().join("cmd");
    // `crate::domain::shell::export_script` shows up in `use crate::
    // domain::shell::export_script` style or as
    // `use crate::domain::shell::{export_script, Shell}`. The
    // simple substring catches both.
    let forbidden = [
        "crate::domain::expand",
        "crate::domain::hook",
        // `export_script` lives in `app::shell_export`; cmd callers
        // go through `app`. The needle stays so a
        // `crate::domain::shell::export_script` import cannot come
        // back.
        "crate::domain::shell::export_script",
    ];
    let mut violations = Vec::new();
    for (path, content) in collect_rs_files(&cmd_dir) {
        for (lineno, line) in use_lines(&content) {
            for needle in forbidden {
                if line.contains(needle) {
                    violations.push(format!(
                        "{}:{lineno}: {}",
                        path.strip_prefix(src_root().parent().unwrap())
                            .unwrap_or(&path)
                            .display(),
                        line.trim()
                    ));
                }
            }
        }
    }
    assert!(
        violations.is_empty(),
        "cmd/ must not import domain behavior modules (expand/hook). \
         Use the app/* usecase wrappers instead. Found:\n  {}",
        violations.join("\n  ")
    );
}

/// `app/` must stay file-system-free in production code: every
/// destructive `std::fs::*` call (`write`, `rename`, `remove_file`,
/// `OpenOptions`, `File::open`, `create_dir_all`, …) belongs in
/// `infra/`. The config-file I/O lives in `infra/config_store.rs`,
/// not `app/config.rs`, so this rule can hold.
///
/// Only production lines are checked — `#[cfg(test)] mod` blocks are
/// allowed to touch the file system because the tests build their
/// own fixtures. The substring set is intentionally narrow to avoid
/// false positives on `std::fs::Metadata` (a type) or
/// `std::os::unix::fs::*` (a re-export trait).
#[test]
fn no_filesystem_calls_in_app_layer() {
    let app_dir = src_root().join("app");
    let needles = [
        "std::fs::write",
        "std::fs::read",
        "std::fs::rename",
        "std::fs::remove_file",
        "std::fs::create_dir",
        "std::fs::OpenOptions",
        "std::fs::File::open",
        "std::fs::File::create",
        "std::fs::canonicalize",
        "std::fs::symlink_metadata",
    ];
    let mut violations = Vec::new();
    for (path, content) in collect_rs_files(&app_dir) {
        for (lineno, line) in production_lines(&content) {
            for needle in needles {
                if line.contains(needle) {
                    violations.push(format!(
                        "{}:{lineno}: {}",
                        path.strip_prefix(src_root().parent().unwrap())
                            .unwrap_or(&path)
                            .display(),
                        line.trim()
                    ));
                }
            }
        }
    }
    assert!(
        violations.is_empty(),
        "app/ must not perform file-system calls in production code. \
         Move the I/O into infra/config_store.rs (or another infra/* \
         module). Found:\n  {}",
        violations.join("\n  ")
    );
}

/// Every production module lives in one of the layers, so the rule
/// for its layer applies to it. `main.rs` is the crate root and wires
/// the layers together; any other file or directory directly under
/// `src/` sits outside every rule.
#[test]
fn every_module_belongs_to_a_layer() {
    let layers = ["app", "cmd", "domain", "infra", "util"];
    let mut strays: Vec<String> = fs::read_dir(src_root())
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name != "main.rs" && !layers.contains(&name.as_str()))
        .collect();
    strays.sort();
    assert!(
        strays.is_empty(),
        "every module under src/ must live in one of {layers:?}. Found:\n  {}",
        strays.join("\n  ")
    );
}

/// Rows of `docs/behaviour-table.md` that no test pins yet. The list
/// only shrinks: a row that gains a test must leave it, and a row that
/// loses its test must be added here on purpose.
const BEHAVIOUR_TABLE_UNPINNED: &[&str] = &["E-07", "D-18", "M-42"];

/// The `ID` and `Pinned by` cells of every row of
/// `docs/behaviour-table.md`. A `\|` inside a cell is part of the cell.
fn behaviour_table_rows() -> Vec<(String, String)> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("docs")
        .join("behaviour-table.md");
    let content = fs::read_to_string(&path).unwrap();
    content
        .lines()
        .filter_map(|line| {
            let cells: Vec<String> = line
                .replace("\\|", "\u{0}")
                .split('|')
                .map(|cell| cell.trim().replace('\u{0}', "|"))
                .collect();
            // A row splits into "", ID, Given, When, Then, Source, Pinned by, Today, "".
            let id = cells.get(1)?;
            let is_row = id.len() > 2
                && matches!(&id[..2], "E-" | "M-" | "D-")
                && id[2..].chars().all(|c| c.is_ascii_digit());
            if !is_row {
                return None;
            }
            assert_eq!(cells.len(), 9, "row {id} must have 7 cells: {line}");
            Some((id.clone(), cells[6].clone()))
        })
        .collect()
}

/// The test names in a `Pinned by` cell: every identifier written
/// after `::`, so `tests/cli_integration.rs::a, ::b` names `a` and `b`.
fn pinned_test_names(cell: &str) -> Vec<String> {
    cell.split("::")
        .skip(1)
        .map(|rest| {
            rest.chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '*')
                .collect()
        })
        .collect()
}

/// Every `#[test]` function name declared under `runex/src` and
/// `runex/tests`; a helper `fn` does not count as a pin.
fn declared_fn_names() -> std::collections::HashSet<String> {
    let crate_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut names = std::collections::HashSet::new();
    for dir in ["src", "tests"] {
        for (_, content) in collect_rs_files(&crate_root.join(dir)) {
            let mut after_test_attr = false;
            for line in content.lines().map(str::trim_start) {
                if line.starts_with("#[test]") {
                    after_test_attr = true;
                } else if after_test_attr && line.starts_with("fn ") {
                    let name: String = line[3..]
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                        .collect();
                    names.insert(name);
                    after_test_attr = false;
                } else if !(line.starts_with("#[") || line.starts_with("//")) {
                    after_test_attr = false;
                }
            }
        }
    }
    names
}

/// Every test a row of `docs/behaviour-table.md` names in `Pinned by`
/// exists as a `fn`, so the table cannot claim a pin that was renamed
/// or never written.
#[test]
fn behaviour_table_names_only_tests_that_exist() {
    let declared = declared_fn_names();
    let mut missing = Vec::new();
    for (id, cell) in behaviour_table_rows() {
        for name in pinned_test_names(&cell) {
            if !declared.contains(&name) {
                missing.push(format!("{id}: {name}"));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "docs/behaviour-table.md names tests that do not exist:\n  {}",
        missing.join("\n  ")
    );
}

/// A row with no test in `Pinned by` is listed in
/// `BEHAVIOUR_TABLE_UNPINNED`, and a listed row has no test, so the
/// list is exactly the rows still to pin.
#[test]
fn behaviour_table_unpinned_rows_are_exactly_the_allowlist() {
    let rows = behaviour_table_rows();
    assert!(rows.len() > 100, "parsed only {} rows", rows.len());
    let unpinned: Vec<String> = rows
        .iter()
        .filter(|(_, cell)| pinned_test_names(cell).is_empty())
        .map(|(id, _)| id.clone())
        .collect();
    let not_listed: Vec<&String> = unpinned
        .iter()
        .filter(|id| !BEHAVIOUR_TABLE_UNPINNED.contains(&id.as_str()))
        .collect();
    let now_pinned: Vec<&&str> = BEHAVIOUR_TABLE_UNPINNED
        .iter()
        .filter(|id| !unpinned.iter().any(|u| u == *id))
        .collect();
    assert!(
        not_listed.is_empty() && now_pinned.is_empty(),
        "rows with no test that are missing from BEHAVIOUR_TABLE_UNPINNED: {not_listed:?}\n\
         rows in BEHAVIOUR_TABLE_UNPINNED that are pinned or gone: {now_pinned:?}"
    );
}
