//! **The multitrack a window holds**: its contents, its file facts and its
//! identity in the window, and how one is replaced by another.
//!
//! Nothing here draws or edits: it is what a save reads, what says whether
//! there is unsaved work, and what tells an answer for the multitrack shown
//! from one for a multitrack the window let go of.

use super::*;

/// The file facts of one multitrack, retained with its contents and history.
#[derive(Clone, Debug, Default)]
pub(crate) struct WindowFile {
    pub doc: Option<crate::multitrack::file::MultitrackFile>,
    pub path: Option<String>,
    pub save_to: Option<Option<String>>,
    pub saved: Option<crate::multitrack::file::MultitrackFile>,
    /// The file as the window last read or wrote it ([`crate::on_disk`]).
    pub disk: Option<crate::on_disk::OnDisk>,
    /// **What the window's widgets that keep with the multitrack were left
    /// as**, as the host last told it (`"kept"`): written in the file's view
    /// when it is saved, and no edit, so it marks nothing unsaved.
    pub kept: serde_json::Map<String, Value>,
    /// **What the file kept of them when it was opened**, handed back in the
    /// window's `kept` until another file is opened.
    pub handed: serde_json::Map<String, Value>,
    /// **The tracks whose take lanes the window shows** as rows, by id
    /// (`show_lanes`): the window's state, written in the file's view as
    /// each track's `take_lanes_shown` when it is saved and read back when
    /// it is opened, so it marks nothing unsaved.
    pub lanes: std::collections::BTreeSet<clausters_document::NodeId>,
}

impl WindowFile {
    /// **The file `doc` is the window's now**: what it kept of the window,
    /// handed back to it.
    pub(crate) fn opened(&mut self, doc: &crate::multitrack::file::MultitrackFile) {
        let kept = doc.views.first().map(|view| view.kept.clone());
        self.handed = kept.unwrap_or_default();
        self.kept = self.handed.clone();
        self.lanes = doc
            .views
            .first()
            .map(|view| {
                view.tracks
                    .iter()
                    .filter(|(_, t)| t.take_lanes_shown)
                    .map(|(id, _)| *id)
                    .collect()
            })
            .unwrap_or_default();
    }
}

/// What an unsaved reading was read at ([`MultitrackEditor::unsaved_at`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DirtyKey {
    version: i64,
    multitrack: u64,
    doc: i64,
    checkpoint: u64,
}

/// **A multitrack the window let go of**: its identity, whose order closes,
/// and what the window left it as, which its holder is handed.
#[derive(Clone, Debug, PartialEq)]
pub struct Released {
    /// The multitrack's identity in the window.
    pub id: i64,
    /// What the window left it as.
    pub snapshot: crate::multitrack::operations::Snapshot,
}

/// Contents and resolved sources of the multitrack a window holds.
#[derive(Clone, Debug)]
pub(super) struct DocumentState {
    pub(super) file: WindowFile,
    /// **The multitrack, shared with whoever holds it** -- a script's handle
    /// over it edits what this editor draws, and a turn here is what that
    /// handle reads.
    pub(super) multitrack: crate::multitrack::Shared,
    pub(super) sources: HashMap<SourceId, i64>,
    /// How many frames each take holds, where the caller said: what refuses a
    /// join over a box that reads past the end of its take.
    pub(super) lengths: HashMap<SourceId, u64>,
    /// **The segments each join this editor knows is made of**: the ones it
    /// minted, and the ones a caller opened a multitrack with. Read-only objects
    /// -- a join is replaced, never edited -- so they are kept as they were
    /// made, and a later join over a box that windows one reads through them.
    pub(super) segments: HashMap<SourceId, Vec<clausters_document::file::Part>>,
    /// **The event sequences its notes regions read**, shared with whoever
    /// holds them -- a notes editor opened on one edits what these boxes draw.
    pub(super) sequences: HashMap<SourceId, crate::notes::Shared>,
    /// **What each take is on disk**, where the application that holds the
    /// editor resolved it: the file a track's reader reads its regions from.
    pub(super) takes: HashMap<SourceId, clausters_document::parts::TakeFile>,
    /// **The time stamps of the takes an import brought**, which the
    /// table of sources says once the multitrack is written.
    pub(super) stamps: HashMap<SourceId, f64>,
    /// **The takes a hand put in the list of sources and nowhere else**: work
    /// of its own, which no entry of the history has ([`Self::listed`]).
    pub(super) listed: std::collections::HashSet<SourceId>,
    /// **The sources taken out of the list**, each with what the file's table
    /// said of it: out of the list and of what is saved while nothing names
    /// them, and back in both when an undo or a paste brings back a box that
    /// reads one ([`Self::let_go`]).
    pub(super) removed:
        std::collections::BTreeMap<SourceId, Option<clausters_document::file::Source>>,
    /// **How each sequence read from a file was read**: what tells a save
    /// whether it was edited ([`crate::multitrack::sequences`]).
    pub(super) read: HashMap<SourceId, crate::multitrack::sequences::Read>,
    /// **The sums measured**, by the group or the folder each is of
    /// ([`super::sums`]).
    pub(super) sums: std::collections::BTreeMap<clausters_document::NodeId, super::sums::Measured>,
    // A multitrack replacement has its own identity even when it reuses source
    // ids and file paths. Measurement replies name the original binding.
    pub(super) id: i64,
}

