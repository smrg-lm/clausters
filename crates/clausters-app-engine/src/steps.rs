//! **The steps an application carries out itself**: what an editor's
//! coordinator hands a client to do beside its server, done in the
//! application's process.
//!
//! An edit that makes new samples (a stroke, a gain applied, a mix, the peaks
//! of a file opened with none) is an offline render of a score into a file
//! ([`Step::Render`]), and a save over a file a list reads moves files
//! ([`Step::Move`]). A document save writes its prepared UTF-8 contents
//! through the same file layer ([`Step::Store`]). The application runs a render on
//! the core's offline render, in the thread that calls this, and moves the
//! file in its filesystem. The other steps are a server's (a message, a wait
//! for its `/done`, a barrier): an application that holds its engine has no
//! server, so one reaching here is a defect of whoever made it, said and
//! left out.

use clausters::server::render::{OscScore, RenderConfig, RenderStats, render_into_while};
use clausters_editing::apply::{Render, Step};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// **Carries `steps` out in order**, telling `progress` how the renders go:
/// the render under way, the frames done and the frames they come to, over
/// all of them -- an edit rendered in pieces (a long reverse) is one bar
/// filling once, not one per piece. The first that fails stops the rest,
/// and is what is answered.
pub fn carry(steps: &[Step], progress: impl FnMut(&str, u64, u64)) -> Result<(), String> {
    carry_while(steps, &AtomicBool::new(true), progress)
}

/// [`carry`], **while `live` holds**: a step not begun once it is let go is
/// not begun, and what is answered is that the steps were called off. What
/// an editor closed in the middle of a long render asks, so its pieces stop
/// being written for nobody. `progress` is told the label of the step under
/// way ([`Step::label`]).
pub fn carry_while(
    steps: &[Step],
    live: &AtomicBool,
    mut progress: impl FnMut(&str, u64, u64),
) -> Result<(), String> {
    let frames: Vec<u64> = steps
        .iter()
        .map(|step| match step {
            Step::Render(job) => OscScore::from_bytes(&job.score).map_or(0, |score| {
                (score.duration() * job.rate).round().max(0.0) as u64
            }),
            Step::Measure { path, .. } => {
                clausters_core::formats::pcm::Layout::open(path).map_or(0, |layout| layout.frames)
            }
            _ => 0,
        })
        .collect();
    let total: u64 = frames.iter().sum();
    let mut before = 0;
    let mut moved = Vec::new();
    let carried = (|| {
        for (step, frames) in steps.iter().zip(&frames) {
            carry_one(
                step,
                *frames,
                total,
                &mut before,
                live,
                &mut progress,
                &mut moved,
            )?;
        }
        Ok(())
    })();
    match carried {
        Ok(()) => Ok(()),
        Err(reason) => Err(put_back(moved, reason)),
    }
}

/// **The moves of steps that did not all land, undone**, last first: a save over
/// a file moves the file away and then its render in, and the file must not stay
/// in a working folder that goes with the window because the second did not
/// land. A move that cannot be undone says where the file is.
fn put_back(moved: Vec<(&str, &str)>, mut reason: String) -> String {
    for (from, to) in moved.into_iter().rev() {
        if let Err(e) = clausters_core::platform::files::move_file(to, from) {
            tracing::error!("app engine: {from} is at {to}: {e}");
            reason = format!("{reason}; {from} is at {to}: {e}");
        }
    }
    reason
}

/// One step of [`carry_while`].
fn carry_one<'a>(
    step: &'a Step,
    frames: u64,
    total: u64,
    before: &mut u64,
    live: &AtomicBool,
    progress: &mut impl FnMut(&str, u64, u64),
    moved: &mut Vec<(&'a str, &'a str)>,
) -> Result<(), String> {
    if !live.load(Ordering::Acquire) {
        return Err("called off".into());
    }
    match step {
        Step::Render(job) => {
            render_while(job, live, |done, _| {
                progress(&job.label, (*before + done).min(total), total.max(1))
            })?;
            *before += frames;
        }
        Step::Measure { path, peaks, label } => {
            clausters_core::analysis::peaks::measure::file(path, peaks, live, |done, _| {
                progress(label, (*before + done).min(total), total.max(1))
            })
            .map_err(|e| failed(path, e))?;
            *before += frames;
        }
        Step::Move { from, to } => {
            clausters_core::platform::files::move_file(from, to)
                .map_err(|e| format!("moving {from} to {to} failed: {e}"))?;
            moved.push((from.as_str(), to.as_str()));
        }
        Step::Copy { from, to } => {
            clausters_core::platform::files::copy(from, to)
                .map_err(|e| format!("copying {from} to {to} failed: {e}"))?;
        }
        Step::Store { path, contents } => {
            store(path, contents).map_err(|e| format!("writing {path} failed: {e}"))?;
        }
        Step::Send(message) => {
            tracing::warn!(
                "app engine: {} is a server's message and is not carried out here",
                message.addr
            );
        }
        Step::AwaitDone { .. } | Step::Sync(_) => {}
    }
    Ok(())
}

