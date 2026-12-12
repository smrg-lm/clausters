//! **A marker's form**: what a double click on a marker of a time ruler
//! opens, in every application that has markers: its time, its colour and
//! its text, the three things a marker is besides its place in the list.
//!
//! The ruler asks for it (`"marker_edit"`, with the marker's index in the
//! list it was given); each application opens it through its own dialogs
//! ([`crate::forms`]) as a variant of its form, whose fields, options and
//! reading are these, and on `OK` writes the marker into what holds it as
//! one edit, as a hand's act on the ruler is written.

use std::collections::BTreeMap;

/// The prefix the form's widgets are named under.
pub const PREFIX: &str = "marker";

/// What the form is titled.
pub const TITLE: &str = "Marker";

/// The form's fields, by name, each with what it is labelled.
pub const FIELDS: [(&str, &str); 3] = [
    ("time", "Time (seconds)"),
    ("color", "Colour"),
    ("text", "Text"),
];

/// **Where the marker the form edits is kept while it is up**: its index in
/// the list the ruler was given, the one the ruler asked with.
pub const INDEX: &str = "index";

/// **The colours a marker is chosen in**, by name: the first its place on
/// the axis gives it, then a colour of its own each.
pub const COLORS: [(&str, Option<&str>); 9] = [
    ("Automatic", None),
    ("Red", Some("#e5484d")),
    ("Orange", Some("#f76b15")),
    ("Yellow", Some("#ffc53d")),
    ("Green", Some("#30a46c")),
    ("Teal", Some("#12a594")),
    ("Blue", Some("#0090ff")),
    ("Purple", Some("#8e4ec6")),
    ("Pink", Some("#d6409f")),
];

/// The colours' names, in the order of [`COLORS`]: the options the colour
/// field is chosen among.
pub const COLOR_NAMES: [&str; 9] = [
    COLORS[0].0,
    COLORS[1].0,
    COLORS[2].0,
    COLORS[3].0,
    COLORS[4].0,
    COLORS[5].0,
    COLORS[6].0,
    COLORS[7].0,
    COLORS[8].0,
];

/// **What the form opens holding** for the marker at `index` of the
/// ruler's list, at `seconds`, called `text`, in `color`: a colour of the
/// list by its name, and one of its own as it is, kept unless another is
/// chosen.
#[must_use]
pub fn values(
    index: usize,
    seconds: f64,
    text: Option<&str>,
    color: Option<&str>,
) -> BTreeMap<String, String> {
    let color = match color {
        None => COLORS[0].0.to_string(),
        Some(own) => COLORS
            .iter()
            .find(|(_, hex)| hex.is_some_and(|h| h.eq_ignore_ascii_case(own)))
            .map_or_else(|| own.to_string(), |(name, _)| (*name).to_string()),
    };
    [
        (INDEX, index.to_string()),
        ("time", format!("{seconds:.3}")),
        ("color", color),
        ("text", text.unwrap_or_default().to_string()),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_string(), value))
    .collect()
}

/// **A marker as the form leaves it**: where, called what, in which colour.
#[derive(Debug, Clone, PartialEq)]
pub struct Edited {
    /// The marker's index in the ruler's list.
    pub index: usize,
    /// Its time, in seconds from the start of the axis.
    pub seconds: f64,
    /// Its text, none where it was left empty.
    pub text: Option<String>,
    /// Its colour as `#rrggbb`, none for the one its place gives it.
    pub color: Option<String>,
}

/// **The marker the form holds**, `value` reading its fields; or why a
/// field is not what it can be. The time is seconds (`12.5`), or minutes
/// and seconds (`1:02.5`); a colour is one of [`COLORS`] by name, or one of
/// its own as `#rrggbb`.
///
/// # Errors
/// When the time is not a time from 0, or the colour is none.
pub fn read<'a>(value: impl Fn(&str) -> &'a str) -> Result<Edited, String> {
    let index = value(INDEX)
        .trim()
        .parse::<usize>()
        .map_err(|_| "the form names no marker".to_string())?;
    let time = value("time").trim().replace(',', ".");
    let seconds = time
        .split(':')
        .try_fold(0.0_f64, |at, part| {
            part.trim().parse::<f64>().map(|n| at * 60.0 + n)
        })
        .ok()
        .filter(|s| s.is_finite() && *s >= 0.0)
        .ok_or_else(|| format!("a time is seconds from 0, or minutes:seconds, not {time:?}"))?;
    let named = value("color").trim();
    let color = match COLORS.iter().find(|(name, _)| *name == named) {
        Some((_, hex)) => hex.map(str::to_string),
        None if is_hex(named) => Some(named.to_string()),
        None => return Err(format!("a colour is one of the list, not {named:?}")),
    };
    let text = Some(value("text").trim().to_string()).filter(|t| !t.is_empty());
    Ok(Edited {
        index,
        seconds,
        text,
        color,
    })
}

/// Whether `text` is a colour as `#rrggbb`.
fn is_hex(text: &str) -> bool {
    text.strip_prefix('#')
        .is_some_and(|h| h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_of(values: &BTreeMap<String, String>) -> Result<Edited, String> {
        read(|name| values.get(name).map_or("", String::as_str))
    }

    /// **What it opens holding is what it reads back**: the time to the
    /// millisecond, a colour of the list by its name and one of its own as
    /// it is, the text, and none for an empty one.
    #[test]
    fn a_marker_reads_back_as_it_was_opened() {
        let opened = values(2, 12.5, Some("verse"), Some("#E5484D"));
        assert_eq!(opened["color"], "Red");
        assert_eq!(
            read_of(&opened),
            Ok(Edited {
                index: 2,
                seconds: 12.5,
                text: Some("verse".into()),
                color: Some("#e5484d".into()),
            })
        );
        let own = values(0, 1.0, None, Some("#123456"));
        let read = read_of(&own).unwrap();
        assert_eq!((read.text, read.color), (None, Some("#123456".into())));
        let automatic = values(0, 1.0, None, None);
        assert_eq!(read_of(&automatic).unwrap().color, None);
    }

    /// **A time is seconds or minutes and seconds**, from 0; anything else
    /// is refused with why, as a colour that is none.
    #[test]
    fn a_time_is_seconds_or_minutes_and_seconds() {
        let mut v = values(0, 0.0, None, None);
        v.insert("time".into(), "1:02,5".into());
        assert_eq!(read_of(&v).unwrap().seconds, 62.5);
        v.insert("time".into(), "-1".into());
        assert!(read_of(&v).is_err());
        v.insert("time".into(), "soon".into());
        assert!(read_of(&v).is_err());
        let mut v = values(0, 0.0, None, None);
        v.insert("color".into(), "mauve".into());
        assert!(read_of(&v).is_err());
    }
}
