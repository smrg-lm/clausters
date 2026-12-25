//! **The notes editor's dialogs**: forms of the shared mechanism
//! ([`crate::forms`]) -- how a sequence written as no notation is read into a
//! page, when a copy of it is converted into one; the file to open and the
//! path to save as, for a roll that has a file; and the question a window
//! closed with changes not saved asks.
//!
//! The form opens holding the reading the sequence stores
//! (`notation.reading`) and the writing its first part says, so `OK` with
//! nothing changed is the conversion a window with no dialog makes; and
//! nothing is converted until `OK`, which is then **one entry** of the
//! history.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use clausters_document::EventSequence;
use clausters_document::events::reading::Transcription;
use clausters_document::events::{Format, Polyphony, Writing};

use crate::forms::{self, Spec};

/// **One of the forms.**
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// The meter, the shortest value, the tuplets and the writing a sequence is read
    /// into a page with.
    Notation,
    /// The file to open in this window, chosen in the host's chooser.
    Open,
    /// The path the sequence is written to, from now on, as the file of its
    /// format: the one kind the form saves.
    SaveAs(Format),
    /// **Whether to save before closing**: the sequence has changes its file
    /// does not hold. `OK` is Save, and a third button closes without.
    Close,
    /// **Whether to save over a file that would lose something by it**
    /// ([`crate::on_disk`]): another name, or over it all the same.
    Over,
    /// **Which to keep of a file another program changed while the window
    /// had unsaved work in it** ([`crate::on_disk::CHANGED`]): the file read
    /// again, or this window's under another name.
    Changed,
}

/// What the close form asks.
pub const UNSAVED: &str = "The sequence has changes that are not saved.";

/// The shortest values an onset lands on, each with the denominator it is
/// written with.
const DIVISIONS: [(&str, i64); 4] = [
    ("Quarter", 4),
    ("Eighth", 8),
    ("Sixteenth", 16),
    ("Thirty-second", 32),
];

/// How the polyphony is written, each with the writing every part takes.
const WRITINGS: [(&str, Polyphony, u8); 3] = [
    ("Two voices a staff", Polyphony::Voices, 2),
    ("One voice a staff", Polyphony::Voices, 1),
    ("One voice, with ties", Polyphony::Ties, 1),
];

/// The tuplets a beat may be read as, each with how many notes they are of.
const TUPLETS: [(&str, &[i64]); 4] = [
    ("None", &[]),
    ("Triplets", &[3]),
    ("Triplets and quintuplets", &[3, 5]),
    ("Triplets to septuplets", &[3, 5, 6, 7]),
];

const TUPLET_NAMES: [&str; 4] = [TUPLETS[0].0, TUPLETS[1].0, TUPLETS[2].0, TUPLETS[3].0];

/// **The parts a beat is divided in by tuplets of `of` notes**, down to the
/// ones written in the shortest value: triplets with a sixteenth are three
/// eighths to a beat, and six sixteenths.
fn parts_of(of: &[i64], division: i64) -> Vec<i64> {
    let mut parts: Vec<i64> = Vec::new();
    for &n in of {
        let mut p = n;
        // a beat is a quarter, and what divides it in `p` is written as the
        // plain value that divides it in the power of two under `p`
        while p == n || 4 * (1 << p.ilog2()) <= division {
            parts.push(p);
            p *= 2;
        }
    }
    parts.sort_unstable();
    parts.dedup();
    parts
}

/// **The tuplets `sequence` would be read with**: the ones its reading
/// states, else the fewest that hold every note where it starts, and none
/// where no choice does, as in what was played by hand.
fn tuplets_of(sequence: &EventSequence, reading: &Transcription) -> &'static str {
    let stated = sequence
        .reading()
        .is_some_and(|r| r.get("tuplets").is_some());
    let holds = |of: &[i64]| {
        let parts = parts_of(of, reading.division);
        if stated {
            let odd = |n: i64| n >> n.trailing_zeros();
            let bases: Vec<i64> = parts.iter().map(|p| odd(*p)).collect();
            let mut asked = reading.tuplets.iter().filter(|n| **n > 1);
            return asked.all(|n| odd(*n) == 1 || bases.contains(&odd(*n)));
        }
        let with = Transcription {
            tuplets: parts,
            ..reading.clone()
        };
        with.places(sequence)
    };
    let last = if stated { TUPLETS.len() - 1 } else { 0 };
    TUPLETS
        .iter()
        .find(|(_, of)| holds(of))
        .map_or(TUPLETS[last].0, |(name, _)| *name)
}

