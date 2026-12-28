//! **The roll's file**: a sequence written in its format, and read from one.
//!
//! **A sequence has a file of its own**, since no file of the field says which
//! def a note plays and every key it gives it, nor how a note was played beside
//! how it is written: the envelope every application's file is
//! ([`DocumentFile`]), belonging to [`APPLICATION`], with the sequence in its
//! contents. A roll over MIDI has a MIDI file: a Standard MIDI File for MIDI
//! 1.0 and MPE, a MIDI 2.0 Clip File for MIDI 2.0.
//!
//! **Every other kind is a copy written of it** ([`write_as`]), by what its
//! path's extension says, with what that kind has no place for left out
//! ([`left_out`]): the page as MEI, the performance as MIDI, the whole as a
//! sequence. The window goes on editing its own.
//!
//! A file is read back by what it is, whatever its name: a MIDI file by its
//! header, a sequence's own by being JSON, and any other as a score, through
//! the engraver the application holds ([`ScoreReader`]), since this crate links
//! none.

use std::sync::Arc;

use clausters_core::formats::bundle::write::canonical;
use clausters_document::events::{Format, MidiSpec};
use clausters_document::file::DocumentFile;
use clausters_document::{Document, EventSequence};

use crate::forms::FileType;

/// **A score's text read as the sequence it plays as**: the engraver the
/// application holds (MEI, MusicXML, ABC -- whatever it reads), handed in as
/// a mark's outlines are ([`super::OutlineSource`]).
pub type ScoreReader = Arc<dyn Fn(&str) -> Result<Reading, String> + Send + Sync>;

/// **A file read as a sequence.**
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub sequence: EventSequence,
    /// What the file says that the sequence does not, a clause each: what an
    /// engraver leaves out as it converts a score of another format.
    pub unread: Vec<String>,
}

impl From<EventSequence> for Reading {
    /// One read whole.
    fn from(sequence: EventSequence) -> Self {
        Self {
            sequence,
            unread: Vec::new(),
        }
    }
}

/// **The engraver's reading, where the application holds one**, kept by a
/// roll that reads its own files.
#[derive(Clone, Default)]
pub struct Scores(pub Option<ScoreReader>);

impl std::fmt::Debug for Scores {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Scores").field(&self.0.is_some()).finish()
    }
}

/// The ticks per beat a MIDI file is written at: what a client's `to_clip`
/// and `to_smf` write at.
const PPQ: u16 = 480;

/// The kinds of file a roll opens, and the ones it writes
/// ([`crate::kinds`]).
pub use crate::kinds::ROLLS as OPENS;
use crate::kinds::{CLIP, EVENTS, MEI, SMF, is_of};

/// **The application a sequence's own file belongs to**, as its metadata names
/// it.
pub const APPLICATION: &str = "notes";

/// The key the sequence is under in its file's contents.
const SEQUENCE: &str = "sequence";

/// **The kind of file a sequence of `format` is saved as**: the one its
/// format is written in ([`extension`]).
#[must_use]
pub fn written(format: Format) -> &'static [FileType] {
    match format {
        Format::Midi(MidiSpec::Midi2) => &[CLIP],
        Format::Midi(_) => &[SMF],
        Format::Notation | Format::Events => &[EVENTS],
    }
}

/// **The kinds of file a roll of `format` is saved as**: its own first
/// ([`written`]), and the ones a copy of it is written in.
#[must_use]
pub fn saves(format: Format) -> &'static [FileType] {
    match format {
        Format::Midi(MidiSpec::Midi2) => crate::kinds::CLIP_SAVES,
        Format::Midi(_) => crate::kinds::SMF_SAVES,
        Format::Notation | Format::Events => crate::kinds::SEQUENCE_SAVES,
    }
}

/// **Whether a sequence of `format` written at `path` is a copy** in another
/// kind of file than its own.
#[must_use]
pub fn is_copy(format: Format, path: &str) -> bool {
    !is_of(path, written(format)) && is_of(path, saves(format))
}

