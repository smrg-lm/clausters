//! **Beams**: which notes shorter than a quarter are joined, and who said so.
//!
//! A beam is a [`Spanner`] of the kind [`BEAM`] over its first and last notes,
//! and the document holds every one there is: the engraver draws what is
//! written and lays out none of its own. What writes them is here:
//!
//! - **A measure is made of groups** ([`Grid::beam_groups`]), those its meter
//!   gives it ([`default_groups`]) or those the score says from a measure on.
//!   The notes of a group that carry flags are under one beam: a silence, a
//!   longer note or the group's end ends it.
//! - **Every edit leaves each group so written, but where a hand wrote
//!   something else.** A group whose beams are not the ones its notes and its
//!   meter give it is a hand's, and an edit leaves there what it finds: a beam
//!   broken, one across two groups, a passage of loose notes.
//! - **Nothing says who wrote a beam.** The difference is all there is to it,
//!   so [`by_hand`] takes it before an edit, dropping the beams the groups give
//!   and naming the notes a hand left [`LOOSE`], and [`settle`] writes the beams
//!   of the groups where nothing of the kind stands. A sequence of events keeps
//!   the first of the two, since the second is had from it.
//!
//! A beam and a tuplet are one inside the other, never across: a group's beam
//! is cut at the end of a tuplet that goes past it.

use std::collections::{HashMap, HashSet};

use super::model::{Grid, Item, Meter, Sheet, Spanner};
use super::tuplet::placed;
use clausters_core::math::ratio::Ratio;

/// The kind of [`Spanner`] a beam is.
pub const BEAM: &str = "beam";

/// The kind of [`Spanner`] that names a note a hand left with its flag, from
/// the note to itself: between [`by_hand`] and [`settle`], and in a sequence's
/// section. No sheet at rest has one.
pub const LOOSE: &str = "loose";

/// What a hand does to the beams of some notes.
pub const HOWS: [&str; 4] = ["join", "break", "none", "meter"];

/// **The groups `meter` gives a measure**, in order: a quarter each, or the
/// beat where it is longer; and for a meter counted in eighths or shorter,
/// threes and then twos, as few twos as fill it (`6/8` is 3 and 3, `5/8` is 3
/// and 2, `7/8` is 3, 2 and 2).
pub fn default_groups(meter: &Meter) -> Vec<Ratio> {
    let (count, unit) = (meter.count.max(1), meter.unit.max(1));
    if unit <= 4 {
        return vec![Ratio::new(1, unit); count as usize];
    }
    let twos = match count % 3 {
        0 => 0,
        2 => 1,
        _ if count >= 4 => 2,
        _ => return vec![Ratio::new(count, unit)],
    };
    let mut groups = vec![Ratio::new(3, unit); ((count - 2 * twos) / 3) as usize];
    groups.extend(vec![Ratio::new(2, unit); twos as usize]);
    groups
}

impl Grid {
    /// **What the score says of the groups of `measure`**: the last that was
    /// said at or before it and since its meter began, `None` where the meter's
    /// own hold. An empty list is every note loose.
    pub fn beam_groups_said(&self, measure: usize) -> Option<&[Ratio]> {
        let since = self
            .meters
            .iter()
            .map(|m| m.measure)
            .filter(|m| *m <= measure)
            .max()
            .unwrap_or(0);
        self.beam_groups
            .iter()
            .filter(|(m, _)| (since..=measure).contains(m))
            .max_by_key(|(m, _)| *m)
            .map(|(_, groups)| groups.as_slice())
    }

    /// Where each beam group of `measure` starts, from the measure's start. A
    /// first measure that is not whole is the end of one.
    fn group_starts(&self, measure: usize) -> Vec<Ratio> {
        let meter = self.meter_at(measure);
        let groups = match self.beam_groups_said(measure) {
            Some(said) if said.iter().any(Ratio::is_positive) => said.to_vec(),
            _ => default_groups(&meter),
        };
        let lasts = self.bar_len(measure);
        let missing = meter.bar() - lasts;
        let skip = if measure == 0 && missing.is_positive() {
            missing
        } else {
            Ratio::ZERO
        };
        let mut starts = vec![Ratio::ZERO];
        let mut at = Ratio::ZERO;
        for group in groups.iter().filter(|g| g.is_positive()).cycle() {
            at = at + *group;
            if at - skip >= lasts {
                break;
            }
            if at > skip {
                starts.push(at - skip);
            }
        }
        starts
    }
}

