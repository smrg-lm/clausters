//! **The files a take is made of**: the table an open file's list reads, and
//! what is made of it -- the take as its readers read it (the window, the
//! clipboard, the application's reader: [`file_list`], a reference), the list
//! a render reads, and the list written out for a caller that reads it as
//! data.
//!
//! A take lives on disk: its list's parts are spans of files that never
//! change, the one it was opened from and the renders its edits wrote into
//! the editor's working folder. A source's id is a hash of its path, so a
//! file keeps its id across the files an editor holds, the history that
//! names it and the clipboard a copy of it crosses.

use clausters_core::analysis::spectra::Analysis;
use std::collections::BTreeMap;

use clausters_document::clipboard::SegmentPart;
use clausters_document::file::Part;
use clausters_document::{SourceId, parts};
use serde_json::{Value, json};

use crate::audio::renders;

/// **One file a list reads**: where it is, where its peaks are, its shape,
/// and whether the editor wrote it (a render, which goes when nothing names
/// it).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct FileSource {
    pub path: String,
    pub peaks: String,
    pub frames: u64,
    pub channels: u32,
    pub rate: f64,
    pub render: bool,
    /// Which file is at the path (`clausters_core::platform::files::version`),
    /// 0 for one not looked at.
    pub version: u64,
}

impl FileSource {
    /// Its file, its peaks and the spectral summaries beside them, of
    /// each of `analyses` ([`spectra_beside`]).
    pub(crate) fn files(&self, analyses: &[Analysis]) -> Vec<String> {
        [self.path.clone(), self.peaks.clone()]
            .into_iter()
            .chain(spectra_beside(&self.peaks, analyses))
            .collect()
    }
}

/// A file a save moved: its id, where it was, and what it is where it went.
pub(crate) type Moved = (SourceId, String, FileSource);

/// The table of a file's sources, by id.
pub(crate) type Sources = BTreeMap<SourceId, FileSource>;

/// **The id of the file at `path`**: a hash of the path (FNV-1a, 64 bits),
/// the same wherever the file is named.
pub(crate) fn id_of(path: &str) -> SourceId {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in path.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    // Clear of the small numbers a part over a buffer was named by.
    SourceId(hash | (1 << 62))
}

/// **Where the peaks of a file the editor opened are kept**: in its working
/// folder, named after the file and a hash of its path, so two files of one
/// name do not share them and nothing is written beside the user's file.
/// They go with the file's renders when it closes.
pub(crate) fn peaks_for_opened(workspace: &str, path: &str) -> String {
    let name = std::path::Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("take");
    format!("{workspace}/{name}-{:016x}.peaks", id_of(path).0)
}

/// Where the peaks of a render are: beside it.
pub(crate) fn peaks_beside(path: &str) -> String {
    match path.rfind('.') {
        Some(dot) if dot > path.rfind('/').map_or(0, |s| s + 1) => {
            format!("{}.peaks", &path[..dot])
        }
        _ => format!("{path}.peaks"),
    }
}

/// **Where the spectral summaries beside the peaks at `peaks` are**: the
/// summary the measure writes beside them, and the one of each of
/// `analyses` a view kept (`keep_analysis`), all of which go with them
/// (`clausters_core::analysis::spectra::beside_peaks_of`). A summary of
/// an analysis never made is a name with no file.
pub(crate) fn spectra_beside(peaks: &str, analyses: &[Analysis]) -> Vec<String> {
    std::iter::once(Analysis::SUMMARY)
        .chain(analyses.iter().copied())
        .map(|analysis| clausters_core::analysis::spectra::beside_peaks_of(peaks, analysis))
        .collect()
}

/// **The list's parts by location**: each part a span of its file, its
/// frames the file's, with what the file is -- what a copy carries. A part over a source the table does not hold is left
/// out, since nothing could read it.
pub(crate) fn segment_parts(parts: &[Part], sources: &Sources) -> Vec<SegmentPart> {
    parts
        .iter()
        .filter_map(|part| {
            let source = sources.get(&part.source.source)?;
            let range = part.source.range?;
            Some(SegmentPart {
                path: source.path.clone(),
                start: range.start,
                frames: range.len(),
                fade_in: part.fade_in,
                fade_out: part.fade_out,
                fade_in_shape: part.fade_in_shape,
                fade_out_shape: part.fade_out_shape,
                channels: part.channels.clone(),
                source_channels: source.channels,
                source_frames: source.frames,
                source_rate: source.rate,
            })
        })
        .collect()
}

/// **The list a render reads**: the parts over files, at `rate`, `channels`
/// wide; each part's contribution at the list's rate.
pub(crate) fn list(parts: &[Part], sources: &Sources, channels: u32, rate: f64) -> renders::List {
    let mut segments = segment_parts(parts, sources);
    for segment in &mut segments {
        segment.frames =
            clausters_document::parts::contributed(segment.frames, segment.source_rate, rate);
    }
    renders::List {
        parts: segments,
        channels,
        rate,
    }
}

/// **`tree` as its readers read it**: the parts, shared, and the files of
/// `sources` they name, `channels` wide at `rate`. The files are the ones
/// the tree reads, so the cost is how many files and not how many parts.
pub(crate) fn file_list(
    tree: &parts::Tree,
    sources: &Sources,
    channels: u32,
    rate: f64,
) -> parts::FileList {
    let files = tree
        .sources()
        .iter()
        .filter_map(|id| {
            let source = sources.get(id)?;
            Some((
                *id,
                parts::TakeFile {
                    path: source.path.as_str().into(),
                    peaks: Some(source.peaks.as_str().into()),
                    channels: source.channels,
                    frames: source.frames,
                    rate: source.rate,
                    version: source.version,
                },
            ))
        })
        .collect();
    parts::FileList {
        channels,
        rate,
        tree: tree.clone(),
        files: std::sync::Arc::new(files),
    }
}

/// **The list by location, written out** (`segments`'s query): the parts
/// at `rate`, each with its file's peaks. What a caller that reads the list
/// as data asks for; the window is handed the list itself ([`file_list`]).
pub(crate) fn wire_list(parts: &[Part], sources: &Sources, channels: u32, rate: f64) -> Value {
    let list = list(parts, sources, channels, rate);
    let files: BTreeMap<&str, &FileSource> =
        sources.values().map(|s| (s.path.as_str(), s)).collect();
    let parts: Vec<Value> = list
        .parts
        .iter()
        .map(|part| {
            let mut value = serde_json::to_value(part).unwrap_or(Value::Null);
            if let Some(file) = files.get(part.path.as_str()) {
                if !file.peaks.is_empty() {
                    value["peaks"] = json!(file.peaks);
                }
                if file.version != 0 {
                    value["version"] = json!(file.version);
                }
            }
            value
        })
        .collect();
    json!({"channels": channels, "sample_rate": rate, "parts": parts})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_has_one_id_wherever_it_is_named_and_its_peaks_have_a_place() {
        assert_eq!(id_of("/a/take.wav"), id_of("/a/take.wav"));
        assert_ne!(id_of("/a/take.wav"), id_of("/b/take.wav"));
        assert!(id_of("x").0 >= 1 << 62);
        let peaks = peaks_for_opened("/work", "/music/take.wav");
        assert!(peaks.starts_with("/work/take-") && peaks.ends_with(".peaks"));
        assert_eq!(peaks_beside("/work/r1.w64"), "/work/r1.peaks");
        assert_eq!(peaks_beside("/work.d/r1"), "/work.d/r1.peaks");
    }
}
