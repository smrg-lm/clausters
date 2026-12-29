//! The edit verbs: what a hand does to one item.
//!
//! The same family as the operators -- a function from a sheet to a sheet, crossing
//! as data -- and the same reason they are here rather than in a client: a
//! standalone host opened on a saved multitrack has no client language in the
//! process, and the score it opens has to be editable there. So the arithmetic,
//! the validation and the refusals are all on this side, and a client
//! contributes the name it calls them by and nothing else.
//!
//! **An edit names its item by id, never by index.** An index moves the moment
//! anything before it is inserted or removed, so a caller holding one would be
//! addressing a different note after every edit but its own. The id is minted
//! once and travels with the item through every operation above.
//!
//! **Deleting and silencing are different acts** and are two verbs, because
//! confusing them is how time goes missing: [`delete`] takes the item out and
//! everything after it moves earlier by its value; [`silence`] leaves a rest of
//! the same length, so nothing moves at all. A caller who wanted the second and
//! got the first has a score that is shorter than it was and no obvious sign of
//! where.
//!
//! **Nothing here reaches the engraver.** An edit rewrites the model and the
//! page is engraved again from it, which is why the editing surface owes nothing
//! to what a layout engine's own editor can express -- inserting a measure and
//! splitting a voice are ordinary operations here and are not in that vocabulary
//! at all.

use super::model::{Header, Item, Marks, Pitch, Sheet, Spanner, Step};
use clausters_core::events::event::notation::over_a_run;
use clausters_core::math::ratio::Ratio;

/// Where a new item goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum At {
    /// Before everything in the voice.
    Start,
    /// Straight after the item with this id, in that item's own voice.
    After(u64),
}

/// The item `id` is not in this sheet -- the one refusal every verb here shares.
fn missing(id: u64) -> String {
    format!("no item with id {id} is in this score")
}

/// Write a new note, chord or rest into a voice.
///
/// Everything after it moves later by its value: inserting adds time, exactly
/// as writing a note into a bar of finished music does. An empty `pitches` is a
/// rest, which is the same distinction [`super::model::Item`] draws.
///
/// `staff` and `voice` say where a [`At::Start`] insertion goes; after an item,
/// the item's own voice is the answer and they are ignored.
///
/// # Errors
/// When the value is not positive, when the item to follow is not in the sheet,
/// or when the named staff or voice is not there.
pub fn insert(
    mut sheet: Sheet,
    at: At,
    pitches: Vec<Pitch>,
    dur: Ratio,
    staff: usize,
    voice: usize,
) -> Result<Sheet, String> {
    if !dur.is_positive() {
        return Err(format!("{dur} is not a length a written item can have"));
    }
    sheet.assign_ids();
    let id = sheet.mint();
    let item = if pitches.is_empty() {
        Item::Rest { id, dur }
    } else {
        Item::Note {
            id,
            pitches,
            dur,
            tie: false,
            marks: Marks::default(),
        }
    };
    let (si, vi, index) = match at {
        At::Start => (staff, voice, 0),
        At::After(after) => {
            let (si, vi, ii) = sheet.locate(after).ok_or_else(|| missing(after))?;
            (si, vi, ii + 1)
        }
    };
    let voice = sheet
        .staves
        .get_mut(si)
        .and_then(|s| s.voices.get_mut(vi))
        .ok_or_else(|| format!("this score has no voice {vi} on staff {si}"))?;
    voice.items.insert(index, item);
    Ok(sheet)
}

/// **Write a note, chord or rest over a stretch of one voice**, as note entry
/// does: `[at, at + dur)` of voice `voice` on staff `staff` becomes the new
/// item, and **nothing else moves** -- the measures keep their length and
/// every other item its time. This is what [`insert`] is not: an insertion
/// adds time, an entry replaces it.
///
/// What the stretch covered goes. A note it starts inside keeps the part
/// before it, and one it ends inside leaves a rest for the part after, so
/// the voice is as long as it was or, where the entry ran past its end,
/// longer by what was written. A voice that ends before `at` is padded with a
/// rest to it, and a voice the staff does not have yet is made -- which is
/// how a second voice is written against a first. `dur` is what the value
/// lasts where it starts, `1/12` for an eighth of a triplet, and **the value is
/// distributed over what follows** ([`spread`](super::spread)): past the end of
/// a tuplet it goes on as a tied item in the proportion there. A barline cuts
/// no item, the page writing one across it as tied parts; what would pass the
/// end of the last measure is not written, and no measure is added.
///
/// An empty `pitches` is a rest.
///
/// # Errors
/// When the value is not positive, `at` is before the start, or the staff is
/// not there.
pub fn enter(
    mut sheet: Sheet,
    staff: usize,
    voice: usize,
    at: Ratio,
    pitches: Vec<Pitch>,
    dur: Ratio,
) -> Result<Sheet, String> {
    if !dur.is_positive() {
        return Err(format!("{dur} is not a length a written item can have"));
    }
    sheet.assign_ids();
    let id = sheet.mint();
    let item = if pitches.is_empty() {
        Item::Rest { id, dur }
    } else {
        Item::Note {
            id,
            pitches,
            dur,
            tie: false,
            marks: Marks::default(),
        }
    };
    super::tuplet::write_over(&mut sheet, (staff, voice), at, item)?;
    Ok(sheet)
}

/// **Where the item `id` starts**, in whole notes from the start of the score.
pub fn onset(sheet: &Sheet, id: u64) -> Option<Ratio> {
    let (si, vi, ii) = sheet.locate(id)?;
    Some(
        sheet.staves[si].voices[vi].items[..ii]
            .iter()
            .fold(Ratio::ZERO, |acc, item| acc + item.dur()),
    )
}

/// **Add a pitch to the chord that starts at `at`** in voice `voice` of staff
/// `staff` -- how a chord is built during note entry. Nothing moves; a pitch
/// the chord already holds changes nothing.
///
/// # Errors
/// When no note of that voice starts at `at`: a rest has no chord to add to.
pub fn add_to_chord(
    mut sheet: Sheet,
    staff: usize,
    voice: usize,
    at: Ratio,
    pitch: Pitch,
) -> Result<Sheet, String> {
    sheet.assign_ids();
    let items = sheet
        .staves
        .get_mut(staff)
        .and_then(|s| s.voices.get_mut(voice))
        .map(|v| &mut v.items)
        .ok_or_else(|| format!("this score has no voice {voice} on staff {staff}"))?;
    let mut onset = Ratio::ZERO;
    for item in items.iter_mut() {
        if onset == at {
            let Item::Note { pitches, .. } = item else {
                break;
            };
            if !pitches.contains(&pitch) {
                pitches.push(pitch);
                pitches.sort_by_key(Pitch::midi);
            }
            return Ok(sheet);
        }
        onset = onset + item.dur();
        if onset > at {
            break;
        }
    }
    Err(format!(
        "no note of voice {voice} on staff {staff} starts at {at}, so there is no chord to add to"
    ))
}

/// **The pitch the letter `step` names, in the octave nearest `near`** --
/// what typing a letter during note entry writes at `at`: the note closest to
/// the one before it, the alteration of the key in force there on it. With nothing before it,
/// the octave is the one the staff's clef sits in the middle of.
///
/// # Errors
/// When there is no such staff.
pub fn pitch_near(
    sheet: &Sheet,
    staff: usize,
    at: Ratio,
    step: Step,
    near: Option<Pitch>,
) -> Result<Pitch, String> {
    let near = match near {
        Some(pitch) => pitch,
        // the middle line of the staff
        None => pitch_when(sheet, staff, at, -4)?,
    };
    let key = sheet.key_at(sheet.grid.position(at).0);
    let from = near.octave * 7 + near.step.index();
    // the ladder index of the letter nearest `from`: at most three steps away
    let offset = (step.index() - near.step.index()).rem_euclid(7);
    let ladder = if offset <= 3 {
        from + offset
    } else {
        from + offset - 7
    };
    Ok(Pitch {
        step,
        alter: super::mei::key_alteration(key, step),
        octave: ladder.div_euclid(7),
        forced: false,
    })
}

