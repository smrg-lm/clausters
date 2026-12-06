//! The **presentation**: what a window shows of a multitrack, beside the multitrack and
//! never inside it.
//!
//! A [`MultitrackView`] is one window's picture of one [`Multitrack`]: where it is
//! looking, how far it is zoomed, what the hand is holding, how tall each track
//! is drawn. None of that is what the multitrack *is* -- the four-layer rule, and this
//! project has said three times that a selection and a zoom are each window's
//! and never the multitrack's -- and all of it is state a person loses on a
//! reopen unless something writes it down.
//!
//! # Parallel to the model, never a field on it
//!
//! A view object sits **beside** each model object rather than being its
//! child, with presentation on one side and functional data on the other,
//! both readable and writable by a script. So a [`TrackView`] is looked up by
//! the track's id rather than held by the track, and a [`Multitrack`] round
//! trips byte for byte whether or not a view of it exists.
//!
//! Two things follow, and both are the point:
//!
//! - **The model stays clean.** A reader that wants the multitrack reads the multitrack.
//!   Nothing in this module can make a track sound different, and nothing here
//!   is ever consulted by an edit.
//! - **Screen state stops being an anonymous blob.** It was reachable only from
//!   inside the host, so it could not be saved, restored, set from a script or
//!   named in a bug report. Now it is a value with fields.
//!
//! # There is more than one of them
//!
//! A multitrack drawn in two windows has two views, and they disagree on purpose --
//! that is what a second window is *for*: one track may be a column of slots
//! in one picture and a timeline of clips in another, so a multitrack holds a list.
//! A format that could carry only one would push the second back to being
//! anonymous, which is the thing this module exists to stop.
//!
//! # What survives, and what goes
//!
//! A view entry for an object the multitrack no longer holds is **dropped**
//! ([`MultitrackView::prune`]), and that is the same rule the client's screen-state tables
//! were fixed to obey: state goes when the thing goes. Keeping it is worse than
//! losing it -- a zoom that survives onto a take lane which is not the same take lane is a
//! defect that looks like a feature.
//!
//! # Where a file may carry one, and where nothing may
//!
//! A multitrack's file may hold views
//! ([`super::file::MultitrackFile::views`]), because reopening a
//! multitrack into the window it was left in is what every program in the
//! field does. Nothing here ever reaches the **document** or the **history**:
//! a view is not edited through an intent, an undo never puts a scroll back,
//! and a [`clausters_document::Log`] that recorded a zoom would make the
//! person's own last edit two steps away.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use clausters_document::NodeId;
use clausters_document::multitrack::{Extra, Multitrack, Span};
use clausters_document::timebase::Beat;

/// One window's picture of one multitrack.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MultitrackView {
    /// What the window is called, when a person named it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The stretch of the timeline on screen -- the zoom and the horizontal
    /// scroll, which are one fact and not two. `None` shows the whole multitrack.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible: Option<Span>,
    /// How far down the tracks the window is scrolled, in its own units. Not a
    /// beat and not a track index: what a vertical scroll is measured in is the
    /// window's business, and this carries it without reading it.
    #[serde(default, skip_serializing_if = "clausters_document::value::omit_zero")]
    pub scroll: f64,
    /// The grid this window snaps to, in beats. Zero snaps nothing.
    ///
    /// A **musical** grid over a multitrack placed in seconds: the window takes
    /// it through the multitrack's tempo map to the seconds an edit snaps to,
    /// so it is the ruler's configuration and not a unit of the placement.
    ///
    /// It is here rather than in the multitrack because two windows over one multitrack
    /// may snap differently -- the arranger to a bar, the editor below it to a
    /// sixteenth -- which is exactly the case a single grid on the multitrack could
    /// not express.
    #[serde(default, skip_serializing_if = "is_origin")]
    pub quant: Beat,
    /// Whether the window follows its content: `true` refits a window that was
    /// showing the whole multitrack when the multitrack grows. `false` says the window is
    /// the reader's, and nothing moves it -- which is what an editor wants,
    /// since a content change is mostly the reader's own edit and a view that
    /// re-frames itself under the hand that edited it is the window starting
    /// over.
    #[serde(
        default = "yes",
        skip_serializing_if = "clausters_document::value::omit_true"
    )]
    pub autofit: bool,
    /// The time range the hand swept, when it swept one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<Span>,
    /// What the hand is holding: regions, take lanes or tracks, by id.
    ///
    /// One list rather than one per kind, because the multitrack has one id space --
    /// a region's identity is its own and not its source's, and so is a take lane's
    /// and a track's. What a selected id *is* is answered by looking it up.
    #[serde(default, skip_serializing_if = "clausters_document::value::omit_empty")]
    pub selected: Vec<NodeId>,
    /// What a keystroke is aimed at, which is not the same as what is selected:
    /// a hand may hold six regions and be typing at one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focused: Option<NodeId>,
    /// The region the detail editor below is showing, when the window has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<NodeId>,
    /// How each track is drawn, by the track's id.
    #[serde(
        default,
        skip_serializing_if = "clausters_document::value::omit_empty_table"
    )]
    pub tracks: BTreeMap<NodeId, TrackView>,
    /// How each take lane is drawn, by the take lane's id.
    #[serde(
        default,
        skip_serializing_if = "clausters_document::value::omit_empty_table"
    )]
    pub take_lanes: BTreeMap<NodeId, TakeLaneView>,
    /// **What the window's widgets that keep with the document were left
    /// as**, by the names they keep it under: the host's `"kept"`, carried
    /// and never read, so a widget the window adds later is kept with
    /// nothing written here. Laid back over the window as it opens the file.
    #[serde(default, skip_serializing_if = "Extra::is_empty")]
    pub kept: Extra,
    /// Fields a newer writer wrote. See [`Extra`].
    #[serde(flatten, default, skip_serializing_if = "Extra::is_empty")]
    pub extra: Extra,
}

