//! **The multitrack's arrangement, in its window**: a panel right of the
//! tracks (View > Arrange) listing the sections and the chain, the mix
//! snapshots, and the take lanes of the track held, each list with the
//! buttons that act on the row chosen in it.
//!
//! Every button is a timeline verb ([`super::timeline_verbs`]) named with
//! the row chosen, the same call a script makes, so a hand's act and a
//! script's are one edit of the same shape. Which row each list has chosen
//! is the window's and enters no history.

use super::*;
use clausters_document::NodeId;

/// The arrangement's panel, View > Arrange.
pub const ARRANGE_PANEL: &str = "arrange";

/// Whether the transport plays the chain, Track > Sections > Play the chain.
pub const PLAY_CHAIN_VERB: &str = "play_chain";

/// The prefix of the panel's widgets.
const PREFIX: &str = "arrange";
const SECTIONS: &str = "arrange:sections";
const COPY: &str = "arrange:copy";
const DELETE: &str = "arrange:delete";
const TO_CHAIN: &str = "arrange:to_chain";
const CHAIN: &str = "arrange:chain";
const PLAY_CHAIN: &str = "arrange:play_chain";
const CLEAR_CHAIN: &str = "arrange:clear_chain";
const FLATTEN: &str = "arrange:flatten";
const SNAPSHOTS: &str = "arrange:snapshots";
const TAKE: &str = "arrange:take";
const RECALL: &str = "arrange:recall";
const REMOVE: &str = "arrange:remove";
const LANES: &str = "arrange:lanes";
const PLAY_LANE: &str = "arrange:play_lane";
const PROMOTE: &str = "arrange:promote";
const EXPLODE: &str = "arrange:explode";
const CROP: &str = "arrange:crop";

const NAMES: &[&str] = &[
    SECTIONS,
    COPY,
    DELETE,
    TO_CHAIN,
    CHAIN,
    PLAY_CHAIN,
    CLEAR_CHAIN,
    FLATTEN,
    SNAPSHOTS,
    TAKE,
    RECALL,
    REMOVE,
    LANES,
    PLAY_LANE,
    PROMOTE,
    EXPLODE,
    CROP,
];

/// **Every widget of the panel, by name**, for the holder to number with
/// its dialogs.
#[must_use]
pub fn arrange_names() -> Vec<String> {
    NAMES.iter().map(ToString::to_string).collect()
}

/// **Which row each list has chosen**: the window's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Chosen {
    section: usize,
    snapshot: usize,
    lane: usize,
}

/// A table of `rows` under `columns`, `chosen` marked.
fn table(id: Option<&i32>, name: &str, columns: Value, rows: Vec<Value>, chosen: usize) -> Value {
    let selected: Vec<usize> = (chosen < rows.len())
        .then_some(chosen)
        .into_iter()
        .collect();
    json!({"type": "table", "id": id, "name": name, "columns": columns,
           "fit": true, "lines": 2, "rows": rows, "selected": selected})
}

fn seconds(at: f64) -> String {
    format!("{at:.2}")
}

impl MultitrackEditor {
    /// Whether the panel is shown.
    #[must_use]
    pub fn arrange_panel(&self) -> bool {
        self.arrange_panel
    }

    /// **What the panel's rows depend on**, when it is shown: an edit that
    /// moves it has the window composed again. The take lanes follow the track
    /// held, so they are corrected ([`Self::lanes_corrections`]).
    #[must_use]
    pub(super) fn arrange_layout(&self) -> Option<String> {
        if !self.arrange_panel {
            return None;
        }
        let m = self.multitrack();
        Some(format!(
            "{:?} {:?} {:?} {:?} {:?}",
            m.sections,
            m.chain,
            self.plays_chain,
            m.snapshots.iter().map(|s| &s.name).collect::<Vec<_>>(),
            self.arrange
        ))
    }

    /// **The track whose take lanes the panel lists**: the first held.
    pub(super) fn lanes_track(&self) -> Option<NodeId> {
        self.held_tracks().first().copied()
    }

