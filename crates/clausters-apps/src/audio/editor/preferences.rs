//! **What may be chosen for the audio editor**, and what a file and a
//! window of its start as.

use serde_json::{Value, json};

use super::AudioEditor;
use crate::follow::Follow;
use crate::preferences::{self, AUDIO, Group, Preferences, Row, Section, section, titles};
use crate::ruler::Unit;

/// The prefix the spectrogram's settings are kept under, among the rest.
pub const SPECTROGRAM: &str = "spectrogram_";

/// The pictures of a take, by the word kept: the verb's that shows each.
const VIEWS: &[(&str, &str)] = &[
    ("wave", "Waveform"),
    ("spectrogram", "Spectrogram"),
    ("both", "Waveform and spectrogram"),
];

/// What the audio editor declares ([`crate::preferences`]).
#[must_use]
pub fn sections() -> Vec<Section> {
    let spectrogram: Vec<Group> = crate::audio::settings::groups()
        .into_iter()
        .map(|group| {
            let rows = group.rows.into_iter().map(|row| {
                let (key, label) = (format!("{SPECTROGRAM}{}", row.key), row.label.clone());
                row.named(&key, &label)
            });
            Group::new(&group.title, rows.collect())
        })
        .collect();
    vec![
        section(
            titles::PLAYBACK,
            vec![preferences::space_bar(), preferences::follow()],
        ),
        section(
            titles::DISPLAY,
            vec![
                Row::choice("view", "View", VIEWS, "wave").helped("The picture a file opens with."),
                Row::switch("rms", "RMS level in the waveform", true)
                    .helped("The level the signal held, drawn inside its peaks."),
                preferences::ruler(Unit::Time, false),
            ],
        ),
        Section::new("spectrogram", "Spectrogram", spectrogram),
    ]
}

impl AudioEditor {
    /// **The window starts as `chosen` says**: its ruler, how it follows the
    /// cursor and how its spectrograms analyze, with its file
    /// ([`Self::prefer_file`]).
    pub(crate) fn prefer(&mut self, chosen: &Preferences, request: &Value) {
        if let Some(unit) = Unit::named(&chosen.word(AUDIO, "ruler")) {
            self.window_state.ruler_unit = unit;
        }
        if let Some(follow) = Follow::named(&chosen.word(AUDIO, "follow")) {
            self.window_state.follow = follow;
        }
        let state = &mut self.window_state;
        let set = state.settings.set(&chosen.under(AUDIO, SPECTROGRAM));
        debug_assert!(set.is_ok(), "{set:?}");
        // no analysis was made before them
        state.analyses = vec![state.settings.analysis()];
        self.prefer_file(chosen, request);
    }

    /// **The spectrogram's settings as preferences**, for the reader who
    /// wants every window to start with them.
    pub(crate) fn settings_chosen(&self) -> Value {
        preferences::from_settings(AUDIO, &sections(), SPECTROGRAM, &json!(self.spectrogram()))
    }

    /// **The file in hand is drawn as `chosen` says**, unless `request`
    /// named its layers: which picture, and whether its waveform shows its
    /// level.
    pub(crate) fn prefer_file(&mut self, chosen: &Preferences, request: &Value) {
        if preferences::asked(request, "layers") {
            return;
        }
        self.file.presentation.rms = chosen.on(AUDIO, "rms");
        let verb = format!("view_{}", chosen.word(AUDIO, "view"));
        let drawn = self.layer_verb(&verb, &Value::Null);
        debug_assert!(drawn.is_ok(), "a view of the menu's");
    }
}