impl DocumentState {
    pub(super) fn new(id: i64, multitrack: crate::multitrack::Shared) -> Self {
        Self {
            id,
            multitrack,
            file: WindowFile::default(),
            sources: HashMap::new(),
            lengths: HashMap::new(),
            segments: HashMap::new(),
            sequences: HashMap::new(),
            takes: HashMap::new(),
            stamps: HashMap::new(),
            listed: Default::default(),
            removed: Default::default(),
            read: HashMap::new(),
            sums: Default::default(),
        }
    }

    /// **`sources` are out of the list** from here on ([`Self::removed`]).
    pub(super) fn let_go(&mut self, sources: &[SourceId]) {
        for id in sources {
            let table = self.file.doc.as_ref().map(|doc| &doc.sources);
            let entry = table.and_then(|table| table.get(id)).cloned();
            self.removed.entry(*id).or_insert(entry);
            self.listed.remove(id);
        }
    }

    /// The parts of join `source`, where it is one.
    fn parts_of(&self, source: SourceId) -> &[clausters_document::file::Part] {
        self.segments.get(&source).map_or(&[], Vec::as_slice)
    }

    /// **The sources `region` reads**: its own, the parts' where that is a
    /// join, and the one its processes were rendered over, which clearing
    /// them reads again.
    pub(super) fn read_by(&self, region: &clausters_document::multitrack::Region) -> Vec<SourceId> {
        let before = region.processed.as_ref().map(|p| p.source.source);
        let own = region.content.source().into_iter().chain(before);
        self.with_parts(own)
    }

    /// `sources`, each once, and the ones the joins among them are made of.
    fn with_parts(&self, sources: impl IntoIterator<Item = SourceId>) -> Vec<SourceId> {
        let mut all: Vec<SourceId> = Vec::new();
        let mut left: Vec<SourceId> = sources.into_iter().collect();
        while let Some(source) = left.pop() {
            if !all.contains(&source) {
                all.push(source);
                left.extend(self.parts_of(source).iter().map(|p| p.source.source));
            }
        }
        all
    }

    /// **How many uses each source has**: the regions that read it and the
    /// tracks frozen into it. None where a source is not there.
    pub(super) fn uses(&self) -> std::collections::BTreeMap<SourceId, usize> {
        let multitrack = self.multitrack.lock().unwrap_or_else(|e| e.into_inner());
        let mut uses = std::collections::BTreeMap::new();
        let frozen = (multitrack.tracks.iter())
            .filter_map(|track| Some(vec![track.frozen.as_ref()?.source.source]));
        for source in multitrack
            .regions()
            .map(|region| self.read_by(region))
            .chain(frozen)
            .flatten()
        {
            *uses.entry(source).or_default() += 1;
        }
        uses
    }

    /// **Whether `source` was taken out of the list and nothing names it**,
    /// by what each source is `used`.
    pub(super) fn is_out(
        &self,
        source: SourceId,
        used: &std::collections::BTreeMap<SourceId, usize>,
    ) -> bool {
        self.removed.contains_key(&source) && !used.contains_key(&source)
    }

