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
//! of them, as a value typed there does ([`lasting`](super::lasting)).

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

/// **Writes `passage` over the score from `at`**, in `voice` of `staff` and
/// the staves under it, as an entry writes one item: what is there is
/// replaced, and nothing else moves. A passage of one line goes in the voice
/// it is pasted in; one of several keeps the voices it was copied from.
///
/// # Errors
/// When the passage is empty, is taller than the staves there are, or does not
/// fit in what is left of a tuplet.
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
    let rows: Vec<(usize, usize)> = passage
        .staves
        .iter()
        .enumerate()
        .flat_map(|(si, staff)| (0..staff.voices.len()).map(move |vi| (si, vi)))
        .filter(|&(si, vi)| !passage.staves[si].voices[vi].is_empty())
        .collect();
    let Some(&(last, _)) = rows.last() else {
        return Err("there is nothing in that passage to paste".into());
    };
    if staff + last >= sheet.staves.len() {
        return Err(format!(
            "this passage is {} staves tall, and there are {} from the one it is pasted on",
            last + 1,
            sheet.staves.len().saturating_sub(staff)
        ));
    }
    sheet.next_id = super::operators::renumber(&mut passage, sheet.next_id);
    let line = rows.len() == 1;
    let mut share: Option<Ratio> = None;
    for (si, vi) in rows {
        let to = (staff + si, if line { voice } else { vi });
        let items = &passage.staves[si].voices[vi].items;
        let len = passage.staves[si].voices[vi].len();
        let scale = tuplet::lasting(&sheet, to.0, to.1, at, len)? / len;
        if *share.get_or_insert(scale) != scale {
            return Err(
                "the staves of this passage would be written at different speeds there: \
                 one of them is inside a tuplet and another is not"
                    .into(),
            );
        }
        let inner: Vec<TupletSpan> = placed(items, &passage.spanners)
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
        // a tie out of what was copied tied into what was not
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
        let low = paste(duo(), &passage, Ratio::ZERO, 1, 0).unwrap_err();
        assert!(low.contains("staves tall"), "{low}");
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
