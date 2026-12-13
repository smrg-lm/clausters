//! **An application's panels**: a column of titled sections beside what the
//! window works on, one mechanism for every application that has any.
//!
//! A section is a framed group with a title that folds it on its strip, which
//! is the host's to remember; the column scrolls, since how tall it is
//! depends on which sections are open; and it stands beside the work with a
//! divider a drag moves. The widgets inside are the application's, named by
//! it and numbered by the caller, as the tools and the dialogs are, so a
//! window composed without them has no panel. The score editor's palettes
//! are its first one, the audio editor's spectrogram settings its second.
//!
//! **A panel of several parts is one section** ([`parted`]): the
//! spectrogram's settings (Analysis, Display), the roll's inspector
//! (Selection, Events) and its display settings are each one panel that
//! folds whole, its parts headed and parted by a line inside it, as a
//! menu's groups are. The score's palettes are a column of palettes, each
//! its own section.

use clausters_editing::conversation::Correction;
use serde_json::{Map, Value, json};

/// **The verb that shows a panel**, by its name: `show_panel:<name>` as a
/// window's verb (a script's `show_panel(name)`, which reaches the window
/// as its key or its menu entry would).
pub const SHOW: &str = "show_panel";

/// The verb that hides a panel, by its name: `hide_panel:<name>`.
pub const HIDE: &str = "hide_panel";

/// **The verb that shows a panel or hides it**, by its name:
/// `toggle_panel:<name>`, what a View menu's entry for the panel and its key
/// name ([`entry`]).
pub const TOGGLE: &str = "toggle_panel";

/// **An application's panels, by name**: what the three verbs over every
/// panel ask of an application, and all they ask. The verbs themselves are
/// [`turn`], written once; an application says which panels its window
/// has and shows or hides one.
pub trait Panels {
    /// What a window's turn carries back besides the answer.
    type Out;

    /// **The window's panels**, each name with whether it is shown, in the
    /// order its View menu lists them.
    fn panels(&self) -> Vec<(&'static str, bool)>;

    /// **Panel `name` shown, or hidden**: one of [`Panels::panels`], and
    /// only asked when that changes it. The window's own state: no edit.
    fn show_panel(
        &mut self,
        name: &str,
        shown: bool,
        out: &mut Self::Out,
    ) -> (Option<String>, Vec<Correction>);
}

/// **A panel verb performed**: `show_panel:<name>`, `hide_panel:<name>` or
/// `toggle_panel:<name>`, from a key, a menu entry or a script. `None` when
/// `verb` is no panel verb; refused with the reason when the window has no
/// panel by that name, and nothing changed when it already stands so.
pub fn turn<P: Panels + ?Sized>(
    app: &mut P,
    verb: &str,
    out: &mut P::Out,
) -> Option<(Option<String>, Vec<Correction>)> {
    let asked = asked(verb)?;
    let Some(shown) = shown(app, asked.name) else {
        return Some((Some(no_panel(asked.name)), Vec::new()));
    };
    let (now, changed) = asked.of(shown);
    if !changed {
        return Some((None, Vec::new()));
    }
    Some(app.show_panel(asked.name, now, out))
}

/// Whether panel `name` is shown; `None` when the window has none by that
/// name.
pub fn shown<P: Panels + ?Sized>(app: &P, name: &str) -> Option<bool> {
    app.panels()
        .into_iter()
        .find(|(n, _)| *n == name)
        .map(|(_, shown)| shown)
}

/// **What a panel's entry reads as checked**: the panel shown, for the verb
/// of its View menu entry ([`entry`]); `None` for any other verb.
pub fn checked<P: Panels + ?Sized>(app: &P, verb: &str) -> Option<bool> {
    shown(app, entry_of(verb)?)
}

/// **The window's panels as a client reads them**: each name with whether
/// it is shown.
pub fn read<P: Panels + ?Sized>(app: &P) -> Value {
    Value::Object(
        app.panels()
            .into_iter()
            .map(|(name, shown)| (name.to_string(), Value::Bool(shown)))
            .collect(),
    )
}

/// The read a client asks a window's panels by (`HostedEditor.panels`).
pub const READ: &str = "panels";

/// **What a panel verb asks**: the panel it names, and whether it is to be
/// shown, hidden or switched (`None`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Asked<'a> {
    pub name: &'a str,
    pub shown: Option<bool>,
}

impl Asked<'_> {
    /// **The panel's state after it**, from `shown` before. Answers the
    /// state, and whether it changed.
    #[must_use]
    pub fn of(&self, shown: bool) -> (bool, bool) {
        let now = self.shown.unwrap_or(!shown);
        (now, now != shown)
    }
}