/// A voice as its beams are read: each item's group, and whether it has flags.
struct Voiced {
    /// The group each item starts in: its measure, and which of it.
    groups: Vec<(usize, usize)>,
    /// Whether each item is a note a beam may hold.
    flagged: Vec<bool>,
    /// The beams the groups give, by the items they go from and to.
    given: Vec<(usize, usize)>,
}

fn voiced(sheet: &Sheet, items: &[Item], broken: &HashSet<u64>) -> Voiced {
    let grid = &sheet.grid;
    let tuplets = placed(items, &sheet.spanners);
    let mut scales = vec![Ratio::ONE; items.len()];
    for tuplet in &tuplets {
        for scale in &mut scales[tuplet.first..=tuplet.last] {
            *scale = *scale * tuplet.span.ratio();
        }
    }
    let (mut measure, mut start) = (0, Ratio::ZERO);
    let mut starts = grid.group_starts(0);
    let mut at = Ratio::ZERO;
    let mut out = Voiced {
        groups: Vec::with_capacity(items.len()),
        flagged: Vec::with_capacity(items.len()),
        given: Vec::new(),
    };
    for (item, scale) in items.iter().zip(&scales) {
        while grid.bar_len(measure).is_positive() && at >= start + grid.bar_len(measure) {
            start = start + grid.bar_len(measure);
            measure += 1;
            starts = grid.group_starts(measure);
        }
        let group = starts.iter().filter(|s| **s <= at - start).count();
        out.groups.push((measure, group));
        out.flagged.push(
            item.sounds()
                && item.dur() / *scale < Ratio::new(1, 4)
                && !item.marks().is_some_and(|marks| marks.beat_repeat)
                && !broken.contains(&item.id()),
        );
        at = at + item.dur();
    }
    let loose = |measure| grid.beam_groups_said(measure).is_some_and(<[_]>::is_empty);
    let mut i = 0;
    while i < items.len() {
        let mut j = i + 1;
        if out.flagged[i] && !loose(out.groups[i].0) {
            while j < items.len() && out.flagged[j] && out.groups[j] == out.groups[i] {
                j += 1;
            }
            let mut runs = vec![(i, j - 1)];
            while let Some((a, b)) = runs.pop() {
                // a tuplet it is not whole in, nor whole inside of, cuts it
                let cut = tuplets.iter().find_map(|t| {
                    if a < t.first && t.first <= b && t.last > b {
                        Some(t.first)
                    } else if t.first < a && a <= t.last && t.last < b {
                        Some(t.last + 1)
                    } else {
                        None
                    }
                });
                match cut {
                    Some(at) => runs.extend([(at, b), (a, at - 1)]),
                    None if a < b => out.given.push((a, b)),
                    None => {}
                }
            }
        }
        i = j;
    }
    out
}

/// The notes written as a tremolo between two, which are under no beam.
fn alternating(sheet: &Sheet) -> HashSet<u64> {
    sheet
        .spanners
        .iter()
        .filter(|s| s.kind == "ftrem")
        .flat_map(|s| [s.from, s.to])
        .collect()
}

/// The beams of each voice, `[staff][voice]`, by the items they go from and to.
fn beams_of(sheet: &Sheet) -> Vec<Vec<Vec<(usize, usize)>>> {
    let mut at: HashMap<u64, (usize, usize, usize)> = HashMap::new();
    for (si, staff) in sheet.staves.iter().enumerate() {
        for (vi, voice) in staff.voices.iter().enumerate() {
            for (ii, item) in voice.items.iter().enumerate() {
                at.entry(item.id()).or_insert((si, vi, ii));
            }
        }
    }
    let mut out: Vec<Vec<Vec<(usize, usize)>>> = sheet
        .staves
        .iter()
        .map(|staff| vec![Vec::new(); staff.voices.len()])
        .collect();
    for beam in sheet.spanners.iter().filter(|s| s.kind == BEAM) {
        if let (Some(&(si, vi, a)), Some(&(sj, vj, b))) = (at.get(&beam.from), at.get(&beam.to))
            && (si, vi) == (sj, vj)
        {
            out[si][vi].push((a.min(b), a.max(b)));
        }
    }
    out
}

fn spanner(kind: &str, from: u64, to: u64) -> Spanner {
    Spanner {
        kind: kind.to_string(),
        from,
        to,
        join: None,
        ratio: None,
    }
}

