//! **Files brought into a multitrack**: File > Import's verbs, and a
//! script's `import_audio` and `import_midi`, prepared here and placed by
//! the document's rule (`clausters_document::multitrack::import`).
//!
//! An import is prepared before anything moves: each file read for its
//! shape, given a source of its own, and the steps that make the file its
//! take reads (a copy into the multitrack's folder, a compressed file decoded
//! there) listed. The editing context carries those steps out as one
//! operation of the window's multitrack, and only once they are done are the
//! takes the window's and the regions placed, in one entry of the history,
//! so a box never stands over a file that is not there yet. The peaks a
//! referenced file has not got are measured after, as opening a multitrack
//! measures them, with the boxes already drawn.
//!
//! **A file of the user's is never written.** It is read where it is, or
//! copied when the import asks for that, into the multitrack's `audio/`; a
//! compressed one, which a part cannot read in place, is decoded there. A
//! multitrack with no folder yet has nowhere to put either, so it refuses
//! them, saying so.

use clausters_core::platform::files::Claims;
use clausters_document::EventSequence;
use clausters_document::multitrack::import::Imported;
use clausters_document::multitrack::{Multitrack, counted};
use clausters_document::parts::TakeFile;
use clausters_document::timebase::Second;
use clausters_document::{NodeId, SourceId};
use clausters_editing::apply::Step;
use serde::Deserialize;

use super::sources::Place;
use super::{sequences, sources};
use crate::takes::Header;

/// **What an import brings in.**
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Sound files, each a take.
    Audio,
    /// MIDI files, each a sequence or one per MIDI track.
    Midi,
    /// **No file: a sequence with nothing in it** ([`notes`]), a box to write
    /// notes into.
    Notes,
}

/// **An import asked for**, by the window's forms or by a client's call.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Request {
    /// What the files are.
    pub kind: Kind,
    /// The files, in the order they are placed.
    #[serde(default)]
    pub paths: Vec<String>,
    /// Where they start, in seconds: the window's mark when not said.
    #[serde(default)]
    pub at: Option<f64>,
    /// For a box of notes made from nothing: where it ends, in seconds. With
    /// neither end said it is over the time range, or a bar from the mark on
    /// where there is none.
    #[serde(default)]
    pub end: Option<f64>,
    /// The track the first lands on, by id; none puts every file on a new
    /// track at the end.
    #[serde(default)]
    pub track: Option<u64>,
    /// Whether the files are copied into the multitrack's folder rather than
    /// read where they are.
    #[serde(default)]
    pub copy: bool,
    /// For MIDI files: whether each MIDI track that holds notes goes on a
    /// track of its own, rather than the whole file in one box.
    #[serde(default = "yes")]
    pub split: bool,
    /// For MIDI files: whether the multitrack takes the file's tempo map;
    /// none takes it where the multitrack holds no region yet.
    #[serde(default)]
    pub tempo: Option<bool>,
    /// **Whether the files are placed on the tracks**, rather than only
    /// added to the multitrack's sources, where its list shows them to be
    /// placed later. Sound files only.
    #[serde(default = "yes")]
    pub place: bool,
}

fn yes() -> bool {
    true
}

/// **Where an import's files go**: the multitrack's place, or none for a
/// multitrack with no file yet that is in no project; and the window's working
/// folder, where the peaks of what such a one reads are kept.
#[derive(Clone, Copy, Debug)]
pub struct Folders<'a> {
    /// Where the multitrack is.
    pub doc: Option<&'a Place>,
    /// The window's working folder.
    pub work: &'a Place,
}

impl Folders<'_> {
    /// The folder a multitrack's peaks are found in: its own, or the
    /// working one while it has none.
    fn peaks(&self) -> &Place {
        self.doc.unwrap_or(self.work)
    }
}