/// **The extension a file of `format` is written with.**
#[must_use]
pub fn extension(format: Format) -> &'static str {
    match format {
        Format::Midi(MidiSpec::Midi2) => "midi2",
        Format::Midi(_) => "mid",
        Format::Notation | Format::Events => "clseq",
    }
}

/// **Whether a file's first bytes are a MIDI file's**: a Standard MIDI
/// File's `MThd` or a Clip File's `SMF2CLIP`.
#[must_use]
pub fn is_midi(head: &[u8]) -> bool {
    head.starts_with(b"MThd") || head.starts_with(b"SMF2CLIP")
}

/// **Whether a file's first bytes say it holds a sequence** that needs no
/// engraver: a MIDI file's, or a JSON document's, which only its whole says
/// whose it is. A score is told by being read.
#[must_use]
pub fn is_sequence(head: &[u8]) -> bool {
    is_midi(head) || head.trim_ascii_start().starts_with(b"{")
}

/// **The sequence a file's bytes hold**: a Standard MIDI File (`MThd`) or a
/// MIDI 2.0 Clip File (`SMF2CLIP`) by its header, read as a client's
/// `from_smf` and `from_clip` read one, a sequence's own file by being JSON,
/// and any other file as a score through `scores`.
///
/// # Errors
/// When the bytes are no file of these, another application's file, or a score
/// with no engraver to read it.
pub fn read(bytes: &[u8], scores: Option<&ScoreReader>) -> Result<Reading, String> {
    match held(bytes)? {
        Some(sequence) => Ok(sequence.into()),
        None => {
            let text = std::str::from_utf8(bytes).map_err(|_| "neither a MIDI file nor a score")?;
            let scores = scores.ok_or(
                "not a MIDI file, and this application holds no engraver, so it reads no score",
            )?;
            scores(text)
        }
    }
}

/// The sequence of a file that needs no engraver, read whole; `None` for one
/// that is not of these.
fn held(bytes: &[u8]) -> Result<Option<EventSequence>, String> {
    if bytes.starts_with(b"SMF2CLIP") {
        let read = clausters_midi::read_clip(bytes)?;
        return EventSequence::from_ump(read.ppq, &read.events).map(Some);
    }
    if bytes.starts_with(b"MThd") {
        let read = clausters_midi::read_smf(bytes)?;
        let tempo: Vec<(u32, u32)> = read.tempo.iter().map(|m| (m.tick, m.micros)).collect();
        let mut sequence = EventSequence::from_midi(read.ppq, &read.events, &tempo)?;
        sequence.read_midi_markers(read.ppq, &read.marks.markers);
        sequence.read_midi_meters(read.ppq, &meters_of(&read));
        sequence.read_midi_key(read.marks.key.map(i32::from));
        return Ok(Some(sequence));
    }
    if is_sequence(bytes) {
        return read_own(bytes).map(Some);
    }
    Ok(None)
}

/// A file's meters as a sequence reads them.
pub(crate) fn meters_of(read: &clausters_midi::ReadSmf) -> Vec<(u32, u32, u32)> {
    (read.marks.meters.iter())
        .map(|m| (m.tick, m.count.into(), m.unit.into()))
        .collect()
}

/// What `sequence` marks along a file of `ppq` ticks a beat: its markers, its
/// meters and its key. One of more beats to a bar than a file counts is left out.
fn marks_of(sequence: &EventSequence, ppq: u16) -> clausters_midi::Marks {
    clausters_midi::Marks {
        markers: sequence.midi_markers(ppq),
        meters: (sequence.midi_meters(ppq).into_iter())
            .filter_map(|(tick, count, unit)| {
                Some(clausters_midi::MeterMark {
                    tick,
                    count: count.try_into().ok()?,
                    unit: unit.try_into().ok()?,
                })
            })
            .collect(),
        key: sequence.midi_key().and_then(|n| n.try_into().ok()),
    }
}

/// The spec a Standard MIDI File says `sequence` in: its own, or MPE where
/// that is what says its notes' curves.
fn smf_spec(sequence: &EventSequence) -> MidiSpec {
    let zone = |spec: &MidiSpec| matches!(spec, MidiSpec::Mpe { .. });
    match sequence.format() {
        Format::Midi(spec @ (MidiSpec::Midi1 | MidiSpec::Mpe { .. })) => spec,
        _ => (sequence.midi_fit().filter(zone)).unwrap_or(MidiSpec::Midi1),
    }
}

