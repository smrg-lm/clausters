//! **The parameters of the multitrack, in one place**: which value every
//! view of a parameter shows, and the one entry every writer of it reaches.
//!
//! A parameter is one port of one object of the document
//! ([`Parameter`]): a track's volume, a send's level, the master's pan, an
//! effect's control. It has any number of views (a header's dial, a strip's
//! fader, a curve in a lane, a control of the effects panel) and any number
//! of writers (a hand on any of them, a script, a plugin's own editor, its
//! curve). Views and writers name the parameter and never each other, so
//! they stay together however many there are.
//!
//! - **What a view shows.** A parameter no curve drives is the document's
//!   value, which each composition reads from the document and an edit
//!   corrects in all of them. A parameter a curve drives is **its curve's
//!   bus** ([`MultitrackEditor::reads`]): what is heard, read by the host
//!   every frame for every view of it, so none computes the curve again.
//! - **What a hand does.** Over a parameter a curve drives, a hand on any
//!   view holds it ([`MultitrackEditor::hold`]): the engine holds the
//!   curve's node at the hand's value, the bus carries it, and every other
//!   view follows; letting go gives the bus back to the curve.

use super::*;
use clausters_document::NodeId;
use clausters_document::multitrack::effects::ChainOwner;
use clausters_document::multitrack::target::Parameter;

impl MultitrackEditor {
    /// **Where each sounding curve is heard**, as the engine made them: the
    /// bus by the document's id for the curve. Whether it changed, which
    /// is when the views that read them are composed again.
    pub fn set_curve_buses(&mut self, buses: Vec<(u64, i32)>) -> bool {
        let buses: HashMap<u64, i32> = buses.into_iter().collect();
        let changed = buses != self.curve_buses;
        self.curve_buses = buses;
        changed
    }

    /// **Whether a curve drives `parameter`**: then a hand holds it rather
    /// than editing it.
    pub(super) fn driven(&self, parameter: &Parameter) -> bool {
        self.multitrack().curve_of(parameter).is_some()
    }

    /// **The bus every view of `parameter` reads**: its curve's, while the
    /// engine sounds it; `None` for a parameter that is its own value, which
    /// a view shows from the document.
    pub(super) fn reads(&self, parameter: &Parameter) -> Option<i32> {
        let curve = self.multitrack().curve_of(parameter)?.id.0;
        self.curve_buses.get(&curve).copied()
    }

    /// **A hand on a view of `parameter` holds it at `value`, or lets go
    /// with `None`**: the one entry a header's dial, a strip's control and an
    /// effect's control reach alike. Heard and never written; the track's
    /// write mode records it where it has one.
    pub(super) fn hold(&self, parameter: Parameter, value: Option<f32>, out: &mut Outcome) {
        out.hold = Some(Box::new((parameter, value)));
    }

    /// **What the headers' dials read**, for the multitrack's `reads` prop:
    /// the flat `track port bus` triple array, one per dial a curve drives.
    pub(super) fn header_reads(&self) -> Vec<Value> {
        // the ids first: what each reads holds the multitrack again
        let tracks: Vec<NodeId> = self.multitrack().tracks.iter().map(|t| t.id).collect();
        tracks
            .into_iter()
            .flat_map(|track| {
                HEADER_PORTS.iter().filter_map(move |port| {
                    let parameter = Parameter::strip(ChainOwner::Track(track), *port);
                    let bus = self.reads(&parameter)?;
                    Some([json!(track.0.to_string()), json!(port), json!(bus)])
                })
            })
            .flatten()
            .collect()
    }
}

/// **The ports a track's header shows**: its volume, its pan and its width.
const HEADER_PORTS: [&str; 3] = [
    clausters_core::graphs::mixer::GAIN,
    clausters_core::graphs::mixer::PAN,
    clausters_core::graphs::mixer::WIDTH,
];

/// **A track's own port**: what the header's `port_hold` names.
pub(super) fn track_port(track: u64, port: &str) -> Parameter {
    Parameter::strip(ChainOwner::Track(NodeId(track)), port)
}
