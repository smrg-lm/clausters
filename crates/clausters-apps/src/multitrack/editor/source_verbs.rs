//! **What is done with the sources of the list**, from its two context menus,
//! File > Sources or a script: the ones chosen placed, opened, their boxes
//! held, their file found again where it is missing, and taken out of the
//! multitrack; and, of the list in general, the ones no box reads chosen or
//! taken out.
//!
//! **A removal is no entry of the history, and an undo never loses a box by
//! it.** It is unsaved work, as an import into the list is: the source leaves
//! the list and the file's table, and what the window holds of it stays, so
//! an undo, a redo or a paste that brings back a box reading it lists it
//! again. The boxes a removal takes with it are an edit, which an undo puts
//! back. The file on the disk is never touched.

use super::*;
use clausters_document::multitrack::Track;

/// The verbs of the list's two menus and of File > Sources.
pub const SOURCE_VERBS: &[&str] = &[
    PLACE_SOURCES_VERB,
    OPEN_SOURCE_VERB,
    SELECT_SOURCE_BOXES_VERB,
    FIND_SOURCE_VERB,
    REMOVE_SOURCES_VERB,
    SELECT_UNUSED_SOURCES_VERB,
    REMOVE_UNUSED_SOURCES_VERB,
];

/// The sources chosen, placed at the position cursor.
const PLACE_SOURCES_VERB: &str = "place_sources";
/// The source chosen, opened: a sound file in the audio editor, a sequence in
/// its roll.
const OPEN_SOURCE_VERB: &str = "open_source";
/// The boxes that read the sources chosen, held.
const SELECT_SOURCE_BOXES_VERB: &str = "select_source_boxes";
/// The source chosen, read from where its file is now.
const FIND_SOURCE_VERB: &str = "find_source";
/// The sources chosen, taken out of the multitrack.
pub(super) const REMOVE_SOURCES_VERB: &str = "remove_sources";
/// The sources no box reads, chosen in the list.
pub(super) const SELECT_UNUSED_SOURCES_VERB: &str = "select_unused_sources";
/// The sources no box reads, taken out of the multitrack.
pub(super) const REMOVE_UNUSED_SOURCES_VERB: &str = "remove_unused_sources";

/// Why a verb over the sources chosen does nothing with none.
const NONE_CHOSEN: &str = "choose a source in the list first";
/// Why a verb over the sources no box reads has none.
pub(super) const EVERY_ONE_USED: &str = "every source is in use";

/// What a script names of a source's verb.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
struct Args {
    /// The sources it acts on, those chosen in the list where it names none.
    sources: Option<Vec<SourceId>>,
    /// Whether the boxes that read them go with them.
    boxes: bool,
    /// Where the file that was missing is.
    path: Option<String>,
}

/// **A source whose file is somewhere else now**, for the holder to read it
/// from there.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    /// The source.
    pub source: SourceId,
    /// Where its file is.
    pub path: String,
}

