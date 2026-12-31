//! **The score editor's dialogs**: five forms of the shared mechanism
//! ([`crate::forms`]) -- the page's text, a transformation's parameter, the
//! page's margins and staff, a file's path, and the question a window closed
//! with changes not saved asks.
//!
//! A form's fields are corrected to what the score holds when it opens, and
//! nothing reaches the score until `OK`, which is then **one entry** of the
//! history however many fields changed.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::forms::{self, Spec};

use clausters_notation::{FIELDS, Header, PageSetup};

/// The field of the text form holding the footnotes, one to a line.
pub const NOTES: &str = "notes";

/// **One of the forms.**
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// The page's text: every field of the header, and the footnotes.
    Text,
    /// One number a transformation takes.
    Param(Param),
    /// The page's margins and the staff's height.
    Page,
    /// The path of a file: to open, or to save as.
    File(File),
    /// **Whether to save before closing**: the score has changes its file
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

/// **What a path is asked for.**
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum File {
    /// The file to read into the editor.
    Open,
    /// The file to write the score to, from now on.
    SaveAs,
    /// The file to write the score's render to, as a Standard MIDI File.
    ExportMidi,
    /// The same, as a MIDI 2.0 Clip File.
    ExportClip,
}

impl File {
    /// The format an export writes, as the outcome names it; `None` for what
    /// is no export.
    #[must_use]
    pub fn format(self) -> Option<&'static str> {
        match self {
            File::ExportMidi => Some("smf"),
            File::ExportClip => Some("clip"),
            File::Open | File::SaveAs => None,
        }
    }
}

/// **The transformations that ask for a number.**
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Param {
    /// By how many semitones.
    Transpose,
    /// How many times in all.
    Repeat,
    /// By what factor the values are scaled: `3/2`, `2`.
    Stretch,
    /// A tempo mark: its words, and its speed in quarter notes a minute.
    Tempo,
    /// A direction: words written at a point.
    Direction,
    /// A rehearsal mark: a letter or a number.
    Rehearsal,
    /// A fingering over the note.
    Fingering,
    /// A chord symbol over the note.
    Harmony,
    /// A syllable of the lyrics under the note.
    Lyric,
    /// What a staff is called.
    StaffName,
    /// How far a staff sounds from what it writes.
    Transposition,
    /// The passes an ending is played in.
    Ending,
    /// How many values an item is divided in, and in the time of how many.
    Tuplet,
    /// The meter from a measure on.
    Meter,
    /// The groups the measures are beamed by from one on.
    BeamGroups,
}

