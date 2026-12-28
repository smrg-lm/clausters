//! **The multitrack's sources, listed**: every take of its table, in the
//! table's order, with how many regions read it -- the field's pool -- and
//! the inspector of the one chosen under it, left of the tracks.
//!
//! The list is [`crate::file_list`]'s view with the multitrack's
//! properties: its rows are carried onto the tracks as `"sources"`, several
//! at once, and the multitrack's element reports where they were let go
//! (`"dropped"`), which this editor turns into a placement for its holder
//! ([`Placing`]); a carry of `"files"` is an import there. A double click
//! opens the file in the audio editor. The inspector is
//! [`crate::inspector`], the audio editor's own.

use super::*;
use crate::file_list::{Column, List, Row, Shape};
use clausters_core::analysis::statistics::Report;
use clausters_document::file::{Location, Source};
use clausters_document::multitrack::import::Imported;
use clausters_document::timebase::Second;

/// The list of the sources, View > Sources.
pub const SOURCES_PANEL: &str = "sources";
/// The verb that measures the chosen source's statistics.
pub const ANALYZE_VERB: &str = "analyze";
/// The list's name among the window's widgets.
pub const LIST_NAME: &str = "sources";

/// **The multitrack's list**: the mark, the name, the regions that read it
/// and its shape, several rows chosen at once, carried as its sources.
const LIST: List = List {
    name: LIST_NAME,
    title: "Name",
    columns: &[Column::Mark, Column::Name, Column::Used, Column::Info],
    multiple: true,
    carry: Some(("sources", "music")),
    takes: crate::kinds::AUDIO,
    menus: Some(crate::chrome::App::Multitrack),
    deletes: true,
};

/// The mark of a file that is not where the multitrack says it is.
const MISSING: &str = "!";
/// The mark of a file outside the multitrack's folder.
const OUTSIDE: &str = "*";

/// **Every widget of the list and its inspector, by name**, for the holder
/// to number with the dialogs'.
#[must_use]
pub fn names() -> Vec<String> {
    let mut names = vec![LIST_NAME.to_string()];
    names.extend(crate::inspector::names());
    names
}

/// **Sources to place on the tracks**: a drop of the list's rows, or a
/// client's `place`. The first on `track` (by id), each further one on the
/// track below, a new track where there is none; all at `at`, in seconds.
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
pub struct Placing {
    /// The sources, in order.
    pub sources: Vec<SourceId>,
    /// Where they start, in seconds: the window's mark when not said.
    #[serde(default)]
    pub at: Option<f64>,
    /// The track the first lands on; none puts every one on a new track at
    /// the end.
    #[serde(default)]
    pub track: Option<u64>,
}

/// A file's name without its folder and its extension.
fn stem(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    name.rsplit_once('.')
        .map_or(name, |(stem, _)| stem)
        .to_string()
}

/// How many uses each source has: none where a source is not there.
type Uses = std::collections::BTreeMap<SourceId, usize>;

/// What an edit moves of the list: how many regions read each source, and how
/// long each sequence sounds.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Told {
    uses: Uses,
    lengths: Vec<Option<f64>>,
}

impl MultitrackEditor {
    /// **The takes and the sequences of the table, in its order**, and the
    /// files of it that are not there, but the ones taken out of it.
    pub(super) fn listed(&self) -> Vec<SourceId> {
        let held = self.doc.takes.keys().chain(self.doc.sequences.keys());
        let mut sources: Vec<SourceId> = held.copied().collect();
        sources.extend(self.missing().map(|(id, ..)| id));
        let uses = self.uses();
        sources.retain(|id| !self.doc.is_out(*id, &uses));
        sources.sort();
        sources
    }