/// `n` of `one`, in words: `1 box`, `3 boxes`.
fn counted(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

impl MultitrackEditor {
    /// **A verb over the sources**, from the window or a script.
    pub(super) fn source_verb(
        &mut self,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        if !self.has_document() {
            return (Some("no file is open".into()), Vec::new());
        }
        let said: Option<Args> = verb_args(values);
        // a script's call is the act itself: only a hand is asked
        let asks = said.is_none();
        if matches!(tag, SELECT_UNUSED_SOURCES_VERB | REMOVE_UNUSED_SOURCES_VERB) {
            let unused = self.unused_sources();
            if unused.is_empty() {
                return (Some(EVERY_ONE_USED.into()), Vec::new());
            }
            if tag == REMOVE_UNUSED_SOURCES_VERB {
                return self.remove_sources(unused, false, asks, out);
            }
            self.chosen = unused;
            return (None, self.sources_corrections());
        }
        let Args {
            sources,
            boxes,
            path,
        } = said.unwrap_or_default();
        let listed = self.listed();
        let sources = match sources {
            Some(named) => match named.iter().find(|id| !listed.contains(id)) {
                Some(id) => {
                    let why = format!("source {} is not in the multitrack", id.0);
                    return (Some(why), Vec::new());
                }
                None => named,
            },
            None => (self.chosen.iter().copied())
                .filter(|id| listed.contains(id))
                .collect(),
        };
        if sources.is_empty() {
            return (Some(NONE_CHOSEN.into()), Vec::new());
        }
        match tag {
            PLACE_SOURCES_VERB => {
                out.place = Some(Box::new(Placing {
                    sources,
                    at: None,
                    track: self.held_by_header.first().map(|track| track.0),
                }));
                (None, Vec::new())
            }
            OPEN_SOURCE_VERB => (self.open_source(sources[0], out), Vec::new()),
            SELECT_SOURCE_BOXES_VERB => self.hold_boxes_of(&sources),
            FIND_SOURCE_VERB => self.find_source(&sources, path, out),
            _ => self.remove_sources(sources, boxes, asks, out),
        }
    }

    /// **`source` opened**: a sound file in the audio editor, a sequence in
    /// its roll; why not, where it is neither.
    pub(super) fn open_source(&self, source: SourceId, out: &mut Outcome) -> Option<String> {
        if self.doc.sequences.contains_key(&source) {
            // a roll closes with the last box of its sequence
            if self.boxes_of(&[source]).is_empty() {
                let name = self.source_name(source);
                return Some(format!("no box reads {name}: place it on the tracks first"));
            }
            out.open = Some(Box::new(super::RollAsked {
                source: source.0,
                region: None,
            }));
            return None;
        }
        out.edit_file = self.take(source).map(|take| take.path.to_string());
        out.edit_file
            .is_none()
            .then(|| format!("{} is not there", self.source_name(source)))
    }

    /// **The first of `sources` whose file is missing, found at `path`**, or
    /// asked for in the host's dialog where a hand said none. A source whose
    /// file is there is refused: it is no file to look for.
    fn find_source(
        &mut self,
        sources: &[SourceId],
        path: Option<String>,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let gone = self.gone_files(&self.read_place());
        let Some((source, was)) = gone.into_iter().find(|(id, _)| sources.contains(id)) else {
            let why = match sources {
                [one] => format!("the file of {} is not missing", self.source_name(*one)),
                _ => "none of their files is missing".into(),
            };
            return (Some(why), Vec::new());
        };
        if let Some(path) = path {
            out.find = Some(Box::new(Finding { source, path }));
            return (None, Vec::new());
        }
        if !self.dialogs.numbered(dialogs::forms()) {
            return (Some("this window has no dialogs".into()), Vec::new());
        }
        self.finding = Some(source);
        let form = if crate::files::of_kinds(&was, &dialogs::of_notes()) {
            dialogs::Form::FindNotes
        } else {
            dialogs::Form::FindAudio
        };
        let says = format!("Find {}", crate::files::name(&was));
        let shown = self
            .dialogs
            .open(form, [(crate::forms::SAYS.to_string(), says)].into());
        (None, crate::forms::corrections(shown))
    }

    /// **The file of a missing source chosen**: the holder reads the source
    /// from it. With none chosen the dialog stays up and says so.
    pub(super) fn found_answered(
        &mut self,
        path: Option<String>,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let Some(path) = path else {
            return (Some("select the file".into()), Vec::new());
        };
        out.find = (self.finding.take()).map(|source| Box::new(Finding { source, path }));
        (None, crate::forms::corrections(self.dialogs.hide()))
    }

    /// The boxes that read one of `sources`, in the order of the tracks.
    fn boxes_of(&self, sources: &[SourceId]) -> Vec<clausters_document::NodeId> {
        let multitrack = self.multitrack();
        (multitrack.regions())
            .filter(|region| {
                let read = self.doc.read_by(region);
                sources.iter().any(|source| read.contains(source))
            })
            .map(|region| region.id)
            .collect()
    }

    /// The boxes that read `sources` held, and their tracks brought into view.
    fn hold_boxes_of(&mut self, sources: &[SourceId]) -> (Option<String>, Vec<Correction>) {
        let boxes = self.boxes_of(sources);
        if boxes.is_empty() {
            let one = sources.len() == 1;
            let what = if one { "it" } else { "them" };
            return (Some(format!("no box reads {what}")), Vec::new());
        }
        let on: Vec<_> = {
            let multitrack = self.multitrack();
            let holds = |track: &&Track| {
                let mut regions = track.take_lanes.iter().flat_map(|lane| &lane.regions);
                regions.any(|region| boxes.contains(&region.id))
            };
            (multitrack.tracks.iter().filter(holds))
                .map(|track| track.id)
                .collect()
        };
        let mut corrections = self.hold_boxes(boxes);
        corrections.extend(self.reveal(on));
        (None, corrections)
    }

    /// **`sources` taken out of the multitrack**, which a hand is always asked
    /// first (`asks`), since no undo brings one back. With one in use, the
    /// boxes that read it go too (`boxes`) or all of them stay. One a frozen
    /// track plays stays whatever is said, since its track would be silent.
    fn remove_sources(
        &mut self,
        sources: Vec<SourceId>,
        boxes: bool,
        asks: bool,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let frozen = {
            let multitrack = self.multitrack();
            multitrack.tracks.iter().find_map(|track| {
                let render = track.frozen.as_ref()?.source.source;
                (sources.contains(&render)).then(|| {
                    (
                        render,
                        clausters_document::multitrack::picture::label(track),
                    )
                })
            })
        };
        if let Some((render, track)) = frozen {
            let name = self.source_name(render);
            let why = format!("{name} is what {track} plays frozen: unfreeze the track first");
            return (Some(why), Vec::new());
        }
        let read = self.boxes_of(&sources);
        if asks || (!read.is_empty() && !boxes) {
            let says = self.stake_of(&sources, read.len());
            if !asks || !self.dialogs.numbered(dialogs::forms()) {
                return (Some(says), Vec::new());
            }
            self.removing = sources;
            let form = if read.is_empty() {
                dialogs::Form::RemoveUnused
            } else {
                dialogs::Form::RemoveSources
            };
            let values = [(crate::forms::SAYS.to_string(), says)].into();
            let shown = self.dialogs.open(form, values);
            return (None, crate::forms::corrections(shown));
        }
        let mut corrections = Vec::new();
        if !read.is_empty() {
            let label = match &sources[..] {
                [one] => format!("remove {} and its boxes", self.source_name(*one)),
                many => format!("remove {} sources and their boxes", many.len()),
            };
            let (reason, removed) = self.remove_boxes(&read, &label, out);
            corrections = removed;
            // what the edit refused stays, and its source with it
            if reason.is_some() || !self.boxes_of(&sources).is_empty() {
                return (reason, corrections);
            }
        }
        self.let_go_sources(&sources, out);
        corrections.extend(self.sources_corrections());
        (None, corrections)
    }

    /// What the alert says a removal of `sources`, which `boxes` boxes read,
    /// takes with it.
    fn stake_of(&self, sources: &[SourceId], boxes: usize) -> String {
        let read = match boxes {
            0 => "No box reads".to_string(),
            n => counted(n, "box reads", "boxes read"),
        };
        let one = sources.len() == 1;
        let what = match sources {
            [one] => self.source_name(*one),
            many => format!("these {} sources", many.len()),
        };
        let them = if one { "it" } else { "them" };
        let goes = match boxes {
            0 => format!("and Undo does not bring {them} back"),
            1 => format!("and is removed with {them}"),
            _ => format!("and are removed with {them}"),
        };
        // notes the multitrack holds itself are nowhere else
        let no_file =
            |id: &SourceId| self.doc.sequences.contains_key(id) && !self.doc.read.contains_key(id);
        let left = match (one, sources.iter().any(no_file)) {
            (true, false) => "Its file stays on the disk.",
            (true, true) => "Its notes are in no file of their own, and go too.",
            (false, false) => "Their files stay on the disk.",
            (false, true) => {
                "Their files stay on the disk, but notes in no file of their own go too."
            }
        };
        format!("{read} {what}, {goes}. {left}")
    }

    /// **The alert of a removal answered**: the sources go, the boxes that
    /// read them too where some are `used`, or (`apart`) what would go is
    /// held, for the hand to see which it is: the boxes, or the sources in
    /// their list.
    pub(super) fn removal_answered(
        &mut self,
        used: bool,
        apart: bool,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let mut corrections = crate::forms::corrections(self.dialogs.hide());
        let sources = std::mem::take(&mut self.removing);
        let (reason, done) = match (apart, used) {
            (true, true) => self.hold_boxes_of(&sources),
            (true, false) => {
                self.chosen = sources;
                (None, self.sources_corrections())
            }
            (false, _) => self.remove_sources(sources, used, false, out),
        };
        corrections.extend(done);
        (reason, corrections)
    }

    /// **`sources` out of the list and of the file's table**, while nothing
    /// names them. Unsaved work, and no entry of the history.
    fn let_go_sources(&mut self, sources: &[SourceId], out: &mut Outcome) {
        self.doc.let_go(sources);
        self.chosen.retain(|id| !sources.contains(id));
        self.dirty.set(None);
        if !out.changed {
            out.version += 1;
            out.changed = true;
        }
    }

    /// **The sources of the list nothing reads**: no box, directly or through
    /// a join, and no frozen track.
    pub(super) fn unused_sources(&self) -> Vec<SourceId> {
        let uses = self.uses();
        let mut listed = self.listed();
        listed.retain(|id| !uses.contains_key(id));
        listed
    }
}
