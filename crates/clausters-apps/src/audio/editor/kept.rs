//! **An editor's unsaved files, written down and opened again**: what a
//! program that ended without its end left of them
//! ([`crate::editing::Editing::kept`]). A take is a list of spans of files that never change,
//! so what is written is the list, the files it reads and what the file in
//! focus is: the samples of every edit are on disk already, in the working
//! folders the files name.
//!
//! What is not work is not written: the clean files of the window, its view,
//! its history. A file opened again is changed from the start and has nothing
//! to undo.

use super::*;
use clausters_document::Opaque;

/// One unsaved file, as it is written down.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct KeptFile {
    channels: u32,
    rate: f64,
    /// Where a save writes; empty for a file not named yet.
    target: String,
    /// Which file was there then (`clausters_core::platform::files::version`).
    stamp: u64,
    opened: Option<SourceId>,
    sources: Vec<(SourceId, sources::FileSource)>,
    contents: Value,
    decoded_from: Option<String>,
    written_format: Option<String>,
    #[serde(default)]
    depth: Option<String>,
    #[serde(default)]
    unconverted: Option<String>,
    #[serde(default)]
    written_rate: Option<f64>,
    #[serde(default)]
    dither: Dither,
    codec: Option<String>,
    sample_format: Option<String>,
    name: Option<String>,
}

impl KeptFile {
    fn of(file: &AudioFileState) -> KeptFile {
        KeptFile {
            channels: file.channels,
            rate: file.rate,
            stamp: clausters_core::platform::files::version(&file.target),
            target: file.target.clone(),
            opened: file.opened,
            sources: (file.sources.iter())
                .map(|(id, source)| (*id, source.clone()))
                .collect(),
            contents: file.contents.payload().0,
            decoded_from: file.decoded_from.clone(),
            written_format: file.written_format.clone(),
            depth: file.depth.clone(),
            unconverted: file.unconverted.clone(),
            written_rate: file.written_rate,
            dither: file.dither,
            codec: file.codec.clone(),
            sample_format: file.sample_format.clone(),
            name: file.name.clone(),
        }
    }
}

impl AudioEditor {
    /// **Its files with unsaved work, written down**, the one in view first.
    pub(crate) fn kept_files(&self) -> Vec<KeptFile> {
        if !self.open_files.open {
            return Vec::new();
        }
        std::iter::once(&self.file)
            .chain(self.open_files.parked.values())
            .filter(|file| file.dirty)
            .map(KeptFile::of)
            .collect()
    }

    /// **The files written down, opened again** in an editor that holds none
    /// yet: the first in view, every one with work to save. One whose list
    /// does not read is left out; answers how many opened.
    pub(crate) fn open_kept(&mut self, files: Vec<KeptFile>) -> usize {
        let mut opened = Vec::new();
        for mut kept in files {
            // another program's file since is left alone: a save asks where
            if clausters_core::platform::files::version(&kept.target) != kept.stamp {
                kept.name = kept
                    .name
                    .or_else(|| Some(crate::files::name(&kept.target).into()));
                kept.target.clear();
            }
            let blank = Stack::default();
            let Ok(mut one) = AudioEditor::new(None, kept.channels, kept.rate, blank, 0) else {
                continue;
            };
            one.window_state.shared = self.window_state.shared.clone();
            if one.take_kept(kept) {
                opened.push(one.file);
            }
        }
        let count = opened.len();
        for (n, file) in opened.into_iter().enumerate() {
            self.add_file_state(file, n == 0);
        }
        count
    }

    /// The file in focus made the one `kept` says: whether its list reads.
    fn take_kept(&mut self, kept: KeptFile) -> bool {
        let shared = self.window_state.shared.clone();
        // **a save moves the file the list reads out of its path** and the
        // list goes on naming it by the id it had: known again before the
        // path is asked for the file that is there now
        // (a target let go of above names no file, and none is asked for)
        if let Some((id, source)) = (kept.sources.iter())
            .find(|(id, source)| *id == sources::id_of(&kept.target) && source.path != kept.target)
        {
            shared.moved(*id, &kept.target, source);
        }
        for (id, source) in kept.sources {
            shared.named(&source.path, id);
            self.add_source_as(id, source);
        }
        let rates = self.rates_in(&kept.contents);
        let Some(contents) = parts::Take::read(&Opaque(kept.contents.clone()), &rates) else {
            return false;
        };
        self.file.hold(contents);
        self.ensure_envelope();
        self.file.opened = kept.opened;
        self.file.disk =
            (!kept.target.is_empty()).then(|| crate::on_disk::OnDisk::stamped(&kept.target));
        self.file.target = kept.target;
        self.file.decoded_from = kept.decoded_from;
        self.file.written_format = kept.written_format;
        self.file.depth = kept.depth;
        self.file.unconverted = kept.unconverted;
        self.file.written_rate = kept.written_rate;
        self.file.dither = kept.dither;
        self.file.codec = kept.codec;
        self.file.sample_format = kept.sample_format;
        self.file.name = kept.name;
        self.file.revision = 2;
        self.file.next_revision = 2;
        self.file.dirty = true;
        true
    }
}