/// **What a source an import brings in is read as.**
#[derive(Clone, Debug, PartialEq)]
pub enum Held {
    /// A take: the sound file, once [`File::makes`] is done.
    Take(TakeFile),
    /// A sequence: what a box of notes reads, and how its file was read
    /// when the source is the file (a MIDI track kept apart has none, and
    /// is written into the multitrack's folder at its save).
    Sequence {
        sequence: Box<EventSequence>,
        read: Option<Box<sequences::Read>>,
    },
}

/// **One file of an import, prepared** -- or one MIDI track of one.
#[derive(Clone, Debug, PartialEq)]
pub struct File {
    /// The source it is.
    pub source: SourceId,
    /// What it is read as.
    pub held: Held,
    /// **What makes the file the take reads**: a copy, a decode. None for
    /// a file read where it is.
    pub makes: Vec<Step>,
    /// Its peaks, measured once it is placed, where none were found: the
    /// peaks' path and the render.
    pub measure: Option<(String, Step)>,
    /// What the document places.
    pub placed: Imported,
    /// **Its time stamp**: the instant of the timeline its first frame was
    /// recorded at, for a Broadcast Wave its time reference against a
    /// timeline whose zero is midnight, as a session that states no start
    /// of its own counts it. `None` for a file that states none.
    pub stamp: Option<f64>,
}

/// **An import prepared**: its files, where they start, the track the
/// first lands on, and what its entry in the history is called.
#[derive(Clone, Debug, PartialEq)]
pub struct Importing {
    /// The files, in the order they are placed.
    pub files: Vec<File>,
    /// Where they start, in seconds.
    pub at: f64,
    /// The track the first lands on.
    pub track: Option<NodeId>,
    /// What the history calls it.
    pub label: String,
    /// **The tempo map the multitrack takes** with the import, in the same
    /// entry of the history: a MIDI file's, where the import asked for it.
    pub tempo: Option<Vec<clausters_document::multitrack::Tempo>>,
    /// Whether the files are placed, or only made the multitrack's sources.
    pub place: bool,
    /// **What recorded each file and where**, of files that are a recording's:
    /// they land by its rule (`clausters_document::multitrack::recording`)
    /// and not by an import's. None of files brought in.
    pub recorded: Vec<clausters_document::multitrack::recording::Recorded>,
    /// The names of the files whose track was removed while it was recorded:
    /// sources that land on none.
    pub unplaced: Vec<String>,
}

impl Importing {
    /// Every step that makes a file, in order: the operation's one batch.
    #[must_use]
    pub fn makes(&self) -> Vec<Step> {
        self.files.iter().flat_map(|f| f.makes.clone()).collect()
    }
}

/// The folder a multitrack keeps the files it copies or decodes in.
pub const AUDIO: &str = "audio";