/// Take an item out. Everything after it in that voice moves earlier by its
/// value -- see [`silence`] for the other thing this could mean.
pub fn delete(mut sheet: Sheet, id: u64) -> Result<Sheet, String> {
    sheet.assign_ids();
    let (si, vi, ii) = sheet.locate(id).ok_or_else(|| missing(id))?;
    sheet.staves[si].voices[vi].items.remove(ii);
    // A slur that ended on it goes with it: the alternative is a score that
    // cannot be engraved because of a note the caller meant to remove.
    super::operators::prune_spanners(&mut sheet);
    Ok(sheet)
}

/// Turn an item into a rest of the same length. Nothing moves. What is written
/// over a run of notes goes on over those left of it (`over_a_run`): one that
/// started or ended on the item does on the note next to it inside, and one
/// left with no more than a note goes.
pub fn silence(mut sheet: Sheet, id: u64) -> Result<Sheet, String> {
    sheet.assign_ids();
    let (si, vi, ii) = sheet.locate(id).ok_or_else(|| missing(id))?;
    let items = &mut sheet.staves[si].voices[vi].items;
    let was_note = items[ii].sounds();
    items[ii] = items[ii].silenced();
    let place = |id: u64| items.iter().position(|item| item.id() == id);
    sheet.spanners.retain_mut(|spanner| {
        let ends_here = spanner.from == id || spanner.to == id;
        if !was_note || !ends_here || spanner.from == spanner.to || !over_a_run(&spanner.kind) {
            return true;
        }
        let (Some(from), Some(to)) = (place(spanner.from), place(spanner.to)) else {
            return true;
        };
        if from > to {
            return true;
        }
        let mut left = items[from..=to].iter().filter(|item| item.sounds());
        let (Some(first), Some(last)) = (left.next(), left.next_back()) else {
            return false;
        };
        (spanner.from, spanner.to) = (first.id(), last.id());
        true
    });
    Ok(sheet)
}

/// Give an item a different length, `dur` being what it lasts where it is:
/// [`set_values`] of one item, in the score's time.
pub fn set_dur(mut sheet: Sheet, id: u64, dur: Ratio) -> Result<Sheet, String> {
    if !dur.is_positive() {
        return Err(format!("{dur} is not a length a written item can have"));
    }
    sheet.assign_ids();
    let (staff, voice, _) = sheet.locate(id).ok_or_else(|| missing(id))?;
    let at = onset(&sheet, id).ok_or_else(|| missing(id))?;
    let scale = super::tuplet::scale_at(&sheet, staff, voice, at);
    set_values(sheet, &[(id, dur / scale)])
}

/// **Give items other written values**, which is writing each again where it
/// is, as [`enter`] does: a longer one takes the place of what follows, up to
/// the end of the last measure, a shorter one leaves a rest, and nothing else
/// moves. The ids, the pitches, the marks and the slurs stay.
///
/// Of several, each starts where it did, or where the one before it now ends
/// when that is later: a run made longer goes on over what follows the run,
/// and none of it is lost to its own first note.
///
/// A value is as it is written, `1/8` for an eighth of a triplet. What moves
/// the rest of the music with it is a transformation, [`super::stretch`].
///
/// # Errors
/// When a value is not positive, or no item has one of the ids.
pub fn set_values(mut sheet: Sheet, values: &[(u64, Ratio)]) -> Result<Sheet, String> {
    sheet.assign_ids();
    let mut written = Vec::new();
    for &(id, value) in values {
        if !value.is_positive() {
            return Err(format!("{value} is not a length a written item can have"));
        }
        let (staff, voice, index) = sheet.locate(id).ok_or_else(|| missing(id))?;
        let at = onset(&sheet, id).ok_or_else(|| missing(id))?;
        let item = sheet.staves[staff].voices[voice].items[index].clone();
        written.push(((staff, voice), at, item, value));
    }
    written.sort_by_key(|(voice, at, ..)| (*voice, *at));
    let (spanners, controls) = (sheet.spanners.clone(), sheet.controls.clone());
    let points = super::operators::points(&sheet);
    let mut ended = None;
    for (place, at, item, value) in written {
        let at = match ended {
            Some((before, end)) if before == place => at.max(end),
            _ => at,
        };
        let (staff, voice) = place;
        let laid = super::tuplet::spread(&sheet, staff, voice, at, value);
        // past the last measure there is nowhere to write it
        let end = laid.last().map_or(at, |(from, dur)| *from + *dur);
        ended = Some((place, end));
        let dur = value * super::tuplet::scale_at(&sheet, staff, voice, at);
        super::tuplet::write_over(&mut sheet, place, at, item.with_dur(dur))?;
    }
    // what was written on an item that one before it covered for a moment:
    // the tuplets are the ones there now, and the others follow their items
    let tuplet = |s: &super::Spanner| s.kind == super::tuplet::TUPLET;
    let now = std::mem::replace(&mut sheet.spanners, spanners);
    sheet.spanners.retain(|s| !tuplet(s));
    sheet.spanners.extend(now.into_iter().filter(tuplet));
    sheet.controls = controls;
    super::operators::settle_points(&mut sheet, &points);
    super::operators::prune_spanners(&mut sheet);
    Ok(sheet)
}

/// Give an item different pitches -- one for a note, several for a chord, none
/// to make it a rest (which is [`silence`], reached the other way).
///
/// The value and the id are kept, so this is the same item newly spelled rather
/// than a replacement: a caller holding the id still holds it.
pub fn set_pitches(mut sheet: Sheet, id: u64, pitches: Vec<Pitch>) -> Result<Sheet, String> {
    sheet.assign_ids();
    let (si, vi, ii) = sheet.locate(id).ok_or_else(|| missing(id))?;
    let item = &mut sheet.staves[si].voices[vi].items[ii];
    let dur = item.dur();
    *item = if pitches.is_empty() {
        Item::Rest { id, dur }
    } else {
        match item {
            Item::Note { tie, marks, .. } => Item::Note {
                id,
                pitches,
                dur,
                tie: *tie,
                marks: marks.clone(),
            },
            Item::Rest { .. } => Item::Note {
                id,
                pitches,
                dur,
                tie: false,
                marks: Marks::default(),
            },
        }
    };
    Ok(sheet)
}