    /// **The files of the table that did not open**, each with its path as
    /// the table names it: no take and no sequence was read from one, which a
    /// save goes on naming.
    fn missing(&self) -> impl Iterator<Item = (SourceId, &str, &Source)> {
        let table = self.doc.file.doc.as_ref().map(|doc| &doc.sources);
        // and one taken out, saved so, that a box brought back reads
        let taken_out = (self.doc.removed.iter())
            .filter(move |(id, _)| table.is_none_or(|table| !table.contains_key(id)))
            .filter_map(|(id, entry)| Some((id, entry.as_ref()?)));
        table
            .into_iter()
            .flatten()
            .chain(taken_out)
            .filter_map(|(id, source)| match &source.location {
                Location::File { path }
                    if !self.doc.takes.contains_key(id) && !self.doc.sequences.contains_key(id) =>
                {
                    Some((*id, path.as_str(), source))
                }
                _ => None,
            })
    }

    /// **The sources whose file is not there**, each with where it was: the
    /// ones that did not open, and the ones whose file went since.
    pub(crate) fn gone_files(
        &self,
        place: &crate::multitrack::sources::Place,
    ) -> Vec<(SourceId, String)> {
        let there = |path: &str| clausters_core::platform::files::exists(path);
        let takes = self.doc.takes.iter().map(|(id, file)| (*id, &*file.path));
        let read = self.doc.read.iter().map(|(id, read)| (*id, &*read.path));
        let went = takes.chain(read).filter(|(_, path)| !there(path));
        let mut gone: Vec<_> = (self.missing())
            .map(|(id, path, _)| (id, place.located(path)))
            .chain(went.map(|(id, path)| (id, path.to_string())))
            .collect();
        let uses = self.uses();
        gone.retain(|(id, _)| !self.doc.is_out(*id, &uses));
        gone.sort();
        gone
    }

    /// How many uses each source has ([`DocumentState::uses`]).
    pub(super) fn uses(&self) -> Uses {
        self.doc.uses()
    }

    /// How long the sequence `source` is sounds, in seconds, where it is one.
    fn sequence_seconds(&self, source: SourceId) -> Option<f64> {
        let held = self.doc.sequences.get(&source)?.lock();
        let held = held.unwrap_or_else(|e| e.into_inner());
        Some(crate::multitrack::import::sounding(&held))
    }

    /// What `sequence` is called, where a source of the multitrack is that one.
    pub(crate) fn called(&self, sequence: &crate::notes::Shared) -> Option<String> {
        let mut held = self.doc.sequences.iter();
        held.find(|(_, one)| std::sync::Arc::ptr_eq(one, sequence))
            .map(|(source, _)| self.sequence_name(*source))
    }

    /// What `source` is called, as its row of the list says.
    pub(super) fn source_name(&self, source: SourceId) -> String {
        if self.doc.sequences.contains_key(&source) {
            return self.sequence_name(source);
        }
        let missing = || self.missing().find(|(id, ..)| *id == source);
        match self.take(source) {
            Some(take) => stem(&take.path),
            None => missing().map_or_else(|| format!("source {}", source.0), |(_, p, _)| stem(p)),
        }
    }

    /// What the sequence `source` is called: its file's name, or, where it has
    /// none yet, that of the first box that reads it.
    fn sequence_name(&self, source: SourceId) -> String {
        if let Some(read) = self.doc.read.get(&source) {
            return stem(&read.path);
        }
        let multitrack = self.multitrack();
        (multitrack.regions())
            .filter(|region| region.content.source() == Some(source))
            .find_map(|region| region.name.clone())
            .unwrap_or_else(|| format!("sequence {}", source.0))
    }

    /// The multitrack's place, where it has one.
    fn place(&self) -> Option<crate::multitrack::sources::Place> {
        let file = self.file();
        let saved = match (&file.save_to, &file.path) {
            (Some(Some(path)), _) | (None, Some(path)) => Some(path.clone()),
            _ => None,
        };
        match saved {
            Some(path) => Some(crate::multitrack::sources::Place::of(&path)),
            None => crate::multitrack::sources::Place::untitled(self.project()),
        }
    }

