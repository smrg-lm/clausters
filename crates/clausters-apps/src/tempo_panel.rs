//! **The panel of the tempo and the meter**, in every application whose
//! window counts beats: the changes of both listed in order, two buttons
//! that write one at the position cursor, and the fields of the one chosen.
//!
//! The rules of a change are the document's
//! (`clausters_document::multitrack::counted`), and each thing done here is a
//! verb ([`VERBS`]) over a place in beats, which a client calls by name. The
//! panel reads what its window counts by ([`Counted`]) and answers which verb
//! a widget asks for ([`TempoPanel::said`]); the application carries it out
//! on its structure. Which change is chosen is the window's.
//!
//! **The ruler over the work shows the same changes**, in a lane of its own
//! ([`Counted::changes`]), each in the place the list has it: a hand there
//! chooses one, opens the panel on it, carries it elsewhere or takes it away
//! ([`TempoPanel::on_ruler`]), by the same verbs.
//!
//! **A tempo is shown in beats a minute** and said, as everywhere else, in
//! beats a second.

use std::collections::BTreeMap;

use clausters_core::timing::counting::bar_beat;
use clausters_core::timing::tempomap::TempoMap;
use clausters_document::multitrack::Tempo;
use clausters_document::multitrack::counted::{Asked, DEFAULT_METER, MOST_BEATS, bar_length};
use clausters_editing::conversation::Correction;
use serde_json::{Value, json};

use crate::panels::{Edge, Panel, clicked};
use crate::parameters::Worth;

/// The panel, by the name the window shows and hides it with.
pub const PANEL: &str = "tempo";

/// Writes a tempo at a beat, or moves one.
pub const SET_TEMPO: &str = "set_tempo";
/// Takes a tempo change away.
pub const REMOVE_TEMPO: &str = "remove_tempo";
/// Writes a meter from a bar on, or moves one.
pub const SET_METER: &str = "set_meter";
/// Takes a meter change away.
pub const REMOVE_METER: &str = "remove_meter";
/// What the ruler reports of a change, by its place in the list: carried to a
/// time, pressed, to be opened, to be taken away.
const CARRIED: &str = "change";
const SELECT: &str = "change_select";
const EDIT: &str = "change_edit";
const TAKE_AWAY: &str = "change_remove";

/// The verbs, by name.
pub const VERBS: [&str; 4] = [SET_TEMPO, REMOVE_TEMPO, SET_METER, REMOVE_METER];

const LIST: &str = "tempo_list";
const ADD_TEMPO: &str = "tempo_list:tempo";
const ADD_METER: &str = "tempo_list:meter";
const REMOVE: &str = "tempo_list:remove";
const AT: &str = "tempo_list:at";
const BPM: &str = "tempo_list:bpm";
const RAMP: &str = "tempo_list:ramp";
const BEATS: &str = "tempo_list:beats";
const UNIT: &str = "tempo_list:unit";

/// Every widget of the panel, by what it is numbered by.
const NAMES: [&str; 9] = [
    LIST, ADD_TEMPO, ADD_METER, REMOVE, AT, BPM, RAMP, BEATS, UNIT,
];

/// The note values a beat is, in the order the choice lists them.
const UNITS: [u32; 7] = [1, 2, 4, 8, 16, 32, 64];

/// The least and the most the tempo's field takes, in beats a minute, and
/// what its arrows move it by. A figure typed is taken as it is.
const BPM_RANGE: (f64, f64) = (1.0, 999.0);
const BPM_STEP: f64 = 0.1;

/// **The fields that hold a number**, each the view of a parameter of the
/// window's: what is typed in one, and a drag of it, are a gesture each.
const NUMBERS: [&str; 3] = [AT, BPM, BEATS];

/// What the names of those parameters start with.
pub(crate) const PARAMETERS: &str = "tempo/";

/// What the parameter of `field` is called in the window over widget `window`.
pub(crate) fn parameter(window: i32, field: &str) -> String {
    format!("{PARAMETERS}{window}/{field}")
}

/// The field the parameter `name` is of, where it is `window`'s.
pub(crate) fn field(name: &str, window: i32) -> Option<&'static str> {
    let (of, field) = name.strip_prefix(PARAMETERS)?.split_once('/')?;
    let field = NUMBERS.into_iter().find(|f| *f == field)?;
    (of.parse() == Ok(window)).then_some(field)
}

/// **Whether `tag` begins a gesture on the field `name` or ends one**, and who
/// makes it; none for a value.
pub(crate) fn gesture(name: &str, tag: &str, values: &[Value]) -> Option<(bool, i64)> {
    let open = match tag {
        "begin" => true,
        "end" => false,
        _ => return None,
    };
    let writer = values.first().map_or(0, crate::turn::int);
    NUMBERS.contains(&name).then_some((open, writer))
}

