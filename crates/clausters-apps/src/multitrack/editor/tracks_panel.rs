//! **The multitrack's tracks, listed** (View > Tracks): every track as a
//! row, under the folder that holds it, with its color, its name, what kind
//! it is and whether it is shown. It is the index of a long multitrack: a row
//! chosen holds its track by its header and brings it into view, a row
//! dragged goes where it is let go, and its check hides the track or shows it.
//!
//! **Hiding is the document's** ([`Track::hidden`]): an edit, saved with the
//! multitrack, which takes the track's row and its strip away, and those of
//! what it holds, in every window over it. The track sounds as it did, and
//! its row here stays, dimmed. Which folders are open in the list is the
//! window's own, and not the stack's folds: a folder folded there is still
//! read here.

use super::*;
use crate::panels::{Edge, Panel};
use clausters_document::multitrack::{Track, picture, routing};
use clausters_document::{MultitrackIntent, NodeId};

/// The list of the tracks, View > Tracks.
pub const TRACKS_PANEL: &str = "tracks";
/// The verb that holds tracks by their headers and brings them into view.
pub const HOLD_TRACKS_VERB: &str = "hold_tracks";
/// The verb that puts tracks before another, in the folder it is in.
pub const MOVE_TRACKS_VERB: &str = "move_tracks";
/// The verb that hides tracks, or shows them.
pub const HIDE_TRACKS_VERB: &str = "hide_tracks";
/// The verb that shows every track hidden.
pub const SHOW_EVERY_TRACK_VERB: &str = "show_every_track";

/// What the list is numbered by.
const LIST: &str = "track_list";
/// What its button is numbered by.
const SHOW_EVERY: &str = "track_list:show_every";
/// The kind of carry its rows are.
const CARRY: &str = "tracks";
/// The room around its button, which the list keeps inside its own edge.
const FOOT: &str = "gap";
/// **Every widget of the panel, by name**, for the holder to number.
#[must_use]
pub fn tracks_panel_names() -> Vec<String> {
    vec![LIST.into(), SHOW_EVERY.into()]
}

impl MultitrackEditor {
    /// **The panel**, hidden while it is not shown or where the holder
    /// numbered no list.
    pub(super) fn tracks_panel_of(&self) -> Panel {
        let ids = &self.dialogs.ids;
        let shown = self.tracks_panel && self.has_document() && ids.contains_key(LIST);
        Panel::beside(TRACKS_PANEL, "Tracks", Edge::Left, crate::panels::WIDTH)
            .fixed()
            .showing(shown.then(|| {
                let mut list = json!({"type": "table", "id": ids.get(LIST), "name": LIST,
                    "weight": 1, "multiple": true, "drops": CARRY,
                    "columns": ["Track", {"title": "Kind", "w": "fit"}]});
                merged(&mut list, self.tracks_listed());
                let button = json!({"type": "button", "id": ids.get(SHOW_EVERY),
                    "label": "Show every track", "enabled": self.any_track_hidden()});
                let mut foot = crate::forms::buttons(&[button]);
                foot["margin"] = json!(FOOT);
                vec![list, foot]
            }))
    }

    /// Whether a track of the multitrack is hidden.
    pub(super) fn any_track_hidden(&self) -> bool {
        self.multitrack().tracks.iter().any(|t| t.hidden)
    }

    /// **What the list shows**: its rows, those of the tracks held by their
    /// headers chosen, and what a drag of each carries.
    fn tracks_listed(&self) -> Value {
        let vcas = self.vca_tracks();
        let multitrack = self.multitrack();
        let away = routing::out_of_sight(&multitrack);
        let depth = |track: NodeId| {
            let mut at = track;
            // a folder that holds itself, however far round, ends the climb
            (0..multitrack.tracks.len())
                .take_while(|_| match routing::folder_of(&multitrack, at) {
                    Some(folder) => {
                        at = folder.id;
                        true
                    }
                    None => false,
                })
                .count()
        };
        let row = |track: &Track| {
            let kind = if vcas.contains(&track.id) {
                "VCA"
            } else if !track.is_folder() && track.feed.bus().is_some() {
                "Bus"
            } else {
                picture::kind_name(track)
            };
            let mut row = json!({"cells": [picture::label(track), kind],
                "depth": depth(track.id), "check": !track.hidden,
                "dim": away.contains(&track.id)});
            if !track.children.is_empty() {
                row["open"] = json!(!self.tracks_shut.contains(&track.id));
            }
            if let Some(color) = &track.color {
                row["color"] = json!(color);
            }
            row
        };
        let tracks = &multitrack.tracks;
        let rows: Vec<Value> = tracks.iter().map(row).collect();
        let items: Vec<u64> = tracks.iter().map(|t| t.id.0).collect();
        json!({"rows": rows, "selected": self.tracks_chosen(tracks),
               "carry": {"kind": CARRY, "items": items}})
    }

