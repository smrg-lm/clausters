//! **Tuplets**: a stretch of a voice that is divided in its own way -- `num`
//! equal values in the time of `numbase` of them.
//!
//! A tuplet is a space of time as a measure is one, and it is written in as a
//! measure is: inside it every value lasts what its proportion makes of it, a
//! rest of it is written over like any other, and nothing in it moves what is
//! outside. A tuplet may hold others, to any depth, and then a value lasts
//! what all the proportions around it make of it together. There is one rule
//! for all of them, whatever the numbers, and it is here:
//!
//! - **What the tuplets of a voice are** ([`spans`], [`units`]). One is
//!   *written* as a [`Spanner`] of the kind [`TUPLET`] over its first and last
//!   items, with its proportion, and the emitter and the reader keep it so. A
//!   run of items that names none is read off its durations, which are exact:
//!   `1/12` can only be an eighth of a triplet. That reading cannot say a
//!   tuplet inside another, nor tell two triplets from a sextuplet, which is
//!   what the written one is for.
//! - **How a value is laid out from a place** ([`spread`]): over what follows,
//!   each part in the proportion of where it is.
//! - **What writing over a stretch leaves** ([`overwrite`]).
//! - **Making one, and taking one away** ([`divide`], [`dissolve`]).

use super::mei::{parts, single_value, ticks, value_ratio};
use super::model::{Item, Sheet, Spanner};
use clausters_core::math::ratio::Ratio;

/// The kind of [`Spanner`] a written tuplet is.
pub const TUPLET: &str = "tuplet";

/// A tuplet of a voice, by the time it takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TupletSpan {
    /// Where it starts, in whole notes from the start of the score.
    pub start: Ratio,
    /// Where it ends.
    pub end: Ratio,
    /// How many of its values it holds...
    pub num: i64,
    /// ...in the time of how many.
    pub numbase: i64,
}

impl TupletSpan {
    /// What one of its values lasts, as a share of what it is written as.
    pub fn ratio(&self) -> Ratio {
        Ratio::new(self.numbase, self.num)
    }

    /// Whether it holds the time `at`.
    fn holds(&self, at: Ratio) -> bool {
        self.start <= at && at < self.end
    }
}

/// One unit of a voice as the page writes it: an item, by its index, or a
/// tuplet around units of its own.
pub(super) enum Unit {
    Item(usize),
    Tuplet(Group),
}

/// A tuplet over the items `first..=last`.
pub(super) struct Group {
    pub num: i64,
    pub numbase: i64,
    pub first: usize,
    pub last: usize,
    pub units: Vec<Unit>,
}

/// The tuplet a written value belongs to by its number alone, or `None` for a
/// plain value.
///
/// A written value is a power-of-two fraction of a whole note, possibly
/// dotted, so a duration whose denominator carries any **odd** factor is
/// inside a tuplet -- and that odd factor is how many notes are in the time of
/// the nearest power of two below it. A triplet eighth is `1/12`: the odd part
/// of 12 is 3, so it is 3 in the time of 2, and its *written* value is
/// `1/12 * 3/2 = 1/8`, an eighth.
fn implied(dur: Ratio) -> Option<(i64, i64)> {
    let mut odd = dur.denom();
    while odd % 2 == 0 {
        odd /= 2;
    }
    if odd == 1 {
        return None;
    }
    Some((odd, below(odd)))
}

/// The power of two under `odd`: 3 are in the time of 2, 5 and 7 in that of 4.
fn below(odd: i64) -> i64 {
    let mut base = 1;
    while base * 2 < odd {
        base *= 2;
    }
    base
}

/// The run from `from` whose values, of any kind, first add up to a plain
/// length: where it ends, and the odd number that divides them all. `None`
/// where they never do before `hi` or a written tuplet.
fn mixed(
    value: &impl Fn(usize) -> Ratio,
    from: usize,
    hi: usize,
    said: &[(usize, usize, i64, i64)],
) -> Option<(usize, i64)> {
    let mut odd = 1;
    let mut total = Ratio::ZERO;
    for k in from..hi {
        if said.iter().any(|&(first, ..)| first == k) {
            return None;
        }
        total = total + value(k);
        if let Some((num, _)) = implied(value(k)) {
            // the least that both divide
            odd = Ratio::new(odd, num).numer() * num;
        }
        if implied(total).is_none() {
            return Some((k + 1, odd));
        }
    }
    None
}

/// The written tuplets over `items`, `(first, last, num, numbase)` with the
/// one around others before them.
fn written(items: &[Item], spanners: &[Spanner]) -> Vec<(usize, usize, i64, i64)> {
    let index = |id: u64| items.iter().position(|item| item.id() == id);
    let mut out: Vec<(usize, usize, i64, i64)> = spanners
        .iter()
        .filter(|s| s.kind == TUPLET)
        .filter_map(|s| {
            let (num, numbase) = s.ratio.filter(|(n, b)| *n > 0 && *b > 0)?;
            let (a, b) = (index(s.from)?, index(s.to)?);
            Some((a.min(b), a.max(b), num, numbase))
        })
        .collect();
    out.sort_by_key(|&(first, last, ..)| (first, std::cmp::Reverse(last)));
    out
}