const DIVISION_NAMES: [&str; 4] = [
    DIVISIONS[0].0,
    DIVISIONS[1].0,
    DIVISIONS[2].0,
    DIVISIONS[3].0,
];

const WRITING_NAMES: [&str; 3] = [WRITINGS[0].0, WRITINGS[1].0, WRITINGS[2].0];

impl Spec for Form {
    fn prefix(self) -> &'static str {
        match self {
            Form::Notation => "notation",
            Form::Open => "open",
            Form::SaveAs(_) => "file",
            Form::Close => "close",
            Form::Over => "over",
            Form::Changed => "changed",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Form::Notation => "Write as notation",
            Form::Open => "Open",
            Form::SaveAs(_) => "Save as",
            Form::Close => "Close",
            Form::Over => crate::closing::OVER.title,
            Form::Changed => crate::on_disk::CHANGED.title,
        }
    }

    fn fields(self) -> Vec<(&'static str, &'static str)> {
        match self {
            Form::Notation => vec![
                ("meter", "Meter"),
                ("division", "Shortest value"),
                ("tuplets", "Tuplets"),
                ("writing", "Polyphony"),
            ],
            Form::Open | Form::SaveAs(_) | Form::Close | Form::Over | Form::Changed => Vec::new(),
        }
    }

    fn options(self, name: &str) -> Option<&'static [&'static str]> {
        match (self, name) {
            (Form::Notation, "division") => Some(&DIVISION_NAMES),
            (Form::Notation, "tuplets") => Some(&TUPLET_NAMES),
            (Form::Notation, "writing") => Some(&WRITING_NAMES),
            _ => None,
        }
    }

    fn question(self) -> Option<(crate::closing::Question<'static>, &'static str)> {
        match self {
            Form::Close => Some((crate::closing::UNSAVED, UNSAVED)),
            Form::Over => Some((crate::closing::OVER, "")),
            Form::Changed => Some((crate::on_disk::CHANGED, "")),
            _ => None,
        }
    }

    /// The file to open is chosen in the host's file dialog, one file a
    /// roll reads, and the file to save as in it too, as the one kind its
    /// format is written as.
    fn file(self) -> Option<forms::FileRequest> {
        match self {
            Form::Open => Some(forms::FileRequest::open(super::file::OPENS, false)),
            Form::SaveAs(format) => Some(forms::FileRequest::save(super::file::written(format))),
            Form::Notation | Form::Close | Form::Over | Form::Changed => None,
        }
    }

    fn accept(self) -> &'static str {
        match self {
            Form::Open => "Open",
            Form::SaveAs(_) => "Save",
            Form::Notation | Form::Close | Form::Over | Form::Changed => "OK",
        }
    }
}

/// The forms the window holds, in the order of their pages.
/// The Save as form stands for every format's: its page is one, and the
/// form up says which format it writes.
const FORMS: [Form; 6] = [
    Form::Notation,
    Form::Open,
    Form::SaveAs(Format::Events),
    Form::Close,
    Form::Over,
    Form::Changed,
];

/// **Every widget of the dialog, by name**, for a caller to number.
#[must_use]
pub fn names() -> Vec<String> {
    forms::names(&FORMS)
}

/// The forms the window holds.
#[must_use]
pub fn forms() -> &'static [Form] {
    &FORMS
}

/// **The window's dialogs**, held whole ([`forms::Dialogs`]).
pub type Dialogs = forms::Dialogs<Form>;

/// **A form that is up**: which, and what its fields hold as they are typed.
pub type Open = forms::Open<Form>;

/// **The form, holding what `sequence` would be read with**: the meter its
/// reading states (`4/4` where it states none), its shortest value, the
/// tuplets it states or its notes lie on, and how its first part writes its
/// polyphony.
#[must_use]
pub fn notation_of(sequence: &EventSequence) -> BTreeMap<String, String> {
    let reading = Transcription::of(sequence);
    let division = DIVISIONS
        .iter()
        .find(|(_, d)| *d == reading.division)
        .map_or(DIVISIONS[2].0, |(name, _)| *name);
    let writing = sequence
        .parts_read()
        .first()
        .map(|part| part.writing)
        .unwrap_or_default();
    let written = WRITINGS
        .iter()
        .find(|(_, polyphony, per)| {
            *polyphony == writing.polyphony
                && (*polyphony == Polyphony::Ties || *per == writing.voices_per_staff)
        })
        .map_or(WRITINGS[0].0, |(name, ..)| *name);
    [
        ("meter", meter_of(sequence).unwrap_or_else(|| "4/4".into())),
        ("division", division.to_string()),
        ("tuplets", tuplets_of(sequence, &reading).to_string()),
        ("writing", written.to_string()),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_string(), value))
    .collect()
}

