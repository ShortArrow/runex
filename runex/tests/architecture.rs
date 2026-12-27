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

/// The number of rows in `docs/behaviour-table.md`, so a row that is
/// deleted or added needs an edit here as well.
const BEHAVIOUR_TABLE_ROW_COUNT: usize = 122;

/// The `ID` and `Pinned by` cells of every row of
/// `docs/behaviour-table.md`. A `\|` inside a cell is part of the cell.
/// Panics on a line outside a code block that looks like a table row
/// (starts with `|` or holds ` | `) but is not a header, a separator
/// or a row of seven cells whose ID is `E-`, `M-` or `D-` and two
/// digits.
fn behaviour_table_rows() -> Vec<(String, String)> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("docs")
        .join("behaviour-table.md");
    let content = fs::read_to_string(&path).unwrap();
    let mut rows = Vec::new();
    let mut malformed = Vec::new();
    let mut in_code_block = false;
    for line in content.lines() {
        if line.starts_with("```") {
            in_code_block = !in_code_block;
            continue;
        }
        let looks_like_row = line.starts_with('|') || line.contains(" | ");
        if in_code_block || !looks_like_row || line.starts_with("| ID |") || line.starts_with("|---")
        {
            continue;
        }
        let cells: Vec<String> = line
            .replace("\\|", "\u{0}")
            .split('|')
            .map(|cell| cell.trim().replace('\u{0}', "|"))
            .collect();
        // A row splits into "", ID, Given, When, Then, Source, Pinned by, Today, "".
        let id = cells.get(1).map(String::as_str).unwrap_or("");
        let well_formed = line.starts_with("| ")
            && line.ends_with(" |")
            && cells.len() == 9
            && id.len() == 4
            && matches!(&id[..2], "E-" | "M-" | "D-")
            && id[2..].chars().all(|c| c.is_ascii_digit());
        if well_formed {
            rows.push((id.to_string(), cells[6].clone()));
        } else {
            malformed.push(line.to_string());
        }
    }
    assert!(
        malformed.is_empty(),
        "docs/behaviour-table.md has table lines that are not rows of seven cells with an ID like E-01:\n  {}",
        malformed.join("\n  ")
    );
    rows
}

/// The pins in a `Pinned by` cell as (file under `runex/`, test name).
/// `tests/cli_integration.rs::a, ::b` pins `a` and `b` in that file; a
/// `::` with no file before it takes the file of the pin before. A
/// pin with no file at all gets an empty file, which no file matches.
fn pinned_tests(cell: &str) -> Vec<(String, String)> {
    let is_path_char = |c: char| c.is_ascii_alphanumeric() || "_/.*-".contains(c);
    let mut pins = Vec::new();
    let mut file = String::new();
    let mut rest = cell;
    while let Some(at) = rest.find("::") {
        let before = &rest[..at];
        let path_start = before
            .char_indices()
            .rev()
            .find(|(_, c)| !is_path_char(*c))
            .map_or(0, |(i, c)| i + c.len_utf8());
        if path_start < at {
            file = before[path_start..].to_string();
        }
        let after = &rest[at + 2..];
        let name: String = after
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        pins.push((file.clone(), name));
        rest = after;
    }
    pins
}

/// The files under `runex/` a pin's file names; one `*` in the file
/// name matches any run of characters.
fn files_matching(pattern: &str) -> Vec<PathBuf> {
    let crate_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let Some((prefix, suffix)) = pattern.split_once('*') else {
        let path = crate_root.join(pattern);
        return if pattern.ends_with(".rs") && path.is_file() {
            vec![path]
        } else {
            Vec::new()
        };
    };
    let (dir, name_prefix) = prefix.rsplit_once('/').unwrap_or(("", prefix));
    let Ok(entries) = fs::read_dir(crate_root.join(dir)) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            let name = path.file_name().unwrap().to_string_lossy();
            name.starts_with(name_prefix)
                && name.ends_with(suffix)
                && name.len() >= name_prefix.len() + suffix.len()
        })
        .collect()
}

/// The names of the `#[test]` functions in `content` that are not
/// `#[ignore]`d; a helper `fn` does not count as a pin, and an ignored
/// test asserts nothing in a normal run.
fn running_test_names(content: &str) -> std::collections::HashSet<String> {
    let mut names = std::collections::HashSet::new();
    let mut after_test_attr = false;
    let mut ignored = false;
    for line in content.lines().map(str::trim_start) {
        if line.starts_with("#[") && line.contains("ignore") {
            ignored = true;
        }
        if line.starts_with("#[test]") {
            after_test_attr = true;
        } else if after_test_attr && line.starts_with("fn ") {
            let name: String = line[3..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            if !ignored {
                names.insert(name);
            }
            after_test_attr = false;
            ignored = false;
        } else if !(line.starts_with("#[") || line.starts_with("//")) {
            after_test_attr = false;
            ignored = false;
        }
    }
    names
}

/// Every test a row of `docs/behaviour-table.md` names in `Pinned by`
/// is a running `#[test]` in the file the row names, so the table
/// cannot claim a pin that was renamed, moved, ignored or never
/// written.
#[test]
fn behaviour_table_names_only_tests_that_exist() {
    let mut missing = Vec::new();
    for (id, cell) in behaviour_table_rows() {
        for (file, name) in pinned_tests(&cell) {
            let files = files_matching(&file);
            let found_everywhere = !files.is_empty()
                && files.iter().all(|path| {
                    running_test_names(&fs::read_to_string(path).unwrap()).contains(&name)
                });
            if !found_everywhere {
                missing.push(format!("{id}: {file}::{name}"));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "docs/behaviour-table.md names tests that are not running #[test] fns in the named file:\n  {}",
        missing.join("\n  ")
    );
}

/// Each row ID appears once and the table has exactly
/// `BEHAVIOUR_TABLE_ROW_COUNT` rows.
#[test]
fn behaviour_table_ids_are_unique_and_counted() {
    let rows = behaviour_table_rows();
    let mut seen = std::collections::HashSet::new();
    let duplicated: Vec<&String> = rows
        .iter()
        .map(|(id, _)| id)
        .filter(|id| !seen.insert(*id))
        .collect();
    assert!(duplicated.is_empty(), "duplicated row IDs: {duplicated:?}");
    assert_eq!(
        rows.len(),
        BEHAVIOUR_TABLE_ROW_COUNT,
        "docs/behaviour-table.md row count changed; update BEHAVIOUR_TABLE_ROW_COUNT on purpose"
    );
}

/// A row with no test in `Pinned by` is listed in
/// `BEHAVIOUR_TABLE_UNPINNED`, and a listed row has no test, so the
/// list is exactly the rows still to pin.
#[test]
fn behaviour_table_unpinned_rows_are_exactly_the_allowlist() {
    let rows = behaviour_table_rows();
    let unpinned: Vec<String> = rows
        .iter()
        .filter(|(_, cell)| pinned_tests(cell).is_empty())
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
