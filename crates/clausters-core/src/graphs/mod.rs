//! **Programs as nodes and defs**: the node systems the applications run on the
//! server, and the defs the host builds.
//!
//! - [`audio_editor`] -- the audio editor's node system.
//! - [`bands`] -- an equalizer's bands among a def's controls, and its
//!   response.
//! - [`metronome`] -- the click an editor's metronome plays.
//! - [`mixer`] -- the multitrack's node system, and the def that reads a take.
//! - [`node_editor`] -- a node's generic editor, generated as a GuiDef.
//! - [`patch`] -- the patcher's cord -> bus pass.
//! - [`plugin_catalog`] -- a native plugin as data, and the recipe a plugin def
//!   is built from.
//! - [`recorder`] -- a device's inputs into a file, and to be heard.

pub mod audio_editor;
pub mod bands;
pub mod metronome;
pub mod mixer;
pub mod node_editor;
pub mod patch;
pub mod plugin_catalog;
pub mod recorder;

/// What the names of the defs an application sends for its own wiring begin
/// with: none is an instrument or an effect to choose.
const WIRING: [&str; 5] = [
    "tmp_",
    "ae.",
    "metronome.click.",
    "recorder.take.",
    "recorder.input.",
];

/// **Whether `def` is an application's own wiring**, which no catalog lists.
#[must_use]
pub fn is_wiring(def: &str) -> bool {
    WIRING.iter().any(|prefix| def.starts_with(prefix))
}

#[cfg(test)]
mod tests {
    /// **What an application sends for itself is told by its name**, however
    /// many channels it was built for, and nothing else is.
    #[test]
    fn an_application_s_own_defs_are_told_by_name() {
        let own = [
            super::metronome::click_name(2),
            super::audio_editor::pass_name(1),
        ];
        for def in own {
            assert!(super::is_wiring(&def), "{def}");
        }
        for def in ["metronome", "recorder", "aeolian", "vibrato"] {
            assert!(!super::is_wiring(def), "{def}");
        }
    }
}
