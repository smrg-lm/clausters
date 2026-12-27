//! **A multitrack's sources, resolved where the application reads them**: each
//! take's file and its header, each join's parts, and the peaks a box is
//! drawn from -- read through the core's file layer, which is the disk
//! natively and the page's own storage in a tab.
//!
//! A multitrack's table says where each source is ([`Location`]). A file named
//! by a relative path is in the multitrack's folder, which is what makes the
//! folder movable; an absolute one is the user's own, which a multitrack never
//! copies or rewrites. **The peaks of a take are kept in the multitrack's
//! folder** (`peaks/`), never beside the user's file: opening a multitrack
//! again reads them and reads no sample, and one that is missing, or of the file
//! as it was before something wrote it anew (`made_of`), is measured once, by
//! a render, while the window is already open.

use std::collections::HashMap;

use clausters_core::analysis::peaks::FileHead;
use clausters_core::formats::project::Project;
use clausters_core::platform::files;
use clausters_document::SourceId;
use clausters_document::file::{Location, Part};
use clausters_document::parts::TakeFile;

use crate::multitrack::file::MultitrackFile;
use clausters_editing::apply::Step;

use crate::takes::Header;

/// The folder a multitrack's peaks are kept in, inside its own.
pub const PEAKS: &str = "peaks";

/// **A multitrack's sources as the application reads them.**
#[derive(Debug, Default)]
pub struct Resolved {
    /// Each take's file, its header read; its peaks named when they are
    /// there to read.
    pub takes: HashMap<SourceId, TakeFile>,
    /// Each join's parts.
    pub segments: HashMap<SourceId, Vec<Part>>,
    /// Each sequence of events the multitrack holds, which its boxes of notes
    /// read.
    pub sequences: HashMap<SourceId, clausters_document::events::EventSequence>,
    /// **How each sequence read from a file was read**: the file and what it
    /// held, which tells a save whether it was edited
    /// ([`super::sequences`]).
    pub read: HashMap<SourceId, super::sequences::Read>,
    /// The renders that measure the peaks a take has not got yet, each with
    /// the source it is for and where it writes.
    pub measure: Vec<(SourceId, String, Step)>,
    /// What each score read as a sequence says that the sequence does not,
    /// said ([`crate::file::unread_said`]).
    pub unread: Vec<String>,
    /// The sources that are not there, and why.
    pub unresolved: Vec<(SourceId, String)>,
}

/// **Where a multitrack is**: the folder its file is in, which its relative
/// paths are read from, and the one it keeps its own files in, `audio/`,
/// `sequences/` and `peaks/`.
///
/// They are the file's folder, both, unless the file is in a project: what it
/// keeps is then the project's, so two multitracks of a project share a take
/// and its peaks. Which project is the file's own ([`Place::of`]), not the one
/// the program is in, so every program that writes the file writes the same.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Place {
    /// The folder of the multitrack's file; empty while it has none.
    folder: String,
    /// The project's folder, when it is in one.
    project: Option<String>,
}

impl Place {
    /// The place of the multitrack whose file is at `path`.
    #[must_use]
    pub fn of(path: &str) -> Place {
        let folder = std::path::Path::new(path)
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        if folder.is_empty() {
            return Place::default();
        }
        let project = Project::of_file(std::path::Path::new(path));
        Place {
            // in a project the folder is as plain as the project's, which it
            // is compared with
            folder: match &project {
                Some(_) => plain(&folder),
                None => folder,
            },
            project: project.map(|p| p.root().to_string_lossy().into_owned()),
        }
    }

    /// The place of a multitrack with no file yet in the project at `root`;
    /// none has a place outside one.
    #[must_use]
    pub fn untitled(root: Option<&str>) -> Option<Place> {
        root.map(|root| Place {
            folder: String::new(),
            project: Some(root.to_string()),
        })
    }

    /// A place in `folder`, in the project at `project` when the caller found
    /// one: what a client says, and a window's working folder.
    #[must_use]
    pub fn at(folder: &str, project: Option<&str>) -> Place {
        Place {
            folder: folder.to_string(),
            project: project.map(str::to_string),
        }
    }

    /// The folder its own files are kept in, in folders of their own.
    fn root(&self) -> &str {
        self.project.as_deref().unwrap_or(&self.folder)
    }

    /// **Where `path` is**, as the multitrack names it: from its file's folder
    /// when it is relative.
    #[must_use]
    pub fn located(&self, path: &str) -> String {
        let at = joined(&self.folder, path);
        if self.project.is_some() && !path.starts_with('/') {
            plain(&at)
        } else {
            at
        }
    }