    /// **`doc`'s table without the sources taken out**, and with the ones
    /// something names again as the table had them. A join nothing names
    /// goes with a part of it that is out, which it could not be read without.
    fn without_removed(&self, doc: &mut crate::multitrack::file::MultitrackFile) {
        use clausters_document::file::Location;
        if self.removed.is_empty() {
            return;
        }
        let used = self.uses();
        for (id, entry) in &self.removed {
            if let (Some(entry), true) = (entry, used.contains_key(id)) {
                doc.sources.entry(*id).or_insert_with(|| entry.clone());
            }
        }
        doc.sources.retain(|id, source| {
            let broken = match &source.location {
                Location::Segments { parts } => {
                    !used.contains_key(id)
                        && parts.iter().any(|p| self.is_out(p.source.source, &used))
                }
                _ => false,
            };
            !broken && !self.is_out(*id, &used)
        });
    }

    fn snapshot(&self) -> crate::multitrack::file::MultitrackFile {
        use clausters_document::file::{Location, Source};
        use clausters_document::{Document, Lifetime};
        let mut doc = self
            .file
            .doc
            .clone()
            .unwrap_or_else(|| crate::multitrack::file::MultitrackFile::new(Document::empty()));
        doc.multitrack = self
            .multitrack
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        // before the takes, so that one named again is as the table had it
        self.without_removed(&mut doc);
        for (id, file) in &self.takes {
            doc.sources.entry(*id).or_insert_with(|| {
                Source::file(file.path.to_string(), Lifetime::Session).shaped(
                    file.channels,
                    file.frames,
                    file.rate,
                )
            });
        }
        for (id, stamp) in &self.stamps {
            if let Some(source) = doc.sources.get_mut(id) {
                source.stamp = Some(*stamp);
            }
        }
        for (id, shared) in &self.sequences {
            let sequence = Box::new(shared.lock().unwrap_or_else(|e| e.into_inner()).clone());
            if let Some(source) = doc.sources.get_mut(id) {
                source.location = Location::Events { sequence };
            } else {
                let mut source = Source::file("", Lifetime::Session);
                source.location = Location::Events { sequence };
                doc.sources.insert(*id, source);
            }
        }
        for source in doc
            .multitrack
            .regions()
            .filter_map(|region| region.content.source())
        {
            if let Some(parts) = self.segments.get(&source) {
                doc.file.sources.entry(source).or_insert_with(|| {
                    let mut entry = Source::file("", Lifetime::Session);
                    entry.location = Location::Segments {
                        parts: parts.clone(),
                    };
                    entry
                });
            }
        }
        self.without_removed(&mut doc);
        // what the window was left as, in its view of the file
        if !self.file.kept.is_empty() {
            if doc.views.is_empty() {
                doc.views.push(Default::default());
            }
            doc.views[0].kept = self.file.kept.clone();
        }
        // the tracks whose take lanes it shows, in the same view
        let shown = &self.file.lanes;
        if !shown.is_empty() && doc.views.is_empty() {
            doc.views.push(Default::default());
        }
        if let Some(view) = doc.views.first_mut() {
            for (id, track) in &mut view.tracks {
                track.take_lanes_shown = shown.contains(id);
            }
            for id in shown {
                view.track_mut(*id).take_lanes_shown = true;
            }
        }
        doc
    }

    fn file_snapshot(&self) -> crate::multitrack::operations::Snapshot {
        crate::multitrack::operations::Snapshot {
            doc: self.snapshot(),
            path: self.file.path.clone(),
            saved: self.file.saved.clone(),
            read: self.read.clone(),
        }
    }
}

impl MultitrackEditor {
    /// The multitrack, held while the guard lives.
    pub fn multitrack(&self) -> std::sync::MutexGuard<'_, Multitrack> {
        self.doc
            .multitrack
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The multitrack as it is shared: what a handle opened over this editor's
    /// structure holds.
    pub fn shared(&self) -> crate::multitrack::Shared {
        self.doc.multitrack.clone()
    }

    /// Replaces the multitrack -- a caller that edited it by a route that was not a
    /// turn of this editor.
    pub fn set_multitrack(&mut self, multitrack: Multitrack) {
        *self.multitrack() = multitrack;
    }

