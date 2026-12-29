//! **The parameters of the multitrack, in one place**: which ones the window
//! declares, what each one is worth, and the one entry every writer of it
//! reaches.
//!
//! A parameter is one port of one object of the document
//! ([`Parameter`]): a track's volume, a send's level, the master's pan, an
//! effect's control. It has any number of views (a header's dial, a strip's
//! fader, a curve in a lane, a control of the effects panel) and any number
//! of writers (a hand on any of them, a script, a plugin's own editor, its
//! curve). Views and writers name the parameter and never each other, so
//! they stay together however many there are.
//!
//! - **The window declares them** ([`MultitrackEditor::declared`]), each with
//!   an id of its own ([`crate::parameters::Ids`]), and a control says which
//!   one it shows and no value ([`MultitrackEditor::shows`]). A solo and a solo
//!   safe, which are no port of any strip, and the inspector's fields, which
//!   are the boxes held's, are declared the same way ([`Named`]).
//! - **What one is worth** is said in one place ([`MultitrackEditor::worth`]):
//!   the document's value, and while a curve drives it **the curve's bus**,
//!   which is what is heard, read by the host every frame for every view of it.
//!   An edit states the ones it moved ([`MultitrackEditor::parameters_moved`]).
//! - **What a gesture is** is decided as it begins and kept until it ends
//!   ([`What`]): an edit, whose values are one entry of the history; a hold
//!   over the curve that drives it, heard and never written, which gives the
//!   parameter back as the hand lets go; or a refusal, with its reason.
//! - **What a click does.** A toggle or a list over a curve (a mute, a
//!   plugin's mode) **latches** it ([`MultitrackEditor::switch`]): held at the
//!   new value from the click until the transport stops, as the field latches a
//!   switched control. With the transport stopped there is nothing to latch to,
//!   and the click is refused with the reason.

use super::*;
use crate::fields::Own;
use crate::parameters::{Began, Worth, answered, held_field, held_name};
use clausters_core::graphs::mixer::ports::Domain;
use clausters_core::graphs::mixer::{GAIN, MUTE, PAN, WIDTH};
use clausters_core::graphs::node_editor;
use clausters_document::NodeId;
use clausters_document::multitrack::effects::{ChainOwner, INSTRUMENT, effect_of};
use clausters_document::multitrack::parameters::{self as document, Parameter, Values};

/// The port a track's solo is declared under: the mixer's rule and no strip's.
pub(super) const SOLO: &str = "solo";
/// The port a track's solo safe is declared under.
pub(super) const SAFE: &str = "safe";

/// **A field of the inspector**: a view of the boxes held, one value over
/// several, written on each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Field {
    /// Where they start, in seconds.
    Position,
    /// How long they are, in seconds.
    Length,
    /// Their level, in dB.
    Level,
    /// Their pan.
    Pan,
    /// How long their fade in is, in seconds.
    FadeIn,
    /// How long their fade out is, in seconds.
    FadeOut,
    /// The shape of their fade in, by its place in the inspector's list.
    FadeInShape,
    /// The shape of their fade out.
    FadeOutShape,
    /// What they are transposed by, in semitones.
    Pitch,
    /// Their mute.
    Mute,
    /// Whether a change of length keeps their pitch.
    KeepPitch,
    /// Whether a transposition keeps their formants.
    Formants,
    /// Their color, by its place in the inspector's list.
    Color,
}

impl Field {
    /// Every field, with what its widget is called under the inspector's
    /// prefix and its parameter among the window's.
    pub(super) const ALL: [(Field, &'static str); 13] = [
        (Field::Position, "position"),
        (Field::Length, "length"),
        (Field::Level, "level"),
        (Field::Pan, "pan"),
        (Field::FadeIn, "fade_in"),
        (Field::FadeOut, "fade_out"),
        (Field::FadeInShape, "fade_in_shape"),
        (Field::FadeOutShape, "fade_out_shape"),
        (Field::Pitch, "pitch"),
        (Field::Mute, "mute"),
        (Field::KeepPitch, "keep_pitch"),
        (Field::Formants, "formants"),
        (Field::Color, "color"),
    ];

    /// The port of a box's strip it is a view of; `None` for what is the
    /// region's own.
    pub(super) fn port(self) -> Option<&'static str> {
        match self {
            Field::Level => Some(GAIN),
            Field::Pan => Some(PAN),
            Field::Mute => Some(MUTE),
            _ => None,
        }
    }