    /// **Where a file of its own is**, `name` in its `audio/`, its
    /// `sequences/` or its `peaks/`.
    #[must_use]
    pub fn own(&self, kind: &str, name: &str) -> String {
        joined(self.root(), &format!("{kind}/{name}"))
    }

    /// The folder `audio/`, `sequences/` or `peaks/` is.
    #[must_use]
    pub fn folder_of(&self, kind: &str) -> String {
        joined(self.root(), kind)
    }

    /// **How the multitrack names `path`**: from its file's folder when it is
    /// inside the folder, and in a project when it is inside the project, with
    /// a `..` for each folder up; as it is otherwise. What moves with the file
    /// is named relative to it, and what is the user's elsewhere is not.
    #[must_use]
    pub fn named(&self, path: &str) -> String {
        // a multitrack with no folder names every file as it is
        if self.folder.is_empty() || path.split('/').any(|part| part == "..") {
            return path.to_string();
        }
        if let Some(inside) = within(&self.folder, path) {
            return inside.to_string();
        }
        let Some(project) = &self.project else {
            return path.to_string();
        };
        let folder = format!("{}/", self.folder);
        let (Some(inside), Some(folder)) = (within(project, path), within(project, &folder)) else {
            return path.to_string();
        };
        let mut up = folder.split('/').filter(|f| !f.is_empty()).peekable();
        let mut down = inside.split('/').peekable();
        while up.peek().is_some() && up.peek() == down.peek() {
            up.next();
            down.next();
        }
        let mut parts = vec![".."; up.count()];
        parts.extend(down);
        parts.join("/")
    }

    /// **Whether `path` is in the multitrack's folder**: never for one
    /// with no folder yet.
    #[must_use]
    pub fn holds(&self, path: &str) -> bool {
        !self.folder.is_empty() && within(&self.folder, path).is_some()
    }

    /// **Whether a save writes over the sequence's file at `path`**: one the
    /// multitrack wrote. Outside a project that is any file in its folder; in
    /// a project, the ones in `sequences/`, since every other is the user's,
    /// wherever it is in the project.
    #[must_use]
    pub fn writes_over(&self, path: &str) -> bool {
        match &self.project {
            Some(_) => within(&self.folder_of(super::sequences::SEQUENCES), path).is_some(),
            None => self.named(path) != path,
        }
    }

    /// **Where the peaks of the take at `path` are kept**: the `peaks/`,
    /// named after the file and its path, so two takes of one name are two
    /// files. In a project the path is the project's, so a project that moved
    /// measures nothing again.
    #[must_use]
    pub fn peaks_for(&self, path: &str) -> String {
        let of = self
            .project
            .as_deref()
            .and_then(|project| within(project, path))
            .unwrap_or(path);
        crate::audio::editor::peaks_for_opened(&self.folder_of(PEAKS), of)
    }
}

/// `path` from `folder`, when it is relative and there is a folder.
fn joined(folder: &str, path: &str) -> String {
    if path.starts_with('/') || folder.is_empty() {
        path.to_string()
    } else {
        format!("{}/{path}", folder.trim_end_matches('/'))
    }
}

/// `path` from inside `folder`, or `None` when it is elsewhere.
fn within<'a>(folder: &str, path: &'a str) -> Option<&'a str> {
    path.strip_prefix(folder.trim_end_matches('/'))?
        .strip_prefix('/')
}

/// `path` with its `.` and its `..` taken out.
fn plain(path: &str) -> String {
    clausters_core::formats::project::absolute(std::path::Path::new(path))
        .to_string_lossy()
        .into_owned()
}

/// **The sources of `doc`, at `place`, resolved**: each sound file's
/// header read through `header`, its peaks found in the multitrack's `peaks/`
/// or a render to measure them; each sequence's file read, a MIDI file by
/// its first bytes and a score through `scores` when the application holds
/// an engraver; each join's parts; a source only a running system held,
/// unresolved.
pub fn resolve(
    doc: &MultitrackFile,
    place: &Place,
    header: &mut dyn FnMut(&str) -> Result<Header, String>,
    scores: Option<&crate::notes::file::ScoreReader>,
) -> Resolved {
    use super::sequences;
    let mut resolved = Resolved::default();
    for (id, source) in &doc.sources {
        match &source.location {
            Location::File { path } => {
                let path = place.located(path);
                let sequence = || {
                    sequences::open(&path, scores).map(|reading| {
                        let read = sequences::Read {
                            path: path.clone(),
                            sequence: reading.sequence,
                        };
                        (read, crate::file::unread_said(&path, &reading.unread))
                    })
                };
                let read = if crate::notes::file::is_sequence(&sequences::head(&path)) {
                    Some(sequence())
                } else {
                    match take(&path, place, header) {
                        Ok((file, measure)) => {
                            if let Some((peaks, step)) = measure {
                                resolved.measure.push((*id, peaks, step));
                            }
                            resolved.takes.insert(*id, file);
                            None
                        }
                        // a score is told by being read
                        Err(why) => Some(sequence().map_err(|_| why)),
                    }
                };
                match read {
                    Some(Ok((read, unread))) => {
                        resolved.unread.extend(unread);
                        resolved.sequences.insert(*id, read.sequence.clone());
                        resolved.read.insert(*id, read);
                    }
                    Some(Err(why)) => resolved.unresolved.push((*id, why)),
                    None => {}
                }
            }
            Location::Segments { parts } => {
                resolved.segments.insert(*id, parts.clone());
            }
            Location::Events { sequence } => {
                resolved.sequences.insert(*id, (**sequence).clone());
            }
            _ => resolved
                .unresolved
                .push((*id, "its samples were never written down".into())),
        }
    }
    resolved
}