/// **A voice as the units the page writes**: its items, and its tuplets
/// around theirs, nested as they are.
///
/// Where no tuplet is written and a duration implies one, the run of items
/// that share it is a tuplet, and **it ends where it first fills a written
/// value**: three triplet eighths are a quarter and a tuplet, and the three
/// after them are the next one, so a line in triplets is a tuplet to a beat
/// rather than one as long as the line.
pub(super) fn units(items: &[Item], spanners: &[Spanner]) -> Vec<Unit> {
    build(items, &written(items, spanners), 0, items.len(), Ratio::ONE)
}

/// The units of `items[lo..hi]`, whose values last `scale` of what they are
/// written as; `said` are the written tuplets that may be among them.
fn build(
    items: &[Item],
    said: &[(usize, usize, i64, i64)],
    lo: usize,
    hi: usize,
    scale: Ratio,
) -> Vec<Unit> {
    let mut out = Vec::new();
    let mut i = lo;
    while i < hi {
        let here = said
            .iter()
            .position(|&(first, last, ..)| first == i && last < hi);
        if let Some(k) = here {
            let (first, last, num, numbase) = said[k];
            let scale = scale * Ratio::new(numbase, num);
            out.push(Unit::Tuplet(Group {
                num,
                numbase,
                first,
                last,
                units: build(items, &said[k + 1..], first, last + 1, scale),
            }));
            i = last + 1;
            continue;
        }
        let value = |k: usize| items[k].dur() / scale;
        let Some((num, numbase)) = implied(value(i)) else {
            out.push(Unit::Item(i));
            i += 1;
            continue;
        };
        let mut j = i + 1;
        let mut total = value(i);
        while j < hi
            && implied(total).is_some()
            && implied(value(j)) == Some((num, numbase))
            && !said.iter().any(|&(first, ..)| first == j)
        {
            total = total + value(j);
            j += 1;
        }
        let (mut num, mut numbase) = (num, numbase);
        // one kind of value alone fills nothing: with whatever follows it, in
        // the proportion all of them are written in
        if implied(total).is_some()
            && let Some((until, odd)) = mixed(&value, i, hi, said)
        {
            j = until;
            num = odd;
            numbase = below(odd);
        }
        out.push(Unit::Tuplet(Group {
            num,
            numbase,
            first: i,
            last: j - 1,
            units: (i..j).map(Unit::Item).collect(),
        }));
        i = j;
    }
    out
}

/// A tuplet of a voice, by its items and by its time.
#[derive(Clone, Copy)]
pub(super) struct Placed {
    pub first: usize,
    pub last: usize,
    pub span: TupletSpan,
}

