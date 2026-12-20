//! **The applications' preferences**: what each application the context
//! opens declares ([`crate::preferences`]), gathered here, above them all,
//! since the model they are read by sits under every editor.

use std::sync::OnceLock;

#[cfg(feature = "notation")]
use crate::preferences::SCORE;
use crate::preferences::{AUDIO, MULTITRACK, NOTES, Preferences, Table};

/// **The applications that have preferences**, by the word a client opens
/// each with, and what each declares.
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
        ]
    })
}

/// **Nothing chosen yet**, of every application's: what a context opens its
/// editors by until it is told what the reader chose.
impl Default for Preferences {
    fn default() -> Self {
        Self::new(table())
    }
}