/// Tie an item into the one after it, or untie it.
///
/// This is the tie a caller *writes* -- the note goes on sounding through the
/// next item -- and it is stored. The ties an emitter adds where a value crosses
/// a barline are made from the projection and never stored, so the two compose
/// instead of overwriting each other.
///
/// **A tie joins two notes of the same pitch** -- that is what a tie is, as
/// against a slur -- so one asked to join a note to a different pitch is refused
/// here, at the verb. Written anyway it engraves as nothing: the emitter puts
/// out the `@tie`, the engraver cannot match it, and the only sign is a warning
/// on a stream no client shows. A chord may tie partially (one of its pitches
/// held over), so what is required is that the two share *a* pitch, not all of
/// them.
///
/// # Errors
/// When the item is a rest (nothing sounds through a silence), is the last in
/// its voice (there is nothing to tie into), or the next item shares no pitch
/// with it -- each saying which.
pub fn tie(mut sheet: Sheet, id: u64, tied: bool) -> Result<Sheet, String> {
    sheet.assign_ids();
    let (si, vi, ii) = sheet.locate(id).ok_or_else(|| missing(id))?;
    let items = &mut sheet.staves[si].voices[vi].items;
    if tied {
        let Some(next) = items.get(ii + 1) else {
            return Err(format!(
                "item {id} is the last in its voice, so there is nothing after it \
                 to tie into"
            ));
        };
        let (here, there) = (items[ii].pitches(), next.pitches());
        if !here.is_empty() && !here.iter().any(|p| there.contains(p)) {
            return Err(format!(
                "item {id} would tie {} into {}, and a tie joins two notes of \
                 the same pitch -- a line between different ones is a slur",
                spell(here),
                spell(there),
            ));
        }
    }
    match &mut items[ii] {
        Item::Note { tie: t, .. } => *t = tied,
        Item::Rest { .. } => {
            return Err(format!("item {id} is a rest, and a rest ties into nothing"));
        }
    }
    Ok(sheet)
}

/// **A tie that has nothing to tie into is no tie.** A tie is a fact about two
/// items -- this one sounds on through the next -- and it is stored on the
/// first alone, so whatever changes what follows it changes what the tie
/// says: a note inserted between the two, the second deleted or made a rest,
/// either moved off the other's pitch. Each of those leaves a flag that names
/// a tie the page cannot draw, and the engraver says so on a stream no
/// client shows, at every engraving from then on.
///
/// So the rule [`tie`] refuses by is kept after every edit and after a
/// reading: a tie stays where the next item of the voice shares a pitch with
/// this one -- the letter, the alteration and the octave, whether or not its
/// accidental is printed -- and is dropped where it does not.
///
/// The pitches a tie names ([`super::Marks::tied`]) are settled the same
/// way: a name the next item does not share goes, a tie left naming none
/// goes with it, and one naming every pitch the two share names none, which
/// says the same.
pub fn settle_ties(sheet: &mut Sheet) {
    for voice in sheet.voices_mut() {
        for index in 0..voice.items.len() {
            let next = voice.items.get(index + 1).cloned();
            let Item::Note {
                tie,
                pitches,
                marks,
                ..
            } = &mut voice.items[index]
            else {
                continue;
            };
            let shared: Vec<Pitch> = match &next {
                Some(next) => pitches
                    .iter()
                    .filter(|p| next.pitches().iter().any(|q| p.same_note(q)))
                    .copied()
                    .collect(),
                None => Vec::new(),
            };
            let named = !marks.tied.is_empty();
            marks.tied.retain(|p| shared.iter().any(|q| p.same_note(q)));
            let all = shared
                .iter()
                .all(|p| marks.tied.iter().any(|q| p.same_note(q)));
            if shared.is_empty() || (named && marks.tied.is_empty()) {
                *tie = false;
            }
            if !*tie || all {
                marks.tied.clear();
            }
        }
    }
}

/// Pitches as a reader would name them, for a refusal that has to say which
/// two it was asked to join. A rest has none and says so.
fn spell(pitches: &[Pitch]) -> String {
    if pitches.is_empty() {
        return "a rest".to_string();
    }
    pitches
        .iter()
        .map(|p| {
            let sign = match p.alter {
                0 => "",
                1 => "#",
                -1 => "b",
                2 => "##",
                -2 => "bb",
                _ => "?",
            };
            format!("{}{sign}{}", p.step.pname(), p.octave)
        })
        .collect::<Vec<_>>()
        .join("+")
}

/// Give an item the marks it carries: articulations, a dynamic, an ornament,
/// whether it is a grace note, a forced stem, and how long it sounds as against
/// how long it is written.
///
/// It replaces rather than merges, which is the honest shape for something a
/// caller holds whole: reading the marks, changing one and sending them back is
/// two calls and no ambiguity, where a merge would leave no way to *remove* a
/// mark at all.
///
/// # Errors
/// When the item is not in the sheet, or is a rest -- a rest has no pitch to
/// articulate and nothing to say about how long it sounds.
pub fn set_marks(mut sheet: Sheet, id: u64, marks: Marks) -> Result<Sheet, String> {
    sheet.assign_ids();
    let (si, vi, ii) = sheet.locate(id).ok_or_else(|| missing(id))?;
    match &mut sheet.staves[si].voices[vi].items[ii] {
        Item::Note { marks: m, .. } => *m = marks,
        Item::Rest { .. } => {
            return Err(format!(
                "item {id} is a rest, and a rest carries no articulation, dynamic \
                 or sounding length"
            ));
        }
    }
    Ok(sheet)
}

/// Write something between two notes: a slur, a crescendo, a diminuendo.
///
/// It cannot go on an item because it has two ends, so it goes on the sheet
/// beside the staves. Adding the same one twice changes nothing, which is what
/// makes a caller resending its state harmless.
///
/// # Errors
/// When either end is not in the sheet. A spanner pointing at a note that is
/// not there would be a mark that never appears and no reason why.
pub fn add_spanner(mut sheet: Sheet, kind: &str, from: u64, to: u64) -> Result<Sheet, String> {
    sheet.assign_ids();
    for id in [from, to] {
        if sheet.locate(id).is_none() {
            return Err(missing(id));
        }
    }
    if kind == super::tuplet::TUPLET {
        return Err("a tuplet is made by dividing an item, with `tuplet`".to_string());
    }
    if from == to {
        return Err(
            "a slur or a hairpin runs between two notes, not from one to \
                    itself"
                .to_string(),
        );
    }
    if !super::mei::SPANNERS.contains(&kind) {
        return Err(format!(
            "there is no line called {kind} between two notes; it is one of {}",
            super::mei::SPANNERS.join(", ")
        ));
    }
    // **Two notes alternating** are two notes of one value, side by side in
    // one voice: what the page writes as one tremolo of their two values.
    if kind == "ftrem" {
        let (Some((si, vi, a)), Some((sj, vj, b))) = (sheet.locate(from), sheet.locate(to)) else {
            return Err(missing(from));
        };
        let items = &sheet.staves[si].voices[vi].items;
        let next = (si, vi, a + 1) == (sj, vj, b);
        if !next || !items[a].sounds() || !items[b].sounds() || items[a].dur() != items[b].dur() {
            return Err(
                "a tremolo between two notes joins two notes of one value, one right \
                 after the other in one voice"
                    .to_string(),
            );
        }
    }
    let spanner = Spanner {
        kind: kind.to_string(),
        from,
        to,
        join: None,
        ratio: None,
    };
    // the same line again, whatever it says of its join
    let held = sheet
        .spanners
        .iter()
        .any(|s| s.kind == spanner.kind && s.from == from && s.to == to);
    if !held {
        sheet.spanners.push(spanner);
    }
    Ok(sheet)
}

/// **Say whether the slur from `from` to `to` joins its notes**: `Some(true)`
/// one line with no new attack, `Some(false)` each note attacked, `None` as a
/// slur written before it was said.
///
/// # Errors
/// When the sheet has no such slur.
pub fn join_slur(
    mut sheet: Sheet,
    from: u64,
    to: u64,
    join: Option<bool>,
) -> Result<Sheet, String> {
    let slur = sheet
        .spanners
        .iter_mut()
        .find(|s| s.kind == "slur" && s.from == from && s.to == to)
        .ok_or_else(|| format!("there is no slur from item {from} to item {to}"))?;
    slur.join = join;
    Ok(sheet)
}

