//! **A score written out as it is played**: its repeats, endings and jumps
//! gone, every measure they play again written again.
//!
//! What plays is one line of time, and what edits it (a roll) counts its bars
//! in that line: the second pass of a repeat is measures of its own, with the
//! meter, the key, the clefs and the marks of the ones it plays again. This is
//! the score that line is the page of.

use std::collections::BTreeMap;

use super::interp::{measure_count, unroll};
use super::model::{Control, Grid, Item, Sheet, Spanner};
use super::operators::{padded, split_at, tidy};
use clausters_core::math::ratio::Ratio;

/// A score written out, with where each of its items comes from.
#[derive(Debug, Clone)]
pub struct Written {
    /// The score, with nothing in it to play again.
    pub sheet: Sheet,
    /// The item each one is written as, by the one it is and the pass it is
    /// heard in, from 0: the first pass keeps the item's own id.
    pub items: BTreeMap<(u64, usize), u64>,
}

/// Measures played one after another as they are written, `[first, last]`,
/// and the first one's place in the order they are played.
struct Run {
    first: usize,
    last: usize,
    at: usize,
}

/// **`sheet` written out as it is played** (see the module). One that plays
/// straight through is itself.
pub fn written_out(sheet: &Sheet) -> Written {
    let mut sheet = sheet.clone();
    sheet.assign_ids();
    let count = measure_count(&sheet);
    let order: Vec<usize> = unroll(&sheet.grid, count)
        .iter()
        .map(|played| played.measure)
        .collect();
    if order.iter().copied().eq(0..count) {
        let ids = sheet.voices().flat_map(|voice| voice.items.iter());
        let items = ids.map(|item| ((item.id(), 0), item.id())).collect();
        return Written { sheet, items };
    }
    let mut runs: Vec<Run> = Vec::new();
    for (at, &measure) in order.iter().enumerate() {
        match runs.last_mut() {
            Some(run) if run.last + 1 == measure => run.last = measure,
            _ => runs.push(Run {
                first: measure,
                last: measure,
                at,
            }),
        }
    }

    let mut out = sheet.clone();
    out.grid = grid_of(&sheet, &order);
    out.key = sheet.key_at(order.first().copied().unwrap_or(0)).into();
    let mut next = sheet.next_id;
    let mut mint = || {
        next += 1;
        next - 1
    };
    let mut items: BTreeMap<(u64, usize), u64> = BTreeMap::new();
    let mut passes: BTreeMap<u64, usize> = BTreeMap::new();
    // the item each one is written as in each run
    let mut written: Vec<BTreeMap<u64, u64>> = vec![BTreeMap::new(); runs.len()];
    for (from, to) in sheet.staves.iter().zip(&mut out.staves) {
        to.clefs.clear();
        for voice in &mut to.voices {
            voice.items.clear();
        }
        for (r, run) in runs.iter().enumerate() {
            let (start, end) = sheet.grid.span(run.first, run.last);
            let at = out.grid.measure_start(run.at);
            let clef = from.clef_at(start);
            if to.clef_at(at) != clef {
                to.clefs.push((at, clef.to_owned()));
            }
            let inside = from.clefs.iter().filter(|(t, _)| *t > start && *t < end);
            to.clefs
                .extend(inside.map(|(t, clef)| (*t - start + at, clef.clone())));
            for (voice, line) in from.voices.iter().zip(&mut to.voices) {
                let (_, tail) = split_at(&voice.items, start, &mut mint);
                let (cut, _) = split_at(&tail, end - start, &mut mint);
                for item in padded(cut, end - start, &mut mint) {
                    let was = item.id();
                    let own = sheet.locate(was).is_some();
                    let pass = passes.entry(was).or_default();
                    let id = if *pass == 0 { was } else { mint() };
                    if own {
                        items.insert((was, *pass), id);
                        written[r].insert(was, id);
                    }
                    *pass += 1;
                    line.items.push(if own {
                        item.with_id(id)
                    } else {
                        // the end of a note that is not heard from its start
                        Item::Rest {
                            id,
                            dur: item.dur(),
                        }
                    });
                }
                // what a run ends on is held into nothing
                if r + 1 < runs.len()
                    && let Some(Item::Note { tie, .. }) = line.items.last_mut()
                {
                    *tie = false;
                }
            }
        }
    }
    // a line between two items is written wherever both are heard, one after
    // the other: in one run, or from the end of one into the next
    out.spanners.clear();
    for spanner in &sheet.spanners {
        for (r, run) in written.iter().enumerate() {
            let after = written.get(r + 1);
            let after = after.filter(|next| !next.contains_key(&spanner.from));
            let to = run.get(&spanner.to).or_else(|| after?.get(&spanner.to));
            if let (Some(&from), Some(&to)) = (run.get(&spanner.from), to) {
                out.spanners.push(Spanner {
                    from,
                    to,
                    ..spanner.clone()
                });
            }
        }
    }
    out.controls.clear();
    for control in &sheet.controls {
        // a rehearsal letter names one place
        let times = if control.kind == "reh" { 1 } else { usize::MAX };
        let heard = written.iter().filter_map(|run| run.get(&control.on));
        out.controls.extend(heard.take(times).map(|&on| Control {
            on,
            ..control.clone()
        }));
    }
    out.next_id = mint();
    Written { sheet: out, items }
}