    /// Its port, where a curve over that port sets what it shows: a box's level
    /// is an envelope's, which plays times its curve.
    pub(super) fn driven_port(self) -> Option<&'static str> {
        self.port().filter(|port| *port != GAIN)
    }

    /// What the history calls it set to `value` on the boxes held.
    fn label(self, value: f64) -> &'static str {
        let on = value != 0.0;
        match self {
            Field::Position => "move the boxes",
            Field::Length => "set the boxes' length",
            Field::Level => "set the boxes' level",
            Field::Pan => "pan the boxes",
            Field::FadeIn => "fade the boxes in",
            Field::FadeOut => "fade the boxes out",
            Field::FadeInShape => "shape the boxes' fade in",
            Field::FadeOutShape => "shape the boxes' fade out",
            Field::Pitch => "transpose the boxes",
            Field::Mute if on => "mute the boxes",
            Field::Mute => "unmute the boxes",
            Field::KeepPitch if on => "keep the boxes' pitch",
            Field::KeepPitch => "let the boxes' pitch follow their length",
            Field::Formants if on => "keep the boxes' formants",
            Field::Formants => "let the boxes' formants follow their pitch",
            Field::Color => "color the boxes",
        }
    }
}

/// **A parameter the window declares.**
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Named {
    /// A port of the document's, or a track's solo or solo safe.
    Port(Parameter),
    /// A field over the boxes held: this window's, whose hold it is.
    Held(Field),
}

/// **What a gesture is**, decided as it begins.
#[derive(Debug, Clone)]
pub(super) enum What {
    /// An edit of the document: where everything it moves stood as it began,
    /// once it has moved something.
    Edit(Option<Box<Start>>),
    /// A hold over the curve that drives the parameter.
    Hold(Parameter),
    /// A switch latched over it.
    Latch(Parameter),
    /// Nothing it can do, and why.
    Refused(&'static str),
}

impl Began for What {
    fn restart(&mut self) {
        if let What::Edit(start) = self {
            *start = None;
        }
    }
}

/// **Where a gesture began**: what it moves is counted from here and never
/// from the step before, so a step left out changes nothing.
#[derive(Debug, Clone, Default)]
pub(super) struct Start {
    /// The parameters it moves, linked members included, as they stood.
    values: Values,
    /// For a field over the boxes held, what each box had and could be given,
    /// and, where the field is a change, how far it had moved them.
    pub(super) held: Vec<(NodeId, Own)>,
    pub(super) moved: Option<f64>,
    /// For one written on the regions themselves, the multitrack as it was: a
    /// step states what it makes of that, so what an earlier one cut away under
    /// a box on its way comes back as the box goes on.
    pub(super) whole: Option<std::sync::Arc<Multitrack>>,
}

impl Start {
    /// The boxes a field is over, as it writes on them.
    pub(super) fn things(&self) -> Vec<Own> {
        self.held.iter().map(|(_, own)| *own).collect()
    }
}

/// The writer a plugin's own editor is, to a gesture: no widget of the host's.
const PLUGIN: i64 = -1;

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

    /// **The ids its parameters have**, shared by the windows of its
    /// application: those of `structure`, the multitrack's own.
    pub(crate) fn share_parameters(&mut self, ids: crate::parameters::Ids, structure: i64) {
        self.parameter_ids = ids;
        self.structure = structure;
    }

    /// **The multitrack was edited by something else**: a gesture open here
    /// counts from there on.
    pub(crate) fn interrupted(&mut self) {
        self.gestures.interrupted();
    }

    /// **Whether a curve drives `parameter`**: then a hand holds it rather
    /// than editing it.
    pub(super) fn driven(&self, parameter: &Parameter) -> bool {
        self.multitrack().curve_of(parameter).is_some()
    }

