//! **A passage of a score**: what a copy takes and a paste writes.
//!
//! A passage is a [`Sheet`] of its own holding the stretch from the first item
//! copied to the last, on the staves and in the voices they are in. What of
//! the stretch was not copied is a rest there, and a voice nothing was copied
//! from is empty. A tuplet is copied whole, since part of one is not a value,
//! and one inside it that nothing was copied from is a rest as long.
//!
//! **A paste replaces what is there with what was copied** ([`paste`]): the
//! notes, their values and their marks are the passage's, whatever they were
//! under it, tuplets included. It moves nothing, in measures that already are,
//! and what there is no room for is left out.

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

/// What of a passage goes into a voice.
struct Landing {
    to: (usize, usize),
    items: Vec<Item>,
}

/// Where `passage` starts when it is pasted at `at`, and what of each voice of
/// it there is room for: on the staves there are, up to the end of the last
/// measure.
fn landings(
    sheet: &Sheet,
    passage: &Sheet,
    at: Ratio,
    staff: usize,
    voice: usize,
) -> Result<(Ratio, Vec<Landing>), String> {
    if staff >= sheet.staves.len() {
        return Err(format!("this score has no staff {staff}"));
    }
    let voices: Vec<(usize, usize, &Voice)> = passage
        .staves
        .iter()
        .enumerate()
        .flat_map(|(si, staff)| {
            staff
                .voices
                .iter()
                .enumerate()
                .map(move |(vi, v)| (si, vi, v))
        })
        .filter(|(_, _, v)| !v.is_empty())
        .collect();
    let line = voices.len() == 1;
    let rows: Vec<((usize, usize), &Voice)> = voices
        .into_iter()
        .map(|(si, vi, v)| ((staff + si, if line { voice } else { vi }), v))
        .filter(|(to, _)| to.0 < sheet.staves.len())
        .collect();
    // every voice starts at one time, so it is one no tuplet of theirs is
    // around
    let mut start = at;
    while let Some(earlier) = rows
        .iter()
        .map(|&(to, _)| tuplet::clear_start(sheet, to.0, to.1, start))
        .min()
        .filter(|earlier| *earlier < start)
    {
        start = earlier;
    }
    let last = sheet
        .grid
        .measure_start(super::interp::measure_count(sheet));
    let landings = rows
        .into_iter()
        .map(|(to, from)| Landing {
            to,
            items: fitting(&from.items, &passage.spanners, last - start),
        })
        .filter(|landing| !landing.items.is_empty())
        .collect();
    Ok((start, landings))
}

/// **The stretch [`paste`] would write there**, in whole notes from the start
/// of the score; `None` where there is room for nothing.
///
/// # Errors
/// As [`paste`].
pub fn pasted(
    sheet: &Sheet,
    passage: &Sheet,
    at: Ratio,
    staff: usize,
    voice: usize,
) -> Result<Option<(Ratio, Ratio)>, String> {
    let (start, rows) = landings(sheet, passage, at, staff, voice)?;
    Ok(rows
        .iter()
        .map(|row| row.items.iter().fold(start, |end, item| end + item.dur()))
        .max()
        .map(|end| (start, end)))
}