/// **A take's file, as a multitrack at `place` reads it**: its header read
/// through `header`, its peaks found in the multitrack's `peaks/`, or the
/// render that measures them there when they are not -- the peaks' path and
/// the step. What opening a multitrack does for each of its files, and what
/// an import does for each file it brings in.
pub fn take(
    path: &str,
    place: &Place,
    header: &mut dyn FnMut(&str) -> Result<Header, String>,
) -> Result<(TakeFile, Option<(String, Step)>), String> {
    let info = header(path)?;
    let peaks = place.peaks_for(path);
    let file = TakeFile {
        path: path.into(),
        peaks: made_of(&peaks, path, &info).then(|| peaks.as_str().into()),
        channels: info.channels,
        frames: info.frames,
        rate: info.rate,
        version: files::version(path),
    };
    if file.peaks.is_some() {
        return Ok((file, None));
    }
    Ok((file, Some(measure(path, &info, place))))
}

/// **Whether the peaks at `peaks` are of the file at `path` as it is now**,
/// whose header is `info`: measured since it was written or put there, and of
/// its length and its channels.
fn made_of(peaks: &str, path: &str, info: &Header) -> bool {
    files::made_since(peaks, path)
        && FileHead::at(peaks).is_ok_and(|head| {
            head.frames as u64 == info.frames && head.channels == info.channels as usize
        })
}

/// **The files kept of what the peaks at `peaks` were measured from**: the
/// peaks, the spectral summary beside them and the analysis the boxes'
/// spectrogram draws up close (`keep_analysis`), which is the summary's
/// with every window kept. They go together.
pub(crate) fn kept_of(peaks: &str) -> Vec<String> {
    use clausters_core::analysis::spectra::{Analysis, HOP, WINDOW};
    let drawn = Analysis::of(WINDOW, HOP, Analysis::SUMMARY.wintype);
    let mut files = crate::audio::editor::spectra_beside(peaks, &[drawn]);
    files.push(peaks.to_string());
    files
}

/// **The render that measures the peaks of the file at `path`**, whose
/// header is `info`, into the `peaks/` of a multitrack at `place`: the peaks'
/// path and the step. Read before the file is there too, for a file a step
/// before it writes.
pub fn measure(path: &str, info: &Header, place: &Place) -> (String, Step) {
    let peaks = place.peaks_for(path);
    let part = clausters_document::clipboard::SegmentPart {
        path: path.to_string(),
        start: 0,
        frames: info.frames,
        fade_in: 0,
        fade_out: 0,
        fade_in_shape: Default::default(),
        fade_out_shape: Default::default(),
        channels: None,
        source_channels: info.channels,
        source_frames: info.frames,
        source_rate: info.rate,
    };
    let label = crate::audio::renders::operation("open_file");
    let step = crate::audio::renders::measure(&part, &peaks, &label);
    (peaks, step)
}

/// **`doc`, read at `from`, on its way to `to`**: a save into another folder.
/// A relative path is read from its file's folder, so it names its file whole
/// before the file is somewhere else, and [`written`] names it from there.
/// Nothing changes for a file saved where it is.
pub fn moved(doc: &mut clausters_document::file::DocumentFile, from: &Place, to: &Place) {
    if from.folder.is_empty() || from.folder == to.folder {
        return;
    }
    for source in doc.sources.values_mut() {
        if let Location::File { path } = &mut source.location {
            *path = from.located(path);
        }
    }
}

/// **`doc` as a multitrack at `place` writes it**: every file that moves with
/// it named relative to it ([`Place::named`]).
pub fn written(mut doc: MultitrackFile, place: &Place) -> MultitrackFile {
    for source in doc.file.sources.values_mut() {
        if let Location::File { path } = &mut source.location {
            *path = place.named(path);
        }
    }
    doc
}