    /// **Whether a curve drives `parameter` note by note**: a control of an
    /// instrument made for each, whose notes read the curve themselves, so a
    /// hand on the curve's bus would be heard nowhere.
    pub(super) fn in_every_note(&self, parameter: &Parameter) -> bool {
        parameter.target.owner.as_deref().and_then(effect_of) == Some(INSTRUMENT)
            && self.driven(parameter)
            && (self.multitrack().effect(parameter.holder, INSTRUMENT))
                .is_some_and(|held| held.plugin.is_none())
    }

    /// **The bus every view of `parameter` reads**: its curve's, while the
    /// engine sounds it; `None` for a parameter that is its own value.
    pub(super) fn reads(&self, parameter: &Parameter) -> Option<i32> {
        let curve = self.multitrack().curve_of(parameter)?.id.0;
        self.curve_buses.get(&curve).copied()
    }

    /// The control of an effect `parameter` is, as the catalog describes it.
    fn control_of(&self, parameter: &Parameter) -> Option<node_editor::Control> {
        let effect = parameter.target.owner.as_deref().and_then(effect_of)?;
        let def = {
            let multitrack = self.multitrack();
            multitrack.effect(parameter.holder, effect)?.def.clone()
        };
        self.fx
            .controls_of(&def)
            .into_iter()
            .find(|c| c.name == parameter.target.port)
    }

    /// The name `named` is declared under.
    fn text_of(&self, named: &Named) -> String {
        match named {
            Named::Port(parameter) => parameter.to_string(),
            Named::Held(field) => {
                let name = Field::ALL.iter().find(|(f, _)| f == field).map(|f| f.1);
                held_name(self.widget.unwrap_or_default(), name.unwrap_or_default())
            }
        }
    }

    /// The id `named` has at the host.
    pub(super) fn parameter_id(&self, named: &Named) -> Option<i32> {
        self.parameter_ids.id(self.structure, &self.text_of(named))
    }

    /// The id the parameter called `name` has, for a test to write it by.
    #[cfg(test)]
    pub(crate) fn parameter(&self, name: &str) -> i32 {
        self.parameter_ids.id(self.structure, name).expect("an id")
    }

    /// The parameter `widget` is the id of.
    pub(super) fn named(&self, widget: i64) -> Option<Named> {
        let text = self.parameter_ids.name(i32::try_from(widget).ok()?)?;
        if text.starts_with("held/") {
            let name = held_field(&text, self.widget.unwrap_or_default())?;
            let field = Field::ALL.iter().find(|(_, n)| *n == name)?.0;
            return Some(Named::Held(field));
        }
        if text.starts_with(crate::tempo_panel::PARAMETERS) {
            return None;
        }
        Some(Named::Port(text.parse().ok()?))
    }

    /// **A control shows `named`**: what its value's prop says in place of a
    /// value.
    pub(super) fn shows(&self, named: &Named) -> Value {
        match self.parameter_id(named) {
            Some(id) => json!({ "param": id }),
            None => Value::Null,
        }
    }

    /// [`Self::shows`], for a port.
    pub(super) fn shows_port(&self, parameter: Parameter) -> Value {
        self.shows(&Named::Port(parameter))
    }

    /// **The ports the headers are the controls of**: each track's, its strip's
    /// where it has one and its solo.
    fn header_ports(&self) -> Vec<(NodeId, &'static str)> {
        let multitrack = self.multitrack();
        let mut out = Vec::new();
        for track in &multitrack.tracks {
            if track.has_strip() {
                out.extend([GAIN, PAN, WIDTH].map(|port| (track.id, port)));
            }
            out.extend([MUTE, SOLO].map(|port| (track.id, port)));
        }
        out
    }

    /// **The parameters the window has a view of**, shown or not by the panel
    /// that has it: the headers', the mixer's, the chain's the effects' panel
    /// shows and the inspector's.
    ///
    /// Of those, the ones `reach` reaches: the ports where it reaches a value,
    /// and the inspector's fields where it reaches a property of a region.
    fn in_view(&self, reach: Reach) -> Vec<Named> {
        if !self.has_document() {
            return Vec::new();
        }
        let mut out: Vec<Named> = Vec::new();
        if reach.values {
            out.extend(self.header_ports().into_iter().map(|(track, port)| {
                Named::Port(Parameter::strip(ChainOwner::Track(track), port))
            }));
            out.extend(self.mixer_parameters().into_iter().map(Named::Port));
            out.extend(self.effects_parameters().into_iter().map(Named::Port));
        }
        if self.inspector_panel() && (reach.values || reach.properties) {
            out.extend(Field::ALL.map(|(field, _)| Named::Held(field)));
        }
        out
    }