/// **The panel verb `verb` names**, as a window's verb carries it: `None`
/// for any other verb.
#[must_use]
pub fn asked(verb: &str) -> Option<Asked<'_>> {
    let (head, name) = verb.split_once(':')?;
    let shown = match head {
        SHOW => Some(true),
        HIDE => Some(false),
        TOGGLE => None,
        _ => return None,
    };
    (!name.is_empty()).then_some(Asked { name, shown })
}

/// **The verb of panel `name`'s entry**: what its View menu entry and its
/// key perform, and what the window's actions say it checked by.
#[must_use]
pub fn entry(name: &str) -> String {
    format!("{TOGGLE}:{name}")
}

/// **Whether `verb` is a panel's entry**, and which panel's: what reads a
/// window's actions asks of it.
#[must_use]
pub fn entry_of(verb: &str) -> Option<&str> {
    verb.strip_prefix(TOGGLE)?.strip_prefix(':')
}

/// Why a panel verb is refused when the window has no panel of that name.
#[must_use]
pub fn no_panel(name: &str) -> String {
    format!("this window has no panel named {name}")
}

/// **Whether a button's report is its command.** A button says two things
/// for each press: its value, a control signal that rises and falls with
/// the hand, and what the hand did -- `"press"`, `"release"`, and `"click"`
/// when the release landed on it (`docs/gui-protocol.md`). Only the click
/// asks for anything: a panel that acted on every report would act five
/// times for one press.
#[must_use]
pub fn clicked(tag: &str) -> bool {
    tag == "click"
}

/// **`node` as wide as it is**, in a column that stretches what it holds
/// across: a grid of equal cells stretched to a panel's width spreads its
/// columns apart and leaves its headings far from their rows.
pub fn unstretched(node: Value) -> Value {
    json!({"type": "layout", "flow": "row", "pack": true, "margin": 0, "hug": true,
        "children": [node]})
}

/// The room around the sections in their column, which is also where the
/// column's scroll bar runs: wide enough that the bar covers no section.
pub const MARGIN: f64 = 10.0;

/// **A section of a panel**: `children` in a frame under `title`, folded or
/// open to begin with. The caller adds how they are laid out (`flow`, `cols`)
/// to what it answers.
pub fn section(title: &str, folded: bool, children: Vec<Value>) -> Map<String, Value> {
    let mut section = Map::new();
    section.insert("type".into(), json!("layout"));
    section.insert("title".into(), json!(title));
    section.insert("frame".into(), json!(true));
    section.insert("collapsed".into(), json!(folded));
    section.insert("hug".into(), json!(true));
    section.insert("children".into(), Value::Array(children));
    // folded or open as a hand left it, for every document
    crate::chrome::remember(&mut section, title, crate::chrome::Kept::Application);
    section
}

/// **The column a panel's `sections` are**, `width` wide: a plane that
/// flows them, framed and apart, and is as long as they are, so past the
/// window's foot it is reached by the wheel. `None` when there is no
/// section.
pub fn column(sections: Vec<Value>, width: f64) -> Option<Value> {
    if sections.is_empty() {
        return None;
    }
    // **as wide and as scrolled as a hand left it**, named by its first
    // section, so two panels of one window are two names
    let name = format!("{} panel", sections[0]["title"].as_str().unwrap_or(""));
    let mut column = json!({
        "type": "plane",
        "flow": "col",
        "axis": "y",
        "zoom": false,
        "bars": true,
        "w": width,
        "margin": MARGIN,
        "pack": true,
        "children": sections,
    });
    if let Some(map) = column.as_object_mut() {
        crate::chrome::remember(map, &name, crate::chrome::Kept::Application);
    }
    Some(column)
}

/// **A panel of several `parts`, one section under `title`**: it folds
/// whole, and inside it each part is headed by its title and parted from
/// the one above by a line, as a menu's groups are. A part titled `""` has
/// no heading, which makes a first one the panel's head: what stands above
/// every part, in view however long the parts below are. A part with no
/// widget is left out, and a panel of one part has no heading but its own;
/// `None` when no part has any, so a window composed without them has no
/// panel.
pub fn parted(title: &str, parts: Vec<(&str, Vec<Value>)>, width: f64) -> Option<Value> {
    column(vec![parted_section(title, parts)?], width)
}

/// **The section a [`parted`] panel is**, without its column: what a window
/// stands in one column with the sections of its other panels.
pub fn parted_section(title: &str, parts: Vec<(&str, Vec<Value>)>) -> Option<Value> {
    let parts: Vec<(&str, Vec<Value>)> = parts
        .into_iter()
        .filter(|(_, widgets)| !widgets.is_empty())
        .collect();
    let headed = parts.len() > 1;
    let mut children = Vec::new();
    for (i, (heading, widgets)) in parts.into_iter().enumerate() {
        if i > 0 {
            children.push(json!({"type": "separator"}));
        }
        if headed && !heading.is_empty() {
            children.push(json!({"type": "label", "text": heading, "muted": 1}));
        }
        children.extend(widgets);
    }
    if children.is_empty() {
        return None;
    }
    let mut section = section(title, false, children);
    section.insert("flow".into(), json!("col"));
    Some(Value::Object(section))
}

