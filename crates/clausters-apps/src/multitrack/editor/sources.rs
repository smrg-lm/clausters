//! **The sources a multitrack's regions read, as its window knows them**: the
//! buffer, the file and the length of each take, the parts each join is made
//! of and the sequences the boxes of notes read.
//!
//! The editor resolves none of them. A caller hands them over, and a join an
//! edit mints is learned here as it lands.

use super::*;

/// **The editor's tables as one**: which buffer each source was read into, how
/// many frames each take holds, and the segments each join it knows is made of.
struct Table<'a> {
    buffers: &'a HashMap<SourceId, i64>,
    lengths: &'a HashMap<SourceId, u64>,
    takes: &'a HashMap<SourceId, clausters_document::parts::TakeFile>,
    segments: &'a HashMap<SourceId, Vec<clausters_document::file::Part>>,
    sequences: &'a HashMap<SourceId, crate::notes::Shared>,
}

impl projection::Buffers for Table<'_> {
    fn bufnum(&self, source: SourceId) -> i64 {
        projection::Buffers::bufnum(self.buffers, source)
    }

    /// A join's id is taken whether or not a buffer is behind it yet: ids are
    /// never reused, so nothing may mint one a join already has.
    fn taken(&self) -> Vec<SourceId> {
        let mut taken = projection::Buffers::taken(self.buffers);
        taken.extend(self.segments.keys().copied());
        taken.extend(self.sequences.keys().copied());
        taken
    }

    fn source(&self, bufnum: i64) -> Option<SourceId> {
        projection::Buffers::source(self.buffers, bufnum)
    }

    fn parts(&self, source: SourceId) -> Option<Vec<clausters_document::file::Part>> {
        self.segments.get(&source).cloned()
    }

    fn frames(&self, source: SourceId) -> Option<u64> {
        self.lengths.get(&source).copied()
    }

    /// A take's own; a join is read at the rate of its first part's take.
    fn rate(&self, source: SourceId) -> Option<f64> {
        let first =
            |parts: &Vec<clausters_document::file::Part>| Some(parts.first()?.source.source);
        let take = self.segments.get(&source).map_or(Some(source), first)?;
        Some(self.takes.get(&take)?.rate)
    }

    fn placed(&self, source: SourceId) -> Option<clausters_editing::notes_playback::Placement> {
        placed_in(self.sequences, source)
    }

    fn holds_sequence(&self, source: SourceId) -> bool {
        self.sequences.contains_key(&source)
    }
}

/// The sequence `source` is among `sequences`, placed as it stands now.
fn placed_in(
    sequences: &HashMap<SourceId, crate::notes::Shared>,
    source: SourceId,
) -> Option<clausters_editing::notes_playback::Placement> {
    let held = sequences.get(&source)?.lock();
    let held = held.unwrap_or_else(|e| e.into_inner());
    Some(clausters_editing::notes_playback::placed(&held))
}

/// **The sequences the boxes of notes read, held apart from the editor**:
/// what a render places its notes from while the editor is not at hand.
#[derive(Default)]
pub struct Sequences(HashMap<SourceId, crate::notes::Shared>);

impl projection::Buffers for Sequences {
    fn bufnum(&self, _source: SourceId) -> i64 {
        -1
    }

    fn source(&self, _bufnum: i64) -> Option<SourceId> {
        None
    }

    fn placed(&self, source: SourceId) -> Option<clausters_editing::notes_playback::Placement> {
        placed_in(&self.0, source)
    }
}

impl MultitrackEditor {
    /// The sequences its boxes of notes read, each as the editor shares it.
    pub(crate) fn sequences(&self) -> Sequences {
        Sequences(self.doc.sequences.clone())
    }

    /// **Where the last box over `sequence` stops playing it**, in seconds of
    /// the sequence; `None` where no box reads it.
    pub(crate) fn boxes_end(&self, sequence: &crate::notes::Shared) -> Option<f64> {
        let multitrack = self.multitrack();
        let ends = multitrack.regions().filter_map(|region| {
            let clausters_document::multitrack::Content::Window { window, .. } = &region.content
            else {
                return None;
            };
            let read = self.doc.sequences.get(&window.source.source)?;
            std::sync::Arc::ptr_eq(read, sequence).then(|| {
                window
                    .start
                    .max(window.start + region.length.get() * region.rate())
            })
        });
        ends.reduce(f64::max)
    }

