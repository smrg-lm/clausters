//! **A marker's or a section's card**: the form a ruler's marker or section
//! is edited in -- its name and its time, and a marker's color -- written
//! once for every ruler of every application.
//!
//! It is a form ([`crate::forms`]) shown as a **popover**
//! ([`Spec::popover`]): the host's dialog, standing where the gesture that
//! asked for it was (a double click on the marker, or its menu's entry),
//! with nothing dimmed behind it. The host opens it over the ruler's window,
//! as it opens the preferences, and gives the marker or the section what it
//! says when it is accepted ([`marker_said`], [`section_said`]); nothing
//! changes until then.
//!
//! A time is typed in seconds (`12.5`) or in minutes and seconds
//! (`1:02.5`). **A time whose field was not changed is kept exactly**, not
//! read back from the milliseconds it was shown in; one the field cannot
//! read is kept too, and a section whose end would not be after its start
//! keeps both of its own.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::forms::{self, Dialogs, Open, Spec};

/// **The colors a marker may be given**, by name, after the one its place
/// on the axis gives it ([`AUTO`]).
pub const COLORS: [(&str, &str); 8] = [
    ("Red", "#e5484d"),
    ("Orange", "#f76b15"),
    ("Yellow", "#ffc53d"),
    ("Green", "#30a46c"),
    ("Teal", "#12a594"),
    ("Blue", "#0090ff"),
    ("Purple", "#8e4ec6"),
    ("Pink", "#d6409f"),
];

/// The color option that is a marker's place on the axis rather than a
/// color of its own.
pub const AUTO: &str = "Auto";

/// The color field's options: [`AUTO`], then [`COLORS`] by name.
const COLOR_OPTIONS: [&str; COLORS.len() + 1] = {
    let mut out = [AUTO; COLORS.len() + 1];
    let mut i = 0;
    while i < COLORS.len() {
        out[i + 1] = COLORS[i].0;
        i += 1;
    }
    out
};

/// **Which card**: a marker's (its name, its time and its color) or a
/// section's (its name, its start and its end).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Card {
    Marker,
    Section,
}

impl Spec for Card {
    fn prefix(self) -> &'static str {
        match self {
            Card::Marker => "marker",
            Card::Section => "section",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Card::Marker => "Marker",
            Card::Section => "Section",
        }
    }

    fn fields(self) -> Vec<(&'static str, &'static str)> {
        match self {
            Card::Marker => vec![("name", "Name"), ("time", "Time (s)"), ("color", "Color")],
            Card::Section => vec![("name", "Name"), ("start", "Start (s)"), ("end", "End (s)")],
        }
    }

    fn options(self, name: &str) -> Option<&'static [&'static str]> {
        (self == Card::Marker && name == "color").then_some(&COLOR_OPTIONS[..])
    }

    fn popover(self) -> bool {
        true
    }
}

/// **How many ids a card is numbered with**, what a caller allocates: its
/// named widgets, and every node of its dialog that has no role of its own
/// (a caption, a row, the footer), which the host skips without one.
#[must_use]
pub fn widgets(card: Card) -> usize {
    let (_, node) = opened(card, 0, BTreeMap::new());
    count(&node)
}

/// The nodes of `tree`.
fn count(tree: &Value) -> usize {
    1 + tree
        .get("children")
        .and_then(Value::as_array)
        .map_or(0, |children| children.iter().map(count).sum())
}

/// **`card`, open, its widgets numbered from `base`**, its fields holding
/// `values` ([`marker`], [`section`]): the dialogs that hold it, and its
/// dialog as a node of the window's tree.
#[must_use]
pub fn opened(card: Card, base: i32, values: BTreeMap<String, String>) -> (Dialogs<Card>, Value) {
    let mut dialogs = Dialogs::default();
    dialogs.ids = forms::names(&[card]).into_iter().zip(base..).collect();
    dialogs.open(card, values);
    let node = node(&dialogs);
    (dialogs, node)
}

/// **The dialog of the card `dialogs` holds**, its fields holding what is
/// typed in them: what a window defined again while it is up is given.
#[must_use]
pub fn node(dialogs: &Dialogs<Card>) -> Value {
    let card = dialogs.up().map_or(Card::Marker, |open| open.form);
    let mut node = dialogs
        .dialogs(&[card])
        .and_then(|mut all| all.pop())
        .unwrap_or(Value::Null);
    // the nodes with no role numbered after the named ones, the same each
    // time, so a window defined again keeps every id
    let base = dialogs.ids.values().min().copied().unwrap_or(0);
    let named = i32::try_from(dialogs.ids.len()).unwrap_or(i32::MAX);
    forms::number(&mut node, base.saturating_add(named));
    node
}