/// Take back what [`add_spanner`] wrote. Removing one that is not there changes
/// nothing rather than refusing, since the state a caller asked for holds.
///
/// A tuplet taken back leaves its first item, as long as all of it was.
pub fn remove_spanner(mut sheet: Sheet, kind: &str, from: u64, to: u64) -> Result<Sheet, String> {
    if kind == super::tuplet::TUPLET {
        return Ok(super::tuplet::dissolve(sheet, from, to));
    }
    sheet
        .spanners
        .retain(|s| !(s.kind == kind && s.from == from && s.to == to));
    Ok(sheet)
}

/// Move items to another voice on the same staff, leaving rests where they were.
///
/// How two lines written as one come apart. The items keep their ids and their
/// place in time -- a rest of each one's length holds the gap open in the voice
/// it left -- so nothing before or after either line moves, and a caller's ids
/// still name the same notes.
///
/// The target voice is created when it is not there yet, and the moved items
/// land in it at the moment they were already sounding at, over what it held
/// there, as an entry does ([`enter`]).
///
/// # Errors
/// When any of the ids is missing, or when they are not all in one voice: a
/// move that started from two places would have two answers for what to leave
/// behind.
pub fn to_voice(mut sheet: Sheet, ids: &[u64], target: usize) -> Result<Sheet, String> {
    sheet.assign_ids();
    if ids.is_empty() {
        return Ok(sheet);
    }
    let mut located = Vec::new();
    for &id in ids {
        located.push((id, sheet.locate(id).ok_or_else(|| missing(id))?));
    }
    let (si, vi, _) = located[0].1;
    if located.iter().any(|(_, (s, v, _))| *s != si || *v != vi) {
        return Err(
            "these items are not all in one voice, so there is no single voice \
             for them to leave"
                .to_string(),
        );
    }
    if target == vi {
        return Err(format!("voice {target} is the voice these items are in"));
    }

    // **The item keeps its id and the rest left behind is given a new one.** A
    // caller holding the id is holding the *note*, and it is the note that
    // moved; the silence is a new thing this edit invented. Left sharing the
    // id, two items answered to it and every later edit reached whichever came
    // first -- the rest -- so selecting the moved note and lengthening it
    // lengthened a silence in the other voice.
    super::tuplet::move_to_voice(&mut sheet, si, (vi, target), ids)?;
    Ok(sheet)
}

/// **Change the clef of `staff` at `at`** -- whole notes from the start -- to
/// `clef` (`"G2"`, `"F4"`, `"C3"`); at the start it is the staff's own, and
/// `none` takes a change back.
///
/// # Errors
/// When there is no such staff, or the clef is not one.
pub fn set_clef(mut sheet: Sheet, staff: usize, at: Ratio, clef: &str) -> Result<Sheet, String> {
    let own = sheet
        .staves
        .get_mut(staff)
        .ok_or_else(|| format!("this score has no staff {staff}"))?;
    own.clefs.retain(|(t, _)| *t != at);
    if clef == "none" {
        return Ok(sheet);
    }
    if !CLEFS.contains(&clef) {
        return Err(format!(
            "there is no clef called {clef}; it is one of {}",
            CLEFS.join(", ")
        ));
    }
    if at.is_zero() {
        own.clef = clef.to_string();
    } else {
        own.clefs.push((at, clef.to_string()));
        own.clefs.sort();
    }
    Ok(sheet)
}

/// The clefs a staff may take: the treble and the bass, the soprano, alto,
/// tenor and baritone C clefs, and the French violin clef.
pub const CLEFS: [&str; 7] = ["G2", "F4", "C1", "C3", "C4", "F3", "G1"];

/// **What a staff is**: how many lines it has (`Some(0)` is the five of the
/// default), what it is called and its short name, and how far what sounds is
/// from what is written, in semitones. What is left out stays as it is.
///
/// # Errors
/// When there is no such staff, or it is asked for no lines or more than five.
pub fn set_staff(
    mut sheet: Sheet,
    staff: usize,
    lines: Option<u8>,
    label: Option<String>,
    abbr: Option<String>,
    transpose: Option<i32>,
) -> Result<Sheet, String> {
    let own = sheet
        .staves
        .get_mut(staff)
        .ok_or_else(|| format!("this score has no staff {staff}"))?;
    if let Some(lines) = lines {
        if lines > 5 {
            return Err(format!("a staff has one to five lines, not {lines}"));
        }
        own.lines = (lines != 0 && lines != 5).then_some(lines);
    }
    if let Some(label) = label {
        own.label = label;
    }
    if let Some(abbr) = abbr {
        own.abbr = abbr;
    }
    if let Some(transpose) = transpose {
        own.transpose = transpose;
    }
    Ok(sheet)
}

/// **How the staves are grouped**, whole: each group from its first staff to
/// its last under a `brace`, a `bracket` or a `line`. None is the default.
///
/// # Errors
/// When a group names a staff the score does not have, runs backwards, has no
/// sign MEI names, or overlaps another without one inside the other.
pub fn set_groups(mut sheet: Sheet, groups: Vec<super::model::Group>) -> Result<Sheet, String> {
    for group in &groups {
        if group.first > group.last || group.last >= sheet.staves.len() {
            return Err(format!(
                "staves {} to {} are no group of this score's",
                group.first, group.last
            ));
        }
        if !["brace", "bracket", "line"].contains(&group.symbol.as_str()) {
            return Err(format!(
                "a group is joined by a brace, a bracket or a line, not {}",
                group.symbol
            ));
        }
    }
    for a in &groups {
        for b in &groups {
            let crosses = a.first < b.first && b.first <= a.last && a.last < b.last;
            if crosses {
                return Err("two groups overlap without one inside the other".to_string());
            }
        }
    }
    sheet.groups = groups;
    Ok(sheet)
}

/// **Write a tempo mark, a direction or a rehearsal mark** at the item `on`:
/// `kind` `tempo`, `dir` or `reh`, what it says, and a tempo's speed in
/// quarter notes a minute. It replaces one of its kind already there.
///
/// # Errors
/// When the item is not there, the kind is none of those, or a tempo's speed
/// is not a speed.
pub fn add_control(
    mut sheet: Sheet,
    kind: &str,
    on: u64,
    text: String,
    bpm: Option<f64>,
) -> Result<Sheet, String> {
    sheet.assign_ids();
    if sheet.locate(on).is_none() {
        return Err(missing(on));
    }
    if !["tempo", "dir", "reh"].contains(&kind) {
        return Err(format!(
            "there is nothing called {kind} written at a point; it is tempo, dir or reh"
        ));
    }
    if let Some(bpm) = bpm
        && !(bpm.is_finite() && bpm > 0.0)
    {
        return Err(format!("{bpm} is not a tempo"));
    }
    sheet.controls.retain(|c| !(c.kind == kind && c.on == on));
    sheet.controls.push(super::model::Control {
        kind: kind.to_string(),
        on,
        text,
        bpm: bpm.filter(|_| kind == "tempo"),
    });
    Ok(sheet)
}

/// Take back what [`add_control`] wrote at `on`. Taking back one that is not
/// there changes nothing.
pub fn remove_control(mut sheet: Sheet, kind: &str, on: u64) -> Result<Sheet, String> {
    sheet.controls.retain(|c| !(c.kind == kind && c.on == on));
    Ok(sheet)
}

/// Write what is above the music: the title, and who wrote it.
///
/// It **replaces** rather than merges, as [`set_marks`] does and for the same
/// reason: with a merge there would be no way to clear a field at all, since an
/// omitted one and an emptied one look identical on the wire.
///
/// # Errors
/// Never -- a header is text and there is nothing to refuse.
pub fn set_header(mut sheet: Sheet, header: Header) -> Result<Sheet, String> {
    sheet.header = header;
    Ok(sheet)
}

