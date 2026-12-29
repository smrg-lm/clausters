//! **The box a roll was opened from.** A multitrack's box is a window onto a
//! sequence: the passes of a recording under a loop are boxes over one
//! sequence, each over its own stretch, and so are the halves of a box split.
//! A roll opened from a box edits the part the box plays
//! ([`clausters_editing::notes::Editing::part`]): it opens there, marks where
//! it ends, veils the notes out of it, and a verb with nothing selected keeps
//! to it.
//!
//! What the box plays is the multitrack's, which the roll does not hold: the
//! editing context reads it there and says it here again each time it may have
//! moved ([`crate::editing::Editing::follow_box`]). Whether the roll keeps to
//! it is the window's, like the snap switch.

use clausters_document::events::EventSequence;
use clausters_editing::conversation::{self, Answer, Correction};
use clausters_editing::notes::Axis;
use serde_json::json;

use super::NotesEditor;

/// **The switch**, as the window asks for it: the Edit menu's entry, or a
/// client's `keep_to_box`.
pub const KEEP_TO_BOX: &str = "keep_to_box";

/// Why a roll of a file keeps to no box.
pub(super) const NO_BOX: &str = "this roll was not opened from a box of a multitrack";

/// How much of what is beside the part a roll opens showing, at each end, as
/// a share of the part.
const BESIDE: f64 = 0.1;

/// The box a roll is of.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Boxed {
    /// Its region, by its id.
    region: String,
    /// What it plays of the sequence, in the sequence's seconds; `None` while
    /// it is gone, which an undo gives back.
    secs: Option<(f64, f64)>,
}

impl NotesEditor {
    /// The region of the box the roll was opened from, by its id.
    #[must_use]
    pub fn region(&self) -> Option<&str> {
        self.boxed.as_ref().map(|b| b.region.as_str())
    }

    /// Whether the roll keeps to the box, where it was opened from one.
    pub(super) fn keeps(&self) -> Option<bool> {
        self.boxed.as_ref()?.secs.map(|_| self.keeps_to_box)
    }

    /// Turns the switch, or says why there is none.
    pub(crate) fn keep_to_box(&mut self, on: bool) -> Result<(), String> {
        if self.keeps().is_none() {
            return Err(NO_BOX.into());
        }
        self.keeps_to_box = on;
        Ok(())
    }

    /// The part of `held` the roll edits, in beats, where it keeps to a box.
    pub(super) fn part_over(&self, held: &EventSequence) -> Option<[f64; 2]> {
        let (from, to) = self.boxed.as_ref().filter(|_| self.keeps_to_box)?.secs?;
        let map = Axis::of(held, 1.0).map;
        Some([map.beats_at(from), map.beats_at(to)])
    }

    /// The part edited as the roll's `part` prop: from and to on its axis, or
    /// nothing.
    pub(super) fn part_drawn(&self, held: &EventSequence, axis: &Axis) -> Vec<f64> {
        self.part_over(held)
            .map(|part| part.map(|beat| axis.units(beat)).to_vec())
            .unwrap_or_default()
    }

    /// **The roll is of the box `of`**: its region, and what it plays of the
    /// sequence in seconds, shown there whichever box it was of; `None` for
    /// the whole sequence. Answers the beat its cursor goes to, the box's
    /// start, and what the window is told.
    pub(crate) fn open_box(
        &mut self,
        of: Option<(String, (f64, f64))>,
        version: i64,
    ) -> (Option<f64>, Answer) {
        self.boxed = of.map(|(region, secs)| Boxed {
            region,
            secs: Some(secs),
        });
        self.keeps_to_box = true;
        let roll = self.widget.map_or(0, i64::from);
        let mut told = self.resync_widget(roll);
        let part = {
            let held = self.held();
            let units = self.part_drawn(&held, &Axis::of(&held, self.rate));
            self.part_over(&held)
                .zip(units.get(..2).map(<[f64]>::to_vec))
        };
        let Some(([beat, _], units)) = part else {
            return (None, conversation::answer(0, version, None, told));
        };
        // a little of what is beside it, so its ends are seen as ends
        let beside = (units[1] - units[0]) * BESIDE;
        let start = (units[0] - beside).max(0.0);
        told.push(Correction {
            widget: roll,
            props: json!({"view_start": start, "view_len": (units[1] + beside - start).max(1.0)}),
        });
        (Some(beat), conversation::answer(0, version, None, told))
    }

    /// **What the box plays now**, `None` while it is gone, when the roll
    /// edits the whole sequence. Nothing to tell where it is as it was.
    pub(crate) fn box_moved(&mut self, secs: Option<(f64, f64)>, version: i64) -> Answer {
        match &mut self.boxed {
            Some(held) if held.secs != secs => held.secs = secs,
            _ => return Answer::Silent,
        }
        let roll = self.widget.map_or(0, i64::from);
        conversation::answer(0, version, None, self.resync_widget(roll))
    }
}
