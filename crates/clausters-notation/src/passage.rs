//! **A passage of a score**: what a copy takes and a paste writes.
//!
//! A passage is a [`Sheet`] of its own holding the stretch from the first item
//! copied to the last, on the staves and in the voices they are in. What of
//! the stretch was not copied is a rest there, and a voice nothing was copied
//! from is empty. A tuplet is copied whole, since part of one is not a value,
//! and one inside it that nothing was copied from is a rest as long.
//!
//! **A paste is an entry, of many items at once** ([`paste`]): it writes over
//! what is there and moves nothing, in measures that already are. Its values
//! are written values, so inside a tuplet they last what its proportion makes
//! of them, as a value typed there does ([`lasting`](super::lasting)). What has
//! no room there is left out ([`pasted`]).

use super::model::{Item, Sheet, Spanner, Staff, Voice};
use super::tuplet::{self, TUPLET, TupletSpan, placed};
use clausters_core::math::ratio::Ratio;

/// The kinds of [`Control`](super::Control) that are a note's, and travel with
/// it: a direction. A tempo and a rehearsal mark are the score's, at a time.
const CARRIED: &str = "dir";

/// The part of the time `[at, at + dur)` inside `[start, end)`.
fn within(at: Ratio, dur: Ratio, start: Ratio, end: Ratio) -> Ratio {
    (at + dur).min(end) - at.max(start)
}

/// **Each tuplet nothing was copied from, as the rest it is**: it was never
/// asked for, and its members would only be silences to paste. `copied` says
/// what was; a tuplet around it that starts or ends there does so on the rest.
fn silence_uncopied(voice: &mut Voice, spanners: &mut Vec<Spanner>, copied: impl Fn(u64) -> bool) {
    while let Some(gone) = placed(&voice.items, spanners).into_iter().find(|p| {
        p.last > p.first
            && voice.items[p.first..=p.last]
                .iter()
                .all(|item| !copied(item.id()))
    }) {
        let ids: Vec<u64> = voice.items[gone.first..=gone.last]
            .iter()
            .map(Item::id)
            .collect();
        let rest = Item::Rest {
            id: ids[0],
            dur: gone.span.end - gone.span.start,
        };
        voice.items.splice(gone.first..=gone.last, [rest]);
        spanners.retain(|s| s.kind != TUPLET || !(ids.contains(&s.from) && ids.contains(&s.to)));
        for s in spanners.iter_mut().filter(|s| s.kind == TUPLET) {
            for end in [&mut s.from, &mut s.to] {
                if ids.contains(end) {
                    *end = ids[0];
                }
            }
        }
    }
}