/// **Every tuplet of a voice**, written or implied, each before the ones
/// inside it.
pub(super) fn placed(items: &[Item], spanners: &[Spanner]) -> Vec<Placed> {
    let mut onsets = vec![Ratio::ZERO];
    for item in items {
        onsets.push(onsets[onsets.len() - 1] + item.dur());
    }
    fn walk(units: &[Unit], onsets: &[Ratio], out: &mut Vec<Placed>) {
        for unit in units {
            if let Unit::Tuplet(group) = unit {
                out.push(Placed {
                    first: group.first,
                    last: group.last,
                    span: TupletSpan {
                        start: onsets[group.first],
                        end: onsets[group.last + 1],
                        num: group.num,
                        numbase: group.numbase,
                    },
                });
                walk(&group.units, onsets, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(&units(items, spanners), &onsets, &mut out);
    out
}

/// The items of a voice, or none for a voice the sheet does not have.
fn items_of(sheet: &Sheet, staff: usize, voice: usize) -> &[Item] {
    sheet
        .staves
        .get(staff)
        .and_then(|s| s.voices.get(voice))
        .map_or(&[], |v| v.items.as_slice())
}

/// **The tuplets of a voice**, in time, each before the ones inside it.
pub fn spans(sheet: &Sheet, staff: usize, voice: usize) -> Vec<TupletSpan> {
    placed(items_of(sheet, staff, voice), &sheet.spanners)
        .into_iter()
        .map(|placed| placed.span)
        .collect()
}

/// **The tuplets the time `at` of a voice is inside**, the outermost first:
/// none where it is written in plain values.
pub fn around(sheet: &Sheet, staff: usize, voice: usize, at: Ratio) -> Vec<TupletSpan> {
    let mut out = spans(sheet, staff, voice);
    out.retain(|span| span.holds(at));
    out
}

/// What a value lasts inside all of `around`, as a share of what it is
/// written as.
pub(super) fn scale_of<'a>(around: impl IntoIterator<Item = &'a TupletSpan>) -> Ratio {
    around
        .into_iter()
        .fold(Ratio::ONE, |scale, span| scale * span.ratio())
}

/// What a value written at the time `at` of a voice lasts, as a share of what
/// it is written as: one outside every tuplet.
pub fn scale_at(sheet: &Sheet, staff: usize, voice: usize, at: Ratio) -> Ratio {
    scale_of(&around(sheet, staff, voice, at))
}

/// **How the value `written` is laid out from `at`**, each part as where it
/// starts and how long it lasts: a value is distributed over the spaces that
/// follow, plain time and tuplets to any depth. Each takes as much of it as is
/// written there up to where the space ends, at its own proportion, and what
/// is left goes on into the next. So a quarter on the last eighth of a triplet
/// is that eighth and one more: a plain one, or the first of the next triplet.
///
/// A barline ends no space, since the page cuts a value there by itself. The
/// last measure does: what does not fit in it is not written, and past it
/// nothing is, since a measure is added by adding measures and by nothing else.
pub fn spread(
    sheet: &Sheet,
    staff: usize,
    voice: usize,
    at: Ratio,
    written: Ratio,
) -> Vec<(Ratio, Ratio)> {
    let limit = sheet
        .grid
        .measure_start(super::interp::measure_count(sheet));
    let spans = spans(sheet, staff, voice);
    let mut out = Vec::new();
    let (mut at, mut left) = (at, written);
    while left.is_positive() && at < limit {
        let scale = scale_of(spans.iter().filter(|span| span.holds(at)));
        let ends = spans
            .iter()
            .flat_map(|span| [span.start, span.end])
            .filter(|edge| *edge > at)
            .fold(limit, Ratio::min);
        let dur = (left * scale).min(ends - at);
        out.push((at, dur));
        left = left - dur / scale;
        at = at + dur;
    }
    out
}

/// **Writes `item` over a voice from `at`**, as long as it says it is there:
/// its value laid out over what follows ([`spread`]), a note's parts tied. The
/// tuplets it is written in stay.
///
/// # Errors
/// When the time is before the start, or the staff is not there.
pub(super) fn write_over(
    sheet: &mut Sheet,
    (staff, voice): (usize, usize),
    at: Ratio,
    item: Item,
) -> Result<(), String> {
    if at < Ratio::ZERO {
        return Err(format!("{at} is before the start of the score"));
    }
    if staff >= sheet.staves.len() {
        return Err(format!("this score has no staff {staff}"));
    }
    let written = item.dur() / scale_at(sheet, staff, voice, at);
    let laid = spread(sheet, staff, voice, at, written);
    let count = laid.len();
    for (k, (at, dur)) in laid.into_iter().enumerate() {
        let inside = around(sheet, staff, voice, at);
        let mut part = item.with_dur(dur);
        if k > 0 {
            part = part.with_id(sheet.mint());
        }
        if let Item::Note { tie, marks, .. } = &mut part {
            *tie |= k + 1 < count;
            if k > 0 {
                *marks = Default::default();
            }
        }
        let parts = in_values(part, scale_of(&inside), &mut || sheet.mint());
        // one it fills is still the tuplet it is written in
        let filled: Vec<TupletSpan> = inside
            .into_iter()
            .filter(|span| span.start == at && span.end == at + dur)
            .collect();
        overwrite(sheet, (staff, voice), at, parts, &filled, false)?;
    }
    Ok(())
}

/// `item` as the values it is written in where a value lasts `scale` of
/// itself: one item each, a note's tied. Outside a tuplet an item is whole,
/// whatever it lasts, and the page splits it.
fn in_values(item: Item, scale: Ratio, mint: &mut dyn FnMut() -> u64) -> Vec<Item> {
    let Ok(length) = ticks(item.dur() / scale) else {
        return vec![item];
    };
    if scale == Ratio::ONE || single_value(length).is_some() {
        return vec![item];
    }
    let values = parts(length);
    let count = values.len();
    let mut out: Vec<Item> = Vec::new();
    for (k, value) in values.into_iter().enumerate() {
        let mut part = item.with_dur(value_ratio(value) * scale);
        if k > 0 {
            part = part.with_id(mint());
        }
        if let Item::Note { tie, marks, .. } = &mut part {
            *tie |= k + 1 < count;
            if k > 0 {
                *marks = Default::default();
            }
        }
        out.push(part);
    }
    out
}

/// **The tuplets of a voice, written as `spans` says**: what each is over is
/// read from its time, so an edit that changed the items inside one, or its
/// first or last, leaves it over what is there now.
fn write_spans(sheet: &mut Sheet, staff: usize, voice: usize, spans: &[TupletSpan], were: &[u64]) {
    let mut starts = std::collections::HashMap::new();
    let mut ends = std::collections::HashMap::new();
    let mut onset = Ratio::ZERO;
    for item in items_of(sheet, staff, voice) {
        starts.insert(onset, item.id());
        onset = onset + item.dur();
        ends.insert(onset, item.id());
    }
    sheet
        .spanners
        .retain(|s| s.kind != TUPLET || !(were.contains(&s.from) || were.contains(&s.to)));
    for span in spans {
        if let (Some(from), Some(to)) = (starts.get(&span.start), ends.get(&span.end)) {
            sheet.spanners.push(Spanner {
                kind: TUPLET.to_string(),
                from: *from,
                to: *to,
                join: None,
                ratio: Some((span.num, span.numbase)),
            });
        }
    }
}

/// The ids of a voice's items.
fn ids_of(items: &[Item]) -> Vec<u64> {
    items.iter().map(Item::id).collect()
}

/// **Where a stretch that takes the tuplets under it starts**: at `at`, or
/// where the outermost tuplet around it does, since a time inside a tuplet is
/// no place for a value outside one.
pub(super) fn clear_start(sheet: &Sheet, staff: usize, voice: usize, at: Ratio) -> Ratio {
    around(sheet, staff, voice, at)
        .first()
        .map_or(at, |outer| outer.start)
}

/// **Writes `new` over a voice from `at`**, which is what note entry and a
/// paste do: the stretch it covers is replaced and nothing else moves. `inner`
/// are the tuplets of what is written, in the score's time.
///
/// What the stretch covered goes. An item it starts inside keeps the part
/// before it, and one it ends inside leaves a rest for the part after. A
/// tuplet the stretch is inside stays, with the rest of what it held; one it
/// covers whole goes; and one it ends inside, having started before it, goes
/// whole with a rest for what it did not cover, since part of a tuplet is not
/// a value. A voice that ends before `at` is padded with a rest to it, and one
/// the staff does not have yet is made.
///
/// `through` writes over the tuplets the stretch is inside as well, which go
/// whole: what a paste does, whose values are its own. It starts where the
/// outermost of them does ([`clear_start`]).
///
/// The ids of the sheet and of `new` are the caller's to have given.
///
/// # Errors
/// When the stretch starts inside a tuplet and goes past its end, or the
/// staff is not there.
pub(super) fn overwrite(
    sheet: &mut Sheet,
    (staff, voice): (usize, usize),
    at: Ratio,
    new: Vec<Item>,
    inner: &[TupletSpan],
    through: bool,
) -> Result<(), String> {
    if at < Ratio::ZERO {
        return Err(format!("{at} is before the start of the score"));
    }
    if staff >= sheet.staves.len() {
        return Err(format!("this score has no staff {staff}"));
    }
    let end = new.iter().fold(at, |end, item| end + item.dur());
    let points = super::operators::points(sheet);
    let mut kept: Vec<TupletSpan> = Vec::new();
    // where what is written over ends: past `end` where a tuplet goes whole
    let mut clear = end;
    for span in spans(sheet, staff, voice) {
        let apart = span.end <= at || span.start >= end;
        let around = span.start <= at && end <= span.end;
        let covered = at <= span.start && span.end <= end;
        if covered {
            continue;
        }
        if apart || (around && !through) {
            kept.push(span);
        } else if at < span.start || (through && at == span.start) {
            clear = clear.max(span.end);
        } else {
            return Err(format!(
                "that is longer than what is left of the tuplet of {} in the time of {}",
                span.num, span.numbase
            ));
        }
    }
    // the ones inside a tuplet that goes, go with it
    kept.retain(|span| span.start < end || span.start >= clear);
    let scale = |t: Ratio| scale_of(kept.iter().filter(|span| span.holds(t)));

    let mut next = sheet.next_id;
    let mut mint = || {
        next += 1;
        next - 1
    };
    let voices = &mut sheet.staves[staff].voices;
    while voices.len() <= voice {
        voices.push(super::model::Voice::default());
    }
    let old = std::mem::take(&mut voices[voice].items);
    let were = ids_of(&old);
    let mut before: Vec<Item> = Vec::new();
    let mut after: Vec<Item> = Vec::new();
    let mut onset = Ratio::ZERO;
    for item in old {
        let (start, stop) = (onset, onset + item.dur());
        onset = stop;
        if stop <= at {
            before.push(item);
        } else if start >= clear {
            after.push(item);
        } else {
            // the part before the stretch stays the item it was, shorter
            if start < at {
                before.extend(in_values(
                    item.with_dur(at - start),
                    scale(start),
                    &mut mint,
                ));
            }
            clear = clear.max(stop);
        }
    }
    // and what is left after it is silence: what sounded there was the item
    // that was written over
    if clear > end && end < onset {
        let dur = clear - end;
        let rest = Item::Rest { id: mint(), dur };
        after.splice(0..0, in_values(rest, scale(end), &mut mint));
    }
    if onset < at {
        let dur = at - onset;
        before.push(Item::Rest { id: mint(), dur });
    }
    // a tie written into what is no longer there ties into nothing
    let follows = new.first().map_or(&[][..], Item::pitches);
    if let Some(Item::Note { tie, pitches, .. }) = before.last_mut()
        && !pitches.iter().any(|p| follows.contains(p))
    {
        *tie = false;
    }
    before.extend(new);
    before.extend(after);
    sheet.staves[staff].voices[voice].items = before;
    sheet.next_id = mint();
    kept.extend_from_slice(inner);
    write_spans(sheet, staff, voice, &kept, &were);
    super::operators::settle_points(sheet, &points);
    super::operators::prune_spanners(sheet);
    Ok(())
}

/// **How `written` is divided in `num`**: in the time of how many, and the
/// value each is written as. `numbase` says how many where the caller chose.
///
/// The value is the one the ordinary division nearest below gives: three over
/// a quarter are eighths, in the time of two; five, six and seven are
/// sixteenths, in the time of four. A dotted value divides in threes, so four
/// over a dotted quarter are eighths in the time of three, and two are eighths
/// in the time of three.
///
/// # Errors
/// When it is divided in fewer than two, or a part is no written value.
fn division(written: Ratio, num: i64, numbase: Option<i64>) -> Result<(i64, Ratio), String> {
    if num < 2 {
        return Err("a tuplet divides a value in two or more".into());
    }
    let numbase = match numbase {
        Some(numbase) if numbase > 0 => numbase,
        Some(_) => return Err("a tuplet is in the time of one value or more".into()),
        None => {
            let mut base = written.numer();
            while base > 1 && base % 2 == 0 {
                base /= 2;
            }
            while base * 2 <= num {
                base *= 2;
            }
            base
        }
    };
    let value = written / Ratio::new(numbase, 1);
    ticks(value)
        .ok()
        .and_then(single_value)
        .map(|_| (numbase, value))
        .ok_or_else(|| {
            format!(
                "{} is not divided in {num} in the time of {numbase}: a part would be no \
                 written value",
                super::said::value_name(written)
            )
        })
}

/// **Divides the item `id` in `num`**: a tuplet as long as the item was, its
/// first value the item and the others rests to be written over. An item
/// inside a tuplet is divided in what it is written as, which nests one in the
/// other. `numbase` is how many of its values it is in the time of, and is
/// chosen as notation does where it is not given; a division that is an
/// ordinary one (four over a quarter) is written in plain values, with no
/// tuplet.
///
/// # Errors
/// When there is no such item, or it cannot be divided so.
pub fn divide(mut sheet: Sheet, id: u64, num: i64, numbase: Option<i64>) -> Result<Sheet, String> {
    sheet.assign_ids();
    let (si, vi, ii) = sheet
        .locate(id)
        .ok_or_else(|| format!("no item with id {id} is in this score"))?;
    let items = &sheet.staves[si].voices[vi].items;
    let start = items[..ii].iter().fold(Ratio::ZERO, |t, i| t + i.dur());
    let end = start + items[ii].dur();
    let were = ids_of(items);
    let mut spans = spans(&sheet, si, vi);
    let scale = scale_of(spans.iter().filter(|span| span.holds(start)));
    let (numbase, value) = division((end - start) / scale, num, numbase)?;
    let dur = value * scale * Ratio::new(numbase, num);
    let mut first = sheet.staves[si].voices[vi].items[ii].with_dur(dur);
    // what comes after it now is a rest
    if let Item::Note { tie, .. } = &mut first {
        *tie = false;
    }
    let mut members = vec![first];
    for _ in 1..num {
        members.push(Item::Rest {
            id: sheet.mint(),
            dur,
        });
    }
    sheet.staves[si].voices[vi].items.splice(ii..=ii, members);
    if num != numbase {
        spans.push(TupletSpan {
            start,
            end,
            num,
            numbase,
        });
    }
    write_spans(&mut sheet, si, vi, &spans, &were);
    Ok(sheet)
}

/// **Takes the tuplet from item `from` to item `to` away**: its first item
/// takes the time of all of it, as before it was divided. The tuplets inside
/// it go with it; the ones around it stay. One that is not there changes
/// nothing.
pub(super) fn dissolve(mut sheet: Sheet, from: u64, to: u64) -> Sheet {
    sheet.assign_ids();
    let Some((si, vi, _)) = sheet.locate(from) else {
        return sheet;
    };
    let points = super::operators::points(&sheet);
    let items = &sheet.staves[si].voices[vi].items;
    let were = ids_of(items);
    let all = placed(items, &sheet.spanners);
    let Some(index) = all
        .iter()
        .rposition(|p| items[p.first].id() == from && items[p.last].id() == to)
    else {
        return sheet;
    };
    let gone = all[index];
    // the ones inside it come after it, and go with it
    let kept: Vec<TupletSpan> = all
        .iter()
        .enumerate()
        .filter(|(k, p)| *k < index || p.first > gone.last)
        .map(|(_, p)| p.span)
        .collect();
    let scale = scale_of(kept.iter().filter(|span| span.holds(gone.span.start)));
    let mut whole = items[gone.first].with_dur(gone.span.end - gone.span.start);
    if let Item::Note { tie, .. } = &mut whole {
        *tie = false;
    }
    let mut next = sheet.next_id;
    let written = in_values(whole, scale, &mut || {
        next += 1;
        next - 1
    });
    sheet.next_id = next;
    sheet.staves[si].voices[vi]
        .items
        .splice(gone.first..=gone.last, written);
    write_spans(&mut sheet, si, vi, &kept, &were);
    super::operators::settle_points(&mut sheet, &points);
    super::operators::prune_spanners(&mut sheet);
    sheet
}

/// The items `first..=last` of a voice as rests of their own, with the
/// tuplets over them: the shape of a passage with nothing in it.
fn emptied(items: &[Item], mint: &mut dyn FnMut() -> u64) -> Vec<Item> {
    items
        .iter()
        .map(|item| Item::Rest {
            id: mint(),
            dur: item.dur(),
        })
        .collect()
}

/// **Moves the items `ids` of voice `from` to voice `to`** of the staff, each
/// at the time it had, over what that voice held there; a rest of its length
/// is left where it was. The tuplets an item is in are written in both voices.
///
/// # Errors
/// As [`overwrite`].
pub(super) fn move_to_voice(
    sheet: &mut Sheet,
    staff: usize,
    (from, to): (usize, usize),
    ids: &[u64],
) -> Result<(), String> {
    let source = sheet.staves[staff].voices[from].items.clone();
    let were = ids_of(&source);
    let shape = placed(&source, &sheet.spanners);
    let spans: Vec<TupletSpan> = shape.iter().map(|p| p.span).collect();
    let mut left = source.clone();
    for item in left.iter_mut().filter(|item| ids.contains(&item.id())) {
        *item = Item::Rest {
            id: sheet.mint(),
            dur: item.dur(),
        };
    }
    sheet.staves[staff].voices[from].items = left;
    write_spans(sheet, staff, from, &spans, &were);
    let mut onset = Ratio::ZERO;
    for item in &source {
        let at = onset;
        onset = onset + item.dur();
        if !ids.contains(&item.id()) {
            continue;
        }
        let here: Vec<&Placed> = shape.iter().filter(|p| p.span.holds(at)).collect();
        if let Some(outer) = here.first()
            && !here
                .iter()
                .map(|p| &p.span)
                .eq(around(sheet, staff, to, at).iter())
        {
            let inside = |p: &&Placed| outer.first <= p.first && p.last <= outer.last;
            let inner: Vec<TupletSpan> = shape.iter().filter(inside).map(|p| p.span).collect();
            let rests = emptied(&source[outer.first..=outer.last], &mut || sheet.mint());
            overwrite(sheet, (staff, to), outer.span.start, rests, &inner, false)?;
        }
        overwrite(sheet, (staff, to), at, vec![item.clone()], &[], false)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Marks, Pitch, Staff, Voice};
    use crate::{Op, apply, mei_to_sheet, sheet_to_mei};

    fn r(num: i64, den: i64) -> Ratio {
        Ratio::new(num, den)
    }

    fn note(id: u64, midi: i32, dur: Ratio) -> Item {
        Item::Note {
            id,
            pitches: vec![Pitch::from_midi(midi, false)],
            dur,
            tie: false,
            marks: Marks::default(),
        }
    }

    /// One voice of quarters, ids from 1.
    fn quarters(count: u64) -> Sheet {
        let items = (1..=count).map(|id| note(id, 60, r(1, 4))).collect();
        let mut sheet = Sheet {
            staves: vec![Staff {
                voices: vec![Voice { items }],
                ..Staff::default()
            }],
            ..Sheet::default()
        };
        sheet.assign_ids();
        sheet
    }

    /// The sheet written out and read in again, which is what the editor does
    /// after every edit.
    fn through(sheet: &Sheet) -> Sheet {
        let mei = sheet_to_mei(sheet).expect("it is written");
        let back = mei_to_sheet(&mei).expect("it is read");
        assert_eq!(sheet_to_mei(&back).unwrap(), mei, "it comes back the same");
        back
    }

    fn durs(sheet: &Sheet) -> Vec<Ratio> {
        sheet.staves[0].voices[0]
            .items
            .iter()
            .map(Item::dur)
            .collect()
    }

    fn sounds(sheet: &Sheet) -> Vec<bool> {
        sheet.staves[0].voices[0]
            .items
            .iter()
            .map(Item::sounds)
            .collect()
    }

    fn ratios(sheet: &Sheet) -> Vec<(i64, i64)> {
        spans(sheet, 0, 0)
            .iter()
            .map(|s| (s.num, s.numbase))
            .collect()
    }

    /// A value written at `at`, as note entry writes one: what it lasts there
    /// is the place's to say. Answers the score and where the next one goes.
    fn type_in(sheet: Sheet, at: Ratio, written: Ratio, midi: i32) -> (Sheet, Ratio) {
        let end = spread(&sheet, 0, 0, at, written)
            .last()
            .map_or(at, |(from, dur)| *from + *dur);
        let dur = written * scale_at(&sheet, 0, 0, at);
        let op = Op::Enter {
            at: Some(at),
            item: None,
            dur,
            pitches: vec![Pitch::from_midi(midi, false)],
            position: None,
            staff: 0,
            voice: 0,
            chord: false,
        };
        (through(&apply(sheet, &op).expect("written")), end)
    }

    fn divided(sheet: Sheet, id: u64, num: i64) -> Sheet {
        through(&divide(sheet, id, num, None).expect("divided"))
    }

    /// The parts of a division, and the value each is written as, are
    /// notation's own: for every number, over a plain value and a dotted one.
    #[test]
    fn a_value_is_divided_as_notation_divides_it() {
        let quarter = |n| division(r(1, 4), n, None).unwrap();
        assert_eq!(quarter(3), (2, r(1, 8)));
        assert_eq!(quarter(4), (4, r(1, 16)), "an ordinary division");
        assert_eq!(quarter(5), (4, r(1, 16)));
        assert_eq!(quarter(6), (4, r(1, 16)));
        assert_eq!(quarter(7), (4, r(1, 16)));
        assert_eq!(quarter(9), (8, r(1, 32)));
        let dotted = |n| division(r(3, 8), n, None).unwrap();
        assert_eq!(dotted(2), (3, r(1, 8)));
        assert_eq!(dotted(3), (3, r(1, 8)), "an ordinary division");
        assert_eq!(dotted(4), (3, r(1, 8)));
        assert_eq!(dotted(7), (6, r(1, 16)));
        assert_eq!(division(r(1, 2), 7, Some(8)), Ok((8, r(1, 16))));
        assert!(division(r(1, 4), 1, None).is_err());
        assert!(division(r(1, 4), 5, Some(3)).is_err(), "no written value");
    }

    /// **Any tuplet is filled the same way**: divided, then written value by
    /// value, each lasting its share, and what follows never moves.
    #[test]
    fn every_tuplet_is_written_in_by_one_rule() {
        for num in [3, 5, 6, 7, 9] {
            let mut sheet = divided(quarters(4), 2, num);
            let (_, value) = division(r(1, 4), num, None).unwrap();
            let mut at = r(1, 4) + durs(&sheet)[1];
            for _ in 1..num {
                (sheet, at) = type_in(sheet, at, value, 67);
            }
            assert_eq!(at, r(1, 2), "{num}: the cursor leaves it at its end");
            assert_eq!(sounds(&sheet), vec![true; num as usize + 3]);
            assert_eq!(durs(&sheet).last(), Some(&r(1, 4)));
            assert_eq!(
                ratios(&sheet),
                [(
                    num,
                    if num == 3 {
                        2
                    } else if num == 9 {
                        8
                    } else {
                        4
                    }
                )]
            );
        }
    }

    /// Values of other lengths go in too -- longer, shorter, dotted -- and the
    /// tuplet stays the one it was, whatever its first ones add up to.
    #[test]
    fn a_tuplet_takes_any_value_that_fits() {
        // a triplet of quarters over a half
        let mut sheet = quarters(4);
        sheet.staves[0].voices[0].items[0] = note(1, 60, r(1, 2));
        let sheet = divided(sheet, 1, 3);
        let (sheet, at) = type_in(sheet, Ratio::ZERO, r(3, 8), 60);
        let (sheet, at) = type_in(sheet, at, r(1, 8), 62);
        assert_eq!(at, r(1, 3));
        assert_eq!(ratios(&sheet), [(3, 2)], "still one, of quarters");
        assert_eq!(durs(&sheet)[..3], [r(1, 4), r(1, 12), r(1, 6)]);
        assert!(sheet_to_mei(&sheet).unwrap().contains("dots=\"1\""));
    }

    fn ties(sheet: &Sheet) -> Vec<bool> {
        let items = sheet.staves[0].voices[0].items.iter();
        items
            .map(|i| matches!(i, Item::Note { tie: true, .. }))
            .collect()
    }

    /// **A value is distributed over what follows**: plain time, the next
    /// tuplet, the one around, each part in its own proportion, tied.
    #[test]
    fn a_value_goes_on_into_what_follows() {
        let (q, e, t) = (r(1, 4), r(1, 8), r(1, 12));
        let one = divided(quarters(4), 1, 3);
        // a quarter on a triplet's last eighth: that one and a plain one
        let (sheet, at) = type_in(one.clone(), r(1, 6), q, 72);
        assert_eq!(at, q + e);
        assert_eq!(durs(&sheet), [t, t, t, e, e, q, q]);
        assert_eq!(ties(&sheet)[..4], [false, false, true, false]);
        assert_eq!(sounds(&sheet)[2..5], [true, true, false]);
        assert_eq!(ratios(&sheet), [(3, 2)]);
        // where a triplet follows, its first
        let third = one.staves[0].voices[0].items[3].id();
        let two = divided(one.clone(), third, 3);
        let (sheet, at) = type_in(two.clone(), r(1, 6), q, 72);
        assert_eq!(at, q + t);
        assert_eq!(durs(&sheet)[..6], [t; 6]);
        assert_eq!(ties(&sheet)[..4], [false, false, true, false]);
        assert_eq!(ratios(&sheet), [(3, 2), (3, 2)]);
        // from before one into it, and through it
        let (sheet, at) = type_in(divided(quarters(4), 2, 3), e, r(5, 8), 72);
        assert_eq!(at, r(1, 2) + e);
        assert_eq!(durs(&sheet), [e, e, q, e, e, q]);
        assert_eq!(ties(&sheet)[..4], [false, true, true, false]);
        assert_eq!(ratios(&sheet), [(3, 2)], "the one it fills is there still");
        // out of one inside another, into the one around, and out of both
        let inner = one.staves[0].voices[0].items[1].id();
        let deep = divided(one, inner, 3);
        let (sheet, at) = type_in(deep, r(5, 36), r(5, 16), 72);
        assert_eq!(at, q + e);
        assert_eq!(durs(&sheet)[3..6], [r(1, 36), t, e]);
        assert_eq!(ties(&sheet)[3..6], [true, true, false]);
        assert_eq!(ratios(&sheet), [(3, 2), (3, 2)]);
        // a rest goes on the same way, with nothing to tie
        let rest = apply(
            two,
            &Op::Enter {
                at: Some(r(1, 6)),
                item: None,
                dur: r(1, 6),
                pitches: Vec::new(),
                position: None,
                staff: 0,
                voice: 0,
                chord: false,
            },
        );
        let rest = through(&rest.unwrap());
        assert_eq!(durs(&rest)[..6], [t; 6]);
        assert_eq!(sounds(&rest)[2..4], [false, false]);
    }

    /// What does not fit in the last measure is not written, and past it
    /// nothing is.
    #[test]
    fn a_value_ends_where_the_last_measure_does() {
        let q = r(1, 4);
        let (sheet, at) = type_in(quarters(4), r(3, 4), Ratio::ONE, 72);
        assert_eq!((at, sheet.len()), (Ratio::ONE, Ratio::ONE));
        assert_eq!(durs(&sheet), [q; 4]);
        assert_eq!(ties(&sheet), [false; 4]);
        let (sheet, at) = type_in(sheet, at, r(3, 2), 72);
        assert_eq!((at, sheet.len()), (Ratio::ONE, Ratio::ONE));
        assert_eq!(durs(&sheet), [q; 4]);
        // and out of a tuplet that ends there
        let last = divided(quarters(4), 4, 3);
        let (sheet, at) = type_in(last, r(11, 12), r(1, 2), 72);
        assert_eq!(at, Ratio::ONE);
        assert_eq!(durs(&sheet)[3..], [r(1, 12); 3]);
        assert_eq!(ties(&sheet), [false; 6]);
    }

    /// Values of several kinds that fill a plain length only together are one
    /// tuplet of them all.
    #[test]
    fn values_that_fill_only_together_are_one_tuplet() {
        let of = |values: &[Ratio]| {
            let mut sheet = quarters(values.len() as u64);
            for (item, dur) in sheet.staves[0].voices[0].items.iter_mut().zip(values) {
                *item = item.with_dur(*dur);
            }
            sheet
        };
        let across = of(&[r(1, 6), r(1, 4), r(1, 12)]);
        assert_eq!(ratios(&across), [(3, 2)]);
        assert_eq!(durs(&through(&across)), durs(&across));
        let both = of(&[r(1, 12), r(1, 60), r(1, 60), r(2, 15)]);
        assert_eq!(ratios(&both), [(15, 8)]);
        assert_eq!(durs(&through(&both)), durs(&both));
    }

    /// **A tuplet inside another is filled by the same rule**: a value lasts
    /// what the two proportions make of it, and the outer one goes on after.
    #[test]
    fn a_nested_tuplet_is_written_in_by_the_same_rule() {
        let sheet = divided(quarters(4), 1, 3);
        let inner = sheet.staves[0].voices[0].items[1].id();
        let mut sheet = divided(sheet, inner, 5);
        assert_eq!(ratios(&sheet), [(3, 2), (5, 4)]);
        let mei = sheet_to_mei(&sheet).unwrap();
        assert_eq!(mei.matches("<tuplet").count(), 2, "{mei}");
        let mut at = r(1, 12);
        assert_eq!(scale_at(&sheet, 0, 0, at), r(2, 3) * r(4, 5));
        for _ in 0..5 {
            (sheet, at) = type_in(sheet, at, r(1, 32), 65);
        }
        assert_eq!(at, r(1, 6), "past the inner one, in the outer one");
        (sheet, at) = type_in(sheet, at, r(1, 8), 67);
        assert_eq!(at, r(1, 4), "past both");
        assert_eq!(sounds(&sheet), vec![true; 10]);
        assert_eq!(ratios(&sheet), [(3, 2), (5, 4)]);
        // and three deep
        let deep = sheet.staves[0].voices[0].items[0].id();
        let sheet = divided(divided(sheet, deep, 3), deep, 3);
        assert_eq!(ratios(&sheet)[..3], [(3, 2), (3, 2), (3, 2)]);
    }

    /// Taking one away gives back the item it was made of, and an inner one
    /// leaves the outer.
    #[test]
    fn a_tuplet_taken_away_is_the_item_it_divided() {
        let sheet = divided(quarters(4), 2, 3);
        let outer = sheet.clone();
        let inner = sheet.staves[0].voices[0].items[2].id();
        let sheet = divided(sheet, inner, 3);
        let ends = |sheet: &Sheet, k: usize| {
            let items = &sheet.staves[0].voices[0].items;
            let p = placed(items, &sheet.spanners)[k];
            (items[p.first].id(), items[p.last].id())
        };
        let take = |sheet: &Sheet, k: usize| {
            let (from, to) = ends(sheet, k);
            through(
                &apply(
                    sheet.clone(),
                    &Op::RemoveSpanner {
                        kind: TUPLET.into(),
                        from,
                        to,
                    },
                )
                .unwrap(),
            )
        };
        let back = take(&sheet, 1);
        assert_eq!(durs(&back), durs(&outer));
        assert_eq!(ratios(&back), [(3, 2)]);
        for whole in [take(&back, 0), take(&sheet, 0)] {
            assert_eq!(durs(&whole), vec![r(1, 4); 4]);
            assert_eq!(sounds(&whole), [true; 4]);
        }
    }

    /// A note of a tuplet goes to another voice in its place, and both voices
    /// have the tuplet.
    #[test]
    fn a_note_of_a_tuplet_moves_to_another_voice_in_its_place() {
        let sheet = divided(quarters(4), 2, 3);
        let (sheet, _) = type_in(sheet, r(1, 3), r(1, 8), 67);
        let moved = sheet.staves[0].voices[0].items[2].id();
        let op = Op::ToVoice {
            ids: vec![moved],
            voice: 1,
        };
        let sheet = through(&apply(sheet, &op).unwrap());
        assert_eq!(sounds(&sheet), [true, true, false, false, true, true]);
        let second = &sheet.staves[0].voices[1].items;
        assert_eq!(second.iter().position(|i| i.id() == moved), Some(2));
        assert_eq!(super::spans(&sheet, 0, 1), super::spans(&sheet, 0, 0));
    }
}