/// **Sound files, prepared**: each read through `header`, and read where it is,
/// copied or decoded as `request` and its container say. `source_of` gives
/// each its source: the one that reads the path it is told, for a file read
/// where it is, and a new one for a file still to be written.
///
/// Refused, with the reason, for no files, for a file that cannot be read,
/// and for a copy or a decode a multitrack with no folder has nowhere to put.
pub fn audio(
    request: &Request,
    folders: Folders<'_>,
    at: f64,
    source_of: &mut dyn FnMut(Option<&str>) -> SourceId,
    header: &mut dyn FnMut(&str) -> Result<Header, String>,
) -> Result<Importing, String> {
    if request.paths.is_empty() {
        return Err("there is nothing to import".into());
    }
    let mut claims = Claims::default();
    let mut files = Vec::with_capacity(request.paths.len());
    for path in &request.paths {
        // a reader names the file itself, as every one does of what it reads
        let info = header(path)?;
        let in_place = crate::audio::editor::reads_in_place(Some(&info.codec));
        // read where it is, it is the source that reads it already; a copy and
        // a decode write a file of their own
        let made = !in_place || request.copy;
        let source = source_of((!made).then_some(path));
        let stem = stem(path);
        let (take, makes, measure) = if made {
            let place = folders.doc.ok_or_else(|| {
                if in_place {
                    "the multitrack has no folder to copy into yet: save it first".to_string()
                } else {
                    format!(
                        "{path} is decoded into the multitrack's folder, \
                         which has none yet: save it first"
                    )
                }
            })?;
            let name = if in_place {
                std::path::Path::new(path)
                    .file_name()
                    .map_or_else(|| path.clone(), |n| n.to_string_lossy().into_owned())
            } else {
                format!("{stem}.w64")
            };
            let to = unique(place, AUDIO, &name, &mut claims)?;
            let file = TakeFile {
                path: to.as_str().into(),
                peaks: None,
                channels: info.channels,
                frames: info.frames,
                rate: info.rate,
                version: 0,
            };
            if in_place {
                let measure = sources::measure(&to, &info, place);
                let copy = Step::Copy {
                    from: path.clone(),
                    to: to.clone(),
                };
                (file, vec![copy], Some(measure))
            } else {
                // a decode writes the file and its peaks together
                let peaks = place.peaks_for(&to);
                let out = crate::audio::renders::Output {
                    path: to.clone(),
                    peaks: peaks.clone(),
                    statistics: String::new(),
                    format: crate::kinds::FLOAT.to_string(),
                    label: "Import".to_string(),
                };
                let decode = crate::audio::renders::decode(
                    path,
                    info.channels,
                    info.frames,
                    info.rate,
                    &out,
                );
                let file = TakeFile {
                    peaks: Some(peaks.as_str().into()),
                    ..file
                };
                (file, vec![decode], None)
            }
        } else {
            let (file, measure) = sources::take(path, folders.peaks(), &mut |_| Ok(info.clone()))?;
            (file, Vec::new(), measure)
        };
        let seconds = if info.rate > 0.0 {
            info.frames as f64 / info.rate
        } else {
            0.0
        };
        let stamp = info
            .time_reference
            .filter(|_| info.rate > 0.0)
            .map(|frames| frames as f64 / info.rate);
        files.push(File {
            source,
            stamp,
            held: Held::Take(take),
            makes,
            measure,
            placed: Imported {
                source,
                start: 0.0,
                duration: seconds,
                length: Second(seconds),
                name: Some(stem),
                channels: Some(info.channels as usize),
            },
        });
    }
    claims.keep();
    Ok(Importing {
        label: imported(&files, "audio files"),
        files,
        at,
        track: request.track.map(NodeId),
        tempo: None,
        place: request.place,
        recorded: Vec::new(),
        unplaced: Vec::new(),
    })
}

/// What the history calls the import of `files`, which are `kind`: the one it
/// brings in by its name, or how many.
fn imported(files: &[File], kind: &str) -> String {
    match files {
        [
            File {
                placed: Imported {
                    name: Some(name), ..
                },
                ..
            },
        ] => format!("import {name}"),
        files => format!("import {} {kind}", files.len()),
    }
}