    /// **Which multitrack a copy of boxes is of**: this editor's, and the
    /// document it holds, since a region names its source by the
    /// multitrack's own id and a paste reads that table only in the same one.
    pub(super) fn origin(&self) -> String {
        format!("{:016x}-{}", self.seed, self.doc.id)
    }

    /// **The file source `source` is**: the take's, or the file a sequence
    /// was read from.
    pub(super) fn located(&self, source: SourceId) -> Option<String> {
        self.doc
            .takes
            .get(&source)
            .map(|take| take.path.to_string())
            .or_else(|| self.doc.read.get(&source).map(|read| read.path.clone()))
    }

    /// **Whether file `path` is one a source of this multitrack reads**,
    /// placed or not, however the path is written.
    pub(super) fn plays_file(&self, path: &str) -> bool {
        let known = self.doc.takes.keys().chain(self.doc.read.keys());
        known
            .filter_map(|id| self.located(*id))
            .any(|held| crate::on_disk::same_file(&held, path))
    }

    /// **The source of this multitrack that is file `path`**, if one is.
    pub(super) fn holding(&self, path: &str) -> Option<SourceId> {
        let mut ids: Vec<SourceId> = self
            .doc
            .takes
            .keys()
            .chain(self.doc.read.keys())
            .copied()
            .collect();
        ids.sort_by_key(|id| id.0);
        ids.into_iter()
            .find(|id| self.located(*id).as_deref() == Some(path))
    }

    /// **Every source the window knows**: the multitrack's and the table's,
    /// what a new source is minted past -- a source nothing windows any
    /// more may still be held by an undo.
    pub fn known_sources(&self) -> Vec<SourceId> {
        let mut known: Vec<SourceId> = self.doc.sources.keys().copied().collect();
        known.extend(self.doc.takes.keys().copied());
        known.extend(self.doc.segments.keys().copied());
        known.extend(self.doc.sequences.keys().copied());
        if let Some(doc) = &self.file().doc {
            known.extend(doc.sources.keys().copied());
        }
        known
    }

    /// **The joins a caller holds**, by source -- the segments each is made
    /// of, added to the ones this editor minted itself: what a standalone host
    /// opening a multitrack with joins in it hands over.
    pub fn set_segments(
        &mut self,
        segments: HashMap<SourceId, Vec<clausters_document::file::Part>>,
    ) {
        for id in segments.keys() {
            self.number_join(*id);
        }
        self.doc.segments.extend(segments);
    }

    /// **Names a join by its own id**, as a take is named, where the
    /// application draws the takes from their files: its boxes name it by
    /// that number, and the window draws it from its list ([`Self::lists`]).
    fn number_join(&mut self, id: SourceId) {
        if !self.doc.takes.is_empty() {
            self.doc.sources.entry(id).or_insert(id.0 as i64);
        }
    }

    /// **Remembers the segments a minted join is made of**, so a join over a
    /// box that windows it reads through to its takes.
    pub(super) fn learn(&mut self, minted: &Value) {
        let Ok(made) = serde_json::from_value::<clausters_document::multitrack::edit::MintedSource>(
            minted.clone(),
        ) else {
            return;
        };
        if let clausters_document::file::Location::Segments { parts } = made.source.location {
            self.number_join(made.id);
            self.doc.segments.insert(made.id, parts);
        }
    }

    /// **What an entry recorded apart from a gesture mints and names**, as
    /// [`Self::edited`] takes it for one: each source a leg mints learned,
    /// before the legs say which joins they hold.
    pub(crate) fn hold_joins(&mut self, record: &mut Record) {
        for leg in &mut record.legs {
            let forward = leg.forward.get("edit").unwrap_or(&leg.forward).clone();
            if let Some(source) = minted(&forward) {
                self.learn(&source);
            }
            leg.holds_forward = self.joins_named(&forward);
            leg.holds_backward = self.joins_named(&leg.backward);
        }
    }