    /// **What `named` is worth now.** An effect's control the effect holds no
    /// value of is worth its def's default, and one over a list or a toggle the
    /// place of its value there, which is what such a control shows.
    fn worth(&self, named: &Named) -> Option<Worth> {
        let id = self.parameter_id(named)?;
        let parameter = match named {
            Named::Held(field) => {
                let (value, reads) = self.held_worth(*field, id);
                return Some(Worth {
                    id,
                    value,
                    reads,
                    default: None,
                });
            }
            Named::Port(parameter) => parameter,
        };
        if let (ChainOwner::Track(track), SOLO | SAFE) =
            (parameter.holder, parameter.target.port.as_str())
            && parameter.target.owner.is_none()
        {
            let multitrack = self.multitrack();
            let track = multitrack.track(track)?;
            let on = if parameter.target.port == SOLO {
                track.soloed
            } else {
                track.solo_safe
            };
            return Some(Worth {
                id,
                value: f64::from(u8::from(on)),
                reads: None,
                default: None,
            });
        }
        let own = self.multitrack().value_of(parameter);
        let (value, default) = match self.control_of(parameter) {
            Some(control) => {
                let at = |value: f64| placed(&control, value);
                (
                    at(own.unwrap_or(control.default)),
                    Some(at(control.default)),
                )
            }
            None => {
                let port = clausters_core::graphs::mixer::ports::strip_port(&parameter.target.port);
                (own?, port.map(|port| port.initial))
            }
        };
        let driven = self.driven(parameter);
        Some(Worth {
            id,
            value,
            reads: self.reads(parameter),
            default: default.filter(|_| !driven),
        })
    }

    /// What every parameter in view that `reach` reaches is worth.
    pub(super) fn worths(&self, reach: Reach) -> Vec<Worth> {
        self.in_view(reach)
            .iter()
            .filter_map(|n| self.worth(n))
            .collect()
    }

    /// **The window's `params`**: every parameter it has a view of, with what
    /// it is worth. Its owner answers each one's reports.
    pub(super) fn declared(&self) -> Vec<Value> {
        let own = self.worths(Reach::ALL);
        let tempo = self.tempo_worths();
        own.iter().chain(&tempo).map(Worth::declared).collect()
    }

    /// The window told its [`declared`](Self::declared) parameters: the whole
    /// list and what each is worth.
    pub(super) fn declared_correction(&self) -> Option<Correction> {
        Some(Correction {
            widget: i64::from(self.window?),
            props: json!({ "params": self.declared() }),
        })
    }

    /// **What the headers' controls show**, for the multitrack's `params`
    /// prop: the flat `track port id` triple array.
    pub(super) fn header_params(&self) -> Vec<Value> {
        self.header_ports()
            .into_iter()
            .filter_map(|(track, port)| {
                let named = Named::Port(Parameter::strip(ChainOwner::Track(track), port));
                let id = self.parameter_id(&named)?;
                Some([json!(track.0.to_string()), json!(port), json!(id)])
            })
            .flatten()
            .collect()
    }

    /// **What an edit moved of the parameters in view**, from what they were
    /// worth before it: each one that is worth something else, or the whole
    /// list where they are not the same ones. `before` is of those `reach`
    /// reaches.
    pub(super) fn parameters_moved(&self, before: &[Worth], reach: Reach) -> Vec<Correction> {
        let after = self.worths(reach);
        let same = before.iter().map(|w| w.id).eq(after.iter().map(|w| w.id));
        if !same {
            return self.declared_correction().into_iter().collect();
        }
        before
            .iter()
            .zip(&after)
            .filter(|(was, now)| was != now)
            .map(|(_, now)| now.correction())
            .chain(self.begun_again())
            .collect()
    }

