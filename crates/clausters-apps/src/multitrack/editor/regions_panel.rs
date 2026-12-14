//! **The inspector of the boxes held**: the regions the hand holds, their
//! facets as fields, right of the tracks (View > Inspector).
//!
//! It is [`crate::fields`] over regions: each field shows what the regions
//! held share, or the first's with `varies`; a value typed moves every one
//! of them by what the shown value moved (*Relative*, on by default, as the
//! field edits several things) or, with the switch off, is set on each, in
//! one entry of the history. Where the box is and how long
//! (seconds), its level (dB), its pan, its two fades (seconds), its
//! transposition (semitones), its mute, whether it keeps its pitch and its
//! formants, and its color. The window tells which boxes the hand holds (`"marked"`, the
//! roll's report), so the inspector follows a click, a marquee and a
//! script's `select` alike.

use super::*;
use crate::fields::{self, Field};
use clausters_document::NodeId;
use clausters_document::multitrack::effects::ChainOwner;
use clausters_document::multitrack::target::Parameter;
use clausters_document::multitrack::{Fade, Region};
use clausters_document::timebase::Second;

/// The inspector of the boxes held, View > Inspector.
pub const INSPECTOR_PANEL: &str = "inspector";

/// What its widgets' names start with.
const PREFIX: &str = "region";
/// The switch that writes a value typed by what it moved.
const RELATIVE: &str = "region:relative";
/// The region's mute.
const MUTE: &str = "region:mute";
/// The region's color.
const COLOR: &str = "region:color";
/// Whether the region is kept at its pitch.
const KEEP_PITCH: &str = "region:keep_pitch";
/// Whether the region's formants are kept.
const FORMANTS: &str = "region:formants";

/// **The port of a box's strip a widget of the inspector is a view of**:
/// its level, its pan and its mute, which a curve of the box may drive;
/// `None` for a widget over anything else.
fn port_of(name: &str) -> Option<&'static str> {
    match name {
        "region:level" => Some(clausters_core::graphs::mixer::GAIN),
        "region:pan" => Some(clausters_core::graphs::mixer::PAN),
        MUTE => Some(clausters_core::graphs::mixer::MUTE),
        _ => None,
    }
}

/// What a field's label adds when a curve sets what it would edit.
const BY_CURVE: &str = ": curve";

/// A switch of the inspector: its widget, its words, and what it reads of
/// a region.
type Switch = (&'static str, &'static str, fn(&Region) -> bool);

/// How wide the panel stands.
const WIDTH: f64 = 260.0;

/// The quietest level a field writes, in dB: below it, silence.
const FLOOR_DB: f64 = -96.0;

/// **The numbers**, in the order a region's values are read.
const FIELDS: [Field; 7] = [
    Field {
        name: "position",
        label: "Position (s)",
        min: 0.0,
        max: 1.0e6,
        step: 0.1,
    },
    Field {
        name: "length",
        label: "Length (s)",
        min: 0.001,
        max: 1.0e6,
        step: 0.1,
    },
    Field {
        name: "level",
        label: "Level (dB)",
        min: FLOOR_DB,
        max: 24.0,
        step: 0.5,
    },
    Field {
        name: "pan",
        label: "Pan",
        min: -1.0,
        max: 1.0,
        step: 0.05,
    },
    Field {
        name: "fade_in",
        label: "Fade in (s)",
        min: 0.0,
        max: 1.0e4,
        step: 0.01,
    },
    Field {
        name: "fade_out",
        label: "Fade out (s)",
        min: 0.0,
        max: 1.0e4,
        step: 0.01,
    },
    Field {
        name: "pitch",
        label: "Pitch (semitones)",
        min: -48.0,
        max: 48.0,
        step: 1.0,
    },
];

/// **The colors a box takes**, by name: the first is none, the track's.
const COLORS: [(&str, Option<&str>); 9] = [
    ("Track's", None),
    ("Red", Some("#d0503c")),
    ("Orange", Some("#e08a2c")),
    ("Yellow", Some("#d8c23a")),
    ("Green", Some("#5aa84a")),
    ("Cyan", Some("#3aa8b8")),
    ("Blue", Some("#4a78d0")),
    ("Purple", Some("#8a5ac8")),
    ("Pink", Some("#d05a9a")),
];