    /// **The joins an edit names**: the sources `payload` makes something read
    /// that are joins this editor knows. What a leg holds, so a join stays
    /// while an undo or a redo can still name it and comes back to be freed
    /// once none can. A take is not one of them: it is the multitrack's, loaded
    /// from a file, and outlives every edit over it.
    pub(crate) fn joins_named(&self, payload: &Value) -> Vec<u64> {
        clausters_document::multitrack::edit::intent_of(&Opaque(payload.clone()))
            .map(|intent| self.joins_in_intent(&intent))
            .unwrap_or_default()
    }

    /// Joins held by a decoded intent, before it becomes a history payload.
    pub(crate) fn joins_in_intent(&self, intent: &MultitrackIntent) -> Vec<u64> {
        intent
            .sources()
            .into_iter()
            .filter(|source| self.doc.segments.contains_key(source))
            .map(|source| source.0)
            .collect()
    }

    /// Whether `source` is a join this editor knows: one it minted, or one a
    /// multitrack it was opened with held.
    pub fn is_join(&self, source: SourceId) -> bool {
        self.doc.segments.contains_key(&source)
    }

    /// **The joins the multitrack reads now**: what a released join is checked
    /// against before it is freed, since a region still windowing it is a
    /// root the history does not know about.
    pub fn joins_read(&self) -> Vec<SourceId> {
        self.multitrack()
            .regions()
            .filter_map(|region| region.content.source())
            .filter(|source| self.doc.segments.contains_key(source))
            .collect()
    }

    /// **Forgets a join** nothing reaches any more: it leaves the editor's
    /// table with its segments, so a later edit cannot read through it.
    pub fn forget_join(&mut self, source: SourceId) {
        self.doc.segments.remove(&source);
        self.doc.sources.remove(&source);
        self.doc.lengths.remove(&source);
    }

    /// **How each sequence read from a file was read.**
    pub(crate) fn document_read(&self) -> HashMap<SourceId, crate::multitrack::sequences::Read> {
        self.doc.read.clone()
    }

    /// The sequences the multitrack opened read from their files.
    pub(crate) fn set_read(&mut self, read: HashMap<SourceId, crate::multitrack::sequences::Read>) {
        self.doc.read = read;
    }

    /// **Source `source` is read from a file now**, as `read` says: a
    /// save wrote it there.
    pub(crate) fn read_from(&mut self, source: SourceId, read: crate::multitrack::sequences::Read) {
        self.doc.read.insert(source, read);
    }

    /// **Binds source `source` to a sequence** the caller shares: a region
    /// over that source draws the sequence's notes, as it stands when drawn.
    pub fn bind_sequence(&mut self, source: SourceId, sequence: crate::notes::Shared) {
        self.doc.sequences.insert(source, sequence);
    }

    /// **The sequence the box of `region` reads**, by its source, when the
    /// box is one of notes: what its roll opens over, from a double click or
    /// from a client's `roll`.
    pub fn roll_source(&self, region: &str) -> Option<u64> {
        self.multitrack()
            .regions()
            .find(|r| r.id.0.to_string() == region)
            .and_then(|r| r.content.source())
            .filter(|source| self.doc.sequences.contains_key(source))
            .map(|source| source.0)
    }

    /// **What the box of `region` plays of `sequence`**, in the sequence's
    /// seconds, from and to: the window its roll keeps to. `None` where no
    /// region of that id reads it, in any take lane.
    pub(crate) fn plays_of(
        &self,
        region: &str,
        sequence: &crate::notes::Shared,
    ) -> Option<(f64, f64)> {
        let multitrack = self.multitrack();
        let region = multitrack
            .regions()
            .find(|r| r.id.0.to_string() == region)?;
        let source = region.content.source()?;
        let read = self.doc.sequences.get(&source)?;
        if !std::sync::Arc::ptr_eq(read, sequence) {
            return None;
        }
        let clausters_document::multitrack::Content::Window { window, .. } = &region.content else {
            return None;
        };
        let rate = match region.rate().abs() {
            0.0 => 1.0,
            rate => rate,
        };
        Some((window.start, window.start + region.length.0 * rate))
    }

    /// **The sequences bound here that no region reads**, in any take lane.
    pub fn unread_sequences(&self) -> Vec<&crate::notes::Shared> {
        if self.doc.sequences.is_empty() {
            return Vec::new();
        }
        let multitrack = self.multitrack();
        let read: std::collections::HashSet<SourceId> = multitrack
            .regions()
            .filter_map(|r| r.content.source())
            .collect();
        self.doc
            .sequences
            .iter()
            .filter(|(source, _)| !read.contains(source))
            .map(|(_, sequence)| sequence)
            .collect()
    }

