//! **The takes being recorded, measured as they are written**: a thread that
//! reads what each file grew by, folds it into the file's peaks
//! ([`Measure`]) and keeps what the window has not drawn yet, so a take is on
//! the screen while it is recorded and lands with its picture made.
//!
//! **It reads the file and asks nothing of who writes it.** The engine writes
//! a recording at its path from the first sample, and a header that does not
//! say how long it is reads as long as the file is
//! ([`Layout`](clausters_core::formats::pcm::Layout)), so nothing is added to
//! the thread that writes it, which a recording cannot wait for. All the
//! files are read by one thread, one after the other, each once every so
//! many seconds: how many are recorded at once changes how much it reads and
//! never how many threads read.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use clausters_apps::editing::{Buckets, Following};
use clausters_core::analysis::peaks::measure::{Measure, SUMMARY_BUCKET};
use clausters_core::formats::pcm::{Layout, Reader};
use clausters_core::platform::files;
use clausters_core::platform::threads::{self, Spawned};

/// Frames read at a time.
const BLOCK: usize = 1 << 14;

/// One file, as the two sides of the thread know it.
#[derive(Debug, Default)]
struct File {
    of: Option<Following>,
    /// What was measured and nobody has taken.
    new: Buckets,
    /// Whether it is whole.
    whole: bool,
    /// Whether there is nothing more to wait for of it.
    done: bool,
}

type Files = Arc<Mutex<HashMap<String, File>>>;

/// **The files followed**, and the thread that reads them while there is any.
#[derive(Debug, Default)]
pub(crate) struct Followed {
    files: Files,
    thread: Option<Spawned>,
    /// Whether no thread can be made here, which is asked once.
    alone: bool,
}

fn held(files: &Files) -> MutexGuard<'_, HashMap<String, File>> {
    files.lock().unwrap_or_else(|e| e.into_inner())
}

impl Followed {
    /// The files being written are `said`, and no other.
    pub(crate) fn follow(&mut self, said: &[Following]) {
        if self.alone || (said.is_empty() && self.thread.is_none()) {
            return;
        }
        let mut files = held(&self.files);
        files.retain(|path, _| said.iter().any(|f| f.path == *path));
        for file in said {
            if !files.contains_key(&file.path) {
                let entry = File {
                    of: Some(file.clone()),
                    ..File::default()
                };
                files.insert(file.path.clone(), entry);
            }
        }
        drop(files);
        if said.is_empty() {
            // it finds nothing to read, and ends
            if let Some(thread) = self.thread.take() {
                thread.unpark();
            }
        } else if self.thread.is_none() {
            let files = Arc::clone(&self.files);
            match threads::spawn("take-measure", move || read(&files)) {
                Ok(thread) => self.thread = Some(thread),
                Err(e) => {
                    tracing::warn!("no thread measures what is recorded: {e}");
                    self.alone = true;
                }
            }
        }
    }

    /// What was measured of each of the files at `paths` since this was last
    /// asked, of one round of the thread's.
    pub(crate) fn measured(&mut self, paths: &[&str]) -> Vec<Option<Buckets>> {
        let mut files = held(&self.files);
        let mut taken = |path: &&str| {
            let file = files.get_mut(*path).filter(|f| !f.new.stats.is_empty())?;
            let next = file.new.first + file.new.stats.len() / (file.new.channels * 3);
            let empty = Buckets {
                first: next,
                channels: file.new.channels,
                stats: Vec::new(),
            };
            Some(std::mem::replace(&mut file.new, empty))
        };
        paths.iter().map(&mut taken).collect()
    }

    /// The file at `path` is whole. Whether its peaks are written, or never
    /// will be here.
    pub(crate) fn whole(&mut self, path: &str) -> bool {
        let mut files = held(&self.files);
        let Some(file) = files.get_mut(path).filter(|_| !self.alone) else {
            return true;
        };
        if !std::mem::replace(&mut file.whole, true)
            && let Some(thread) = &self.thread
        {
            thread.unpark();
        }
        file.done
    }
}

