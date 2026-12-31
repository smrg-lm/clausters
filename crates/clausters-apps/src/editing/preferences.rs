//! **The applications' preferences**: what each application the context
//! opens declares ([`crate::preferences`]), gathered here, above them all,
//! since the model they are read by sits under every editor.

use std::sync::OnceLock;

#[cfg(feature = "notation")]
use crate::preferences::SCORE;
use crate::preferences::{AUDIO, Applied, ENGINE, MULTITRACK, NOTES, Preferences, Table};

/// **The applications that have preferences**, by the word a client opens
/// each with, and what each declares; the engine they play on and the MIDI
/// ports they hear and play out of.
pub fn table() -> &'static Table {
    static DECLARED: OnceLock<Vec<(&'static str, Vec<crate::preferences::Section>)>> =
        OnceLock::new();
    DECLARED.get_or_init(|| {
        vec![
            (AUDIO, crate::audio::editor::preferences::sections()),
            (
                MULTITRACK,
                crate::multitrack::editor::preferences::sections(),
            ),
            (NOTES, crate::notes::editor::preferences::sections()),
            #[cfg(feature = "notation")]
            (SCORE, crate::score::editor::preferences::sections()),
            (ENGINE, crate::preferences::engine::sections()),
            // a page hears its devices and has no port to offer
            #[cfg(not(target_arch = "wasm32"))]
            (
                crate::preferences::MIDI,
                crate::preferences::midi::sections(),
            ),
        ]
    })
}

/// **How what was chosen for application `app` (`changed`, by key) reaches a
/// window of it open now**, each application saying it in its own verbs.
#[must_use]
pub fn applied(app: &str, changed: &serde_json::Map<String, serde_json::Value>) -> Vec<Applied> {
    match app {
        AUDIO => crate::audio::editor::preferences::applied(changed),
        MULTITRACK => crate::multitrack::editor::preferences::applied(changed),
        NOTES => crate::notes::editor::preferences::applied(changed),
        #[cfg(feature = "notation")]
        SCORE => crate::score::editor::preferences::applied(changed),
        _ => Vec::new(),
    }
}

/// **Nothing chosen yet**, of every application's: what a context opens its
/// editors by until it is told what the reader chose.
impl Default for Preferences {
    fn default() -> Self {
        Self::new(table())
    }
}