/// **The passage the items `ids` are**, as a score of its own.
///
/// # Errors
/// When none of them is in the score.
pub fn excerpt(mut sheet: Sheet, ids: &[u64]) -> Result<Sheet, String> {
    sheet.assign_ids();
    let copied = |item: &Item| ids.contains(&item.id());
    // the voices something was copied from
    let rows: Vec<(usize, usize)> = sheet
        .staves
        .iter()
        .enumerate()
        .flat_map(|(si, staff)| {
            staff
                .voices
                .iter()
                .enumerate()
                .filter(|(_, voice)| voice.items.iter().any(copied))
                .map(move |(vi, _)| (si, vi))
        })
        .collect();
    let mut bounds: Option<(Ratio, Ratio)> = None;
    for &(si, vi) in &rows {
        let mut at = Ratio::ZERO;
        for item in &sheet.staves[si].voices[vi].items {
            let end = at + item.dur();
            if copied(item) {
                let (a, b) = bounds.unwrap_or((at, end));
                bounds = Some((a.min(at), b.max(end)));
            }
            at = end;
        }
    }
    let Some((mut start, mut end)) = bounds else {
        return Err("no note is selected to copy".into());
    };
    // a tuplet the stretch reaches into is in it whole, in every voice
    let all: Vec<TupletSpan> = rows
        .iter()
        .flat_map(|&(si, vi)| tuplet::spans(&sheet, si, vi))
        .collect();
    while let Some(span) = all
        .iter()
        .find(|s| s.start < end && s.end > start && (s.start < start || s.end > end))
    {
        (start, end) = (start.min(span.start), end.max(span.end));
    }

    let top = rows[0].0;
    let bottom = rows[rows.len() - 1].0;
    // one voice is a line, which goes wherever it is pasted
    let line = rows.len() == 1;
    let mut out = Sheet {
        key: sheet.key_at(sheet.grid.position(start).0).to_string(),
        staves: sheet.staves[top..=bottom]
            .iter()
            .map(|staff| Staff {
                clef: staff.clef.clone(),
                voices: Vec::new(),
                ..Staff::default()
            })
            .collect(),
        next_id: sheet.next_id,
        ..Sheet::default()
    };
    for &(si, vi) in &rows {
        let mut items = Vec::new();
        let mut at = Ratio::ZERO;
        for item in &sheet.staves[si].voices[vi].items {
            let dur = item.dur();
            if at < end && at + dur > start {
                items.push(if copied(item) {
                    item.clone()
                } else {
                    // under the item's own id, which a tuplet may end on
                    Item::Rest {
                        id: item.id(),
                        dur: within(at, dur, start, end),
                    }
                });
            }
            at = at + dur;
        }
        let voices = &mut out.staves[si - top].voices;
        let voice = if line { 0 } else { vi };
        while voices.len() <= voice {
            voices.push(Voice::default());
        }
        voices[voice].items = items;
    }
    // what is written between two notes goes where both of them do, and a
    // tuplet, whose ends may be rests, where it is
    let live: std::collections::HashSet<u64> = out
        .voices()
        .flat_map(|voice| voice.items.iter())
        .filter(|item| item.sounds())
        .map(Item::id)
        .collect();
    out.spanners = sheet
        .spanners
        .iter()
        .filter(|s| s.kind == TUPLET || (live.contains(&s.from) && live.contains(&s.to)))
        .cloned()
        .collect();
    for voice in out.staves.iter_mut().flat_map(|s| s.voices.iter_mut()) {
        silence_uncopied(voice, &mut out.spanners, |id| ids.contains(&id));
    }
    out.controls = sheet
        .controls
        .iter()
        .filter(|c| c.kind == CARRIED && live.contains(&c.on))
        .cloned()
        .collect();
    super::operators::prune_spanners(&mut out);
    super::operators::renumber(&mut out, 1);
    Ok(out)
}

/// **What a paste writes**: how far it reaches, and what had no room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pasted {
    /// Where what is written ends, in whole notes from the start of the score.
    pub end: Ratio,
    /// How many notes of the passage are left out.
    pub left_out: usize,
}

/// A voice of a passage where it is written: the voice it goes in, what a
/// value lasts there, and what of it fits.
struct Landing {
    to: (usize, usize),
    scale: Ratio,
    items: Vec<Item>,
}

/// **The items of a voice that fit in `room`**, in the passage's own time: the
/// ones that end inside it. A tuplet fits whole or not at all, since part of
/// one is not a value; a silence is written as far as there is room for it.
fn fitting(items: &[Item], spanners: &[Spanner], room: Ratio) -> Vec<Item> {
    let mut onsets = vec![Ratio::ZERO];
    for item in items {
        onsets.push(onsets[onsets.len() - 1] + item.dur());
    }
    let whole = onsets[1..].iter().take_while(|end| **end <= room).count();
    if whole == items.len() {
        return items.to_vec();
    }
    let tuplets = placed(items, spanners);
    let cut = tuplets
        .iter()
        .filter(|p| p.first < whole && p.last >= whole)
        .map(|p| p.first)
        .min()
        .unwrap_or(whole);
    let mut out = items[..cut].to_vec();
    let alone = !tuplets.iter().any(|p| p.first <= cut && cut <= p.last);
    if let rest @ Item::Rest { .. } = &items[cut]
        && alone
        && onsets[cut] < room
    {
        out.push(rest.with_dur(room - onsets[cut]));
    }
    out
}