/// **Every widget of the inspector, by name**, for the holder to number
/// with the dialogs'.
#[must_use]
pub fn names() -> Vec<String> {
    FIELDS
        .iter()
        .map(|field| format!("{PREFIX}:{}", field.name))
        .chain([MUTE, KEEP_PITCH, FORMANTS, COLOR, RELATIVE].map(str::to_string))
        .collect()
}

/// A gain as the level field shows it: the core's decibels, floored.
fn level_db(gain: f64) -> f64 {
    clausters_core::analysis::statistics::db(gain).max(FLOOR_DB)
}

/// The gain a level field writes.
fn gain(db: f64) -> f64 {
    if db <= FLOOR_DB {
        0.0
    } else {
        clausters_core::analysis::statistics::amplitude(db)
    }
}

/// Which of [`COLORS`] a region is drawn in: its own, or none of the
/// palette's (the first) for one it does not name.
fn color_index(region: &Region) -> usize {
    COLORS
        .iter()
        .position(|(_, hex)| *hex == region.color.as_deref())
        .unwrap_or(0)
}

impl MultitrackEditor {
    /// Whether the inspector is shown.
    #[must_use]
    pub fn inspector_panel(&self) -> bool {
        self.inspector_panel
    }

    /// **The regions held**, as the multitrack has them now, in the order
    /// the window told them.
    fn held_regions(&self) -> Vec<Region> {
        let multitrack = self.multitrack();
        self.held
            .iter()
            .filter_map(|id| multitrack.locate(*id).map(|(_, _, r)| r.clone()))
            .collect()
    }

    /// Each held region's numbers, in [`FIELDS`]' order.
    fn held_values(&self) -> Vec<(NodeId, [f64; 7])> {
        let multitrack = self.multitrack();
        self.held
            .iter()
            .filter_map(|id| {
                let (_, lane, region) = multitrack.locate(*id)?;
                let (fade_in, fade_out) = lane.edges(region, &multitrack.defaults);
                Some((
                    *id,
                    [
                        region.position.0,
                        region.length.0,
                        level_db(region.level),
                        region.pan,
                        fade_in.length,
                        fade_out.length,
                        region.pitch,
                    ],
                ))
            })
            .collect()
    }

    /// **How widget `name` reaches the parameter it is a view of**, over
    /// the boxes held: `None` where no curve drives it on any of them,
    /// else the bus it reads. It has one only over one box, only where the
    /// engine sounds the curve on a bus (a box's pan, played on its clip;
    /// its level and its mute are played in its take's reading, and have
    /// none) and only where it shows what the bus carries (a level is in
    /// decibels, a bus would carry a gain). A view with a curve and no bus
    /// says so and edits nothing: what is heard there is the curve's,
    /// edited on the box's lane.
    fn curve_reach(&self, name: &str) -> Option<Option<i32>> {
        let port = port_of(name)?;
        let parameters: Vec<Parameter> = self
            .held
            .iter()
            .map(|id| Parameter::strip(ChainOwner::Region(*id), port))
            .collect();
        if !parameters.iter().any(|p| self.driven(p)) {
            return None;
        }
        let reads = match parameters.as_slice() {
            [one] if name != "region:level" => self.reads(one),
            _ => None,
        };
        Some(reads)
    }

    /// **`props` as the view of a parameter widget `name` is**: the bus it
    /// reads, said either way (a correction sets only what it names), and,
    /// over a curve, a label that says so; disabled where it cannot read
    /// the curve.
    fn as_view(&self, name: &str, props: &mut Map<String, Value>) {
        if port_of(name).is_none() {
            return;
        }
        let reach = self.curve_reach(name);
        props.insert(
            "reads".into(),
            reach.flatten().map_or(Value::Null, |bus| json!(bus)),
        );
        if let Some(reads) = reach {
            let label = props
                .get("label")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            props.insert("label".into(), json!(format!("{label}{BY_CURVE}")));
            if reads.is_none() {
                props.insert("enabled".into(), json!(false));
            }
        }
    }