    /// The rows of the tracks held by their headers.
    fn tracks_chosen(&self, tracks: &[Track]) -> Vec<usize> {
        let held = |(_, t): &(usize, &Track)| self.held_by_header.contains(&t.id);
        let rows = tracks.iter().enumerate().filter(held);
        rows.map(|(row, _)| row).collect()
    }

    /// **What the list is corrected with**, when what it shows moved.
    #[must_use]
    pub(super) fn tracks_corrections(&self) -> Vec<Correction> {
        if !self.tracks_panel || !self.has_document() {
            return Vec::new();
        }
        let of = |name: &str, props: Value| {
            let widget = i64::from(*self.dialogs.ids.get(name)?);
            Some(Correction { widget, props })
        };
        let every = json!({"enabled": self.any_track_hidden()});
        [of(LIST, self.tracks_listed()), of(SHOW_EVERY, every)]
            .into_iter()
            .flatten()
            .collect()
    }

    /// The list told which tracks are held, and nothing else of it.
    pub(super) fn tracks_choice(&self) -> Option<Correction> {
        let list = self.dialogs.ids.get(LIST).filter(|_| self.tracks_panel)?;
        let selected = self.tracks_chosen(&self.multitrack().tracks);
        Some(Correction {
            widget: i64::from(*list),
            props: json!({ "selected": selected }),
        })
    }