    /// **The panel's section**, or `None` when it is hidden or the holder
    /// numbered none of its widgets.
    pub(super) fn arrange_contents(&self) -> Option<Vec<Value>> {
        if !self.arrange_panel || !self.has_document() || !self.dialogs.ids.contains_key(SECTIONS) {
            return None;
        }
        // read before the multitrack is held, which each of them reads
        let takes = self.takes_of_held();
        let ids = &self.dialogs.ids;
        let id = |name: &str| ids.get(name);
        let m = self.multitrack();
        let chosen = self.arrange;
        let button = |name: &str, label: &str, enabled: bool| json!({"type": "button", "id": id(name), "label": label, "enabled": enabled});
        let section_rows: Vec<Value> = m
            .sections
            .iter()
            .map(|s| {
                json!([
                    s.name.clone().unwrap_or_default(),
                    seconds(s.span.start.0),
                    seconds(s.span.end.0)
                ])
            })
            .collect();
        let has_section = chosen.section < m.sections.len();
        let sections = vec![
            table(
                id(SECTIONS),
                "sections",
                json!(["Section", {"title": "Start", "w": "fit"}, {"title": "End", "w": "fit"}]),
                section_rows,
                chosen.section,
            ),
            crate::forms::buttons(&[
                button(COPY, "Copy to cursor", has_section),
                button(DELETE, "Delete", has_section),
                button(TO_CHAIN, "Add to chain", has_section),
            ]),
        ];
        let name_of = |id: NodeId| {
            m.sections
                .iter()
                .find(|s| s.id == id)
                .and_then(|s| s.name.clone())
                .unwrap_or_else(|| format!("{}", id.0))
        };
        let chain_rows: Vec<Value> = m
            .chain
            .iter()
            .enumerate()
            .map(|(i, s)| json!([format!("{}", i + 1), name_of(*s)]))
            .collect();
        let chain = vec![
            table(
                id(CHAIN),
                "chain",
                json!([{"title": "", "w": "fit"}, "Section"]),
                chain_rows,
                usize::MAX,
            ),
            json!({"type": "toggle", "id": id(PLAY_CHAIN), "label": "Play the chain",
                   "value": u8::from(self.plays_chain),
                   "enabled": self.plays_chain || !m.chain.is_empty()}),
            crate::forms::buttons(&[
                button(CLEAR_CHAIN, "Clear", !m.chain.is_empty()),
                button(FLATTEN, "Flatten", !m.chain.is_empty()),
            ]),
        ];
        let snapshot_rows: Vec<Value> = m
            .snapshots
            .iter()
            .map(|s| json!([s.name.clone().unwrap_or_default()]))
            .collect();
        let has_snapshot = chosen.snapshot < m.snapshots.len();
        let snapshots = vec![
            table(
                id(SNAPSHOTS),
                "snapshots",
                json!([]),
                snapshot_rows,
                chosen.snapshot,
            ),
            crate::forms::buttons(&[
                button(TAKE, "Take", true),
                button(RECALL, "Recall", has_snapshot),
                button(REMOVE, "Remove", has_snapshot),
            ]),
        ];
        crate::panels::parted(vec![
            ("Sections", sections),
            ("Chain", chain),
            ("Snapshots", snapshots),
            ("Takes of the track held", takes),
        ])
    }

    /// **The take lanes of the track held**, and what is done to the one
    /// chosen: the panel's part that follows the hand.
    fn takes_of_held(&self) -> Vec<Value> {
        // read before the multitrack is held, which it reads
        let track_id = self.lanes_track();
        let spans = self.range.is_some_and(|(s, e)| e > s);
        let id = |name: &str| self.dialogs.ids.get(name);
        let button = |name: &str, label: &str, enabled: bool| json!({"type": "button", "id": id(name), "label": label, "enabled": enabled});
        let m = self.multitrack();
        let chosen = self.arrange;
        let track = track_id.and_then(|t| m.track(t));
        let lane_rows: Vec<Value> = track
            .map(|t| {
                t.take_lanes
                    .iter()
                    .enumerate()
                    .map(|(i, lane)| {
                        json!([
                            if i == t.active { ">" } else { "" },
                            clausters_document::multitrack::picture::lane_label(t, i),
                            format!("{}", lane.regions.len())
                        ])
                    })
                    .collect()
            })
            .unwrap_or_default();
        let lanes_of = track.map_or(0, |t| t.take_lanes.len());
        let has_lane = chosen.lane < lanes_of;
        let other = track.is_some_and(|t| has_lane && chosen.lane != t.active);
        vec![
            table(
                id(LANES),
                "take lanes",
                json!([{"title": "", "w": "fit"}, "Lane", {"title": "Boxes", "w": "fit"}]),
                lane_rows,
                chosen.lane,
            ),
            crate::forms::buttons(&[
                button(PLAY_LANE, "Play", other),
                button(PROMOTE, "Promote", other && spans),
            ]),
            crate::forms::buttons(&[
                button(EXPLODE, "Explode", lanes_of > 1),
                button(CROP, "Crop to comp", lanes_of > 1),
            ]),
        ]
    }

