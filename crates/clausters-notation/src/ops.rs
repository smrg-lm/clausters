//! Operations on the score model: the one implementation every caller binds.
//!
//! **An operation crosses as data.** It is a JSON object naming a verb and its
//! parameters -- `{"op": "transpose", "semitones": 2}` -- applied to a [`Sheet`]
//! that also crossed as data, returning a new one. Two things follow from that
//! shape, and both are why it was chosen:
//!
//! - **A new verb costs no ABI.** There is one symbol for every operation there
//!   will ever be, so adding one needs no `docs/bindings.md` row and no
//!   `CORE_ABI_VERSION` round. The precedent is already in the tree twice: the
//!   engraver's `edit(action, params)` and the document crate's intents.
//! - **A standalone host can edit.** A host opened on a saved multitrack has no
//!   client language in the process at all; it holds the sheet and applies the
//!   same operations through the same symbol. That is only true while *every*
//!   verb -- its arithmetic, its validation and its refusals -- is here, and a
//!   client contributes nothing but the name it calls it by. An edit that works
//!   because a client computed something first is an edit a standalone cannot
//!   perform.
//!
//! The cost of the shape is that a binding table sees one symbol and no verbs,
//! so nothing fails when one client grows an operation the other lacks. That is
//! what [`catalog`] is for: it lists what exists, and each client is contrasted
//! against it.
//!
//! **A span is resolved here, never by a caller.** [`Span::Measures`] becomes a
//! stretch of exact time through the grid, which is arithmetic that changes the
//! moment a meter changes or a bar is irregular -- two clients doing it
//! separately disagree about which notes an edit touches, and the disagreement
//! is invisible until someone compares two screens.

use serde::{Deserialize, Serialize};

use super::model::{Header, Item, Marks, Pitch, Sheet, Step};
use super::{beams, edit, operators};
use clausters_core::math::ratio::Ratio;

/// What part of the score an operation applies to.
///
/// Measures are **1-based here**, because this is the number a reader says out
/// loud and a caller types: "measures 3 to 10" is `{"measures": [3, 10]}`. The
/// model indexes them from zero internally and the conversion happens once,
/// here, rather than in every client.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Span {
    /// Everything written on every staff.
    #[default]
    All,
    /// The inclusive range of measures `[first, last]`, 1-based.
    Measures(usize, usize),
}

impl Span {
    /// The stretch of time `[start, end)` this span covers, in whole notes.
    /// `None` for [`Span::All`], which has no bounds to test against.
    ///
    /// # Errors
    /// If the measure range runs backwards or starts before measure 1.
    pub fn resolve(&self, sheet: &Sheet) -> Result<Option<(Ratio, Ratio)>, String> {
        match *self {
            Span::All => Ok(None),
            Span::Measures(first, last) => {
                if first == 0 {
                    return Err("measures are numbered from 1, so there is no measure 0".into());
                }
                if last < first {
                    return Err(format!(
                        "the measure range {first} to {last} runs backwards"
                    ));
                }
                Ok(Some(sheet.grid.span(first - 1, last - 1)))
            }
        }
    }

    /// Whether an item starting at `onset` is inside the span. An item belongs
    /// to the span it **starts** in, so a note tied across the last barline of
    /// a range is transposed whole rather than in half.
    fn holds(bounds: &Option<(Ratio, Ratio)>, onset: Ratio) -> bool {
        match bounds {
            None => true,
            Some((start, end)) => onset >= *start && onset < *end,
        }
    }
}