    /// **The inspector's changes that count from none again**, as they stand.
    fn begun_again(&self) -> Vec<Correction> {
        let shown = self.inspector_panel();
        let ids = self.gestures.begun_again().iter().filter(|_| shown);
        ids.filter_map(|id| self.worth(&self.named(i64::from(*id))?))
            .map(|worth| worth.correction())
            .collect()
    }

    /// **`named` said as it stands**, whatever the host holds of it.
    pub(super) fn stands(&self, named: &Named) -> Vec<Correction> {
        self.worth(named)
            .map(|w| w.correction())
            .into_iter()
            .collect()
    }

    /// **A hand on a view of `parameter` holds it at `value`, or lets go
    /// with `None`**: heard and never written; the track's write mode records
    /// it where it has one.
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

    /// **What a gesture on `named` is**, as things stand.
    fn decided(&self, named: &Named) -> What {
        const BY_CURVE: &str = "a curve of the box sets it: edit the curve";
        const IN_NOTES: &str = "a curve sets it in every note: edit the curve";
        match named {
            Named::Port(parameter) if self.in_every_note(parameter) => What::Refused(IN_NOTES),
            Named::Port(parameter) if self.driven(parameter) => {
                let moves = match self.control_of(parameter) {
                    Some(control) => crate::effects::holds(&control),
                    None => parameter
                        .target
                        .port()
                        .is_none_or(|port| port.domain == Domain::Continuous),
                };
                if moves {
                    What::Hold(parameter.clone())
                } else {
                    What::Latch(parameter.clone())
                }
            }
            // a box's mute is sounded in its take's reading, which the curve's
            // bus only shows, so a hand there would be heard nowhere; nor is
            // one over several boxes, or over a curve nothing reads
            Named::Held(field) => match self.held_curve(*field) {
                None => What::Edit(None),
                Some(Some(parameter)) if *field == Field::Pan => What::Hold(parameter),
                Some(_) => What::Refused(BY_CURVE),
            },
            Named::Port(_) => What::Edit(None),
        }
    }

    /// **A report of parameter `id`**: a gesture's begin, its value or its
    /// end, or a value with no gesture around it. The one entry a hand on any
    /// view of it reaches.
    pub(super) fn parameter_event(
        &mut self,
        id: i32,
        named: &Named,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let writer = || values.first().map_or(0, crate::turn::int);
        match tag {
            "begin" => {
                let what = self.decided(named);
                self.gestures.begin(id, writer(), what);
                return (None, Vec::new());
            }
            "end" => {
                return match self.gestures.end(id, writer()) {
                    // what it left is the document's already
                    Some(What::Edit(_)) | None => (None, Vec::new()),
                    Some(What::Hold(parameter)) => {
                        self.hold(parameter, None, out);
                        (None, self.stands(named))
                    }
                    Some(_) => (None, self.stands(named)),
                };
            }
            _ => {}
        }
        let Some(value) = crate::turn::spoken_number(tag, values) else {
            return (None, Vec::new());
        };
        let open = self.gestures.open_on(id).cloned();
        let alone = open.is_none();
        let what = open.unwrap_or_else(|| self.decided(named));
        let (reason, mut corrections) = match what {
            What::Refused(why) => (Some(why.to_string()), self.stands(named)),
            What::Hold(_) if alone => {
                let why = "a curve drives it: hold the control, or edit its curve";
                (Some(why.to_string()), self.stands(named))
            }
            What::Hold(parameter) => {
                self.hold(parameter, Some(value as f32), out);
                (None, self.stands(named))
            }
            What::Latch(parameter) => {
                self.switch(parameter, value as f32, out);
                (None, self.stands(named))
            }
            What::Edit(start) => self.parameter_edited(id, named, value, start, out),
        };
        answered(id, value, self.worth(named).as_ref(), &mut corrections);
        (reason, corrections)
    }

