//! **What may be chosen of the applications' MIDI ports**: those that are
//! there for as long as the program runs, whatever is connected to the
//! machine, for other programs to be wired to. Every device has a port of its
//! own while it is connected, which is nobody's to choose.
//!
//! They are the program's, so every application that plays notes shows the one
//! list, and a port made or closed here is so at once.

use super::{Group, Row, Section};

/// The ports notes come in at, by name.
pub const INPUTS: &str = "inputs";
/// The ports notes go out of, by name.
pub const OUTPUTS: &str = "outputs";

/// What a port is called until it is given a name, less its number.
const IN: &str = "MIDI In";
const OUT: &str = "MIDI Out";

/// The most of each.
const MOST: usize = 16;

/// What the ports declare ([`crate::preferences`]).
#[must_use]
pub fn sections() -> Vec<Section> {
    let inputs = Row::names(INPUTS, "Input ports", IN, MOST)
        .helped("What a track or a roll hears and records from, beside every device connected.");
    let outputs = Row::names(OUTPUTS, "Output ports", OUT, MOST).helped(
        "What a track, a box of notes, a roll or a score plays out of, beside every device connected.",
    );
    vec![
        Section::new(
            "midi",
            "MIDI",
            vec![
                Group::new("Inputs", vec![inputs]),
                Group::new("Outputs", vec![outputs]),
            ],
        )
        .about(
            "Ports other programs are wired to. They are open until they are closed here, \
             and closing one cuts what is wired to it.",
        ),
    ]
}