/// One operation on a sheet.
///
/// The JSON form is the verb under `"op"` and the parameters beside it, so
/// `{"op": "transpose", "semitones": -3, "span": {"measures": [3, 10]}}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    /// Move every note in the span by an interval.
    Transpose {
        /// The chromatic size of the interval, in semitones. Positive is up.
        semitones: i32,
        /// The diatonic size, in steps of the staff -- what makes the interval a
        /// *named* one and what keeps the spelling right. Omitted, it is the
        /// ordinary reading of that many semitones (4 semitones is a major
        /// third, so 2 steps), which is the rule at [`default_steps`].
        #[serde(default)]
        steps: Option<i32>,
        /// What to move; everything, by default.
        #[serde(default)]
        span: Span,
    },
    /// Play `sheet` after this one.
    Concat {
        /// The score that follows.
        sheet: Sheet,
    },
    /// Play `sheet` at the same time as this one.
    Stack {
        /// The score that sounds with it.
        sheet: Sheet,
        /// Write it on staves of its own rather than as more voices on these.
        #[serde(default)]
        as_staff: bool,
    },
    /// Play a stretch `count` times in a row -- `2` is one repeat.
    Repeat {
        /// How many times it is heard in total.
        count: usize,
        /// What is repeated; everything, by default.
        #[serde(default)]
        span: Span,
    },
    /// Reverse the order of the span's items.
    Retrograde {
        /// What is reversed; everything, by default.
        #[serde(default)]
        span: Span,
    },
    /// Mirror the span's pitches about an axis.
    Invert {
        /// The pitch to turn about; the span's first sounding pitch by default.
        #[serde(default)]
        axis: Option<Pitch>,
        /// What is mirrored; everything, by default.
        #[serde(default)]
        span: Span,
    },
    /// Multiply the span's written values -- augmentation is `[2, 1]`,
    /// diminution `[1, 2]`.
    Stretch {
        /// The factor, as an exact ratio.
        factor: Ratio,
        /// What is scaled; everything, by default.
        #[serde(default)]
        span: Span,
    },
    /// Put a meter in force from a measure onward. The grid alone changes.
    SetMeter {
        /// The measure it starts at, counting from 1.
        measure: usize,
        /// Beats in the bar.
        count: i64,
        /// What one beat is worth.
        unit: i64,
    },
    /// Open empty measures before a measure, pushing the music along.
    InsertMeasures {
        /// The measure they are opened before, counting from 1.
        at: usize,
        /// How many.
        count: usize,
    },
    /// Take measures out, with what was written in them.
    RemoveMeasures {
        /// The first measure to go, counting from 1.
        first: usize,
        /// The last, inclusive.
        last: usize,
    },
    /// Write a new note, chord or rest into a voice.
    Insert {
        /// The item it goes after; omitted, it goes first.
        #[serde(default)]
        after: Option<u64>,
        /// The pitches; none for a rest.
        #[serde(default)]
        pitches: Vec<Pitch>,
        /// Where on the staff, in whole diatonic steps from its **top line**,
        /// positive upward -- what a gesture on the page reports, since a
        /// renderer can measure a place and not a pitch. Given, the pitch is
        /// worked out from the staff's clef and the key, so no client has to
        /// know how to read a C clef. Ignored when `pitches` is given, and
        /// left out with no pitches the item is a rest.
        #[serde(default)]
        position: Option<i32>,
        /// Its written value.
        dur: Ratio,
        /// Which staff, when it goes first.
        #[serde(default)]
        staff: usize,
        /// Which voice, when it goes first.
        #[serde(default)]
        voice: usize,
    },
    /// Write a note, chord or rest over a stretch of one voice, as note entry
    /// does: what the stretch covered goes, and nothing else moves. With
    /// `chord`, the pitch joins the note that starts at `at` instead.
    Enter {
        /// Where it starts, in whole notes from the start of the score.
        #[serde(default)]
        at: Option<Ratio>,
        /// ...or where the item with this id starts -- what a press during
        /// note entry names, the element whose column it fell in. Ignored
        /// when `at` is given; with neither, the start of the score.
        #[serde(default)]
        item: Option<u64>,
        /// How long the value lasts where it starts; it is distributed over
        /// what follows, up to the end of the last measure.
        dur: Ratio,
        /// The pitches; none for a rest.
        #[serde(default)]
        pitches: Vec<Pitch>,
        /// Where on the staff, in whole diatonic steps from its top line,
        /// positive upward, as for `insert`: the pitch is the clef and the
        /// key read together. Ignored when `pitches` is given.
        #[serde(default)]
        position: Option<i32>,
        /// Which staff.
        #[serde(default)]
        staff: usize,
        /// Which voice; one the staff does not have yet is made.
        #[serde(default)]
        voice: usize,
        /// Add the pitch to the chord starting at `at` rather than writing
        /// over the stretch.
        #[serde(default)]
        chord: bool,
    },
    /// **The passage some items are**, as a score of its own: the stretch
    /// from the first to the last, on their staves and in their voices, a rest
    /// where one was not named. What a copy takes, and `paste` writes.
    Excerpt {
        /// The items.
        ids: Vec<u64>,
    },
    /// **Write a passage over the score**, as `enter` writes one item: what it
    /// covers is replaced and nothing else moves.
    Paste {
        /// The passage.
        sheet: Sheet,
        /// Where it starts, in whole notes from the start of the score.
        #[serde(default)]
        at: Option<Ratio>,
        /// ...or where the item with this id starts. Ignored when `at` is
        /// given; with neither, the start of the score.
        #[serde(default)]
        item: Option<u64>,
        /// Which staff its top one goes on.
        #[serde(default)]
        staff: usize,
        /// Which voice, for a passage of one line; one of several keeps the
        /// voices it was taken from.
        #[serde(default)]
        voice: usize,
    },
    /// Take an item out; what follows moves earlier by its value.
    Delete {
        /// The item.
        id: u64,
    },
    /// Turn an item into a rest of the same length; nothing moves.
    Silence {
        /// The item.
        id: u64,
    },
    /// Give an item a different length, written over what follows it.
    SetDur {
        /// The item.
        id: u64,
        /// What it lasts where it is.
        dur: Ratio,
    },
    /// Give items other written values, each written again where it is:
    /// nothing after them moves.
    SetValues {
        /// Each item and the value it is written as.
        values: Vec<(u64, Ratio)>,
    },
    /// Give an item different pitches -- none makes it a rest.
    SetPitches {
        /// The item.
        id: u64,
        /// Its new pitches.
        #[serde(default)]
        pitches: Vec<Pitch>,
    },
    /// Tie an item into the next, or untie it.
    Tie {
        /// The item.
        id: u64,
        /// Whether it is tied.
        #[serde(default)]
        tied: bool,
    },
    /// Give an item the marks it carries; replaces rather than merges.
    SetMarks {
        /// The item.
        id: u64,
        /// Everything it carries beyond its pitch and value.
        #[serde(default)]
        marks: Marks,
    },
    /// Move an item along the staff by whole diatonic places -- what dragging a
    /// note on the page is, as against transposing by a named interval.
    MoveSteps {
        /// The item.
        id: u64,
        /// How many places on the staff, up when positive.
        steps: i32,
        /// One pitch of a chord, by its place among the item's pitches
        /// (from 0); none moves every pitch.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pitch: Option<usize>,
    },
    /// Lay the score out on a page: the paper as it is turned, the margins
    /// and the staff size.
    SetPage {
        /// The whole setup, replacing whatever was there; none is the default
        /// nobody chose.
        #[serde(default)]
        page: Option<super::PageSetup>,
    },
    /// Write what is above the music: the title, and who wrote it.
    SetHeader {
        /// The whole header, replacing whatever was there. It **replaces**
        /// rather than merges, as `set_marks` does and for the same reason:
        /// clearing a field would otherwise have no spelling.
        #[serde(default)]
        header: Header,
    },
    /// Give a measure a barline other than the ordinary single one: a right
    /// barline, or -- `rptstart` -- a repeat that opens at it.
    SetBarline {
        /// Which measure, 1-based, as a reader says it.
        measure: usize,
        /// `single` (which gives the measure back its ordinary barlines),
        /// `end`, `rptstart` (its left barline: the repeat opens there),
        /// `rptend`, `rptboth`, `dbl` or `invis`.
        kind: String,
    },
    /// Break the system or the page before a measure.
    SetBreak {
        /// Which measure the break comes before, 1-based.
        measure: usize,
        /// `system`, `page`, or `none` to take the break back.
        kind: String,
    },
    /// **Divide an item**: a tuplet as long as it was, whose first value is
    /// the item and the others rests to be written over. An item inside a
    /// tuplet is divided in what it is written as, which nests one in the
    /// other. `remove_spanner` takes one away.
    Tuplet {
        /// The item.
        id: u64,
        /// How many values it is divided in.
        num: i64,
        /// In the time of how many; what notation writes, when left out: the
        /// ordinary division nearest below (three in the time of two, five,
        /// six and seven of four), of a dotted value three.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        numbase: Option<i64>,
    },
    /// Write a slur, a hairpin or a beam between two notes -- or, for a slur
    /// already there, say again whether it joins its notes.
    AddSpanner {
        /// `slur`, `crescendo`, `diminuendo`, or `beam`, which is
        /// [`Op::Beam`]'s `join` from one item to the other.
        kind: String,
        /// The item it starts on.
        from: u64,
        /// The item it ends on.
        to: u64,
        /// A slur's: whether its notes sound as one line with no new attack.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        join: Option<bool>,
    },
    /// Take one back.
    RemoveSpanner {
        /// Which kind.
        kind: String,
        /// Its start.
        from: u64,
        /// Its end.
        to: u64,
    },
    /// **Beam notes otherwise than their measure's groups do**, or as they do
    /// again. Every edit writes the beams the groups give, and leaves a group
    /// where a hand wrote others as it is.
    Beam {
        /// The notes.
        ids: Vec<u64>,
        /// `join`, one beam from the first to the last; `break`, a beam that
        /// starts at each; `none`, each with its flag; `meter`, as the groups
        /// give.
        how: String,
    },
    /// Say the groups the measures are beamed by from one on, until the next
    /// that says others or changes the meter.
    SetBeamGroups {
        /// Which measure, 1-based.
        measure: usize,
        /// Their lengths in order, `[1, 2]` a half: over again where they do
        /// not fill the measure, none for every note loose, and left out for
        /// what the meter gives.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        groups: Option<Vec<Ratio>>,
    },
    /// Move items to another voice on their staff, leaving rests behind.
    ToVoice {
        /// The items to move; they must all be in one voice.
        ids: Vec<u64>,
        /// The voice they go to.
        voice: usize,
    },
    /// Change the key from a measure on; `none` takes a change back.
    SetKey {
        /// Which measure, 1-based.
        measure: usize,
        /// The tonic (`"D"`, `"Bb"`), or `none`.
        key: String,
    },
    /// Change a staff's clef at a time; `none` takes a change back.
    SetClef {
        /// Which staff, from zero.
        #[serde(default)]
        staff: usize,
        /// Where, in whole notes from the start.
        at: Ratio,
        /// The clef (`"G2"`, `"F4"`, `"C3"`), or `none`.
        clef: String,
    },
    /// Mark measures as an ending played in the passes the label names; an
    /// empty label takes it back.
    SetEnding {
        /// The first measure, 1-based.
        first: usize,
        /// The last, inclusive.
        last: usize,
        /// The passes (`"1"`, `"2"`), or empty.
        #[serde(default)]
        label: String,
    },
    /// Put a navigation mark on a measure, or take its marks away with
    /// `none`.
    SetMark {
        /// Which measure, 1-based.
        measure: usize,
        /// `segno`, `coda`, `fine`, `dacapo`, `dalsegno`, `tocoda` or `none`.
        kind: String,
    },
    /// Write a measure as a repeat of the one before, or as itself again.
    SetRepeat {
        /// Which measure, 1-based.
        measure: usize,
        /// Whether it repeats the one before.
        #[serde(default)]
        on: bool,
    },
    /// Draw runs of empty measures as one numbered rest each.
    SetMultirests {
        /// Whether they are.
        #[serde(default)]
        on: bool,
    },
    /// Say what a staff is: its lines, its names, its transposition.
    SetStaff {
        /// Which staff, from zero.
        #[serde(default)]
        staff: usize,
        /// How many lines; `0` is the five of the default.
        #[serde(default)]
        lines: Option<u8>,
        /// Its name at the first system.
        #[serde(default)]
        label: Option<String>,
        /// Its short name after it.
        #[serde(default)]
        abbr: Option<String>,
        /// Semitones from what is written to what sounds.
        #[serde(default)]
        transpose: Option<i32>,
    },
    /// How the staves are grouped, whole.
    SetGroups {
        /// Each group's first and last staff and its sign.
        #[serde(default)]
        groups: Vec<super::model::Group>,
    },
    /// Write a tempo mark, a direction or a rehearsal mark at an item.
    AddControl {
        /// `tempo`, `dir` or `reh`.
        kind: String,
        /// The item it stands at.
        on: u64,
        /// What it says.
        #[serde(default)]
        text: String,
        /// A tempo's speed, in quarter notes a minute.
        #[serde(default)]
        bpm: Option<f64>,
    },
    /// Take one back.
    RemoveControl {
        /// Which kind.
        kind: String,
        /// Where it stands.
        on: u64,
    },
}