/// **A document stored whole or not at all**: written beside its file and named
/// that once it is, so a write that fails leaves the file it would replace.
fn store(path: &str, contents: &[u8]) -> std::io::Result<()> {
    let writing = format!("{path}.writing");
    let written = clausters_core::platform::files::write(&writing, contents)
        .and_then(|()| clausters_core::platform::files::rename(&writing, path));
    if written.is_err() {
        let _ = clausters_core::platform::files::remove_file(&writing);
    }
    written
}

/// **One render**: the score rendered into its file.
pub fn render(job: &Render, progress: impl FnMut(u64, u64)) -> Result<RenderStats, String> {
    render_while(job, &AtomicBool::new(true), progress)
}

/// [`render`], **while `live` holds**, and **its output measured** where the
/// job says ([`Render::peaks`]): every run of samples the render writes is
/// folded into the core's measure, in this thread, and the peaks are written
/// once the file is.
pub fn render_while(
    job: &Render,
    live: &AtomicBool,
    progress: impl FnMut(u64, u64),
) -> Result<RenderStats, String> {
    let score = OscScore::from_bytes(&job.score)?;
    let cfg = RenderConfig {
        sample_rate: job.rate,
        channels: job.channels.max(1),
        ..RenderConfig::default()
    };
    let mut writer = if job.path.is_empty() {
        None
    } else {
        Some(
            clausters::dsp::pcm::Writer::create(&job.path, cfg.channels, job.rate, &job.format)
                .map_err(|e| failed(&job.path, e))?,
        )
    };
    // **A render of no frames is a file of no frames**: an empty take saved
    // is its header, which the offline render, which refuses a score that
    // ends where it starts, does not write.
    if score.duration() <= 0.0 {
        if let Some(writer) = writer {
            writer.finalize().map_err(|e| failed(&job.path, e))?;
        }
        let mut progress = progress;
        progress(0, 0);
        return Ok(RenderStats {
            frames: 0,
            events: 0,
            peak: vec![0.0; cfg.channels],
            rms: vec![0.0; cfg.channels],
            seed: 0,
            log: Vec::new(),
        });
    }
    let mut measure = (!job.peaks.is_empty())
        .then(|| clausters_core::analysis::peaks::measure::Measure::new(cfg.channels));
    // **The lists it reads, read by this application**: each fed into its
    // buffers by a take's reader, the one that feeds the engine it plays
    // on, for as long as the render runs
    let (_feeds, buffers) = fed(&job.reads)?;
    let stats = render_into_while(
        &score,
        &cfg,
        buffers,
        live,
        |chunk: &[f32]| {
            if let Some(writer) = writer.as_mut() {
                writer.write(chunk)?;
            }
            if let Some(measure) = measure.as_mut() {
                measure.push(chunk);
            }
            Ok(())
        },
        progress,
    )
    .map_err(|e| failed(&job.path, e))?;
    if let Some(writer) = writer {
        writer.finalize().map_err(|e| failed(&job.path, e))?;
    }
    if let Some(measure) = measure {
        measure
            .write(&job.peaks)
            .map_err(|e| failed(&job.peaks, e))?;
    }
    Ok(stats)
}

/// **The readers of `reads`**, and the buffers they feed: one mono buffer
/// per channel of each list, from its first buffer on.
type Fed = (
    Vec<crate::take::TakeFeed>,
    Vec<(usize, Arc<clausters::dsp::buffer::Buffer>)>,
);