    /// **The list's rows**: a take or a sequence each, in the table's order.
    #[must_use]
    pub fn source_rows(&self) -> Vec<Row> {
        let place = self.place();
        let uses = self.uses();
        self.sources_told.replace(Some(self.sources_moved()));
        let marked = |path: &str| {
            if !clausters_core::platform::files::exists(path) {
                MISSING
            } else if place.as_ref().is_some_and(|p| !p.holds(path)) {
                OUTSIDE
            } else {
                ""
            }
        };
        let missing: std::collections::BTreeMap<_, _> = (self.missing())
            .map(|(id, path, source)| (id, (path, source)))
            .collect();
        self.listed()
            .into_iter()
            .filter_map(|source| {
                if let Some((path, table)) = missing.get(&source) {
                    let shape = (table.sample_rate.zip(table.channels).zip(table.frames)).map(
                        |((rate, channels), frames)| Shape {
                            rate,
                            format: None,
                            channels,
                            frames,
                        },
                    );
                    return Some(Row {
                        key: json!(source.0),
                        mark: MISSING.to_string(),
                        name: stem(path),
                        used: Some(uses.get(&source).copied().unwrap_or(0)),
                        shape,
                        item: json!({"source": source.0, "seconds": 0.0}),
                    });
                }
                if let Some(seconds) = self.sequence_seconds(source) {
                    let mark = (self.doc.read.get(&source)).map_or("", |read| marked(&read.path));
                    return Some(Row {
                        key: json!(source.0),
                        mark: mark.to_string(),
                        name: self.sequence_name(source),
                        used: Some(uses.get(&source).copied().unwrap_or(0)),
                        shape: None,
                        item: json!({"source": source.0, "seconds": seconds}),
                    });
                }
                let take = self.take(source)?;
                let path: &str = &take.path;
                let mark = marked(path);
                let seconds = if take.rate > 0.0 {
                    take.frames as f64 / take.rate
                } else {
                    0.0
                };
                Some(Row {
                    key: json!(source.0),
                    mark: mark.to_string(),
                    name: stem(path),
                    used: Some(uses.get(&source).copied().unwrap_or(0)),
                    shape: Some(Shape {
                        rate: take.rate,
                        format: None,
                        channels: take.channels,
                        frames: take.frames,
                    }),
                    item: json!({"source": source.0, "seconds": seconds}),
                })
            })
            .collect()
    }