/// The diatonic size a chromatic interval is ordinarily read as: 4 semitones is
/// a major third (2 steps), 3 is a minor third (2 steps as well), 6 is a
/// tritone, read here as an augmented fourth (3 steps).
///
/// This is the default a caller who says only "up two semitones" gets, and it
/// is a *default*, not a law -- passing `steps` explicitly is how a caller asks
/// for the diminished third nobody's shorthand means.
pub fn default_steps(semitones: i32) -> i32 {
    const TABLE: [i32; 12] = [0, 1, 1, 2, 2, 3, 3, 4, 5, 5, 6, 6];
    7 * semitones.div_euclid(12) + TABLE[semitones.rem_euclid(12) as usize]
}

/// Move one pitch by an interval given as `(steps, semitones)`, keeping the
/// spelling the interval implies: the notehead moves `steps` places on the
/// staff and the accidental is whatever makes the result sound `semitones`
/// away.
pub fn transpose_pitch(pitch: &Pitch, steps: i32, semitones: i32) -> Pitch {
    let index = pitch.step.index() + steps;
    let step = Step::ALL[index.rem_euclid(7) as usize];
    let octave = pitch.octave + index.div_euclid(7);
    // The alteration is not carried over: it is re-derived, so that the note
    // sounds exactly `semitones` away from where it was however it was spelled.
    let natural = (octave + 1) * 12 + step.semitones();
    Pitch {
        step,
        alter: pitch.midi() + semitones - natural,
        octave,
        // a sign is forced on the letter it was written for
        forced: pitch.forced && steps % 7 == 0,
    }
}