/// Where each voice of `passage` is written and what of it fits there: up to
/// the end of the last measure, or of the tuplet it is pasted in, on the
/// staves there are.
fn landings(
    sheet: &Sheet,
    passage: &Sheet,
    at: Ratio,
    staff: usize,
    voice: usize,
) -> Result<(Vec<Landing>, Pasted), String> {
    let rows: Vec<(usize, usize)> = passage
        .staves
        .iter()
        .enumerate()
        .flat_map(|(si, staff)| (0..staff.voices.len()).map(move |vi| (si, vi)))
        .filter(|&(si, vi)| !passage.staves[si].voices[vi].is_empty())
        .collect();
    if rows.is_empty() {
        return Err("there is nothing in that passage to paste".into());
    }
    let line = rows.len() == 1;
    let last = sheet
        .grid
        .measure_start(super::interp::measure_count(sheet));
    let notes = |items: &[Item]| items.iter().filter(|item| item.sounds()).count();
    let mut out: Vec<Landing> = Vec::new();
    let mut pasted = Pasted {
        end: at,
        left_out: 0,
    };
    let mut speed: Option<Ratio> = None;
    let mut inside = None;
    for (si, vi) in rows {
        let from = &passage.staves[si].voices[vi];
        pasted.left_out += notes(&from.items);
        let to = (staff + si, if line { voice } else { vi });
        if to.0 >= sheet.staves.len() {
            continue;
        }
        let (scale, tuplet) = tuplet::room(sheet, to.0, to.1, at, from.len());
        // the staves of a passage go together: one that would be written at
        // another speed than the first, inside a tuplet the other is not in,
        // has no place beside it
        if *speed.get_or_insert(scale) != scale {
            continue;
        }
        inside = inside.or(tuplet);
        let end = tuplet.map_or(last, |t| t.end.min(last));
        let items = fitting(&from.items, &passage.spanners, (end - at) / scale);
        if items.is_empty() {
            continue;
        }
        pasted.left_out -= notes(&items);
        let len = items.iter().fold(Ratio::ZERO, |len, item| len + item.dur());
        pasted.end = pasted.end.max(at + len * scale);
        out.push(Landing { to, scale, items });
    }
    if out.is_empty() {
        return Err(match inside {
            Some(t) => format!(
                "nothing of that passage fits in what is left of the tuplet of {} in the time of {}",
                t.num, t.numbase
            ),
            None if staff >= sheet.staves.len() => format!("this score has no staff {staff}"),
            None => "nothing of that passage fits in the measures that are left: insert some first"
                .into(),
        });
    }
    Ok((out, pasted))
}

/// **What [`paste`] would write there**, with nothing written.
///
/// # Errors
/// As [`paste`].
pub fn pasted(
    sheet: &Sheet,
    passage: &Sheet,
    at: Ratio,
    staff: usize,
    voice: usize,
) -> Result<Pasted, String> {
    landings(sheet, passage, at, staff, voice).map(|(_, pasted)| pasted)
}