/// **`sequence` as the kind of file `path` names**, by its extension, a copy
/// where that is not its own ([`is_copy`]); a name of no kind here is its own
/// file's.
///
/// # Errors
/// When the sequence cannot be written: as MEI, always in a build without the
/// notation layer.
pub fn write_as(sequence: &EventSequence, path: &str) -> Result<Vec<u8>, String> {
    if !is_copy(sequence.format(), path) {
        return write(sequence);
    }
    if is_of(path, &[MEI]) {
        page(sequence)
    } else if is_of(path, &[CLIP]) {
        Ok(midi_file(&sequence.said_in_midi(MidiSpec::Midi2), true))
    } else if is_of(path, &[SMF]) {
        Ok(midi_file(&sequence.said_in_midi(smf_spec(sequence)), false))
    } else {
        // the sequence a conversion of the MIDI makes
        own_file(&sequence.as_events())
    }
}

/// **What the file at `path` leaves out of `sequence`** ([`write_as`]), a
/// clause each: nothing, for its own.
///
/// # Errors
/// As [`write_as`].
pub fn left_out(sequence: &EventSequence, path: &str) -> Result<Vec<String>, String> {
    if !is_copy(sequence.format(), path) {
        return Ok(Vec::new());
    }
    if is_of(path, &[MEI]) {
        return left_out_on_a_page(sequence);
    }
    Ok(if is_of(path, &[CLIP]) {
        let mut out = sequence.left_out_in_midi(MidiSpec::Midi2);
        if !sequence.markers.is_empty() {
            out.push("its markers".to_string());
        }
        out
    } else if is_of(path, &[SMF]) {
        sequence.left_out_in_midi(smf_spec(sequence))
    } else {
        Vec::new()
    })
}

#[cfg(feature = "notation")]
fn left_out_on_a_page(sequence: &EventSequence) -> Result<Vec<String>, String> {
    let interp = clausters_notation::default_interpretation();
    clausters_document::events::conversion::left_out_on_a_page(sequence, &interp)
}

/// Without the notation layer there is no page to leave anything out of.
#[cfg(not(feature = "notation"))]
fn left_out_on_a_page(sequence: &EventSequence) -> Result<Vec<String>, String> {
    page(sequence).map(|_| Vec::new())
}