/// A time as the card shows it: seconds, to the millisecond.
fn shown(secs: f64) -> String {
    format!("{secs:.3}")
}

/// **What a marker's card opens holding**: its name, its time in seconds
/// and its color, by name, or as it is written where it is none of
/// [`COLORS`] (a script's), which the card keeps unless another is chosen.
#[must_use]
pub fn marker(name: &str, secs: f64, color: Option<&str>) -> BTreeMap<String, String> {
    let color = match color {
        None => AUTO.to_string(),
        Some(hex) => COLORS
            .iter()
            .find(|(_, c)| c.eq_ignore_ascii_case(hex))
            .map_or_else(|| hex.to_string(), |(name, _)| (*name).to_string()),
    };
    BTreeMap::from([
        ("name".to_string(), name.to_string()),
        ("time".to_string(), shown(secs)),
        ("color".to_string(), color),
    ])
}

/// **What a section's card opens holding**: its name, and its start and its
/// end in seconds.
#[must_use]
pub fn section(name: &str, start: f64, end: f64) -> BTreeMap<String, String> {
    BTreeMap::from([
        ("name".to_string(), name.to_string()),
        ("start".to_string(), shown(start)),
        ("end".to_string(), shown(end)),
    ])
}

/// **A time as a card's field reads it**: seconds (`12.5`, or `12,5`), or
/// minutes and seconds (`1:02.5`), from 0; `None` for anything else.
#[must_use]
pub fn seconds(text: &str) -> Option<f64> {
    text.trim()
        .replace(',', ".")
        .split(':')
        .try_fold(0.0_f64, |at, part| {
            part.trim().parse::<f64>().ok().map(|n| at * 60.0 + n)
        })
        .filter(|s| s.is_finite() && *s >= 0.0)
}

/// **The time field `name` gives, in seconds**: `None` where it holds what
/// it `opened` holding, or what cannot be read, and the time is kept.
fn changed(open: &Open<Card>, opened: &BTreeMap<String, String>, name: &str) -> Option<f64> {
    let text = open.value(name);
    if opened.get(name).is_some_and(|was| was == text) {
        return None;
    }
    seconds(text)
}

/// **A marker as its card says it**, the card having `opened` holding what
/// [`marker`] gave it: its name, its time in seconds where it was changed
/// (`None` keeps it) and its color (`None` for [`AUTO`]).
#[must_use]
pub fn marker_said(
    open: &Open<Card>,
    opened: &BTreeMap<String, String>,
) -> (String, Option<f64>, Option<String>) {
    let color = match open.value("color") {
        "" | AUTO => None,
        chosen => Some(
            COLORS
                .iter()
                .find(|(name, _)| *name == chosen)
                .map_or(chosen, |(_, hex)| hex)
                .to_string(),
        ),
    };
    let time = changed(open, opened, "time");
    (open.value("name").to_string(), time, color)
}