/// **Writes `passage` over the score from `at`**, in `voice` of `staff` and
/// the staves under it: what is there is replaced by what is pasted, its
/// pitches, its values and its marks, and nothing else moves. A passage of one
/// line goes in the voice it is pasted in; one of several voices or staves
/// keeps them.
///
/// **A tuplet under it goes whole**, with a rest for what of it was not
/// covered, and a paste inside one starts where the tuplet does. What there
/// is no room for, past the last measure or under the last staff, is left out.
///
/// # Errors
/// When the staff is not there.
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
    let (at, rows) = landings(&sheet, &passage, at, staff, voice)?;
    for Landing { to, mut items } in rows {
        let inner: Vec<TupletSpan> = placed(&items, &passage.spanners)
            .into_iter()
            .map(|p| TupletSpan {
                start: at + p.span.start,
                end: at + p.span.end,
                ..p.span
            })
            .collect();
        // a tie out of what is written tied into what is not
        if let Some(Item::Note { tie, .. }) = items.last_mut() {
            *tie = false;
        }
        tuplet::overwrite(&mut sheet, to, at, items, &inner, true)?;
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

    /// **What there is no room for is left out**: past the last measure, with
    /// none added, and under the last staff.
    #[test]
    fn what_does_not_fit_is_left_out() {
        let q = r(1, 4);
        let passage = excerpt(duo(), &[1, 2, 3]).unwrap();
        let at = r(3, 2);
        assert_eq!(
            pasted(&duo(), &passage, at, 0, 0).unwrap(),
            Some((at, r(2, 1)))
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
        assert_eq!(pasted(&duo(), &one, r(7, 4), 0, 0).unwrap(), None);
        let out = paste(duo(), &one, r(7, 4), 0, 0).unwrap();
        assert_eq!(said(&out, 0, 0), said(&duo(), 0, 0));
        let quiet = excerpt(silence(wide, half).unwrap(), &[half]).unwrap();
        let out = paste(duo(), &quiet, r(7, 4), 0, 0).unwrap();
        assert_eq!(said(&out, 0, 0)[7], (None, q));
        assert_eq!(out.len(), r(2, 1));
        // two staves go on two, and on the last one its own alone
        let both = excerpt(duo(), &[1, 10]).unwrap();
        let out = paste(duo(), &both, r(1, 1), 0, 0).unwrap();
        assert_eq!(said(&out, 0, 0)[4..6], [(Some(60), q), (None, q)]);
        assert_eq!(said(&out, 1, 0)[4..6], [(None, q), (Some(41), q)]);
        let out = paste(duo(), &both, Ratio::ZERO, 1, 0).unwrap();
        assert_eq!(said(&out, 1, 0)[..2], [(Some(60), q), (None, q)]);
        assert_eq!(said(&out, 0, 0), said(&duo(), 0, 0));
        assert!(paste(duo(), &both, Ratio::ZERO, 2, 0).is_err());
        // a tuplet has no half: one that does not fit is left out whole
        let third = divide(duo(), 1, 3, None).unwrap();
        let tail = excerpt(third, &[1]).unwrap();
        assert_eq!(pasted(&duo(), &tail, r(15, 8), 0, 0).unwrap(), None);
    }

    /// **What is pasted keeps its values, and the tuplets under it go**: whole,
    /// with a rest for what was not covered, from wherever in them it is
    /// pasted, and on every staff from the same time.
    #[test]
    fn a_paste_over_a_tuplet_keeps_its_own_values() {
        let (q, e) = (r(1, 4), r(1, 8));
        let third = divide(duo(), 1, 3, None).unwrap();
        let mut line = Sheet::default();
        line.staves[0].voices = vec![voice(&[72, 74], e)];
        line.assign_ids();
        for at in [Ratio::ZERO, r(1, 12), r(1, 6)] {
            let out = written(&paste(third.clone(), &line, at, 0, 0).unwrap());
            assert!(tuplet::spans(&out, 0, 0).is_empty());
            assert_eq!(
                said(&out, 0, 0)[..3],
                [(Some(72), e), (Some(74), e), (Some(61), q)]
            );
            assert_eq!(out.len(), r(2, 1));
        }
        // one eighth, and silence for the other
        line.staves[0].voices[0].items.truncate(1);
        let out = written(&paste(third.clone(), &line, r(1, 12), 0, 0).unwrap());
        assert_eq!(
            said(&out, 0, 0)[..3],
            [(Some(72), e), (None, e), (Some(61), q)]
        );
        // a tuplet inside another goes with it
        let inner = third.staves[0].voices[0].items[1].id();
        let deep = divide(third.clone(), inner, 5, None).unwrap();
        let at = r(1, 12) + r(1, 60);
        assert_eq!(
            pasted(&deep, &line, at, 0, 0).unwrap(),
            Some((Ratio::ZERO, e))
        );
        let out = written(&paste(deep, &line, at, 0, 0).unwrap());
        assert_eq!(said(&out, 0, 0)[..2], [(Some(72), e), (None, e)]);
        assert!(tuplet::spans(&out, 0, 0).is_empty());
        // two staves, of which the lower holds the tuplet: both from its start
        let lower = divide(duo(), 9, 3, None).unwrap();
        let mut two = line.clone();
        two.staves.push(line.staves[0].clone());
        two.staves[1].voices[0].items[0] = two.staves[1].voices[0].items[0].with_id(9);
        let out = written(&paste(lower, &two, r(1, 12), 0, 0).unwrap());
        for staff in [0, 1] {
            assert_eq!(said(&out, staff, 0)[..2], [(Some(72), e), (None, e)]);
        }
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

    /// A tuplet is copied whole and pasted as the one it is, over another too.
    #[test]
    fn a_tuplet_travels_whole() {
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
        // over a wider one it is itself, and the wider one is gone
        let mut wide = duo();
        wide.staves[0].voices[0] = voice(&[60, 61], r(1, 2));
        wide.assign_ids();
        let first = wide.staves[0].voices[0].items[0].id();
        let wide = divide(wide, first, 3, None).unwrap();
        let out = written(&paste(wide, &passage, r(1, 6), 0, 0).unwrap());
        let spans = tuplet::spans(&out, 0, 0);
        assert_eq!(spans.len(), 1, "{spans:?}");
        assert_eq!((spans[0].start, spans[0].end), (Ratio::ZERO, r(1, 4)));
        assert_eq!(said(&out, 0, 0)[3], (None, r(1, 4)));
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