/// **The panel's widgets as its window numbered them**, and the parameters its
/// fields show; a field with none shows its value.
pub(crate) struct Widgets<'a> {
    ids: &'a BTreeMap<String, i32>,
    parameters: [Option<i32>; NUMBERS.len()],
}

impl<'a> Widgets<'a> {
    pub(crate) fn new(
        ids: &'a BTreeMap<String, i32>,
        parameter: impl Fn(&str) -> Option<i32>,
    ) -> Widgets<'a> {
        let numbered = ids.contains_key(LIST);
        let parameters = NUMBERS.map(|field| parameter(field).filter(|_| numbered));
        Widgets { ids, parameters }
    }

    fn parameter(&self, field: &str) -> Option<i32> {
        let i = NUMBERS.iter().position(|f| *f == field)?;
        self.parameters[i]
    }

    /// The ids whose values run into one entry.
    pub(crate) fn fields(&self) -> Vec<i32> {
        let widgets = [AT, BPM, RAMP, BEATS, UNIT].into_iter();
        let widgets = widgets.filter_map(|name| self.ids.get(name).copied());
        widgets
            .chain(self.parameters.into_iter().flatten())
            .collect()
    }
}

/// How wide the panel opens.
const WIDTH: f64 = 260.0;

/// The least height of its list, which has a few changes in sight: the room
/// there is above the fields is its, and with less than this the panel scrolls.
const LIST_LEAST: f64 = 120.0;

/// The room between its fields: a caption stands nearer its own field than
/// the one above.
const FIELDS_GAP: f64 = 10.0;

/// Two places nearer than this are one.
const SAME: f64 = 1e-6;

/// **Every widget of the panel, by name**, for the holder to number.
#[must_use]
pub fn names() -> Vec<String> {
    NAMES.map(String::from).to_vec()
}

/// What the history calls what `verb` did.
#[must_use]
pub fn done(verb: &str) -> &'static str {
    match verb {
        SET_TEMPO => "set the tempo",
        REMOVE_TEMPO => "remove a tempo change",
        SET_METER => "set the meter",
        _ => "remove a meter change",
    }
}

/// **What a window is counted by**, as its structure says it.
#[derive(Debug, Clone)]
pub struct Counted {
    /// The tempo changes stated.
    pub tempo: Vec<Tempo>,
    /// The map they make, with the default where they state none.
    pub map: TempoMap,
    /// The meters stated: the beat each starts at, its beats and its unit.
    pub meters: Vec<(f64, u32, u32)>,
    /// Where the bars fall, in flat `beat length number` triples; none for
    /// bars of 4/4.
    pub bars: Vec<f64>,
    /// Whether the meters are this window's to write: a page's are not.
    pub metered: bool,
    /// Whether its ruler counts beats: a place typed is a bar then, and a time
    /// otherwise.
    pub in_beats: bool,
}

/// A change, by what it is of and where it stands.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Place {
    meter: bool,
    beat: f64,
}

/// A row of the list.
struct Row {
    place: Place,
    says: String,
    /// Whether the structure states it, or it is what stands with none.
    stated: bool,
}

/// **What a widget of the panel asks for**: a verb, at a beat.
#[derive(Debug, Clone, PartialEq)]
pub struct Said {
    /// One of [`VERBS`].
    pub verb: &'static str,
    /// What it is given.
    pub asked: Asked,
    /// Whether it is a field's value, whose run is one entry of the history.
    pub field: bool,
}

/// A tempo as the panel writes it: beats a minute, to a thousandth.
fn bpm(tempo: f64) -> f64 {
    (tempo * 60_000.0).round() / 1000.0
}

/// **What a hand on the ruler's changes comes to** ([`TempoPanel::on_ruler`]).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum OnRuler {
    /// Another change is chosen, and nothing asked of the structure; `opened`,
    /// the panel is shown on it, and was not.
    Chosen { opened: bool },
    /// The change was let go where it stood.
    Stays,
    /// A verb.
    Asked(Said),
}

impl Counted {
    /// What `multitrack` is counted by.
    #[must_use]
    pub fn of(multitrack: &clausters_document::multitrack::Multitrack, in_beats: bool) -> Self {
        use clausters_editing::multitrack as projection;
        Counted {
            tempo: multitrack.tempo.clone(),
            map: projection::tempo_map(multitrack),
            meters: multitrack
                .meter
                .iter()
                .map(|m| (m.at.0, m.beats, m.unit))
                .collect(),
            bars: projection::bars(multitrack),
            metered: true,
            in_beats,
        }
    }