    /// The sequence bound to `source`, when one is.
    pub fn sequence(&self, source: SourceId) -> Option<&crate::notes::Shared> {
        self.doc.sequences.get(&source)
    }

    /// **What each take is on disk**: the files the application reads the
    /// tracks' regions from, by source.
    pub fn set_takes(&mut self, takes: HashMap<SourceId, clausters_document::parts::TakeFile>) {
        self.doc.takes.clear();
        for (id, file) in takes {
            self.set_take(id, file);
        }
    }

    /// **The takes the window draws from their files**: each take's file and
    /// its peaks, and each join's parts over the takes' files, as the
    /// `segments` list a signal element draws, by the number its boxes name
    /// it by; `None` while the application resolved none.
    ///
    /// A join is a take like any other here: the audio editor's view of a
    /// list of parts, read from the files of the takes it is made of. One
    /// whose takes are not all resolved is left out, and its boxes draw
    /// their frames and nothing in them until they are.
    pub fn lists(&self) -> Option<Value> {
        use clausters_document::file::Part;
        if self.doc.takes.is_empty() {
            return None;
        }
        let wire_file = |file: &clausters_document::parts::TakeFile| {
            crate::audio::editor::sources::FileSource {
                path: file.path.to_string(),
                peaks: file.peaks.as_deref().unwrap_or_default().to_string(),
                frames: file.frames,
                channels: file.channels,
                rate: file.rate,
                render: false,
                version: file.version,
            }
        };
        let files: crate::audio::editor::sources::Sources = self
            .doc
            .takes
            .iter()
            .map(|(id, file)| (*id, wire_file(file)))
            .collect();
        // a part with no range reads its take whole, as a list's part names
        // its span of the file
        let spanned = |part: &Part| {
            let mut part = part.clone();
            if part.source.range.is_none() {
                let frames = self
                    .doc
                    .takes
                    .get(&part.source.source)
                    .map_or(0, |t| t.frames);
                part.source.range = Some(clausters_document::Range {
                    start: 0,
                    end: frames,
                });
            }
            part
        };
        let whole = |id: &SourceId, file: &clausters_document::parts::TakeFile| {
            vec![Part {
                source: clausters_document::SourceRef {
                    source: *id,
                    lifetime: clausters_document::Lifetime::External,
                    generation: 0,
                    range: Some(clausters_document::Range {
                        start: 0,
                        end: file.frames,
                    }),
                },
                fade_in: 0,
                fade_out: 0,
                fade_in_shape: Default::default(),
                fade_out_shape: Default::default(),
                channels: None,
            }]
        };
        let mut lists: Map<String, Value> = self
            .doc
            .takes
            .iter()
            .map(|(id, file)| {
                let list = crate::audio::editor::sources::wire_list(
                    &whole(id, file),
                    &files,
                    file.channels.max(1),
                    file.rate,
                );
                (id.0.to_string(), list)
            })
            .collect();
        for (id, parts) in &self.doc.segments {
            let mut takes = parts.iter().map(|p| self.doc.takes.get(&p.source.source));
            if takes.clone().any(|t| t.is_none()) {
                continue;
            }
            let Some(Some(first)) = takes.next() else {
                continue;
            };
            let channels = parts
                .iter()
                .filter_map(|p| self.doc.takes.get(&p.source.source))
                .map(|t| t.channels)
                .max()
                .unwrap_or(1);
            let parts: Vec<Part> = parts.iter().map(spanned).collect();
            lists.insert(
                id.0.to_string(),
                crate::audio::editor::sources::wire_list(
                    &parts,
                    &files,
                    channels.max(1),
                    first.rate,
                ),
            );
        }
        // the sums measured, which the groups' rows draw as a box its take
        for (number, file) in self.sum_files() {
            let id = SourceId(u64::MAX);
            let list = crate::audio::editor::sources::wire_list(
                &whole(&id, file),
                &[(id, wire_file(file))].into_iter().collect(),
                file.channels.max(1),
                file.rate,
            );
            lists.insert(number.to_string(), list);
        }
        Some(Value::Object(lists))
    }