impl Param {
    /// What the field is labelled: the name of what it asks.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Param::Transpose => "Semitones",
            Param::Repeat => "Repetitions",
            Param::Stretch => "Factor",
            Param::Tempo => "Tempo",
            Param::Direction | Param::Rehearsal => "Text",
            Param::Fingering => "Finger",
            Param::Harmony => "Chord",
            Param::Lyric => "Syllable",
            Param::StaffName => "Name, abbreviation",
            Param::Transposition => "Semitones",
            Param::Ending => "Passes",
            Param::Tuplet => "Ratio",
            Param::Meter => "Meter",
            Param::BeamGroups => "Groups",
        }
    }

    /// How it is typed, where its name does not say it.
    #[must_use]
    pub fn tip(self) -> Option<&'static str> {
        Some(match self {
            Param::Stretch => "A number or a fraction, as 3/2",
            Param::Tempo => "Words, then the speed",
            Param::Lyric => "After 2: for the second verse",
            Param::StaffName => "The name, a comma and its short form",
            Param::Tuplet => "7, or 7:4 for seven in the time of four",
            Param::BeamGroups => "3+2 or 3+3+2/8; meter for the meter's own, none for no beams",
            _ => return None,
        })
    }

    /// What the field opens holding.
    #[must_use]
    pub fn initial(self) -> &'static str {
        match self {
            Param::Transpose => "2",
            Param::Repeat => "2",
            Param::Stretch => "3/2",
            Param::Tempo => "Allegro 120",
            Param::Direction => "dolce",
            Param::Rehearsal => "A",
            Param::Fingering => "1",
            Param::Harmony => "C",
            Param::Lyric => "",
            Param::StaffName => "",
            Param::Transposition => "-2",
            Param::Ending => "1",
            Param::Tuplet => "7:4",
            Param::Meter => "7/8",
            Param::BeamGroups => "3+2",
        }
    }

    /// **The editor's verb for what was typed**, or why it is not a
    /// parameter.
    ///
    /// # Errors
    /// When the text is not the number the transformation takes.
    pub fn action(self, typed: &str) -> Result<Value, String> {
        let typed = typed.trim();
        match self {
            Param::Transpose => typed
                .parse::<i32>()
                .map(|semitones| json!({"action": "transform", "name": "transpose", "semitones": semitones}))
                .map_err(|_| format!("semitones are a whole number, not {typed:?}")),
            Param::Repeat => typed
                .parse::<u32>()
                .ok()
                .filter(|count| *count >= 1)
                .map(|count| json!({"action": "transform", "name": "repeat", "count": count}))
                .ok_or_else(|| format!("a repetition is counted from 1, not {typed:?}")),
            Param::Stretch => {
                let (n, d) = typed.split_once('/').unwrap_or((typed, "1"));
                match (n.trim().parse::<i64>(), d.trim().parse::<i64>()) {
                    (Ok(n), Ok(d)) if n > 0 && d > 0 => {
                        Ok(json!({"action": "transform", "name": "stretch", "factor": [n, d]}))
                    }
                    _ => Err(format!(
                        "a factor is a positive number or a fraction such as 3/2, not {typed:?}"
                    )),
                }
            }
            // the speed is the number it ends with, the words what is before
            Param::Tempo => {
                let (words, last) = typed.rsplit_once(' ').unwrap_or(("", typed));
                let (text, bpm) = match last.trim_start_matches('=').parse::<f64>() {
                    Ok(bpm) if bpm > 0.0 => (words.trim().trim_end_matches('=').trim(), Some(bpm)),
                    _ => (typed, None),
                };
                Ok(json!({"action": "control", "kind": "tempo", "text": text, "bpm": bpm}))
            }
            Param::Direction => Ok(json!({"action": "control", "kind": "dir", "text": typed})),
            Param::Rehearsal => Ok(json!({"action": "control", "kind": "reh", "text": typed})),
            Param::Fingering => {
                Ok(json!({"action": "mark", "mark": "fingering", "value": typed}))
            }
            Param::Harmony => Ok(json!({"action": "mark", "mark": "harmony", "value": typed})),
            Param::Lyric => {
                let (verse, text) = match typed.split_once(':') {
                    Some((n, text)) if n.trim().parse::<usize>().is_ok() => {
                        (n.trim().parse::<usize>().unwrap_or(1), text.trim())
                    }
                    _ => (1, typed),
                };
                Ok(json!({"action": "lyric", "verse": verse, "text": text}))
            }
            Param::StaffName => {
                let (label, abbr) = typed.split_once(',').unwrap_or((typed, ""));
                Ok(json!({"action": "staff", "label": label.trim(), "abbr": abbr.trim()}))
            }
            Param::Transposition => typed
                .parse::<i32>()
                .map(|semitones| json!({"action": "staff", "transpose": semitones}))
                .map_err(|_| format!("semitones are a whole number, not {typed:?}")),
            Param::Ending => Ok(json!({"action": "ending", "label": typed})),
            Param::Meter => crate::forms::meter(typed)
                .map(|(count, unit)| json!({"action": "meter", "count": count, "unit": unit})),
            // counted in the meter's values, or in those after the slash
            Param::BeamGroups => match typed {
                "meter" => Ok(json!({"action": "beam_groups"})),
                "none" => Ok(json!({"action": "beam_groups", "groups": []})),
                _ => {
                    let count = |text: &str| text.trim().parse::<i64>().ok().filter(|n| *n > 0);
                    let (groups, unit) = match typed.split_once('/') {
                        Some((groups, unit)) => (groups, Some(count(unit))),
                        None => (typed, None),
                    };
                    let groups: Option<Vec<i64>> = groups.split('+').map(count).collect();
                    match (groups, unit) {
                        (Some(groups), None) => {
                            Ok(json!({"action": "beam_groups", "groups": groups}))
                        }
                        (Some(groups), Some(Some(unit))) => {
                            Ok(json!({"action": "beam_groups", "groups": groups, "unit": unit}))
                        }
                        _ => Err(format!(
                            "beam groups are lengths such as 3+2 or 3+3+2/8, meter or none, \
                             not {typed:?}"
                        )),
                    }
                }
            },
            Param::Tuplet => {
                let (num, base) = match typed.split_once(':') {
                    Some((num, base)) => (num, Some(base)),
                    None => (typed, None),
                };
                let count = |text: &str| text.trim().parse::<u32>().ok().filter(|n| *n > 0);
                match (count(num), base.map(count)) {
                    (Some(num), None) => Ok(json!({"action": "tuplet", "count": num})),
                    (Some(num), Some(Some(base))) => {
                        Ok(json!({"action": "tuplet", "count": num, "numbase": base}))
                    }
                    _ => Err(format!(
                        "a tuplet is a number of values, or a proportion such as 7:4, not {typed:?}"
                    )),
                }
            }
        }
    }
}

