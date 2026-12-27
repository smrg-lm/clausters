//! **What the row of a group or a folder shows of what it holds**: its sum
//! or its minimap, chosen by a hand, and the sum measured.
//!
//! The two are views of one track, as a take's waveform and its spectrogram
//! are of one take, so which one a row shows is the window's and no edit. A
//! group opens on its sum and a folder on its minimap.
//!
//! A sum is drawn from the peaks of the boxes, added at their levels, which
//! an effect, a curve over a fader and what is sent to the group do not
//! reach. **Measured** ([`render::measured`]) it is the mix itself: rendered
//! once, when it is asked, to a file of the window's working folder, and
//! drawn while the multitrack still says what it was rendered from. An edit
//! that changes that puts the added peaks back, and undoing it the measured
//! ones.

use super::*;
use crate::multitrack::rendering::{Asked, Rendering};
use clausters_document::NodeId;
use clausters_document::multitrack::{Track, read, render};
use clausters_document::parts::TakeFile;
use clausters_editing::notes_playback::Placement;

/// The verb that shows a group's or a folder's sum or its minimap.
pub const FOLDER_VIEW_VERB: &str = "folder_view";
/// The verb that measures a group's or a folder's sum.
pub const MEASURE_SUM_VERB: &str = "measure_sum";

/// **A sum measured**: what it was rendered from, and its file.
#[derive(Clone, Debug)]
pub(in crate::multitrack) struct Measured {
    of: Multitrack,
    /// What its boxes of notes played, which an edit of a sequence changes
    /// and the multitrack does not say.
    notes: Placement,
    file: TakeFile,
}

/// **What the row of a group or a folder shows.**
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FolderView {
    /// The sum of what it holds.
    Sum,
    /// A strip per box, in its track's band.
    Minimap,
}

/// The number the multitrack's widget names the sum of `folder` by, among
/// the takes' own: below every one of them.
fn number(folder: NodeId) -> i64 {
    -1 - i64::try_from(folder.0).unwrap_or(i64::MAX - 1)
}

impl MultitrackEditor {
    /// **What `track`'s row shows**: what a hand chose, or a group's sum and
    /// a folder's minimap.
    fn row_view(&self, track: &Track) -> FolderView {
        match self.folder_views.get(&track.id) {
            Some(view) => *view,
            None if track.sums() => FolderView::Sum,
            None => FolderView::Minimap,
        }
    }

    /// **The groups and folders whose rows show their sums**, in the
    /// multitrack's order.
    #[must_use]
    pub fn summed(&self) -> Vec<NodeId> {
        let multitrack = self.multitrack();
        multitrack
            .tracks
            .iter()
            .filter(|t| t.is_folder() && self.row_view(t) == FolderView::Sum)
            .map(|t| t.id)
            .collect()
    }

    /// [`Self::summed`], as the multitrack widget's `summed` names.
    pub(super) fn summed_names(&self) -> String {
        let names: Vec<String> = self.summed().iter().map(|id| id.0.to_string()).collect();
        names.join(" ")
    }

    /// **The groups and folders of `tracks`** (those held when none are
    /// named) a verb over their rows acts on.
    fn folders_of(&self, track: Option<NodeId>) -> Result<Vec<NodeId>, String> {
        let named = track.map_or_else(|| self.held_tracks(), |id| vec![id]);
        let multitrack = self.multitrack();
        if track.is_some_and(|id| multitrack.track(id).is_none()) {
            return Err("no such track".into());
        }
        let folders: Vec<NodeId> = named
            .into_iter()
            .filter(|id| multitrack.track(*id).is_some_and(Track::is_folder))
            .collect();
        match (folders.is_empty(), track) {
            (false, _) => Ok(folders),
            (true, Some(_)) => Err("the track is not a folder".into()),
            (true, None) => Err("no folder is held".into()),
        }
    }

    /// **Show the sum of `track`, or its minimap** ([`FOLDER_VIEW_VERB`]):
    /// `view` says which, the other one when it is `None`. With no track
    /// named, those of the groups and folders held. The window's state, so
    /// nothing is recorded.
    pub(super) fn set_folder_view(
        &mut self,
        track: Option<NodeId>,
        view: Option<FolderView>,
    ) -> (Option<String>, Vec<Correction>) {
        let folders = match self.folders_of(track) {
            Ok(folders) => folders,
            Err(why) => return (Some(why), Vec::new()),
        };
        let summed = self.summed();
        let to = view.unwrap_or(if folders.iter().all(|id| summed.contains(id)) {
            FolderView::Minimap
        } else {
            FolderView::Sum
        });
        for id in folders {
            self.folder_views.insert(id, to);
        }
        (None, self.said_of_rows(&["summed"]))
    }

