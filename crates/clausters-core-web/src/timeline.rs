//! A timeline's plan, and the line a pass draws, as a page holds them --
//! [`clausters_core::timing::timeline`] for the web client's `Timeline` and
//! `PlayheadSync`.

#[cfg(target_arch = "wasm32")]
use clausters_core::timing::timeline::{self, Due, Entry, Order, PassEnd};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[cfg(target_arch = "wasm32")]
use crate::tempomap::JsTempoMap;

/// **A timeline's items, kept by beat**, each under the id the page gave it
/// (`clausters_core::timing::timeline::Order`).
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = TimelineOrder)]
pub struct JsTimelineOrder(Order);

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_class = TimelineOrder)]
impl JsTimelineOrder {
    #[wasm_bindgen(constructor)]
    #[allow(clippy::new_without_default)] // a constructor, as JS calls it
    pub fn new() -> Self {
        Self(Order::new())
    }

    /// Insert `id` at `beat`, after every item already there.
    pub fn insert(&mut self, beat: f64, id: f64) {
        self.0.insert(beat, id as u64);
    }

    /// Take `id` out; whether it was there.
    pub fn remove(&mut self, id: f64) -> bool {
        self.0.remove(id as u64)
    }

    /// Move `id` to `beat`, after every item there; whether it was there.
    #[wasm_bindgen(js_name = moveTo)]
    pub fn move_to(&mut self, id: f64, beat: f64) -> bool {
        self.0.move_to(id as u64, beat)
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Every item replaced by `beats[i]`/`ids[i]`, ordered by beat and, at
    /// one beat, as given.
    pub fn replace(&mut self, beats: Vec<f64>, ids: Vec<f64>) {
        self.0.replace(
            beats
                .into_iter()
                .zip(ids)
                .map(|(beat, id)| Entry {
                    beat,
                    id: id as u64,
                })
                .collect(),
        );
    }

    /// Every beat snapped to the nearest line of `grid` beats, never below 0.
    pub fn quantize(&mut self, grid: f64) {
        self.0.quantize(grid);
    }

    /// The items in order, as `[beat, id, beat, id, ...]`.
    pub fn entries(&self) -> Vec<f64> {
        self.0
            .entries()
            .iter()
            .flat_map(|e| [e.beat, e.id as f64])
            .collect()
    }

    /// The first item a pass at `beat` has not reached.
    #[wasm_bindgen(js_name = firstUnreached)]
    pub fn first_unreached(&self, beat: f64, inclusive: bool) -> usize {
        self.0.first_unreached(beat, inclusive)
    }

    /// The beat `id` is at.
    #[wasm_bindgen(js_name = beatOf)]
    pub fn beat_of(&self, id: f64) -> Option<f64> {
        self.0.beat_of(id as u64)
    }

    /// The next onset of a pass at `beat`: `[beat, id, ...]`, empty once the
    /// pass has met every item.
    pub fn onset(&self, beat: f64, inclusive: bool) -> Vec<f64> {
        match self.0.onset(beat, inclusive) {
            Some((at, range)) => std::iter::once(at)
                .chain(self.0.entries()[range].iter().map(|e| e.id as f64))
                .collect(),
            None => Vec::new(),
        }
    }

    /// What a pass meets next: `[]` nothing, `[1, secs, beat]` an onset,
    /// `[2, secs]` the end of its loop.
    #[wasm_bindgen(js_name = nextDue)]
    pub fn next_due(
        &self,
        map: &JsTempoMap,
        origin: f64,
        beat: f64,
        inclusive: bool,
        loop_start: Option<f64>,
        loop_end: Option<f64>,
    ) -> Vec<f64> {
        let span = loop_start.zip(loop_end);
        match self.0.next_due(&map.0, origin, beat, inclusive, span) {
            Some(Due::Onset { secs, beat }) => vec![1.0, secs, beat],
            Some(Due::Wrap { secs }) => vec![2.0, secs],
            None => Vec::new(),
        }
    }
}

/// Where a timeline's beat 0 falls after its pass wraps from `end` back to
/// `start`.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = timelineWrapOrigin)]
pub fn timeline_wrap_origin(map: &JsTempoMap, origin: f64, start: f64, end: f64) -> f64 {
    timeline::wrap_origin(&map.0, origin, start, end)
}

/// The sample-clock value a pass's beat 0 maps to.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = playheadAnchor)]
pub fn playhead_anchor(now: f64, latency: f64, sample_rate: f64, at_samples: f64) -> f64 {
    timeline::anchor(now, latency, sample_rate, at_samples)
}

/// Where the line stands while the last item still sounds.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = playheadTail)]
pub fn playhead_tail(since: f64, beat: f64, clock: f64, end: f64) -> f64 {
    timeline::tail_position(since, beat, clock, end)
}

/// Whether a pass whose scan ran out has ended: `[1, since, beat]` its last
/// item still sounds, `[0, at]` it has ended and parks at `at`.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = playheadEnd)]
pub fn playhead_end(
    position: f64,
    end: f64,
    rolling: bool,
    tail_since: Option<f64>,
    tail_beat: Option<f64>,
    since: f64,
    clock: f64,
) -> Vec<f64> {
    match timeline::pass_end(
        position,
        end,
        rolling,
        tail_since.zip(tail_beat),
        since,
        clock,
    ) {
        PassEnd::Ringing { since, beat } => vec![1.0, since, beat],
        PassEnd::Ended { at } => vec![0.0, at],
    }
}