/// How one track is drawn.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TrackView {
    /// How tall its row is, in the window's own units. `None` is the window's
    /// default, which is what a track nobody resized has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    /// Whether the row is collapsed to its header.
    #[serde(default, skip_serializing_if = "clausters_document::value::omit_false")]
    pub collapsed: bool,
    /// Whether the track's other take lanes are shown under the one that plays --
    /// comping open, in a word. Closed by default: a track with six takes on it
    /// is one row until somebody asks to see them.
    #[serde(default, skip_serializing_if = "clausters_document::value::omit_false")]
    pub take_lanes_shown: bool,
    /// The colour the track is drawn in, as the client writes a colour, carried
    /// and never read. A colour is presentation by every definition this
    /// project uses, and it is saved with the multitrack for the same reason a
    /// height is: the person chose it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Fields a newer writer wrote. See [`Extra`].
    #[serde(flatten, default, skip_serializing_if = "Extra::is_empty")]
    pub extra: Extra,
}

/// How one take lane is drawn.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TakeLaneView {
    /// How tall its row is when the track's take lanes are shown. See
    /// [`TrackView::height`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    /// Fields a newer writer wrote. See [`Extra`].
    #[serde(flatten, default, skip_serializing_if = "Extra::is_empty")]
    pub extra: Extra,
}

fn yes() -> bool {
    true
}

fn is_origin(beat: &Beat) -> bool {
    clausters_document::value::omits() && *beat == Beat::ZERO
}

impl MultitrackView {
    /// A window that says nothing: the whole multitrack, no grid, nothing held.
    pub fn new() -> Self {
        Self {
            autofit: true,
            ..Self::default()
        }
    }

    /// Names it.
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// How this track is drawn, or the default when nobody has touched it.
    pub fn track(&self, id: NodeId) -> TrackView {
        self.tracks.get(&id).cloned().unwrap_or_default()
    }

    /// How this track is drawn, to be edited -- created on first use, which is
    /// what makes "nobody has touched it" cost nothing to store.
    pub fn track_mut(&mut self, id: NodeId) -> &mut TrackView {
        self.tracks.entry(id).or_default()
    }

    /// How this take lane is drawn, or the default.
    pub fn take_lane(&self, id: NodeId) -> TakeLaneView {
        self.take_lanes.get(&id).cloned().unwrap_or_default()
    }

    /// How this take lane is drawn, to be edited. See [`MultitrackView::track_mut`].
    pub fn take_lane_mut(&mut self, id: NodeId) -> &mut TakeLaneView {
        self.take_lanes.entry(id).or_default()
    }

    /// Drops everything this view says about objects the multitrack no longer holds,
    /// and answers whether anything went.
    ///
    /// **State goes when the thing goes**, which is the rule the client's
    /// screen-state tables were fixed to obey after one of them handed a freed
    /// object's expansion to whatever was allocated next. Here the failure would
    /// be quieter and worse: an id is reused by a client that mints them, and a
    /// zoom kept for a take lane that is not the same take lane is a defect that looks
    /// like a feature.
    pub fn prune(&mut self, multitrack: &Multitrack) -> bool {
        let mut held: Vec<NodeId> = Vec::new();
        for track in &multitrack.tracks {
            held.push(track.id);
            for lane in &track.take_lanes {
                held.push(lane.id);
                held.extend(lane.regions.iter().map(|r| r.id));
            }
            held.extend(track.automation.iter().map(|a| a.id));
        }
        let before = (
            self.tracks.len(),
            self.take_lanes.len(),
            self.selected.len(),
            self.focused,
            self.detail,
        );
        self.tracks.retain(|id, _| held.contains(id));
        self.take_lanes.retain(|id, _| held.contains(id));
        self.selected.retain(|id| held.contains(id));
        self.focused = self.focused.filter(|id| held.contains(id));
        self.detail = self.detail.filter(|id| held.contains(id));
        before
            != (
                self.tracks.len(),
                self.take_lanes.len(),
                self.selected.len(),
                self.focused,
                self.detail,
            )
    }
}

#[cfg(test)]
mod tests;