    /// **The time stamp of the take `source`**, as an import read it from
    /// its file ([`crate::multitrack::import::File::stamp`]).
    pub fn set_stamp(&mut self, source: SourceId, stamp: f64) {
        self.doc.stamps.insert(source, stamp);
    }

    /// **`sources` were brought into the multitrack**, by an import, a drop, a
    /// recording or a part begun, placed or not: unsaved work, though no entry
    /// of the history has it, since an undo or a delete of the boxes that read
    /// one leaves it in the list.
    pub(crate) fn list_sources(&mut self, sources: impl IntoIterator<Item = SourceId>) {
        for source in sources {
            self.doc.removed.remove(&source);
            self.doc.listed.insert(source);
        }
    }

    /// **`sources` are placed**: one taken out of the list is in it again,
    /// whatever becomes of its boxes.
    pub(crate) fn placed_again(&mut self, sources: impl IntoIterator<Item = SourceId>) {
        for source in sources {
            if let Some(Some(entry)) = self.doc.removed.remove(&source)
                && let Some(doc) = &mut self.doc.file.doc
            {
                doc.sources.entry(source).or_insert(entry);
            }
        }
    }

    /// **Where its takes were resolved**, which is where their peaks are: the
    /// folder of its file, or the project of one with none yet.
    pub(crate) fn read_place(&self) -> crate::multitrack::sources::Place {
        use crate::multitrack::sources::Place;
        match &self.file().path {
            Some(path) => Place::of(path),
            None => Place::untitled(self.project()).unwrap_or_default(),
        }
    }

    /// How long `source` is, in frames, as its take or the file's table says.
    pub(crate) fn frames_of(&self, source: SourceId) -> Option<u64> {
        let table = self.doc.file.doc.as_ref().map(|doc| &doc.sources);
        let said = || table?.get(&source)?.frames;
        self.take(source).map(|take| take.frames).or_else(said)
    }

    /// **The sources of `table` are read from the files it names**, as
    /// `resolved` read them: their takes and their sequences the window's, and
    /// the file's own table naming them there, which is work to save.
    pub(crate) fn found(
        &mut self,
        table: std::collections::BTreeMap<SourceId, clausters_document::file::Source>,
        resolved: crate::multitrack::sources::Resolved,
    ) {
        for (id, found) in table {
            let doc = self.doc.file.doc.as_mut();
            let entry = (doc.and_then(|doc| doc.sources.get_mut(&id)))
                .or_else(|| self.doc.removed.get_mut(&id)?.as_mut());
            if let Some(entry) = entry {
                entry.location = found.location;
                if let Some(file) = resolved.takes.get(&id) {
                    entry.channels = Some(file.channels);
                    entry.frames = Some(file.frames);
                    entry.sample_rate = Some(file.rate);
                }
            }
        }
        for (id, file) in resolved.takes {
            self.set_take(id, file);
        }
        for (id, sequence) in resolved.sequences {
            self.bind_sequence(id, std::sync::Arc::new(std::sync::Mutex::new(sequence)));
        }
        for (id, read) in resolved.read {
            self.read_from(id, read);
        }
        self.dirty.set(None);
    }

    /// One take's file, resolved again (its peaks measured, or the file
    /// another now). One named before a step wrote it is told from what is put
    /// at its path later by the version it has as it lands here.
    pub fn set_take(&mut self, source: SourceId, mut file: clausters_document::parts::TakeFile) {
        if file.version == 0 {
            file.version = clausters_core::platform::files::version(&*file.path);
        }
        // a take is drawn from its file, named by its own id
        self.doc.sources.insert(source, source.0 as i64);
        self.doc.lengths.insert(source, file.frames);
        self.doc.takes.insert(source, file);
    }