/// **Leaves of `sheet`'s beams what a hand wrote**: the beams the groups give
/// go, where a group has just those, and in a group that has others each note
/// under none is named [`LOOSE`]. [`settle`] is the way back.
pub fn by_hand(sheet: &mut Sheet) {
    sheet.assign_ids();
    let (broken, beams) = (alternating(sheet), beams_of(sheet));
    let mut given: HashSet<(u64, u64)> = HashSet::new();
    let mut loose = Vec::new();
    for (staff, beams) in sheet.staves.iter().zip(&beams) {
        for (voice, beams) in staff.voices.iter().zip(beams) {
            let items = &voice.items;
            let read = voiced(sheet, items, &broken);
            let theirs: HashSet<(usize, usize)> = read.given.iter().copied().collect();
            let there: HashSet<(usize, usize)> = beams.iter().copied().collect();
            let mut hands: HashSet<(usize, usize)> = HashSet::new();
            for beam in beams.iter().filter(|b| !theirs.contains(b)) {
                hands.extend(&read.groups[beam.0..=beam.1]);
            }
            for beam in read.given.iter().filter(|b| !there.contains(b)) {
                hands.insert(read.groups[beam.0]);
            }
            let kept = |beam: &(usize, usize)| {
                !theirs.contains(beam) || hands.contains(&read.groups[beam.0])
            };
            let mut under = vec![false; items.len()];
            for beam in beams {
                if kept(beam) {
                    under[beam.0..=beam.1].fill(true);
                } else {
                    let ends = (items[beam.0].id(), items[beam.1].id());
                    given.extend([ends, (ends.1, ends.0)]);
                }
            }
            for (k, item) in items.iter().enumerate() {
                if read.flagged[k] && !under[k] && hands.contains(&read.groups[k]) {
                    loose.push(spanner(LOOSE, item.id(), item.id()));
                }
            }
        }
    }
    sheet
        .spanners
        .retain(|s| s.kind != LOOSE && !(s.kind == BEAM && given.contains(&(s.from, s.to))));
    sheet.spanners.extend(loose);
}

/// **Writes the beams the groups give, but in a group where a hand's stand**:
/// one with a beam in it, or with a note named [`LOOSE`]. A beam over a note
/// that has no flags any more is no beam, and goes.
pub fn settle(sheet: &mut Sheet) {
    sheet.assign_ids();
    let (broken, beams) = (alternating(sheet), beams_of(sheet));
    let loose: HashSet<u64> = sheet
        .spanners
        .iter()
        .filter(|s| s.kind == LOOSE)
        .map(|s| s.from)
        .collect();
    let mut gone: HashSet<(u64, u64)> = HashSet::new();
    let mut given = Vec::new();
    for (staff, beams) in sheet.staves.iter().zip(&beams) {
        for (voice, beams) in staff.voices.iter().zip(beams) {
            let items = &voice.items;
            let read = voiced(sheet, items, &broken);
            let mut hands: HashSet<(usize, usize)> = HashSet::new();
            for &(a, b) in beams {
                if (a..=b).any(|k| items[k].sounds() && !read.flagged[k]) {
                    let ends = (items[a].id(), items[b].id());
                    gone.extend([ends, (ends.1, ends.0)]);
                } else {
                    hands.extend(&read.groups[a..=b]);
                }
            }
            for (item, group) in items.iter().zip(&read.groups) {
                if loose.contains(&item.id()) {
                    hands.insert(*group);
                }
            }
            for (a, b) in read.given {
                if !hands.contains(&read.groups[a]) {
                    given.push(spanner(BEAM, items[a].id(), items[b].id()));
                }
            }
        }
    }
    sheet
        .spanners
        .retain(|s| s.kind != LOOSE && !(s.kind == BEAM && gone.contains(&(s.from, s.to))));
    sheet.spanners.extend(given);
}