impl Form {
    /// The form a menu entry's word names (`text`, `page`, `transpose`...).
    #[must_use]
    pub fn named(word: &str) -> Option<Form> {
        Some(match word {
            "text" => Form::Text,
            "page" => Form::Page,
            "export_midi" => Form::File(File::ExportMidi),
            "export_clip" => Form::File(File::ExportClip),
            "close" => Form::Close,
            "transpose" => Form::Param(Param::Transpose),
            "repeat" => Form::Param(Param::Repeat),
            "stretch" => Form::Param(Param::Stretch),
            "tempo" => Form::Param(Param::Tempo),
            "direction" => Form::Param(Param::Direction),
            "rehearsal" => Form::Param(Param::Rehearsal),
            "fingering" => Form::Param(Param::Fingering),
            "harmony" => Form::Param(Param::Harmony),
            "lyric" => Form::Param(Param::Lyric),
            "staff_name" => Form::Param(Param::StaffName),
            "transposition" => Form::Param(Param::Transposition),
            "ending" => Form::Param(Param::Ending),
            "tuplet" => Form::Param(Param::Tuplet),
            "meter" => Form::Param(Param::Meter),
            "beam_groups" => Form::Param(Param::BeamGroups),
            _ => return None,
        })
    }
}

/// The forms the window holds; the parameter's is one form whatever
/// transformation asks, and the file's one whichever way the file goes.
const FORMS: [Form; 9] = [
    Form::Text,
    Form::Param(Param::Transpose),
    Form::Page,
    Form::File(File::SaveAs),
    Form::Close,
    Form::File(File::Open),
    Form::Over,
    Form::Changed,
    Form::Gone,
];

/// The kinds of file a score editor opens, writes and exports
/// ([`crate::kinds`]).
pub use crate::kinds::{ABC, CLIP, MEI, MUSICXML, SCORES, SMF};

/// What the close form asks.
pub const UNSAVED: &str = "The score has changes that are not saved.";

/// How many lines tall the footnotes' field is.
const NOTES_LINES: usize = 4;