/// **A section as its card says it**, the card having `opened` holding what
/// [`section`] gave it over a section from `was.0` to `was.1` seconds: its
/// name, and its start and its end where each was changed (`None` keeps
/// it) -- neither where the end would then not be after the start.
#[must_use]
pub fn section_said(
    open: &Open<Card>,
    opened: &BTreeMap<String, String>,
    was: (f64, f64),
) -> (String, Option<f64>, Option<f64>) {
    let name = open.value("name").to_string();
    let start = changed(open, opened, "start");
    let end = changed(open, opened, "end");
    if end.unwrap_or(was.1) > start.unwrap_or(was.0) {
        (name, start, end)
    } else {
        (name, None, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forms::Said;

    /// The card a hand typed `typed` into, field by field.
    fn typed(card: Card, values: &BTreeMap<String, String>, typed: &[(&str, &str)]) -> Open<Card> {
        let values = values.clone();
        let (mut dialogs, _) = opened(card, 100, values);
        for (field, text) in typed {
            let name = format!("{}:{field}", card.prefix());
            dialogs.read(&name, text, &[]);
        }
        dialogs.up().cloned().expect("up")
    }

    /// **A card is a popover of its fields**, numbered from where it was
    /// told, holding what it opened with.
    #[test]
    fn a_card_is_a_popover_holding_what_it_names() {
        let (dialogs, node) = opened(Card::Marker, 100, marker("Verse", 12.5, Some("#0090ff")));
        assert_eq!(node["popover"], true);
        assert_eq!(node["open"], true);
        assert_eq!(node["id"], 100);
        // every node numbered, the named ones from where it was told
        assert!(dialogs.ids.len() < widgets(Card::Marker));
        let mut ids = Vec::new();
        fn walk(node: &Value, ids: &mut Vec<i64>) {
            ids.push(node["id"].as_i64().expect("an id"));
            for child in node["children"].as_array().into_iter().flatten() {
                walk(child, ids);
            }
        }
        walk(&node, &mut ids);
        ids.sort_unstable();
        let last = 100 + widgets(Card::Marker) as i64;
        assert_eq!(
            ids,
            (100..last).collect::<Vec<_>>(),
            "one id each, in its block"
        );
        assert_eq!(node, super::node(&dialogs), "the same ids each time");
        let text = node.to_string();
        assert!(text.contains("\"Verse\"") && text.contains("\"12.500\""));
        // the color is chosen among its names, the one it has shown
        let blue = COLOR_OPTIONS.iter().position(|o| *o == "Blue").unwrap();
        assert!(text.contains(&format!("\"index\":{blue}")), "{text}");
        let (_, section) = opened(Card::Section, 200, section("Intro", 0.5, 4.0));
        assert!(section.to_string().contains("\"4.000\""));
    }

    /// **What is typed is what is given**: a time in minutes and seconds, a
    /// color by name, and a time that cannot be read left as it was.
    #[test]
    fn a_marker_is_what_its_card_says() {
        let opened = marker("a", 1.0, None);
        let open = typed(
            Card::Marker,
            &opened,
            &[("name", "Chorus"), ("time", "1:02.5")],
        );
        assert_eq!(
            marker_said(&open, &opened),
            ("Chorus".into(), Some(62.5), None)
        );
        let red = COLOR_OPTIONS.iter().position(|o| *o == "Red").unwrap();
        let mut open = typed(Card::Marker, &opened, &[("time", "soon")]);
        let said = forms::read(Card::Marker, "marker:color", &red.to_string(), &[]);
        let Some(Said::Field(field, text)) = said else {
            panic!("a color is a field: {said:?}");
        };
        open.values.insert(field, text);
        assert_eq!(
            marker_said(&open, &opened),
            ("a".into(), None, Some("#e5484d".into()))
        );
    }

    /// **A time not changed is kept**, not read back from the milliseconds
    /// it was shown in: a marker between two of them stays where it is.
    #[test]
    fn a_time_not_changed_is_kept_exactly() {
        let opened = marker("a", 1.234_56, None);
        let open = typed(Card::Marker, &opened, &[("name", "b")]);
        assert_eq!(marker_said(&open, &opened).1, None);
        let opened = section("s", 1.234_56, 2.0);
        let open = typed(Card::Section, &opened, &[("end", "3")]);
        assert_eq!(
            section_said(&open, &opened, (1.234_56, 2.0)),
            ("s".into(), None, Some(3.0))
        );
    }

    /// **A color the card does not offer is kept** unless another is chosen,
    /// and Auto gives the marker its place's again.
    #[test]
    fn a_color_of_its_own_is_kept() {
        let opened = marker("a", 1.0, Some("#123456"));
        let open = typed(Card::Marker, &opened, &[]);
        assert_eq!(marker_said(&open, &opened).2.as_deref(), Some("#123456"));
        let opened = marker("a", 1.0, Some("#e5484d"));
        // a choice reports its index: 0 is Auto
        let open = typed(Card::Marker, &opened, &[("color", "0")]);
        assert_eq!(open.value("color"), AUTO);
        assert_eq!(marker_said(&open, &opened).2, None);
    }

    /// **A section keeps its own times** where the card's would end it before
    /// it starts.
    #[test]
    fn a_section_never_ends_before_it_starts() {
        let opened = section("s", 1.0, 2.0);
        let open = typed(Card::Section, &opened, &[("start", "3"), ("end", "4,5")]);
        assert_eq!(
            section_said(&open, &opened, (1.0, 2.0)),
            ("s".into(), Some(3.0), Some(4.5))
        );
        let open = typed(Card::Section, &opened, &[("start", "5")]);
        assert_eq!(
            section_said(&open, &opened, (1.0, 2.0)),
            ("s".into(), None, None)
        );
    }

    #[test]
    fn a_time_is_seconds_or_minutes_and_seconds() {
        assert_eq!(seconds("12.5"), Some(12.5));
        assert_eq!(seconds(" 1:02.5 "), Some(62.5));
        assert_eq!(seconds("-1"), None);
        assert_eq!(seconds("x"), None);
    }
}