/// Lay the score out on `page` -- the paper, the margins, the staff size --
/// or, with `None`, on nothing anybody chose: the default.
///
/// # Errors
/// When the engraver could not take the setup ([`super::PageSetup::check`]).
pub fn set_page(mut sheet: Sheet, page: Option<super::PageSetup>) -> Result<Sheet, String> {
    if let Some(page) = &page {
        page.check()?;
    }
    sheet.page = page;
    Ok(sheet)
}

/// Give a measure a barline other than the ordinary single one: a right
/// barline, or with `rptstart` a repeat that opens at the measure -- its left
/// barline, as MEI writes one, so a repeat can open the score.
///
/// `measure` is 1-based, as everywhere a caller names one. Each side replaces
/// only itself, so a measure can open a repeat and close one. `single` removes
/// the overrides rather than storing one, so the state a caller asks for is
/// the state it gets and a sheet never carries a note saying "ordinary".
///
/// # Errors
/// When the measure number is 0, or the kind is not one MEI draws.
pub fn set_barline(mut sheet: Sheet, measure: usize, kind: &str) -> Result<Sheet, String> {
    let index = measure_index(measure)?;
    const KINDS: [&str; 7] = [
        "single", "end", "rptstart", "rptend", "rptboth", "dbl", "invis",
    ];
    if !KINDS.contains(&kind) {
        return Err(format!(
            "there is no barline called {kind}; it is one of {}",
            KINDS.join(", ")
        ));
    }
    // a start repeat is the measure's left barline and any other its right
    // one, so each replaces only its own side; `single` gives back both
    let left = |k: &str| k == "rptstart";
    sheet
        .grid
        .barlines
        .retain(|(m, k)| *m != index || (kind != "single" && left(k) != left(kind)));
    if kind != "single" {
        sheet.grid.barlines.push((index, kind.to_string()));
        sheet.grid.barlines.sort();
    }
    Ok(sheet)
}

/// Break the system or the page before a measure.
///
/// This is layout, and it is an edit for the reason a forced stem is one: the
/// engraver breaks lines wherever they fit, and a break somebody *chose* is a
/// statement about the page. `none` takes it back.
///
/// # Errors
/// When the measure number is 0, or the kind is not `system`, `page` or `none`.
pub fn set_break(mut sheet: Sheet, measure: usize, kind: &str) -> Result<Sheet, String> {
    let index = measure_index(measure)?;
    if !["system", "page", "none"].contains(&kind) {
        return Err(format!(
            "there is no break called {kind}; it is system, page or none"
        ));
    }
    sheet.grid.breaks.retain(|(m, _)| *m != index);
    if kind != "none" {
        sheet.grid.breaks.push((index, kind.to_string()));
        sheet.grid.breaks.sort();
    }
    Ok(sheet)
}

/// A measure a caller named, as the grid indexes them.
fn measure_index(measure: usize) -> Result<usize, String> {
    measure
        .checked_sub(1)
        .ok_or_else(|| "measures are numbered from 1, so there is no measure 0".to_string())
}

/// Move an item along the staff by `steps` **diatonic** places, up when
/// positive -- what dragging a note on the page is.
///
/// The arrival takes the alteration the **key in force at the item** writes on
/// the letter it lands on, which is what reading in a key means: dragging a note onto a B in E flat
/// gives a B flat, not a B natural, and nobody has to say so. That is the
/// difference between this and [`super::Op::Transpose`], which moves by a named
/// *interval* and keeps the alteration the arithmetic implies.
///
/// By whole octaves a pitch keeps its letter, and with it the sign it has; on
/// another letter a sign the writer forced is left behind, as one it was not
/// written for.
///
/// A chord moves whole, or one pitch of it where `pitch` names its place
/// among the item's pitches (from 0) -- what the page names `n7-p1`, the
/// first ([`super::pitch_index`]).
///
/// # Errors
/// When no item has that id, or it is a rest -- a rest has no pitch to move, and
/// silently doing nothing would read as a gesture that failed to register.
pub fn move_steps(
    mut sheet: Sheet,
    id: u64,
    steps: i32,
    pitch: Option<usize>,
) -> Result<Sheet, String> {
    sheet.assign_ids();
    let (Some((si, vi, ii)), Some(at)) = (sheet.locate(id), onset(&sheet, id)) else {
        return Err(format!("no item on this sheet has the id {id}"));
    };
    let key = sheet.key_at(sheet.grid.position(at).0).to_owned();
    let item = &mut sheet.staves[si].voices[vi].items[ii];
    let Item::Note { pitches, .. } = item else {
        return Err(format!(
            "item {id} is a rest, and a rest has no pitch to move along the staff"
        ));
    };
    if let Some(k) = pitch
        && k >= pitches.len()
    {
        return Err(format!(
            "item {id} has {} pitches, and no pitch {}",
            pitches.len(),
            k + 1
        ));
    }
    let only = pitch;
    for (k, pitch) in pitches.iter_mut().enumerate() {
        if only.is_some_and(|only| only != k) {
            continue;
        }
        let from = (pitch.step.index() as usize, pitch.alter, pitch.octave);
        let signed = |step: usize| super::mei::key_alteration(&key, Step::ALL[step]);
        let (step, alter, octave) =
            clausters_core::events::event::notation::stepped(from, steps, signed);
        *pitch = Pitch {
            step: Step::ALL[step],
            alter,
            octave,
            forced: pitch.forced && steps % 7 == 0,
        };
    }
    Ok(sheet)
}

/// The pitch a **staff position** names on `staff`: what a place on the page
/// means, once the clef and the key are known.
///
/// `position` is whole diatonic steps from the staff's **top line**, positive
/// upward -- the coordinate a gesture on the page reports, because it is the one
/// thing a renderer can measure without knowing any notation.
///
/// This is where the rest of it is known, and it is here rather than in a
/// client for the ordinary reason: a client working it out for itself is a
/// second answer to a question the engraver already answered, and the two would
/// disagree the first time somebody wrote a C clef. The alteration comes from
/// the key signature, so clicking a B in E flat writes a B flat.
///
/// # Errors
/// When there is no such staff.
pub fn pitch_at(sheet: &Sheet, staff: usize, position: i32) -> Result<Pitch, String> {
    pitch_when(sheet, staff, Ratio::ZERO, position)
}