impl Spec for Form {
    /// The prefix its widgets are named under.
    fn prefix(self) -> &'static str {
        match self {
            Form::Text => "text",
            Form::Param(_) => "param",
            Form::Page => "page",
            Form::File(File::Open) => "open",
            Form::File(_) => "file",
            Form::Close => "close",
            Form::Over => "over",
            Form::Changed => "changed",
            Form::Gone => "gone",
        }
    }

    /// Its fields, by name, each with what it is labelled.
    fn fields(self) -> Vec<(&'static str, &'static str)> {
        match self {
            Form::Text => vec![
                ("title", "Title"),
                ("subtitle", "Subtitle"),
                ("composer", "Composer"),
                ("lyricist", "Lyricist"),
                ("arranger", "Arranger"),
                ("translator", "Translator"),
                ("copyright", "Copyright"),
                (NOTES, "Footnotes"),
            ],
            Form::Param(param) => vec![("value", param.label())],
            Form::Page => vec![
                ("top", "Top margin (mm)"),
                ("right", "Right margin (mm)"),
                ("bottom", "Bottom margin (mm)"),
                ("left", "Left margin (mm)"),
                ("staff", "Staff height (mm)"),
            ],
            Form::File(_) | Form::Close | Form::Over | Form::Changed | Form::Gone => Vec::new(),
        }
    }

    /// What its dialog is titled; a form that serves several questions is
    /// corrected with the one it is asking when it is shown.
    fn title(self) -> &'static str {
        match self {
            Form::Text => "Page text",
            Form::Param(Param::Transpose) => "Transpose",
            Form::Param(Param::Repeat) => "Repeat",
            Form::Param(Param::Stretch) => "Stretch",
            Form::Param(Param::Tempo) => "Tempo",
            Form::Param(Param::Direction) => "Direction",
            Form::Param(Param::Rehearsal) => "Rehearsal mark",
            Form::Param(Param::Fingering) => "Fingering",
            Form::Param(Param::Harmony) => "Chord symbol",
            Form::Param(Param::Lyric) => "Lyrics",
            Form::Param(Param::StaffName) => "Staff name",
            Form::Param(Param::Transposition) => "Transposition",
            Form::Param(Param::Ending) => "Ending",
            Form::Param(Param::Tuplet) => "Tuplet",
            Form::Param(Param::Meter) => "Meter",
            Form::Param(Param::BeamGroups) => "Beam groups",
            Form::Page => "Page setup",
            Form::File(File::Open) => "Open",
            Form::File(File::SaveAs) => "Save as",
            Form::File(File::ExportMidi) => "Export MIDI",
            Form::File(File::ExportClip) => "Export clip",
            Form::Close => "Close",
            Form::Over => crate::closing::OVER.title,
            Form::Changed => crate::on_disk::CHANGED.title,
            Form::Gone => crate::on_disk::GONE_FILES.title,
        }
    }

    fn label(self) -> Option<&'static str> {
        match self {
            Form::Param(param) => Some(param.label()),
            _ => None,
        }
    }

    fn tip(self, _name: &str) -> Option<&'static str> {
        match self {
            Form::Param(param) => param.tip(),
            _ => None,
        }
    }

    fn question(self) -> Option<(crate::closing::Question<'static>, &'static str)> {
        match self {
            Form::Close => Some((crate::closing::UNSAVED, UNSAVED)),
            Form::Over => Some((crate::closing::OVER, "")),
            Form::Changed => Some((crate::on_disk::CHANGED, "")),
            Form::Gone => Some((crate::on_disk::GONE_FILES, "")),
            _ => None,
        }
    }

    /// **A file is chosen in the host's file dialog**: the score to open,
    /// and where the score or an export of it is written, each among the
    /// files of its kind.
    fn file(self) -> Option<forms::FileRequest> {
        let Form::File(file) = self else {
            return None;
        };
        Some(match file {
            File::Open => forms::FileRequest::open(SCORES, false),
            File::SaveAs => forms::FileRequest::save(&[MEI]),
            File::ExportMidi => forms::FileRequest::save(&[SMF]),
            File::ExportClip => forms::FileRequest::save(&[CLIP]),
        })
    }

    fn accept(self) -> &'static str {
        match self {
            Form::File(File::Open) => "Open",
            Form::File(File::SaveAs) => "Save",
            Form::File(_) => "Export",
            _ => "OK",
        }
    }

    fn field(self, name: &str, widget: &mut serde_json::Map<String, Value>) {
        if name == NOTES {
            widget.insert("multiline".into(), json!(true));
            widget.insert("lines".into(), json!(NOTES_LINES));
        }
    }
}