fn fed(reads: &[clausters_editing::apply::Read]) -> Result<Fed, String> {
    let mut headers = crate::take::Headers::default();
    let mut feeds = Vec::new();
    let mut buffers = Vec::new();
    for read in reads {
        let channels = read.channels.max(1) as usize;
        let list = Arc::new(crate::take::ReadList::of(
            &read.parts,
            channels,
            read.rate,
            &mut headers,
        )?);
        let frames = list.frames() as usize;
        let feed = crate::take::TakeFeed::start(channels);
        feed.set(if read.backwards {
            crate::take::TakeRead::Backwards(list)
        } else {
            crate::take::TakeRead::Parts(list)
        });
        for c in 0..channels {
            let Some(stream) = feed.stream(c) else {
                continue;
            };
            let buffer =
                clausters::dsp::buffer::Buffer::fed_by(Arc::clone(stream), 1, frames, read.rate);
            buffers.push((read.buffer as usize + c, Arc::new(buffer)));
        }
        feeds.push(feed);
    }
    Ok((feeds, buffers))
}

/// **What a render that failed says**, read where a window has one line for
/// it: the file by its name and the reason after, once. The writer names
/// the path it failed on too, and the two full paths of a working file came
/// first, so a window's status line was cut before the reason began.
fn failed(path: &str, e: String) -> String {
    if e == clausters::server::render::CALLED_OFF {
        return e;
    }
    let name = std::path::Path::new(path)
        .file_name()
        .map_or_else(|| path.into(), |n| n.to_string_lossy());
    let reason = e.strip_prefix(&format!("{path}: ")).unwrap_or(&e);
    format!("rendering {name} failed: {reason}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prepared_document_is_written_only_while_live_and_reads_back_exactly() {
        let path =
            std::env::temp_dir().join(format!("stored-document-{}.json", std::process::id()));
        let contents = "{\"sources\":{},\"channels\":2}\n";
        let steps = [Step::Store {
            path: path.to_string_lossy().into_owned(),
            contents: contents.into(),
        }];
        let _ = std::fs::remove_file(&path);
        assert_eq!(
            carry_while(&steps, &AtomicBool::new(false), |_, _, _| {}),
            Err("called off".into())
        );
        assert!(!path.exists());
        carry(&steps, |_, _, _| {}).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), contents);
        std::fs::remove_file(path).unwrap();
    }

    /// **Steps called off are not begun**: a move after the call is not made,
    /// and the answer says the steps were called off.
    #[test]
    fn steps_called_off_are_not_begun() {
        let dir = std::env::temp_dir().join(format!("clausters-carry-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (from, to) = (dir.join("a"), dir.join("b"));
        std::fs::write(&from, b"x").unwrap();
        let steps = [Step::Move {
            from: from.to_string_lossy().into_owned(),
            to: to.to_string_lossy().into_owned(),
        }];
        let off = AtomicBool::new(false);
        assert_eq!(
            carry_while(&steps, &off, |_, _, _| {}),
            Err("called off".into())
        );
        assert!(from.exists() && !to.exists(), "nothing was moved");
        assert_eq!(carry(&steps, |_, _, _| {}), Ok(()));
        assert!(to.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **Moves that do not all land are undone**: the file a save moved away
    /// comes back when the render cannot take its place, and when the steps are
    /// called off between the two.
    #[test]
    fn a_move_that_does_not_land_puts_back_the_one_before_it() {
        let dir = std::env::temp_dir().join(format!("clausters-put-back-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = |name: &str| dir.join(name).to_string_lossy().into_owned();
        std::fs::write(path("file"), b"the file").unwrap();
        let moving = |from: String, to: String| Step::Move { from, to };
        let steps = [
            moving(path("file"), path("held")),
            moving(path("no-render"), path("file")),
        ];
        let failed = carry(&steps, |_, _, _| {}).unwrap_err();
        assert!(failed.contains("no-render"), "{failed}");
        assert_eq!(std::fs::read(path("file")).unwrap(), b"the file");
        assert!(!dir.join("held").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **A document is stored whole**: replaced at once, with nothing beside it.
    #[test]
    fn a_stored_document_replaces_its_file_and_leaves_nothing_beside_it() {
        let dir = std::env::temp_dir().join(format!("clausters-store-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("session.json");
        std::fs::write(&path, "before").unwrap();
        let name = path.to_string_lossy().into_owned();
        store(&name, b"after").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "after");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let nowhere = dir
            .join("no-folder")
            .join("x")
            .to_string_lossy()
            .into_owned();
        assert!(store(&nowhere, b"after").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "after");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **A render let go stops at the end of its run**: a save of hours is
    /// one render, so the call-off is heard while it writes, not after.
    /// Here the render of ten seconds is let go after its first second.
    #[test]
    fn a_render_called_off_stops_while_it_writes() {
        use clausters::rosc::{OscBundle, OscMessage, OscPacket, OscTime, encoder};
        let dir = std::env::temp_dir().join(format!("clausters-calloff-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("long.wav").to_string_lossy().into_owned();
        // a score whose last event is at ten seconds: ten seconds of output
        let packet = OscPacket::Bundle(OscBundle {
            timetag: OscTime {
                seconds: 10,
                fractional: 0,
            },
            content: vec![OscPacket::Message(OscMessage {
                addr: "/status".into(),
                args: Vec::new(),
            })],
        });
        let bytes = encoder::encode(&packet).unwrap();
        let mut score = (bytes.len() as i32).to_be_bytes().to_vec();
        score.extend_from_slice(&bytes);
        let job = Render {
            score,
            peaks: String::new(),
            reads: Vec::new(),
            path: path.clone(),
            rate: 48_000.0,
            channels: 2,
            format: "float".into(),
            label: String::new(),
        };
        let live = AtomicBool::new(true);
        let mut runs = 0;
        let answer = render_while(&job, &live, |_, _| {
            runs += 1;
            live.store(false, Ordering::Release);
        });
        assert_eq!(answer.unwrap_err(), "called off");
        assert_eq!(runs, 1, "one run, then it stopped");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **A render measures what it writes**: the peaks of its output, and
    /// the spectral summary beside them, written once the file is -- the
    /// summary of the file's own samples, as a measure of it would be.
    #[test]
    fn a_render_writes_the_peaks_of_what_it_writes() {
        use clausters::rosc::{OscBundle, OscMessage, OscPacket, OscTime, encoder};
        let dir =
            std::env::temp_dir().join(format!("clausters-render-peaks-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("out.w64").to_string_lossy().into_owned();
        let peaks = dir.join("out.peaks").to_string_lossy().into_owned();
        // half a second of output
        let packet = OscPacket::Bundle(OscBundle {
            timetag: OscTime {
                seconds: 0,
                fractional: 1 << 31,
            },
            content: vec![OscPacket::Message(OscMessage {
                addr: "/bus_set".into(),
                args: vec![
                    clausters::rosc::OscType::Int(0),
                    clausters::rosc::OscType::Float(0.0),
                ],
            })],
        });
        let bytes = encoder::encode(&packet).unwrap();
        let mut score = (bytes.len() as i32).to_be_bytes().to_vec();
        score.extend_from_slice(&bytes);
        let job = Render {
            score,
            peaks: peaks.clone(),
            reads: Vec::new(),
            path: path.clone(),
            rate: 48_000.0,
            channels: 2,
            format: "float".into(),
            label: String::new(),
        };
        let stats = render(&job, |_, _| {}).unwrap();
        let written = clausters_core::formats::pcm::Layout::open(&path).unwrap();
        assert_eq!(written.frames, stats.frames);
        let measured = clausters_core::analysis::peaks::MultiPyramid::read_cache(&peaks)
            .unwrap()
            .expect("the peaks, beside");
        assert_eq!(
            (measured.frames() as u64, measured.num_channels()),
            (stats.frames, 2)
        );
        assert!(
            std::path::Path::new(&clausters_core::analysis::spectra::beside_peaks(&peaks)).exists(),
            "and the spectral summary"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A failure names the file once, by its name, before the reason.
    #[test]
    fn a_failed_render_says_why_first() {
        let path = "/a/long/working/folder/1-2-replaced.w64.saving";
        assert_eq!(
            failed(path, format!("{path}: no room")),
            "rendering 1-2-replaced.w64.saving failed: no room"
        );
        assert_eq!(failed(path, "called off".into()), "called off");
    }
}
