//! **What may be chosen for the multitrack editor**, and what a window of
//! its starts as.

use super::{MultitrackEditor, SPECTROGRAM, WAVE};
use crate::follow::Follow;
use crate::preferences::{self, Applied, MULTITRACK, Preferences, Row, Section, section, titles};
use crate::ruler::Unit;
use crate::track_headers::{CONTROLS, is_verb};
use clausters_document::multitrack::DEFAULT_FADE;

/// How long the boxes of a new multitrack fade in and out, in milliseconds.
const AUTO_FADE: &str = "auto_fade";

/// How long each piece of a take drawn while it is recorded is.
const PIECE: &str = "recording_piece";

/// The lengths it may have, in seconds.
pub(super) const PIECES: [f64; 5] = [0.5, 1.0, 2.0, 5.0, 10.0];

/// What the multitrack editor declares ([`crate::preferences`]).
#[must_use]
pub fn sections() -> Vec<Section> {
    vec![
        section(
            titles::PLAYBACK,
            vec![
                preferences::space_bar(),
                preferences::follow(),
                preferences::cursor_in_view(),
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
                Row::number(
                    AUTO_FADE,
                    "Automatic fades (ms)",
                    (0.0, 1000.0),
                    1.0,
                    DEFAULT_FADE * 1000.0,
                )
                .helped(
                    "How long a box with no fades of its own fades in and out, in new \
                     multitracks; 0 for none.",
                ),
            ],
        ),
        section(
            titles::DISPLAY,
            [
                Row::choice(
                    PIECE,
                    "Recorded audio drawn every",
                    &[
                        (0.5, "Half a second"),
                        (1.0, "Second"),
                        (2.0, "2 seconds"),
                        (5.0, "5 seconds"),
                        (10.0, "10 seconds"),
                    ],
                    PIECES[1],
                )
                .helped(
                    "How much of a take is drawn at a time while it is recorded: \
                     longer pieces are less work where many tracks record at once.",
                ),
                Row::choice(
                    "samples_view",
                    "Boxes of samples",
                    &[(WAVE, "Waveform"), (SPECTROGRAM, "Spectrogram")],
                    WAVE,
                ),
                preferences::ruler(Unit::Beats, true),
                preferences::overview(false),
                preferences::grid_lines(),
            ]
            .into_iter()
            .chain(CONTROLS.iter().map(|(name, verb, label)| {
                let row = Row::switch(verb, label, true);
                if *name == CONTROLS[0].0 {
                    row.helped(
                        "What a track's header shows after its name. Where it is too \
                         narrow for all of it, the last of these are not drawn.",
                    )
                } else {
                    row
                }
            }))
            .collect(),
        ),
    ]
}

/// **How what was chosen reaches a multitrack open now** (`changed`, by
/// key): its View and Transport menus' verbs, and the grid's step by the
/// call a client makes.
#[must_use]
pub fn applied(changed: &serde_json::Map<String, serde_json::Value>) -> Vec<Applied> {
    let mut out = Vec::new();
    for (key, value) in changed {
        match key.as_str() {
            "solo_exclusive" | "grid_relative" => out.extend(preferences::turned(key, value)),
            key if is_verb(key) => out.extend(preferences::turned(key, value)),
            "grid" => out.push(Applied::Act(serde_json::json!({"verb": "verb",
                "call": {"verb": "sync", "grid": value}}))),
            AUTO_FADE => out.push(Applied::Act(serde_json::json!({"verb": "verb",
                "call": {"verb": "sync", "autoFade": value}}))),
            PIECE => out.push(Applied::Act(serde_json::json!({"verb": "verb",
                "call": {"verb": "sync", "recordingPiece": value}}))),
            "samples_view" => out.push(Applied::Choose(
                if value == SPECTROGRAM {
                    "view_spectrogram"
                } else {
                    "view_wave"
                }
                .into(),
            )),
            _ => out.extend(preferences::transport_applied(key, value)),
        }
    }
    out
}

/// `said`, where it is a length a piece may have.
fn piece(said: f64) -> f64 {
    if PIECES.contains(&said) {
        said
    } else {
        PIECES[1]
    }
}

impl MultitrackEditor {
    /// **The window starts as `chosen` says.** Where its passes end is its
    /// playback's, which reads it there.
    pub(crate) fn prefer(&mut self, chosen: &Preferences) {
        self.grid = chosen.number(MULTITRACK, "grid");
        self.snap = chosen.on(MULTITRACK, "snap");
        self.set_new_fade(chosen.number(MULTITRACK, AUTO_FADE));
        self.grid_relative = chosen.on(MULTITRACK, "grid_relative");
        self.solo_exclusive = chosen.on(MULTITRACK, "solo_exclusive");
        for (_, verb, _) in CONTROLS {
            self.headers.set(verb, chosen.on(MULTITRACK, verb));
        }
        self.set_recorded_piece(chosen.number(MULTITRACK, PIECE));
        self.samples_view = match chosen.word(MULTITRACK, "samples_view").as_str() {
            SPECTROGRAM => SPECTROGRAM,
            _ => WAVE,
        };
        if let Some(unit) = Unit::named(&chosen.word(MULTITRACK, "ruler")) {
            self.ruler_unit = unit;
        }
        self.overview = chosen.on(MULTITRACK, crate::overview::VERB);
        self.grid_lines = chosen.on(MULTITRACK, crate::grid::LINES);
        if let Some(follow) = Follow::named(&chosen.word(MULTITRACK, "follow")) {
            self.follow = follow;
        }
    }

    /// Each piece of a take drawn while it is recorded is `seconds` long.
    pub(crate) fn set_recorded_piece(&mut self, seconds: f64) {
        self.recorded_piece = piece(seconds);
    }
}