    /// **What the window holds of each source**: its buffer, its length,
    /// a join's parts and a sequence, as a reading of the multitrack asks
    /// them.
    pub(crate) fn sources_table(&self) -> impl projection::Buffers + '_ {
        Table {
            buffers: &self.doc.sources,
            lengths: &self.doc.lengths,
            takes: &self.doc.takes,
            segments: &self.doc.segments,
            sequences: &self.doc.sequences,
        }
    }

    /// The parts a join this editor knows is made of.
    pub fn segments_of(&self, source: SourceId) -> Option<Vec<clausters_document::file::Part>> {
        self.doc.segments.get(&source).cloned()
    }

    /// The file a take is, when the application resolved it.
    pub fn take(&self, source: SourceId) -> Option<&clausters_document::parts::TakeFile> {
        self.doc.takes.get(&source)
    }

    /// Every take the application resolved, by its source.
    pub fn takes(&self) -> impl Iterator<Item = (SourceId, &clausters_document::parts::TakeFile)> {
        self.doc.takes.iter().map(|(id, file)| (*id, file))
    }

    /// **How wide `track` plays**, by the takes and the joins it reads.
    pub(crate) fn width_of(&self, track: &clausters_document::multitrack::Track) -> usize {
        clausters_document::multitrack::read::width_over(track, |source| {
            let of = |id| self.doc.takes.get(&id).map(|file| file.channels as usize);
            of(source).or_else(|| {
                let parts = self.doc.segments.get(&source)?;
                parts.iter().filter_map(|p| of(p.source.source)).max()
            })
        })
    }

    /// **What the tracks' readers read**: each source's shape, and what it
    /// is -- a take's file, or a join's parts over takes' files, read back to
    /// back at the rate of its first part's take. A join over a take the
    /// application has not resolved is left out, and so are the regions over
    /// it.
    pub fn read_sources(
        &self,
    ) -> (
        HashMap<SourceId, clausters_document::multitrack::read::SourceShape>,
        std::collections::BTreeMap<SourceId, clausters_document::multitrack::read::PlacedSource>,
    ) {
        use clausters_document::multitrack::read::PlacedSource;
        use clausters_document::multitrack::read::SourceShape;
        use clausters_document::parts::{FileList, Rates, Tree};
        let mut shapes = HashMap::new();
        let mut sources = std::collections::BTreeMap::new();
        for (id, file) in &self.doc.takes {
            shapes.insert(
                *id,
                SourceShape {
                    channels: file.channels as usize,
                    frames: file.frames,
                    rate: file.rate,
                },
            );
            sources.insert(*id, PlacedSource::File(file.clone()));
        }
        for (id, parts) in &self.doc.segments {
            let files: Option<std::collections::BTreeMap<SourceId, _>> = parts
                .iter()
                .map(|part| {
                    let source = part.source.source;
                    self.doc
                        .takes
                        .get(&source)
                        .map(|file| (source, file.clone()))
                })
                .collect();
            let Some(files) = files else {
                continue;
            };
            let Some(first) = parts.first().and_then(|p| files.get(&p.source.source)) else {
                continue;
            };
            let rate = first.rate;
            let channels = files.values().map(|f| f.channels).max().unwrap_or(1);
            let rates: std::collections::BTreeMap<SourceId, f64> =
                files.iter().map(|(id, f)| (*id, f.rate)).collect();
            let Ok(tree) = Tree::from_parts(
                parts,
                &Rates {
                    join: rate,
                    of: &rates,
                },
            ) else {
                continue;
            };
            let frames = tree.frames();
            shapes.insert(
                *id,
                SourceShape {
                    channels: channels as usize,
                    frames,
                    rate,
                },
            );
            sources.insert(
                *id,
                PlacedSource::Parts(FileList {
                    channels,
                    rate,
                    tree,
                    files: std::sync::Arc::new(files),
                }),
            );
        }
        (shapes, sources)
    }

    /// Which buffer each source was read into.
    pub fn set_sources(&mut self, sources: HashMap<SourceId, i64>) {
        self.doc.sources = sources;
    }

    /// How many frames each take holds. A take left out is one whose length
    /// is not known, and a join over it is not checked against it.
    pub fn set_lengths(&mut self, lengths: HashMap<SourceId, u64>) {
        self.doc.lengths = lengths;
    }

    /// **What the boxes over its bound sequences play**, placed in seconds of
    /// the multitrack (`clausters_editing::multitrack::placed_notes`): what
    /// the multitrack's playback hands its event lane.
    pub fn placed_notes(&self) -> clausters_editing::notes_playback::Placement {
        let table = self.sources_table();
        projection::placed_notes(&self.multitrack(), &table)
    }
}