    /// **The take lanes told to the panel**, while it is shown: other lanes
    /// where another track is held, and the rows an edit changed.
    pub(super) fn lanes_corrections(&self) -> Vec<Correction> {
        if !self.arrange_panel || !self.has_document() || !self.dialogs.ids.contains_key(SECTIONS) {
            return Vec::new();
        }
        let parts = self.takes_of_held();
        let mut said = Vec::new();
        for part in &parts {
            let inside = part["children"].as_array().map(Vec::as_slice);
            for widget in inside.unwrap_or(std::slice::from_ref(part)) {
                let Some(id) = widget["id"].as_i64() else {
                    continue;
                };
                let mut props = serde_json::Map::new();
                for key in ["rows", "selected", "enabled"] {
                    if let Some(value) = widget.get(key) {
                        props.insert(key.into(), value.clone());
                    }
                }
                said.push(Correction {
                    widget: id,
                    props: Value::Object(props),
                });
            }
        }
        said
    }

    /// **A widget of the panel spoke**: `None` for a widget that is not the
    /// panel's.
    pub(super) fn arrange_event(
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
        let row = || {
            values
                .iter()
                .flat_map(|v| v.as_array().cloned().unwrap_or_else(|| vec![v.clone()]))
                .find_map(|v| v.as_u64())
                .map(|i| i as usize)
        };
        let chosen = |list: &mut usize, at: Option<usize>| {
            if let Some(at) = at {
                *list = at;
            }
        };
        match name.as_str() {
            SECTIONS => chosen(&mut self.arrange.section, row()),
            SNAPSHOTS => chosen(&mut self.arrange.snapshot, row()),
            LANES => chosen(&mut self.arrange.lane, row()),
            CHAIN => {}
            PLAY_CHAIN => return Some((self.turn_chain(out), Vec::new())),
            // **a button acts on its click**, and on none of its other reports
            _ if !crate::panels::clicked(tag) => return Some((None, Vec::new())),
            _ => {
                let (verb, args) = self.arrange_call(&name)?;
                return Some(self.timeline_verb(verb, &[args], out));
            }
        }
        out.restructure = true;
        Some((None, Vec::new()))
    }

    /// Whether a pass over no selection plays the chain of sections.
    #[must_use]
    pub fn plays_chain(&self) -> bool {
        self.plays_chain
    }

    /// **The transport plays the chain, or the timeline again**: the
    /// window's switch, no edit, which its holder's playback follows. Refused
    /// while there is no chain to play.
    pub(super) fn turn_chain(&mut self, out: &mut Outcome) -> Option<String> {
        if !self.plays_chain && self.multitrack().chain.is_empty() {
            return Some("the chain is empty: add sections to it".into());
        }
        self.plays_chain = !self.plays_chain;
        out.restructure = true;
        None
    }

    /// **The timeline verb a button is**, with the row chosen named.
    fn arrange_call(&self, name: &str) -> Option<(&'static str, Value)> {
        let track = self.lanes_track();
        let m = self.multitrack();
        let chosen = self.arrange;
        let section = || m.sections.get(chosen.section).map(|s| s.id.0);
        let snapshot = || m.snapshots.get(chosen.snapshot).map(|s| s.id.0);
        let lane = || {
            track
                .and_then(|t| m.track(t))
                .and_then(|t| t.take_lanes.get(chosen.lane))
                .map(|l| l.id.0)
        };
        Some(match name {
            COPY => ("copy_section", json!({"section": section()?})),
            DELETE => ("delete_section", json!({"section": section()?})),
            TO_CHAIN => {
                let mut chain: Vec<u64> = m.chain.iter().map(|s| s.0).collect();
                chain.push(section()?);
                ("set_chain", json!({ "chain": chain }))
            }
            CLEAR_CHAIN => ("set_chain", json!({"chain": []})),
            FLATTEN => ("flatten_chain", json!({})),
            TAKE => ("take_snapshot", json!({})),
            RECALL => ("recall_snapshot", json!({"snapshot": snapshot()?})),
            REMOVE => ("remove_snapshot", json!({"snapshot": snapshot()?})),
            PLAY_LANE => ("play_lane", json!({"lane": lane()?})),
            PROMOTE => ("promote", json!({"lane": lane()?})),
            EXPLODE => ("explode_lanes", json!({"track": track?.0})),
            CROP => ("crop_to_comp", json!({"tracks": [track?.0]})),
            _ => return None,
        })
    }
}