/// Apply one operation, returning the new sheet.
///
/// The sheet is taken by value and given back changed: an operation is a
/// function from a score to a score, which is what lets them compose without
/// anybody owning an intermediate.
///
/// # Errors
/// With a sentence saying what was refused and why -- never a silent no-op, and
/// never a partial application: an operation that cannot be carried out leaves
/// the caller's sheet untouched, because it was never handed over.
pub fn apply(sheet: Sheet, op: &Op) -> Result<Sheet, String> {
    apply_all(sheet, std::slice::from_ref(op))
}

/// **Several operations as one edit**: each applied to what the one before it
/// left, and what every edit leaves true settled once, at the end -- so two
/// tied notes moved together are still tied, though between one move and the
/// other they were on different pitches.
///
/// # Errors
/// As [`apply`], for the first of them that is refused.
pub fn apply_all(sheet: Sheet, ops: &[Op]) -> Result<Sheet, String> {
    // the beams the groups give are written once, after all of them
    let mut sheet = sheet;
    beams::by_hand(&mut sheet);
    let mut sheet = ops.iter().try_fold(sheet, applied)?;
    // an edit that parts two tied notes, or moves one of them off the
    // other's pitch, leaves no tie between them
    edit::settle_ties(&mut sheet);
    beams::settle(&mut sheet);
    Ok(sheet)
}

/// An edit of the beams themselves, over the ones there are and not only a
/// hand's.
fn beamed(
    mut sheet: Sheet,
    edit: impl FnOnce(Sheet) -> Result<Sheet, String>,
) -> Result<Sheet, String> {
    beams::settle(&mut sheet);
    let mut sheet = edit(sheet)?;
    beams::by_hand(&mut sheet);
    Ok(sheet)
}

/// A score put into another, with what a hand wrote of its beams.
fn hand_beamed(sheet: &Sheet) -> Sheet {
    let mut sheet = sheet.clone();
    beams::by_hand(&mut sheet);
    sheet
}