    /// **Parameter `named` set to `value`** by a gesture that began at
    /// `start`, or alone: one edit, one entry with the ones the gesture made
    /// before it.
    fn parameter_edited(
        &mut self,
        id: i32,
        named: &Named,
        value: f64,
        start: Option<Box<Start>>,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let on = value != 0.0;
        // a solo is the mixer's rule over every track
        if let Named::Port(parameter) = named
            && let (ChainOwner::Track(track), None) = (parameter.holder, &parameter.target.owner)
        {
            let tracks = match parameter.target.port.as_str() {
                SOLO => Some((
                    self.soloed(track, on),
                    if on { "solo a track" } else { "unsolo a track" },
                )),
                SAFE => Some((
                    self.tracks_with(track, |t| t.solo_safe = on),
                    if on {
                        "make a track solo safe"
                    } else {
                        "take a track off solo safe"
                    },
                )),
                _ => None,
            };
            if let Some((payload, label)) = tracks {
                let mut payloads: Vec<Value> = payload.into_iter().collect();
                self.quick_mix(&mut payloads);
                return self.run(id, payloads, label.into(), Drawn::Hand, None, out);
            }
        }
        let start = match start {
            Some(start) => start,
            None => {
                let start = Box::new(self.started(id, named, value));
                if let Some(What::Edit(kept)) = self.gestures.open_on(id) {
                    *kept = Some(start.clone());
                }
                start
            }
        };
        if let Named::Held(field) = named {
            if start.held.is_empty() {
                return (Some("no box is held".into()), self.stands(named));
            }
            if let Some(whole) = &start.whole {
                return self.field_edited(id, *field, value, whole, &start, out);
            }
        }
        let values = self.written_to(named, value, &start);
        let (values, stands) = {
            let multitrack = self.multitrack();
            let quick = self.quick.as_ref();
            let values = document::with_links(&multitrack, &start.values, &values, quick);
            let stands = document::held(&multitrack, &values).as_ref() == Some(&values);
            (values, stands)
        };
        // a drag past the end of what it can be moves nothing
        if stands {
            return (None, Vec::new());
        }
        let label = match named {
            Named::Held(field) => field.label(value).into(),
            Named::Port(parameter) => {
                let named = |effect: &_, port: &str| self.fx.control_name(effect, port);
                projection::parameter_label(&self.multitrack(), parameter, Some(value), &named)
            }
        };
        let drawn = match named {
            // the box's own picture follows it, which the hand does not draw
            Named::Held(_) => Drawn::Owner,
            Named::Port(parameter) => match parameter.holder {
                ChainOwner::Region(_) => Drawn::Owner,
                _ => Drawn::Hand,
            },
        };
        let payload =
            serde_json::to_value(MultitrackIntent::SetParameters { values }).unwrap_or_default();
        let moved = self.moved_by(named, value, &start);
        self.run(id, vec![payload], label, drawn, moved, out)
    }

    /// **A field of the regions themselves set to `value`** on every box held, by
    /// a gesture that found the multitrack as `whole`: what it makes of that,
    /// with what the window's policies do beside it, stated over what is there
    /// now.
    fn field_edited(
        &mut self,
        id: i32,
        field: Field,
        value: f64,
        whole: &Multitrack,
        start: &Start,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let intents = self.regions_written(whole, field, value, start);
        let loads: Vec<Opaque> = intents
            .iter()
            .filter_map(|intent| serde_json::to_value(intent).ok())
            .map(Opaque)
            .collect();
        let mut after = whole.clone();
        let landing = domain::land_multitrack(&mut after, &loads);
        if landing.reason.is_some() {
            return (landing.reason, self.stands(&Named::Held(field)));
        }
        let payloads: Vec<Value> =
            clausters_document::multitrack::area::stated(&self.multitrack(), &after)
                .iter()
                .filter_map(|intent| serde_json::to_value(intent).ok())
                .collect();
        if payloads.is_empty() {
            return (None, Vec::new());
        }
        let moved = self.moved_by(&Named::Held(field), value, start);
        let label = field.label(value).into();
        self.run(id, payloads, label, Drawn::Owner, moved, out)
    }

    /// **An edit of parameter `id`**, recorded as its gesture is: the entry
    /// before it continued, where that is the same gesture's. `moved` is what
    /// the change it is comes to, for a field that is one.
    pub(super) fn run(
        &mut self,
        id: i32,
        payloads: Vec<Value>,
        label: String,
        drawn: Drawn,
        moved: Option<f64>,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        // every other edit interrupts the runs: this one is theirs
        let was = self.gestures.makes(id, moved);
        let (reason, mut corrections) = self.landed(payloads, label, drawn, out);
        self.gestures.made(id, reason.is_some(), was);
        if reason.is_some() && moved.is_some() {
            // what stands was said with the change it did not make
            corrections.retain(|c| c.widget != i64::from(id));
        }
        if out.record.is_some() {
            out.continuing = self.gestures.recorded(id);
        }
        (reason, corrections)
    }

