//! **A timeline's plan, and the line a pass draws** --
//! [`clausters_core::timing::timeline`] over the C ABI: an [`Order`] handle and the
//! pure functions both clients' `Timeline` and `PlayheadSync` play by.
//!
//! The handle holds its order behind a lock, because a client reads its
//! timeline from one thread while another edits it, and a call into this
//! library releases the language's own lock.

use std::sync::Mutex;

use clausters_core::timing::tempomap::TempoMap;
use clausters_core::timing::timeline::{self, Due, Entry, Order, PassEnd};

/// A timeline's order, shared between the threads of its client.
pub struct FfiTimeline(Mutex<Order>);

fn with<R>(h: *const FfiTimeline, default: R, f: impl FnOnce(&mut Order) -> R) -> R {
    // SAFETY: every caller's contract is that `h` is null or a live handle.
    match unsafe { h.as_ref() } {
        Some(t) => f(&mut t.0.lock().unwrap_or_else(|e| e.into_inner())),
        None => default,
    }
}

/// A new, empty order. Free it with [`clausters_core_timeline_free`].
#[unsafe(no_mangle)]
pub extern "C" fn clausters_core_timeline_new() -> *mut FfiTimeline {
    Box::into_raw(Box::new(FfiTimeline(Mutex::new(Order::new()))))
}

/// # Safety
/// `h` must be null or a handle from [`clausters_core_timeline_new`], freed
/// once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_core_timeline_free(h: *mut FfiTimeline) {
    if !h.is_null() {
        // SAFETY: the caller's contract.
        drop(unsafe { Box::from_raw(h) });
    }
}

/// Insert `id` at `beat`, after every item already there.
///
/// # Safety
/// `h` must be null or a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_core_timeline_insert(h: *const FfiTimeline, beat: f64, id: u64) {
    with(h, (), |o| o.insert(beat, id));
}

/// Take `id` out: 1 when it was there.
///
/// # Safety
/// `h` must be null or a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_core_timeline_remove(h: *const FfiTimeline, id: u64) -> i32 {
    with(h, 0, |o| i32::from(o.remove(id)))
}

/// Move `id` to `beat`, after every item there: 1 when it was there.
///
/// # Safety
/// `h` must be null or a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_core_timeline_move(
    h: *const FfiTimeline,
    id: u64,
    beat: f64,
) -> i32 {
    with(h, 0, |o| i32::from(o.move_to(id, beat)))
}

/// Every item out.
///
/// # Safety
/// `h` must be null or a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_core_timeline_clear(h: *const FfiTimeline) {
    with(h, (), Order::clear);
}

/// Every item replaced, in one step, by the `n` items `beats[i]`/`ids[i]`,
/// ordered by beat and, at one beat, as given.
///
/// # Safety
/// `h` must be null or a live handle; `beats` and `ids` readable for `n`
/// values each (or null with `n` 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_core_timeline_replace(
    h: *const FfiTimeline,
    beats: *const f64,
    ids: *const u64,
    n: usize,
) {
    let entries = if n == 0 || beats.is_null() || ids.is_null() {
        Vec::new()
    } else {
        // SAFETY: the caller's contract.
        let (beats, ids) = unsafe {
            (
                std::slice::from_raw_parts(beats, n),
                std::slice::from_raw_parts(ids, n),
            )
        };
        beats
            .iter()
            .zip(ids)
            .map(|(&beat, &id)| Entry { beat, id })
            .collect()
    };
    with(h, (), |o| o.replace(entries));
}

/// Every beat snapped to the nearest line of `grid` beats, never below 0.
///
/// # Safety
/// `h` must be null or a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_core_timeline_quantize(h: *const FfiTimeline, grid: f64) {
    with(h, (), |o| o.quantize(grid));
}

/// **The items, in order, in one read**: answers how many there are and
/// writes up to `cap` of their beats and ids.
///
/// # Safety
/// `h` must be null or a live handle; `beats` and `ids` writable for `cap`
/// values each (or null with `cap` 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_core_timeline_entries(
    h: *const FfiTimeline,
    beats: *mut f64,
    ids: *mut u64,
    cap: usize,
) -> usize {
    with(h, 0, |o| {
        if !beats.is_null() && !ids.is_null() {
            for (i, e) in o.entries().iter().take(cap).enumerate() {
                // SAFETY: the caller's contract, `i < cap`.
                unsafe {
                    *beats.add(i) = e.beat;
                    *ids.add(i) = e.id;
                }
            }
        }
        o.len()
    })
}

/// The first item a pass at `beat` has not reached (`inclusive`: an item at
/// `beat` is still to come).
///
/// # Safety
/// `h` must be null or a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_core_timeline_first_unreached(
    h: *const FfiTimeline,
    beat: f64,
    inclusive: i32,
) -> usize {
    with(h, 0, |o| o.first_unreached(beat, inclusive != 0))
}

/// The beat `id` is at, into `out`: 1 when it is there.
///
/// # Safety
/// `h` must be null or a live handle; `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_core_timeline_beat_of(
    h: *const FfiTimeline,
    id: u64,
    out: *mut f64,
) -> i32 {
    with(h, 0, |o| match (o.beat_of(id), out.is_null()) {
        (Some(beat), false) => {
            // SAFETY: the caller's contract.
            unsafe { *out = beat };
            1
        }
        _ => 0,
    })
}