    /// **What each of the inspector's widgets shows**, by its id.
    fn inspector_props(&self) -> Vec<(i32, Map<String, Value>)> {
        let values = self.held_values();
        let shown = fields::shown(values.iter().map(|(_, v)| *v));
        let held = self.held_regions();
        let mut out = Vec::new();
        for (i, field) in FIELDS.iter().enumerate() {
            let name = format!("{PREFIX}:{}", field.name);
            if let Some(id) = self.dialogs.ids.get(&name) {
                let mut props = fields::props(field, shown.map(|s| s[i]));
                self.as_view(&name, &mut props);
                out.push((*id, props));
            }
        }
        let switches: [Switch; 3] = [
            (MUTE, "Mute", |r| r.muted),
            (KEEP_PITCH, "Keep the pitch", |r| r.keep_pitch),
            (FORMANTS, "Keep the formants", |r| r.formants),
        ];
        for (name, label, read) in switches {
            if let Some(id) = self.dialogs.ids.get(name) {
                let first = held.first().is_some_and(read);
                let varies = held.iter().any(|r| read(r) != first);
                let mut props = Map::new();
                props.insert("value".into(), json!(i32::from(first)));
                props.insert("label".into(), json!(fields::label(label, varies)));
                props.insert("enabled".into(), json!(!held.is_empty()));
                self.as_view(name, &mut props);
                out.push((*id, props));
            }
        }
        if let Some(id) = self.dialogs.ids.get(COLOR) {
            let first = held.first().map_or(0, color_index);
            let varies = held.iter().any(|r| color_index(r) != first);
            let mut props = Map::new();
            props.insert("index".into(), json!(first));
            props.insert("label".into(), json!(fields::label("Color", varies)));
            props.insert("enabled".into(), json!(!held.is_empty()));
            out.push((*id, props));
        }
        if let Some(id) = self.dialogs.ids.get(RELATIVE) {
            let mut props = Map::new();
            props.insert("value".into(), json!(i32::from(self.relative)));
            out.push((*id, props));
        }
        out
    }

    /// **What the inspector shows**, its widgets showing the boxes held, or
    /// `None` when it is hidden or the holder numbered none of its widgets.
    fn inspector_contents(&self) -> Option<Vec<Value>> {
        if !self.inspector_panel || !self.has_document() {
            return None;
        }
        let shown = self.inspector_props();
        let name_of = |id: i32| {
            self.dialogs
                .ids
                .iter()
                .find(|(_, i)| **i == id)
                .map(|(n, _)| n.clone())
        };
        let mut numbers = Vec::new();
        let mut state = Vec::new();
        for (id, props) in &shown {
            let Some(name) = name_of(*id) else {
                continue;
            };
            let mut widget = props.clone();
            widget.insert("id".into(), json!(id));
            match name.as_str() {
                MUTE | KEEP_PITCH | FORMANTS => {
                    widget.insert("type".into(), json!("toggle"));
                    state.push(Value::Object(widget));
                }
                COLOR => {
                    widget.insert("type".into(), json!("choice"));
                    widget.insert(
                        "options".into(),
                        json!(COLORS.iter().map(|(n, _)| *n).collect::<Vec<_>>()),
                    );
                    state.push(Value::Object(widget));
                }
                RELATIVE => {
                    widget.insert("type".into(), json!("toggle"));
                    widget.insert("label".into(), json!("Relative"));
                    numbers.insert(0, Value::Object(widget));
                }
                name => {
                    let named = name.strip_prefix(PREFIX).and_then(|n| n.strip_prefix(':'));
                    if let Some(field) = FIELDS.iter().find(|f| Some(f.name) == named) {
                        numbers.push(fields::widget(*id, field, props));
                    }
                }
            }
        }
        crate::panels::parted(vec![("Boxes", numbers), ("State", state)])
    }

    /// **The multitrack tells which boxes and tracks the hand holds**, with
    /// panels or none, since the verbs over them read it; and the window
    /// states what it holds, so a window composed again keeps it: the
    /// host's hold would otherwise start empty and be told back so.
    fn compose_holds(&self, def: &mut Value, widget: i32) {
        fn find(node: &mut Value, widget: i32) -> Option<&mut Value> {
            if node["id"] == json!(widget) {
                return Some(node);
            }
            node.get_mut("children")?
                .as_array_mut()?
                .iter_mut()
                .find_map(|child| find(child, widget))
        }
        let names = |ids: &[NodeId]| ids.iter().map(|id| id.0.to_string()).collect::<Vec<_>>();
        if let Some(multitrack) = find(def, widget) {
            multitrack["tell_marks"] = json!(1);
            multitrack["selected"] = json!(names(&self.held));
            multitrack["held_tracks"] = json!(names(&self.held_by_header));
        }
    }