/// The operation itself, before what every edit leaves true is settled.
fn applied(sheet: Sheet, op: &Op) -> Result<Sheet, String> {
    match op {
        Op::Transpose {
            semitones,
            steps,
            span,
        } => transpose(sheet, *semitones, *steps, span),
        Op::Concat { sheet: other } => operators::concat(sheet, &hand_beamed(other)),
        Op::Stack {
            sheet: other,
            as_staff,
        } => operators::stack(sheet, &hand_beamed(other), *as_staff),
        Op::Repeat { count, span } => operators::repeat(sheet, *count, span),
        Op::Retrograde { span } => operators::retrograde(sheet, span),
        Op::Invert { axis, span } => operators::invert(sheet, *axis, span),
        Op::Stretch { factor, span } => operators::stretch(sheet, *factor, span),
        Op::SetMeter {
            measure,
            count,
            unit,
        } => operators::set_meter(sheet, *measure, *count, *unit),
        Op::InsertMeasures { at, count } => operators::insert_measures(sheet, *at, *count),
        Op::RemoveMeasures { first, last } => operators::remove_measures(sheet, *first, *last),
        Op::Insert {
            after,
            pitches,
            position,
            dur,
            staff,
            voice,
        } => {
            // A gesture on the page reports a *place*; the pitch it names is
            // the staff's clef and the key read together, which is knowledge
            // the model has and a renderer does not.
            let pitches = match (pitches.is_empty(), position) {
                (true, Some(position)) => {
                    let at = after
                        .and_then(|id| sheet.locate(id))
                        .map(|(si, _, _)| si)
                        .unwrap_or(*staff);
                    vec![edit::pitch_at(&sheet, at, *position)?]
                }
                _ => pitches.clone(),
            };
            edit::insert(
                sheet,
                after.map(edit::At::After).unwrap_or(edit::At::Start),
                pitches,
                *dur,
                *staff,
                *voice,
            )
        }
        Op::Enter {
            at,
            item,
            dur,
            pitches,
            position,
            staff,
            voice,
            chord,
        } => {
            let at = placed_at(&sheet, *at, *item)?;
            let pitches = match (pitches.is_empty(), position) {
                (true, Some(position)) => vec![edit::pitch_when(&sheet, *staff, at, *position)?],
                _ => pitches.clone(),
            };
            if *chord {
                let [pitch] = pitches.as_slice() else {
                    return Err("a chord grows by one pitch at a time".to_string());
                };
                edit::add_to_chord(sheet, *staff, *voice, at, *pitch)
            } else {
                edit::enter(sheet, *staff, *voice, at, pitches, *dur)
            }
        }
        Op::Excerpt { ids } => super::passage::excerpt(sheet, ids),
        Op::Paste {
            sheet: passage,
            at,
            item,
            staff,
            voice,
        } => {
            let at = placed_at(&sheet, *at, *item)?;
            super::passage::paste(sheet, &hand_beamed(passage), at, *staff, *voice)
        }
        Op::Delete { id } => edit::delete(sheet, *id),
        Op::Silence { id } => edit::silence(sheet, *id),
        Op::SetDur { id, dur } => edit::set_dur(sheet, *id, *dur),
        Op::SetValues { values } => edit::set_values(sheet, values),
        Op::SetPitches { id, pitches } => edit::set_pitches(sheet, *id, pitches.clone()),
        Op::Tie { id, tied } => edit::tie(sheet, *id, *tied),
        Op::SetMarks { id, marks } => edit::set_marks(sheet, *id, marks.clone()),
        Op::MoveSteps { id, steps, pitch } => edit::move_steps(sheet, *id, *steps, *pitch),
        Op::SetHeader { header } => edit::set_header(sheet, header.clone()),
        Op::SetPage { page } => edit::set_page(sheet, *page),
        Op::SetBarline { measure, kind } => edit::set_barline(sheet, *measure, kind),
        Op::SetBreak { measure, kind } => edit::set_break(sheet, *measure, kind),
        Op::Tuplet { id, num, numbase } => super::tuplet::divide(sheet, *id, *num, *numbase),
        Op::AddSpanner { kind, from, to, .. } if kind == beams::BEAM => {
            beamed(sheet, |sheet| beams::beam(sheet, &[*from, *to], "join"))
        }
        Op::AddSpanner {
            kind,
            from,
            to,
            join,
        } => edit::add_spanner(sheet, kind, *from, *to).and_then(|sheet| match join {
            Some(join) => edit::join_slur(sheet, *from, *to, Some(*join)),
            None => Ok(sheet),
        }),
        Op::RemoveSpanner { kind, from, to } if kind == beams::BEAM => {
            beamed(sheet, |sheet| edit::remove_spanner(sheet, kind, *from, *to))
        }
        Op::Beam { ids, how } => beamed(sheet, |sheet| beams::beam(sheet, ids, how)),
        Op::SetBeamGroups { measure, groups } => {
            beams::set_beam_groups(sheet, *measure, groups.as_deref())
        }
        Op::RemoveSpanner { kind, from, to } => edit::remove_spanner(sheet, kind, *from, *to),
        Op::ToVoice { ids, voice } => edit::to_voice(sheet, ids, *voice),
        Op::SetKey { measure, key } => operators::set_key(sheet, *measure, key),
        Op::SetClef { staff, at, clef } => edit::set_clef(sheet, *staff, *at, clef),
        Op::SetEnding { first, last, label } => operators::set_ending(sheet, *first, *last, label),
        Op::SetMark { measure, kind } => operators::set_mark(sheet, *measure, kind),
        Op::SetRepeat { measure, on } => operators::set_repeat(sheet, *measure, *on),
        Op::SetMultirests { on } => operators::set_multirests(sheet, *on),
        Op::SetStaff {
            staff,
            lines,
            label,
            abbr,
            transpose,
        } => edit::set_staff(
            sheet,
            *staff,
            *lines,
            label.clone(),
            abbr.clone(),
            *transpose,
        ),
        Op::SetGroups { groups } => edit::set_groups(sheet, groups.clone()),
        Op::AddControl {
            kind,
            on,
            text,
            bpm,
        } => edit::add_control(sheet, kind, *on, text.clone(), *bpm),
        Op::RemoveControl { kind, on } => edit::remove_control(sheet, kind, *on),
    }
}

