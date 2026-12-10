//! Structural checks on the repository's Markdown documents.
//!
//! - Every relative link resolves to a file, and every `#anchor` to a
//!   heading of the target, using GitHub's slug rules.
//! - Each English document and its Japanese counterpart (`X.md` /
//!   `X.ja.md`) have the same heading levels in the same order and the
//!   same code blocks once comments are removed.
//!
//! External URLs are not fetched; they need the network and change on
//! their own schedule.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the runex crate lives one level below the repository root")
        .to_path_buf()
}

/// Every Markdown file the repository publishes, relative to the root.
fn markdown_files() -> Vec<PathBuf> {
    let root = repo_root();
    let mut out = Vec::new();
    for top in ["README.md", "CHANGELOG.md", "CONTRIBUTING.md", "THIRD_PARTY_LICENSES.md"] {
        out.push(PathBuf::from(top));
    }
    out.push(PathBuf::from("runex/README.md"));
    for dir in ["docs", "docs/decisions", "docs/vhs"] {
        let mut names: Vec<_> = std::fs::read_dir(root.join(dir))
            .unwrap_or_else(|e| panic!("read {dir}: {e}"))
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "md"))
            .map(|p| p.strip_prefix(&root).unwrap().to_path_buf())
            .collect();
        names.sort();
        out.extend(names);
    }
    out
}

/// A line of a document, tagged with whether it sits inside a fenced
/// code block (the fence lines themselves count as inside).
struct Line<'a> {
    number: usize,
    text: &'a str,
    in_fence: bool,
}

fn lines_with_fences(src: &str) -> Vec<Line<'_>> {
    let mut out = Vec::new();
    let mut open: Option<(char, usize)> = None;
    for (i, text) in src.lines().enumerate() {
        let trimmed = text.trim_start();
        let marker = trimmed.chars().next().filter(|c| *c == '`' || *c == '~');
        let run = marker.map_or(0, |m| trimmed.chars().take_while(|c| *c == m).count());
        let is_fence = run >= 3 && text.len() - trimmed.len() <= 3;
        match (open, is_fence) {
            (None, true) => {
                open = Some((marker.unwrap(), run));
                out.push(Line { number: i + 1, text, in_fence: true });
            }
            (Some((m, n)), true) if marker == Some(m) && run >= n && trimmed.trim_end().chars().all(|c| c == m) => {
                open = None;
                out.push(Line { number: i + 1, text, in_fence: true });
            }
            (o, _) => out.push(Line { number: i + 1, text, in_fence: o.is_some() }),
        }
    }
    out
}

/// `(level, text)` of every ATX heading outside code blocks.
fn headings(src: &str) -> Vec<(usize, usize, String)> {
    lines_with_fences(src)
        .into_iter()
        .filter(|l| !l.in_fence)
        .filter_map(|l| {
            let level = l.text.chars().take_while(|c| *c == '#').count();
            let rest = &l.text[level..];
            ((1..=6).contains(&level) && rest.starts_with(' '))
                .then(|| (l.number, level, rest.trim().trim_end_matches('#').trim().to_string()))
        })
        .collect()
}

/// GitHub's anchor for a heading: inline markup removed, lowercased,
/// every character that is not a letter, digit, space, `-` or `_`
/// dropped, spaces turned into `-`.
fn slug(heading: &str) -> String {
    let link = regex_lite::Regex::new(r"\[([^\]]*)\]\([^)]*\)").unwrap();
    let text = link.replace_all(heading, "$1");
    text.chars()
        .filter(|c| *c != '`' && *c != '*')
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '-' || *c == '_')
        .map(|c| if c == ' ' { '-' } else { c })
        .collect()
}

/// Every anchor a document defines, with GitHub's `-1`, `-2` suffixes
/// for repeated headings.
fn anchors(src: &str) -> Vec<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    headings(src)
        .into_iter()
        .map(|(_, _, h)| {
            let base = slug(&h);
            let n = seen.entry(base.clone()).or_insert(0);
            let anchor = if *n == 0 { base.clone() } else { format!("{base}-{n}") };
            *n += 1;
            anchor
        })
        .collect()
}