/// **`clauses` as a sentence says them**: `a, b and c`.
#[must_use]
pub fn sentence(clauses: &[String]) -> String {
    match clauses {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// **`sequence` as its own file** ([`extension`] says which).
///
/// # Errors
/// When the sequence cannot be written.
pub fn write(sequence: &EventSequence) -> Result<Vec<u8>, String> {
    match sequence.format() {
        Format::Midi(MidiSpec::Midi2) => Ok(midi_file(sequence, true)),
        Format::Midi(_) => Ok(midi_file(sequence, false)),
        Format::Notation | Format::Events => own_file(sequence),
    }
}

/// **A sequence written over the file it was read from.**
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Over {
    /// The file's bytes.
    pub contents: Vec<u8>,
    /// What the file held that they do not, when there is something: a file
    /// that would lose it is not written over without asking.
    pub lost: Option<String>,
}

/// **`sequence` as its own file over `original`**, the file it was read from. A MIDI file is merged ([`clausters_midi::merge`]): what was
/// changed in the sequence is changed in it, and its tracks, their names, its
/// markers, its lyrics, its signatures, its system exclusive messages and all
/// a sequence has no place for stay as they were. The merge is read back, and
/// one that is not the sequence is not used.
///
/// # Errors
/// As [`write()`].
pub fn write_over(original: &[u8], sequence: &EventSequence) -> Result<Over, String> {
    let merged = match sequence.format() {
        Format::Midi(MidiSpec::Midi2) if original.starts_with(b"SMF2CLIP") => {
            merged_clip(original, sequence)
        }
        Format::Midi(MidiSpec::Midi1 | MidiSpec::Mpe { .. }) if original.starts_with(b"MThd") => {
            merged_smf(original, sequence)
        }
        _ => {
            return Ok(Over {
                contents: write(sequence)?,
                lost: None,
            });
        }
    };
    Ok(match merged {
        Ok(contents) => Over {
            contents,
            lost: None,
        },
        Err(why) => Over {
            contents: write(sequence)?,
            lost: Some(format!(
                "its tracks and everything in it that is not a note ({why})"
            )),
        },
    })
}

/// How many times finer a file of `ppq` ticks a beat is made for what was
/// changed in it: none where its own ticks say it, else to [`PPQ`] or past it.
fn finer<T: PartialEq>(ppq: u16, at: impl Fn(u16) -> Vec<(u32, T)>) -> u16 {
    let times = PPQ.div_ceil(ppq.max(1));
    if times <= 1 {
        return 1;
    }
    let said = at(ppq);
    let better = at(ppq.saturating_mul(times));
    let same = said.len() == better.len()
        && (said.iter().zip(&better)).all(|((a, _), (b, _))| a * u32::from(times) == *b);
    if same { 1 } else { times }
}

/// The messages of a file in an order two writers of it share: what is at one
/// tick, by itself.
fn sorted<T: Ord + Clone>(list: &[(u32, T)], keep: impl Fn(&T) -> bool) -> Vec<(u32, T)> {
    let mut out: Vec<(u32, T)> = (list.iter()).filter(|(_, m)| keep(m)).cloned().collect();
    out.sort();
    out
}

fn merged_smf(original: &[u8], sequence: &EventSequence) -> Result<Vec<u8>, String> {
    use clausters_midi::{ReadSmf, TempoMark, merge, read_smf};
    let tempo_marks = |tempo: &[(u32, u32)]| -> Vec<TempoMark> {
        let mark = |&(tick, micros): &(u32, u32)| TempoMark { tick, micros };
        tempo.iter().map(mark).collect()
    };
    // what a file plays, as the sequence read from it says it
    let says = |read: &ReadSmf| {
        let tempo: Vec<(u32, u32)> = read.tempo.iter().map(|m| (m.tick, m.micros)).collect();
        EventSequence::from_midi(read.ppq, &read.events, &tempo)
            .map(|was| was.to_midi_over(read.ppq, &read.events))
    };
    let marks = |read: &ReadSmf| {
        let mut was = EventSequence::default();
        was.read_midi_markers(read.ppq, &read.marks.markers);
        was.read_midi_meters(read.ppq, &meters_of(read));
        was.read_midi_key(read.marks.key.map(i32::from));
        marks_of(&was, read.ppq)
    };
    let mut read = read_smf(original)?;
    let mut base = std::borrow::Cow::Borrowed(original);
    let coarse = says(&read)?;
    if coarse != sequence.to_midi_over(read.ppq, &read.events) {
        let times = finer(read.ppq, |ppq| sequence.to_midi_over(ppq, &read.events).0);
        if times > 1 {
            base = merge::finer_smf(original, times)?.into();
            read = read_smf(&base)?;
        }
    }
    let (before, tempo) = says(&read)?;
    let (after, now) = sequence.to_midi_over(read.ppq, &read.events);
    let (named, naming) = (marks(&read), marks_of(sequence, read.ppq));
    let merged = merge::merge_smf(
        &base,
        merge::Played {
            events: &before,
            tempo: &tempo_marks(&tempo),
            marks: &named,
        },
        merge::Played {
            events: &after,
            tempo: &tempo_marks(&now),
            marks: &naming,
        },
    )?;
    let reread = read_smf(&merged)?;
    if marks(&reread) != naming {
        return Err("its markers, its meters or its key do not read back as they are".into());
    }
    let (held, tempo) = says(&reread)?;
    // the bend range the sequence sets is the file's, once it is read
    let plays = |m: &Vec<u8>| m[0] & 0xF0 != 0xB0 || !matches!(m[1], 6 | 38 | 98..=101);
    if sorted(&held, plays) != sorted(&after, plays) || tempo != now {
        return Err("they do not read back as they are".into());
    }
    Ok(merged)
}

fn merged_clip(original: &[u8], sequence: &EventSequence) -> Result<Vec<u8>, String> {
    use clausters_midi::{ReadClip, merge, read_clip};
    let says = |read: &ReadClip| {
        EventSequence::from_ump(read.ppq, &read.events).map(|was| was.to_ump(read.ppq))
    };
    let mut read = read_clip(original)?;
    let mut base = std::borrow::Cow::Borrowed(original);
    if says(&read)? != sequence.to_ump(read.ppq) {
        let times = finer(read.ppq, |ppq| sequence.to_ump(ppq));
        if times > 1 {
            base = merge::finer_clip(original, times)?.into();
            read = read_clip(&base)?;
        }
    }
    let (before, after) = (says(&read)?, sequence.to_ump(read.ppq));
    let merged = merge::merge_clip(&base, &before, &after)?;
    if sorted(&says(&read_clip(&merged)?)?, |_| true) != sorted(&after, |_| true) {
        return Err("they do not read back as they are".into());
    }
    Ok(merged)
}

/// **A sequence in its own file**: every key of every event, the automation,
/// the tempo and the rest, as a multitrack's file holds one inside. It is
/// canonical JSON, so both clients and every application write the same
/// bytes: a client's `1.0` and another's `1` are one number.
fn own_file(sequence: &EventSequence) -> Result<Vec<u8>, String> {
    let mut file = DocumentFile::new(APPLICATION, Document::empty());
    let written = serde_json::to_value(sequence).map_err(|e| e.to_string())?;
    file.contents.insert(SEQUENCE.to_string(), written);
    let file = serde_json::to_value(&file).map_err(|e| e.to_string())?;
    Ok((canonical(&file, Some(2)) + "\n").into_bytes())
}

/// The sequence [`own_file`] wrote.
fn read_own(bytes: &[u8]) -> Result<EventSequence, String> {
    let mut file = DocumentFile::read_slice(bytes).map_err(|e| format!("not a sequence: {e}"))?;
    if !file.belongs_to(APPLICATION) {
        return Err(format!(
            "the file belongs to the {} application, and holds no sequence of its own",
            file.metadata.application
        ));
    }
    let sequence = file
        .contents
        .remove(SEQUENCE)
        .ok_or("the file holds no sequence")?;
    serde_json::from_value(sequence).map_err(|e| format!("not a sequence: {e}"))
}

/// **`sequence` as a MIDI file**, a MIDI 2.0 Clip File when `clip`, else a
/// Standard MIDI File: what a client's `to_clip` and `to_smf` write, at the
/// ticks per beat they write it at, with the writer they bind.
#[must_use]
pub fn midi_file(sequence: &EventSequence, clip: bool) -> Vec<u8> {
    if clip {
        return clausters_midi::write_clip_ump(&sequence.to_ump(PPQ), PPQ);
    }
    let (events, tempo) = sequence.to_midi(PPQ);
    let events: Vec<clausters_midi::TimedMessage> = events
        .into_iter()
        .map(|(tick, message)| {
            let mut bytes = [0u8; 3];
            let n = message.len().min(3);
            bytes[..n].copy_from_slice(&message[..n]);
            clausters_midi::TimedMessage { tick, bytes }
        })
        .collect();
    let tempo: Vec<clausters_midi::TempoMark> = tempo
        .into_iter()
        .map(|(tick, micros)| clausters_midi::TempoMark { tick, micros })
        .collect();
    clausters_midi::write_smf_with_tempo(&events, PPQ, &tempo, &marks_of(sequence, PPQ))
}

/// **A page as MEI**: the sequence read into its score as the score editor
/// over it reads one, with the tempo the sequence has, and the score written.
#[cfg(feature = "notation")]
fn page(sequence: &EventSequence) -> Result<Vec<u8>, String> {
    use clausters_document::events::reading::Transcription;
    let mut interp = clausters_notation::default_interpretation();
    let how = Transcription::of(sequence);
    let read = clausters_document::events::transcription::read(sequence, &how, &interp)?;
    let mut sheet = read.sheet;
    interp.beat_unit = how.beat_unit;
    let tempo = sequence.tempo_played();
    clausters_document::events::score::tempo_written(&mut sheet, &interp, &tempo)?;
    clausters_notation::sheet_to_mei(&sheet).map(String::into_bytes)
}

/// Without the notation layer there is no page to write.
#[cfg(not(feature = "notation"))]
fn page(_: &EventSequence) -> Result<Vec<u8>, String> {
    Err("writing a page needs the notation layer, which this build leaves out".into())
}

#[cfg(test)]
mod over_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use clausters_document::events::Event;
    use serde_json::json;

    /// **A roll offers the MusicXML it reads**: a score's text, as the
    /// score editor does. A compressed file (`.mxl`) is a zip, which no
    /// reader here takes, so its extension is in no kind a roll opens.
    #[test]
    fn a_roll_offers_no_compressed_musicxml() {
        let reader: ScoreReader = Arc::new(|_| Ok(EventSequence::new(Vec::new()).into()));
        assert!(read(b"PK\x03\x04\x14\x00\x00\x00\xff\xfe", Some(&reader)).is_err());
        for kind in crate::kinds::ROLLS {
            assert!(
                !kind.extensions.contains(&"mxl"),
                "{} offers mxl",
                kind.name
            );
        }
    }

    fn two_notes(midi: Option<MidiSpec>) -> EventSequence {
        let mut sequence = EventSequence::new(vec![
            Event::new(0.0, json!({"midinote": 60, "dur": 1.0})),
            Event::new(1.0, json!({"midinote": 64, "dur": 1.0})),
        ]);
        sequence.midi = midi;
        sequence
    }

    /// **A MIDI sequence is written as its format's file and read back**,
    /// each by its header: a Standard MIDI File for MIDI 1.0, a Clip File
    /// for MIDI 2.0.
    #[test]
    fn a_midi_sequence_is_its_format_s_file_and_reads_back() {
        for (spec, header) in [
            (MidiSpec::Midi1, &b"MThd"[..]),
            (MidiSpec::Midi2, &b"SMF2CLIP"[..]),
        ] {
            let sequence = two_notes(Some(spec));
            let bytes = write(&sequence).unwrap();
            assert!(bytes.starts_with(header));
            let back = read(&bytes, None).unwrap().sequence;
            assert_eq!(back.events.len(), 2);
            assert_eq!(back.format(), Format::Midi(spec));
        }
        assert_eq!(extension(Format::Midi(MidiSpec::Midi2)), "midi2");
    }

    #[test]
    fn a_file_of_notes_is_told_by_its_first_bytes() {
        assert!(is_midi(b"MThd\0\0\0\x06") && is_midi(b"SMF2CLIP"));
        assert!(is_sequence(b"MThd\0\0\0\x06") && is_sequence(b" \n{\"form"));
        assert!(!is_midi(b"RIFF\0\0\0\0") && !is_sequence(b"RIFF\0\0\0\0"));
        assert!(!is_sequence(b"<mei/>") && !is_sequence(b""));
    }

    /// **A sequence for the server is written whole in a file of its own**, and
    /// another application's file is refused by its name, each way.
    #[test]
    fn a_sequence_for_the_server_has_a_file_that_says_all_of_it() {
        let mut sequence = EventSequence::new(vec![Event::new(
            0.5,
            json!({"midinote": 60, "sustain": 1, "instrument": "pluck", "pan": -0.25}),
        )]);
        sequence.tempo_map = Some(clausters_core::timing::tempomap::TempoMap::new(1.5));
        let bytes = write(&sequence).unwrap();
        assert!(is_sequence(&bytes) && !is_midi(&bytes));
        assert_eq!(read(&bytes, None).unwrap().sequence, sequence);
        assert_eq!(extension(Format::Events), "clseq");
        assert_eq!(written(Format::Events), [EVENTS]);
        let refused = crate::multitrack::file::MultitrackFile::read_slice(&bytes).unwrap_err();
        assert!(
            refused.to_string().contains("notes application"),
            "{refused}"
        );
        let other = crate::multitrack::file::MultitrackFile::new(Document::empty());
        let refused = read(&serde_json::to_vec(&other).unwrap(), None).unwrap_err();
        assert!(refused.contains("multitrack application"), "{refused}");
    }

    /// **A score is read through the engraver handed in**, and without one
    /// says so.
    #[test]
    fn a_score_is_read_through_the_engraver_or_refused() {
        let refused = read(b"<mei/>", None).unwrap_err();
        assert!(refused.contains("engraver"), "{refused}");
        let reader: ScoreReader = Arc::new(|text: &str| {
            assert_eq!(text, "<mei/>");
            Ok(two_notes(None).into())
        });
        assert_eq!(
            read(b"<mei/>", Some(&reader))
                .unwrap()
                .sequence
                .events
                .len(),
            2
        );
    }

    /// **A page is written as MEI**, which reads back as a page.
    #[cfg(feature = "notation")]
    #[test]
    fn a_page_is_written_as_mei() {
        let page = two_notes(None).notated(None, None, None).unwrap();
        let text = String::from_utf8(write_as(&page, "/a/tune.mei").unwrap()).unwrap();
        assert!(text.contains("<mei"), "{text}");
        // its own file is a sequence's, which holds the page whole
        assert_eq!(extension(page.format()), "clseq");
        let own = write_as(&page, "/a/tune.clseq").unwrap();
        // written again it is the same bytes: a file holds `1.0` as `1`
        let held = read(&own, None).unwrap().sequence;
        assert_eq!(held.format(), Format::Notation);
        assert_eq!(write(&held).unwrap(), own);
    }

    /// **A score opened in a roll and written as MEI with no edit is the
    /// score it was**, its silences and its beams as they were written.
    #[cfg(feature = "notation")]
    #[test]
    fn a_score_written_again_is_the_score_it_was() {
        use clausters_notation::Slot;
        let voice = [
            Slot::note(vec![72], 8),
            Slot::note(vec![74], 8),
            Slot::rest(8),
            Slot::rest(8),
            Slot::note(vec![76, 79], 4),
            Slot::note(vec![77], 4),
            Slot::note(vec![79], 2),
        ];
        let sheet = clausters_notation::voice_to_sheet(&voice, "3/4", "G2", "F");
        let was = clausters_notation::sheet_to_mei(&sheet).unwrap();
        let sheet = clausters_notation::mei_to_sheet(&was).unwrap();
        let sequence = clausters_document::events::score::played(&sheet).unwrap();
        assert_eq!(left_out(&sequence, "/a/b.mei").unwrap(), [""; 0]);
        let again = String::from_utf8(write_as(&sequence, "/a/b.mei").unwrap()).unwrap();
        assert_eq!(again, was);
    }

    /// **Each kind of file a roll is saved as, from each it edits**: what the
    /// path's extension says, read back as that kind.
    #[cfg(feature = "notation")]
    #[test]
    fn a_roll_of_any_format_is_written_as_every_kind_of_file() {
        let take = two_notes(None);
        let page = take.notated(None, None, None).unwrap();
        for sequence in [
            two_notes(Some(MidiSpec::Midi1)),
            two_notes(Some(MidiSpec::Midi2)),
            take,
            page,
        ] {
            let format = sequence.format();
            let as_read = |path: &str| {
                let bytes = write_as(&sequence, path).unwrap();
                read(&bytes, None).unwrap().sequence
            };
            let pitches = |s: &EventSequence| -> Vec<f64> {
                let pitch = |e: &Event| e.keys()["midinote"].as_f64().unwrap();
                s.events.iter().map(pitch).collect()
            };
            let mid = as_read("/a/b.MID");
            assert_eq!(mid.format(), Format::Midi(MidiSpec::Midi1), "{format:?}");
            assert_eq!(pitches(&mid), [60.0, 64.0], "{format:?}");
            let clip = as_read("/a/b.midi2");
            assert_eq!(clip.format(), Format::Midi(MidiSpec::Midi2), "{format:?}");
            assert_eq!(pitches(&clip), [60.0, 64.0], "{format:?}");
            let own = as_read("/a/b.clseq");
            assert!(!matches!(own.format(), Format::Midi(_)), "{format:?}");
            assert_eq!(own.events.len(), 2, "{format:?}");
            let mei = String::from_utf8(write_as(&sequence, "/a/b.mei").unwrap()).unwrap();
            assert_eq!(mei.matches("<note ").count(), 2, "{format:?}: {mei}");
            // one of them is its own, and it is the first a Save as offers
            let paths = ["/a/b.clseq", "/a/b.mid", "/a/b.midi2", "/a/b.mei"];
            let own = (paths.iter()).filter(|path| !is_copy(format, path)).count();
            assert_eq!(own, 1, "{format:?}");
            assert_eq!(
                saves(format)[0].extensions,
                written(format)[0].extensions,
                "{format:?}"
            );
            assert_eq!(saves(format).len(), 4, "{format:?}");
        }
    }

    /// **What a kind of file has no place for is said, and left out**: a note's
    /// def, a curve over a control, a join between pitches, a marker.
    #[cfg(feature = "notation")]
    #[test]
    fn what_a_copy_leaves_out_is_said_before_it_is_written() {
        let sequence: EventSequence = serde_json::from_value(json!({
            "events": [
                {"at": 0.02, "id": 1, "data": {"midinote": 60, "dur": 1.0, "instrument": "pluck"}},
                {"at": 1.0, "id": 2, "data": {"midinote": 64, "dur": 1.0, "joins": 1}},
            ],
            "automation": [
                {"id": 3, "target": {"control": "cutoff"}, "points": [{"at": 0.0, "value": 0.5}]},
            ],
            "markers": [{"id": 4, "at": 1.0, "label": "B"}],
        }))
        .unwrap();
        let said = |path: &str| sentence(&left_out(&sequence, path).unwrap());
        let defs = "the defs its notes play and the keys they give them";
        assert_eq!(
            said("/a/b.mid"),
            format!("{defs}, the joins between its notes and a curve MIDI 1.0 has no word for")
        );
        assert!(said("/a/b.midi2").ends_with("its markers"));
        assert_eq!(
            said("/a/b.mei"),
            format!(
                "when, how long and how loud each note was played, a curve, its markers and {defs}"
            )
        );
        assert_eq!(said("/a/b.clseq"), "");
        assert_eq!(said("/a/b"), "", "a name of no kind is its own file's");
        // and it is written all the same
        for path in ["/a/b.mid", "/a/b.midi2", "/a/b.mei"] {
            assert!(!write_as(&sequence, path).unwrap().is_empty(), "{path}");
        }
        let page = two_notes(None).notated(None, None, None).unwrap();
        let left = left_out(&page, "/a/b.mid").unwrap();
        assert_eq!(left, ["its notation"]);
        assert_eq!(left_out(&page, "/a/b.mei").unwrap(), [""; 0]);
        let midi = two_notes(Some(MidiSpec::Midi1));
        assert_eq!(left_out(&midi, "/a/b.clseq").unwrap(), [""; 0]);
    }

    /// **A page's tempo is in its file**, though no mark on it says one, and a
    /// change of it where it is.
    #[cfg(feature = "notation")]
    #[test]
    fn a_pages_tempo_is_kept_in_its_file() {
        use clausters_core::timing::tempomap::TempoMap;
        let mut page = two_notes(None).notated(None, None, None).unwrap();
        let mut tempo = TempoMap::new(92.0 / 60.0);
        tempo.push(1.0, 1.0).unwrap();
        page.tempo_map = Some(tempo);
        let text = String::from_utf8(write_as(&page, "/a/b.mei").unwrap()).unwrap();
        let sheet = clausters_notation::mei_to_sheet(&text).unwrap();
        let interp = clausters_notation::default_interpretation();
        let played = clausters_notation::performance(sheet, &interp).unwrap();
        assert_eq!(played.tempo, [(0.0, 92.0), (1.0, 60.0)]);
        // and it is said once, however many times it is saved
        assert_eq!(text.matches("<tempo").count(), 2, "{text}");
    }
}