/// **Every widget of the dialogs, by name**, for a caller to number.
#[must_use]
pub fn names() -> Vec<String> {
    forms::names(&FORMS)
}

/// The forms the window holds, in the order of their pages.
#[must_use]
pub fn forms() -> &'static [Form] {
    &FORMS
}

/// **The window's dialogs**, held whole ([`forms::Dialogs`]).
pub type Dialogs = forms::Dialogs<Form>;

/// **A form that is up**: which, and what its fields hold as they are typed.
pub type Open = forms::Open<Form>;

/// **The text form, holding `header`**: each field its text, and the
/// footnotes one to a line.
#[must_use]
pub fn text_of(header: &Header) -> BTreeMap<String, String> {
    let mut values: BTreeMap<String, String> = FIELDS
        .iter()
        .map(|field| {
            (
                (*field).to_string(),
                header.text(field).unwrap_or_default().to_string(),
            )
        })
        .collect();
    values.insert(NOTES.into(), header.notes.join("\n"));
    values
}

/// **`header` with what the text form holds**: the fields replaced, the
/// footnotes read back one from each line that has text, and where each
/// field sits left as it was.
#[must_use]
pub fn header_from(header: &Header, form: &Open) -> Header {
    let mut out = header.clone();
    for field in FIELDS {
        if let (Some(slot), Some(typed)) = (out.text_mut(field), form.values.get(*field)) {
            *slot = typed.trim().to_string();
        }
    }
    if let Some(notes) = form.values.get(NOTES) {
        out.notes = notes
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect();
    }
    out
}

/// A length in tenths of a millimetre, as millimetres: `127` is `12.7`.
fn millimetres(tenths: u32, per_mm: u32) -> String {
    let (whole, part) = (tenths / per_mm, tenths % per_mm);
    if part == 0 {
        return whole.to_string();
    }
    let width = if per_mm == 100 { 2 } else { 1 };
    let digits = format!("{part:0width$}");
    format!("{whole}.{}", digits.trim_end_matches('0'))
}

/// **The page form, holding `setup`**: the margins and the staff's height, in
/// millimetres.
#[must_use]
pub fn page_of(setup: &PageSetup) -> BTreeMap<String, String> {
    let [top, right, bottom, left] = setup.margins;
    [
        ("top", millimetres(top, 10)),
        ("right", millimetres(right, 10)),
        ("bottom", millimetres(bottom, 10)),
        ("left", millimetres(left, 10)),
        ("staff", millimetres(setup.staff, 100)),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_string(), value))
    .collect()
}