/// **What a hand does to the beams of the notes `ids`**, one of [`HOWS`]: one
/// beam from the first of them to the last (`join`), a beam that ends before
/// each of them and another that starts at it (`break`), each of them out of
/// the beam it is under (`none`), or the beams of their groups as the meter
/// gives them (`meter`). What is left of a beam another cut goes on where it
/// has two notes.
///
/// # Errors
/// When a note is not on the sheet, when they are in several voices, or when a
/// beam is asked over a note that has no flags.
pub fn beam(mut sheet: Sheet, ids: &[u64], how: &str) -> Result<Sheet, String> {
    if !HOWS.contains(&how) {
        return Err(format!(
            "a beam is not written by {how}; it is one of {}",
            HOWS.join(", ")
        ));
    }
    sheet.assign_ids();
    let mut picked = Vec::with_capacity(ids.len());
    for &id in ids {
        picked.push(
            sheet
                .locate(id)
                .ok_or_else(|| format!("no item with id {id} is in this score"))?,
        );
    }
    picked.sort_unstable();
    let (Some(&first), Some(&last)) = (picked.first(), picked.last()) else {
        return Err("a beam is written over notes, and none was named".into());
    };
    if how == "join" && (first.0, first.1) != (last.0, last.1) {
        return Err("a beam joins the notes of one voice".into());
    }
    let broken = alternating(&sheet);
    let beams = beams_of(&sheet);
    let mut voices: Vec<(usize, usize)> = picked.iter().map(|p| (p.0, p.1)).collect();
    voices.dedup();
    for (si, vi) in voices {
        let items = &sheet.staves[si].voices[vi].items;
        let read = voiced(&sheet, items, &broken);
        let at: Vec<usize> = picked
            .iter()
            .filter(|p| (p.0, p.1) == (si, vi))
            .map(|p| p.2)
            .collect();
        let mut now = beams[si][vi].clone();
        match how {
            "join" => {
                let (a, b) = (at[0], at[at.len() - 1]);
                let notes: Vec<usize> = (a..=b).filter(|&k| items[k].sounds()).collect();
                if notes.len() < 2 || notes.iter().any(|&k| !read.flagged[k]) {
                    return Err(
                        "a beam joins two notes or more, each shorter than a quarter".into(),
                    );
                }
                without(&mut now, |k| (a..=b).contains(&k));
                now.push((a, b));
            }
            "break" => {
                for &k in &at {
                    let cut = |&(a, b): &(usize, usize)| {
                        if a < k && k <= b {
                            vec![(a, k - 1), (k, b)]
                        } else {
                            vec![(a, b)]
                        }
                    };
                    now = now.iter().flat_map(cut).collect();
                }
            }
            "none" => without(&mut now, |k| at.contains(&k)),
            _ => {
                let groups: HashSet<(usize, usize)> = at.iter().map(|&k| read.groups[k]).collect();
                without(&mut now, |k| groups.contains(&read.groups[k]));
                let given = read.given.iter().copied();
                now.extend(given.filter(|(a, _)| groups.contains(&read.groups[*a])));
            }
        }
        now.retain(|&(a, b)| (a..=b).filter(|&k| items[k].sounds()).count() > 1);
        let held: HashSet<u64> = items.iter().map(Item::id).collect();
        let now: Vec<Spanner> = now
            .iter()
            .map(|&(a, b)| spanner(BEAM, items[a].id(), items[b].id()))
            .collect();
        sheet
            .spanners
            .retain(|s| s.kind != BEAM || !held.contains(&s.from) || !held.contains(&s.to));
        sheet.spanners.extend(now);
    }
    Ok(sheet)
}

/// `beams` with the items `out` says out of them, each in the pieces that are
/// left on either side.
fn without(beams: &mut Vec<(usize, usize)>, out: impl Fn(usize) -> bool) {
    let mut left = Vec::with_capacity(beams.len());
    for &(a, b) in beams.iter() {
        let mut from = None;
        for k in a..=b {
            match (out(k), from) {
                (false, None) => from = Some(k),
                (true, Some(start)) => {
                    left.push((start, k - 1));
                    from = None;
                }
                _ => {}
            }
        }
        left.extend(from.map(|start| (start, b)));
    }
    *beams = left;
}

/// **Say the beam groups of the measures from `measure` on** (from one), until
/// the next that says others or the next change of meter: their lengths in
/// order, over again where they do not fill the measure; none at all for every
/// note loose; and `None` for what the meter gives.
///
/// # Errors
/// When there is no such measure, or a group is not a value with at most one
/// dot, which is how the document says it.
pub fn set_beam_groups(
    mut sheet: Sheet,
    measure: usize,
    groups: Option<&[Ratio]>,
) -> Result<Sheet, String> {
    let Some(at) = measure.checked_sub(1) else {
        return Err("measures are numbered from 1, so there is no measure 0".into());
    };
    if let Some(bad) = groups
        .into_iter()
        .flatten()
        .find(|group| group_said(**group).is_none())
    {
        return Err(format!(
            "a beam group lasts a value, dotted or not, and {bad} of a whole note is none"
        ));
    }
    sheet.grid.beam_groups.retain(|(m, _)| *m != at);
    // what the measures before say goes on here, and has to be said over
    let groups = match groups {
        Some(groups) => Some(groups.to_vec()),
        None => sheet
            .grid
            .beam_groups_said(at)
            .is_some()
            .then(|| default_groups(&sheet.grid.meter_at(at))),
    };
    if let Some(groups) = groups {
        sheet.grid.beam_groups.push((at, groups));
        sheet.grid.beam_groups.sort();
    }
    Ok(sheet)
}