/// **Files of notes, prepared**, a MIDI file or a sequence's own: each read through `read` as the roll's Open
/// reads one, given a source by `fresh` -- the file itself, which the
/// multitrack then names, or, where `request` asks for a track for each MIDI
/// track and the file has several that play notes, each of those a
/// sequence of its own. A box is as long as its sequence sounds, through
/// the sequence's own tempo. The multitrack takes the first file's tempo
/// map where `request` says so, or, saying nothing, where it is `empty`.
///
/// Refused, with the reason, for no files and for a file that holds no
/// sequence, a score among them.
pub fn midi(
    request: &Request,
    at: f64,
    empty: bool,
    fresh: &mut dyn FnMut() -> SourceId,
    read: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<Importing, String> {
    if request.paths.is_empty() {
        return Err("there is nothing to import".into());
    }
    let mut files = Vec::new();
    let mut tempo = None;
    for path in &request.paths {
        let bytes = read(path).map_err(|why| format!("{path}: {why}"))?;
        if !crate::notes::file::is_sequence(&bytes) {
            return Err(format!("{path}: neither a MIDI file nor a sequence's own"));
        }
        let stem = stem(path);
        let whole = || -> Result<Vec<(String, EventSequence, Option<sequences::Read>)>, String> {
            let sequence = (crate::notes::file::read(&bytes, None)
                .map_err(|why| format!("{path}: {why}"))?)
            .sequence;
            let read = sequences::Read {
                path: path.clone(),
                sequence: sequence.clone(),
            };
            Ok(vec![(stem.clone(), sequence, Some(read))])
        };
        let tracks = if request.split && bytes.starts_with(b"MThd") {
            clausters_midi::read_smf_tracks(&bytes).map_err(|why| format!("{path}: {why}"))?
        } else {
            Vec::new()
        };
        let parts = if tracks.len() > 1 {
            let mut parts = Vec::with_capacity(tracks.len());
            for (n, (name, track)) in tracks.into_iter().enumerate() {
                let marks: Vec<(u32, u32)> =
                    track.tempo.iter().map(|m| (m.tick, m.micros)).collect();
                let mut sequence = EventSequence::from_midi(track.ppq, &track.events, &marks)
                    .map_err(|why| format!("{path}: {why}"))?;
                sequence.read_midi_meters(track.ppq, &crate::notes::file::meters_of(&track));
                sequence.read_midi_key(track.marks.key.map(i32::from));
                let name = name.unwrap_or_else(|| format!("{stem} {}", n + 1));
                parts.push((name, sequence, None));
            }
            parts
        } else {
            whole()?
        };
        if tempo.is_none() && request.tempo.unwrap_or(empty) {
            tempo = parts.first().map(|(_, sequence, _)| tempo_of(sequence));
        }
        for (name, sequence, read) in parts {
            let source = fresh();
            let seconds = sounding(&sequence);
            files.push(File {
                source,
                stamp: None,
                held: Held::Sequence {
                    sequence: Box::new(sequence),
                    read: read.map(Box::new),
                },
                makes: Vec::new(),
                measure: None,
                placed: Imported {
                    source,
                    start: 0.0,
                    duration: seconds,
                    length: Second(seconds),
                    name: Some(name),
                    channels: None,
                },
            });
        }
    }
    Ok(Importing {
        label: imported(&files, "MIDI files"),
        files,
        at,
        track: request.track.map(NodeId),
        tempo,
        place: true,
        recorded: Vec::new(),
        unplaced: Vec::new(),
    })
}

/// **A box of notes made from nothing**, over `multitrack` from second `from`
/// to `to`, or a bar long: a sequence with nothing in it, which a hand fills in
/// its roll. It counts from the bar the box starts in, by the multitrack's own
/// tempo and meter, as a recording of notes does, so what is written in it falls
/// on the bars of the tracks. It lands on `track`, and takes its name; with none, on a new track
/// at the end.
///
/// # Errors
/// An end that is not after the start.
pub fn notes(
    multitrack: &Multitrack,
    (from, to): (f64, Option<f64>),
    track: Option<NodeId>,
    source: SourceId,
) -> Result<Importing, String> {
    let map = clausters_editing::multitrack::tempo_map(multitrack);
    let bar = counted::bar_start(&multitrack.meter, map.beats_at(from));
    let meters = counted::meters_from(&multitrack.meter, bar);
    let first = &meters[0];
    let to = to.unwrap_or_else(|| {
        let long = counted::bar_length(first.beats, first.unit);
        map.secs_at(map.beats_at(from) + long)
    });
    if to - from < SHORTEST {
        return Err("a box of notes ends after it starts".into());
    }
    let mut sequence = crate::notes::blank();
    sequence.tempo_map = Some(crate::notes::recorded::tempo_from(&map, bar));
    crate::notes::recorded::count_by(&mut sequence, &meters);
    let on = track.and_then(|id| multitrack.track(id));
    let name = on.and_then(|t| t.name.clone()).unwrap_or_else(|| {
        clausters_document::multitrack::picture::fresh_name("Notes", multitrack.tracks.iter())
    });
    Ok(Importing {
        files: vec![File {
            source,
            stamp: None,
            held: Held::Sequence {
                sequence: Box::new(sequence),
                read: None,
            },
            makes: Vec::new(),
            measure: None,
            placed: Imported {
                source,
                start: (from - map.secs_at(bar)).max(0.0),
                duration: to - from,
                length: Second(to - from),
                name: Some(name),
                channels: None,
            },
        }],
        at: from,
        track,
        label: "add a box of notes".into(),
        tempo: None,
        place: true,
        recorded: Vec::new(),
        unplaced: Vec::new(),
    })
}

/// The shortest box of notes made from nothing, in seconds.
const SHORTEST: f64 = 0.001;

/// **How long a sequence sounds**, in seconds through its own tempo: until
/// its last note is released; a beat's length for one with nothing in it,
/// so its box can still be seen and held.
pub(super) fn sounding(sequence: &EventSequence) -> f64 {
    let end = clausters_editing::notes_playback::placed(sequence)
        .events
        .iter()
        .map(|event| event.end)
        .fold(0.0, f64::max);
    if end > 0.0 { end } else { 1.0 }
}

/// **A sequence's tempo map, as a multitrack states one**: its breakpoints,
/// each a step or a ramp to the next; a sequence with none has the file
/// reader's default, a quarter note a half second.
fn tempo_of(sequence: &EventSequence) -> Vec<clausters_document::multitrack::Tempo> {
    let map = sequence
        .tempo_map
        .clone()
        .unwrap_or_else(|| clausters_core::timing::tempomap::TempoMap::new(2.0));
    map.breakpoints()
        .into_iter()
        .map(|point| clausters_document::multitrack::Tempo {
            at: clausters_document::Beat(point.beats),
            tempo: point.tempo,
            ramp: !point.curve.is_step(),
            extra: Default::default(),
        })
        .collect()
}

/// A path's file name without its extension: what a track made for it is
/// called.
#[must_use]
pub fn stem(path: &str) -> String {
    std::path::Path::new(path)
        .file_stem()
        .map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned())
}