/// **A panel under the work**: its `sections` side by side on a strip
/// that scrolls along x only and is as tall as they are, so every section
/// is seen at its whole height and a row of them wider than the window is
/// reached by scrolling it. `None` when there is no section.
pub fn band(sections: Vec<Value>) -> Option<Value> {
    if sections.is_empty() {
        return None;
    }
    let name = format!(
        "{} panel",
        sections[0]["title"]
            .as_str()
            .or_else(|| sections[0]["name"].as_str())
            .unwrap_or("")
    );
    let mut band = json!({
        "type": "plane",
        "flow": "row",
        "axis": "x",
        "zoom": false,
        "bars": true,
        "margin": MARGIN,
        "gap": MARGIN,
        "pack": true,
        "children": sections,
    });
    if let Some(map) = band.as_object_mut() {
        crate::chrome::remember(map, &name, crate::chrome::Kept::Application);
    }
    Some(band)
}

/// Which side of the work a panel stands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    /// Under it, a [`band`].
    Below,
}

/// **`panel` beside `work`**, on `side`: the work keeps the weight it had,
/// and the pair takes the whole of it. Left or right, a divider a drag moves
/// stands between them; below, the panel is a [`band`] as tall as what it
/// shows, and the work takes the rest.
pub fn beside(work: Value, panel: Value, side: Side) -> Value {
    let (flow, children) = match side {
        Side::Left => ("row", vec![panel, work]),
        Side::Right => ("row", vec![work, panel]),
        Side::Below => ("col", vec![work, panel]),
    };
    json!({
        "type": "layout",
        "flow": flow,
        "margin": 0,
        "split": side != Side::Below,
        "weight": 1,
        "children": children,
    })
}

/// **The parts of a [`parted`] panel**, each heading with its widgets:
/// what a test reads it back as.
#[cfg(test)]
pub(crate) fn parts_of(panel: &Value) -> Vec<(String, Vec<Value>)> {
    let mut parts: Vec<(String, Vec<Value>)> = Vec::new();
    let children = panel["children"][0]["children"].as_array().cloned();
    for child in children.unwrap_or_default() {
        match child["type"].as_str() {
            Some("separator") => {}
            Some("label") if child["muted"] == 1 => {
                parts.push((child["text"].as_str().unwrap_or("").into(), Vec::new()));
            }
            _ => match parts.last_mut() {
                Some((_, widgets)) => widgets.push(child),
                None => parts.push((String::new(), vec![child])),
            },
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A panel of several parts is one section that folds whole**: each
    /// part headed and parted from the one above by a line, an empty part
    /// left out, and one part alone headed by the panel's title only.
    #[test]
    fn a_panel_of_parts_is_one_section() {
        let widget = || json!({"type": "toggle"});
        let panel = parted(
            "Spectrogram settings",
            vec![
                ("Analysis", vec![widget(), widget()]),
                ("Empty", Vec::new()),
                ("Display", vec![widget()]),
            ],
            200.0,
        )
        .unwrap();
        assert_eq!(panel["margin"], json!(MARGIN));
        let sections = panel["children"].as_array().unwrap();
        assert_eq!(sections.len(), 1, "one panel");
        let section = &sections[0];
        assert_eq!(section["title"], "Spectrogram settings");
        assert_eq!(section["frame"], true);
        assert_eq!(section["collapsed"], false);
        let kinds: Vec<(&str, &str)> = section["children"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| {
                (
                    c["type"].as_str().unwrap(),
                    c["text"].as_str().unwrap_or(""),
                )
            })
            .collect();
        assert_eq!(
            kinds,
            [
                ("label", "Analysis"),
                ("toggle", ""),
                ("toggle", ""),
                ("separator", ""),
                ("label", "Display"),
                ("toggle", ""),
            ]
        );
        // a part titled "" is the head: no heading above it
        let headed = parted(
            "Inspector",
            vec![("", vec![widget()]), ("File", vec![widget()])],
            200.0,
        )
        .unwrap();
        let types: Vec<&str> = headed["children"][0]["children"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["type"].as_str().unwrap())
            .collect();
        assert_eq!(types, ["toggle", "separator", "label", "toggle"]);
        let one = parted("Inspector", vec![("Selection", vec![widget()])], 200.0).unwrap();
        assert_eq!(one["children"][0]["children"], json!([widget()]));
        assert!(parted("Inspector", vec![("Selection", Vec::new())], 200.0).is_none());
    }
}