/// A file as the thread reads it.
struct Reading {
    of: Following,
    measure: Measure,
    /// The buckets the other side was given.
    told: usize,
}

/// **The thread's life**: every file read as far as it goes, then a rest as
/// long as the shortest of their pieces, until none is left.
fn read(files: &Files) {
    let mut open: HashMap<String, Reading> = HashMap::new();
    loop {
        let now: Vec<(Following, bool)> = (held(files).values())
            .filter(|f| !f.done)
            .filter_map(|f| Some((f.of.clone()?, f.whole)))
            .collect();
        open.retain(|path, _| now.iter().any(|(f, _)| f.path == *path));
        if now.is_empty() && held(files).is_empty() {
            return;
        }
        let ends: Vec<bool> = now.iter().map(|(of, _)| grown(&mut open, of)).collect();
        tell(files, &mut open, &now);
        for ((of, whole), ends) in now.iter().zip(ends) {
            if *whole {
                if let Some(reading) = open.remove(&of.path).filter(|_| ends)
                    && let Err(e) = written(reading)
                {
                    tracing::warn!("the peaks of what was recorded: {e}");
                }
                finished(files, &of.path);
            }
        }
        let rest = (now.iter().map(|(f, _)| f.every)).fold(f64::INFINITY, f64::min);
        if held(files).values().any(|f| f.whole && !f.done) {
            continue;
        }
        std::thread::park_timeout(Duration::from_secs_f64(rest.clamp(0.05, 60.0)));
    }
}

/// **What was read of each file, told at once**: those of a recording as far
/// as the one the disk was given least of, so none runs ahead of another.
fn tell(files: &Files, open: &mut HashMap<String, Reading>, now: &[(Following, bool)]) {
    let mut reach: HashMap<u64, usize> = HashMap::new();
    for (of, _) in now {
        // one not there yet holds the others back as one with nothing in it
        let reading = open.get(&of.path);
        let closed = reading.map_or(0, |r| r.measure.frames() as usize / SUMMARY_BUCKET);
        let least = reach.entry(of.recording).or_insert(closed);
        *least = closed.min(*least);
    }
    let mut files = held(files);
    for (of, _) in now {
        let (Some(reading), Some(file)) = (open.get_mut(&of.path), files.get_mut(&of.path)) else {
            continue;
        };
        let channels = reading.measure.channels();
        let count = reach[&of.recording].saturating_sub(reading.told);
        let stats = reading.measure.buckets_from(reading.told);
        let stats = &stats[..(count * channels * 3).min(stats.len())];
        if stats.is_empty() {
            continue;
        }
        if file.new.stats.is_empty() {
            file.new.first = reading.told;
        }
        file.new.channels = channels;
        file.new.stats.extend(stats);
        reading.told += count;
    }
}

