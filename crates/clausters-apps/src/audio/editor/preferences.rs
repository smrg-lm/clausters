//! **What may be chosen for the audio editor**, and what a file and a
//! window of its start as.

use serde_json::{Value, json};

use super::AudioEditor;
use crate::follow::Follow;
use crate::preferences::{self, AUDIO, Applied, Group, Preferences, Row, Section, section, titles};
use crate::ruler::{Unit, VALUE_VERBS, ValueUnit};

/// The prefix the spectrogram's settings are kept under, among the rest.
pub const SPECTROGRAM: &str = "spectrogram_";

/// The pictures of a take, by the word kept: the verb's that shows each.
const VIEWS: &[(&str, &str)] = &[
    ("wave", "Waveform"),
    ("spectrogram", "Spectrogram"),
    ("both", "Waveform and spectrogram"),
];

/// The words the verb table gives a verb of the audio editor's.
fn word(verb: &str) -> &'static str {
    clausters_editing::verbs::find(clausters_editing::verbs::AUDIO, verb).map_or("", |v| v.label)
}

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
    let units: Vec<(&str, &str)> = VALUE_VERBS
        .iter()
        .map(|(verb, unit)| (unit.prop(), word(verb)))
        .collect();
    vec![
        section(
            titles::PLAYBACK,
            vec![
                preferences::space_bar(),
                preferences::follow(),
                preferences::cursor_in_view(),
            ],
        ),
        section(
            titles::DISPLAY,
            vec![
                Row::choice("view", "View", VIEWS, "wave").helped("The picture a file opens with."),
                Row::switch("rms", "RMS level in the waveform", true)
                    .helped("The level the signal held, drawn inside its peaks."),
                preferences::ruler(Unit::Time, false),
                Row::choice("amplitude", "Amplitude ruler", &units, "norm")
                    .helped("What the ruler beside a waveform counts in."),
                preferences::overview(true),
            ],
        ),
        Section::new("spectrogram", "Spectrogram", spectrogram),
    ]
}

/// **How what was chosen reaches an audio editor open now** (`changed`, by
/// key): the view and the level by the verbs of its View menu, the
/// spectrogram's settings by the call its panel makes, all at once.
#[must_use]
pub fn applied(changed: &serde_json::Map<String, Value>) -> Vec<Applied> {
    let mut out = Vec::new();
    let mut settings = serde_json::Map::new();
    for (key, value) in changed {
        if let Some(name) = key.strip_prefix(SPECTROGRAM) {
            settings.insert(name.to_string(), value.clone());
            continue;
        }
        match key.as_str() {
            // the level is kept for the waveform's next view, so it is told
            // whatever the window shows now
            "amplitude" => out.extend(
                value
                    .as_str()
                    .and_then(ValueUnit::named)
                    .map(|unit| Applied::Choose(format!("amplitude_{}", unit.prop()))),
            ),
            "rms" => out.push(Applied::Act(json!({"verb": "verb",
                "call": {"verb": "view_rms", "on": value.as_bool().unwrap_or(true)}}))),
            "view" => out.extend(
                value
                    .as_str()
                    .map(|view| Applied::Choose(format!("view_{view}"))),
            ),
            _ => out.extend(preferences::transport_applied(key, value)),
        }
    }
    if !settings.is_empty() {
        settings.insert("verb".into(), json!("set_spectrogram"));
        out.push(Applied::Act(json!({"verb": "verb", "call": settings})));
    }
    out
}

impl AudioEditor {
    /// **The window starts as `chosen` says**: its ruler, how it follows the
    /// cursor and how its spectrograms analyze, with its file
    /// ([`Self::prefer_file`]).
    pub(crate) fn prefer(&mut self, chosen: &Preferences, request: &Value) {
        if let Some(unit) = Unit::named(&chosen.word(AUDIO, "ruler")) {
            self.window_state.ruler_unit = unit;
        }
        if let Some(unit) = ValueUnit::named(&chosen.word(AUDIO, "amplitude")) {
            self.window_state.value_unit = unit;
        }
        self.window_state.overview = chosen.on(AUDIO, crate::overview::VERB);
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
