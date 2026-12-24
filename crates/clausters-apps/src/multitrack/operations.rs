//! Typed multitrack work over the shared application runtime.
//!
//! Each delta names the multitrack binding and the files it measured. A reply
//! cannot attach peaks to another multitrack, even when source ids are reused.
use super::editor::{MultitrackEditor, Outcome};
use crate::application::{
    histories::Object,
    operations::{Access, Batch, Operation, Result as IoResult, Target},
    services::{Application, Completion, Services},
};
use clausters_document::file::Location;
use clausters_document::{SourceId, parts::TakeFile};

use crate::multitrack::file::MultitrackFile;
use clausters_editing::apply::Step;

/// MultitrackFile work decoded by the application before preparation.
#[derive(Debug)]
pub struct Request {
    /// Original multitrack and endpoint.
    pub target: Target,
    /// Domain work decoded before entering the runtime.
    pub command: Command,
}

/// **A multitrack as its holder keeps it**: what a window hands the client
/// that opened it when it lets the multitrack go (closed, or another one
/// in its place), and what a window opens from again. The checkpoint
/// belongs to the contents, apart from the path.
#[derive(Clone, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct Snapshot {
    /// Current contents, including source locations and shared sequences.
    #[serde(rename = "file")]
    pub doc: MultitrackFile,
    /// Last confirmed destination, or none for an untitled multitrack.
    pub path: Option<String>,
    /// The confirmed checkpoint, kept through changes not saved yet.
    pub saved: Option<MultitrackFile>,
    /// How each sequence read from a file was read
    /// ([`super::sequences::Read`]), so a save after the multitrack is opened
    /// again still writes only what was edited.
    #[serde(default)]
    pub read: std::collections::HashMap<SourceId, super::sequences::Read>,
}

/// A prepared multitrack snapshot, retained through storage confirmation.
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    /// Contents written, before paths are made relative to the destination.
    pub doc: MultitrackFile,
    /// Destination confirmed only after storage succeeds.
    pub path: String,
    /// What waits for this save to be confirmed: the window's close, or a
    /// change of its multitrack.
    pub then: Option<crate::closing::Leaving>,
    /// A successful Save as replaces an explicit default destination.
    pub save_as: bool,
    /// **The sequence files the save writes**, beside the multitrack: decided
    /// as it is prepared ([`super::sequences::externalized`]), and how the
    /// sources are read from then on once the save is confirmed.
    pub sequences: Vec<super::sequences::Written>,
}

/// A multitrack read and resolved by the host, ready for one binding transition.
#[derive(Debug)]
pub struct Opened {
    /// The file's contents.
    pub doc: MultitrackFile,
    /// Files, joins and sequences resolved before publication.
    pub resolved: super::sources::Resolved,
}

/// Typed multitrack work; the runtime knows none of these domain variants.
#[derive(Debug)]
pub enum Command {
    /// Start a new empty multitrack with no path.
    New,
    /// Unbind the multitrack without closing the window.
    Unbind,
    /// Publish a completely read multitrack and a new source binding.
    Open(Box<Opened>),
    /// Prepare this member's participation in the common history walk.
    Restore,
    /// Each source, its output and the existing measure step.
    Measure(Vec<(SourceId, String, Step)>),
    /// Store an immutable document and confirm its captured checkpoint.
    Save(Box<Saved>),
    /// **Files brought in**: the steps that make the files their takes
    /// read carried out, and the takes then the window's, for the import
    /// to be placed ([`super::import`]).
    Import(Box<super::import::Importing>),
    /// **A source's statistics measured** into a file of the window's
    /// working folder, for the inspector: the multitrack is as it was.
    Analyze(SourceId),
    /// **A render**: its scores rendered, the sources it made the
    /// window's takes, and then what lands on the multitrack
    /// ([`super::rendering`]).
    Render(Box<super::rendering::Rendering>),
}

#[derive(Debug)]
enum Change {
    New,
    Unbind,
    Open(Box<Opened>),
    Restore,
    Measure(Vec<(SourceId, TakeFile, String)>),
    Save(Box<Saved>),
    Import(Box<super::import::Importing>),
    Analyze(SourceId, TakeFile, String),
    Render(Box<super::rendering::Rendering>),
}

/// A multitrack delta, unpublished until its dependencies settle.
#[derive(Debug)]
pub struct Commit {
    target: Target,
    binding_generation: u64,
    change: Change,
}

impl Application for MultitrackEditor {
    type Command = Request;
    type Commit = Commit;
    type Outcome = Outcome;

