//! The plans hold what is open, and nothing open is lost.
//!
//! Two rules of `AGENTS.md` a reader cannot hold by memory, read here as text:
//!
//! - **A replacement replaces, in the same change**: an open plan never says
//!   that a replacement's callers move later. That sentence is how the host's
//!   file dialog landed beside the applications' file forms, and every
//!   application went on drawing the old one.
//! - **A plan holds what is open**: a track that shipped moves whole to
//!   `docs/history/plans/`, and an item left open inside it is lost there,
//!   since nobody reads the archive for work. The archive is not edited, so
//!   the items it already holds stay written; [`KNOWN`] names each with where
//!   it was taken, and a new one fails.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// What a plan says when it leaves a replacement's callers for later, in
/// lower case. A phrase inside double quotes is a quotation and is not read.
const DEFERRALS: &[&str] = &[
    "callers move in a later",
    "callers move later",
    "callers follow in a later",
    "callers follow later",
    "callers are moved in a later",
    "callers are moved later",
    "callers left for a later",
    "callers left for later",
    "left for a later milestone",
    "the old one stays until",
    "the old one stays beside",
];

/// **The items left open inside the archive**, as `(file, the words that
/// open it, where it was taken)`. An archived file is not edited, so these
/// stay written; a new one is filed in the open plan that owns it instead.
const KNOWN: &[(&str, &str, &str)] = &[
    (
        "docs/history/plans/document.md",
        "**Open: more than two clips overlapping at once.**",
        "the document's plan, which holds overlapping regions open",
    ),
    (
        "docs/history/plans/document.md",
        "**Open: a join of overlapping clips",
        "the document's plan, \"A join over overlapping boxes is refused\"",
    ),
    (
        "docs/history/plans/gui.md",
        "**Open -- unify the follow rules.**",
        "the GUI plan's track \"One implementation of each thing\"",
    ),
    (
        "docs/history/plans/gui.md",
        "**Open -- the stack does not scroll",
        "answered: the multitrack became one element, which scrolls its lanes",
    ),
    (
        "docs/history/plans/gui.md",
        "**Open:** whether the",
        "answered: the chooser's list marks the chosen option",
    ),
    (
        "docs/history/plans/gui.md",
        "**Open:** a context menu per *part*",
        "taken: \"A context menu and a tip per part of a heavy view\", in the same file",
    ),
    (
        "docs/history/plans/gui.md",
        "**Open:** a tip per part",
        "taken: \"A context menu and a tip per part of a heavy view\", in the same file",
    ),
    (
        "docs/history/plans/gui.md",
        "**Open, none of it decided:** the element's name",
        "answered by the `table` element",
    ),
    (
        "docs/history/plans/gui.md",
        "**Open, none of it decided:** whether it is an element",
        "answered by the `files` chooser and the `file_dialog` element",
    ),
    (
        "docs/history/plans/gui.md",
        "**Open:** the eye pass",
        "an eye pass, which is the user's and is not an item of a plan",
    ),
    (
        "docs/history/plans/gui.md",
        "**Open, and it is the client's half**",
        "moot: `clausters.form` is frozen and takes no new work",
    ),
];

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

/// The open plans: every `PLAN.md` outside the archive, and the roadmap.
fn open_plans() -> Vec<PathBuf> {
    clausters_checks::tracked()
        .into_iter()
        .filter(|p| {
            let s = p.to_string_lossy();
            (s.ends_with("PLAN.md") && !s.starts_with("docs/history/")) || s == "ROADMAP.md"
        })
        .collect()
}

/// `text` with every double-quoted span taken out, so a quotation is not read
/// as the plan's own words.
fn unquoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut quoted = false;
    for c in text.chars() {
        if c == '"' {
            quoted = !quoted;
        } else if !quoted {
            out.push(c);
        }
    }
    out
}

#[test]
fn an_open_plan_never_leaves_a_replacements_callers_for_later() {
    let root = clausters_checks::root();
    let mut wrong = Vec::new();
    for plan in open_plans() {
        let text = read(&root.join(&plan));
        for paragraph in text.split("\n\n") {
            let flat = paragraph.split_whitespace().collect::<Vec<_>>().join(" ");
            let flat = unquoted(&flat).to_lowercase();
            for phrase in DEFERRALS {
                if flat.contains(phrase) {
                    let at = flat.find(phrase).unwrap_or(0);
                    let start = flat[..at]
                        .char_indices()
                        .rev()
                        .nth(60)
                        .map_or(0, |(i, _)| i);
                    wrong.push(format!(
                        "{}: \"...{}...\"",
                        plan.display(),
                        &flat[start..(at + phrase.len()).min(flat.len())]
                    ));
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "a plan leaves a replacement's callers for later; the callers move in the \
         change that lands the replacement (AGENTS.md, \"A replacement replaces, \
         in the same change\"):\n{}",
        wrong.join("\n")
    );
}

/// The words that open an item left open, as the archive writes them: a bold
/// `Open` followed by a colon, a comma, a space or a dash.
fn open_markers(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = line[from..].find("**Open") {
        let start = from + at;
        let after = line[start + "**Open".len()..].chars().next();
        if matches!(after, Some(':' | ',' | ' ' | '*' | '\u{2014}')) {
            out.push(&line[start..]);
        }
        from = start + "**Open".len();
    }
    out
}

/// A marker matches a known entry when it begins with its words, an em dash
/// in the archive written `--` in [`KNOWN`] (this file is ASCII).
fn matches(marker: &str, words: &str) -> bool {
    marker.replace('\u{2014}', "--").starts_with(words)
}

#[test]
fn the_archive_holds_no_item_left_open_but_the_known_ones() {
    let root = clausters_checks::root();
    let mut wrong = Vec::new();
    let mut seen = BTreeSet::new();
    for path in clausters_checks::tracked() {
        let name = path.to_string_lossy().to_string();
        if !(name.starts_with("docs/history/plans/") && name.ends_with(".md")) {
            continue;
        }
        for (n, line) in read(&root.join(&path)).lines().enumerate() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("- \u{2b1c}") || trimmed.starts_with("\u{2b1c}") {
                wrong.push(format!("{name}:{}: an open checkbox in the archive", n + 1));
            }
            for marker in open_markers(line) {
                match KNOWN
                    .iter()
                    .position(|(file, words, _)| *file == name && matches(marker, words))
                {
                    Some(k) => {
                        seen.insert(k);
                    }
                    None => wrong.push(format!(
                        "{name}:{}: an item left open in the archive: {}",
                        n + 1,
                        marker.chars().take(70).collect::<String>()
                    )),
                }
            }
        }
    }
    for (k, (file, words, _)) in KNOWN.iter().enumerate() {
        if !seen.contains(&k) {
            wrong.push(format!(
                "{file}: the known item \"{words}\" is not there any more"
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "an item left open inside a closed track is lost; file it in the open plan \
         that owns it (\"Found by use\" or \"Future directions\") before the track \
         moves to the archive:\n{}",
        wrong.join("\n")
    );
}
