//! **The position cursor of a multitrack**: kept by its beat, so a change of
//! tempo leaves it on the music it was put on, whoever made the change and
//! whichever step of the history brings it back.

use super::*;
use clausters_core::timing::tempomap::TempoMap;
use std::cell::Cell;

/// Where the cursor is: a beat, and the second it was put on.
#[derive(Clone, Debug, Default)]
pub(super) struct Cursor {
    beat: f64,
    /// The second it was put on, and the one its beat fell on in the tempo
    /// there was. While the beat falls there the cursor is on the first, bit
    /// for bit.
    put: (f64, f64),
    /// The second the window was last told, or said, it is on.
    told: Cell<f64>,
}

impl Cursor {
    fn at(secs: f64, tempo: &TempoMap, rate: f64) -> Self {
        let sample = secs * rate;
        let whole = sample.round();
        let near = (sample - whole).abs() < 1e-3;
        let beat = tempo.beat_on_sample(if near { whole } else { sample }, rate);
        Self {
            beat,
            put: (secs, tempo.secs_at(beat)),
            told: Cell::new(secs),
        }
    }

    /// The second it is on in `tempo`, on a sample where it moved.
    fn secs(&self, tempo: &TempoMap, rate: f64) -> f64 {
        let now = tempo.secs_at(self.beat);
        if now == self.put.1 {
            return self.put.0;
        }
        (now * rate).round() / rate
    }
}

impl MultitrackEditor {
    /// The position cursor, in seconds.
    pub fn cursor(&self) -> f64 {
        self.cursor_in(&projection::tempo_map(&self.multitrack()))
    }

    /// The position cursor in `tempo`, for what holds the multitrack already.
    pub(super) fn cursor_in(&self, tempo: &TempoMap) -> f64 {
        self.cursor.secs(tempo, self.rate)
    }

    /// The position cursor, in beats.
    pub(super) fn cursor_beat(&self) -> f64 {
        self.cursor.beat
    }

    /// Places the position cursor, in seconds -- a caller's own verb, like a
    /// rewind.
    pub fn set_cursor(&mut self, secs: f64) {
        let tempo = projection::tempo_map(&self.multitrack());
        self.cursor = Cursor::at(secs.max(0.0), &tempo, self.rate);
    }

    /// The position cursor at the start, where a multitrack opens.
    pub(super) fn cursor_to_start(&mut self) {
        self.cursor = Cursor::default();
    }

    /// The correction that tells the host where the position cursor now is.
    pub(super) fn cursor_corrections(&self) -> Vec<Correction> {
        let Some(widget) = self.widget else {
            return Vec::new();
        };
        self.cursor.told.set(self.cursor());
        // The host owns where the cursor *is*, so it is told rather than left
        // to find out on the next redraw.
        let units = self.composed(widget, self.ruler.unwrap_or(i32::MIN), None, |w| {
            w.cursor_units()
        });
        vec![Correction {
            widget: i64::from(widget),
            props: json!({ "cursor": units }),
        }]
    }

    /// **The same where a tempo moved it**, and nothing otherwise: the host
    /// may have moved it since, and its report of that is on its way.
    pub(super) fn cursor_moved(&self) -> Vec<Correction> {
        if self.cursor() == self.cursor.told.get() {
            return Vec::new();
        }
        self.cursor_corrections()
    }
}