    /// **The window with its panels around the ruler and the tracks**: the
    /// sources on the left, the inspector, the effects and the arrangement
    /// on the right, the mixer, the routing and the links in a band along
    /// their foot, each shown as the window says. The ruler and the
    /// multitrack, wherever the window put them, are the dock's work.
    pub(super) fn compose_panels(&self, def: &mut Value, widget: i32, ruler: i32) {
        use crate::panels::{Edge, Panel};
        self.compose_holds(def, widget);
        let width = WIDTH.max(crate::effects::WIDTH);
        let [mixer, routing, links] = self.mixer_contents();
        let panels = [
            Panel::beside(
                SOURCES_PANEL,
                "Sources",
                Edge::Left,
                crate::inspector::WIDTH,
            )
            .fixed()
            .showing(self.sources_contents()),
            Panel::beside(INSPECTOR_PANEL, "Inspector", Edge::Right, width)
                .showing(self.inspector_contents()),
            Panel::beside(EFFECTS_PANEL, "Effects", Edge::Right, width)
                .showing(self.effects_contents()),
            Panel::beside(ARRANGE_PANEL, "Arrange", Edge::Right, width)
                .showing(self.arrange_contents()),
            Panel::band(MIXER_PANEL, "Mixer").showing(mixer),
            Panel::band(ROUTING_PANEL, "Routing").showing(routing),
            Panel::band(LINKS_PANEL, "Links").showing(links),
        ];
        crate::panels::dock_work(def, &[ruler, widget], &panels, &self.dialogs.ids, false);
    }

    /// **What the inspector is corrected with**, when what it shows moved.
    #[must_use]
    pub fn inspector_corrections(&self) -> Vec<Correction> {
        if !self.inspector_panel || !self.has_document() {
            return Vec::new();
        }
        self.inspector_props()
            .into_iter()
            .map(|(id, props)| Correction {
                widget: i64::from(id),
                props: Value::Object(props),
            })
            .collect()
    }

    /// **The window told which boxes the hand holds**: the inspector
    /// follows.
    pub(super) fn marked(&mut self, values: &[Value]) -> (Option<String>, Vec<Correction>) {
        let told: Vec<NodeId> = values
            .iter()
            .filter_map(|v| crate::turn::text(v).parse::<u64>().ok())
            .map(NodeId)
            .collect();
        // **a region group is held whole**: a member taken takes the others,
        // and the window is told to hold them too
        let whole = clausters_document::multitrack::regions::grouped(&self.multitrack(), &told);
        // **and an edit group's, or the quick link's**: the boxes over the
        // same time on its other members
        let whole = clausters_document::multitrack::links::linked_regions(
            &self.multitrack(),
            &whole,
            self.quick.as_ref(),
        );
        let mut corrections = Vec::new();
        if whole.len() > told.len()
            && let Some(widget) = self.widget
        {
            let names: Vec<String> = whole.iter().map(|id| id.0.to_string()).collect();
            corrections.push(Correction {
                widget: i64::from(widget),
                props: serde_json::json!({ "selected": names }),
            });
        }
        self.held = whole;
        corrections.extend(self.inspector_corrections());
        (None, corrections)
    }

