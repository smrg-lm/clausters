//! **The inspector of the boxes held**: the regions the hand holds, their
//! facets as fields, right of the tracks (View > Inspector).
//!
//! It is [`crate::fields`] over regions: each field shows what the regions
//! held share, or where they differ how far it moves all of them
//! (*Relative*, on by default), in one entry of the history; with the switch
//! off it shows none and the value typed is set on each. Where the box is and how long, its two fades
//! (times, written as the window's ruler counts, and a shape each), its level (dB), its pan, its
//! transposition (semitones), its mute, whether it keeps its pitch and its
//! formants, and its color. The window tells which boxes the hand holds (`"marked"`, the
//! roll's report), so the inspector follows a click, a marquee and a
//! script's `select` alike. Under them, what is written about the track held
//! ([`super::comment`]).

use super::parameters::{Field, Named, Start};
use super::*;
use crate::fields;
use clausters_document::NodeId;
use clausters_document::multitrack::effects::ChainOwner;
use clausters_document::multitrack::parameters::{Parameter, Values};
use clausters_document::multitrack::{Edge, Fade, Region};
use clausters_document::timebase::Second;

/// The inspector of the boxes held, View > Inspector.
pub const INSPECTOR_PANEL: &str = "inspector";

/// What its widgets' names start with.
const PREFIX: &str = "region";
/// The switch that writes a value typed by what it moved.
const RELATIVE: &str = "region:relative";
/// What a field's label adds when a curve sets what it would edit.
const BY_CURVE: &str = ": curve";

/// What the fields that are no number are called.
const SWITCHES: [(Field, &str); 6] = [
    (Field::FadeInShape, "Fade in shape"),
    (Field::FadeOutShape, "Fade out shape"),
    (Field::Mute, "Mute"),
    (Field::KeepPitch, "Keep the pitch"),
    (Field::Formants, "Keep the formants"),
    (Field::Color, "Color"),
];

/// How wide the panel stands.
const WIDTH: f64 = 260.0;

/// The quietest level a field writes, in dB: below it, silence.
const FLOOR_DB: f64 = -96.0;

/// **The numbers**, in the order a region's values are read.
const NUMBERS: [fields::Field; 7] = [
    fields::Field {
        name: "position",
        label: "Position",
        min: 0.0,
        max: 1.0e6,
        step: 0.1,
        time: true,
    },
    fields::Field {
        name: "length",
        label: "Length",
        min: 0.001,
        max: 1.0e6,
        step: 0.1,
        time: true,
    },
    fields::Field {
        name: "level",
        label: "Level (dB)",
        min: FLOOR_DB,
        max: 24.0,
        step: 0.5,
        time: false,
    },
    fields::Field {
        name: "pan",
        label: "Pan",
        min: -1.0,
        max: 1.0,
        step: 0.05,
        time: false,
    },
    fields::Field {
        name: "fade_in",
        label: "Fade in",
        min: 0.0,
        max: 1.0e4,
        step: 0.01,
        time: true,
    },
    fields::Field {
        name: "fade_out",
        label: "Fade out",
        min: 0.0,
        max: 1.0e4,
        step: 0.01,
        time: true,
    },
    fields::Field {
        name: "pitch",
        label: "Pitch (semitones)",
        min: -48.0,
        max: 48.0,
        step: 1.0,
        time: false,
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

/// **What a fade is called whose shape is none a hand chooses**: bent on the
/// fade itself, or written by a script.
const BENT: &str = "Bent";

/// Whether `field` is a list.
fn is_list(field: Field) -> bool {
    matches!(
        field,
        Field::Color | Field::FadeInShape | Field::FadeOutShape
    )
}

/// The shapes a list offers a fade whose own is at `index`. **[`BENT`] is
/// among them only while it is what the fade is**: it is a state, which a hand
/// gives the fade on the fade itself, and never a choice.
pub(super) fn shape_names(index: usize) -> Vec<&'static str> {
    let shapes = &projection::FADE_SHAPES;
    let bent = (index >= shapes.len()).then_some(BENT);
    shapes.iter().map(|(_, l, _)| *l).chain(bent).collect()
}

/// Where a fade's shape is in its list: the last, [`BENT`], for one that is
/// not a hand's to choose.
pub(super) fn shape_index(shape: i32) -> usize {
    let shapes = &projection::FADE_SHAPES;
    let found = shapes.iter().position(|(.., s)| *s == shape);
    found.unwrap_or(shapes.len())
}

/// **The shape and the curvature the place `index` of the list gives an
/// edge**: what it has, at the place of a [`BENT`] one.
pub(super) fn shape_at(index: f64, edge: &Edge) -> (i32, f64) {
    let index = index.round().max(0.0) as usize;
    let shape = projection::FADE_SHAPES.get(index);
    shape.map_or((edge.shape, edge.curve), |(.., shape)| (*shape, 0.0))
}

/// **Every widget of the inspector, by name**, for the holder to number
/// with the dialogs'.
#[must_use]
pub fn names() -> Vec<String> {
    Field::ALL
        .iter()
        .map(|(_, name)| widget_name(name))
        .chain([RELATIVE, super::comment::FIELD].map(str::to_string))
        .collect()
}

/// What the widget of the field called `name` is.
fn widget_name(name: &str) -> String {
    format!("{PREFIX}:{name}")
}

/// The number the field called `name` is, for one that is a number.
fn number(name: &str) -> Option<&'static fields::Field> {
    NUMBERS.iter().find(|f| f.name == name)
}

