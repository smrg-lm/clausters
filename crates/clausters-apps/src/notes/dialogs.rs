//! **The notes editor's dialogs**: forms of the shared mechanism
//! ([`crate::forms`]) -- what the page a sequence is written as needs and the
//! sequence does not say, when the notation mode is turned on; the file to
//! open and the path to save as, for a roll that has a file; and the question
//! a window closed with changes not saved asks.
//!
//! The form opens holding what the sequence says and what its page is read
//! with for what it does not, so `OK` with nothing changed shows the page a
//! window with no dialog shows; and nothing is kept until `OK`, which is then
//! **one entry** of the history.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use clausters_document::EventSequence;
use clausters_document::events::counted::Meter;
use clausters_document::events::reading::{TUPLETS, Transcription, parts_of};
use clausters_document::events::{EventsIntent, Format, Polyphony, Writing};

use crate::forms::{self, Spec};

/// **One of the forms.**
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// What the page of a sequence needs and the sequence does not say: the
    /// meter, the key, the shortest value, the tuplets and the writing.
    Notation,
    /// The file to open in this window, chosen in the host's chooser.
    Open,
    /// The path the sequence is written to: as its own kind of file, which is
    /// the window's from then on, or as another, a copy
    /// ([`super::file::saves`]).
    SaveAs(Format),
    /// **Whether to write a copy that leaves something out**: the kind of file
    /// chosen has no place for it. The path is among its values.
    LeftOut,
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
    /// **Whether what is gone from the disk is saved again**
    /// ([`crate::on_disk::GONE_FILES`]), or left as it is.
    Gone,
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
    ("Two voices per staff", Polyphony::Voices, 2),
    ("One voice per staff", Polyphony::Voices, 1),
    ("One voice, with ties", Polyphony::Ties, 1),
];

/// The names of the tuplets a beat may be read as, as [`TUPLETS`] has them.
const TUPLET_NAMES: [&str; TUPLETS.len()] = [
    "None",
    "Triplets",
    "Triplets and quintuplets",
    "Triplets to septuplets",
];

/// **The tuplets `sequence` is read with**, as the form names them: the fewest
/// of its choices that have the ones its page is read with.
fn tuplets_of(sequence: &EventSequence, reading: &Transcription) -> &'static str {
    let odd = |n: i64| n >> n.trailing_zeros();
    let read = reading.tuplets_of(sequence);
    let has = |of: &[i64]| {
        let bases: Vec<i64> = of.iter().map(|n| odd(*n)).collect();
        (read.iter()).all(|n| odd(*n) == 1 || bases.contains(&odd(*n)))
    };
    let at = TUPLETS.iter().position(|of| has(of));
    TUPLET_NAMES[at.unwrap_or(TUPLETS.len() - 1)]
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
            Form::LeftOut => "copy",
            Form::Changed => "changed",
            Form::Gone => "gone",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Form::Notation => "Notation mode",
            Form::Open => "Open",
            Form::SaveAs(_) => "Save as",
            Form::Close => "Close",
            Form::Over => crate::closing::OVER.title,
            Form::LeftOut => crate::closing::LEFT_OUT.title,
            Form::Changed => crate::on_disk::CHANGED.title,
            Form::Gone => crate::on_disk::GONE_FILES.title,
        }
    }

    fn fields(self) -> Vec<(&'static str, &'static str)> {
        match self {
            Form::Notation => vec![
                ("meter", "Meter"),
                ("key", "Key signature"),
                ("division", "Shortest value"),
                ("tuplets", "Tuplets"),
                ("writing", "Polyphony"),
            ],
            Form::Open
            | Form::SaveAs(_)
            | Form::Close
            | Form::Over
            | Form::LeftOut
            | Form::Changed
            | Form::Gone => Vec::new(),
        }
    }

    fn options(self, name: &str) -> Option<&'static [&'static str]> {
        match (self, name) {
            (Form::Notation, "key") => Some(&KEYS),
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
            Form::LeftOut => Some((crate::closing::LEFT_OUT, "")),
            Form::Changed => Some((crate::on_disk::CHANGED, "")),
            Form::Gone => Some((crate::on_disk::GONE_FILES, "")),
            _ => None,
        }
    }

    /// The file to open is chosen in the host's file dialog, one file a
    /// roll reads, and the file to save as in it too, among the kinds it is
    /// written as.
    fn file(self) -> Option<forms::FileRequest> {
        match self {
            Form::Open => Some(forms::FileRequest::open(super::file::OPENS, false)),
            Form::SaveAs(format) => Some(forms::FileRequest::save(super::file::saves(format))),
            Form::Notation
            | Form::Close
            | Form::Over
            | Form::LeftOut
            | Form::Changed
            | Form::Gone => None,
        }
    }

    fn accept(self) -> &'static str {
        match self {
            Form::Open => "Open",
            Form::SaveAs(_) => "Save",
            Form::Notation
            | Form::Close
            | Form::Over
            | Form::LeftOut
            | Form::Changed
            | Form::Gone => "OK",
        }
    }
}

