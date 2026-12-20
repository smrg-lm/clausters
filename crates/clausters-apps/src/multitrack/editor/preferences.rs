//! **What may be chosen for the multitrack editor**, and what a window of
//! its starts as.

use super::{MultitrackEditor, SPECTROGRAM, WAVE};
use crate::follow::Follow;
use crate::preferences::{self, MULTITRACK, Preferences, Row, Section, section, titles};
use crate::ruler::Unit;

/// What the multitrack editor declares ([`crate::preferences`]).
#[must_use]
pub fn sections() -> Vec<Section> {
    vec![
        section(
            titles::PLAYBACK,
            vec![
                preferences::space_bar(),
                preferences::follow(),
                preferences::stop_at_end(false),
                Row::switch("solo_exclusive", "Exclusive solo", false)
                    .helped("A track soloed lets go of the others."),
            ],
        ),
        section(
            titles::EDITING,
            vec![
                preferences::grid(),
                preferences::snap(),
                Row::switch("grid_relative", "Relative grid", false).helped(
                    "A box moves by whole steps of the grid from where it was, \
                     rather than onto its lines.",
                ),
            ],
        ),
        section(
            titles::DISPLAY,
            vec![
                Row::choice(
                    "samples_view",
                    "Boxes of samples",
                    &[(WAVE, "Waveform"), (SPECTROGRAM, "Spectrogram")],
                    WAVE,
                ),
                preferences::ruler(Unit::Beats, true),
            ],
        ),
    ]
}

impl MultitrackEditor {
    /// **The window starts as `chosen` says.** Where its passes end is its
    /// playback's, which reads it there.
    pub(crate) fn prefer(&mut self, chosen: &Preferences) {
        self.grid = chosen.number(MULTITRACK, "grid");
        self.snap = chosen.on(MULTITRACK, "snap");
        self.grid_relative = chosen.on(MULTITRACK, "grid_relative");
        self.solo_exclusive = chosen.on(MULTITRACK, "solo_exclusive");
        self.samples_view = match chosen.word(MULTITRACK, "samples_view").as_str() {
            SPECTROGRAM => SPECTROGRAM,
            _ => WAVE,
        };
        if let Some(unit) = Unit::named(&chosen.word(MULTITRACK, "ruler")) {
            self.ruler_unit = unit;
        }
        if let Some(follow) = Follow::named(&chosen.word(MULTITRACK, "follow")) {
            self.follow = follow;
        }
    }
}