#[cfg(test)]
mod tests {
    use super::*;
    use clausters_document::file::Source;
    use clausters_document::{Document, Lifetime};

    #[test]
    fn a_path_inside_the_multitrack_s_folder_is_written_relative() {
        let s = Place::at("/s", None);
        assert_eq!(s.located("takes/a.wav"), "/s/takes/a.wav");
        assert_eq!(s.located("/home/u/a.wav"), "/home/u/a.wav");
        assert_eq!(s.named("/s/takes/a.wav"), "takes/a.wav");
        assert_eq!(s.named("/home/u/a.wav"), "/home/u/a.wav");
        assert_eq!(s.named("/s/../a.wav"), "/s/../a.wav");
        assert_eq!(Place::default().named("/home/u/a.wav"), "/home/u/a.wav");
        assert!(s.peaks_for("/s/takes/a.wav").starts_with("/s/peaks/a-"));
        assert!(s.writes_over("/s/rolls/a.mid") && !s.writes_over("/home/u/a.mid"));
    }

    /// **What is measured of a take goes whole**: its peaks, the summary
    /// beside them and the analysis its spectrogram kept.
    #[test]
    fn the_files_kept_of_a_take_go_together() {
        let kept = kept_of("/s/peaks/a-1.peaks");
        assert_eq!(kept.len(), 3);
        assert_eq!(kept[2], "/s/peaks/a-1.peaks");
        assert!(kept[..2].iter().all(|p| p.ends_with(".spectra")));
        assert_ne!(kept[0], kept[1]);
    }

    /// **In a project what a multitrack keeps is the project's**, and every
    /// file of it is named from the multitrack's own, wherever the two are.
    #[test]
    fn a_multitrack_in_a_project_keeps_and_names_its_files_there() {
        let a = Place::at("/p/multitrack", Some("/p"));
        assert_eq!(a.own("audio", "take.wav"), "/p/audio/take.wav");
        assert_eq!(a.named("/p/audio/take.wav"), "../audio/take.wav");
        assert_eq!(a.located("../audio/take.wav"), "/p/audio/take.wav");
        assert_eq!(a.named("/p/multitrack/take.wav"), "take.wav");
        assert_eq!(a.named("/pp/take.wav"), "/pp/take.wav");
        let deep = Place::at("/p/a/b", Some("/p"));
        assert_eq!(deep.named("/p/a/c/take.wav"), "../c/take.wav");
        assert_eq!(deep.named("/p/take.wav"), "../../take.wav");
        assert_eq!(
            Place::at("/p", Some("/p")).named("/p/audio/a.wav"),
            "audio/a.wav"
        );
        // only what a save wrote is written over
        assert!(a.writes_over("/p/sequences/lead.mid"));
        assert!(!a.writes_over("/p/roll/lead.mid") && !a.writes_over("/p/multitrack/lead.mid"));
        // a take's peaks are the project's, and go with it
        let moved = Place::at("/q/b", Some("/q"));
        assert_eq!(
            a.peaks_for("/p/audio/take.wav").strip_prefix("/p"),
            moved.peaks_for("/q/audio/take.wav").strip_prefix("/q")
        );
        assert_ne!(
            a.peaks_for("/p/audio/take.wav"),
            a.peaks_for("/p/other/take.wav")
        );
    }

    /// A file's header is read and its peaks, missing, are measured into
    /// the multitrack's folder; a join is its parts; a volatile source is not
    /// there.
    #[test]
    fn a_multitrack_s_sources_resolve_through_the_file_layer() {
        let doc = MultitrackFile::new(Document::empty())
            .with_source(SourceId(1), Source::file("takes/a.wav", Lifetime::Session))
            .with_source(SourceId(2), Source::volatile(Lifetime::Session));
        let resolved = resolve(
            &doc,
            &Place::at("/nowhere-s", None),
            &mut |path| {
                assert_eq!(path, "/nowhere-s/takes/a.wav");
                Ok(Header {
                    frames: 480,
                    channels: 2,
                    rate: 48_000.0,
                    codec: "wav".into(),
                    sample_format: None,
                    tags: Vec::new(),
                    time_reference: None,
                })
            },
            None,
        );
        let take = &resolved.takes[&SourceId(1)];
        assert_eq!((take.channels, take.frames), (2, 480));
        assert!(take.peaks.is_none());
        assert_eq!(resolved.measure.len(), 1);
        assert!(resolved.measure[0].1.starts_with("/nowhere-s/peaks/"));
        assert_eq!(resolved.unresolved[0].0, SourceId(2));
    }
}