/// **Writes `passage` over the score from `at`**, in `voice` of `staff` and
/// the staves under it, as an entry writes one item: what is there is
/// replaced, and nothing else moves. A passage of one line goes in the voice
/// it is pasted in; one of several keeps the voices it was copied from.
///
/// **What fits is written and the rest is left out**: it goes up to the end
/// of the last measure, or of the tuplet it is pasted in, and on the staves
/// there are ([`pasted`] says how much that is). No measure is added.
///
/// # Errors
/// When the passage is empty, or nothing of it fits.
pub fn paste(
    mut sheet: Sheet,
    passage: &Sheet,
    at: Ratio,
    staff: usize,
    voice: usize,
) -> Result<Sheet, String> {
    sheet.assign_ids();
    let mut passage = passage.clone();
    passage.assign_ids();
    sheet.next_id = super::operators::renumber(&mut passage, sheet.next_id);
    let (rows, _) = landings(&sheet, &passage, at, staff, voice)?;
    for Landing { to, scale, items } in rows {
        let inner: Vec<TupletSpan> = placed(&items, &passage.spanners)
            .into_iter()
            .map(|p| TupletSpan {
                start: at + p.span.start * scale,
                end: at + p.span.end * scale,
                ..p.span
            })
            .collect();
        let mut new: Vec<Item> = items
            .iter()
            .map(|item| item.with_dur(item.dur() * scale))
            .collect();
        // a tie out of what is written tied into what is not
        if let Some(Item::Note { tie, .. }) = new.last_mut() {
            *tie = false;
        }
        tuplet::overwrite(&mut sheet, to, at, new, &inner)?;
    }
    let lines = passage.spanners.into_iter().filter(|s| s.kind != TUPLET);
    sheet.spanners.extend(lines);
    sheet.controls.extend(passage.controls);
    super::operators::prune_spanners(&mut sheet);
    Ok(sheet)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Marks, Pitch};
    use crate::{divide, mei_to_sheet, sheet_to_mei, silence};

    fn r(num: i64, den: i64) -> Ratio {
        Ratio::new(num, den)
    }

    fn voice(midis: &[i32], dur: Ratio) -> Voice {
        Voice {
            items: midis
                .iter()
                .map(|&midi| Item::Note {
                    id: 0,
                    pitches: vec![Pitch::from_midi(midi, false)],
                    dur,
                    tie: false,
                    marks: Marks::default(),
                })
                .collect(),
        }
    }

    /// Two staves of eight quarters, ids 1 to 8 and 9 to 16.
    fn duo() -> Sheet {
        let staff = |from: i32| Staff {
            voices: vec![voice(
                &(from..from + 8).collect::<Vec<_>>(),
                Ratio::new(1, 4),
            )],
            ..Staff::default()
        };
        let mut sheet = Sheet {
            staves: vec![staff(60), staff(40)],
            ..Sheet::default()
        };
        sheet.assign_ids();
        sheet
    }

    /// What a voice says: each item's pitch, or nothing for a rest, and what
    /// it lasts.
    fn said(sheet: &Sheet, staff: usize, voice: usize) -> Vec<(Option<i32>, Ratio)> {
        sheet.staves[staff].voices[voice]
            .items
            .iter()
            .map(|item| (item.pitches().first().map(Pitch::midi), item.dur()))
            .collect()
    }

    fn written(sheet: &Sheet) -> Sheet {
        mei_to_sheet(&sheet_to_mei(sheet).expect("it is written")).expect("it is read")
    }

    #[test]
    fn a_paste_replaces_what_is_there_and_moves_nothing() {
        let sheet = duo();
        let passage = excerpt(sheet.clone(), &[1, 2]).unwrap();
        assert_eq!(passage.staves.len(), 1);
        let out = written(&paste(sheet.clone(), &passage, r(1, 1), 0, 0).unwrap());
        let line = said(&out, 0, 0);
        let midis: Vec<i32> = line.iter().filter_map(|(midi, _)| *midi).collect();
        assert_eq!(midis, [60, 61, 62, 63, 60, 61, 66, 67]);
        assert_eq!(said(&out, 1, 0), said(&sheet, 1, 0), "the other staff");
        // half way into a note, which keeps what was before it
        let out = written(&paste(sheet, &passage, r(9, 8), 0, 0).unwrap());
        assert_eq!(
            said(&out, 0, 0)[4..],
            [
                (Some(64), r(1, 8)),
                (Some(60), r(1, 4)),
                (Some(61), r(1, 4)),
                (None, r(1, 8)),
                (Some(67), r(1, 4)),
            ]
        );
    }

    #[test]
    fn what_was_not_copied_of_the_stretch_is_a_rest() {
        let passage = excerpt(duo(), &[1, 3, 10]).unwrap();
        let q = r(1, 4);
        assert_eq!(
            said(&passage, 0, 0),
            [(Some(60), q), (None, q), (Some(62), q)]
        );
        assert_eq!(said(&passage, 1, 0), [(None, q), (Some(41), q), (None, q)]);
        assert!(excerpt(duo(), &[]).is_err());
    }

    /// **What fits is pasted and the rest is left out**: at the end of the
    /// last measure, with no measure added; on the staves there are; and
    /// inside a tuplet, up to its end. Nothing that fits is a refusal.
    #[test]
    fn what_does_not_fit_is_left_out() {
        let q = r(1, 4);
        let passage = excerpt(duo(), &[1, 2, 3]).unwrap();
        let at = r(3, 2);
        assert_eq!(
            pasted(&duo(), &passage, at, 0, 0).unwrap(),
            Pasted {
                end: r(2, 1),
                left_out: 1
            }
        );
        let out = written(&paste(duo(), &passage, at, 0, 0).unwrap());
        assert_eq!(out.len(), r(2, 1), "no measure is added");
        assert_eq!(said(&out, 0, 0)[6..], [(Some(60), q), (Some(61), q)]);
        // a note goes whole or not at all, and a silence as far as it can
        let mut wide = duo();
        wide.staves[0].voices[0] = voice(&[60, 61], r(1, 2));
        wide.assign_ids();
        let half = wide.staves[0].voices[0].items[0].id();
        let one = excerpt(wide.clone(), &[half]).unwrap();
        let why = paste(duo(), &one, r(7, 4), 0, 0).unwrap_err();
        assert!(why.contains("insert some first"), "{why}");
        let quiet = excerpt(silence(wide, half).unwrap(), &[half]).unwrap();
        let out = paste(duo(), &quiet, r(7, 4), 0, 0).unwrap();
        assert_eq!(said(&out, 0, 0)[7], (None, q));
        assert_eq!(out.len(), r(2, 1));
        // two staves on the last one: its own alone
        let both = excerpt(duo(), &[1, 10]).unwrap();
        let fit = pasted(&duo(), &both, Ratio::ZERO, 1, 0).unwrap();
        assert_eq!(fit.left_out, 1);
        let out = paste(duo(), &both, Ratio::ZERO, 1, 0).unwrap();
        assert_eq!(said(&out, 1, 0)[..2], [(Some(60), q), (None, q)]);
        assert_eq!(said(&out, 0, 0), said(&duo(), 0, 0));
        // from the second note of a triplet, its two last
        let t = r(1, 12);
        let third = divide(duo(), 1, 3, None).unwrap();
        let mut eighths = duo();
        eighths.staves[0].voices[0] = voice(&[72, 74, 76], r(1, 8));
        eighths.staves.truncate(1);
        eighths.assign_ids();
        let out = written(&paste(third.clone(), &eighths, t, 0, 0).unwrap());
        assert_eq!(
            said(&out, 0, 0)[..4],
            [(Some(60), t), (Some(72), t), (Some(74), t), (Some(61), q)]
        );
        // a tuplet has no half: one that does not fit is left out whole
        let tail = excerpt(third, &[1, 2]).unwrap();
        let why = paste(duo(), &tail, r(15, 8), 0, 0).unwrap_err();
        assert!(why.contains("insert some first"), "{why}");
        // staves written at another speed than the first go no further
        let third = divide(duo(), 9, 3, None).unwrap();
        let fit = pasted(&third, &both, Ratio::ZERO, 0, 0).unwrap();
        assert_eq!(
            fit.left_out, 0,
            "longer than the tuplet, it takes its place"
        );
        let mut two = Sheet::default();
        two.staves[0].voices = vec![voice(&[72], r(1, 8))];
        two.staves.push(two.staves[0].clone());
        two.assign_ids();
        let fit = pasted(&third, &two, Ratio::ZERO, 0, 0).unwrap();
        assert_eq!(fit.left_out, 1);
    }

    /// One note of a triplet that holds a quintuplet: the triplet goes with
    /// it, and the quintuplet, which nothing was copied from, is a rest.
    #[test]
    fn a_tuplet_nothing_was_copied_from_is_a_rest() {
        let sheet = divide(duo(), 1, 3, None).unwrap();
        let last = sheet.staves[0].voices[0].items[2].id();
        let sheet = divide(sheet, last, 5, None).unwrap();
        let passage = excerpt(sheet.clone(), &[1]).unwrap();
        let t = r(1, 12);
        assert_eq!(said(&passage, 0, 0), [(Some(60), t), (None, t), (None, t)]);
        assert_eq!(tuplet::spans(&passage, 0, 0).len(), 1);
        // copied from, it is itself, and the triplet around it too
        let inner = sheet.staves[0].voices[0].items[2].id();
        let passage = excerpt(sheet, &[inner]).unwrap();
        assert_eq!(said(&passage, 0, 0).len(), 7);
        assert_eq!(tuplet::spans(&passage, 0, 0).len(), 2);
    }

    /// A tuplet is copied whole and pasted as one, and pasted inside another
    /// it is a tuplet in it.
    #[test]
    fn a_tuplet_travels_whole_and_nests_where_it_is_pasted() {
        let sheet = divide(duo(), 1, 3, None).unwrap();
        let passage = excerpt(sheet.clone(), &[1]).unwrap();
        assert_eq!(said(&passage, 0, 0).len(), 3, "all of it");
        let there = paste(sheet.clone(), &passage, r(1, 2), 0, 0).unwrap();
        let out = written(&there);
        let spans = tuplet::spans(&out, 0, 0);
        assert_eq!(
            spans.iter().map(|s| s.start).collect::<Vec<_>>(),
            [Ratio::ZERO, r(1, 2)]
        );
        // a line of two eighths over the rests of a triplet are its eighths
        let mut line = duo();
        line.staves[0].voices[0] = voice(&[72, 74], r(1, 8));
        line.assign_ids();
        let ids: Vec<u64> = line.staves[0].voices[0]
            .items
            .iter()
            .map(Item::id)
            .collect();
        let eighths = excerpt(line, &ids).unwrap();
        let out = written(&paste(sheet.clone(), &eighths, r(1, 12), 0, 0).unwrap());
        let third = r(1, 12);
        assert_eq!(
            said(&out, 0, 0)[..3],
            [(Some(60), third), (Some(72), third), (Some(74), third)]
        );
        // and a triplet over a half of one is a triplet inside it
        let mut wide = duo();
        wide.staves[0].voices[0] = voice(&[60, 61], r(1, 2));
        wide.assign_ids();
        let first = wide.staves[0].voices[0].items[0].id();
        let wide = divide(wide, first, 3, None).unwrap();
        let out = written(&paste(wide, &passage, r(1, 6), 0, 0).unwrap());
        let spans = tuplet::spans(&out, 0, 0);
        assert_eq!(spans.len(), 2, "{spans:?}");
        assert_eq!((spans[1].start, spans[1].end), (r(1, 6), r(1, 3)));
    }

    /// The slur between two notes copied comes with them, a tie out of what
    /// was copied does not, and a cut is a copy and its silence.
    #[test]
    fn the_lines_between_the_notes_copied_travel_with_them() {
        let mut sheet = duo();
        sheet.spanners.push(Spanner {
            kind: "slur".into(),
            from: 1,
            to: 2,
            join: Some(true),
            ratio: None,
        });
        let passage = excerpt(sheet.clone(), &[1, 2]).unwrap();
        let out = paste(sheet.clone(), &passage, r(1, 1), 1, 0).unwrap();
        assert_eq!(out.spanners.len(), 2);
        assert_eq!(out.spanners[1].join, Some(true));
        sheet_to_mei(&out).unwrap();
        assert!(excerpt(sheet.clone(), &[1]).unwrap().spanners.is_empty());
        let cut = silence(sheet, 1).unwrap();
        assert_eq!(said(&cut, 0, 0)[0], (None, r(1, 4)));
    }
}