    /// File facts retained with the active multitrack.
    pub(crate) fn file(&self) -> &WindowFile {
        &self.doc.file
    }

    pub(crate) fn file_mut(&mut self) -> &mut WindowFile {
        &mut self.doc.file
    }

    /// Capture the current multitrack, source table and shared sequences.
    pub(crate) fn document_snapshot(&self) -> crate::multitrack::file::MultitrackFile {
        self.doc.snapshot()
    }

    pub(crate) fn file_snapshot(&self) -> crate::multitrack::operations::Snapshot {
        self.doc.file_snapshot()
    }

    /// **The multitrack's confirmed checkpoint**: what it was last opened or
    /// saved as, or none.
    pub(crate) fn set_checkpoint(
        &mut self,
        saved: Option<crate::multitrack::file::MultitrackFile>,
    ) {
        self.doc.file.saved = saved;
        self.checkpoint += 1;
    }

    /// **Whether there is unsaved work**, read at the context's `version`:
    /// [`unsaved_contents`] again only when something it reads may have
    /// moved (the context, the multitrack, its file, the checkpoint),
    /// and its last answer otherwise. A window asks at every event, and
    /// building the multitrack to compare it is not a pointer's cost. A take
    /// under way is work no track holds yet.
    ///
    /// [`unsaved_contents`]: Self::unsaved_contents
    pub(crate) fn unsaved_at(&self, version: i64) -> bool {
        if self.under_way().is_some() {
            return true;
        }
        let key = DirtyKey {
            version,
            multitrack: self.multitrack().version,
            doc: self.doc.id,
            checkpoint: self.checkpoint,
        };
        if let Some((read, dirty)) = self.dirty.get()
            && read == key
        {
            return dirty;
        }
        let dirty = self.unsaved_contents();
        self.dirty.set(Some((key, dirty)));
        dirty
    }

    /// Whether contents differ from the confirmed checkpoint. Revision
    /// counters and event-id watermarks advance through undo as well; they
    /// invalidate readers but do not make restored contents dirty.
    pub(crate) fn unsaved_contents(&self) -> bool {
        let Some(saved) = &self.file().saved else {
            return false;
        };
        // what an edit moves is nearly always in the tracks, which say so
        // without a copy of everything
        if self.multitrack().tracks != saved.multitrack.tracks {
            return true;
        }
        let mut current = self.document_snapshot();
        // how the window looks at the multitrack is no edit
        current.views.clone_from(&saved.views);
        current.multitrack.version = saved.multitrack.version;
        current.document.version = saved.document.version;
        // the tracks are the ones saved, so a render's source the file has not
        // is one an undo let go of, which is no change: it is rendered again.
        // One brought into the multitrack is, whether a box reads it or not
        current
            .file
            .sources
            .retain(|id, _| saved.sources.contains_key(id) || self.doc.listed.contains(id));
        for (id, source) in &mut current.sources {
            use clausters_document::file::Location;
            if let Location::Events { sequence } = &mut source.location
                && let Some(clausters_document::file::Source {
                    location: Location::Events { sequence: previous },
                    ..
                }) = saved.sources.get(id)
            {
                sequence.next_id = previous.next_id;
            }
        }
        current != *saved
    }

    /// **What the client that opened the window is handed when it goes**:
    /// the multitrack the window shows, or `null` with none.
    pub(crate) fn closing_snapshot(&self) -> Value {
        if self.has_document() {
            serde_json::to_value(self.file_snapshot()).unwrap_or(Value::Null)
        } else {
            Value::Null
        }
    }

    /// The active multitrack binding, independent of the conversation version.
    pub(crate) fn document_binding(&self) -> i64 {
        self.doc.id
    }

    /// Retire pending results without freeing the retained multitrack.
    pub(crate) fn invalidate_document_binding(&mut self) {
        self.displayed_document = None;
        self.binding_generation += 1;
    }

    pub(crate) fn binding_generation(&self) -> u64 {
        self.binding_generation
    }