/// **The editor's verb for what the page form holds**, or why a field is not
/// a length.
///
/// # Errors
/// When a field is not a number of millimetres.
pub fn page_action(form: &Open) -> Result<Value, String> {
    let length = |name: &str, per_mm: f64| -> Result<u32, String> {
        let typed = form.value(name).trim().replace(',', ".");
        typed
            .parse::<f64>()
            .ok()
            .filter(|mm| mm.is_finite() && *mm >= 0.0)
            .map(|mm| (mm * per_mm).round() as u32)
            .ok_or_else(|| format!("{name}: a length in millimetres, not {typed:?}"))
    };
    Ok(json!({
        "action": "page",
        "margins": [
            length("top", 10.0)?,
            length("right", 10.0)?,
            length("bottom", 10.0)?,
            length("left", 10.0)?,
        ],
        "staff": length("staff", 100.0)?,
    }))
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_tempo_is_read_as_its_words_and_its_speed() {
        assert_eq!(
            Param::Tempo.action("Allegro 132").unwrap(),
            json!({"action": "control", "kind": "tempo", "text": "Allegro", "bpm": 132.0})
        );
        assert_eq!(Param::Tempo.action("Andante").unwrap()["bpm"], Value::Null);
        assert_eq!(
            Param::Lyric.action("2: la-").unwrap(),
            json!({"action": "lyric", "verse": 2, "text": "la-"})
        );
        assert_eq!(
            Param::StaffName.action("Clarinet in B flat, Cl.").unwrap()["abbr"],
            "Cl."
        );
        assert!(Param::Transposition.action("two").is_err());
    }
    use super::*;

    use crate::forms::{Ids, Said, dialogs, hidden, read};

    fn ids() -> Ids {
        names()
            .into_iter()
            .enumerate()
            .map(|(i, name)| (name, 200 + i as i32))
            .collect()
    }

    #[test]
    fn the_dialogs_are_held_closed() {
        let ids = ids();
        let held = dialogs(&FORMS, &ids).expect("numbered");
        assert_eq!(held.len(), 9, "a dialog each form");
        // the file forms are the host's file dialog, one each prefix
        let files: Vec<&Value> = held.iter().filter(|d| d["type"] == "file_dialog").collect();
        assert_eq!(files.len(), 2, "the open and the file form");
        assert!(files.iter().all(|f| f.get("open").is_none()));
        for (dialog, form) in held.iter().zip(FORMS) {
            if matches!(form, Form::File(_)) {
                continue;
            }
            assert_eq!(dialog["modal"], true);
            assert_eq!(dialog["open"], false, "none is up");
            assert_eq!(dialog["id"], ids[form.prefix()]);
            // a body of a field each and the buttons -- the close form's
            // buttons alone, its question being its description
            let parts = dialog["children"].as_array().unwrap();
            if form.question().is_some() {
                assert_eq!(parts.len(), 1);
                assert!(dialog["description"].is_string());
            } else {
                assert_eq!(parts.len(), 2);
                let fields = parts[0]["children"].as_array().unwrap();
                assert_eq!(fields.len(), form.fields().len());
            }
        }
        // every name is a widget, each under an id of its own
        let text = json!(held).to_string();
        for (name, id) in &ids {
            assert!(text.contains(&format!("\"id\":{id}")), "{name}");
        }
        // and a window that numbered only some has none
        let mut some = ids.clone();
        some.remove("page:staff");
        assert!(dialogs(&FORMS, &some).is_none());
    }

    #[test]
    fn a_form_is_shown_by_correcting_its_fields_and_opening_its_dialog() {
        let ids = ids();
        let open = Open::new(
            Form::Param(Param::Stretch),
            [("value".to_string(), "3/2".to_string())].into(),
        );
        let shown = open.shown(&ids);
        // the field says how this one is typed, since the dialog serves several
        let tip = Param::Stretch.tip().unwrap();
        let field = json!({"value": "3/2", "tip": tip});
        assert!(shown.contains(&(ids["param:value"], field)));
        assert!(shown.contains(&(ids["param:label"], json!({"text": "Factor"}))));
        assert!(shown.contains(&(ids["param"], json!({"title": "Stretch"}))));
        assert_eq!(shown.last(), Some(&(ids["param"], json!({"open": 1}))));
        // the file's form is the host's dialog, asked as the save or an
        // export
        let save = Open::new(
            Form::File(File::SaveAs),
            [("path".to_string(), "a.mei".to_string())].into(),
        );
        let shown = save.shown(&ids);
        let (_, asked) = shown.iter().find(|(w, _)| *w == ids["file"]).unwrap();
        assert_eq!(asked["title"], "Save as");
        assert_eq!(asked["path"], "a.mei");
        assert_eq!(asked["open"], 1);
        assert_eq!(
            hidden(Form::File(File::SaveAs), &ids),
            vec![(ids["file"], json!({"open": 0}))]
        );
    }

    #[test]
    fn a_report_is_read_as_what_the_form_was_told() {
        let form = Form::Text;
        assert_eq!(
            read(form, "text:title", "A title", &[]),
            Some(Said::Field("title".into(), "A title".into()))
        );
        // a field holding the word a button says is still a field
        assert_eq!(
            read(form, "text:title", "click", &[]),
            Some(Said::Field("title".into(), "click".into()))
        );
        assert_eq!(read(form, "text:ok", "click", &[]), Some(Said::Accept));
        assert_eq!(
            read(form, "text:ok", "1", &[]),
            None,
            "a button's value is no command"
        );
        assert_eq!(read(form, "text:cancel", "click", &[]), Some(Said::Cancel));
        assert_eq!(read(form, "text", "cancel", &[]), Some(Said::Cancel));
        assert_eq!(
            read(form, "page:top", "12", &[]),
            None,
            "another form's field"
        );
    }

    #[test]
    fn the_text_form_reads_a_header_and_writes_it_back() {
        let header = Header {
            title: "A title".into(),
            notes: vec!["* one".into(), "** two".into()],
            ..Header::default()
        };
        let mut open = Open::new(Form::Text, text_of(&header));
        assert_eq!(open.value("title"), "A title");
        assert_eq!(open.value(NOTES), "* one\n** two");
        open.values
            .insert("composer".into(), "  A. Composer ".into());
        open.values.insert(NOTES.into(), "* one\n\n".into());
        let written = header_from(&header, &open);
        assert_eq!(written.composer, "A. Composer");
        assert_eq!(written.notes, vec!["* one".to_string()]);
        assert_eq!(written.title, "A title");
    }

    #[test]
    fn a_parameter_is_the_number_its_transformation_takes() {
        assert_eq!(
            Param::Transpose.action(" -3 ").unwrap(),
            json!({"action": "transform", "name": "transpose", "semitones": -3})
        );
        assert_eq!(
            Param::Stretch.action("3/2").unwrap()["factor"],
            json!([3, 2])
        );
        assert_eq!(Param::Stretch.action("2").unwrap()["factor"], json!([2, 1]));
        assert!(Param::Repeat.action("0").is_err());
        assert_eq!(
            Param::Meter.action(" 7 / 8 ").unwrap(),
            json!({"action": "meter", "count": 7, "unit": 8})
        );
        for no in ["7", "7/9", "0/4", "x/4"] {
            assert!(Param::Meter.action(no).is_err(), "{no}");
        }
        for (typed, groups) in [
            ("3+2", json!({"action": "beam_groups", "groups": [3, 2]})),
            (
                "3 + 3 + 2 / 8",
                json!({"action": "beam_groups", "groups": [3, 3, 2], "unit": 8}),
            ),
            ("meter", json!({"action": "beam_groups"})),
            ("none", json!({"action": "beam_groups", "groups": []})),
        ] {
            assert_eq!(Param::BeamGroups.action(typed).unwrap(), groups);
        }
        for no in ["", "3+", "0+2", "3/0", "a"] {
            assert!(Param::BeamGroups.action(no).is_err(), "{no}");
        }
        assert!(Param::Transpose.action("a fifth").is_err());
    }

    #[test]
    fn the_page_form_is_in_millimetres() {
        let setup = PageSetup::default();
        let mut open = Open::new(Form::Page, page_of(&setup));
        assert_eq!(open.value("top"), "12.7");
        assert_eq!(open.value("staff"), "7.2");
        open.values.insert("left".into(), "20".into());
        open.values.insert("staff".into(), "6,5".into());
        let action = page_action(&open).unwrap();
        assert_eq!(action["margins"], json!([127, 127, 127, 200]));
        assert_eq!(action["staff"], 650);
        open.values.insert("top".into(), "wide".into());
        assert!(page_action(&open).is_err());
    }
}