    /// **A widget of the inspector spoke**: the switch, or a value written
    /// on every box held. `None` for a widget that is not the inspector's.
    pub(super) fn inspector_event(
        &mut self,
        widget: i64,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> Option<(Option<String>, Vec<Correction>)> {
        let name = self.panel_widget(widget, PREFIX)?;
        if tag == "focus" {
            return Some((None, Vec::new()));
        }
        // **a view of a parameter a curve drives**: a hand on it holds the
        // parameter (a switch latches it), as on any other view, and where
        // it cannot read the curve it edits nothing
        if let Some(reads) = self.curve_reach(&name) {
            let parameter = match (reads, self.held.as_slice(), port_of(&name)) {
                (Some(_), [id], Some(port)) => Parameter::strip(ChainOwner::Region(*id), port),
                _ => {
                    let why = "a curve of the box sets it: edit the curve";
                    return Some((Some(why.into()), self.inspector_corrections()));
                }
            };
            if name == MUTE {
                let value = spoken_number(tag, values)?;
                self.switch(parameter, value as f32, out);
            } else {
                let held = if tag == "release" {
                    None
                } else {
                    Some(spoken_number(tag, values)? as f32)
                };
                self.hold(parameter, held, out);
            }
            return Some((None, Vec::new()));
        }
        let Some(value) = spoken_number(tag, values) else {
            return Some((None, Vec::new()));
        };
        if name == RELATIVE {
            self.relative = value != 0.0;
            return Some((None, Vec::new()));
        }
        if self.held_values().is_empty() {
            return Some((Some("no box is held".into()), self.inspector_corrections()));
        }
        let payloads = self.written(&name, value);
        let label = match name.as_str() {
            MUTE => "mute the clips",
            KEEP_PITCH => "keep the pitch",
            FORMANTS => "keep the formants",
            COLOR => "color the clips",
            _ => "set the clips",
        };
        let (reason, mut corrections) = self.edited(payloads, label.into(), out);
        corrections.extend(self.inspector_corrections());
        Some((reason, corrections))
    }

    /// **Field `name` set to `value` on every box held**: each take lane
    /// that holds one, stated whole, and the crossfades a move or a trim
    /// makes.
    fn written(&self, name: &str, value: f64) -> Vec<Value> {
        let values = self.held_values();
        let shown = fields::shown(values.iter().map(|(_, v)| *v));
        let field = name
            .strip_prefix(PREFIX)
            .and_then(|n| n.strip_prefix(':'))
            .and_then(|n| FIELDS.iter().position(|f| f.name == n));
        let multitrack = self.multitrack();
        let mut lanes: Vec<(NodeId, Vec<Region>)> = Vec::new();
        for (id, own) in &values {
            let Some((_, lane, region)) = multitrack.locate(*id) else {
                continue;
            };
            let at = match lanes.iter().position(|(l, _)| *l == lane.id) {
                Some(i) => i,
                None => {
                    lanes.push((lane.id, lane.regions.clone()));
                    lanes.len() - 1
                }
            };
            let Some(slot) = lanes[at].1.iter_mut().find(|r| r.id == *id) else {
                continue;
            };
            let (edge_in, edge_out) = lane.edges(region, &multitrack.defaults);
            match (name, field) {
                (MUTE, _) => slot.muted = value != 0.0,
                (KEEP_PITCH, _) => slot.keep_pitch = value != 0.0,
                (FORMANTS, _) => slot.formants = value != 0.0,
                (COLOR, _) => {
                    let index = (value.round().max(0.0) as usize).min(COLORS.len() - 1);
                    slot.color = COLORS[index].1.map(str::to_string);
                }
                (_, Some(i)) => {
                    let to = fields::applied(
                        own[i],
                        shown.map_or(own[i], |s| s[i].0),
                        value,
                        self.relative,
                    )
                    .clamp(FIELDS[i].min, FIELDS[i].max);
                    match FIELDS[i].name {
                        "position" => slot.position = Second(to),
                        "length" => slot.length = Second(to),
                        "level" => slot.level = gain(to),
                        "pan" => slot.pan = to,
                        "pitch" => slot.pitch = to,
                        "fade_in" => {
                            slot.fade_in = Some(
                                Fade::of(Second(to.min(slot.length.0)))
                                    .shaped(edge_in.shape, edge_in.curve),
                            );
                        }
                        "fade_out" => {
                            slot.fade_out = Some(
                                Fade::of(Second(to.min(slot.length.0)))
                                    .shaped(edge_out.shape, edge_out.curve),
                            );
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        let intents: Vec<MultitrackIntent> = lanes
            .into_iter()
            .map(|(take_lane, mut regions)| {
                regions.sort_by(|a, b| a.position.0.total_cmp(&b.position.0));
                MultitrackIntent::SetTakeLane { take_lane, regions }
            })
            .collect();
        // what a typed value does beyond itself is the window's policies', as
        // for a box a hand moved
        clausters_document::multitrack::area::settle(&multitrack, intents, &self.policies)
            .iter()
            .map(|intent| serde_json::to_value(intent).unwrap_or_default())
            .collect()
    }
}