/// The meter `sequence` starts in, as the form writes one.
fn meter_of(sequence: &EventSequence) -> Option<String> {
    let first = sequence.meters().first().copied()?;
    Some(format!("{}/{}", first.count, first.unit))
}

/// **The reading and the writing the form holds**, as the conversion of
/// `sequence` takes them, or why the meter is not one. A meter left as the
/// sequence's own names none, so the page is counted by every meter it has.
///
/// # Errors
/// When the meter is not written as `3/4`.
pub fn conversion(form: &Open, sequence: &EventSequence) -> Result<(Value, Writing), String> {
    let typed = form.value("meter").trim();
    let meter = typed
        .split_once('/')
        .and_then(|(n, d)| Some((n.trim().parse::<i64>().ok()?, d.trim().parse::<i64>().ok()?)))
        .filter(|(count, unit)| *count > 0 && *unit > 0 && (*unit as u64).is_power_of_two())
        .ok_or_else(|| format!("a meter is written as 3/4, not {typed:?}"))?;
    let division = DIVISIONS
        .iter()
        .find(|(name, _)| *name == form.value("division"))
        .map_or(16, |(_, d)| *d);
    let tuplets = TUPLETS
        .iter()
        .find(|(name, _)| *name == form.value("tuplets"))
        .map_or(Vec::new(), |(_, of)| parts_of(of, division));
    let (polyphony, voices_per_staff) = WRITINGS
        .iter()
        .find(|(name, ..)| *name == form.value("writing"))
        .map_or((Polyphony::Voices, 2), |(_, p, v)| (*p, *v));
    let mut reading = json!({"division": division, "tuplets": tuplets});
    let meter = format!("{}/{}", meter.0, meter.1);
    let grid = (sequence.notation.as_ref()).and_then(|n| n.pointer("/grid/meters"));
    if grid.is_none() || meter_of(sequence).as_ref() != Some(&meter) {
        reading["meter"] = json!(meter);
    }
    Ok((
        reading,
        Writing {
            polyphony,
            voices_per_staff,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::forms::{Said, dialogs as held};

    fn dialogs() -> Dialogs {
        let mut d = Dialogs::default();
        d.ids = names()
            .into_iter()
            .enumerate()
            .map(|(i, name)| (name, 300 + i as i32))
            .collect();
        d
    }

    fn find(tree: &Value, id: i32) -> Option<&Value> {
        if tree["id"] == id {
            return Some(tree);
        }
        tree["children"]
            .as_array()?
            .iter()
            .find_map(|child| find(child, id))
    }

    #[test]
    fn the_form_opens_holding_what_the_sequence_would_be_read_with() {
        let plain = EventSequence::default();
        let held = notation_of(&plain);
        assert_eq!(held["meter"], "4/4");
        assert_eq!(held["division"], "Sixteenth");
        assert_eq!(held["writing"], "Two voices a staff");
        let mut stated = EventSequence::default();
        stated
            .edit(clausters_document::events::EventsIntent::SetReading {
                reading: Some(json!({"meter": "3/4", "division": 8})),
            })
            .unwrap();
        let held = notation_of(&stated);
        assert_eq!(
            (held["meter"].as_str(), held["division"].as_str()),
            ("3/4", "Eighth")
        );
    }

    /// **The form opens on the meter the roll is counted by**, and accepted as
    /// it opened it names none, so every meter of the sequence stays; another
    /// one typed is the page's.
    #[test]
    #[cfg(feature = "notation")]
    fn the_form_keeps_the_meters_it_opens_on() {
        let mut sequence = EventSequence::default();
        sequence.read_midi_meters(4, &[(0, 3, 4), (24, 7, 8)]);
        let mut d = dialogs();
        d.open(Form::Notation, notation_of(&sequence));
        let open = d.up().unwrap();
        assert_eq!(open.value("meter"), "3/4");
        let (reading, writing) = conversion(open, &sequence).unwrap();
        assert!(reading.get("meter").is_none(), "{reading}");
        let page = sequence.notated(Some(reading), Some(writing), None);
        assert_eq!(page.unwrap().meters(), sequence.meters());
        let mut typed = open.clone();
        typed.values.insert("meter".into(), "4/4".into());
        let (reading, _) = conversion(&typed, &sequence).unwrap();
        assert_eq!(reading["meter"], "4/4");
    }

    /// **The form offers the tuplets the notes were written on**: a grid's, the
    /// ones a reading states, and none for what a hand played.
    #[test]
    fn the_form_offers_the_tuplets_the_notes_lie_on() {
        let offered = |at: &[f64], reading: Value| {
            let events = at.iter().map(|at| {
                clausters_document::events::Event::new(*at, json!({"midinote": 60, "dur": 0.1}))
            });
            let mut sequence = EventSequence::new(events.collect());
            sequence
                .edit(clausters_document::events::EventsIntent::SetReading {
                    reading: Some(reading),
                })
                .unwrap();
            notation_of(&sequence)["tuplets"].clone()
        };
        let plain = json!({});
        assert_eq!(offered(&[0.0, 0.25, 1.5], plain.clone()), "None");
        // eighth triplets, rounded to a file's ticks, and sixteenth ones
        assert_eq!(
            offered(&[0.0, 0.3333, 0.6667, 1.25], plain.clone()),
            "Triplets"
        );
        assert_eq!(offered(&[0.0, 1.0 / 6.0, 0.5], plain.clone()), "Triplets");
        let fifths = [0.0, 0.2, 1.0 / 3.0];
        assert_eq!(offered(&fifths, plain.clone()), "Triplets and quintuplets");
        // played by hand: nothing is taken for a tuplet
        assert_eq!(offered(&[0.013, 0.34, 0.69, 1.02], plain), "None");
        assert_eq!(offered(&[0.0, 0.5], json!({"tuplets": [6]})), "Triplets");
        assert_eq!(offered(&[1.0 / 3.0], json!({"tuplets": []})), "None");
    }

    /// The parts go down to the shortest value and never under it.
    #[test]
    fn a_tuplet_is_read_down_to_the_shortest_value() {
        assert_eq!(parts_of(&[3], 4), [3]);
        assert_eq!(parts_of(&[3], 8), [3]);
        assert_eq!(parts_of(&[3], 32), [3, 6, 12]);
        assert_eq!(parts_of(&[3, 5, 6, 7], 16), [3, 5, 6, 7]);
    }

    #[test]
    fn the_choices_are_the_host_s_choice_and_report_the_option_chosen() {
        let mut d = dialogs();
        let tree = json!({"children": held(&FORMS, &d.ids).unwrap()});
        let division = find(&tree, d.ids["notation:division"]).unwrap();
        assert_eq!(division["type"], "choice");
        assert_eq!(division["options"], json!(DIVISION_NAMES));
        assert_eq!(
            find(&tree, d.ids["notation:meter"]).unwrap()["type"],
            "text"
        );
        let shown = d.open(Form::Notation, notation_of(&EventSequence::default()));
        assert!(shown.contains(&(d.ids["notation:division"], json!({"index": 2}))));
        assert_eq!(
            d.read("notation:writing", "2.0", &[]),
            Some(Said::Field("writing".into(), "One voice, with ties".into()))
        );
        assert_eq!(d.read("notation:writing", "9", &[]), None);
        d.read("notation:meter", "6/8", &[]);
        let (reading, writing) = conversion(d.up().unwrap(), &EventSequence::default()).unwrap();
        assert_eq!(
            reading,
            json!({"meter": "6/8", "division": 16, "tuplets": []})
        );
        d.read("notation:tuplets", "1", &[]);
        let (reading, _) = conversion(d.up().unwrap(), &EventSequence::default()).unwrap();
        assert_eq!(reading["tuplets"], json!([3, 6]));
        assert_eq!(
            (writing.polyphony, writing.voices_per_staff),
            (Polyphony::Ties, 1)
        );
        d.read("notation:meter", "six", &[]);
        assert!(conversion(d.up().unwrap(), &EventSequence::default()).is_err());
        d.read("notation:meter", "3/5", &[]);
        assert!(conversion(d.up().unwrap(), &EventSequence::default()).is_err());
    }
}