/// **A new file named `name` in the `folder` of a multitrack at `place`**:
/// that name, or the stem numbered (`take-2.wav`) past the ones there, taken
/// as it is chosen ([`Claims`]), so another host with a project in the same
/// folder is not given it while it is written.
///
/// # Errors
///
/// What the platform says of the folder.
pub(crate) fn unique(
    place: &Place,
    folder: &str,
    name: &str,
    claims: &mut Claims,
) -> Result<String, String> {
    let folder = place.folder_of(folder);
    let path = claims
        .claim(&folder, name)
        .map_err(|e| format!("{folder}: {e}"))?;
    Ok(path.to_string_lossy().into_owned())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn wav(_: &str) -> Result<Header, String> {
        Ok(Header {
            frames: 96_000,
            channels: 2,
            rate: 48_000.0,
            codec: "wav".into(),
            sample_format: Some("int24".into()),
            tags: Vec::new(),
            time_reference: None,
        })
    }

    fn flac(_: &str) -> Result<Header, String> {
        Ok(Header {
            codec: "flac".into(),
            ..wav("")?
        })
    }

    fn request(paths: &[&str], copy: bool) -> Request {
        Request {
            kind: Kind::Audio,
            paths: paths.iter().map(|p| p.to_string()).collect(),
            at: None,
            end: None,
            track: None,
            copy,
            split: true,
            place: true,
            tempo: None,
        }
    }

    impl File {
        fn take(&self) -> &TakeFile {
            match &self.held {
                Held::Take(take) => take,
                Held::Sequence { .. } => panic!("a sequence"),
            }
        }
    }

    fn counter() -> impl FnMut() -> SourceId {
        let mut next = 10;
        move || {
            next += 1;
            SourceId(next)
        }
    }

    /// A source for every file, none of them known.
    fn each_its_own() -> impl FnMut(Option<&str>) -> SourceId {
        let mut next = counter();
        move |_| next()
    }

    static PLACE: std::sync::LazyLock<Place> =
        std::sync::LazyLock::new(|| Place::at("/nowhere-s", None));
    static WORK: std::sync::LazyLock<Place> =
        std::sync::LazyLock::new(|| Place::at("/nowhere-w", None));

    fn titled() -> Folders<'static> {
        Folders {
            doc: Some(&PLACE),
            work: &WORK,
        }
    }

    /// A multitrack in a folder this test made, which goes with it.
    struct Made {
        folder: std::path::PathBuf,
        place: Place,
    }

    impl Made {
        fn new(name: &str) -> Made {
            let of = format!("import-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(of);
            std::fs::create_dir(&folder).unwrap();
            let place = Place::at(folder.to_str().unwrap(), None);
            Made { folder, place }
        }

        fn titled(&self) -> Folders<'_> {
            Folders {
                doc: Some(&self.place),
                work: &WORK,
            }
        }

        fn audio(&self, name: &str) -> String {
            self.place.own(AUDIO, name)
        }
    }

    impl Drop for Made {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    fn untitled() -> Folders<'static> {
        Folders {
            doc: None,
            work: &WORK,
        }
    }

    /// A file read where it is makes nothing: its take is the file, its
    /// region as long as it, named after it, and its peaks measured after.
    #[test]
    fn a_referenced_file_is_read_where_it_is() {
        let prepared = audio(
            &request(&["/music/kick.wav"], false),
            titled(),
            1.5,
            &mut each_its_own(),
            &mut wav,
        )
        .unwrap();
        let file = &prepared.files[0];
        assert_eq!(&*file.take().path, "/music/kick.wav");
        assert!(file.makes.is_empty());
        assert!(
            file.measure
                .as_ref()
                .unwrap()
                .0
                .starts_with("/nowhere-s/peaks/")
        );
        assert_eq!(file.placed.length, Second(2.0));
        assert_eq!(file.placed.name.as_deref(), Some("kick"));
        assert_eq!(file.placed.channels, Some(2));
        assert_eq!(prepared.at, 1.5);
    }

    /// An import refused half way leaves no empty file of the ones before.
    #[test]
    fn a_refused_import_gives_back_the_names_it_took() {
        let made = Made::new("refused");
        let refused = audio(
            &request(&["/a/take.wav", "/b/gone.wav"], true),
            made.titled(),
            0.0,
            &mut each_its_own(),
            &mut |path| match path {
                "/b/gone.wav" => Err("it is gone".into()),
                path => wav(path),
            },
        );
        assert_eq!(refused.unwrap_err(), "it is gone");
        assert!(!std::path::Path::new(&made.audio("take.wav")).exists());
    }

    /// A copy goes into the multitrack's `audio/`, two files of one name
    /// numbered apart; the take is the copy, and the user's file is only
    /// read.
    #[test]
    fn a_copy_goes_into_the_multitrack_s_folder_and_names_never_collide() {
        let made = Made::new("copy");
        let prepared = audio(
            &request(&["/a/take.wav", "/b/take.wav"], true),
            made.titled(),
            0.0,
            &mut each_its_own(),
            &mut wav,
        )
        .unwrap();
        let paths: Vec<&str> = prepared.files.iter().map(|f| &*f.take().path).collect();
        assert_eq!(paths, [made.audio("take.wav"), made.audio("take-2.wav")]);
        // taken as they are chosen
        assert!(paths.iter().all(|path| std::path::Path::new(path).exists()));
        assert_eq!(
            prepared.files[0].makes,
            [Step::Copy {
                from: "/a/take.wav".into(),
                to: made.audio("take.wav")
            }]
        );
        assert_ne!(prepared.files[0].source, prepared.files[1].source);
    }

    /// A compressed file is decoded into the multitrack's folder, its peaks
    /// written by the same render.
    #[test]
    fn a_compressed_file_is_decoded_into_the_multitrack_s_folder() {
        let made = Made::new("decode");
        let prepared = audio(
            &request(&["/music/song.flac"], false),
            made.titled(),
            0.0,
            &mut each_its_own(),
            &mut flac,
        )
        .unwrap();
        let file = &prepared.files[0];
        assert_eq!(&*file.take().path, made.audio("song.w64"));
        assert!(file.take().peaks.is_some() && file.measure.is_none());
        assert!(matches!(file.makes.as_slice(), [Step::Render(_)]));
    }

    /// A multitrack with no folder reads a file where it is, keeping its
    /// peaks in the window's working folder, and refuses what it would
    /// have to put somewhere.
    #[test]
    fn an_untitled_multitrack_refuses_a_copy_and_a_decode() {
        let read = audio(
            &request(&["/music/kick.wav"], false),
            untitled(),
            0.0,
            &mut each_its_own(),
            &mut wav,
        )
        .unwrap();
        assert!(
            read.files[0]
                .measure
                .as_ref()
                .unwrap()
                .0
                .starts_with("/nowhere-w/peaks/")
        );
        let copy = audio(
            &request(&["/music/kick.wav"], true),
            untitled(),
            0.0,
            &mut each_its_own(),
            &mut wav,
        );
        assert!(copy.unwrap_err().contains("save it first"));
        let decode = audio(
            &request(&["/music/song.flac"], false),
            untitled(),
            0.0,
            &mut each_its_own(),
            &mut flac,
        );
        assert!(decode.unwrap_err().contains("save it first"));
        assert!(
            audio(
                &request(&[], false),
                untitled(),
                0.0,
                &mut each_its_own(),
                &mut wav
            )
            .is_err()
        );
    }

    /// A format 1 Standard MIDI File at 480 ticks a beat: a conductor at
    /// 120 quarter notes a minute, then one track per `(name, pitch)`, each
    /// a note of a beat.
    pub(crate) fn smf(tracks: &[(&str, u8)]) -> Vec<u8> {
        let chunk = |body: Vec<u8>| {
            let mut out = b"MTrk".to_vec();
            out.extend((body.len() as u32).to_be_bytes());
            out.extend(body);
            out
        };
        let end = [0x00, 0xFF, 0x2F, 0x00];
        let mut out = b"MThd".to_vec();
        out.extend(6u32.to_be_bytes());
        out.extend(1u16.to_be_bytes());
        out.extend((tracks.len() as u16 + 1).to_be_bytes());
        out.extend(480u16.to_be_bytes());
        let mut conductor = vec![0x00, 0xFF, 0x51, 0x03, 0x07, 0xA1, 0x20];
        conductor.extend(end);
        out.extend(chunk(conductor));
        for (name, pitch) in tracks {
            let mut body = vec![0x00, 0xFF, 0x03, name.len() as u8];
            body.extend(name.as_bytes());
            body.extend([0x00, 0x90, *pitch, 100, 0x83, 0x60, 0x80, *pitch, 0]);
            body.extend(end);
            out.extend(chunk(body));
        }
        out
    }

    fn midi_request(paths: &[&str], split: bool, tempo: Option<bool>) -> Request {
        Request {
            kind: Kind::Midi,
            split,
            tempo,
            ..request(paths, false)
        }
    }

    /// **A track for each MIDI track**: each that plays a note is a
    /// sequence of its own, named after the track, as long as it sounds;
    /// none of them is the file, which stays the user's.
    #[test]
    fn a_midi_file_s_tracks_are_sequences_of_their_own() {
        let bytes = smf(&[("Lead", 72), ("Bass", 40)]);
        let prepared = midi(
            &midi_request(&["/m/song.mid"], true, None),
            0.0,
            true,
            &mut counter(),
            &mut |_| Ok(bytes.clone()),
        )
        .unwrap();
        let names: Vec<_> = prepared
            .files
            .iter()
            .map(|f| f.placed.name.clone().unwrap())
            .collect();
        assert_eq!(names, ["Lead", "Bass"]);
        // a beat at 120 a minute
        assert!((prepared.files[0].placed.length.get() - 0.5).abs() < 1e-9);
        assert!(
            prepared
                .files
                .iter()
                .all(|f| matches!(&f.held, Held::Sequence { read: None, .. }))
        );
        // an empty multitrack takes the file's tempo: two beats a second
        let tempo = prepared.tempo.unwrap();
        assert_eq!(tempo.len(), 1);
        assert!((tempo[0].tempo - 2.0).abs() < 1e-9);
    }

    /// **One box for the whole file**: the source is the user's file,
    /// read as it was; a multitrack that holds regions keeps its tempo
    /// unless asked; and a file that holds no sequence is refused.
    #[test]
    fn a_midi_file_whole_is_the_file_itself() {
        let bytes = smf(&[("Lead", 72), ("Bass", 40)]);
        let prepared = midi(
            &midi_request(&["/m/song.mid"], false, None),
            0.0,
            false,
            &mut counter(),
            &mut |_| Ok(bytes.clone()),
        )
        .unwrap();
        assert_eq!(prepared.files.len(), 1);
        let Held::Sequence {
            read: Some(read), ..
        } = &prepared.files[0].held
        else {
            panic!("the file itself")
        };
        assert_eq!(read.path, "/m/song.mid");
        assert_eq!(prepared.files[0].placed.name.as_deref(), Some("song"));
        assert!(prepared.tempo.is_none());
        let refused = midi(
            &midi_request(&["/m/take.wav"], true, None),
            0.0,
            true,
            &mut counter(),
            &mut |_| Ok(b"RIFF\0\0\0\0WAVE".to_vec()),
        );
        assert!(refused.unwrap_err().contains("neither a MIDI file"));
    }

    /// A box of notes from nothing is a bar long where no end is said, counts
    /// from the bar it starts in by the multitrack's tempo and meter, and takes
    /// its track's name.
    #[test]
    fn a_box_of_notes_from_nothing_is_a_bar_of_the_multitrack() {
        use clausters_document::Beat;
        use clausters_document::multitrack::{Meter, Tempo, Track};
        let mut multitrack = Multitrack::new();
        multitrack
            .tracks
            .push(Track::new(NodeId(1), NodeId(2)).named("lead"));
        multitrack.tempo = vec![Tempo {
            at: Beat(0.0),
            tempo: 2.0,
            ramp: false,
            extra: Default::default(),
        }];
        multitrack.meter = vec![Meter::at(Beat(0.0), 3, 4), Meter::at(Beat(6.0), 4, 4)];
        // a beat into the second bar of three
        let made = notes(&multitrack, (2.0, None), Some(NodeId(1)), SourceId(9)).unwrap();
        let [file] = &made.files[..] else { panic!() };
        assert_eq!((made.at, made.track), (2.0, Some(NodeId(1))));
        assert_eq!(file.placed.name.as_deref(), Some("lead"));
        assert!((file.placed.start - 0.5).abs() < 1e-9, "{:?}", file.placed);
        assert!((file.placed.length.0 - 1.5).abs() < 1e-9);
        let Held::Sequence { sequence, read } = &file.held else {
            panic!()
        };
        assert!(sequence.events.is_empty() && read.is_none());
        assert_eq!(sequence.tempo_map.as_ref().unwrap().tempo_at(0.0), 2.0);
        assert_eq!(sequence.midi_meters(960), [(0, 3, 4), (3 * 960, 4, 4)]);
        // over a span, on a track of its own
        let made = notes(&multitrack, (0.0, Some(4.0)), None, SourceId(9)).unwrap();
        assert_eq!(made.files[0].placed.length, Second(4.0));
        assert_eq!(made.files[0].placed.name.as_deref(), Some("Notes 1"));
        assert!(notes(&multitrack, (1.0, Some(1.0)), None, SourceId(9)).is_err());
    }
}