/// The forms the window holds, in the order of their pages.
/// The Save as form stands for every format's: its page is one, and the
/// form up says which format it writes.
const FORMS: [Form; 8] = [
    Form::Notation,
    Form::Open,
    Form::SaveAs(Format::Events),
    Form::Close,
    Form::Over,
    Form::LeftOut,
    Form::Changed,
    Form::Gone,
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

/// **What `sequence` does not say of its page**, by the name of the form's
/// field: nothing, where it is written as one.
fn unsaid(sequence: &EventSequence) -> Vec<&'static str> {
    let reads = |option: &str| (sequence.reading()).is_some_and(|r| r.get(option).is_some());
    let said = |field: &str| match field {
        _ if sequence.format() == Format::Notation => true,
        "meter" => !sequence.meters().is_empty(),
        "key" => sequence.key_said().is_some(),
        // the tuplets go with the value they divide
        "division" | "tuplets" => reads("division"),
        _ => !sequence.parts.is_empty(),
    };
    let fields = Form::Notation.fields();
    (fields.into_iter().map(|(name, _)| name))
        .filter(|name| !said(name))
        .collect()
}

/// **Whether the page of `sequence` needs something it does not say**, which
/// the form asks.
#[must_use]
pub fn asks(sequence: &EventSequence) -> bool {
    !unsaid(sequence).is_empty()
}

/// **The form, holding how `sequence` is read into its `page`**: what it says,
/// shown as known, and the page's own guess for what it does not -- the meter
/// (`4/4`), the key most of its notes are in, the shortest value, the tuplets
/// they lie on, and how its first part writes its polyphony.
#[must_use]
pub fn notation_of(sequence: &EventSequence, page: &EventSequence) -> BTreeMap<String, String> {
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
    let key = sequence.key_said().or_else(|| page.key_said());
    let asked = unsaid(sequence);
    let known: Vec<&str> = (Form::Notation.fields().iter().map(|(name, _)| *name))
        .filter(|name| !asked.contains(name))
        .collect();
    [
        ("meter", meter_of(sequence).unwrap_or_else(|| "4/4".into())),
        ("key", key_name(key.unwrap_or("C")).to_string()),
        ("division", division.to_string()),
        ("tuplets", tuplets_of(sequence, &reading).to_string()),
        ("writing", written.to_string()),
        (forms::KNOWN, known.join(" ")),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_string(), value))
    .collect()
}

/// The key signatures, each with how many signs it has: the tonic of the major
/// key first, which is what the sequence is told.
const KEYS: [&str; 15] = [
    "C, no signs",
    "G, 1 sharp",
    "D, 2 sharps",
    "A, 3 sharps",
    "E, 4 sharps",
    "B, 5 sharps",
    "F#, 6 sharps",
    "C#, 7 sharps",
    "F, 1 flat",
    "Bb, 2 flats",
    "Eb, 3 flats",
    "Ab, 4 flats",
    "Db, 5 flats",
    "Gb, 6 flats",
    "Cb, 7 flats",
];

/// The tonic of the key the form names `name`.
fn tonic(name: &str) -> &str {
    name.split(',').next().unwrap_or(name)
}

/// How the form names the key of `said`.
fn key_name(said: &str) -> &'static str {
    (KEYS.into_iter())
        .find(|name| tonic(name) == said)
        .unwrap_or(KEYS[0])
}