/// A group as the document says it: its value, and a dot where it has one.
fn group_said(group: Ratio) -> Option<String> {
    let (n, d) = (group.numer(), group.denom());
    match n {
        1 if d.is_positive() && d.count_ones() == 1 => Some(d.to_string()),
        3 if d >= 2 && d.count_ones() == 1 => Some(format!("{}.", d / 2)),
        _ => None,
    }
}

/// The groups as `@beam.group` says them: `"4,4"`, `"4.,4"`, and `"none"` for
/// every note loose.
pub(super) fn groups_text(groups: &[Ratio]) -> String {
    if groups.is_empty() {
        return "none".into();
    }
    let said: Vec<String> = groups.iter().filter_map(|g| group_said(*g)).collect();
    said.join(",")
}

/// What [`groups_text`] wrote, or `None` for what somebody else's document says
/// some other way.
pub(super) fn groups_read(text: &str) -> Option<Vec<Ratio>> {
    if text.trim() == "none" {
        return Some(Vec::new());
    }
    text.split(',')
        .map(|part| {
            let part = part.trim();
            let (value, dotted) = match part.strip_suffix('.') {
                Some(value) => (value, true),
                None => (part, false),
            };
            let value: i64 = value.parse().ok().filter(|v| *v > 0)?;
            Some(if dotted {
                Ratio::new(3, value * 2)
            } else {
                Ratio::new(1, value)
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Marks, Pitch, Staff, Voice};
    use crate::{Op, apply, mei_to_sheet, sheet_to_mei};

    fn item(id: u64, (n, d): (i64, i64), sounds: bool) -> Item {
        let dur = Ratio::new(n, d);
        if !sounds {
            return Item::Rest { id, dur };
        }
        Item::Note {
            id,
            pitches: vec![Pitch::from_midi(60 + id as i32 % 12, false)],
            dur,
            tie: false,
            marks: Marks::default(),
        }
    }

    /// One voice of notes, a negative length a rest, numbered from one.
    fn sheet(count: i64, unit: i64, values: &[(i64, i64)]) -> Sheet {
        let items = (1..)
            .zip(values)
            .map(|(id, &(n, d))| item(id, (n.abs(), d), n > 0))
            .collect();
        let mut sheet = Sheet {
            grid: Grid::uniform(count, unit),
            staves: vec![Staff {
                voices: vec![Voice { items }],
                ..Staff::default()
            }],
            ..Sheet::default()
        };
        settle(&mut sheet);
        sheet
    }

    fn beams(sheet: &Sheet) -> Vec<(u64, u64)> {
        let mut out: Vec<(u64, u64)> = sheet
            .spanners
            .iter()
            .filter(|s| s.kind == BEAM)
            .map(|s| (s.from, s.to))
            .collect();
        out.sort_unstable();
        out
    }

    fn act(sheet: Sheet, ids: &[u64], how: &str) -> Sheet {
        let ids = ids.to_vec();
        let how = how.to_string();
        apply(sheet, &Op::Beam { ids, how }).unwrap()
    }

    fn groups(sheet: Sheet, groups: Option<&[(i64, i64)]>) -> Sheet {
        let groups = groups.map(|g| g.iter().map(|&(n, d)| Ratio::new(n, d)).collect());
        apply(sheet, &Op::SetBeamGroups { measure: 1, groups }).unwrap()
    }

    /// The document of `sheet` read again has its beams and its groups.
    fn kept(sheet: &Sheet) {
        let back = mei_to_sheet(&sheet_to_mei(sheet).unwrap()).unwrap();
        assert_eq!(beams(&back), beams(sheet));
        assert_eq!(back.grid.beam_groups, sheet.grid.beam_groups);
    }

    #[test]
    fn a_meter_gives_its_groups_and_a_score_says_others() {
        let eight = sheet(4, 4, &[(1, 8); 8]);
        assert_eq!(beams(&eight), [(1, 2), (3, 4), (5, 6), (7, 8)]);
        let halves = groups(eight, Some(&[(1, 2), (1, 2)]));
        assert_eq!(beams(&halves), [(1, 4), (5, 8)]);
        kept(&halves);
        assert_eq!(beams(&groups(halves.clone(), None)).len(), 4);
        let vocal = groups(halves, Some(&[]));
        assert!(beams(&vocal).is_empty());
        kept(&vocal);

        let five = sheet(5, 8, &[(1, 8); 5]);
        assert_eq!(beams(&five), [(1, 3), (4, 5)]);
        let other = groups(five, Some(&[(1, 4), (3, 8)]));
        assert_eq!(beams(&other), [(1, 2), (3, 5)]);
        kept(&other);
        assert_eq!(beams(&sheet(6, 8, &[(1, 8); 6])), [(1, 3), (4, 6)]);
        assert_eq!(beams(&sheet(7, 8, &[(1, 8); 7])), [(1, 3), (4, 5), (6, 7)]);
    }

    #[test]
    fn a_silence_or_a_longer_note_ends_a_beam() {
        let s = sheet(
            4,
            4,
            &[(1, 16), (1, 16), (-1, 16), (1, 16), (1, 8), (1, 4), (1, 8)],
        );
        assert_eq!(beams(&s), [(1, 2)]);
        // a first measure of one beat and a half is the end of a whole one
        let mut pickup = sheet(4, 4, &[(1, 8); 3]);
        pickup.grid.irregular = vec![(0, Ratio::new(3, 8))];
        pickup.spanners.clear();
        settle(&mut pickup);
        assert_eq!(beams(&pickup), [(2, 3)]);
    }

    #[test]
    fn a_beam_goes_inside_a_tuplet_or_around_it() {
        // six triplet eighths in one group of six, and an eighth beside a
        // triplet of sixteenths
        let mut s = sheet(4, 4, &[(1, 12); 6]);
        kept(&s);
        assert_eq!(beams(&s), [(1, 3), (4, 6)]);
        s.spanners = vec![Spanner {
            ratio: Some((6, 4)),
            ..spanner("tuplet", 1, 6)
        }];
        settle(&mut s);
        assert_eq!(beams(&s), [(1, 3), (4, 6)]);
        kept(&s);
        let mixed = sheet(4, 4, &[(1, 8), (1, 24), (1, 24), (1, 24)]);
        assert_eq!(beams(&mixed), [(1, 4)]);
        kept(&mixed);
    }

    #[test]
    fn what_a_hand_wrote_stays_and_the_rest_follows_the_edit() {
        let s = sheet(4, 4, &[(1, 16); 8]);
        assert_eq!(beams(&s), [(1, 4), (5, 8)]);
        let broken = act(s, &[3], "break");
        assert_eq!(beams(&broken), [(1, 2), (3, 4), (5, 8)]);
        kept(&broken);
        // an edit of the other group writes that one again, and not this
        let dur = Ratio::new(1, 4);
        let edited = apply(broken, &Op::SetDur { id: 6, dur }).unwrap();
        assert_eq!(beams(&edited), [(1, 2), (3, 4)]);

        let s = sheet(4, 4, &[(1, 8); 8]);
        let across = act(s, &[2, 3], "join");
        assert_eq!(beams(&across), [(2, 3), (5, 6), (7, 8)]);
        let loose = act(across, &[5, 6], "none");
        assert_eq!(beams(&loose), [(2, 3), (7, 8)]);
        kept(&loose);
        let again = act(loose, &[1, 3, 5], "meter");
        assert_eq!(beams(&again), [(1, 2), (3, 4), (5, 6), (7, 8)]);
        assert!(beam(again, &[1, 99], "join").is_err());
        assert!(beam(sheet(4, 4, &[(1, 4), (1, 8)]), &[1, 2], "join").is_err());
    }

    #[test]
    fn what_is_taken_before_an_edit_is_given_back_after_it() {
        let s = act(sheet(4, 4, &[(1, 8); 8]), &[1], "none");
        let mut hand = s.clone();
        by_hand(&mut hand);
        assert!(beams(&hand).is_empty(), "the groups' are not kept");
        assert_eq!(hand.spanners.len(), 2, "the two loose notes");
        settle(&mut hand);
        assert_eq!(beams(&hand), beams(&s));
        assert!(hand.spanners.iter().all(|s| s.kind != LOOSE));
    }
}