    /// **The changes as the ruler is told them**, on an axis of `rate` samples
    /// a second: the axis' `changes`, flat `time label state ramp`, one for
    /// each row of the panel's list and in its order.
    #[must_use]
    pub fn changes(&self, rate: f64) -> Vec<Value> {
        let rows = self.rows();
        rows.iter()
            .flat_map(|row| {
                let Place { meter, beat } = row.place;
                let state = match (row.stated, beat > SAME && (!meter || self.metered)) {
                    (false, _) => "implied",
                    (true, true) => "moves",
                    (true, false) => "fixed",
                };
                let tempo = (!meter)
                    .then(|| self.tempo.iter().position(|t| t.at.0 == beat))
                    .flatten();
                let label = match tempo {
                    Some(i) => bpm(self.tempo[i].tempo).to_string(),
                    None if meter => row.says.clone(),
                    None => bpm(self.map.tempo_at(beat)).to_string(),
                };
                let ramp = tempo.filter(|i| self.tempo[*i].ramp).map_or(0, |i| {
                    let next = self.tempo.get(i + 1).map(|t| t.tempo);
                    next.map_or(0, |to| {
                        i32::from(to > self.tempo[i].tempo) - i32::from(to < self.tempo[i].tempo)
                    })
                });
                [
                    json!(self.map.secs_at(beat) * rate),
                    json!(label),
                    json!(state),
                    json!(ramp),
                ]
            })
            .collect()
    }

    fn in_force(&self, meter: bool, beat: f64) -> Option<usize> {
        if meter {
            self.meters.iter().rposition(|m| m.0 <= beat + SAME)
        } else {
            self.tempo.iter().rposition(|t| t.at.0 <= beat + SAME)
        }
    }

    /// The rows, in order: a tempo before a meter at one beat, and what the
    /// window counts by before the first change of each, which it states
    /// nowhere.
    fn rows(&self) -> Vec<Row> {
        let row = |meter, beat, says, stated| Row {
            place: Place { meter, beat },
            says,
            stated,
        };
        let tempo_says = |tempo: f64, ramp: bool| {
            let ramps = if ramp { ", ramp" } else { "" };
            format!("{} BPM{ramps}", bpm(tempo))
        };
        let mut rows = Vec::new();
        if self.in_force(false, 0.0).is_none() {
            let says = tempo_says(self.map.tempo_at(0.0), false);
            rows.push(row(false, 0.0, says, false));
        }
        for t in &self.tempo {
            let ramps = t.ramp && !self.is_last_tempo(t.at.0);
            rows.push(row(false, t.at.0, tempo_says(t.tempo, ramps), true));
        }
        if self.in_force(true, 0.0).is_none() {
            let (beats, unit) = DEFAULT_METER;
            rows.push(row(true, 0.0, format!("{beats}/{unit}"), false));
        }
        for (beat, beats, unit) in &self.meters {
            rows.push(row(true, *beat, format!("{beats}/{unit}"), true));
        }
        rows.sort_by(|a, b| {
            (a.place.beat.total_cmp(&b.place.beat)).then(a.place.meter.cmp(&b.place.meter))
        });
        rows
    }

    /// `beat` as the ruler writes it: with a fraction where it is inside a beat
    /// of its bar.
    fn written(&self, beat: f64) -> String {
        let runs = self.bars.as_chunks::<3>().0;
        let run = runs.iter().rfind(|run| run[0] <= beat + SAME);
        let into = run.map_or(beat, |run| (beat - run[0]).rem_euclid(run[1]));
        let whole = (into - into.round()).abs() < SAME;
        bar_beat(beat, 4.0, runs, if whole { 0 } else { 3 })
    }

    /// The runs of bars it counts by, `[start, length, number]`: those of the
    /// default meter where it states none.
    fn runs(&self) -> Vec<[f64; 3]> {
        let runs = self.bars.as_chunks::<3>().0;
        if runs.first().is_some_and(|run| run[0] <= SAME) {
            return runs.to_vec();
        }
        let (beats, unit) = DEFAULT_METER;
        let first = [0.0, bar_length(beats, unit), 1.0];
        std::iter::once(first).chain(runs.iter().copied()).collect()
    }

    /// The number of the bar that holds `beat`.
    fn bar_of(&self, beat: f64) -> f64 {
        let runs = self.runs();
        let run = runs.iter().rfind(|run| run[0] <= beat + SAME);
        let run = run.unwrap_or(&runs[0]);
        run[2] + ((beat - run[0]) / run[1] + SAME).floor().max(0.0)
    }

    /// Where the bar `number` starts.
    fn bar_at(&self, number: f64) -> f64 {
        let runs = self.runs();
        let run = runs.iter().rfind(|run| run[2] <= number + SAME);
        let run = run.unwrap_or(&runs[0]);
        run[0] + (number - run[2]).max(0.0) * run[1]
    }

