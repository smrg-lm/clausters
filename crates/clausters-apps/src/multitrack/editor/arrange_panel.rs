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

/// The verb that shows and hides the panel, View > Arrange.
pub const ARRANGE_PANEL_VERB: &str = "arrange_panel";

/// The prefix of the panel's widgets.
const PREFIX: &str = "arrange";
const SECTIONS: &str = "arrange:sections";
const COPY: &str = "arrange:copy";
const DELETE: &str = "arrange:delete";
const TO_CHAIN: &str = "arrange:to_chain";
const CHAIN: &str = "arrange:chain";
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

/// The height of a list's row, and its header's.
const ROW: f64 = 22.0;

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
           "h": (rows.len().max(2) as f64) * ROW + ROW + 10.0,
           "rows": rows, "selected": selected})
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
    /// moves it has the window composed again.
    #[must_use]
    pub(super) fn arrange_layout(&self) -> Option<String> {
        if !self.arrange_panel {
            return None;
        }
        let track = self.lanes_track();
        let m = self.multitrack();
        let lanes = track.and_then(|t| m.track(t)).map(|t| {
            let names: Vec<_> = t
                .take_lanes
                .iter()
                .map(|l| (&l.name, l.regions.len()))
                .collect();
            format!("{} {names:?}", t.active)
        });
        Some(format!(
            "{:?} {:?} {:?} {lanes:?} {:?}",
            m.sections,
            m.chain,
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
    pub(super) fn arrange_section(&self) -> Option<Value> {
        if !self.arrange_panel || !self.has_document() || !self.dialogs.ids.contains_key(SECTIONS) {
            return None;
        }
        // read before the multitrack is held, which each of them reads
        let track_id = self.lanes_track();
        let spans = self.range.is_some_and(|(s, e)| e > s);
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
                json!(["Section", {"title": "Start", "w": 56.0}, {"title": "End", "w": 56.0}]),
                section_rows,
                chosen.section,
            ),
            crate::forms::buttons(&[
                button(COPY, "Copy to cursor", has_section && self.cursor.is_some()),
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
                json!([{"title": "", "w": 28.0}, "Section"]),
                chain_rows,
                usize::MAX,
            ),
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
                json!(["Snapshot"]),
                snapshot_rows,
                chosen.snapshot,
            ),
            crate::forms::buttons(&[
                button(TAKE, "Take", true),
                button(RECALL, "Recall", has_snapshot),
                button(REMOVE, "Remove", has_snapshot),
            ]),
        ];
        let track = track_id.and_then(|t| m.track(t));
        let lane_rows: Vec<Value> = track
            .map(|t| {
                t.take_lanes
                    .iter()
                    .enumerate()
                    .map(|(i, lane)| {
                        json!([
                            if i == t.active { ">" } else { "" },
                            lane.name
                                .clone()
                                .unwrap_or_else(|| format!("Lane {}", i + 1)),
                            format!("{}", lane.regions.len())
                        ])
                    })
                    .collect()
            })
            .unwrap_or_default();
        let lanes_of = track.map_or(0, |t| t.take_lanes.len());
        let has_lane = chosen.lane < lanes_of;
        let other = track.is_some_and(|t| has_lane && chosen.lane != t.active);
        let takes = vec![
            table(
                id(LANES),
                "take lanes",
                json!([{"title": "", "w": 18.0}, "Lane", {"title": "Boxes", "w": 50.0}]),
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
        ];
        let takes_title = if track.is_some() {
            "Takes of the track held"
        } else {
            "Takes (hold a box)"
        };
        crate::panels::parted_section(
            "Arrange",
            vec![
                ("Sections", sections),
                ("Chain", chain),
                ("Snapshots", snapshots),
                (takes_title, takes),
            ],
        )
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
        let number = values
            .first()
            .and_then(Value::as_f64)
            .or_else(|| tag.parse::<f64>().ok());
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
            // a button's release does nothing
            _ if number.is_some_and(|n| n == 0.0) => {}
            _ => {
                let (verb, args) = self.arrange_call(&name)?;
                return Some(self.timeline_verb(verb, &[args], out));
            }
        }
        out.restructure = true;
        Some((None, Vec::new()))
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
