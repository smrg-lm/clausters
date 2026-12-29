//! The answerer over real files: a list's shape, its summary at a coarse
//! level from peaks alone, an edit's list, a zoom's samples, and files with no
//! peaks or stale ones.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use clausters_core::analysis::peaks::{MultiPyramid, SpanStats};
use clausters_core::wire::osc::{OscMessage, OscType};
use serde_json::json;

use super::answer::{Answer, Answerer, Got, Need, What};
use super::native::{Disk, answer};
use super::{List, is_list_key, list_key_of};

fn noise(n: usize, seed: u32) -> Vec<f32> {
    let mut s = seed.max(1);
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            (s as f32 / u32::MAX as f32) * 1.6 - 0.8
        })
        .collect()
}

/// A directory of this test's own, emptied first.
fn scratch(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("clausters-gui-disk-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Writes `samples` (interleaved) as a float W64 and, when asked, its peaks
/// at the base bucket of 256. Answers the two paths.
fn take(dir: &Path, name: &str, samples: &[f32], channels: usize, peaks: bool) -> (String, String) {
    let path = dir
        .join(format!("{name}.w64"))
        .to_string_lossy()
        .into_owned();
    let mut w =
        clausters_core::formats::pcm::Writer::create(&path, channels, 48_000.0, "float").unwrap();
    w.write(samples).unwrap();
    w.finalize().unwrap();
    let peaks_path = dir
        .join(format!("{name}.peaks"))
        .to_string_lossy()
        .into_owned();
    if peaks {
        MultiPyramid::build_interleaved(samples, channels, 256)
            .write_cache(&peaks_path)
            .unwrap();
    }
    (path, peaks_path)
}

fn part(
    path: &str,
    peaks: Option<&str>,
    start: usize,
    frames: usize,
    source: (usize, usize),
) -> serde_json::Value {
    let mut p = json!({
        "path": path, "start": start, "frames": frames,
        "source_channels": source.0, "source_frames": source.1, "source_rate": 48000.0,
    });
    if let Some(peaks) = peaks {
        p["peaks"] = json!(peaks);
    }
    p
}

fn list(channels: usize, parts: Vec<serde_json::Value>) -> Arc<List> {
    List::parse(&json!({"channels": channels, "sample_rate": 48000.0, "parts": parts})).unwrap()
}

fn ask(answerer: &mut Answerer, io: &mut Disk, addr: &str, args: Vec<OscType>) -> OscMessage {
    answer(
        answerer,
        io,
        &OscMessage {
            addr: addr.into(),
            args,
        },
    )
    .expect("an answer")
}

/// The whole grid at `bucket`, walked reply by reply as the fetch machine
/// walks it.
fn summary(
    answerer: &mut Answerer,
    io: &mut Disk,
    key: i32,
    bucket: usize,
    channels: usize,
) -> Vec<f32> {
    let mut stats = Vec::new();
    let mut next = 0i64;
    loop {
        let reply = ask(
            answerer,
            io,
            "/buffer_summary",
            vec![
                OscType::Int(key),
                OscType::Int(bucket as i32),
                OscType::Long(next),
                OscType::Int(-1),
            ],
        );
        let [_, OscType::Long(start), _, OscType::Blob(blob)] = reply.args.as_slice() else {
            panic!("{reply:?}");
        };
        assert_eq!(*start, next);
        let got: Vec<f32> = clausters_core::wire::osc::blob_samples(blob).collect();
        if got.is_empty() {
            return stats;
        }
        next += (got.len() / (channels * 3) * bucket) as i64;
        stats.extend(got);
    }
}

/// What a list's samples hold, for one channel and span, read directly.
fn direct(
    list: &List,
    data: &[&[f32]],
    channels: usize,
    ch: usize,
    a: usize,
    b: usize,
) -> SpanStats {
    let parts = list.parts();
    let paths: Vec<_> = parts.iter().map(|p| p.path.clone()).collect();
    let values: Vec<f32> = (a..b.min(list.frames))
        .map(|f| {
            let i = clausters_core::takes::segments::part_at(&parts, f).unwrap();
            let p = &parts[i];
            let src = paths.iter().position(|q| *q == p.path).unwrap();
            p.span.read_with(f - p.span.start(), ch, |sf, sc| {
                data[src.min(data.len() - 1)][sf * channels + sc]
            })
        })
        .collect();
    SpanStats::of(&values)
}

#[test]
fn a_list_key_is_below_every_buffer_and_absence() {
    assert!(is_list_key(-2) && !is_list_key(-1) && !is_list_key(0));
    let msg = OscMessage {
        addr: "/buffer_summary".into(),
        args: vec![OscType::Int(-7)],
    };
    assert_eq!(list_key_of(&msg), Some(-7));
    let msg = OscMessage {
        addr: "/buffer_query".into(),
        args: vec![OscType::Int(3)],
    };
    assert_eq!(list_key_of(&msg), None);
}

/// **A take opened as it is reads its peaks and no sample**: its shape is
/// the file's, and its summary at a coarse bucket is the file's own level.
#[test]
fn a_file_opened_whole_is_drawn_from_its_peaks_alone() {
    let dir = scratch("whole");
    let frames = 1 << 20;
    let data = noise(frames * 2, 3);
    let (path, peaks) = take(&dir, "a", &data, 2, true);
    let l = list(2, vec![part(&path, Some(&peaks), 0, frames, (2, frames))]);
    let mut answerer = Answerer::default();
    let mut io = Disk::default();
    answerer.define(-2, l.clone());
    let q = ask(
        &mut answerer,
        &mut io,
        "/buffer_query",
        vec![OscType::Int(-2)],
    );
    assert_eq!(
        q.args[..3],
        [
            OscType::Int(-2),
            OscType::Int(frames as i32),
            OscType::Int(2)
        ]
    );
    let bucket = 1 << 13;
    let stats = summary(&mut answerer, &mut io, -2, bucket, 2);
    assert_eq!(stats.len(), frames / bucket * 6);
    assert_eq!(answerer.samples_read, 0, "no sample was read");
    for i in 0..frames / bucket {
        for ch in 0..2 {
            let want = direct(&l, &[&data], 2, ch, i * bucket, (i + 1) * bucket);
            let got = &stats[(i * 2 + ch) * 3..][..3];
            assert_eq!(
                (got[0], got[1]),
                (want.min, want.max),
                "bucket {i} channel {ch}"
            );
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// **A file is forgotten with the last list over it**: a read of its peaks
/// still on its way when its window closed (and its working folder went)
/// lands on nothing, while a file another list names keeps what was read.
#[test]
fn a_read_landing_after_its_last_list_went_is_dropped() {
    let dir = scratch("gone");
    let frames = 1 << 16;
    let data = noise(frames, 9);
    let (path, peaks) = take(&dir, "a", &data, 1, true);
    let (other, other_peaks) = take(&dir, "b", &data, 1, true);
    let mut answerer = Answerer::default();
    let mut io = Disk::default();
    answerer.define(
        -2,
        list(1, vec![part(&path, Some(&peaks), 0, frames, (1, frames))]),
    );
    answerer.define(
        -3,
        list(
            1,
            vec![part(&other, Some(&other_peaks), 0, frames, (1, frames))],
        ),
    );
    answerer.define(
        -4,
        list(
            1,
            vec![part(&other, Some(&other_peaks), 0, frames, (1, frames))],
        ),
    );
    let ask = |key: i32| OscMessage {
        addr: "/buffer_summary".into(),
        args: vec![
            OscType::Int(key),
            OscType::Int(1 << 12),
            OscType::Long(0),
            OscType::Int(-1),
        ],
    };
    // read until what is left is a level of the peaks file
    let level = loop {
        let Answer::Need(needs) = answerer.answer(&ask(-2)) else {
            panic!("a level is read before the answer");
        };
        if let Some(n) = needs.iter().find(|n| {
            matches!(
                n,
                Need::Read {
                    what: What::Level { .. },
                    ..
                }
            )
        }) {
            break n.clone();
        }
        for need in needs {
            let got = io.read(&need);
            answerer.deliver(&need, got);
        }
    };
    summary(&mut answerer, &mut io, -3, 1 << 12, 1);
    assert!(answerer.knows(&peaks) && answerer.knows(&other_peaks));
    answerer.forget(-2);
    answerer.forget(-3);
    let _ = std::fs::remove_file(&peaks);
    answerer.deliver(&level, Err("NotFoundError".into()));
    assert!(!answerer.knows(&peaks), "the late read lands on nothing");
    assert!(!answerer.knows(&path));
    assert!(
        answerer.knows(&other_peaks),
        "a file another list names is kept"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// **A mono file under a stereo list is drawn on both channels**, as every
/// reader of a part plays it: the drawing and the playing read one map.
#[test]
fn a_mono_file_under_a_stereo_list_is_drawn_on_both_channels() {
    let dir = scratch("mono");
    let frames = 1 << 16;
    let data = noise(frames, 7);
    let (path, peaks) = take(&dir, "m", &data, 1, true);
    let l = list(2, vec![part(&path, Some(&peaks), 0, frames, (1, frames))]);
    let mut answerer = Answerer::default();
    let mut io = Disk::default();
    answerer.define(-2, l);
    let bucket = 1 << 12;
    let stats = summary(&mut answerer, &mut io, -2, bucket, 2);
    assert_eq!(stats.len(), frames / bucket * 6);
    for column in stats.as_chunks::<6>().0 {
        assert_eq!(column[..3], column[3..], "both channels are the file's");
        assert!(column[1] > column[0], "and neither is silence");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// **An edit is drawn from the peaks already held**: a paste shifts the tail
/// off the file's grid, and at a coarse bucket only the fades and the cuts
/// are read from samples. Each column holds what its samples hold and
/// reaches at most a thirty-second of itself past its span, or a base
/// bucket where that is more -- an eighth of a column of eight base
/// buckets, the finest that is folded so (a take of minutes seen whole in a
/// wide window is drawn at sixteen).
#[test]
fn a_paste_is_drawn_from_peaks_and_its_seams() {
    let dir = scratch("paste");
    let frames = 1 << 20;
    let data = noise(frames, 5);
    let (path, peaks) = take(&dir, "a", &data, 1, true);
    let mut pasted = part(&path, Some(&peaks), 500_003, 48_001, (1, frames));
    pasted["fade_in"] = json!(64);
    pasted["fade_out"] = json!(64);
    let l = list(
        1,
        vec![
            part(&path, Some(&peaks), 0, 300_017, (1, frames)),
            pasted,
            part(&path, Some(&peaks), 300_017, frames - 300_017, (1, frames)),
        ],
    );
    for bucket in [1 << 11, 1 << 12, 1 << 14] {
        let mut answerer = Answerer::default();
        let mut io = Disk::default();
        answerer.define(-3, l.clone());
        let stats = summary(&mut answerer, &mut io, -3, bucket, 1);
        // Two fades of 64 and the cut edges of four bodies, a base bucket
        // each at most.
        assert!(
            answerer.samples_read <= 2 * 64 + 4 * 256,
            "{} samples read at {bucket}",
            answerer.samples_read
        );
        let slack = (bucket / 32).max(256);
        for i in 0..l.frames / bucket {
            let (a, b) = (i * bucket, (i + 1) * bucket);
            let inside = direct(&l, &[&data], 1, 0, a, b);
            let around = direct(&l, &[&data], 1, 0, a.saturating_sub(slack), b + slack);
            let got = &stats[i * 3..][..3];
            // The column's own samples are inside what it draws, and what
            // it draws is inside what the list holds the slack either side:
            // a column's edge is rounded within its part, and a cut is
            // exact.
            assert!(
                got[0] <= inside.min && got[1] >= inside.max,
                "bucket {i} at {bucket}"
            );
            assert!(
                got[0] >= around.min && got[1] <= around.max,
                "bucket {i} at {bucket}"
            );
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// **A zoom reads the span it shows**: the samples come back as the list's,
/// fades and map included, and nothing past the span is read.
#[test]
fn a_zoom_reads_only_its_span() {
    let dir = scratch("zoom");
    let frames = 200_000;
    let a = noise(frames * 2, 7);
    let b = noise(frames, 9);
    let (pa, _) = take(&dir, "a", &a, 2, false);
    let (pb, _) = take(&dir, "b", &b, 1, false);
    let mut first = part(&pa, None, 1_000, 50_000, (2, frames));
    first["channels"] = json!([1, -1]);
    first["fade_out"] = json!(300);
    let l = list(2, vec![first, part(&pb, None, 10, 60_000, (1, frames))]);
    let mut answerer = Answerer::default();
    let mut io = Disk::default();
    answerer.define(-4, l.clone());
    let (start, count) = (49_800 * 2, 4_096);
    let reply = ask(
        &mut answerer,
        &mut io,
        "/buffer_getRange",
        vec![
            OscType::Int(-4),
            OscType::Int(start as i32),
            OscType::Int(count),
        ],
    );
    let OscType::Blob(blob) = &reply.args[2] else {
        panic!("{reply:?}");
    };
    let got: Vec<f32> = clausters_core::wire::osc::blob_samples(blob).collect();
    assert_eq!(got.len(), 4_096);
    for (i, v) in got.iter().enumerate() {
        let flat = start + i;
        let (f, ch) = (flat / 2, flat % 2);
        let p = l.part_at(f).unwrap();
        let want = if f < 50_000 {
            p.span.read_with(f, ch, |sf, sc| a[sf * 2 + sc])
        } else {
            p.span.read_with(f - 50_000, ch, |sf, _| b[sf])
        };
        assert_eq!(*v, want, "frame {f} channel {ch}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A file with no peaks, or with peaks of another take, is summarized from
/// its samples and exactly.
#[test]
fn no_peaks_or_stale_ones_fall_back_to_the_samples() {
    let dir = scratch("stale");
    let frames = 100_000;
    let data = noise(frames, 11);
    let (path, peaks) = take(&dir, "a", &data, 1, false);
    // Peaks of a shorter take, under the name this one's would have.
    MultiPyramid::build_interleaved(&data[..90_000], 1, 256)
        .write_cache(&peaks)
        .unwrap();
    let l = list(1, vec![part(&path, Some(&peaks), 0, frames, (1, frames))]);
    let mut answerer = Answerer::default();
    let mut io = Disk::default();
    answerer.define(-5, l.clone());
    let stats = summary(&mut answerer, &mut io, -5, 1 << 12, 1);
    assert!(answerer.samples_read >= frames / 2, "read its samples");
    for i in 0..frames >> 12 {
        let want = direct(&l, &[&data], 1, 0, i << 12, (i + 1) << 12);
        assert_eq!(
            (stats[i * 3], stats[i * 3 + 1]),
            (want.min, want.max),
            "bucket {i}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// **A file replaced at its path is answered as it is now**, once a list says
/// it is another version: its peaks, its samples and what the lists' nodes came
/// to are read again, however close the two were written, and a file put there
/// by a rename is not read by the one that was open.
#[test]
fn a_file_replaced_is_answered_by_what_is_there_now() {
    let dir = scratch("replaced");
    let frames = 1 << 16;
    let loud = noise(frames, 3);
    let soft: Vec<f32> = loud.iter().map(|v| v * 0.1).collect();
    let (path, peaks) = take(&dir, "a", &loud, 1, true);
    let named = |version: u64| {
        let mut part = part(&path, Some(&peaks), 0, frames, (1, frames));
        part["version"] = json!(version);
        list(1, vec![part])
    };
    let mut answerer = Answerer::default();
    let mut io = Disk::default();
    answerer.define(-7, named(1));
    let peak = |stats: &[f32]| stats.chunks(3).map(|s| s[1]).fold(0.0f32, f32::max);
    let was = peak(&summary(&mut answerer, &mut io, -7, 1 << 12, 1));
    let sample = |answerer: &mut Answerer, io: &mut Disk| {
        let args = [-7, 0, 100].map(OscType::Int).to_vec();
        let reply = ask(answerer, io, "/buffer_getRange", args);
        let blob = reply.args.iter().find_map(|arg| match arg {
            OscType::Blob(blob) => clausters_core::wire::osc::blob_samples(blob).nth(50),
            _ => None,
        });
        blob.expect("the samples")
    };
    assert_eq!(sample(&mut answerer, &mut io), loud[50]);

    let (other, other_peaks) = take(&dir, "b", &soft, 1, true);
    std::fs::rename(other, &path).unwrap();
    std::fs::rename(other_peaks, &peaks).unwrap();
    answerer.define(-7, named(1));
    assert_eq!(
        peak(&summary(&mut answerer, &mut io, -7, 1 << 12, 1)),
        was,
        "the same version is read once"
    );
    answerer.define(-7, named(2));
    let now = peak(&summary(&mut answerer, &mut io, -7, 1 << 12, 1));
    assert!((now - was * 0.1).abs() < 1e-6, "{now} of {was}");
    assert_eq!(sample(&mut answerer, &mut io), soft[50]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// **Peaks named before they were whole are looked at again**: a list named
/// while the measure an open starts is still writing its peaks reads its
/// samples, and once the peaks are whole it folds them -- where it held them
/// unusable for the session, every reply over a take of hours read a bucket
/// of samples and no more.
#[test]
fn peaks_named_before_they_are_whole_are_looked_at_again() {
    let dir = scratch("late");
    let frames = 1 << 20;
    let data = noise(frames, 5);
    let (path, peaks) = take(&dir, "a", &data, 1, false);
    // half the peaks file, as a measure under way leaves it
    MultiPyramid::build_interleaved(&data, 1, 256)
        .write_cache(&peaks)
        .unwrap();
    let whole = std::fs::read(&peaks).unwrap();
    std::fs::write(&peaks, &whole[..whole.len() / 2]).unwrap();
    let l = list(1, vec![part(&path, Some(&peaks), 0, frames, (1, frames))]);
    let mut answerer = Answerer::default();
    let mut io = Disk::default();
    answerer.define(-6, l);
    let bucket = 1 << 14;
    summary(&mut answerer, &mut io, -6, bucket, 1);
    assert!(answerer.samples_read >= frames / 2, "read its samples");
    std::fs::write(&peaks, &whole).unwrap();
    for _ in 0..64 {
        ask(
            &mut answerer,
            &mut io,
            "/buffer_query",
            vec![OscType::Int(-6)],
        );
    }
    let before = answerer.samples_read;
    let stats = summary(&mut answerer, &mut io, -6, bucket, 1);
    assert_eq!(stats.len(), frames / bucket * 3);
    assert_eq!(answerer.samples_read, before, "folded from its peaks");
    let _ = std::fs::remove_dir_all(&dir);
}

/// **A take placed before it is measured is drawn from its peaks once they
/// are there**: its list names none, or an empty name, and the next names
/// them. The empty name was kept as the file's own, so a take dropped on a
/// multitrack read all its samples for as long as a list read it.
#[test]
fn a_take_measured_after_it_was_placed_is_drawn_from_its_peaks() {
    let dir = scratch("placed");
    let frames = 1 << 18;
    let data = noise(frames, 5);
    let (path, peaks) = take(&dir, "a", &data, 1, true);
    for unmeasured in [None, Some("")] {
        let named = |peaks| list(1, vec![part(&path, peaks, 0, frames, (1, frames))]);
        let mut answerer = Answerer::default();
        let mut io = Disk::default();
        answerer.define(-6, named(unmeasured));
        summary(&mut answerer, &mut io, -6, 1 << 14, 1);
        assert_eq!(answerer.samples_read, frames, "{unmeasured:?}");
        answerer.define(-7, named(Some(&peaks)));
        answerer.forget(-6);
        summary(&mut answerer, &mut io, -7, 1 << 13, 1);
        assert_eq!(answerer.samples_read, frames, "{unmeasured:?}: its peaks");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A key nobody names is absent, as a freed buffer is.
#[test]
fn a_forgotten_list_is_absent() {
    let mut answerer = Answerer::default();
    let mut io = Disk::default();
    let q = ask(
        &mut answerer,
        &mut io,
        "/buffer_query",
        vec![OscType::Int(-9)],
    );
    assert_eq!(q.args[1], OscType::Int(-1));
}

/// Every column of a span, walked reply by reply as a view asks for them:
/// each column's channels in turn, `window / 2` bytes each.
fn spectrum(
    answerer: &mut Answerer,
    io: &mut Disk,
    key: i32,
    (start, hop, columns, window): (usize, usize, usize, usize),
    channels: usize,
) -> Vec<u8> {
    let mut got = Vec::new();
    let mut done = 0;
    while done < columns {
        let reply = ask(
            answerer,
            io,
            "/buffer_spectrum",
            vec![
                OscType::Int(key),
                OscType::Long((start + done * hop) as i64),
                OscType::Int(hop as i32),
                OscType::Int((columns - done) as i32),
                OscType::Int(window as i32),
            ],
        );
        let Some(OscType::Blob(blob)) = reply.args.last() else {
            panic!("{reply:?}");
        };
        let answered = blob.len() / (channels * window / 2);
        assert!(answered > 0, "a reply answers a column at least");
        done += answered;
        got.extend_from_slice(blob);
    }
    got
}

/// **A list's spectrogram is composed from its files' columns**, as its
/// summary is from their peaks: a column inside a part is the window its
/// file holds at the nearest point of a grid of the hop laid over the file,
/// so after a cut the columns of what was there before are found again and
/// only the seam's are analyzed.
#[test]
fn an_edit_s_spectrogram_is_composed_from_the_columns_analyzed_before() {
    let dir = scratch("columns");
    let frames = 1 << 17;
    let data = noise(frames, 11);
    let (path, _) = take(&dir, "a", &data, 1, false);
    let (hop, window) = (512, 1024);
    let mut answerer = Answerer::default();
    let mut io = Disk::default();
    answerer.define(-2, list(1, vec![part(&path, None, 0, frames, (1, frames))]));
    let columns = (frames - window) / hop;
    let whole = spectrum(&mut answerer, &mut io, -2, (0, hop, columns, window), 1);
    let analyzed = answerer.columns_analyzed;
    assert_eq!(analyzed, columns, "each column analyzed once");
    // a column is the file's window where the grid puts it
    let (hann, gain) = clausters_core::analysis::stft::analysis_window(window);
    let column_at = |at: usize| -> Vec<u8> {
        let mut out = vec![0.0f32; window / 2];
        clausters_core::analysis::stft::column_into(
            &data[at..at + window],
            &hann,
            gain,
            &mut vec![0.0; window],
            &mut vec![0.0; window / 2],
            &mut out,
        );
        out.iter()
            .map(|m| clausters_core::analysis::stft::quantize(*m))
            .collect()
    };
    assert_eq!(&whole[7 * 512..8 * 512], column_at(7 * hop).as_slice());
    // A cut of 10_001 frames, off the grid: what follows it moves by that
    // much, and its columns are the ones already analyzed.
    let cut = (40_000, 10_001);
    let edited = list(
        1,
        vec![
            part(&path, None, 0, cut.0, (1, frames)),
            part(
                &path,
                None,
                cut.0 + cut.1,
                frames - cut.0 - cut.1,
                (1, frames),
            ),
        ],
    );
    answerer.define(-3, edited.clone());
    let columns = (edited.frames - window) / hop;
    let after = spectrum(&mut answerer, &mut io, -3, (0, hop, columns, window), 1);
    let fresh = answerer.columns_analyzed - analyzed;
    assert!(
        fresh <= 4,
        "only the windows over the seam are analyzed: {fresh} of {columns}"
    );
    assert!(answerer.columns_reused >= columns - 4);
    // past the cut, a column at list frame f is the file's at the grid point
    // nearest f + the cut
    let c = 100;
    let f = c * hop;
    assert!(f > cut.0 + window);
    let at = (f + cut.1 + hop / 2) / hop * hop;
    assert_eq!(&after[c * 512..(c + 1) * 512], column_at(at).as_slice());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Writes the spectral summary of `samples` (interleaved) beside the peaks at
/// `peaks`, as the UGen that writes the peaks writes it, and answers it.
fn summary_beside(
    peaks: &str,
    samples: &[f32],
    channels: usize,
) -> clausters_core::analysis::spectra::Spectra {
    use clausters_core::analysis::spectra::{Accumulator, Spectra, beside_peaks};
    let mut acc = Accumulator::new(channels);
    acc.set_channels(channels);
    let mut columns = Vec::new();
    let mut done = |col: &[u8]| columns.extend_from_slice(col);
    for frame in samples.chunks_exact(channels) {
        acc.push(|c| frame[c], &mut done);
    }
    acc.finish(&mut done);
    let spectra = Spectra::from_columns(samples.len() / channels, channels, &columns).unwrap();
    spectra.write(beside_peaks(peaks)).unwrap();
    spectra
}

/// **A zoomed-out spectrogram of a list is read from its files' spectral
/// summaries, with no sample**: a column of the view is, for each part it
/// crosses, the mean power of the summary's columns whose middle falls in
/// what the part plays there, a fade lowering what its part gives; and where a
/// file has no summary the same columns are analyzed from the samples.
#[test]
fn a_zoomed_out_spectrogram_is_read_from_the_spectral_summaries() {
    use clausters_core::analysis::spectra::{BINS, COLUMN_FRAMES, HOP, WINDOW};
    let dir = scratch("spectra");
    let frames = 12 * COLUMN_FRAMES + 333;
    let channels = 2;
    let data = noise(frames * channels, 5);
    let (path, peaks) = take(&dir, "a", &data, channels, true);
    let kept = summary_beside(&peaks, &data, channels);
    // a cut off every grid, and a fade on the second part
    let cut = (3 * COLUMN_FRAMES + 1_001, 2 * COLUMN_FRAMES + 77);
    let mut second = part(
        &path,
        Some(&peaks),
        cut.0 + cut.1,
        frames - cut.0 - cut.1,
        (2, frames),
    );
    second["fade_in"] = json!(COLUMN_FRAMES);
    let edited = list(
        channels,
        vec![part(&path, Some(&peaks), 0, cut.0, (2, frames)), second],
    );
    let mut answerer = Answerer::default();
    let mut io = Disk::default();
    answerer.define(-2, edited.clone());
    let hop = 2 * COLUMN_FRAMES;
    let columns = edited.frames.div_ceil(hop);
    let got = spectrum(
        &mut answerer,
        &mut io,
        -2,
        (0, hop, columns, WINDOW),
        channels,
    );
    assert_eq!(answerer.samples_read, 0, "no sample read");
    assert_eq!(answerer.columns_summarized, columns);
    // the same rule, over the summary held in memory
    let parts = edited.parts();
    for c in 0..columns {
        let (a, b) = (c * hop, ((c + 1) * hop).min(edited.frames));
        for ch in 0..channels {
            let mut want = clausters_core::analysis::stft::PowerMean::new(BINS);
            for p in &parts {
                let s = &p.span;
                let (pa, pb) = (a.max(s.start()), b.min(s.end()));
                if pa >= pb {
                    continue;
                }
                let from = s.src_start + pa - s.start();
                let to = from + (pb - pa);
                let n = kept.head.lens[0];
                let first = |f: usize| {
                    f.saturating_sub(COLUMN_FRAMES / 2)
                        .div_ceil(COLUMN_FRAMES)
                        .min(n)
                };
                let (mut k0, mut k1) = (first(from), first(to));
                if k0 >= k1 {
                    k0 = (from / COLUMN_FRAMES).min(n - 1);
                    k1 = k0 + 1;
                }
                let (i0, i1) = (pa - s.start(), pb - s.start());
                let shift = if i1 > s.fade_in {
                    0
                } else {
                    let g = s.gain(i0).max(s.gain(i1 - 1));
                    (20.0 * g.log10() / clausters_core::analysis::stft::REF_FLOOR * 255.0).round()
                        as u8
                };
                let gain = clausters_core::analysis::stft::power_of(1.0 - f32::from(shift) / 255.0);
                for k in k0..k1 {
                    want.add_bytes(kept.column(ch, 0, k), 1.0, gain);
                }
            }
            // the mean of the finest columns, which the answer folds through
            // the levels above, each a byte apiece: within a step or two
            let want = want.bytes();
            let at = (c * channels + ch) * BINS;
            assert!(
                got[at..at + BINS]
                    .iter()
                    .zip(&want)
                    .all(|(g, w)| g.abs_diff(*w) <= 2),
                "column {c} channel {ch}: {:?} {want:?}",
                &got[at..at + BINS]
            );
        }
    }
    // A file with no summary: the same view is analyzed, every window of it
    // on the grid of the hop.
    let (bare, _) = take(&dir, "b", &data, channels, false);
    let plain = list(channels, vec![part(&bare, None, 0, frames, (2, frames))]);
    let mut answerer = Answerer::default();
    answerer.define(-3, plain);
    let got = spectrum(
        &mut answerer,
        &mut io,
        -3,
        (0, hop, frames.div_ceil(hop), WINDOW),
        channels,
    );
    assert_eq!(answerer.columns_summarized, 0);
    // inside the file each channel's window is its file's; the last ones,
    // reaching past the end, are read through the list
    let windows = answerer.columns_analyzed + channels * answerer.list_windows;
    assert!(
        windows >= channels * (frames / HOP),
        "every window analyzed: {windows}"
    );
    assert_eq!(got.len(), frames.div_ceil(hop) * channels * BINS);
    let _ = std::fs::remove_dir_all(&dir);
}

/// **A view of some of the bins is answered those alone**: the same columns
/// cut to the bins asked for, whether they are read from a summary, are the
/// mean of many windows or are one.
#[test]
fn a_view_of_some_bins_is_answered_no_other() {
    use clausters_core::analysis::spectra::{BINS, COLUMN_FRAMES, WINDOW};
    let dir = scratch("bins");
    let frames = 6 * COLUMN_FRAMES;
    let data = noise(frames * 2, 8);
    let (path, peaks) = take(&dir, "a", &data, 2, true);
    summary_beside(&peaks, &data, 2);
    let mut answerer = Answerer::default();
    let mut io = Disk::default();
    let mut faded = part(&path, Some(&peaks), 0, frames, (2, frames));
    faded["fade_in"] = json!(3 * COLUMN_FRAMES);
    answerer.define(-2, list(2, vec![faded]));
    let mut columns = |hop: usize, bins: Option<(usize, usize)>| -> Vec<u8> {
        let mut args = vec![
            OscType::Int(-2),
            OscType::Long(0),
            OscType::Int(hop as i32),
            OscType::Int(1),
            OscType::Int(WINDOW as i32),
            OscType::Int(0),
            OscType::Int(0),
            OscType::Int(0),
        ];
        if let Some((first, n)) = bins {
            args.extend([OscType::Int(first as i32), OscType::Int(n as i32)]);
        }
        let reply = ask(&mut answerer, &mut io, "/buffer_spectrum", args);
        let (first, n) = bins.unwrap_or((0, BINS));
        assert_eq!(
            reply.args[5..7],
            [OscType::Int(first as i32), OscType::Int(n as i32)]
        );
        let Some(OscType::Blob(blob)) = reply.args.last() else {
            panic!("{reply:?}");
        };
        blob.clone()
    };
    for hop in [WINDOW / 2, 4 * WINDOW, 2 * COLUMN_FRAMES] {
        let whole = columns(hop, None);
        assert_eq!(whole.len(), 2 * BINS);
        let some = columns(hop, Some((128, 64)));
        let want = [&whole[128..192], &whole[BINS + 128..BINS + 192]].concat();
        assert_eq!(some, want, "every {hop}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// **The window's shape is the view's**: a list's columns analyzed through a
/// Blackman window are that window's analysis of the file, and kept apart
/// from the Hann ones of the same file.
#[test]
fn a_lists_columns_are_analyzed_through_the_window_asked_for() {
    let dir = scratch("wintype");
    let frames = 1 << 15;
    let data = noise(frames, 3);
    let (path, _) = take(&dir, "a", &data, 1, false);
    let mut answerer = Answerer::default();
    let mut io = Disk::default();
    answerer.define(-2, list(1, vec![part(&path, None, 0, frames, (1, frames))]));
    let column = |answerer: &mut Answerer, io: &mut Disk, wintype: i32| -> Vec<u8> {
        let reply = ask(
            answerer,
            io,
            "/buffer_spectrum",
            vec![
                OscType::Int(-2),
                OscType::Long(4096),
                OscType::Int(512),
                OscType::Int(1),
                OscType::Int(1024),
                OscType::Int(512),
                OscType::Int(wintype),
            ],
        );
        let Some(OscType::Blob(blob)) = reply.args.last() else {
            panic!("{reply:?}");
        };
        blob.clone()
    };
    let want = |wintype: i32| -> Vec<u8> {
        let (window, gain) = clausters_core::analysis::stft::analysis_window_of(1024, wintype);
        let mut out = vec![0.0f32; 512];
        clausters_core::analysis::stft::column_into(
            &data[4096..4096 + 1024],
            &window,
            gain,
            &mut vec![0.0; 1024],
            &mut vec![0.0; 512],
            &mut out,
        );
        out.iter()
            .map(|m| clausters_core::analysis::stft::quantize(*m))
            .collect()
    };
    let hann = column(&mut answerer, &mut io, 0);
    let blackman = column(&mut answerer, &mut io, 4);
    assert_eq!(hann, want(0));
    assert_eq!(blackman, want(4));
    assert_ne!(hann, blackman, "two windows, two pictures");
    let _ = std::fs::remove_dir_all(&dir);
}

/// **A view that keeps its analysis draws from a summary made for it**:
/// its first asks are analyzed from the samples and hand the file over to
/// be summarized, once; an ask of the whole take waits for the summary
/// meanwhile; the summary made is the same columns however it is split,
/// and once it is written the asks read it and analyze nothing. A view that
/// does not keep its analysis hands nothing over.
#[test]
fn a_view_that_keeps_its_analysis_draws_from_a_summary_made_for_it() {
    use clausters_core::analysis::spectra::{Analysis, beside_peaks_of};
    let dir = scratch("kept");
    let (frames, channels) = (600_000, 2);
    let data = noise(frames * channels, 9);
    let (path, peaks) = take(&dir, "a", &data, channels, true);
    let (window, hop, wintype) = (1024usize, 256usize, 4);
    let columns = 300;
    let asked = |answerer: &mut Answerer, io: &mut Disk, keep: bool| -> Vec<u8> {
        let mut got = Vec::new();
        while got.len() < columns * channels * window / 2 {
            let done = got.len() / (channels * window / 2);
            let reply = ask(
                answerer,
                io,
                "/buffer_spectrum",
                vec![
                    OscType::Int(-2),
                    OscType::Long((1000 + done * hop) as i64),
                    OscType::Int(hop as i32),
                    OscType::Int((columns - done) as i32),
                    OscType::Int(window as i32),
                    OscType::Int(hop as i32),
                    OscType::Int(wintype),
                    OscType::Int(i32::from(keep)),
                ],
            );
            let Some(OscType::Blob(blob)) = reply.args.last() else {
                panic!("{reply:?}");
            };
            got.extend_from_slice(blob);
        }
        got
    };
    let the_list = || {
        list(
            channels,
            vec![part(&path, Some(&peaks), 0, frames, (2, frames))],
        )
    };
    let mut io = Disk::default();
    // not kept: nothing handed over
    let mut answerer = Answerer::default();
    answerer.define(-2, the_list());
    asked(&mut answerer, &mut io, false);
    asked(&mut answerer, &mut io, false);
    assert!(
        answerer.take_builds().is_empty(),
        "a view that keeps nothing"
    );
    // kept: analyzed first, and the file handed over once
    let mut answerer = Answerer::default();
    answerer.define(-2, the_list());
    let analyzed = asked(&mut answerer, &mut io, true);
    asked(&mut answerer, &mut io, true);
    let builds = answerer.take_builds();
    let own = Analysis::of(window, hop, wintype);
    assert_eq!(builds.len(), 1, "once: {builds:?}");
    assert_eq!(&*builds[0].target, beside_peaks_of(&peaks, own));
    asked(&mut answerer, &mut io, true);
    assert!(
        answerer.take_builds().is_empty(),
        "not while it is being made"
    );
    let whole = OscMessage {
        addr: "/buffer_spectrum".into(),
        args: vec![
            OscType::Int(-2),
            OscType::Long(0),
            OscType::Int(8192),
            OscType::Int(frames.div_ceil(8192) as i32),
            OscType::Int(window as i32),
            OscType::Int(hop as i32),
            OscType::Int(wintype),
            OscType::Int(1),
        ],
    };
    assert!(
        matches!(
            super::native::answer_or_wait(&mut answerer, &mut io, &whole),
            super::native::Answered::Wait
        ),
        "the whole take waits for the summary"
    );
    // the take written whole into another file: the summary of the one it
    // replaces is let go of where it is, and handed over again by an undo
    let (other, other_peaks) = take(&dir, "b", &data, channels, true);
    let edited = list(
        channels,
        vec![part(&other, Some(&other_peaks), 0, frames, (2, frames))],
    );
    answerer.define(-2, edited);
    assert!(builds[0].wanted().is_err());
    assert!(
        Answerer::make(&builds[0], 1, || {
            let mut io = Disk::default();
            move |need: &Need| io.read(need)
        })
        .is_err(),
        "it stops before its next read"
    );
    answerer.define(-2, the_list());
    asked(&mut answerer, &mut io, true);
    let again = answerer.take_builds();
    assert_eq!(again.len(), 1);
    answerer.built(&builds[0], false);
    asked(&mut answerer, &mut io, true);
    assert!(
        answerer.take_builds().is_empty(),
        "the end of the first is not the second's"
    );
    let builds = again;
    // made and written: the same columns, and nothing analyzed for them
    let target = std::sync::Arc::clone(&builds[0].target);
    let made = |n: usize| {
        Answerer::make(&builds[0], n, || {
            let mut io = Disk::default();
            move |need: &Need| io.read(need)
        })
        .unwrap()
    };
    let bytes = made(1);
    assert_eq!(made(5), bytes, "the same summary however it is split");
    std::fs::write(&*target, bytes).unwrap();
    answerer.built(&builds[0], true);
    let spent = answerer.columns_analyzed + answerer.list_windows;
    let summarized = answerer.columns_summarized;
    let read = asked(&mut answerer, &mut io, true);
    assert_eq!(answerer.columns_analyzed + answerer.list_windows, spent);
    assert_eq!(answerer.columns_summarized - summarized, columns);
    assert_eq!(read, analyzed, "the summary's columns are the analysis's");
    assert!(answerer.take_builds().is_empty());
    assert!(
        super::native::answer(&mut answerer, &mut io, &whole).is_some(),
        "and is answered once it is made"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// **What a cut took out is in no column of the spectrogram**, whether its
/// columns are read from an analysis kept beside the file or analyzed from the
/// samples: a click removed closely leaves the columns beside the cut as quiet
/// as the rest, at a hop finer than the analysis's and at a wider one.
#[test]
fn a_click_cut_out_is_in_no_column_beside_the_cut() {
    use clausters_core::analysis::spectra::{Accumulator, Analysis, Spectra, beside_peaks_of};
    let dir = scratch("click");
    let (frames, window) = (1 << 16, 1024);
    let click = 30_011;
    let mut data: Vec<f32> = noise(frames, 7).iter().map(|v| v * 0.001).collect();
    data[click..click + 8].fill(0.9);
    let (path, peaks) = take(&dir, "a", &data, 1, true);
    let own = Analysis::of(window, 0, 0);
    let mut acc = Accumulator::of(own, 1);
    let mut columns = Vec::new();
    let mut done = |col: &[u8]| columns.extend_from_slice(col);
    for v in &data {
        acc.push(|_| *v, &mut done);
    }
    acc.finish(&mut done);
    Spectra::of_columns(own, frames, 1, &columns)
        .unwrap()
        .write(beside_peaks_of(&peaks, own))
        .unwrap();
    let (a, b) = (click - 20, click + 30);
    for kept in [Some(peaks.as_str()), None] {
        let whole = list(1, vec![part(&path, kept, 0, frames, (1, frames))]);
        let cut = list(
            1,
            vec![
                part(&path, kept, 0, a, (1, frames)),
                part(&path, kept, b, frames - b, (1, frames)),
            ],
        );
        for hop in [64, 512, 4096] {
            let mut answerer = Answerer::default();
            let mut io = Disk::default();
            answerer.define(-2, whole.clone());
            answerer.define(-3, cut.clone());
            let mut loudest = |key: i32| {
                let n = (frames - window - 64) / hop;
                let got = spectrum(&mut answerer, &mut io, key, (0, hop, n, window), 1);
                got.chunks(window / 2)
                    .map(|c| c.iter().map(|&b| u32::from(b)).sum::<u32>() / c.len() as u32)
                    .fold((u32::MAX, 0), |(lo, hi), v| (lo.min(v), hi.max(v)))
            };
            let (_, bright) = loudest(-2);
            let (quiet, left) = loudest(-3);
            let of = format!("kept {}, hop {hop}", kept.is_some());
            assert!(
                bright > quiet + 40,
                "{of}: the click, {bright} over {quiet}"
            );
            assert!(left < quiet + 12, "{of}: the cut, {left} over {quiet}");
            assert_eq!(answerer.columns_summarized > 0, kept.is_some(), "{of}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// **Reads that lie close together in one file are read as one slice**:
/// near blocks join whatever order they were asked in, a gap past the
/// bound or another file starts a slice of its own, and a stat is none.
#[test]
fn near_reads_of_one_file_are_joined() {
    use crate::host::disk::answer::{Need, What};
    use crate::host::disk::{JOIN_GAP, joined};
    let read = |path: &str, offset: u64| Need::Read {
        path: path.into(),
        offset,
        len: 8192,
        what: What::Samples { block: 0 },
    };
    let needs = vec![
        read("a", 16_384),
        read("a", 0),
        read("b", 0),
        Need::Stat { path: "a".into() },
        read("a", 8192 + 16_384 + JOIN_GAP + 1),
    ];
    assert_eq!(
        joined(&needs),
        vec![
            ("a", (0, 16_384 + 8192), vec![1, 0]),
            (
                "a",
                (
                    8192 + 16_384 + JOIN_GAP + 1,
                    2 * 8192 + 16_384 + JOIN_GAP + 1
                ),
                vec![4]
            ),
            ("b", (0, 8192), vec![2]),
        ]
    );
}

/// **Peaks deleted under a take being drawn are a cache that went**: the
/// take goes on being drawn, from its samples, the same values its peaks
/// gave -- through the answerer that read them and through one made after,
/// as a window opened later is -- and never blank or an error.
#[test]
fn peaks_deleted_under_a_drawn_take() {
    let dir = scratch("peaks-gone");
    let frames = 1 << 18;
    let data = noise(frames, 9);
    let (path, peaks) = take(&dir, "a", &data, 1, true);
    let l = list(1, vec![part(&path, Some(&peaks), 0, frames, (1, frames))]);
    let bucket = 1 << 12;
    let check = |stats: &[f32]| {
        assert_eq!(stats.len(), frames / bucket * 3);
        for i in 0..frames / bucket {
            let want = direct(&l, &[&data], 1, 0, i * bucket, (i + 1) * bucket);
            assert_eq!(
                (stats[i * 3], stats[i * 3 + 1]),
                (want.min, want.max),
                "bucket {i}"
            );
        }
    };
    let mut answerer = Answerer::default();
    let mut io = Disk::default();
    answerer.define(-7, l.clone());
    summary(&mut answerer, &mut io, -7, 1 << 14, 1);
    assert_eq!(answerer.samples_read, 0, "drawn from its peaks");
    std::fs::remove_file(&peaks).unwrap();
    // another level, the handles let go of as after many files
    let mut io = Disk::default();
    check(&summary(&mut answerer, &mut io, -7, bucket, 1));
    assert!(answerer.samples_read > 0, "read from its samples");
    let mut later = Answerer::default();
    later.define(-8, l.clone());
    check(&summary(&mut later, &mut io, -8, bucket, 1));
    let _ = std::fs::remove_dir_all(&dir);
}

/// **What an ask that waits is told is of its own list, and only grows**:
/// the frames summarized of all the files the list reads, whichever is being
/// made. Told of the one being made alone, a list of several files filled
/// its bar once for each, and filled it with the files of another list.
#[test]
fn a_wait_is_told_how_far_its_own_files_are() {
    let dir = scratch("waits");
    let frames = 600_000;
    let data = noise(frames, 9);
    let of = |name: &str| {
        let (path, peaks) = take(&dir, name, &data, 1, true);
        part(&path, Some(&peaks), 0, frames, (2, frames))
    };
    let mut answerer = Answerer::default();
    answerer.define(-2, list(1, vec![of("a"), of("b")]));
    answerer.define(-3, list(1, vec![of("c")]));
    let whole = |key: i32| OscMessage {
        addr: "/buffer_spectrum".into(),
        args: [key, 0, 8192, 150, 1024, 256, 4, 1]
            .into_iter()
            .map(OscType::Int)
            .collect(),
    };
    let mut io = Disk::default();
    for key in [-2, -3] {
        let asked = super::native::answer_or_wait(&mut answerer, &mut io, &whole(key));
        assert!(matches!(asked, super::native::Answered::Wait));
    }
    let told = |answerer: &Answerer, key: i32| {
        let args = answerer.waiting_reply(&whole(key)).expect("told").args;
        match args[2..] {
            [OscType::Long(done), OscType::Long(total)] => (done as usize, total as usize),
            _ => panic!("{args:?}"),
        }
    };
    let builds = answerer.take_builds();
    assert_eq!(builds.len(), 3);
    assert_eq!(told(&answerer, -2), (0, 2 * frames));
    let mut last = 0;
    for order in &builds {
        let was = (told(&answerer, -2).0, told(&answerer, -3).0);
        let mut stretch = super::build::stretches(order, 1).remove(0);
        let mut disk = Disk::default();
        while let Some(need) = stretch.next_read() {
            let Ok(Got::Bytes(bytes)) = disk.read(&need) else {
                panic!("{need:?}");
            };
            stretch.feed(&bytes);
            let (done, total) = told(&answerer, -2);
            assert!(done >= last && total == 2 * frames, "{done} after {last}");
            last = done;
        }
        let bytes = super::build::assemble(order, vec![stretch.finish()]);
        std::fs::write(&*order.target, bytes).unwrap();
        answerer.built(order, true);
        let now = (told(&answerer, -2).0, told(&answerer, -3).0);
        assert_eq!(
            now.0 + now.1,
            was.0 + was.1 + frames,
            "its own list's alone"
        );
        assert!(now.0 >= last, "and a file made counts whole");
        last = now.0;
    }
    assert_eq!(told(&answerer, -2), (2 * frames, 2 * frames));
}