/// The number `field` is, for one that is a number.
fn number_of(field: Field) -> Option<&'static fields::Field> {
    let (_, name) = Field::ALL.iter().find(|(f, _)| *f == field)?;
    number(name)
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

    /// **The curve over what `field` shows**, over the boxes held: `None` where
    /// none drives it on any of them, else the parameter it can be held by. It
    /// has one only over one box and only where the engine reads the curve (a
    /// curve turned off, or before the multitrack sounds, has none): elsewhere
    /// what is heard is the curve's, edited on the box's lane.
    pub(super) fn held_curve(&self, field: Field) -> Option<Option<Parameter>> {
        let port = field.driven_port()?;
        let parameters: Vec<Parameter> = self
            .held
            .iter()
            .map(|id| Parameter::strip(ChainOwner::Region(*id), port))
            .collect();
        if !parameters.iter().any(|p| self.driven(p)) {
            return None;
        }
        Some(match parameters.as_slice() {
            [one] => self.reads(one).map(|_| one.clone()),
            _ => None,
        })
    }

    /// What `field` is of each box held, in the field's own units, in the order
    /// the window told them.
    pub(super) fn held_numbers(&self, field: Field) -> Vec<(NodeId, f64)> {
        let on = |on: bool| f64::from(u8::from(on));
        let multitrack = self.multitrack();
        self.held
            .iter()
            .filter_map(|id| {
                let (_, lane, region) = multitrack.locate(*id)?;
                let edges = || lane.edges(region, &multitrack.defaults);
                let number = match field {
                    Field::Position => region.position.0,
                    Field::Length => region.length.0,
                    Field::Level => level_db(region.level),
                    Field::Pan => region.pan,
                    Field::FadeIn => edges().0.length,
                    Field::FadeOut => edges().1.length,
                    Field::FadeInShape => shape_index(edges().0.shape) as f64,
                    Field::FadeOutShape => shape_index(edges().1.shape) as f64,
                    Field::Pitch => region.pitch,
                    Field::Mute => on(region.muted),
                    Field::KeepPitch => on(region.keep_pitch),
                    Field::Formants => on(region.formants),
                    Field::Color => color_index(region) as f64,
                };
                Some((*id, number))
            })
            .collect()
    }

    /// **The shape the fades in (`rise`) or out of the boxes held share**, as
    /// an `envshape` number: `None` where they differ or none is held.
    pub(super) fn held_fade_shape(&self, rise: bool) -> Option<i32> {
        let multitrack = self.multitrack();
        let mut shapes = self.held.iter().filter_map(|id| {
            let (_, lane, region) = multitrack.locate(*id)?;
            let (fade_in, fade_out) = lane.edges(region, &multitrack.defaults);
            Some(if rise { fade_in.shape } else { fade_out.shape })
        });
        let first = shapes.next()?;
        shapes.all(|s| s == first).then_some(first)
    }

    /// **What `field` is over the boxes held**, for one that is a number.
    pub(super) fn held_reading(&self, field: Field) -> Option<fields::Reading> {
        number_of(field)?;
        let values = self.held_numbers(field).into_iter().map(|(_, value)| value);
        fields::reading(values, self.relative)
    }

    /// **What `field` writes on each box held**: what it has and can be given.
    /// A fade is no longer than its box, and a box that is silent stays so
    /// under the others' way down.
    pub(super) fn held_things(&self, field: Field) -> Vec<(NodeId, fields::Own)> {
        let (min, max) =
            number_of(field).map_or((f64::NEG_INFINITY, f64::INFINITY), |n| (n.min, n.max));
        let numbers = self.held_numbers(field);
        let multitrack = self.multitrack();
        numbers
            .into_iter()
            .map(|(id, value)| {
                let max = match field {
                    Field::FadeIn | Field::FadeOut => multitrack
                        .locate(id)
                        .map_or(max, |(_, _, region)| max.min(region.length.0)),
                    _ => max,
                };
                let silent = field == Field::Level && value <= FLOOR_DB;
                let min = if silent { f64::NEG_INFINITY } else { min };
                (id, fields::Own { value, min, max })
            })
            .collect()
    }

    /// **What `field`, the parameter `id`, is worth**: what the boxes share, how
    /// far it has moved them, or the first's where it shows none; and the bus
    /// of the curve over it where it can be read.
    pub(super) fn held_worth(&self, field: Field, id: i32) -> (f64, Option<i32>) {
        let first = || self.held_numbers(field).first().map_or(0.0, |(_, v)| *v);
        let bus = self
            .held_curve(field)
            .flatten()
            .and_then(|parameter| self.reads(&parameter));
        let value = match self.held_reading(field) {
            Some(fields::Reading::Change) => self.gestures.moved(id),
            Some(fields::Reading::Shared(v) | fields::Reading::Mixed(v)) => {
                if number_of(field).is_some_and(|n| n.time) {
                    v
                } else {
                    fields::round(v)
                }
            }
            None => first(),
        };
        (value, bus)
    }

    /// **`field`, a port of a box's strip, written at `value`** on every box it
    /// was held over.
    pub(super) fn held_written(&self, field: Field, value: f64, start: &Start) -> Values {
        let Some(port) = field.port() else {
            return Values::new();
        };
        let (to, _) = fields::written(&start.things(), start.moved, value);
        start
            .held
            .iter()
            .zip(to)
            .map(|((id, _), to)| {
                let to = match field {
                    Field::Level => gain(to),
                    Field::Mute => f64::from(u8::from(value != 0.0)),
                    _ => to,
                };
                (Parameter::strip(ChainOwner::Region(*id), port), Some(to))
            })
            .collect()
    }

    /// **Where the length `field` shows lies**, as its props say it: a fade in
    /// from where the first box starts, a fade out up to where it ends. Its
    /// bars and beats depend on it under a tempo that changes. How far one is
    /// moved lies where the first box's was before it moved.
    fn lies(&self, field: Field) -> Option<(String, Value)> {
        let (from, to) = {
            let multitrack = self.multitrack();
            let region = self.held.first().and_then(|id| multitrack.locate(*id));
            region.map_or((0.0, 0.0), |(_, _, r)| (r.position.0, r.end().0))
        };
        if self.held_reading(field) == Some(fields::Reading::Change) {
            let own = self.held_numbers(field).first().map_or(0.0, |(_, v)| *v);
            let id = self.parameter_id(&Named::Held(field))?;
            let moved = self.gestures.moved(id);
            return match field {
                Field::Position => Some(("start".into(), json!(from - moved))),
                Field::Length => Some(("start".into(), json!(to - moved))),
                Field::FadeIn => Some(("start".into(), json!(from + own - moved))),
                Field::FadeOut => Some(("end".into(), json!(to - own + moved))),
                _ => None,
            };
        }
        match field {
            Field::Position => Some(("start".into(), Value::Null)),
            Field::Length | Field::FadeIn => Some(("start".into(), json!(from))),
            Field::FadeOut => Some(("end".into(), json!(to))),
            _ => None,
        }
    }

    /// **What each of the inspector's widgets shows**, by its id: each field the
    /// view of its parameter, which says its value; what it is of the boxes
    /// where they differ ([`fields::Reading`]; a switch says it in its label);
    /// and whether a curve drives it, when it is disabled where a hand on it
    /// would be heard nowhere.
    fn inspector_props(&self) -> Vec<(i32, Map<String, Value>)> {
        let mut out = Vec::new();
        for (field, name) in Field::ALL {
            let Some(id) = self.dialogs.ids.get(&widget_name(name)) else {
                continue;
            };
            let shows = self.shows(&Named::Held(field));
            let mut props = match number(name) {
                Some(number) => fields::props(number, self.held_reading(field), shows),
                None => self.switch_props(field, shows),
            };
            props.extend(self.lies(field));
            if let Some(curve) = self.held_curve(field) {
                let said = props["label"].as_str().unwrap_or_default().to_string();
                props.insert("label".into(), json!(format!("{said}{BY_CURVE}")));
                // only a box's pan is held by a hand
                if curve.is_none() || field != Field::Pan {
                    props.insert("enabled".into(), json!(false));
                }
            }
            if is_list(field)
                && let Some(shows) = props.remove("value")
            {
                props.insert("options".into(), json!(self.options(field)));
                props.insert("index".into(), shows);
            }
            out.push((*id, props));
        }
        if let Some(id) = self.dialogs.ids.get(RELATIVE) {
            let mut props = Map::new();
            props.insert("value".into(), json!(i32::from(self.relative)));
            out.push((*id, props));
        }
        out
    }

    /// What the list `field` offers over the boxes held.
    fn options(&self, field: Field) -> Vec<&'static str> {
        if field == Field::Color {
            return COLORS.iter().map(|(name, _)| *name).collect();
        }
        let first = self.held_numbers(field).first().map_or(0.0, |(_, v)| *v);
        shape_names(first as usize)
    }

    /// What the switch or the list `field` shows: its parameter, and in its
    /// label whether the boxes differ.
    fn switch_props(&self, field: Field, shows: Value) -> Map<String, Value> {
        let label = SWITCHES.iter().find(|(f, _)| *f == field).map(|(_, l)| *l);
        let values = self.held_numbers(field).into_iter().map(|(_, v)| v);
        let reading = fields::reading(values, false);
        let varies = matches!(reading, Some(fields::Reading::Mixed(_)));
        let mut props = Map::new();
        props.insert("value".into(), shows);
        let label = fields::label(label.unwrap_or_default(), varies);
        props.insert("label".into(), json!(label));
        props.insert("enabled".into(), json!(reading.is_some()));
        props
    }

    /// **What the inspector shows**, its widgets showing the boxes held, or
    /// `None` when it is hidden or the holder numbered none of its widgets.
    fn inspector_contents(&self, ruler: i32) -> Option<Vec<Value>> {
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
            if name == RELATIVE {
                widget.insert("type".into(), json!("toggle"));
                widget.insert("label".into(), json!(fields::RELATIVE));
                numbers.insert(0, Value::Object(widget));
                continue;
            }
            let field = name.strip_prefix(PREFIX).and_then(|n| n.strip_prefix(':'));
            if let Some(number) = field.and_then(number) {
                numbers.push(fields::widget(*id, number, props, ruler));
                continue;
            }
            let field = Field::ALL.iter().find(|(_, n)| field == Some(*n));
            let list = field.is_some_and(|(field, _)| is_list(*field));
            let kind = if list { "choice" } else { "toggle" };
            widget.insert("type".into(), json!(kind));
            state.push(Value::Object(widget));
        }
        let track = self.comment_field();
        crate::panels::parted(vec![("Boxes", numbers), ("State", state), ("Track", track)])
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
        if let Some(multitrack) = find(def, widget) {
            multitrack["tell_marks"] = json!(1);
            multitrack["selected"] = json!(as_names(&self.held));
            multitrack["held_tracks"] = json!(as_names(&self.held_by_header));
            multitrack["reveal"] = json!(as_names(&self.revealed));
        }
    }

    /// **The window with its panels around the ruler and the tracks**: the
    /// tracks' list and the sources on the left, the inspector, the effects, the arrangement,
    /// the markers, the tempo and the history on the right, the mixer, the routing and the links in a band along
    /// their foot, each shown as the window says. The overview, the ruler and
    /// the multitrack, wherever the window put them, are the dock's work.
    pub(super) fn compose_panels(&self, def: &mut Value, widget: i32, ruler: i32) {
        use crate::panels::{Edge, Panel};
        self.compose_holds(def, widget);
        let width = WIDTH.max(crate::effects::WIDTH);
        let [mixer, routing, links] = self.mixer_contents();
        let panels = [
            self.tracks_panel_of(),
            Panel::beside(
                SOURCES_PANEL,
                "Sources",
                Edge::Left,
                crate::inspector::WIDTH,
            )
            .fixed()
            .showing(self.sources_contents()),
            Panel::beside(INSPECTOR_PANEL, "Inspector", Edge::Right, width)
                .showing(self.inspector_contents(ruler)),
            Panel::beside(EFFECTS_PANEL, "Effects", Edge::Right, width)
                .showing(self.effects_contents()),
            Panel::beside(ARRANGE_PANEL, "Arrange", Edge::Right, width)
                .showing(self.arrange_contents()),
            crate::ruler::list::panel(&self.dialogs.ids, Some(ruler), self.markers_panel),
            self.tempo_panel.panel(
                &self.tempo_widgets(),
                Some(ruler),
                self.has_document().then(|| self.counted()).as_ref(),
            ),
            crate::history_list::panel(&self.dialogs.ids, self.history_panel),
            Panel::band(CROSSFADE_PANEL, "Crossfade")
                .fixed()
                .showing(self.crossfade_contents()),
            Panel::band(MIXER_PANEL, "Mixer").showing(mixer),
            Panel::band(ROUTING_PANEL, "Routing").showing(routing),
            Panel::band(LINKS_PANEL, "Links").showing(links),
        ];
        let overview = self.overview_of(widget).map(|o| o.id);
        let work: Vec<i32> = overview.into_iter().chain([ruler, widget]).collect();
        crate::panels::dock_work(def, &work, &panels, &self.dialogs.ids, false);
    }

    /// **What the inspector is corrected with**, when what it shows moved.
    #[must_use]
    pub fn inspector_corrections(&self) -> Vec<Correction> {
        if !self.inspector_panel || !self.has_document() {
            return Vec::new();
        }
        let shown = self.inspector_props().into_iter();
        crate::parameters::stated_apart(shown.chain(self.comment_props()))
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
        if whole.len() > told.len() {
            return (None, self.hold_boxes(whole));
        }
        (None, self.fields_of(|editor| editor.held = whole))
    }

    /// **The boxes `held` are what the hand holds from here on**, by an edit
    /// of the window's own: what tells the window, the inspector's fields of
    /// them among it.
    pub(super) fn hold_boxes(&mut self, held: Vec<NodeId>) -> Vec<Correction> {
        let fields = self.fields_of(|editor| editor.held = held);
        self.holds_told().into_iter().chain(fields).collect()
    }

    /// The boxes held, told to the window.
    pub(super) fn holds_told(&self) -> Option<Correction> {
        Some(Correction {
            widget: i64::from(self.widget?),
            props: serde_json::json!({ "selected": as_names(&self.held) }),
        })
    }

    /// **The tracks `made` by an edit of the window's own, brought into
    /// view**: what tells the window, and what it holds is left alone. The
    /// other windows over the multitrack stay where they are.
    pub(crate) fn reveal(&mut self, made: Vec<NodeId>) -> Vec<Correction> {
        self.revealed = made;
        self.widget
            .filter(|_| !self.revealed.is_empty())
            .map(|widget| Correction {
                widget: i64::from(widget),
                props: serde_json::json!({ "reveal": as_names(&self.revealed) }),
            })
            .into_iter()
            .collect()
    }

    /// **The fields are of something else from here on**, which `changed`
    /// says: other boxes, or the switch the other way. What the inspector is
    /// corrected with.
    pub(super) fn fields_of(&mut self, changed: impl FnOnce(&mut Self)) -> Vec<Correction> {
        // it says what the fields are worth, and no port's value
        let fields = Reach {
            properties: true,
            ..Reach::NONE
        };
        let before = self.worths(fields);
        changed(self);
        for (field, _) in Field::ALL {
            if let Some(id) = self.parameter_id(&Named::Held(field)) {
                self.gestures.close(id);
            }
        }
        self.comment_left();
        let mut corrections = self.parameters_moved(&before, fields);
        corrections.extend(self.inspector_corrections());
        corrections.extend(self.crossing_held());
        corrections.extend(self.chains_choice());
        corrections.extend(self.lanes_corrections());
        corrections
    }

    /// **A widget of the inspector spoke**: the switch, which is the window's
    /// own. Every other is the view of a parameter, whose reports come under
    /// its id. `None` for a widget that is not the inspector's.
    pub(super) fn inspector_event(
        &mut self,
        widget: i64,
        tag: &str,
        values: &[Value],
    ) -> Option<(Option<String>, Vec<Correction>)> {
        let name = self.panel_widget(widget, PREFIX)?;
        if name == RELATIVE
            && tag != "focus"
            && let Some(value) = crate::turn::spoken_number(tag, values)
        {
            let on = value != 0.0;
            return Some((None, self.fields_of(|editor| editor.relative = on)));
        }
        Some((None, Vec::new()))
    }

    /// **`field` set to `value` on every box held when the gesture began**, over
    /// the multitrack as it was then (`whole`): each take lane that holds one,
    /// stated whole, and what the window's policies make follow.
    pub(super) fn regions_written(
        &self,
        whole: &Multitrack,
        field: Field,
        value: f64,
        start: &Start,
    ) -> Vec<MultitrackIntent> {
        let mut lanes: Vec<(NodeId, Vec<Region>)> = Vec::new();
        let (values, _) = fields::written(&start.things(), start.moved, value);
        for ((id, _), to) in start.held.iter().zip(values) {
            let Some((_, lane, region)) = whole.locate(*id) else {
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
            let edges = || lane.edges(region, &whole.defaults);
            let fade = Second(to.min(slot.length.0));
            match field {
                Field::Position => slot.position = Second(to),
                Field::Length => slot.length = Second(to),
                Field::Pitch => slot.pitch = to,
                Field::FadeIn => {
                    let edge = edges().0;
                    slot.fade_in = Some(Fade::of(fade).shaped(edge.shape, edge.curve));
                }
                Field::FadeOut => {
                    let edge = edges().1;
                    slot.fade_out = Some(Fade::of(fade).shaped(edge.shape, edge.curve));
                }
                Field::FadeInShape => {
                    let edge = edges().0;
                    let (shape, curve) = shape_at(to, &edge);
                    slot.fade_in = Some(edge.shaped(&slot.fade_in, shape, curve));
                }
                Field::FadeOutShape => {
                    let edge = edges().1;
                    let (shape, curve) = shape_at(to, &edge);
                    slot.fade_out = Some(edge.shaped(&slot.fade_out, shape, curve));
                }
                Field::KeepPitch => slot.keep_pitch = to != 0.0,
                Field::Formants => slot.formants = to != 0.0,
                Field::Color => {
                    let index = (to.round().max(0.0) as usize).min(COLORS.len() - 1);
                    slot.color = COLORS[index].1.map(str::to_string);
                }
                // its strip's, written as its port
                Field::Level | Field::Pan | Field::Mute => {}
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
        clausters_document::multitrack::area::settle(whole, intents, &self.policies)
    }
}

/// `ids` as the window names them.
fn as_names(ids: &[NodeId]) -> Vec<String> {
    ids.iter().map(|id| id.0.to_string()).collect()
}
