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
//! - **What a click does.** A toggle or a list over a curve (a mute, a
//!   plugin's mode) has no let-go, so a click **latches** it
//!   ([`MultitrackEditor::switch`]): held at the new value from the click
//!   until the transport stops, as the field latches a switched control.
//!   With the transport stopped there is nothing to latch to, and the
//!   click is refused with the reason.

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
        out.hold = Some(Box::new(Held {
            parameter,
            value,
            latch: false,
        }));
    }

    /// **A hand's click switches `parameter`, which a curve drives, to
    /// `value`**: a toggle's or a list's, from any view of it. Latched
    /// until the transport stops, or refused while it is stopped, by the
    /// holder, which knows whether it rolls.
    pub(super) fn switch(&self, parameter: Parameter, value: f32, out: &mut Outcome) {
        out.hold = Some(Box::new(Held {
            parameter,
            value: Some(value),
            latch: true,
        }));
    }

    /// **A plugin's own editor moved a parameter of an effect**, as the
    /// engine told it ([`PLUGIN_MOVED`]): one more view and writer of the
    /// parameter, held and written as a hand on any other view is.
    ///
    /// Over a curve, its gesture holds the parameter from its first move
    /// to its `end`, and a move outside a gesture is the curve's to undo,
    /// so it is left to it. Otherwise each move is an edit of the effect's
    /// value, and the moves of one gesture are one entry of the history.
    /// A `modulation` is the plugin's own and moves nothing of the
    /// document.
    pub(super) fn plugin_moved(
        &mut self,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let Some(moved) = values
            .first()
            .and_then(|v| serde_json::from_value::<PluginMoved>(v.clone()).ok())
        else {
            return (None, Vec::new());
        };
        let key = (moved.owner, moved.effect, moved.control.clone());
        let parameter = Parameter::effect(moved.owner, moved.effect, &moved.control);
        let driven = self.driven(&parameter);
        match moved.action.as_str() {
            "begin" => {
                self.plugin_gestures.insert(key, false);
                (None, Vec::new())
            }
            "end" => {
                if self.plugin_gestures.remove(&key).is_some() && driven {
                    self.hold(parameter, None, out);
                }
                (None, Vec::new())
            }
            "parameter" if driven => {
                if self.plugin_gestures.contains_key(&key) {
                    self.hold(parameter, Some(moved.value as f32), out);
                }
                (None, Vec::new())
            }
            "parameter" => {
                let Some(chain) = self.multitrack().chain(moved.owner).cloned() else {
                    return (None, Vec::new());
                };
                let Some(at) = chain.iter().position(|e| e.id == moved.effect) else {
                    return (None, Vec::new());
                };
                if let Some(started) = self.plugin_gestures.get_mut(&key) {
                    out.continuing = *started;
                    *started = true;
                }
                let effects = crate::effects::set(&chain, at, &moved.control, moved.value);
                let payload = serde_json::to_value(MultitrackIntent::SetEffects {
                    owner: moved.owner,
                    effects,
                })
                .unwrap_or_default();
                let (reason, mut corrections) =
                    self.edited(vec![payload], "set a plugin's parameter".into(), out);
                corrections.extend(self.effects_corrections());
                (reason, corrections)
            }
            _ => (None, Vec::new()),
        }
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

/// **The ports a track's header shows**: its volume, its pan, its width
/// and its mute.
const HEADER_PORTS: [&str; 4] = [
    clausters_core::graphs::mixer::GAIN,
    clausters_core::graphs::mixer::PAN,
    clausters_core::graphs::mixer::WIDTH,
    clausters_core::graphs::mixer::MUTE,
];

/// **A hand on a view of a parameter a curve drives**, as the holder of
/// the engine hears it ([`Outcome::hold`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Held {
    /// The parameter.
    pub parameter: Parameter,
    /// What the hand holds it at; `None` as it lets go.
    pub value: Option<f32>,
    /// **A switch's click**, latched until the transport stops rather than
    /// let go by the hand ([`MultitrackEditor::switch`]).
    pub latch: bool,
}

/// **A track's own port**: what the header's `port_hold` names.
pub(super) fn track_port(track: u64, port: &str) -> Parameter {
    Parameter::strip(ChainOwner::Track(NodeId(track)), port)
}

/// **The tag a plugin's own editor's move reaches the window by**, with a
/// [`PluginMoved`]: the holder's, never a hand's or a script's.
pub const PLUGIN_MOVED: &str = "plugin_moved";

/// **What a plugin's own editor moved**, as the holder found it: the
/// effect, by its chain and its id there, the control (`param:<id>`), what
/// the hand did (`begin`, `parameter`, `end`, `modulation`) and the value.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PluginMoved {
    /// The chain that holds the effect.
    pub owner: ChainOwner,
    /// The effect, by its id in the chain.
    pub effect: u64,
    /// The control, by name.
    pub control: String,
    /// `begin`, `parameter`, `end` or `modulation`.
    pub action: String,
    /// The value, in the control's units.
    pub value: f64,
}