    /// Whether no tempo comes after the one at `beat`: it has none to ramp to.
    fn is_last_tempo(&self, beat: f64) -> bool {
        self.tempo.iter().all(|t| t.at.0 <= beat + SAME)
    }
}

/// **The panel of one window**: whether it is shown, and which change its
/// fields are of.
#[derive(Debug, Clone, Default)]
pub struct TempoPanel {
    /// Whether it is shown.
    pub shown: bool,
    chosen: Option<Place>,
}

impl TempoPanel {
    /// The place among `rows` of the one chosen, the first where it is gone.
    fn chosen_row(&self, rows: &[Row]) -> usize {
        let Some(chosen) = self.chosen else {
            return 0;
        };
        rows.iter()
            .rposition(|r| r.place.meter == chosen.meter && r.place.beat <= chosen.beat + SAME)
            .unwrap_or(0)
    }

    /// Each widget's props, by its name: what it is composed and corrected
    /// with.
    fn props(&self, counted: &Counted) -> Vec<(&'static str, Value)> {
        let rows = counted.rows();
        let at = self.chosen_row(&rows);
        let Some(chosen) = rows.get(at) else {
            return Vec::new();
        };
        let place = chosen.place;
        let writes = !place.meter || counted.metered;
        let cells: Vec<Value> = rows
            .iter()
            .map(|r| json!({"cells": [counted.written(r.place.beat), r.says], "dim": !r.stated}))
            .collect();
        let tempo = counted
            .in_force(false, place.beat)
            .map(|i| counted.tempo[i].clone());
        let (beats, unit) = counted
            .in_force(true, place.beat)
            .map_or(DEFAULT_METER, |i| {
                (counted.meters[i].1, counted.meters[i].2)
            });
        let shown = tempo
            .as_ref()
            .map_or_else(|| counted.map.tempo_at(place.beat), |t| t.tempo);
        let last = counted.is_last_tempo(place.beat);
        let ramps = tempo.is_some_and(|t| t.ramp) && !last;
        let index = UNITS.iter().position(|u| *u == unit).unwrap_or(2);
        let moves = chosen.stated && writes && place.beat > SAME;
        vec![
            (LIST, json!({"rows": cells, "selected": [at]})),
            (ADD_METER, json!({"enabled": counted.metered})),
            (REMOVE, json!({"enabled": chosen.stated && writes})),
            (
                AT,
                json!({"value": counted.map.secs_at(place.beat), "enabled": moves}),
            ),
            (BPM, json!({"value": bpm(shown), "enabled": !place.meter})),
            (
                RAMP,
                json!({"value": u8::from(ramps), "enabled": !place.meter && !last}),
            ),
            (
                BEATS,
                json!({"value": beats, "enabled": place.meter && writes}),
            ),
            (
                UNIT,
                json!({"index": index, "enabled": place.meter && writes}),
            ),
        ]
    }

    /// **The panel**, hidden while it is not shown or where the holder
    /// numbered no list; its times are written by the widget `ruler`.
    #[must_use]
    pub(crate) fn panel(
        &self,
        ids: &Widgets<'_>,
        ruler: Option<i32>,
        counted: Option<&Counted>,
    ) -> Panel {
        let contents = counted
            .zip(ruler)
            .filter(|_| self.shown && ids.ids.contains_key(LIST))
            .map(|(counted, ruler)| self.contents(ids, ruler, counted));
        Panel::beside(PANEL, "Tempo and meter", Edge::Right, WIDTH).showing(contents)
    }

    fn contents(&self, ids: &Widgets<'_>, ruler: i32, counted: &Counted) -> Vec<Value> {
        let props = self.props(counted);
        let node = |name: &str, mut node: Value| {
            node["id"] = json!(ids.ids.get(name));
            let own = props.iter().find(|(of, _)| *of == name);
            if let (Some(node), Some((_, Value::Object(own)))) = (node.as_object_mut(), own) {
                node.extend(own.clone());
            }
            if let Some(parameter) = ids.parameter(name) {
                node["value"] = json!({ "param": parameter });
            }
            node
        };
        let (least, most) = BPM_RANGE;
        let list = node(
            LIST,
            json!({"type": "table", "name": LIST, "weight": 1, "min_h": LIST_LEAST,
                "columns": [{"title": "At", "w": 72.0}, "Change"]}),
        );
        let button = |name, label: &str, tip: &str| {
            node(name, json!({"type": "button", "label": label, "tip": tip}))
        };
        let buttons = crate::forms::buttons(&[
            button(ADD_TEMPO, "Tempo", "A tempo change at the position cursor"),
            button(
                ADD_METER,
                "Meter",
                "A meter change from the position cursor's bar on",
            ),
            button(REMOVE, "Remove", "Remove the change chosen"),
        ]);
        let number = |name, label: &str, min: f64, max: f64, step: f64, exact: bool| {
            node(
                name,
                json!({"type": "number", "stepper": true, "label": label,
                    "min": min, "max": max, "step": step, "exact": u8::from(exact)}),
            )
        };
        let fields = vec![
            buttons,
            node(
                AT,
                json!({"type": "number", "stepper": true, "label": "At", "ruler": ruler}),
            ),
            number(BPM, "Beats a minute", least, most, BPM_STEP, true),
            node(
                RAMP,
                json!({"type": "toggle", "label": "Ramp to the next tempo"}),
            ),
            number(BEATS, "Beats a bar", 1.0, f64::from(MOST_BEATS), 1.0, false),
            node(
                UNIT,
                json!({"type": "choice", "label": "Beat's note value",
                    "options": UNITS.map(|u| u.to_string())}),
            ),
        ];
        let foot = json!({"type": "layout", "flow": "col", "margin": 0,
            "gap": FIELDS_GAP, "children": fields});
        vec![list, foot]
    }