/// The meter `sequence` starts in, as the form writes one.
fn meter_of(sequence: &EventSequence) -> Option<String> {
    let first = sequence.meters().first().copied()?;
    Some(format!("{}/{}", first.count, first.unit))
}

/// **What is said of the page a sequence is written as**, each thing by
/// itself: what is left out is as the sequence has it, or as its page is read.
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct Stated {
    /// Its meter, `"3/4"`.
    pub meter: Option<String>,
    /// Its key, by the tonic of the major key of its signature.
    pub key: Option<String>,
    /// Its shortest value, as the denominator: `16` for a sixteenth.
    pub division: Option<i64>,
    /// The tuplets a beat may be read as ([`Transcription::tuplets`]).
    pub tuplets: Option<Vec<i64>>,
    /// How every part writes its polyphony.
    pub writing: Option<Writing>,
}

impl Stated {
    /// **What the form asked, answered**: the fields it showed as known say
    /// nothing, and neither do tuplets that are the ones the notes are written
    /// on, which are left to the notes.
    #[must_use]
    pub fn of(form: &Open, sequence: &EventSequence) -> Self {
        let asked = |name: &str| form.asks(name).then(|| form.value(name));
        let division = asked("division").map(|chosen| {
            let known = DIVISIONS.iter().find(|(name, _)| *name == chosen);
            known.map_or(16, |(_, d)| *d)
        });
        let tuplets = asked("tuplets").and_then(|chosen| {
            let division = division.unwrap_or(16);
            let at = TUPLET_NAMES.iter().position(|name| *name == chosen);
            let tuplets = at.map_or(Vec::new(), |at| parts_of(TUPLETS[at], division));
            let read = Transcription {
                division,
                tuplets: None,
                ..Transcription::of(sequence)
            };
            (tuplets.is_empty() || tuplets != read.tuplets_of(sequence)).then_some(tuplets)
        });
        Stated {
            meter: asked("meter").map(str::to_string),
            key: asked("key").map(|name| tonic(name).to_string()),
            division,
            tuplets,
            writing: asked("writing").map(|chosen| {
                let of = WRITINGS.iter().find(|(name, ..)| *name == chosen);
                let (polyphony, voices_per_staff) =
                    of.map_or((Polyphony::Voices, 2), |(_, p, v)| (*p, *v));
                Writing {
                    polyphony,
                    voices_per_staff,
                }
            }),
        }
    }