/// **The next onset of a pass at `beat`**: its beat into `beat_out` and up
/// to `cap` of the ids that sound on it into `ids`; answers how many there
/// are, or -1 once the pass has met every item.
///
/// # Safety
/// `h` must be null or a live handle; `beat_out` writable; `ids` writable
/// for `cap` values (or null with `cap` 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_core_timeline_onset(
    h: *const FfiTimeline,
    beat: f64,
    inclusive: i32,
    beat_out: *mut f64,
    ids: *mut u64,
    cap: usize,
) -> isize {
    with(h, -1, |o| {
        let Some((at, range)) = o.onset(beat, inclusive != 0) else {
            return -1;
        };
        if !beat_out.is_null() {
            // SAFETY: the caller's contract.
            unsafe { *beat_out = at };
        }
        let group = &o.entries()[range];
        if !ids.is_null() {
            for (i, e) in group.iter().take(cap).enumerate() {
                // SAFETY: the caller's contract, `i < cap`.
                unsafe { *ids.add(i) = e.id };
            }
        }
        group.len() as isize
    })
}

/// **What a pass over the timeline meets next** (`timeline::Order::next_due`):
/// 0 nothing, 1 an onset (`out` = its seconds and its beat), 2 the end of
/// the loop `[loop_start, loop_end)` when `looping` (`out[0]` = its
/// seconds).
///
/// # Safety
/// `h` must be null or a live handle, `map` a live tempo map, `out`
/// writable for two values.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)] // the pass's state, each a number
pub unsafe extern "C" fn clausters_core_timeline_next_due(
    h: *const FfiTimeline,
    map: *const TempoMap,
    origin: f64,
    beat: f64,
    inclusive: i32,
    looping: i32,
    loop_start: f64,
    loop_end: f64,
    out: *mut f64,
) -> i32 {
    // SAFETY: the caller's contract.
    let Some(map) = (unsafe { map.as_ref() }) else {
        return 0;
    };
    let span = (looping != 0).then_some((loop_start, loop_end));
    let due = with(h, None, |o| {
        o.next_due(map, origin, beat, inclusive != 0, span)
    });
    let write = |a: f64, b: f64| {
        if !out.is_null() {
            // SAFETY: the caller's contract.
            unsafe {
                *out = a;
                *out.add(1) = b;
            }
        }
    };
    match due {
        Some(Due::Onset { secs, beat }) => {
            write(secs, beat);
            1
        }
        Some(Due::Wrap { secs }) => {
            write(secs, 0.0);
            2
        }
        None => 0,
    }
}

/// Where a timeline's beat 0 falls after its pass wraps from `end` back to
/// `start` (`timeline::wrap_origin`). `origin` for a null map.
///
/// # Safety
/// `map` must be null or a live tempo map.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clausters_core_timeline_wrap_origin(
    map: *const TempoMap,
    origin: f64,
    start: f64,
    end: f64,
) -> f64 {
    // SAFETY: the caller's contract.
    unsafe { map.as_ref() }.map_or(origin, |m| timeline::wrap_origin(m, origin, start, end))
}

/// The sample-clock value a pass's beat 0 maps to (`timeline::anchor`).
#[unsafe(no_mangle)]
pub extern "C" fn clausters_core_playhead_anchor(
    now: f64,
    latency: f64,
    sample_rate: f64,
    at_samples: f64,
) -> f64 {
    timeline::anchor(now, latency, sample_rate, at_samples)
}

/// Where the line stands while the last item still sounds
/// (`timeline::tail_position`).
#[unsafe(no_mangle)]
pub extern "C" fn clausters_core_playhead_tail(since: f64, beat: f64, clock: f64, end: f64) -> f64 {
    timeline::tail_position(since, beat, clock, end)
}

/// **Whether a pass whose scan ran out has ended** (`timeline::pass_end`):
/// 1 its last item still sounds (`out` = the tail's `since` and `beat`), 0
/// it has ended (`out[0]` = where its cursor parks). `has_tail` says whether
/// `tail_since`/`tail_beat` hold a tail already begun.
///
/// # Safety
/// `out` must be writable for two values.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)] // the pass's state, each a number
pub unsafe extern "C" fn clausters_core_playhead_end(
    position: f64,
    end: f64,
    rolling: i32,
    has_tail: i32,
    tail_since: f64,
    tail_beat: f64,
    since: f64,
    clock: f64,
    out: *mut f64,
) -> i32 {
    let tail = (has_tail != 0).then_some((tail_since, tail_beat));
    let (verdict, a, b) = match timeline::pass_end(position, end, rolling != 0, tail, since, clock)
    {
        PassEnd::Ringing { since, beat } => (1, since, beat),
        PassEnd::Ended { at } => (0, at, 0.0),
    };
    if !out.is_null() {
        // SAFETY: the caller's contract.
        unsafe {
            *out = a;
            *out.add(1) = b;
        }
    }
    verdict
}