    /// **What the panel is corrected with** as the window counts now: none
    /// while it is hidden.
    #[must_use]
    pub(crate) fn corrections(
        &self,
        ids: &Widgets<'_>,
        counted: impl FnOnce() -> Counted,
    ) -> Vec<Correction> {
        if !self.shown || !ids.ids.contains_key(LIST) {
            return Vec::new();
        }
        let props = self.props(&counted());
        let worths = self.worths_of(ids, &props);
        props
            .into_iter()
            .filter_map(|(name, mut props)| {
                // a value a parameter says is said under its own id
                if let (Some(_), Some(own)) = (ids.parameter(name), props.as_object_mut()) {
                    own.remove("value");
                }
                let widget = i64::from(*ids.ids.get(name)?);
                Some(Correction { widget, props })
            })
            .chain(worths.iter().map(Worth::correction))
            .collect()
    }

    /// **What the parameters of its fields are worth**, for the window to
    /// declare: none while it is hidden.
    pub(crate) fn worths(
        &self,
        ids: &Widgets<'_>,
        counted: impl FnOnce() -> Counted,
    ) -> Vec<Worth> {
        if !self.shown || !ids.ids.contains_key(LIST) {
            return Vec::new();
        }
        self.worths_of(ids, &self.props(&counted()))
    }

