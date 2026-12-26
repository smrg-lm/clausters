//! **The books' tables of roles are the code's.** The configuration chapter
//! lists every color role with its value in each look and every size role
//! with its default, and the protocol's reference names them all by family;
//! both are written by hand, for their descriptions, and their names and
//! values are held here to the tables they describe.
//!
//! After a change of a value, rewrite the chapter's with `CLAUSTERS_BLESS=1
//! cargo test -p clausters-gui-draw --test books`. A role with no row is one
//! to describe by hand.

use std::path::PathBuf;

use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::theme::{Theme, to_hex};

fn page(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

/// The values a role's row says after its name: its color in each look, or
/// its size.
fn values(role: &str, colors: bool) -> Option<Vec<String>> {
    if colors {
        let hex = |t: Theme| t.get(role).map(|c| format!("`{}`", to_hex(c)));
        Some(vec![hex(Theme::dark())?, hex(Theme::light())?])
    } else {
        Metrics::default().get(role).map(|v| vec![v.to_string()])
    }
}

#[test]
fn the_configuration_chapter_says_every_role_and_its_value() {
    let path = page("clients/python/docs/src/configuration/gui.md");
    let text = std::fs::read_to_string(&path).expect("the chapter");
    let (mut section, mut out) = (String::new(), String::new());
    let (mut faults, mut said) = (Vec::new(), Vec::new());
    for line in text.lines() {
        if let Some(title) = line.strip_prefix("## ") {
            section = title.to_string();
        }
        let colors = section == "`[gui.theme]`";
        let mut line = line.to_string();
        if (colors || section == "`[gui.metrics]`") && line.starts_with("| `") {
            let cells: Vec<String> = line.split(" | ").map(str::to_string).collect();
            let role = cells[0].trim_start_matches("| ").trim_matches('`');
            // a reserved key has a row of its own and is no role
            if let Some(want) = values(role, colors) {
                let (have, about) = cells[1..].split_at(want.len());
                if have != want {
                    faults.push(format!("{role}: the chapter has {have:?}, it is {want:?}"));
                }
                line = [&cells[..1], &want[..], about].concat().join(" | ");
                said.push((colors, role.to_string()));
            }
        }
        out.push_str(&line);
        out.push('\n');
    }
    if std::env::var_os("CLAUSTERS_BLESS").is_some() {
        if out != text {
            std::fs::write(&path, out).expect("the chapter is written");
        }
        faults.clear();
    }
    for (colors, names) in [(true, Theme::NAMES), (false, Metrics::NAMES)] {
        for role in names {
            let rows = said.iter().filter(|(c, r)| *c == colors && r == role);
            match rows.count() {
                1 => {}
                n => faults.push(format!("{role}: {n} rows, and it takes one")),
            }
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

#[test]
fn the_protocol_s_reference_names_every_role() {
    let text = std::fs::read_to_string(page("docs/gui-protocol.md")).expect("the reference");
    let between = |from: &str, to: &str| {
        let at = text.find(from).unwrap_or_else(|| panic!("no '{from}'"));
        let end = text[at..].find(to).unwrap_or_else(|| panic!("no '{to}'"));
        &text[at..at + end]
    };
    let mut missing: Vec<&str> = Vec::new();
    for (part, names) in [
        (
            between("\nThe color roles:", "\nThe size roles"),
            Theme::NAMES,
        ),
        (between("\nThe size roles", "\n## "), Metrics::NAMES),
    ] {
        let told = |r: &&str| part.contains(&format!("`{r}`"));
        missing.extend(names.iter().copied().filter(|r| !told(r)));
    }
    assert!(missing.is_empty(), "not named: {missing:?}");
}