    /// The rows chosen, by index, as the list shows them.
    fn chosen_rows(&self, rows: &[Row]) -> Vec<usize> {
        rows.iter()
            .enumerate()
            .filter(|(_, row)| {
                row.key
                    .as_u64()
                    .is_some_and(|k| self.chosen.contains(&SourceId(k)))
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// **What the inspector shows of `source`**, a take of the table.
    #[must_use]
    pub fn source_info(&self, source: SourceId) -> Option<crate::inspector::Inspected> {
        let take = self.take(source)?;
        let path: &str = &take.path;
        let shape = Shape {
            rate: take.rate,
            format: None,
            channels: take.channels,
            frames: take.frames,
        };
        Some(crate::inspector::Inspected::read(
            Some(path),
            &stem(path),
            shape,
            None,
        ))
    }

    /// **The statistics of `source`**, when a measure ran over the file it
    /// reads now.
    #[must_use]
    pub fn source_statistics(&self, source: SourceId) -> Option<&Report> {
        let take = self.take(source)?;
        self.statistics
            .get(&source)
            .filter(|(file, _)| file.path == take.path && file.version == take.version)
            .map(|(_, report)| report)
    }

    /// **The statistics measured over `source`**, kept with the file they
    /// read.
    pub fn set_statistics(&mut self, source: SourceId, report: Report) {
        if let Some(take) = self.take(source) {
            let file = take.clone();
            self.statistics.insert(source, (file, report));
        }
    }

    /// The source the inspector shows: the first chosen that is a take.
    #[must_use]
    pub fn inspected_source(&self) -> Option<SourceId> {
        self.chosen
            .iter()
            .copied()
            .find(|s| self.take(*s).is_some())
    }

    /// Whether the list is shown.
    #[must_use]
    pub fn sources_panel(&self) -> bool {
        self.sources_panel
    }

    /// **What the sources' panel shows**: the list and the inspector under
    /// it, when the list is shown and the holder numbered its widgets.
    pub(super) fn sources_contents(&self) -> Option<Vec<Value>> {
        if !self.sources_panel || !self.has_document() {
            return None;
        }
        let id = *self.dialogs.ids.get(LIST_NAME)?;
        let rows = self.source_rows();
        let chosen = self.chosen_rows(&rows);
        let list = LIST.table(id, &rows, &chosen);
        let source = self.inspected_source();
        let file = source.and_then(|s| self.source_info(s));
        let inspector = crate::inspector::panel(
            &self.dialogs.ids,
            crate::inspector::Shown {
                file: file.as_ref(),
                report: source.and_then(|s| self.source_statistics(s)),
            },
        );
        Some(vec![crate::inspector::under(list, inspector)])
    }

    /// **What the list and the inspector are corrected with**, when what
    /// they show moved: the rows, the choice and the file chosen.
    #[must_use]
    pub fn sources_corrections(&self) -> Vec<Correction> {
        if !self.sources_panel || !self.has_document() {
            return Vec::new();
        }
        let Some(&id) = self.dialogs.ids.get(LIST_NAME) else {
            return Vec::new();
        };
        let rows = self.source_rows();
        let chosen = self.chosen_rows(&rows);
        let mut corrections = vec![Correction {
            widget: i64::from(id),
            props: LIST.props(&rows, &chosen),
        }];
        let source = self.inspected_source();
        let file = source.and_then(|s| self.source_info(s));
        corrections.extend(crate::inspector::corrections(
            &self.dialogs.ids,
            crate::inspector::Shown {
                file: file.as_ref(),
                report: source.and_then(|s| self.source_statistics(s)),
            },
        ));
        corrections
    }

    /// What an edit moves of the list, as it stands.
    fn sources_moved(&self) -> Told {
        Told {
            uses: self.uses(),
            lengths: (self.doc.sequences.keys())
                .map(|source| self.sequence_seconds(*source))
                .collect(),
        }
    }

    /// [`Self::sources_corrections`] where an edit moved what the list says:
    /// the boxes that read a source, or how long a sequence is.
    pub(super) fn sources_followed(&self) -> Vec<Correction> {
        if !self.sources_panel
            || !self.has_document()
            || self.sources_told.borrow().as_ref() == Some(&self.sources_moved())
        {
            return Vec::new();
        }
        self.sources_corrections()
    }

    /// **The sources placed as regions**: each a window onto its whole take
    /// or sequence, named after its file, as an import places its files.
    pub fn placed(&self, sources: &[SourceId]) -> Result<Vec<Imported>, String> {
        sources
            .iter()
            .map(|source| {
                if let Some(seconds) = self.sequence_seconds(*source) {
                    return Ok(Imported {
                        source: *source,
                        start: 0.0,
                        duration: seconds,
                        length: Second(seconds),
                        name: Some(self.sequence_name(*source)),
                        channels: None,
                    });
                }
                let take = self.take(*source).ok_or_else(|| {
                    let mut missing = self.missing();
                    match missing.find(|(id, ..)| id == source) {
                        Some((_, path, _)) => format!("{path} is not there"),
                        None => format!("source {} is not in the multitrack", source.0),
                    }
                })?;
                let seconds = if take.rate > 0.0 {
                    take.frames as f64 / take.rate
                } else {
                    0.0
                };
                Ok(Imported {
                    source: *source,
                    start: 0.0,
                    duration: seconds,
                    length: Second(seconds),
                    name: Some(stem(&take.path)),
                    channels: Some(take.channels as usize),
                })
            })
            .collect()
    }

    /// **A widget of the list or of its inspector spoke**: a choice moves
    /// what the inspector shows, a double click opens the file in the audio
    /// editor and a sequence in the roll, the button measures. `None` for a widget that is neither.
    pub(super) fn sources_event(
        &mut self,
        widget: i64,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> Option<(Option<String>, Vec<Correction>)> {
        let name = self.dialogs.name(widget)?.to_string();
        if name == LIST_NAME {
            let rows = self.source_rows();
            let picked: Vec<SourceId> = crate::file_list::chosen(&rows, values)
                .iter()
                .filter_map(|row| row.key.as_u64().map(SourceId))
                .collect();
            return Some(match tag {
                "select" => {
                    self.chosen = picked;
                    (None, self.sources_corrections())
                }
                "activate" => {
                    let source = picked.first();
                    let why = source.and_then(|source| self.open_source(*source, out));
                    (why, Vec::new())
                }
                // asked, as its menu's removal is
                "delete" => {
                    self.chosen = picked;
                    self.source_verb(REMOVE_SOURCES_VERB, &[], out)
                }
                _ => (None, Vec::new()),
            });
        }
        if name == crate::inspector::ANALYZE {
            return Some(if crate::panels::clicked(tag) {
                self.analyze_chosen(out)
            } else {
                (None, Vec::new())
            });
        }
        // the inspector's tables are read, never written
        name.starts_with(crate::inspector::PREFIX)
            .then(|| (None, Vec::new()))
    }

    /// **The chosen source measured**, its holder asked to: the button and
    /// the menu's entry.
    pub(super) fn analyze_chosen(
        &mut self,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        match self.inspected_source() {
            Some(source) => {
                out.analyze = Some(source);
                (None, Vec::new())
            }
            None if self.chosen.is_empty() => {
                (Some("choose a source in the list first".into()), Vec::new())
            }
            None => (
                Some("statistics are measured over a sound file".into()),
                Vec::new(),
            ),
        }
    }

    /// **Sound files let go over the list**: imported into the sources
    /// only, on no track, as the import's *In the sources only* does.
    pub(super) fn dropped_on_list(
        &mut self,
        values: &[Value],
        out: &mut Outcome,
    ) -> Option<String> {
        let paths = crate::kinds::dropped_files(values);
        if paths.is_empty() {
            return Some("only sound files are taken here".into());
        }
        out.import = Some(super::super::import::Request {
            kind: super::super::import::Kind::Audio,
            paths,
            at: None,
            end: None,
            track: None,
            copy: false,
            split: true,
            tempo: None,
            place: false,
        });
        None
    }

    /// **The list shown or hidden**: the window is drawn again with it.
    /// **A carry let go over the tracks** (`"dropped" kind items place`):
    /// the multitrack's own sources, placed; files, imported there. The
    /// track is named by its id, `null` under the last one.
    pub(super) fn dropped_on_tracks(
        &mut self,
        values: &[Value],
        out: &mut Outcome,
    ) -> Option<String> {
        let kind = values.first().map(crate::turn::text).unwrap_or_default();
        let read = |i: usize| -> Value {
            values
                .get(i)
                .and_then(Value::as_str)
                .and_then(|s| serde_json::from_str(s).ok())
                .unwrap_or(Value::Null)
        };
        let (items, place) = (read(1), read(2));
        let at = place["at"].as_f64().unwrap_or(0.0).max(0.0);
        let track = place["track"].as_str().and_then(|t| t.parse::<u64>().ok());
        match kind.as_str() {
            "sources" => {
                let sources: Vec<SourceId> = items
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|item| item["source"].as_u64().map(SourceId))
                    .collect();
                if sources.is_empty() {
                    return Some("nothing was carried".into());
                }
                out.place = Some(Box::new(Placing {
                    sources,
                    at: Some(at),
                    track,
                }));
                None
            }
            "files" => {
                use super::super::import::{Kind as Of, Request};
                let paths: Vec<String> = items
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|p| p.as_str().map(str::to_string))
                    .collect();
                let midi = |p: &String| {
                    let extension = p.rsplit_once('.').map_or("", |(_, e)| e).to_lowercase();
                    dialogs::MIDI
                        .iter()
                        .any(|kind| kind.extensions.contains(&extension.as_str()))
                };
                let kind = if paths.iter().all(midi) {
                    Of::Midi
                } else if paths.iter().any(midi) {
                    return Some("drop sound files or MIDI files, one kind at a time".into());
                } else {
                    Of::Audio
                };
                out.import = Some(Request {
                    kind,
                    paths,
                    at: Some(at),
                    end: None,
                    track,
                    copy: false,
                    split: true,
                    tempo: None,
                    place: true,
                });
                None
            }
            _ => Some(format!("a carry of {kind} is not placed here")),
        }
    }
}