    fn prepare(&self, request: Request, _services: &Services) -> Result<Operation<Commit>, String> {
        if request.target.object != self.document_binding() {
            return Err("the multitrack binding changed before preparation".into());
        }
        let mut sources = Vec::new();
        let mut batches = Vec::new();
        let mut access = Access::Snapshot(0);
        let change = match request.command {
            Command::New => {
                access = Access::Write;
                Change::New
            }
            Command::Unbind => {
                access = Access::Write;
                Change::Unbind
            }
            Command::Open(opened) => {
                access = Access::Write;
                Change::Open(opened)
            }
            Command::Restore => {
                access = Access::Write;
                Change::Restore
            }
            Command::Measure(measured) => {
                for (id, peaks, step) in measured {
                    let file = self.take(id).ok_or("the measured source is absent")?;
                    sources.push((id, file.clone(), peaks));
                    batches.push(Batch {
                        member: request.target.member,
                        server: request.target.server,
                        steps: vec![step],
                    });
                }
                Change::Measure(sources)
            }
            Command::Analyze(source) => {
                let file = self.take(source).ok_or("the measured source is absent")?;
                let folder = self
                    .workspace()
                    .ok_or("a multitrack that measures needs a working folder")?;
                let to = format!(
                    "{folder}/source-{}-statistics-{}.json",
                    source.0,
                    self.document_binding()
                );
                batches.push(Batch {
                    member: request.target.member,
                    server: request.target.server,
                    steps: vec![Step::Measure {
                        path: file.path.to_string(),
                        peaks: String::new(),
                        statistics: to.clone(),
                        label: crate::audio::renders::operation("analyze"),
                    }],
                });
                Change::Analyze(source, file.clone(), to)
            }
            Command::Import(importing) => {
                // the files are made before any of them is the window's
                access = Access::Write;
                let makes = importing.makes();
                if !makes.is_empty() {
                    batches.push(Batch {
                        member: request.target.member,
                        server: request.target.server,
                        steps: makes,
                    });
                }
                Change::Import(importing)
            }
            Command::Render(rendering) => {
                // what lands is written against the multitrack it lands on;
                // a sum measured lands on none, and is heard and edited over
                if !matches!(rendering.asked, super::rendering::Asked::MeasureSum { .. }) {
                    access = Access::Write;
                }
                if !rendering.steps.is_empty() {
                    batches.push(Batch {
                        member: request.target.member,
                        server: request.target.server,
                        steps: rendering.steps.clone(),
                    });
                }
                Change::Render(rendering)
            }
            Command::Save(mut saved) => {
                let place = super::sources::Place::of(&saved.path);
                if let Some(path) = &self.file().path {
                    let from = super::sources::Place::of(path);
                    super::sources::moved(&mut saved.doc.file, &from, &place);
                }
                let mut doc = saved.doc.clone();
                // a sequence only an undone import minted is not the file's:
                // no box names it and the multitrack did not hold it
                let named: std::collections::HashSet<SourceId> = doc
                    .multitrack
                    .regions()
                    .filter_map(|region| region.content.source())
                    .collect();
                let held = self.file().doc.as_ref().map(|s| &s.sources);
                doc.file.sources.retain(|id, source| {
                    !matches!(source.location, Location::Events { .. })
                        || named.contains(id)
                        || held.is_some_and(|held| held.contains_key(id))
                });
                let sequences = super::sequences::externalized(
                    &mut doc.file,
                    &place,
                    &self.document_read(),
                    &|path| clausters_core::platform::files::exists(path),
                );
                let written = super::sources::written(doc, &place);
                let contents = serde_json::to_vec_pretty(&written).map_err(|e| e.to_string())?;
                let mut steps = Vec::with_capacity(sequences.len() + 1);
                for file in &sequences {
                    if let Some(parent) = std::path::Path::new(&file.path).parent() {
                        let _ = clausters_core::platform::files::create_dir_all(parent);
                    }
                    steps.push(Step::Store {
                        path: file.path.clone(),
                        contents: file.contents.clone(),
                    });
                }
                steps.push(Step::Store {
                    path: saved.path.clone(),
                    contents,
                });
                saved.sequences = sequences;
                batches.push(Batch {
                    member: request.target.member,
                    server: request.target.server,
                    steps,
                });
                Change::Save(saved)
            }
        };
        Ok(Operation {
            target: request.target,
            additional_targets: Vec::new(),
            // The source files are immutable. Navigation or a replacement
            // multitrack may proceed while their summaries are being measured.
            access,
            batches,
            allocations: Vec::new(),
            reads: Vec::new(),
            commit: Commit {
                target: request.target,
                binding_generation: self.binding_generation(),
                change,
            },
        })
    }