    fn worths_of(&self, ids: &Widgets<'_>, props: &[(&'static str, Value)]) -> Vec<Worth> {
        let worth = |(name, props): &(&'static str, Value)| {
            Some(Worth {
                id: ids.parameter(name)?,
                value: props["value"].as_f64()?,
                reads: None,
                default: None,
            })
        };
        props.iter().filter_map(worth).collect()
    }

    /// **A widget of the panel, `name`, spoke**: `None` for one that is not
    /// its, `Some(None)` where nothing is asked of the structure. `cursor` is
    /// the position cursor, in beats.
    pub fn said(
        &mut self,
        name: &str,
        tag: &str,
        values: &[Value],
        counted: &Counted,
        cursor: f64,
    ) -> Option<Option<Said>> {
        let name = NAMES.into_iter().find(|n| *n == name)?;
        let rows = counted.rows();
        let place = rows.get(self.chosen_row(&rows))?.place;
        let here = Asked {
            beat: Some(place.beat),
            ..Asked::default()
        };
        let of = |tempo, meter| if place.meter { meter } else { tempo };
        let ask = |verb, asked| Said {
            verb,
            asked,
            field: false,
        };
        let value = crate::turn::spoken_number(tag, values);
        Some(match name {
            LIST => {
                let row = values
                    .iter()
                    .flat_map(|v| v.as_array().cloned().unwrap_or_else(|| vec![v.clone()]))
                    .find_map(|v| v.as_u64());
                if let ("select", Some(row)) = (tag, row) {
                    self.chosen = rows.get(row as usize).map(|r| r.place);
                }
                None
            }
            ADD_TEMPO | ADD_METER | REMOVE if !clicked(tag) => None,
            ADD_TEMPO | ADD_METER => {
                let meter = name == ADD_METER;
                self.chosen = Some(Place {
                    meter,
                    beat: cursor,
                });
                let asked = Asked {
                    beat: Some(cursor),
                    ..Asked::default()
                };
                Some(ask(if meter { SET_METER } else { SET_TEMPO }, asked))
            }
            REMOVE => Some(ask(of(REMOVE_TEMPO, REMOVE_METER), here)),
            _ => value.map(|value| {
                let count = value.round().max(0.0) as u32;
                let asked = match name {
                    AT => Asked {
                        to: Some(self.beat_at(value, counted, place)),
                        ..here
                    },
                    BPM => Asked {
                        tempo: Some(value / 60.0),
                        ..here
                    },
                    RAMP => Asked {
                        ramp: Some(value != 0.0),
                        ..here
                    },
                    BEATS => Asked {
                        beats: Some(count),
                        ..here
                    },
                    _ => Asked {
                        unit: UNITS.get(count as usize).copied(),
                        ..here
                    },
                };
                Said {
                    verb: of(SET_TEMPO, SET_METER),
                    asked,
                    field: NUMBERS.contains(&name),
                }
            }),
        })
    }

    /// **What a hand did to a change on the ruler**, an axis of `rate` samples a
    /// second: `None` for a report of anything else. One let go somewhere goes
    /// to the nearest line of the window's `grid` in beats, where it snaps to
    /// one, and a meter to the nearest bar.
    pub(crate) fn on_ruler(
        &mut self,
        tag: &str,
        values: &[Value],
        counted: &Counted,
        grid: Option<f64>,
        rate: f64,
    ) -> Option<OnRuler> {
        let verbs = [CARRIED, SELECT, EDIT, TAKE_AWAY];
        let tag = verbs.into_iter().find(|verb| *verb == tag)?;
        let rows = counted.rows();
        let row = values.first().and_then(Value::as_u64).map(|i| i as usize);
        let Some(place) = row.and_then(|i| rows.get(i)).map(|row| row.place) else {
            return Some(OnRuler::Stays);
        };
        self.chosen = Some(place);
        let ask = |verb, to| {
            OnRuler::Asked(Said {
                verb,
                asked: Asked {
                    beat: Some(place.beat),
                    to,
                    ..Asked::default()
                },
                field: false,
            })
        };
        let of = |tempo, meter| if place.meter { meter } else { tempo };
        Some(match tag {
            SELECT => OnRuler::Chosen { opened: false },
            EDIT => {
                let opened = !self.shown;
                self.shown = true;
                OnRuler::Chosen { opened }
            }
            TAKE_AWAY => ask(of(REMOVE_TEMPO, REMOVE_METER), None),
            _ => {
                let secs = values.get(1).and_then(Value::as_f64).unwrap_or(0.0) / rate.max(1.0);
                let lines = |step| {
                    let beat = Self::beat_there(secs, counted, place);
                    crate::grid::of(step, &counted.bars).snap(beat)
                };
                let to = if place.meter {
                    // a step no bar holds has the bars alone
                    lines(f64::MAX)
                } else {
                    lines(grid.unwrap_or(0.0))
                };
                if (to - place.beat).abs() < SAME {
                    OnRuler::Stays
                } else {
                    ask(of(SET_TEMPO, SET_METER), Some(to))
                }
            }
        })
    }

    /// **The beat the change at `place` is asked for by the field's `secs`**: the
    /// bar and beat typed, where the ruler counts them, which the field read
    /// through the map as it is; and otherwise the beat that is at that time
    /// once the change is there, since a tempo moved moves what a time is.
    fn beat_at(&self, secs: f64, counted: &Counted, place: Place) -> f64 {
        if counted.in_beats {
            return TempoMap::settle_beat(counted.map.beats_at(secs));
        }
        Self::beat_there(secs, counted, place)
    }

    /// The beat that is at `secs` once the change at `place` is there: a meter
    /// moves no beat.
    fn beat_there(secs: f64, counted: &Counted, place: Place) -> f64 {
        use clausters_document::multitrack::counted;
        let as_it_is = TempoMap::settle_beat(counted.map.beats_at(secs));
        if place.meter {
            return as_it_is;
        }
        // where the change would stand in time, put at `beat`
        let stands = |beat: f64| {
            let asked = Asked {
                to: Some(beat),
                ..Asked::default()
            };
            let moved = counted::with_tempo(&counted.tempo, place.beat, &asked).ok()?;
            Some(counted::map_of(&moved).secs_at(beat))
        };
        let (mut low, mut high) = (0.0, as_it_is.max(1.0));
        while stands(high).is_some_and(|at| at < secs) && high < 1e9 {
            high *= 2.0;
        }
        for _ in 0..64 {
            let middle = 0.5 * (low + high);
            match stands(middle) {
                Some(at) if at >= secs => high = middle,
                _ => low = middle,
            }
        }
        TempoMap::settle_beat(high)
    }

    /// **What was asked landed**: the change it wrote or moved is the one
    /// chosen, where it landed. A tempo is at the beat asked for; a meter
    /// starts the bar that held it, counted as `before` was, and that bar
    /// starts where `now` counts it.
    pub(crate) fn landed(&mut self, said: &Said, before: &Counted, now: &Counted) {
        let Some(place) = &mut self.chosen else {
            return;
        };
        if let Some(to) = said.asked.to {
            place.beat = to;
        }
        if place.meter && said.verb == SET_METER {
            place.beat = now.bar_at(before.bar_of(place.beat));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clausters_document::multitrack::counted::map_of;
    use clausters_document::timebase::Beat;

    fn counted(tempo: Vec<Tempo>, meters: Vec<(f64, u32, u32)>) -> Counted {
        Counted {
            map: map_of(&tempo),
            tempo,
            meters,
            bars: Vec::new(),
            metered: true,
            in_beats: false,
        }
    }

    fn ids() -> BTreeMap<String, i32> {
        names().into_iter().zip(20..).collect()
    }

    fn of<'a>(corrections: &'a [Correction], name: &str) -> &'a Value {
        let id = i64::from(ids()[name]);
        &corrections.iter().find(|c| c.widget == id).unwrap().props
    }

    /// **What stands where nothing is stated is listed, dimmed**, and its
    /// fields write the first change.
    #[test]
    fn a_window_that_states_nothing_lists_what_it_counts_by() {
        let mut panel = TempoPanel {
            shown: true,
            ..TempoPanel::default()
        };
        let none = counted(Vec::new(), Vec::new());
        let shown = panel.corrections(&Widgets::new(&ids(), |_| None), || none.clone());
        assert_eq!(
            of(&shown, LIST)["rows"],
            json!([{"cells": ["1:1", "60 BPM"], "dim": true},
                   {"cells": ["1:1", "4/4"], "dim": true}])
        );
        assert_eq!(of(&shown, REMOVE)["enabled"], false);
        let said = panel.said(BPM, "90", &[], &none, 3.0).unwrap().unwrap();
        assert_eq!((said.verb, said.field), (SET_TEMPO, true));
        assert_eq!((said.asked.beat, said.asked.tempo), (Some(0.0), Some(1.5)));
        assert!(
            panel
                .said(LIST, "select", &[json!(1)], &none, 3.0)
                .unwrap()
                .is_none()
        );
        let said = panel.said(BEATS, "3", &[], &none, 3.0).unwrap().unwrap();
        assert_eq!((said.verb, said.asked.beats), (SET_METER, Some(3)));
        assert!(panel.said("another", "1", &[], &none, 0.0).is_none());
    }

    /// **The ruler has the list's changes**, in its order, and a hand on one
    /// there asks what the panel's widgets ask: let go near a line of the grid
    /// it goes to it, and a meter to a bar.
    #[test]
    fn the_ruler_shows_the_changes_and_a_hand_moves_them() {
        let mut held = vec![Tempo::at(Beat(0.0), 2.0), Tempo::at(Beat(8.0), 1.0)];
        held[0].ramp = true;
        let mut counted = counted(held, vec![(8.0, 3, 4)]);
        counted.bars = vec![0.0, 4.0, 1.0, 8.0, 3.0, 3.0];
        let at = counted.map.secs_at(8.0) * 100.0;
        let told = json!([
            0.0, "120", "fixed", -1, 0.0, "4/4", "implied", 0, at, "60", "moves", 0, at, "3/4",
            "moves", 0
        ]);
        assert_eq!(Value::Array(counted.changes(100.0)), told);
        let mut panel = TempoPanel::default();
        let mut on = |tag: &str, values: Value, grid| {
            let values = values.as_array().unwrap().clone();
            panel.on_ruler(tag, &values, &counted, grid, 100.0)
        };
        assert_eq!(on("markers", json!([]), None), None, "not of the changes");
        assert_eq!(
            on("change_select", json!([2]), None),
            Some(OnRuler::Chosen { opened: false })
        );
        assert_eq!(
            on("change_edit", json!([3]), None),
            Some(OnRuler::Chosen { opened: true })
        );
        assert_eq!(on("change", json!([9, 0.0]), None), Some(OnRuler::Stays));
        assert_eq!(
            on("change", json!([3, at + 20.0]), None),
            Some(OnRuler::Stays)
        );
        let asks = |on: Option<OnRuler>| match on {
            Some(OnRuler::Asked(said)) => (said.verb, said.asked.beat, said.asked.to),
            other => panic!("{other:?}"),
        };
        let bar = asks(on("change", json!([3, at + 260.0]), None));
        assert_eq!(bar, (SET_METER, Some(8.0), Some(11.0)), "the next bar");
        assert_eq!(
            asks(on("change_remove", json!([2]), None)),
            (REMOVE_TEMPO, Some(8.0), None)
        );
        // the ramp goes on to where the change is let go: the beat there is
        // counted with it there, and it lands on the line
        let (verb, _, to) = asks(on("change", json!([2, at + 70.0]), Some(1.0)));
        assert_eq!((verb, to), (SET_TEMPO, Some(9.0)));
        assert_eq!(panel.chosen.unwrap().beat, 8.0);
    }

    /// The buttons write at the cursor and choose what they write, and a
    /// change moved is chosen where it went.
    #[test]
    fn a_change_is_added_at_the_cursor_and_moved_by_its_time() {
        let mut panel = TempoPanel {
            shown: true,
            ..TempoPanel::default()
        };
        let held = vec![Tempo::at(Beat(0.0), 2.0), Tempo::at(Beat(8.0), 4.0)];
        let counted = counted(held, vec![(4.0, 3, 4)]);
        let said = panel
            .said(ADD_TEMPO, "click", &[], &counted, 8.0)
            .unwrap()
            .unwrap();
        assert_eq!(said.asked.beat, Some(8.0));
        let shown = panel.corrections(&Widgets::new(&ids(), |_| None), || counted.clone());
        assert_eq!(of(&shown, LIST)["selected"], json!([3]));
        assert_eq!(of(&shown, BPM), &json!({"value": 240.0, "enabled": true}));
        assert_eq!(of(&shown, AT), &json!({"value": 4.0, "enabled": true}));
        // two seconds later, at the tempo before it
        let said = panel.said(AT, "6", &[], &counted, 0.0).unwrap().unwrap();
        assert_eq!(said.asked.to, Some(12.0));
        panel.landed(&said, &counted, &counted);
        assert_eq!(panel.chosen.unwrap().beat, 12.0);
        let said = panel
            .said(REMOVE, "click", &[], &counted, 0.0)
            .unwrap()
            .unwrap();
        assert_eq!(said.verb, REMOVE_TEMPO);
    }

    /// The seconds the field gives for `beat`, as the host reads a bar typed.
    fn typed(counted: &Counted, beat: f64) -> String {
        counted.map.secs_at(beat).to_string()
    }

    /// **A bar typed in a tempo's place is that bar**, whatever the tempo
    /// moved was doing to the time of it, a ramp before it or not.
    #[test]
    fn a_tempo_goes_to_the_bar_typed() {
        for ramp in [false, true] {
            let mut first = Tempo::at(Beat(0.0), 1.5);
            first.ramp = ramp;
            let mut counted = counted(vec![first, Tempo::at(Beat(8.0), 1.0)], Vec::new());
            counted.in_beats = true;
            let mut panel = TempoPanel {
                shown: true,
                chosen: Some(Place {
                    meter: false,
                    beat: 8.0,
                }),
            };
            let at = typed(&counted, 16.0);
            let said = panel.said(AT, &at, &[], &counted, 0.0).unwrap().unwrap();
            assert_eq!(said.asked.to, Some(16.0), "ramp {ramp}");
            // on a ruler of time, where it stands is the time typed
            counted.in_beats = false;
            let said = panel.said(AT, "9", &[], &counted, 0.0).unwrap().unwrap();
            let asked = Asked {
                to: said.asked.to,
                ..Asked::default()
            };
            use clausters_document::multitrack::counted::with_tempo;
            let moved = map_of(&with_tempo(&counted.tempo, 8.0, &asked).unwrap());
            let stands = moved.secs_at(said.asked.to.unwrap());
            assert!((stands - 9.0).abs() < 1e-6, "{stands}, ramp {ramp}");
        }
    }

    /// **A place is written inside its bar**: whole beats of it without a
    /// fraction, and what is between two with one.
    #[test]
    fn a_place_is_written_by_the_beats_of_its_bar() {
        let mut counted = counted(Vec::new(), vec![(0.0, 4, 4), (4.0, 7, 8)]);
        counted.bars = vec![0.0, 4.0, 1.0, 4.0, 3.5, 2.0];
        assert_eq!(counted.written(15.0), "5:1.500");
        assert_eq!(counted.written(7.5), "3:1");
        assert_eq!(counted.written(2.0), "1:3");
        assert_eq!(counted.bar_of(15.0), 5.0);
        assert_eq!(counted.bar_at(5.0), 14.5);
    }

    /// **The last tempo ramps to nothing**: its box is dimmed and its row
    /// says no ramp, whatever the structure kept of it.
    #[test]
    fn the_last_tempo_has_none_to_ramp_to() {
        let ramping = |beat: f64| {
            let mut tempo = Tempo::at(Beat(beat), 1.0);
            tempo.ramp = true;
            tempo
        };
        let counted = counted(vec![ramping(0.0), ramping(8.0)], Vec::new());
        let mut panel = TempoPanel {
            shown: true,
            ..TempoPanel::default()
        };
        for (beat, on) in [(0.0, true), (8.0, false)] {
            panel.chosen = Some(Place { meter: false, beat });
            let shown = panel.corrections(&Widgets::new(&ids(), |_| None), || counted.clone());
            let on = json!({"value": u8::from(on), "enabled": on});
            assert_eq!(of(&shown, RAMP), &on, "at {beat}");
            assert_eq!(
                of(&shown, LIST)["rows"][2]["cells"],
                json!(["3:1", "60 BPM"])
            );
        }
    }
}