/// The peaks of a file read to its end, written in a folder that the first
/// take of a multitrack makes.
fn written(reading: Reading) -> Result<(), String> {
    let peaks = &reading.of.peaks;
    if let Some(folder) = std::path::Path::new(peaks).parent() {
        files::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    reading.measure.write(peaks)
}

/// There is nothing more to wait for of the file at `path`.
fn finished(files: &Files, path: &str) {
    if let Some(file) = held(files).get_mut(path) {
        file.done = true;
    }
}

/// **What the file `of` grew by, folded into its measure**: nothing of one
/// that is not there yet, or that cannot be read while it is written, which
/// is looked at again the next time. Whether it was read to its end.
fn grown(open: &mut HashMap<String, Reading>, of: &Following) -> bool {
    let Ok(layout) = Layout::open(&of.path) else {
        return false;
    };
    let Ok(mut reader) = Reader::open(&layout) else {
        return false;
    };
    let reading = open.entry(of.path.clone()).or_insert_with(|| Reading {
        of: of.clone(),
        measure: Measure::new(layout.channels),
        told: 0,
    });
    let mut block = Vec::new();
    while reading.measure.frames() < layout.frames {
        match reader.read(reading.measure.frames(), BLOCK, &mut block) {
            Ok(read) if read > 0 => reading.measure.push(&block),
            _ => return false,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use clausters_core::analysis::peaks::MultiPyramid;
    use clausters_core::formats::pcm::Writer;

    fn until(mut there: impl FnMut() -> bool) {
        let since = std::time::Instant::now();
        while !there() {
            assert!(since.elapsed().as_secs() < 10, "it never came");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// **A file is measured as it is written**: what is told of it, piece by
    /// piece, are the buckets of its summary, each once, and its peaks are
    /// there once it is whole, those of a file measured at once.
    #[test]
    fn a_file_is_measured_as_it_is_written() {
        let dir = std::env::temp_dir().join(format!("clausters-following-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("take.wav").to_string_lossy().into_owned();
        let peaks = dir.join("peaks/take.peaks").to_string_lossy().into_owned();
        let said = [Following {
            path: path.clone(),
            peaks: peaks.clone(),
            recording: 1,
            every: 0.05,
        }];
        let mut followed = Followed::default();
        // asked for ahead of its first sample
        followed.follow(&said);
        assert_eq!(followed.measured(&[&path]), [None]);
        let samples: Vec<f32> = (0..2 * 100_000)
            .map(|i| (i as f32 * 0.0021).sin())
            .collect();
        let mut writer = Writer::record(&path, 2, 48_000.0, "float").unwrap();
        let (mut stats, mut pieces) = (Vec::new(), 0);
        let mut take = |followed: &mut Followed| {
            if let Some(new) = followed.measured(&[&path]).remove(0) {
                assert_eq!((new.first * 6, new.channels), (stats.len(), 2));
                stats.extend(new.stats);
                pieces += 1;
            }
            stats.len() / 6
        };
        for half in samples.chunks(samples.len() / 2) {
            let before = take(&mut followed);
            writer.write(half).unwrap();
            until(|| take(&mut followed) > before + 50);
        }
        writer.finalize().unwrap();
        until(|| followed.whole(&path));
        assert_eq!(take(&mut followed), samples.len() / 2 / SUMMARY_BUCKET);
        assert!(pieces >= 2);
        let whole = MultiPyramid::build_interleaved(&samples, 2, SUMMARY_BUCKET);
        let read = MultiPyramid::read_cache(&peaks).unwrap().expect("peaks");
        assert_eq!(read.to_bytes(), whole.to_bytes());
        // let go of, the thread ends
        followed.follow(&[]);
        assert!(followed.thread.is_none() && followed.whole(&path));
        // the folder this test made
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// **The takes of a recording are told as far as each other**, though the
    /// disk was given more of one; and the longer one goes on once the other
    /// catches up.
    #[test]
    fn the_takes_of_a_recording_are_told_together() {
        let dir = std::env::temp_dir().join(format!("clausters-together-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = |n: u32| dir.join(format!("{n}.wav")).to_string_lossy().into_owned();
        let paths = [path(1), path(2)];
        let said = paths.each_ref().map(|path| Following {
            path: path.clone(),
            peaks: format!("{path}.peaks"),
            recording: 1,
            every: 0.05,
        });
        let writer = |path: &String| Writer::record(path, 1, 48_000.0, "float").unwrap();
        let mut writers = paths.each_ref().map(writer);
        // each write longer than what a writer keeps back
        let block = vec![0.5f32; 500 * SUMMARY_BUCKET];
        writers[0].write(&block).unwrap();
        writers[1].write(&block[..200 * SUMMARY_BUCKET]).unwrap();
        let mut followed = Followed::default();
        followed.follow(&said);
        let mut told = [0, 0];
        let mut reach = |followed: &mut Followed, to: usize| {
            until(|| {
                let new = followed.measured(&[&paths[0], &paths[1]]);
                for (told, new) in told.iter_mut().zip(new) {
                    *told += new.map_or(0, |new| new.stats.len() / 3);
                }
                assert_eq!(told[0], told[1]);
                told[0] == to
            });
        };
        reach(&mut followed, 200);
        writers[1].write(&block[..300 * SUMMARY_BUCKET]).unwrap();
        reach(&mut followed, 500);
        followed.follow(&[]);
        // the folder this test made
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