fn transpose(
    mut sheet: Sheet,
    semitones: i32,
    steps: Option<i32>,
    span: &Span,
) -> Result<Sheet, String> {
    let steps = steps.unwrap_or_else(|| default_steps(semitones));
    let bounds = span.resolve(&sheet)?;
    for voice in sheet.voices_mut() {
        let mut onset = Ratio::ZERO;
        for item in &mut voice.items {
            let dur = item.dur();
            if let Item::Note { pitches, .. } = item
                && Span::holds(&bounds, onset)
            {
                for pitch in pitches.iter_mut() {
                    *pitch = transpose_pitch(pitch, steps, semitones);
                }
            }
            onset = onset + dur;
        }
    }
    Ok(sheet)
}

/// The time an operation is asked at: said, or where an item starts, or the
/// start of the score.
fn placed_at(sheet: &Sheet, at: Option<Ratio>, item: Option<u64>) -> Result<Ratio, String> {
    match (at, item) {
        (Some(at), _) => Ok(at),
        (None, Some(id)) => {
            edit::onset(sheet, id).ok_or_else(|| format!("no item with id {id} is in this score"))
        }
        (None, None) => Ok(Ratio::ZERO),
    }
}

/// One entry of the operation catalog.
#[derive(Debug, Clone, Serialize)]
pub struct OpSpec {
    /// The verb, as it is written under `"op"`.
    pub op: &'static str,
    /// Parameters that must be given.
    pub required: &'static [&'static str],
    /// Parameters that may be given.
    pub optional: &'static [&'static str],
}