/// `(line, target)` of every inline or reference link outside code.
fn links(src: &str) -> Vec<(usize, String)> {
    let code_span = regex_lite::Regex::new(r"`[^`]*`").unwrap();
    let inline = regex_lite::Regex::new(r#"\]\(<?([^)\s>]+)>?(?:\s+"[^"]*")?\)"#).unwrap();
    let reference = regex_lite::Regex::new(r"^\s{0,3}\[[^\]]+\]:\s+(\S+)").unwrap();
    let mut out = Vec::new();
    for l in lines_with_fences(src).into_iter().filter(|l| !l.in_fence) {
        let text = code_span.replace_all(l.text, "");
        for c in inline.captures_iter(&text).chain(reference.captures_iter(&text)) {
            out.push((l.number, c[1].to_string()));
        }
    }
    out
}

fn is_external(target: &str) -> bool {
    target.contains("://") || target.starts_with("mailto:")
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(b) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Every problem with the relative links of one document.
fn broken_links(doc: &Path) -> Vec<String> {
    let root = repo_root();
    let src = std::fs::read_to_string(root.join(doc)).unwrap();
    let dir = doc.parent().unwrap_or(Path::new(""));
    let mut problems = Vec::new();
    for (line, target) in links(&src) {
        if is_external(&target) {
            continue;
        }
        let (path, anchor) = match target.split_once('#') {
            Some((p, a)) => (p, Some(percent_decode(a))),
            None => (target.as_str(), None),
        };
        let file = if path.is_empty() { doc.to_path_buf() } else { dir.join(percent_decode(path)) };
        let full = root.join(&file);
        if !full.exists() {
            problems.push(format!("{}:{line}: `{target}`: no file {}", doc.display(), file.display()));
            continue;
        }
        if let Some(anchor) = anchor {
            let body = std::fs::read_to_string(&full).unwrap_or_default();
            if !anchors(&body).contains(&anchor) {
                problems.push(format!("{}:{line}: `{target}`: no heading with anchor #{anchor}", doc.display()));
            }
        }
    }
    problems
}

#[test]
fn every_relative_link_and_anchor_resolves() {
    let problems: Vec<String> = markdown_files().iter().flat_map(|d| broken_links(d)).collect();
    assert!(problems.is_empty(), "broken links:\n{}", problems.join("\n"));
}

/// English documents and their Japanese counterparts.
const PAIRS: &[(&str, &str)] = &[
    ("README.md", "docs/README.ja.md"),
    ("docs/install.md", "docs/install.ja.md"),
    ("docs/setup.md", "docs/setup.ja.md"),
    ("docs/recipes.md", "docs/recipes.ja.md"),
    ("docs/PRD.md", "docs/PRD.ja.md"),
    ("docs/prior-art.md", "docs/prior-art.ja.md"),
];

fn read(rel: &str) -> String {
    std::fs::read_to_string(repo_root().join(rel)).unwrap_or_else(|e| panic!("read {rel}: {e}"))
}

#[test]
fn each_japanese_document_has_the_headings_of_its_english_one() {
    let mut problems = Vec::new();
    for (en, ja) in PAIRS {
        let levels = |src: &str| headings(src).into_iter().map(|(_, l, _)| l).collect::<Vec<_>>();
        let (a, b) = (levels(&read(en)), levels(&read(ja)));
        if a != b {
            problems.push(format!("{en} heading levels {a:?}\n{ja} heading levels {b:?}"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n\n"));
}

/// The code of each fenced block, with the parts a translation
/// rewrites removed: comments, blank lines, a description column set
/// off by three or more spaces, and the whole body of a `text` block,
/// which holds a diagram or prose rather than code.
fn code_blocks(src: &str) -> Vec<Vec<String>> {
    let trailing = regex_lite::Regex::new(r"(\s+(#|//|--)\s|\s{3,}[^=\s]).*$").unwrap();
    let mut blocks = Vec::new();
    let mut current: Option<Vec<String>> = None;
    let mut prose = false;
    for l in lines_with_fences(src) {
        let fence = l.in_fence && {
            let t = l.text.trim_start();
            t.starts_with("```") || t.starts_with("~~~")
        };
        match (&mut current, fence) {
            (None, true) => {
                prose = l.text.trim_start().trim_start_matches(['`', '~']).trim() == "text";
                current = Some(Vec::new());
            }
            (Some(_), true) => blocks.push(current.take().unwrap()),
            (Some(_), false) if prose => {}
            (Some(block), false) => {
                let t = l.text.trim();
                if t.is_empty() || t.starts_with('#') || t.starts_with("//") || t.starts_with("-- ") {
                    continue;
                }
                block.push(trailing.replace(t, "").to_string());
            }
            (None, false) => {}
        }
    }
    blocks
}

#[test]
fn each_japanese_document_has_the_code_of_its_english_one() {
    let mut problems = Vec::new();
    for (en, ja) in PAIRS {
        let (a, b) = (code_blocks(&read(en)), code_blocks(&read(ja)));
        if a.len() != b.len() {
            problems.push(format!("{en} has {} code blocks, {ja} has {}", a.len(), b.len()));
            continue;
        }
        for (i, (x, y)) in a.iter().zip(&b).enumerate() {
            if x != y {
                problems.push(format!("{en} / {ja}: code block {} differs:\n  {x:?}\n  {y:?}", i + 1));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

mod checker {
    use super::*;

    #[test]
    fn slug_follows_github() {
        assert_eq!(slug("9. Roadmap"), "9-roadmap");
        assert_eq!(slug("Glob keys (`match = \"glob\"`)"), "glob-keys-match--glob");
        assert_eq!(slug("9. ロードマップ"), "9-ロードマップ");
        assert_eq!(slug("See [setup](setup.md)"), "see-setup");
    }

    #[test]
    fn a_repeated_heading_gets_a_numbered_anchor() {
        assert_eq!(anchors("# A\n## A\n"), vec!["a", "a-1"]);
    }

    #[test]
    fn links_in_code_are_not_links() {
        let src = "[a](x.md) `[b](y.md)`\n```\n[c](z.md)\n```\n[d]: w.md\n";
        assert_eq!(links(src), vec![(1, "x.md".to_string()), (5, "w.md".to_string())]);
    }

    #[test]
    fn a_heading_inside_a_code_block_is_not_a_heading() {
        assert_eq!(headings("```\n# not\n```\n# yes\n").len(), 1);
    }

    #[test]
    fn comments_do_not_count_as_code() {
        let en = "```\nrunex init  # create config\n# note\n```\n";
        let ja = "```\nrunex init  # 設定を作る\n# メモ\n```\n";
        assert_eq!(code_blocks(en), code_blocks(ja));
    }

    #[test]
    fn a_described_command_keeps_its_command() {
        let en = "```\nrunex list       list rules\n```\n";
        let ja = "```\nrunex lsit       ルールを一覧する\n```\n";
        assert_ne!(code_blocks(en), code_blocks(ja));
    }

    #[test]
    fn a_text_block_is_compared_by_count_only() {
        let en = "```text\nshell adapters (script)\n```\n";
        let ja = "```text\nshell adapters（スクリプト）\n```\n";
        assert_eq!(code_blocks(en), code_blocks(ja));
    }
}

/// What `code_blocks` strips must stay narrow: a value after an
/// aligned `=` and an option line are code a translation must keep.
#[test]
fn code_blocks_keep_aligned_values_and_option_lines() {
    let doc = "```toml\nkey    = \"ll\"   # a comment\n```\n\n```\n--json     print JSON\n-- a lua comment\nrunex add <key>    add a rule\n```\n";
    assert_eq!(
        code_blocks(doc),
        vec![vec!["key    = \"ll\"".to_string()], vec!["--json".to_string(), "runex add <key>".to_string()]]
    );
}