/// [`pitch_at`] **at a time**, `at` whole notes from the start: the clef and
/// the key in force there read the place.
///
/// # Errors
/// When there is no such staff.
pub fn pitch_when(sheet: &Sheet, staff: usize, at: Ratio, position: i32) -> Result<Pitch, String> {
    let clef = sheet
        .staves
        .get(staff)
        .map(|s| s.clef_at(at))
        .ok_or_else(|| format!("this score has no staff {staff}"))?;
    let key = sheet.key_at(sheet.grid.position(at).0);
    // A clef puts one pitch on one line, counted from the bottom. The top line
    // is line 5, two diatonic steps above line 4, and so on up.
    let (shape, line) = clef.split_at(1);
    let line: i32 = line.parse().unwrap_or(2);
    let (step, octave) = match shape {
        "F" => (Step::F, 3),
        "C" => (Step::C, 4),
        _ => (Step::G, 4),
    };
    // One continuous diatonic ladder, so a position is plain arithmetic on it.
    let ladder = octave * 7 + step.index() + (5 - line) * 2 + position;
    let step = Step::ALL[ladder.rem_euclid(7) as usize];
    Ok(Pitch {
        step,
        alter: super::mei::key_alteration(key, step),
        octave: ladder.div_euclid(7),
        forced: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Staff, Step, Voice};

    fn c4() -> Pitch {
        Pitch {
            step: Step::C,
            alter: 0,
            octave: 4,
            forced: false,
        }
    }

    /// Three quarter notes, ids 1..3.
    fn three() -> Sheet {
        let mut sheet = Sheet {
            staves: vec![Staff {
                clef: "G2".into(),
                voices: vec![Voice {
                    items: (0..3)
                        .map(|_| Item::Note {
                            id: 0,
                            pitches: vec![c4()],
                            dur: Ratio::new(1, 4),
                            tie: false,
                            marks: Marks::default(),
                        })
                        .collect(),
                }],
                ..Staff::default()
            }],
            ..Default::default()
        };
        sheet.assign_ids();
        sheet
    }

    fn items(sheet: &Sheet) -> &[Item] {
        &sheet.staves[0].voices[0].items
    }

    #[test]
    fn deleting_takes_time_out_and_silencing_does_not() {
        let sheet = three();
        let before = sheet.len();
        let id = items(&sheet)[1].id();

        let gone = delete(sheet.clone(), id).unwrap();
        assert_eq!(items(&gone).len(), 2);
        assert_eq!(gone.len(), before - Ratio::new(1, 4));

        let quiet = silence(sheet, id).unwrap();
        assert_eq!(items(&quiet).len(), 3);
        assert_eq!(quiet.len(), before);
        // and it is the same item, so a caller's id still names it
        assert_eq!(items(&quiet)[1].id(), id);
        assert!(items(&quiet)[1].pitches().is_empty());
    }

    #[test]
    fn inserting_writes_a_new_item_and_pushes_what_follows() {
        let sheet = three();
        let first = items(&sheet)[0].id();
        let out = insert(sheet, At::After(first), vec![c4()], Ratio::new(1, 8), 0, 0).unwrap();
        assert_eq!(items(&out).len(), 4);
        assert_eq!(items(&out)[1].dur(), Ratio::new(1, 8));
        // the new item has an id of its own, and it is nobody else's
        let ids: Vec<u64> = items(&out).iter().map(Item::id).collect();
        let unique: std::collections::HashSet<u64> = ids.iter().copied().collect();
        assert_eq!(ids.len(), unique.len());

        // and one written at the start goes first
        let out = insert(three(), At::Start, vec![], Ratio::new(1, 4), 0, 0).unwrap();
        assert!(items(&out)[0].pitches().is_empty());
    }

    fn d4() -> Pitch {
        Pitch {
            step: Step::D,
            alter: 0,
            octave: 4,
            forced: false,
        }
    }

    /// The onsets of a voice's items, and whether each sounds.
    fn shape(sheet: &Sheet, voice: usize) -> Vec<(Ratio, Ratio, bool)> {
        let mut onset = Ratio::ZERO;
        sheet.staves[0].voices[voice]
            .items
            .iter()
            .map(|i| {
                let at = onset;
                onset = onset + i.dur();
                (at, i.dur(), i.sounds())
            })
            .collect()
    }

    #[test]
    fn an_entry_replaces_and_nothing_after_it_moves() {
        let q = Ratio::new(1, 4);
        let e = Ratio::new(1, 8);
        // an eighth over the second quarter: its first half is the new note,
        // its second half silence, and the third quarter is where it was
        let sheet = three();
        let third = items(&sheet)[2].id();
        let out = enter(sheet, 0, 0, q, vec![d4()], e).unwrap();
        assert_eq!(
            shape(&out, 0),
            vec![
                (Ratio::ZERO, q, true),
                (q, e, true),
                (q + e, e, false),
                (Ratio::new(1, 2), q, true),
            ]
        );
        assert_eq!(items(&out)[3].id(), third, "the item after keeps its id");
        assert_eq!(out.len(), Ratio::new(3, 4), "no time was added");

        // a half over the last two quarters ends where they did
        let out = enter(three(), 0, 0, q, vec![d4()], Ratio::new(1, 2)).unwrap();
        assert_eq!(out.len(), Ratio::new(3, 4));
        assert_eq!(items(&out).len(), 2);

        // an entry starting inside a note keeps the note's head
        let out = enter(three(), 0, 0, e, vec![d4()], q).unwrap();
        assert_eq!(
            shape(&out, 0),
            vec![
                (Ratio::ZERO, e, true),
                (e, q, true),
                (q + e, e, false),
                (Ratio::new(1, 2), q, true),
            ]
        );
    }

    #[test]
    fn an_entry_past_the_end_pads_and_a_new_voice_is_made() {
        let q = Ratio::new(1, 4);
        // past the last measure nothing is written, and no measure is added
        let past = enter(three(), 0, 0, Ratio::ONE, vec![d4()], q).unwrap();
        assert_eq!(shape(&past, 0), shape(&three(), 0));
        // in one that was added, a rest fills the gap from the end of the voice
        let two = super::super::operators::insert_measures(three(), 2, 1).unwrap();
        let out = enter(two, 0, 0, Ratio::ONE, vec![d4()], q).unwrap();
        assert_eq!(out.staves[0].voices[0].items[4].dur(), q);
        assert!(shape(&out, 0).contains(&(Ratio::ONE, q, true)));
        // a second voice is written against the first, which does not move
        let out = enter(three(), 0, 1, Ratio::new(1, 2), vec![d4()], q).unwrap();
        assert_eq!(items(&out).len(), 3);
        assert_eq!(
            shape(&out, 1),
            vec![
                (Ratio::ZERO, Ratio::new(1, 2), false),
                (Ratio::new(1, 2), q, true)
            ]
        );
        // and a rest is entered the same way
        let out = enter(three(), 0, 0, q, vec![], q).unwrap();
        assert!(!items(&out)[1].sounds());
        assert_eq!(items(&out).len(), 3);
    }

    #[test]
    fn a_chord_grows_by_a_pitch_where_a_note_starts() {
        let q = Ratio::new(1, 4);
        let out = add_to_chord(three(), 0, 0, q, d4()).unwrap();
        assert_eq!(items(&out)[1].pitches(), &[c4(), d4()]);
        // twice is once
        let again = add_to_chord(out.clone(), 0, 0, q, d4()).unwrap();
        assert_eq!(again, out);
        // no note starts at an eighth, and a rest has no chord
        assert!(add_to_chord(three(), 0, 0, Ratio::new(1, 8), d4()).is_err());
        let quiet = silence(three(), 2).unwrap();
        assert!(add_to_chord(quiet, 0, 0, q, d4()).is_err());
    }

    #[test]
    fn a_letter_is_written_in_the_octave_nearest_the_note_before() {
        let sheet = three();
        // from C4, a G is the one below and an E the one above
        let g = pitch_near(&sheet, 0, Ratio::ZERO, Step::G, Some(c4())).unwrap();
        assert_eq!((g.step, g.octave), (Step::G, 3));
        let e = pitch_near(&sheet, 0, Ratio::ZERO, Step::E, Some(c4())).unwrap();
        assert_eq!((e.step, e.octave), (Step::E, 4));
        // from B4, a C is the one above
        let b = Pitch {
            step: Step::B,
            ..c4()
        };
        let c = pitch_near(&sheet, 0, Ratio::ZERO, Step::C, Some(b)).unwrap();
        assert_eq!((c.step, c.octave), (Step::C, 5));
        // with nothing before, around the treble staff's middle line, B4
        let first = pitch_near(&sheet, 0, Ratio::ZERO, Step::A, None).unwrap();
        assert_eq!((first.step, first.octave), (Step::A, 4));
    }

    /// **A value changed is the note written again where it is**: a rest after
    /// a shorter one, what follows replaced by a longer one, no measure added,
    /// and several are written one after another.
    #[test]
    fn a_value_changed_moves_nothing_else() {
        let (e, q, h) = (Ratio::new(1, 8), Ratio::new(1, 4), Ratio::new(1, 2));
        let sheet = super::super::operators::concat(three(), &three()).unwrap();
        let sheet = enter(sheet, 0, 0, Ratio::new(3, 4), vec![d4()], q).unwrap();
        let ids: Vec<u64> = items(&sheet).iter().map(Item::id).collect();
        let shape = |sheet: &Sheet| -> Vec<(u64, Ratio, bool)> {
            let items = items(sheet).iter();
            items.map(|i| (i.id(), i.dur(), i.sounds())).collect()
        };
        let was = shape(&sheet);
        assert!(was.iter().take(4).all(|(_, dur, _)| *dur == q), "{was:?}");

        let short = shape(&set_values(sheet.clone(), &[(ids[0], e)]).unwrap());
        assert_eq!(short[0], (ids[0], e, true));
        assert_eq!((short[1].1, short[1].2), (e, false));
        assert_eq!(short[2..], was[1..]);

        // two of a slur, longer: the second after the first, and slurred
        let mut slurred = sheet.clone();
        slurred.spanners.push(Spanner {
            kind: "slur".into(),
            from: ids[0],
            to: ids[1],
            join: None,
            ratio: None,
        });
        let long = set_values(slurred, &[(ids[1], h), (ids[0], h)]).unwrap();
        assert_eq!(shape(&long)[..2], [(ids[0], h, true), (ids[1], h, true)]);
        assert_eq!(shape(&long)[2..], was[4..]);
        assert_eq!(long.spanners.len(), 1);

        // and past the last measure nothing is written
        let last = *ids.last().unwrap();
        let end = set_values(sheet.clone(), &[(last, Ratio::ONE * Ratio::new(4, 1))]).unwrap();
        let count = super::super::measure_count;
        assert_eq!(count(&end), count(&sheet));
    }

    #[test]
    fn a_value_and_a_spelling_change_keep_the_item() {
        let sheet = three();
        let id = items(&sheet)[0].id();
        let longer = set_dur(sheet.clone(), id, Ratio::new(1, 2)).unwrap();
        assert_eq!(items(&longer)[0].dur(), Ratio::new(1, 2));
        assert_eq!(items(&longer)[0].id(), id);
        // over what follows, which does not move
        assert_eq!(longer.len(), sheet.len());
        assert_eq!(items(&longer)[1].id(), items(&sheet)[2].id());

        let respelled = set_pitches(
            sheet,
            id,
            vec![Pitch {
                step: Step::B,
                alter: 1,
                octave: 3,
                forced: false,
            }],
        )
        .unwrap();
        // B#3 and C4 are one sound and two notes -- the point of storing both
        assert_eq!(items(&respelled)[0].pitches()[0].midi(), c4().midi());
        assert_eq!(items(&respelled)[0].pitches()[0].step, Step::B);
        assert_eq!(items(&respelled)[0].id(), id);
    }

    #[test]
    fn a_tie_is_written_and_refused_where_it_would_mean_nothing() {
        let sheet = three();
        let first = items(&sheet)[0].id();
        let last = items(&sheet)[2].id();
        let tied = tie(sheet.clone(), first, true).unwrap();
        assert!(matches!(items(&tied)[0], Item::Note { tie: true, .. }));
        // untying is the same verb
        assert!(matches!(
            items(&tie(tied, first, false).unwrap())[0],
            Item::Note { tie: false, .. }
        ));
        // nothing follows the last item
        let err = tie(sheet.clone(), last, true).unwrap_err();
        assert!(err.contains("nothing after it"), "{err}");
        // and a rest ties into nothing
        let quiet = silence(sheet, first).unwrap();
        let err = tie(quiet, first, true).unwrap_err();
        assert!(err.contains("rest"), "{err}");
    }

    #[test]
    fn a_tie_between_two_different_pitches_is_refused_and_names_both() {
        // A line between different pitches is a slur, and a tie written there
        // engraves as nothing at all: the emitter puts out the `@tie`, the
        // engraver cannot match it, and the only sign is a warning on a stream
        // no client shows. So it is refused here instead, with the two names.
        let sheet = three();
        let first = items(&sheet)[0].id();
        let second = items(&sheet)[1].id();
        let moved = set_pitches(
            sheet,
            second,
            vec![Pitch {
                step: Step::D,
                alter: 0,
                octave: 4,
                forced: false,
            }],
        );
        let err = tie(moved.unwrap(), first, true).unwrap_err();
        assert!(err.contains("c4") && err.contains("d4"), "{err}");
        assert!(err.contains("slur"), "{err}");
    }

    #[test]
    fn a_chord_may_tie_one_of_its_pitches_over() {
        // Holding one note of a chord through the next is ordinary writing, so
        // what is required is that the two share *a* pitch, not all of them.
        let mut sheet = three();
        let items_mut = &mut sheet.staves[0].voices[0].items;
        let Item::Note { pitches, .. } = &mut items_mut[1] else {
            panic!("a note");
        };
        pitches.push(Pitch {
            step: Step::E,
            alter: 0,
            octave: 4,
            forced: false,
        });
        let first = items(&sheet)[0].id();
        assert!(tie(sheet, first, true).is_ok());
    }

    #[test]
    fn moving_items_to_another_voice_leaves_the_time_they_took() {
        let sheet = three();
        let second = items(&sheet)[1].id();
        let out = to_voice(sheet, &[second], 1).unwrap();
        assert_eq!(out.staves[0].voices.len(), 2);
        // the item left a rest of its own length behind, so nothing slid
        assert_eq!(out.staves[0].voices[0].items.len(), 3);
        assert!(out.staves[0].voices[0].items[1].pitches().is_empty());
        // and it landed in the new voice at the moment it was sounding at
        let moved = &out.staves[0].voices[1].items;
        assert_eq!(moved[0].dur(), Ratio::new(1, 4)); // the pad
        assert!(moved[0].pitches().is_empty());
        assert_eq!(moved[1].id(), second);
        // **The note kept the id and the silence got a new one.** A caller
        // holding the id is holding the note, and the note is what moved;
        // sharing it made two items answer to one name, and `locate` reached
        // the rest -- so an edit on the moved note landed on a silence in the
        // other voice.
        let ids: Vec<u64> = out.staves[0]
            .voices
            .iter()
            .flat_map(|v| v.items.iter().map(|i| i.id()))
            .collect();
        let mut unique = ids.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(ids.len(), unique.len(), "no two items share an id: {ids:?}");
        assert_eq!(out.locate(second).map(|(_, v, _)| v), Some(1));
    }

    #[test]
    fn every_verb_refuses_an_item_that_is_not_there() {
        let sheet = three();
        for err in [
            delete(sheet.clone(), 999).unwrap_err(),
            silence(sheet.clone(), 999).unwrap_err(),
            set_dur(sheet.clone(), 999, Ratio::new(1, 4)).unwrap_err(),
            set_pitches(sheet.clone(), 999, vec![c4()]).unwrap_err(),
            tie(sheet.clone(), 999, true).unwrap_err(),
            to_voice(sheet.clone(), &[999], 1).unwrap_err(),
        ] {
            assert!(err.contains("999"), "{err}");
        }
        // and a value that is not a length
        let err = set_dur(sheet, 1, Ratio::ZERO).unwrap_err();
        assert!(err.contains("not a length"), "{err}");
    }

    #[test]
    fn an_id_survives_a_sheet_that_never_had_one() {
        // A sheet written by hand carries no ids at all; the first operation
        // gives it them, so an edit can name any note in it.
        let json = r#"{"staves": [{"clef": "G2", "voices": [{"items": [
            {"kind": "note", "pitches": [{"step": "c", "octave": 4}], "dur": [1, 4]},
            {"kind": "rest", "dur": [1, 4]}]}]}]}"#;
        let mut sheet: Sheet = serde_json::from_str(json).unwrap();
        assert_eq!(items(&sheet)[0].id(), 0);
        sheet.assign_ids();
        assert_eq!(items(&sheet)[0].id(), 1);
        assert_eq!(items(&sheet)[1].id(), 2);
        assert!(delete(sheet, 2).is_ok());
    }
    #[test]
    fn a_staff_position_is_a_pitch_once_the_clef_and_the_key_are_known() {
        use crate::{Slot, voice_to_sheet};
        // The treble staff's top line is F5, and every clef is the same
        // arithmetic on the line it names.
        let treble = voice_to_sheet(&[Slot::rest(8)], "4/4", "G2", "C");
        let top = pitch_at(&treble, 0, 0).unwrap();
        assert_eq!((top.step, top.octave), (Step::F, 5));
        // Two steps down is the next line, D5; six down is the bottom line, E4.
        assert_eq!(pitch_at(&treble, 0, -2).unwrap().step, Step::D);
        let bottom = pitch_at(&treble, 0, -8).unwrap();
        assert_eq!((bottom.step, bottom.octave), (Step::E, 4));

        // The bass staff's top line is A3, the alto clef's is G4 -- which is
        // the reason this is here and not in a client: nobody should have to
        // know how to read a C clef twice.
        let bass = voice_to_sheet(&[Slot::rest(8)], "4/4", "F4", "C");
        let top = pitch_at(&bass, 0, 0).unwrap();
        assert_eq!((top.step, top.octave), (Step::A, 3));
        let alto = voice_to_sheet(&[Slot::rest(8)], "4/4", "C3", "C");
        let top = pitch_at(&alto, 0, 0).unwrap();
        assert_eq!((top.step, top.octave), (Step::G, 4));
    }

    #[test]
    fn a_place_clicked_in_a_key_arrives_in_that_key() {
        use crate::{Slot, voice_to_sheet};
        // Clicking the middle line in E flat writes a B flat: the armature is
        // part of what the place means, not something applied afterwards. Four
        // steps below the top line F5 is B4.
        let sheet = voice_to_sheet(&[Slot::rest(8)], "4/4", "G2", "Eb");
        let b = pitch_at(&sheet, 0, -4).unwrap();
        assert_eq!(b.step, Step::B);
        assert_eq!(b.alter, -1);
        assert!(!b.forced, "the armature says it; the page need not");
    }

    #[test]
    fn a_staff_that_is_not_there_says_so() {
        use crate::{Slot, voice_to_sheet};
        let sheet = voice_to_sheet(&[Slot::rest(8)], "4/4", "G2", "C");
        assert!(pitch_at(&sheet, 4, 0).is_err());
    }

    /// **What is written at a point stays there when a note is written over the
    /// item it stood on**: a tempo on a measure's rest is on the note entered
    /// there, a direction inside what a longer note covers is on that note, and
    /// one of a kind already there is the one that stays.
    #[test]
    fn a_mark_at_a_point_stays_when_its_item_is_written_over() {
        let quarter = Ratio::new(1, 4);
        let pitch = || vec![Pitch::from_midi(60, false)];
        let sheet = Sheet {
            staves: vec![crate::Staff::default()],
            ..Sheet::default()
        };
        let sheet = enter(sheet, 0, 0, Ratio::ZERO, Vec::new(), Ratio::ONE).unwrap();
        let item = |sheet: &Sheet, i: usize| sheet.staves[0].voices[0].items[i].id();
        let rest = item(&sheet, 0);
        let sheet = add_control(sheet, "tempo", rest, "Andante".into(), Some(60.0)).unwrap();
        let sheet = add_control(sheet, "reh", rest, "A".into(), None).unwrap();
        let sheet = enter(sheet, 0, 0, Ratio::ZERO, pitch(), quarter).unwrap();
        let on = |sheet: &Sheet, kind: &str| {
            let found = sheet.controls.iter().filter(|c| c.kind == kind);
            found.map(|c| c.on).collect::<Vec<_>>()
        };
        assert_ne!(item(&sheet, 0), rest);
        for kind in ["tempo", "reh"] {
            assert_eq!(on(&sheet, kind), [item(&sheet, 0)], "{kind}");
        }
        assert_eq!(sheet.controls[0].bpm, Some(60.0));
        let sheet = enter(sheet, 0, 0, quarter, pitch(), quarter).unwrap();
        let second = item(&sheet, 1);
        let sheet = add_control(sheet, "dir", second, "dolce".into(), None).unwrap();
        let sheet = add_control(sheet, "reh", second, "B".into(), None).unwrap();
        let sheet = enter(sheet, 0, 0, Ratio::ZERO, pitch(), Ratio::new(1, 2)).unwrap();
        let whole = item(&sheet, 0);
        for kind in ["tempo", "dir", "reh"] {
            assert_eq!(on(&sheet, kind), [whole], "{kind}");
        }
    }

    /// **A slur whose first or last note is silenced goes on over those left**,
    /// a hairpin too, and one left over a single note goes; a tuplet stays with
    /// the time it divides.
    #[test]
    fn what_is_over_a_run_goes_on_over_the_notes_left() {
        let over = |kind: &str| Spanner {
            kind: kind.into(),
            from: 1,
            to: 3,
            join: None,
            ratio: (kind == "tuplet").then_some((3, 2)),
        };
        let mut sheet = three();
        sheet.spanners = vec![over("slur"), over("crescendo"), over("tuplet")];
        let ends = |sheet: &Sheet| -> Vec<(String, u64, u64)> {
            let of = |s: &Spanner| (s.kind.clone(), s.from, s.to);
            sheet.spanners.iter().map(of).collect()
        };
        let named = |slur: (u64, u64)| {
            vec![
                ("slur".to_string(), slur.0, slur.1),
                ("crescendo".to_string(), slur.0, slur.1),
                ("tuplet".to_string(), 1, 3),
            ]
        };
        let first = silence(sheet.clone(), 1).unwrap();
        assert_eq!(ends(&first), named((2, 3)));
        assert_eq!(ends(&silence(sheet.clone(), 3).unwrap()), named((1, 2)));
        assert_eq!(ends(&silence(sheet, 2).unwrap()), named((1, 3)));
        let one = silence(first, 3).unwrap();
        assert_eq!(ends(&one), [("tuplet".to_string(), 1, 3)]);
    }

    /// **A forced sign stays on the letter it was written for**: a step leaves
    /// it behind, an octave keeps it.
    #[test]
    fn a_step_leaves_a_forced_sign_behind() {
        let mut sheet = three();
        let flat = Pitch {
            step: Step::E,
            alter: -1,
            octave: 4,
            forced: true,
        };
        if let Item::Note { pitches, .. } = &mut sheet.staves[0].voices[0].items[0] {
            *pitches = vec![flat];
        }
        let to = |steps: i32| {
            let moved = move_steps(sheet.clone(), 1, steps, None).unwrap();
            match &moved.staves[0].voices[0].items[0] {
                Item::Note { pitches, .. } => pitches[0],
                Item::Rest { .. } => panic!("a note"),
            }
        };
        assert_eq!((to(1).step, to(1).alter, to(1).forced), (Step::F, 0, false));
        assert_eq!((to(7).step, to(7).alter, to(7).forced), (Step::E, -1, true));
    }
}