    /// **A new multitrack in the window**, with an identity of its own: the
    /// one it showed, if any, is let go and answered, for its order to be
    /// closed and its holder to be handed what the window left it as. One
    /// multitrack file per window: nothing keeps the one let go.
    pub(crate) fn replace_document_binding(&mut self) -> Option<Released> {
        // where the one it replaces saved is that one's: a new multitrack
        // saves by its own path, or asks for one
        let next = DocumentState::new(self.next_document, crate::multitrack::shared(self.blank()));
        self.next_document += 1;
        let previous = std::mem::replace(&mut self.doc, next);
        let released = self.document_open.then(|| Released {
            id: previous.id,
            snapshot: previous.file_snapshot(),
        });
        self.document_open = true;
        self.binding_generation += 1;
        self.displayed_document = Some(self.doc.id);
        released
    }

    /// A new multitrack, with the default fade the reader chose.
    fn blank(&self) -> Multitrack {
        let mut multitrack = Multitrack::new();
        multitrack.defaults.fade.clone_from(&self.new_fade);
        multitrack
    }

    /// **The default fade a new multitrack starts with**, `ms` long, 0 for
    /// none. One the window opened new and nobody has touched yet takes it
    /// too; any other keeps its own, which is its file's.
    pub(crate) fn set_new_fade(&mut self, ms: f64) {
        let untouched = self.document_open
            && self.file().path.is_none()
            && self.file().saved.is_some()
            && *self.multitrack() == self.blank()
            && !self.unsaved_contents();
        self.new_fade = (ms > 0.0).then(|| Fade::of(Second(ms / 1000.0)));
        if untouched {
            let fade = self.new_fade.clone();
            self.multitrack().defaults.fade = fade;
            self.set_checkpoint(Some(self.document_snapshot()));
        }
    }

    /// Whether this window has a multitrack, including a new, empty one.
    pub fn has_document(&self) -> bool {
        self.document_open
    }

    /// Whether object work belongs to the multitrack this window displays.
    pub(crate) fn observes_document(&self) -> bool {
        self.document_open && self.displayed_document == Some(self.doc.id)
    }

    /// **The window left with no multitrack**: the one it showed is let go,
    /// as [`replace_document_binding`] lets it go.
    ///
    /// [`replace_document_binding`]: Self::replace_document_binding
    pub(crate) fn unbind_document(&mut self) -> Option<Released> {
        if !self.document_open {
            return None;
        }
        let released = self.replace_document_binding();
        self.document_open = false;
        self.displayed_document = None;
        self.cursor_to_start();
        self.range = None;
        self.told = None;
        released
    }

    /// **What the window shows of its own lets go of the multitrack it
    /// showed**: the position cursor at the start, no time range and nothing
    /// held. The host keeps each over a window composed again, since an edit
    /// moves none of them, so it is told.
    pub(crate) fn let_go_presentation(&mut self, version: i64) -> Answer {
        self.cursor_to_start();
        self.range = None;
        self.held.clear();
        self.held_by_header.clear();
        self.armed.clear();
        self.curves_armed.clear();
        self.curves_held.clear();
        self.chains_bypassed.clear();
        self.recording = None;
        self.set_under_way(None);
        self.revealed.clear();
        self.ungrouped.clear();
        let mut corrections = self.cursor_corrections();
        for correction in &mut corrections {
            if let Some(props) = correction.props.as_object_mut() {
                let gone = json!({"selected": [], "held_tracks": [], "held_curves": [],
                    "sel_start": 0, "sel_len": 0});
                props.extend(gone.as_object().cloned().unwrap_or_default());
            }
        }
        conversation::answer(0, version, None, corrections)
    }

    /// A transition invalidates content events drawn for the previous binding.
    pub(crate) fn binding_changed(&mut self, version: i64) {
        self.conversation.raise_floor(version);
        self.cursor_to_start();
        self.range = None;
        self.told = None;
    }

    /// **Work on multitrack `id`**, when it is the one the window holds: a
    /// history leg or a reply naming a multitrack the window let go of
    /// reaches nothing.
    pub(crate) fn over_document<R>(
        &mut self,
        id: i64,
        apply: impl FnOnce(&mut Self) -> R,
    ) -> Option<R> {
        (self.document_open && self.doc.id == id).then(|| apply(self))
    }
}