/// The grid of the measures of `sheet` that `order` names, one after another.
fn grid_of(sheet: &Sheet, order: &[usize]) -> Grid {
    let grid = &sheet.grid;
    let mut out = Grid {
        meters: Vec::new(),
        multirests: grid.multirests,
        ..Grid::default()
    };
    let mut seen = std::collections::BTreeSet::new();
    for (at, &measure) in order.iter().enumerate() {
        let mut meter = grid.meter_at(measure);
        meter.measure = at;
        let same = |m: &super::model::Meter| (m.count, m.unit) == (meter.count, meter.unit);
        let changed = !out.meters.last().is_some_and(same);
        if changed {
            out.meters.push(meter);
        }
        if let Some((_, len)) = grid.irregular.iter().find(|(m, _)| *m == measure) {
            out.irregular.push((at, *len));
        }
        let key = sheet.key_at(measure);
        if at > 0 && key != sheet.key_at(order[at - 1]) {
            out.keys.push((at, key.to_owned()));
        }
        let groups = grid.beam_groups_said(measure);
        if out.beam_groups_said(at) != groups {
            let groups =
                groups.map_or_else(|| super::beams::default_groups(&meter), <[Ratio]>::to_vec);
            out.beam_groups.push((at, groups));
        }
        let barline = grid.barlines.iter().find(|(m, _)| *m == measure);
        if let Some((_, kind)) = barline.filter(|(_, kind)| !kind.starts_with("rpt")) {
            // a final barline is the last measure's
            if kind != "end" || at + 1 == order.len() {
                out.barlines.push((at, kind.clone()));
            }
        }
        if seen.insert(measure) {
            let breaks = grid.breaks.iter().filter(|(m, _)| *m == measure);
            out.breaks
                .extend(breaks.map(|(_, kind)| (at, kind.clone())));
        }
        if grid.repeats.contains(&measure) && at > 0 && order[at - 1] + 1 == measure {
            out.repeats.push(at);
        }
    }
    tidy(&mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Interpretation, Meter, Slot, Staff, performance, voice_to_sheet};

    /// Four bars of halves: two repeated in 2/4 and G, then two in 3/4 and F.
    fn repeated() -> Sheet {
        let half = |midi| Slot::note(vec![midi], 16);
        let beats = |midi, eighths| Slot::note(vec![midi], eighths * 4);
        let mut sheet = voice_to_sheet(
            &[half(67), half(69), beats(65, 6), beats(70, 6)],
            "2/4",
            "G2",
            "G",
        );
        sheet.grid.meters.push(Meter {
            measure: 2,
            count: 3,
            unit: 4,
        });
        sheet.grid.keys.push((2, "F".into()));
        sheet.grid.barlines = vec![(1, "rptend".into()), (3, "end".into())];
        sheet
    }

    fn ids(sheet: &Sheet) -> Vec<u64> {
        let items = sheet.staves[0].voices[0].items.iter();
        items.map(Item::id).collect()
    }

    /// **A second pass is measures of its own**: what comes after it is in its
    /// meter and its key where it is played, and nothing is left to repeat.
    #[test]
    fn what_follows_a_repeat_keeps_its_meter_and_its_key() {
        let mut sheet = repeated();
        let was = ids(&sheet);
        for (kind, from, to) in [("slur", 0, 1), ("crescendo", 1, 2)] {
            sheet.spanners.push(Spanner {
                kind: kind.into(),
                from: was[from],
                to: was[to],
                join: None,
                ratio: None,
            });
        }
        sheet.staves[0].clefs.push((Ratio::new(1, 1), "F4".into()));
        let Written { sheet: out, items } = written_out(&sheet);
        let now = ids(&out);
        assert_eq!(now.len(), 6);
        assert_eq!((now[0], now[1]), (was[0], was[1]), "the first pass");
        assert_eq!((now[4], now[5]), (was[2], was[3]));
        assert_eq!(items[&(was[0], 1)], now[2]);
        let meters: Vec<_> = out
            .grid
            .meters
            .iter()
            .map(|m| (m.measure, m.count))
            .collect();
        assert_eq!(meters, [(0, 2), (4, 3)]);
        assert_eq!(out.grid.keys, [(4, "F".to_string())]);
        assert_eq!(out.grid.barlines, [(5, "end".to_string())]);
        assert_eq!(out.staves[0].clefs, [(Ratio::new(2, 1), "F4".to_string())]);
        let lines: Vec<_> = out
            .spanners
            .iter()
            .map(|s| (s.kind.as_str(), s.from, s.to))
            .collect();
        assert_eq!(
            lines,
            [
                ("slur", now[0], now[1]),
                ("slur", now[2], now[3]),
                ("crescendo", now[3], now[4]),
            ]
        );
    }

    /// **It sounds as the score does**: the same notes at the same times.
    #[test]
    fn a_score_written_out_sounds_the_same() {
        let mut sheet = repeated();
        sheet.staves.push(Staff::default());
        sheet.grid.endings = vec![(1, 1, "1".into()), (2, 2, "2".into())];
        let out = written_out(&sheet).sheet;
        let heard = |sheet: &Sheet| -> Vec<(f64, f64, i32)> {
            let played = performance(sheet.clone(), &Interpretation::default()).unwrap();
            played.notes.iter().map(|n| (n.t, n.dur, n.pitch)).collect()
        };
        assert_eq!(heard(&out), heard(&sheet));
        assert_eq!(heard(&out).len(), 5);
    }

    /// One that plays straight through is itself.
    #[test]
    fn a_score_with_nothing_to_repeat_is_itself() {
        let mut sheet = repeated();
        sheet.grid.barlines.clear();
        sheet.assign_ids();
        let out = written_out(&sheet);
        assert_eq!(out.sheet, sheet);
        assert_eq!(out.items.len(), 4);
    }
}
