//! The agents' notes cite what exists and state no history.
//!
//! A skill is read as the truth about the tree, by an agent that has no
//! other way to tell a stale sentence from a current one: a path that moved
//! sends it to a file that is not there, and a milestone's label or a date
//! is a record, which is the plans' and the git history's, not a
//! procedure's. So every path `AGENTS.md` and a skill cite, written from the
//! repository's root, is a tracked file or directory, or one git ignores (a
//! build's output, a staging directory); and a skill names no milestone and
//! writes no date.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;

/// Where a path written from the root starts.
const TOPS: &[&str] = &[
    "crates/",
    "clients/",
    "docs/",
    "scripts/",
    ".agents/",
    ".github/",
    ".githooks/",
    "third_party/",
    "audit/",
];

/// The cited paths that name no one file or directory, with why.
const NOT_PATHS: &[(&str, &str)] = &[("docs/src", "the three books' trees, named together")];

/// The words shaped like a milestone's label that are not one, with why.
const NOT_LABELS: &[(&str, &str)] = &[
    ("C4", "the C4 model of architecture documentation"),
    (
        "U2",
        "a row of the server's bench, an argument of its script",
    ),
];

/// The notes this check reads: `AGENTS.md` and every skill.
fn notes() -> Vec<(PathBuf, String)> {
    let root = clausters_checks::root();
    let mut out = vec![];
    for path in clausters_checks::tracked() {
        let name = path.to_string_lossy();
        let skill = name.starts_with(".agents/skills/") && name.ends_with("/SKILL.md");
        if skill || name == "AGENTS.md" {
            let text = std::fs::read_to_string(root.join(&path)).expect("a tracked note");
            out.push((path, text));
        }
    }
    out
}

/// The spans between backticks in `text`.
fn quoted(text: &str) -> impl Iterator<Item = &str> {
    text.split('`').skip(1).step_by(2)
}

/// A cited path as the tree names it: no trailing slash, no line, no anchor.
fn as_path(span: &str) -> Option<String> {
    if span.contains(char::is_whitespace) || !TOPS.iter().any(|t| span.starts_with(t)) {
        return None;
    }
    if span.contains(['*', '<', '{', '$']) {
        return None;
    }
    let span = span.split('#').next().unwrap_or(span);
    let span = match span.rsplit_once(':') {
        Some((p, line)) if line.chars().all(|c| c.is_ascii_digit()) => p,
        _ => span,
    };
    Some(span.trim_end_matches('/').to_string())
}

/// Which of `paths` git ignores.
///
/// Each is asked as a file and as a directory: a pattern that ends in `/`
/// matches only a directory, and git cannot tell that a path is one when
/// it is not there, as a build's output is not in a fresh checkout.
fn ignored(paths: &[String]) -> BTreeSet<String> {
    if paths.is_empty() {
        return BTreeSet::new();
    }
    let out = Command::new("git")
        .arg("check-ignore")
        .arg("--no-index")
        .args(paths.iter().flat_map(|p| [p.clone(), format!("{p}/")]))
        .current_dir(clausters_checks::root())
        .output()
        .expect("git check-ignore");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim_end_matches('/').to_string())
        .collect()
}

#[test]
fn every_cited_path_exists() {
    let mut known = BTreeSet::new();
    for path in clausters_checks::tracked() {
        let mut at = PathBuf::new();
        for part in path.components() {
            at.push(part);
            known.insert(at.to_string_lossy().to_string());
        }
    }
    let mut missing = vec![];
    for (note, text) in notes() {
        for path in quoted(&text).filter_map(as_path) {
            if !known.contains(&path) && !NOT_PATHS.iter().any(|(p, _)| *p == path) {
                missing.push((note.to_string_lossy().to_string(), path));
            }
        }
    }
    let names: Vec<String> = missing.iter().map(|(_, p)| p.clone()).collect();
    let ignored = ignored(&names);
    let wrong: Vec<String> = missing
        .into_iter()
        .filter(|(_, p)| !ignored.contains(p))
        .map(|(note, p)| format!("{note} cites `{p}`, which is not in the tree"))
        .collect();
    assert!(wrong.is_empty(), "\n{}\n", wrong.join("\n"));
}

/// The words of `text` shaped like a milestone's label (a capital and one to
/// three digits, with a lower-case letter after them at most) or a date.
fn records(text: &str) -> Vec<String> {
    let mut out = vec![];
    let bytes = text.as_bytes();
    // A word ends at what joins no name: a full stop ends one too, unless a
    // name goes on after it (`v0.8.1`, `audition.py`).
    let joins = |i: usize| {
        i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || b"_-/".contains(&bytes[i]))
    };
    let alone = |i: usize| !joins(i) && !(i < bytes.len() && bytes[i] == b'.' && joins(i + 1));
    for (i, &b) in bytes.iter().enumerate() {
        let start = i == 0 || alone(i - 1);
        if start && b.is_ascii_uppercase() {
            let digits = bytes[i + 1..]
                .iter()
                .take_while(|c| c.is_ascii_digit())
                .count();
            let mut end = i + 1 + digits;
            if end < bytes.len() && bytes[end].is_ascii_lowercase() {
                end += 1;
            }
            if (1..=3).contains(&digits) && alone(end) {
                out.push(text[i..end].to_string());
            }
        }
        if start && b.is_ascii_digit() && bytes.len() >= i + 10 {
            let word = &bytes[i..i + 10];
            let shape = word.iter().enumerate().all(|(k, c)| {
                if k == 4 || k == 7 {
                    *c == b'-'
                } else {
                    c.is_ascii_digit()
                }
            });
            if shape && word.starts_with(b"20") && alone(i + 10) {
                out.push(String::from_utf8_lossy(word).to_string());
            }
        }
    }
    out
}

#[test]
fn a_skill_names_no_milestone_and_writes_no_date() {
    let mut wrong = vec![];
    for (note, text) in notes() {
        if note.to_string_lossy() == "AGENTS.md" {
            continue;
        }
        for word in records(&text) {
            if !NOT_LABELS.iter().any(|(w, _)| *w == word) {
                wrong.push(format!(
                    "{} writes `{word}`: a milestone or a date is a record, the \
                     plans' and the history's",
                    note.to_string_lossy()
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "\n{}\n", wrong.join("\n"));
}

#[test]
fn the_reader_sees_paths_and_records() {
    assert_eq!(
        as_path("crates/clausters-gui/src/host/mod.rs:12").as_deref(),
        Some("crates/clausters-gui/src/host/mod.rs")
    );
    assert_eq!(as_path("host/elements/"), None);
    assert_eq!(
        records("the K11 milestone, G53, on 2026-11-28. Not x86-64, A4b2 or a.B2.c"),
        ["K11", "G53", "2026-11-28"]
    );
}