    /// **`sequence` saying it.**
    ///
    /// # Errors
    /// When the meter is not written as `3/4`, the key is none, or the
    /// sequence is a page, whose meters are its own.
    pub fn over(&self, sequence: &EventSequence) -> Result<EventSequence, String> {
        let mut out = sequence.clone();
        let mut reading = (sequence.reading())
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let was = reading.clone();
        if let Some(key) = &self.key {
            if !KEYS.iter().any(|name| tonic(name) == key) {
                return Err(format!(
                    "a key is the tonic of its major key, as Bb, not {key:?}"
                ));
            }
            reading.insert("key".into(), json!(key));
        }
        if let Some(division) = self.division {
            reading.insert("division".into(), json!(division));
        }
        if let Some(tuplets) = &self.tuplets {
            reading.insert("tuplets".into(), json!(tuplets));
        }
        if reading != was {
            out.edit(EventsIntent::SetReading {
                reading: Some(Value::Object(reading)),
            })?;
        }
        if let Some(meter) = &self.meter {
            let (count, unit) = crate::forms::meter(meter)?;
            let whole = |n: i64| u32::try_from(n).map_err(|e| e.to_string());
            let meters = vec![Meter {
                measure: 0,
                count: whole(count)?,
                unit: whole(unit)?,
            }];
            out.edit(EventsIntent::SetMeters { meters })?;
        }
        if let Some(writing) = self.writing {
            // the staves its page has are its parts' from now on
            let mut parts = out.notated(None, None, None)?.parts_read();
            for part in &mut parts {
                part.writing = writing;
            }
            out.edit(EventsIntent::SetParts { parts })?;
        }
        Ok(out)
    }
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
        let held = notation_of(&plain, &plain);
        assert_eq!(
            (held["meter"].as_str(), held["key"].as_str()),
            ("4/4", KEYS[0])
        );
        assert_eq!(held[forms::KNOWN], "", "nothing is said");
        assert_eq!(held["division"], "Sixteenth");
        assert_eq!(held["writing"], "Two voices per staff");
        let mut stated = EventSequence::default();
        stated
            .edit(clausters_document::events::EventsIntent::SetReading {
                reading: Some(json!({"meter": "3/4", "division": 8})),
            })
            .unwrap();
        let held = notation_of(&stated, &plain);
        assert_eq!(
            (held["meter"].as_str(), held["division"].as_str()),
            ("3/4", "Eighth")
        );
        assert_eq!(held[forms::KNOWN], "meter division tuplets");
        assert!(asks(&stated));
    }

    /// **The meters a sequence has are known**, shown and not asked, and stay
    /// as they are; the ones asked are the sequence's once answered.
    #[test]
    #[cfg(feature = "notation")]
    fn what_the_sequence_says_is_not_asked_again() {
        let mut sequence = EventSequence::default();
        sequence.read_midi_meters(4, &[(0, 3, 4), (24, 7, 8)]);
        let page = sequence.notated(None, None, None).unwrap();
        let mut d = dialogs();
        d.open(Form::Notation, notation_of(&sequence, &page));
        let open = d.up().unwrap();
        assert!(!open.asks("meter") && open.asks("key"));
        assert_eq!(open.value("meter"), "3/4");
        let said = Stated::of(open, &sequence);
        assert_eq!(
            (said.meter.as_ref(), said.key.as_deref()),
            (None, Some("C"))
        );
        let kept = said.over(&sequence).unwrap();
        assert_eq!(kept.meters(), sequence.meters());
        assert!(!asks(&kept), "{:?}", unsaid(&kept));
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
            notation_of(&sequence, &sequence)["tuplets"].clone()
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

    /// **The form leaves to the notes the tuplets they are written on**, and
    /// states the ones chosen otherwise.
    #[test]
    fn the_form_states_the_tuplets_the_notes_do_not_say() {
        let events = [0.0, 1.0 / 3.0, 2.0 / 3.0].map(|at| {
            clausters_document::events::Event::new(at, json!({"midinote": 60, "dur": 0.3}))
        });
        let sequence = EventSequence::new(events.to_vec());
        let mut d = dialogs();
        d.open(Form::Notation, notation_of(&sequence, &sequence));
        assert_eq!(Stated::of(d.up().unwrap(), &sequence).tuplets, None);
        for (choice, stated) in [("0", vec![]), ("2", vec![3, 5, 6])] {
            d.read("notation:tuplets", choice, &[]);
            let said = Stated::of(d.up().unwrap(), &sequence);
            assert_eq!(said.tuplets, Some(stated));
        }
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
        let plain = EventSequence::default();
        let shown = d.open(Form::Notation, notation_of(&plain, &plain));
        let division = json!({"index": 2, "enabled": true});
        assert!(shown.contains(&(d.ids["notation:division"], division)));
        assert_eq!(
            d.read("notation:writing", "2.0", &[]),
            Some(Said::Field("writing".into(), "One voice, with ties".into()))
        );
        assert_eq!(d.read("notation:writing", "9", &[]), None);
        d.read("notation:meter", "6/8", &[]);
        d.read("notation:key", "9", &[]);
        let said = Stated::of(d.up().unwrap(), &plain);
        assert_eq!(said.meter.as_deref(), Some("6/8"));
        assert_eq!(said.key.as_deref(), Some("Bb"));
        assert_eq!((said.division, said.tuplets), (Some(16), Some(vec![])));
        let writing = said.writing.unwrap();
        assert_eq!(
            (writing.polyphony, writing.voices_per_staff),
            (Polyphony::Ties, 1)
        );
        d.read("notation:tuplets", "1", &[]);
        let said = Stated::of(d.up().unwrap(), &plain);
        assert_eq!(said.tuplets, Some(vec![3, 6]));
        for typed in ["six", "3/5"] {
            d.read("notation:meter", typed, &[]);
            assert!(Stated::of(d.up().unwrap(), &plain).over(&plain).is_err());
        }
    }
}