/// Every operation this core knows, and the parameters each takes.
///
/// **This exists because the ABI cannot see the verbs.** Operations cross as
/// data through one symbol, so `crates/clausters-checks/tests/bindings.rs` proves nothing about which
/// of them a client actually offers -- the same structural blindness the props
/// manifest has, which is how five builder divergences went unnoticed. Each
/// client is contrasted against this list instead: a verb here with no binding,
/// or a binding with no verb here, fails a test in that client.
pub fn catalog() -> &'static [OpSpec] {
    &[
        OpSpec {
            op: "transpose",
            required: &["semitones"],
            optional: &["steps", "span"],
        },
        OpSpec {
            op: "concat",
            required: &["sheet"],
            optional: &[],
        },
        OpSpec {
            op: "stack",
            required: &["sheet"],
            optional: &["as_staff"],
        },
        OpSpec {
            op: "repeat",
            required: &["count"],
            optional: &["span"],
        },
        OpSpec {
            op: "retrograde",
            required: &[],
            optional: &["span"],
        },
        OpSpec {
            op: "invert",
            required: &[],
            optional: &["axis", "span"],
        },
        OpSpec {
            op: "stretch",
            required: &["factor"],
            optional: &["span"],
        },
        OpSpec {
            op: "set_meter",
            required: &["measure", "count", "unit"],
            optional: &[],
        },
        OpSpec {
            op: "insert_measures",
            required: &["at", "count"],
            optional: &[],
        },
        OpSpec {
            op: "remove_measures",
            required: &["first", "last"],
            optional: &[],
        },
        OpSpec {
            op: "insert",
            required: &["dur"],
            optional: &["after", "pitches", "position", "staff", "voice"],
        },
        OpSpec {
            op: "enter",
            required: &["dur"],
            optional: &[
                "at", "item", "pitches", "position", "staff", "voice", "chord",
            ],
        },
        OpSpec {
            op: "excerpt",
            required: &["ids"],
            optional: &[],
        },
        OpSpec {
            op: "paste",
            required: &["sheet"],
            optional: &["at", "item", "staff", "voice"],
        },
        OpSpec {
            op: "delete",
            required: &["id"],
            optional: &[],
        },
        OpSpec {
            op: "silence",
            required: &["id"],
            optional: &[],
        },
        OpSpec {
            op: "set_dur",
            required: &["id", "dur"],
            optional: &[],
        },
        OpSpec {
            op: "set_values",
            required: &["values"],
            optional: &[],
        },
        OpSpec {
            op: "set_pitches",
            required: &["id"],
            optional: &["pitches"],
        },
        OpSpec {
            op: "tie",
            required: &["id"],
            optional: &["tied"],
        },
        OpSpec {
            op: "set_marks",
            required: &["id"],
            optional: &["marks"],
        },
        OpSpec {
            op: "move_steps",
            required: &["id", "steps"],
            optional: &["pitch"],
        },
        OpSpec {
            op: "set_header",
            required: &[],
            optional: &["header"],
        },
        OpSpec {
            op: "set_page",
            required: &[],
            optional: &["page"],
        },
        OpSpec {
            op: "set_barline",
            required: &["measure", "kind"],
            optional: &[],
        },
        OpSpec {
            op: "set_break",
            required: &["measure", "kind"],
            optional: &[],
        },
        OpSpec {
            op: "tuplet",
            required: &["id", "num"],
            optional: &["numbase"],
        },
        OpSpec {
            op: "add_spanner",
            required: &["kind", "from", "to"],
            optional: &["join"],
        },
        OpSpec {
            op: "remove_spanner",
            required: &["kind", "from", "to"],
            optional: &[],
        },
        OpSpec {
            op: "beam",
            required: &["ids", "how"],
            optional: &[],
        },
        OpSpec {
            op: "set_beam_groups",
            required: &["measure"],
            optional: &["groups"],
        },
        OpSpec {
            op: "to_voice",
            required: &["ids", "voice"],
            optional: &[],
        },
        OpSpec {
            op: "set_key",
            required: &["measure", "key"],
            optional: &[],
        },
        OpSpec {
            op: "set_clef",
            required: &["at", "clef"],
            optional: &["staff"],
        },
        OpSpec {
            op: "set_ending",
            required: &["first", "last"],
            optional: &["label"],
        },
        OpSpec {
            op: "set_mark",
            required: &["measure", "kind"],
            optional: &[],
        },
        OpSpec {
            op: "set_repeat",
            required: &["measure"],
            optional: &["on"],
        },
        OpSpec {
            op: "set_multirests",
            required: &[],
            optional: &["on"],
        },
        OpSpec {
            op: "set_staff",
            required: &[],
            optional: &["staff", "lines", "label", "abbr", "transpose"],
        },
        OpSpec {
            op: "set_groups",
            required: &[],
            optional: &["groups"],
        },
        OpSpec {
            op: "add_control",
            required: &["kind", "on"],
            optional: &["text", "bpm"],
        },
        OpSpec {
            op: "remove_control",
            required: &["kind", "on"],
            optional: &[],
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Grid, Marks, Meter, Staff, Voice};

    fn pitch(step: Step, alter: i32, octave: i32) -> Pitch {
        Pitch {
            step,
            alter,
            octave,
            forced: false,
        }
    }

    fn sheet_of(pitches: &[Pitch], dur: Ratio) -> Sheet {
        Sheet {
            staves: vec![Staff {
                clef: "G2".into(),
                voices: vec![Voice {
                    items: pitches
                        .iter()
                        .map(|p| Item::Note {
                            id: 0,
                            pitches: vec![*p],
                            dur,
                            tie: false,
                            marks: Marks::default(),
                        })
                        .collect(),
                }],
                ..Staff::default()
            }],
            ..Default::default()
        }
    }

    /// A tie is kept by every edit that leaves it two notes of one pitch,
    /// and dropped by every one that does not: a note between the two, the
    /// second gone or silenced, either moved off the other's pitch.
    #[test]
    fn an_edit_that_parts_two_tied_notes_leaves_no_tie() {
        let c = pitch(Step::C, 0, 4);
        let mut sheet = sheet_of(&[c, c, c, c], Ratio::new(1, 4));
        sheet.assign_ids();
        let sheet = apply(sheet, &Op::Tie { id: 1, tied: true }).unwrap();
        let sheet = apply(sheet, &Op::Tie { id: 3, tied: true }).unwrap();
        let tied = |sheet: &Sheet| -> Vec<u64> {
            sheet.staves[0].voices[0]
                .items
                .iter()
                .filter(|i| matches!(i, Item::Note { tie: true, .. }))
                .map(Item::id)
                .collect()
        };
        assert_eq!(tied(&sheet), [1, 3]);
        let insert = |after: u64, pitches: Vec<Pitch>| Op::Insert {
            after: Some(after),
            dur: Ratio::new(1, 4),
            pitches,
            position: None,
            staff: 0,
            voice: 0,
        };
        // elsewhere: both stay
        assert_eq!(
            tied(&apply(sheet.clone(), &insert(2, vec![])).unwrap()),
            [1, 3]
        );
        // a rest, or another pitch, between the first pair: that tie goes
        assert_eq!(
            tied(&apply(sheet.clone(), &insert(1, vec![])).unwrap()),
            [3]
        );
        let d = pitch(Step::D, 0, 4);
        assert_eq!(
            tied(&apply(sheet.clone(), &insert(1, vec![d])).unwrap()),
            [3]
        );
        // the same pitch between them is what the first now ties into
        assert_eq!(
            tied(&apply(sheet.clone(), &insert(1, vec![c])).unwrap()),
            [1, 3]
        );
        // the second of a pair silenced, deleted, or moved off the pitch
        assert_eq!(
            tied(&apply(sheet.clone(), &Op::Silence { id: 2 }).unwrap()),
            [3]
        );
        assert_eq!(
            tied(&apply(sheet.clone(), &Op::Delete { id: 4 }).unwrap()),
            [1]
        );
        let moved = apply(
            sheet.clone(),
            &Op::MoveSteps {
                id: 4,
                steps: 1,
                pitch: None,
            },
        )
        .unwrap();
        assert_eq!(tied(&moved), [1]);
        // and the first of one
        let moved = apply(
            sheet.clone(),
            &Op::MoveSteps {
                id: 1,
                steps: 1,
                pitch: None,
            },
        )
        .unwrap();
        assert_eq!(tied(&moved), [3]);
        // a courtesy accidental is the same pitch still
        let forced = Pitch { forced: true, ..c };
        let courtesy = Op::SetPitches {
            id: 2,
            pitches: vec![forced],
        };
        assert_eq!(tied(&apply(sheet, &courtesy).unwrap()), [1, 3]);
    }

    #[test]
    fn an_interval_keeps_the_spelling_it_implies() {
        // A major third up from C is E, not F-flat: the notehead moves two
        // places and the accidental follows.
        let c = pitch(Step::C, 0, 4);
        assert_eq!(transpose_pitch(&c, 2, 4), pitch(Step::E, 0, 4));
        // A minor third up from C is E-flat -- same two steps, one semitone
        // less, so the alteration is where the difference lands.
        assert_eq!(transpose_pitch(&c, 2, 3), pitch(Step::E, -1, 4));
        // Up a semitone from B4 crosses into the next octave.
        let b = pitch(Step::B, 0, 4);
        assert_eq!(transpose_pitch(&b, 1, 1), pitch(Step::C, 0, 5));
        // Down a major second from C4 drops an octave on the staff.
        assert_eq!(transpose_pitch(&c, -1, -2), pitch(Step::B, -1, 3));
    }

    #[test]
    fn the_default_reading_of_a_semitone_count() {
        assert_eq!(default_steps(0), 0);
        assert_eq!(default_steps(4), 2); // a major third
        assert_eq!(default_steps(7), 4); // a fifth
        assert_eq!(default_steps(12), 7); // an octave
        assert_eq!(default_steps(-1), -1); // a semitone down is a step down
        assert_eq!(default_steps(-12), -7);
    }

    #[test]
    fn transpose_moves_every_note_and_sounds_the_interval() {
        let sheet = sheet_of(
            &[pitch(Step::C, 0, 4), pitch(Step::G, 0, 4)],
            Ratio::new(1, 4),
        );
        let out = apply(
            sheet,
            &Op::Transpose {
                semitones: 2,
                steps: None,
                span: Span::All,
            },
        )
        .expect("transposes");
        let voice = &out.staves[0].voices[0];
        assert_eq!(voice.items[0].pitches()[0], pitch(Step::D, 0, 4));
        assert_eq!(voice.items[1].pitches()[0], pitch(Step::A, 0, 4));
    }

    #[test]
    fn a_span_is_measured_by_the_grid_and_not_by_the_caller() {
        // Four quarter notes in 4/4 -- one per beat, all in measure 1 -- then
        // four more in measure 2. Asking for measure 2 must move only those.
        let sheet = sheet_of(&[pitch(Step::C, 0, 4); 8], Ratio::new(1, 4));
        let out = apply(
            sheet,
            &Op::Transpose {
                semitones: 12,
                steps: None,
                span: Span::Measures(2, 2),
            },
        )
        .expect("transposes");
        let voice = &out.staves[0].voices[0];
        assert_eq!(voice.items[3].pitches()[0].octave, 4, "still measure 1");
        assert_eq!(voice.items[4].pitches()[0].octave, 5, "measure 2 moved");
        assert_eq!(voice.items[7].pitches()[0].octave, 5);
    }

    #[test]
    fn the_same_span_names_different_notes_after_a_meter_change() {
        // Eight quarters, but measure 1 is 3/4: measure 2 then starts at the
        // fourth note rather than the fifth. This is the arithmetic a client
        // must not do for itself, and the case that catches it doing so.
        let mut sheet = sheet_of(&[pitch(Step::C, 0, 4); 8], Ratio::new(1, 4));
        sheet.grid = Grid::uniform(3, 4);
        let out = apply(
            sheet,
            &Op::Transpose {
                semitones: 12,
                steps: None,
                span: Span::Measures(2, 2),
            },
        )
        .expect("transposes");
        let voice = &out.staves[0].voices[0];
        assert_eq!(voice.items[2].pitches()[0].octave, 4, "still measure 1");
        assert_eq!(voice.items[3].pitches()[0].octave, 5, "measure 2 moved");
        assert_eq!(voice.items[6].pitches()[0].octave, 4, "measure 3 untouched");
    }

    #[test]
    fn an_irregular_first_bar_moves_every_span_after_it() {
        let mut sheet = sheet_of(&[pitch(Step::C, 0, 4); 8], Ratio::new(1, 4));
        sheet.grid = Grid {
            meters: vec![Meter {
                measure: 0,
                count: 4,
                unit: 4,
            }],
            // an anacrusis of one quarter
            irregular: vec![(0, Ratio::new(1, 4))],
            ..Grid::default()
        };
        let out = apply(
            sheet,
            &Op::Transpose {
                semitones: 12,
                steps: None,
                span: Span::Measures(1, 1),
            },
        )
        .expect("transposes");
        let voice = &out.staves[0].voices[0];
        assert_eq!(voice.items[0].pitches()[0].octave, 5, "the pickup note");
        assert_eq!(voice.items[1].pitches()[0].octave, 4, "measure 2 onward");
    }

    #[test]
    fn a_refused_operation_says_why_and_changes_nothing() {
        let sheet = sheet_of(&[pitch(Step::C, 0, 4)], Ratio::new(1, 4));
        let err = apply(
            sheet.clone(),
            &Op::Transpose {
                semitones: 1,
                steps: None,
                span: Span::Measures(4, 2),
            },
        )
        .expect_err("refuses a backwards range");
        assert!(err.contains("backwards"), "{err}");
        let err = apply(
            sheet,
            &Op::Transpose {
                semitones: 1,
                steps: None,
                span: Span::Measures(0, 1),
            },
        )
        .expect_err("refuses measure 0");
        assert!(err.contains("from 1"), "{err}");
    }

    #[test]
    fn an_operation_reads_from_its_json_form() {
        let op: Op = serde_json::from_str(
            r#"{"op": "transpose", "semitones": -3, "span": {"measures": [3, 10]}}"#,
        )
        .expect("parses");
        assert_eq!(
            op,
            Op::Transpose {
                semitones: -3,
                steps: None,
                span: Span::Measures(3, 10),
            }
        );
        // and the catalog names exactly what the form accepts
        let spec = catalog().iter().find(|s| s.op == "transpose").unwrap();
        assert_eq!(spec.required, &["semitones"]);
        assert_eq!(spec.optional, &["steps", "span"]);
    }
}