    /// What the change `named` is comes to at `value`, for a field that is
    /// one.
    fn moved_by(&self, named: &Named, value: f64, start: &Start) -> Option<f64> {
        match named {
            Named::Held(_) => crate::fields::written(&start.things(), start.moved, value).1,
            Named::Port(_) => None,
        }
    }

    /// **Where a gesture on `named` begins**: everything it moves, as it
    /// stands.
    fn started(&self, id: i32, named: &Named, value: f64) -> Start {
        let (held, moved) = match named {
            Named::Held(field) => {
                let change = self.held_reading(*field) == Some(crate::fields::Reading::Change);
                let moved = change.then(|| self.gestures.moved(id));
                (self.held_things(*field), moved)
            }
            Named::Port(_) => (Vec::new(), None),
        };
        let mut start = Start {
            held,
            moved,
            ..Start::default()
        };
        if let Named::Held(field) = named
            && field.port().is_none()
        {
            start.whole = Some(std::sync::Arc::new(self.multitrack().clone()));
            return start;
        }
        let written = self.written_to(named, value, &start);
        let multitrack = self.multitrack();
        let quick = self.quick.as_ref();
        let moves = document::with_links(&multitrack, &Values::new(), &written, quick);
        start.values = document::held(&multitrack, &moves).unwrap_or_default();
        start
    }

    /// What `named` at `value` writes of the document, before its links.
    fn written_to(&self, named: &Named, value: f64, start: &Start) -> Values {
        match named {
            Named::Port(parameter) => [(parameter.clone(), Some(value))].into(),
            Named::Held(field) => self.held_written(*field, value, start),
        }
    }

    /// **A plugin's own editor moved a parameter of an effect**, as the
    /// engine told it ([`PLUGIN_MOVED`]): one more view and writer of the
    /// parameter, whose gesture is what a hand's on any other view is.
    ///
    /// A move outside a gesture over a curve is the curve's to undo, so it is
    /// left to it. A `modulation` is the plugin's own and moves nothing of the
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
        let parameter = Parameter::effect(moved.owner, moved.effect, &moved.control);
        let driven = self.driven(&parameter);
        let named = Named::Port(parameter);
        let Some(id) = self.parameter_id(&named) else {
            return (None, Vec::new());
        };
        let alone = self.gestures.open_on(id).is_none();
        let said = match moved.action.as_str() {
            "begin" | "end" => vec![json!(PLUGIN)],
            "parameter" if !(driven && alone) => vec![json!(moved.value)],
            _ => return (None, Vec::new()),
        };
        let tag = match moved.action.as_str() {
            "parameter" => "",
            action => action,
        };
        let (reason, mut corrections) = self.parameter_event(id, &named, tag, &said, out);
        // the host reported nothing, so it is told where the parameter stands
        corrections.retain(|c| c.widget != i64::from(id));
        if tag.is_empty() {
            corrections.extend(self.stands(&named));
        }
        (reason, corrections)
    }
}

/// **Where `value` stands on the widget a control is set with**: the number
/// itself, the place of the option it is, or whether it is on.
fn placed(control: &node_editor::Control, value: f64) -> f64 {
    let widget = node_editor::widget(control, value);
    let at = widget.get("index").unwrap_or(&widget["value"]);
    match at {
        Value::Bool(on) => f64::from(u8::from(*on)),
        at => at.as_f64().unwrap_or(value),
    }
}

/// **A hand on a view of a parameter a curve drives**, as the holder of
/// the engine hears it ([`Outcome::hold`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Held {
    /// The parameter.
    pub parameter: Parameter,
    /// What the hand holds it at; `None` as it lets go.
    pub value: Option<f32>,
    /// **A switch's click**, latched until the transport stops rather than
    /// let go by the hand (`MultitrackEditor::switch`).
    pub latch: bool,
}

pub use crate::effects::PLUGIN_MOVED;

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
