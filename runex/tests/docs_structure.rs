//! Structural checks on the repository's Markdown documents.
//!
//! - Every relative link resolves to a file, and every `#anchor` to a
//!   heading of the target, using GitHub's slug rules.
//! - Each English document and its Japanese counterpart (`X.md` /
//!   `X.ja.md`) have the same heading levels in the same order and the
//!   same code blocks once the parts a translation may rewrite are
//!   removed (see `code_blocks`).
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

/// Every Markdown file in the top folder, in `runex/`, and anywhere
/// below `docs/`, relative to the root.
fn markdown_files() -> Vec<PathBuf> {
    let root = repo_root();
    let mut out = Vec::new();
    let mut pending = vec![(root.clone(), false), (root.join("runex"), false), (root.join("docs"), true)];
    while let Some((dir, recurse)) = pending.pop() {
        let entries = std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("read {}: {e}", dir.display()));
        for path in entries.map(|e| e.expect("directory entry").path()) {
            if path.is_dir() {
                if recurse {
                    pending.push((path, true));
                }
            } else if path.extension().is_some_and(|x| x == "md") {
                out.push(path.strip_prefix(&root).expect("path is below the root").to_path_buf());
            }
        }
    }
    out.sort();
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

/// The English document a Japanese one translates: the same name without
/// `.ja` in the same directory, or the repository's README.
fn english_of(ja: &Path) -> PathBuf {
    if ja == Path::new("docs/README.ja.md") {
        return PathBuf::from("README.md");
    }
    PathBuf::from(ja.to_string_lossy().replace(".ja.md", ".md"))
}

/// `(English, Japanese)` for every `*.ja.md` the repository publishes.
fn pairs() -> Vec<(PathBuf, PathBuf)> {
    let pairs: Vec<_> = markdown_files()
        .into_iter()
        .filter(|p| p.to_string_lossy().ends_with(".ja.md"))
        .map(|ja| (english_of(&ja), ja))
        .collect();
    assert!(!pairs.is_empty(), "no *.ja.md found");
    pairs
}

fn read(rel: &Path) -> String {
    std::fs::read_to_string(repo_root().join(rel)).unwrap_or_else(|e| panic!("read {}: {e}", rel.display()))
}

#[test]
fn each_japanese_document_has_the_headings_of_its_english_one() {
    let mut problems = Vec::new();
    for (en, ja) in pairs() {
        let levels = |src: &str| headings(src).into_iter().map(|(_, l, _)| l).collect::<Vec<_>>();
        let (a, b) = (levels(&read(&en)), levels(&read(&ja)));
        if a != b {
            problems.push(format!("{} heading levels {a:?}\n{} heading levels {b:?}", en.display(), ja.display()));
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
    for (en, ja) in pairs() {
        let (a, b) = (code_blocks(&read(&en)), code_blocks(&read(&ja)));
        if a.len() != b.len() {
            problems.push(format!("{} has {} code blocks, {} has {}", en.display(), a.len(), ja.display(), b.len()));
            continue;
        }
        for (i, (x, y)) in a.iter().zip(&b).enumerate() {
            if x != y {
                problems.push(format!("{} / {}: code block {} differs:\n  {x:?}\n  {y:?}", en.display(), ja.display(), i + 1));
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

/// A file and line number in a living document goes stale with the next
/// edit of that file, and nothing notices.
/// `every_relative_link_and_anchor_resolves` fails when a linked heading
/// is renamed or removed; it cannot tell whether the section still says
/// the same thing. The changelog and the decision records are exempt.
#[test]
fn no_living_document_names_a_line_by_its_number() {
    let reference = regex_lite::Regex::new(r"\b(?:[\w.-]+\.(?:md|rs|sh|yml|toml)|CR|SU|RM|PRD):[0-9]+|\bCHANGELOG ~[0-9]+").unwrap();
    let problems: Vec<String> = markdown_files()
        .iter()
        .filter(|d| !d.starts_with("docs/decisions") && *d != Path::new("CHANGELOG.md"))
        .flat_map(|d| {
            let src = std::fs::read_to_string(repo_root().join(d)).unwrap();
            lines_with_fences(&src)
                .into_iter()
                .filter(|l| !l.in_fence)
                .flat_map(|l| {
                    let at = format!("{}:{}", d.display(), l.number);
                    reference.find_iter(l.text).map(|m| format!("{at}: {}", m.as_str())).collect::<Vec<_>>()
                })
                .collect::<Vec<_>>()
        })
        .collect();
    assert!(problems.is_empty(), "name the heading or the function instead:\n{}", problems.join("\n"));
}