    /// **A widget of the panel spoke**: `None` for one that is not its.
    pub(super) fn tracks_event(
        &mut self,
        widget: i64,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> Option<(Option<String>, Vec<Correction>)> {
        let name = self.dialogs.name(widget)?;
        if name == SHOW_EVERY {
            return Some(if crate::panels::clicked(tag) {
                self.show_every_track(out)
            } else {
                (None, Vec::new())
            });
        }
        if name != LIST {
            return None;
        }
        let ids: Vec<NodeId> = self.multitrack().tracks.iter().map(|t| t.id).collect();
        let numbers: Vec<usize> = values
            .iter()
            .flat_map(|v| v.as_array().cloned().unwrap_or_else(|| vec![v.clone()]))
            .filter_map(|v| v.as_u64())
            .map(|n| n as usize)
            .collect();
        let at = |row: Option<&usize>| row.and_then(|row| ids.get(*row)).copied();
        let on = numbers.get(1) == Some(&1);
        Some(match (tag, at(numbers.first())) {
            ("select", _) => {
                let chosen = numbers.iter().filter_map(|row| at(Some(row))).collect();
                (None, self.hold_tracks(chosen))
            }
            ("open", Some(folder)) => {
                if on {
                    self.tracks_shut.remove(&folder);
                } else {
                    self.tracks_shut.insert(folder);
                }
                (None, Vec::new())
            }
            // the check of a row among those chosen is every one's
            ("check", Some(track)) => {
                let tracks = if self.held_by_header.contains(&track) {
                    self.held_by_header.clone()
                } else {
                    vec![track]
                };
                self.hide_tracks(&tracks, Some(!on), out)
            }
            ("dropped", _) => {
                let read = |i: usize| -> Value {
                    let said = values.get(i).map(crate::turn::text).unwrap_or_default();
                    serde_json::from_str(&said).unwrap_or(Value::Null)
                };
                let carried: Vec<u64> = serde_json::from_value(read(1)).unwrap_or_default();
                let carried: Vec<NodeId> = carried.into_iter().map(NodeId).collect();
                let row = read(2)["row"].as_u64().map(|row| row as usize);
                self.move_tracks(&carried, at(row.as_ref()), out)
            }
            _ => (None, Vec::new()),
        })
    }

    /// **`tracks` held by their headers and brought into view**, the boxes
    /// held let go and the folders folded over them unfolded. No edit.
    pub(super) fn hold_tracks(&mut self, tracks: Vec<NodeId>) -> Vec<Correction> {
        let over: Vec<NodeId> = {
            let multitrack = self.multitrack();
            self.folded
                .iter()
                .copied()
                .filter(|folder| {
                    let held = routing::descendants(&multitrack, *folder);
                    tracks.iter().any(|t| held.contains(t))
                })
                .collect()
        };
        let mut corrections = self.hold_boxes(Vec::new());
        self.held_by_header = tracks;
        self.curves_held.clear();
        for folder in &over {
            self.folded.remove(folder);
        }
        if let Some(widget) = self.widget.map(i64::from) {
            let names: Vec<String> = self
                .held_by_header
                .iter()
                .map(|id| id.0.to_string())
                .collect();
            if !over.is_empty() {
                corrections.push(Correction {
                    widget,
                    props: json!({"folded": self.folded_names()}),
                });
            }
            corrections.push(Correction {
                widget,
                props: json!({ "held_tracks": names }),
            });
            corrections.push(Correction {
                widget,
                props: json!({ "reveal": names }),
            });
        }
        corrections.extend(self.comment_follows());
        corrections.extend(self.tracks_choice());
        corrections.extend(self.lanes_corrections());
        corrections
    }

    /// **`tracks` hidden, or shown** (`hidden`; hidden where any of them is
    /// shown when it is `None`). One edit.
    pub(super) fn hide_tracks(
        &mut self,
        tracks: &[NodeId],
        hidden: Option<bool>,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        if tracks.is_empty() {
            return (Some("no track is held".into()), Vec::new());
        }
        let mut rows = self.multitrack().tracks.clone();
        // **a group goes with what it holds**, which is drawn under it
        let within: Vec<NodeId> = {
            let multitrack = self.multitrack();
            let inside = |id: &NodeId| routing::descendants(&multitrack, *id);
            tracks.iter().flat_map(inside).collect()
        };
        let named = |t: &Track| tracks.contains(&t.id) || within.contains(&t.id);
        if !rows.iter().any(named) {
            return (Some("no such track".into()), Vec::new());
        }
        let hidden = hidden.unwrap_or_else(|| rows.iter().any(|t| named(t) && !t.hidden));
        for track in rows.iter_mut().filter(|t| named(t)) {
            track.hidden = hidden;
        }
        let label = if hidden { "hide tracks" } else { "show tracks" };
        self.tracks_edited(rows, label, out)
    }

    /// **Every track shown**. One edit.
    pub(super) fn show_every_track(
        &mut self,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let mut rows = self.multitrack().tracks.clone();
        for track in &mut rows {
            track.hidden = false;
        }
        self.tracks_edited(rows, "show every track", out)
    }

    /// **`tracks` put before `before`**, in the folder it is in, or after
    /// every other and in none ([`routing::move_before`]). One edit.
    pub(super) fn move_tracks(
        &mut self,
        tracks: &[NodeId],
        before: Option<NodeId>,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        if tracks.is_empty() {
            return (Some("no track is held".into()), Vec::new());
        }
        let mut rows = self.multitrack().tracks.clone();
        match routing::move_before(&mut rows, tracks, before) {
            Ok(()) => {
                let moved = MultitrackIntent::SetTracks { tracks: rows };
                let label = projection::named(&self.multitrack(), std::slice::from_ref(&moved));
                let MultitrackIntent::SetTracks { tracks } = moved else {
                    unreachable!("the rows it was given");
                };
                self.tracks_edited(tracks, &label, out)
            }
            Err(why) => (Some(why), Vec::new()),
        }
    }

    /// The rows as `tracks`, an edit called `label` where they differ.
    fn tracks_edited(
        &mut self,
        tracks: Vec<Track>,
        label: &str,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        if tracks == self.multitrack().tracks {
            return (None, Vec::new());
        }
        match serde_json::to_value(MultitrackIntent::SetTracks { tracks }) {
            Ok(payload) => self.mixed(vec![payload], label, out),
            Err(why) => (Some(why.to_string()), Vec::new()),
        }
    }
}

/// `props` written over those of `node`.
fn merged(node: &mut Value, props: Value) {
    if let (Some(node), Value::Object(props)) = (node.as_object_mut(), props) {
        node.extend(props);
    }
}
