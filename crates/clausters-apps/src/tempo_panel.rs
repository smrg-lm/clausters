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
//! **A tempo is shown in beats a minute** and said, as everywhere else, in
//! beats a second.

use std::collections::BTreeMap;

use clausters_core::timing::counting::bar_beat;
use clausters_core::timing::tempomap::TempoMap;
use clausters_document::multitrack::Tempo;
use clausters_document::multitrack::counted::{Asked, DEFAULT_METER, MOST_BEATS};
use clausters_editing::conversation::Correction;
use serde_json::{Value, json};

use crate::panels::{Edge, Panel, clicked};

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
/// what its arrows move it by.
const BPM_RANGE: (f64, f64) = (1.0, 999.0);
const BPM_STEP: f64 = 0.1;

/// How wide the panel opens.
const WIDTH: f64 = 260.0;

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
pub fn label(verb: &str) -> &'static str {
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

impl Counted {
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
            rows.push(row(false, t.at.0, tempo_says(t.tempo, t.ramp), true));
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

    /// `beat` as the ruler writes it.
    fn written(&self, beat: f64) -> String {
        let runs = self.bars.as_chunks::<3>().0;
        let whole = (beat - beat.round()).abs() < SAME;
        bar_beat(beat, 4.0, runs, if whole { 0 } else { 3 })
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
        let ramps = tempo.is_some_and(|t| t.ramp);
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
                json!({"value": u8::from(ramps), "enabled": !place.meter}),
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
    pub fn panel(
        &self,
        ids: &BTreeMap<String, i32>,
        ruler: Option<i32>,
        counted: Option<&Counted>,
    ) -> Panel {
        let contents = counted
            .zip(ruler)
            .filter(|_| self.shown && ids.contains_key(LIST))
            .map(|(counted, ruler)| self.contents(ids, ruler, counted));
        Panel::beside(PANEL, "Tempo and meter", Edge::Right, WIDTH)
            .fixed()
            .showing(contents)
    }

    fn contents(&self, ids: &BTreeMap<String, i32>, ruler: i32, counted: &Counted) -> Vec<Value> {
        let props = self.props(counted);
        let node = |name: &str, mut node: Value| {
            node["id"] = json!(ids.get(name));
            let own = props.iter().find(|(of, _)| *of == name);
            if let (Some(node), Some((_, Value::Object(own)))) = (node.as_object_mut(), own) {
                node.extend(own.clone());
            }
            node
        };
        let (least, most) = BPM_RANGE;
        let list = node(
            LIST,
            json!({"type": "table", "name": LIST, "weight": 1,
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
        let number = |name, label: &str, min: f64, max: f64, step: f64| {
            node(
                name,
                json!({"type": "number", "stepper": true, "label": label,
                    "min": min, "max": max, "step": step}),
            )
        };
        let fields = vec![
            buttons,
            node(
                AT,
                json!({"type": "number", "stepper": true, "label": "At", "ruler": ruler}),
            ),
            number(BPM, "Beats a minute", least, most, BPM_STEP),
            node(
                RAMP,
                json!({"type": "toggle", "label": "Ramp to the next tempo"}),
            ),
            number(BEATS, "Beats a bar", 1.0, f64::from(MOST_BEATS), 1.0),
            node(
                UNIT,
                json!({"type": "choice", "label": "Beat's note value",
                    "options": UNITS.map(|u| u.to_string())}),
            ),
        ];
        let foot = json!({"type": "layout", "flow": "col", "margin": 4,
            "gap": FIELDS_GAP, "children": fields});
        vec![list, foot]
    }

    /// **What the panel is corrected with** as the window counts now: none
    /// while it is hidden.
    #[must_use]
    pub fn corrections(
        &self,
        ids: &BTreeMap<String, i32>,
        counted: impl FnOnce() -> Counted,
    ) -> Vec<Correction> {
        if !self.shown || !ids.contains_key(LIST) {
            return Vec::new();
        }
        self.props(&counted())
            .into_iter()
            .filter_map(|(name, props)| {
                let widget = i64::from(*ids.get(name)?);
                Some(Correction { widget, props })
            })
            .collect()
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
                    field: true,
                }
            }),
        })
    }

    /// The beat at `secs` for the change at `place`: a tempo's, as the
    /// timeline is without it, since what it changes comes after it.
    fn beat_at(&self, secs: f64, counted: &Counted, place: Place) -> f64 {
        use clausters_document::multitrack::counted;
        if place.meter {
            return counted.map.beats_at(secs);
        }
        let without = counted::without_tempo(&counted.tempo, place.beat);
        without.map_or_else(
            |_| counted.map.beats_at(secs),
            |tempo| counted::map_of(&tempo).beats_at(secs),
        )
    }

    /// **What was asked landed**: the change moved is the one chosen still.
    pub fn landed(&mut self, said: &Said) {
        if let (Some(to), Some(place)) = (said.asked.to, &mut self.chosen) {
            place.beat = to;
        }
    }

    /// The widgets whose values run into one entry, by their ids.
    pub fn fields<'a>(&self, ids: &'a BTreeMap<String, i32>) -> impl Iterator<Item = i32> + 'a {
        [AT, BPM, RAMP, BEATS, UNIT]
            .into_iter()
            .filter_map(|name| ids.get(name).copied())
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
        let shown = panel.corrections(&ids(), || none.clone());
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
        let shown = panel.corrections(&ids(), || counted.clone());
        assert_eq!(of(&shown, LIST)["selected"], json!([3]));
        assert_eq!(of(&shown, BPM), &json!({"value": 240.0, "enabled": true}));
        assert_eq!(of(&shown, AT), &json!({"value": 4.0, "enabled": true}));
        // two seconds later, at the tempo before it
        let said = panel.said(AT, "6", &[], &counted, 0.0).unwrap().unwrap();
        assert_eq!(said.asked.to, Some(12.0));
        panel.landed(&said);
        assert_eq!(panel.chosen.unwrap().beat, 12.0);
        let said = panel
            .said(REMOVE, "click", &[], &counted, 0.0)
            .unwrap()
            .unwrap();
        assert_eq!(said.verb, REMOVE_TEMPO);
    }
}