    fn commit(&mut self, delta: Commit, services: &mut Services) -> Completion<Outcome> {
        let source_changed = match &delta.change {
            Change::Measure(sources) => sources
                .iter()
                .any(|(id, file, _)| self.take(*id) != Some(file)),
            Change::Analyze(id, file, _) => self.take(*id) != Some(file),
            Change::New
            | Change::Unbind
            | Change::Open(_)
            | Change::Restore
            | Change::Save(_)
            | Change::Import(_)
            | Change::Render(_) => false,
        };
        if self.document_binding() != delta.target.object
            || self.binding_generation() != delta.binding_generation
            || source_changed
        {
            return self.abort(
                delta,
                IoResult::Failed("the multitrack or source changed before confirmation".into()),
                0,
                services,
            );
        }
        let mut outcome = Outcome::default();
        match delta.change {
            Change::New => {
                outcome.released = self.replace_document_binding().map(Box::new);
                self.set_checkpoint(Some(self.document_snapshot()));
            }
            Change::Unbind => outcome.released = self.unbind_document().map(Box::new),
            Change::Open(opened) => {
                outcome.released = self.replace_document_binding().map(Box::new);
                self.set_multitrack(opened.doc.multitrack);
                self.set_takes(opened.resolved.takes);
                self.set_segments(opened.resolved.segments);
                self.set_read(opened.resolved.read);
                for (source, sequence) in opened.resolved.sequences {
                    self.bind_sequence(
                        source,
                        std::sync::Arc::new(std::sync::Mutex::new(sequence)),
                    );
                }
            }
            Change::Restore => {}
            Change::Measure(sources) => {
                for (id, mut file, peaks) in sources {
                    file.peaks = Some(peaks.as_str().into());
                    self.set_take(id, file);
                }
            }
            Change::Analyze(id, _, to) => {
                match clausters_core::analysis::statistics::Report::read(&to) {
                    Ok(report) => {
                        outcome.analyzed = Some(Box::new(report.to_json()));
                        self.set_statistics(id, report);
                    }
                    // a report that does not read publishes nothing
                    Err(_) => {
                        return Completion {
                            committed: false,
                            outcome: Outcome::default(),
                            recovery: Vec::new(),
                            returned: Vec::new(),
                        };
                    }
                }
            }
            Change::Save(saved) => {
                // a sequence written is read from its file from then on
                for file in &saved.sequences {
                    self.read_from(
                        file.source,
                        super::sequences::Read {
                            path: file.path.clone(),
                            sequence: file.sequence.clone(),
                        },
                    );
                }
                outcome.saved = Some(saved);
            }
            Change::Import(importing) => {
                for file in &importing.files {
                    match &file.held {
                        super::import::Held::Take(take) => {
                            self.set_take(file.source, take.clone());
                            if let Some(stamp) = file.stamp {
                                self.set_stamp(file.source, stamp);
                            }
                        }
                        super::import::Held::Sequence { sequence, read } => {
                            self.bind_sequence(
                                file.source,
                                std::sync::Arc::new(std::sync::Mutex::new((**sequence).clone())),
                            );
                            if let Some(read) = read {
                                self.read_from(file.source, (**read).clone());
                            }
                        }
                    }
                }
                outcome.imported = Some(importing);
            }
            Change::Render(rendering) => {
                for made in &rendering.made {
                    if let Some(source) = made.source {
                        self.set_take(source, made.file.clone());
                    }
                }
                outcome.rendered = Some(rendering);
            }
        }
        // a multitrack let go of takes its order with it: one file per
        // window, and nothing walks a multitrack nobody holds
        if let Some(released) = &outcome.released {
            services.histories.close_order(Object {
                member: delta.target.member,
                id: released.id,
            });
        }
        Completion {
            committed: true,
            outcome,
            recovery: Vec::new(),
            returned: Vec::new(),
        }
    }

    fn abort(
        &mut self,
        _delta: Commit,
        _result: IoResult,
        _completed_batches: usize,
        _services: &mut Services,
    ) -> Completion<Outcome> {
        // Summaries are caches beside user-owned sources. A partial cache
        // may be reused on the next open, but is never published on failure.
        Completion {
            committed: false,
            outcome: Outcome::default(),
            recovery: Vec::new(),
            returned: Vec::new(),
        }
    }
}