    /// **Measure the sum of `track`** ([`MEASURE_SUM_VERB`]), or of the
    /// first group or folder held: its row shows it, and its holder renders
    /// it.
    pub(super) fn measure_sum(
        &mut self,
        track: Option<NodeId>,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let folder = match self.folders_of(track) {
            Ok(folders) => folders[0],
            Err(why) => return (Some(why), Vec::new()),
        };
        out.render = Some(Box::new(Asked::MeasureSum { track: folder }));
        self.set_folder_view(Some(folder), Some(FolderView::Sum))
    }

    /// The props `names` of this window's own, said to its multitrack.
    fn said_of_rows(&self, names: &[&str]) -> Vec<Correction> {
        let mut props = self.own_props();
        props.retain(|name, _| names.contains(&name.as_str()));
        self.widget
            .map(|id| Correction {
                widget: i64::from(id),
                props: Value::Object(props),
            })
            .into_iter()
            .collect()
    }

    /// **The sum `rendering` measured of `track`, held** for its row.
    pub(crate) fn hold_sum(&mut self, track: NodeId, rendering: &Rendering) {
        if let (Some(job), Some(made)) = (rendering.jobs.first(), rendering.made.first()) {
            let measured = Measured {
                of: job.multitrack.clone(),
                notes: rendering.notes.first().cloned().unwrap_or_default(),
                file: made.file.clone(),
            };
            self.doc.sums.insert(track, measured);
        }
    }

    /// **The sum of `track` is being measured**: its row shows it from here
    /// on, and the one measured before is let go. Answers the files that one
    /// was in, which are this window's own.
    pub(crate) fn measuring_sum(&mut self, track: NodeId) -> Vec<String> {
        self.folder_views.insert(track, FolderView::Sum);
        let Some(gone) = self.doc.sums.remove(&track) else {
            return Vec::new();
        };
        let kept = gone
            .file
            .peaks
            .iter()
            .flat_map(|p| crate::multitrack::sources::kept_of(p));
        std::iter::once(gone.file.path.to_string())
            .chain(kept)
            .collect()
    }

    /// **The groups and folders whose sum is measured** as the multitrack
    /// now is.
    #[must_use]
    pub fn measured(&self) -> Vec<NodeId> {
        if self.doc.sums.is_empty() {
            return Vec::new();
        }
        let (shapes, _) = self.read_sources();
        let multitrack = read::as_wide_as_played(&self.multitrack(), &shapes);
        let sources = self.sources_table();
        self.doc
            .sums
            .iter()
            .filter(|(id, sum)| {
                render::measured(&multitrack, **id).is_ok_and(|job| {
                    job.multitrack == sum.of
                        && projection::placed_notes(&job.multitrack, &sources) == sum.notes
                })
            })
            .map(|(id, _)| *id)
            .collect()
    }

    /// **The measured sums the rows draw**, as the widget's `sums`: flat
    /// `folder source frames` triples, the source a number of `lists`.
    pub(super) fn sums_said(&self) -> Value {
        let measured = self.measured();
        measured
            .iter()
            .filter_map(|id| Some((id, self.doc.sums.get(id)?)))
            .flat_map(|(id, sum)| {
                [
                    json!(id.0.to_string()),
                    json!(number(*id)),
                    json!(sum.file.frames),
                ]
            })
            .collect()
    }

    /// The measured sums' files, by the numbers the rows name them by.
    pub(super) fn sum_files(&self) -> impl Iterator<Item = (i64, &TakeFile)> {
        let sums = self.doc.sums.iter();
        sums.map(|(id, sum)| (number(*id), &sum.file))
    }

    /// What an edit leaves of the measured sums, where there is one.
    pub(super) fn sums_corrections(&self) -> Vec<Correction> {
        if self.doc.sums.is_empty() {
            return Vec::new();
        }
        self.said_of_rows(&["sums"])
    }
}
