//! **The steps an application carries out itself**: what an editor's
//! coordinator hands a client to do beside its server, done in the
//! application's process.
//!
//! An edit that makes new samples (a stroke, a gain applied, a mix, the peaks
//! of a file opened with none) is an offline render of a score into a file
//! ([`Step::Render`]), and a save over a file a list reads puts the
//! render in its place and keeps it ([`Step::Replace`]). A document save writes its prepared UTF-8 contents
//! through the same file layer ([`Step::Store`]). The application runs a render on
//! the core's offline render, in the thread that calls this, and moves the
//! file in its filesystem. The other steps are a server's (a message, a wait
//! for its `/done`, a barrier): an application that holds its engine has no
//! server, so one reaching here is a defect of whoever made it, said and
//! left out.

use clausters::server::render::{OscScore, RenderConfig, RenderStats, render_into_while};
use clausters_core::platform::CALLED_OFF;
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
/// way ([`Step::label`]), and how far the whole of its work is: a render that
/// is one part of several ([`Step::part`]) goes on from the part before it.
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
    let carried = steps.iter().zip(&frames).try_for_each(|(step, frames)| {
        carry_one(step, *frames, total, &mut before, live, &mut progress)
    });
    if carried.is_err() {
        // the names taken for what will not be written
        for step in steps {
            let (Step::Render(Render { path, .. }) | Step::Copy { to: path, .. }) = step else {
                continue;
            };
            clausters_core::platform::files::unclaim(path);
        }
    }
    carried
}

/// One step of [`carry_while`].
fn carry_one(
    step: &Step,
    frames: u64,
    total: u64,
    before: &mut u64,
    live: &AtomicBool,
    progress: &mut impl FnMut(&str, u64, u64),
) -> Result<(), String> {
    if !live.load(Ordering::Acquire) {
        return Err(CALLED_OFF.into());
    }
    match step {
        Step::Render(job) => {
            let (part, of) = step.part();
            render_while(job, live, |done, _| {
                let done = part * total + (*before + done).min(total);
                progress(&job.label, done, of * total.max(1))
            })?;
            *before += frames;
        }
        Step::Measure {
            path,
            peaks,
            statistics,
            label,
        } => {
            measure(path, peaks, statistics, live, |done| {
                progress(label, (*before + done).min(total), total.max(1))
            })?;
            *before += frames;
        }
        Step::Replace { from, to, held } => {
            clausters_core::platform::files::replace(from, to, held)
                .map_err(|e| format!("putting {from} at {to} failed: {e}"))?;
        }
        Step::Copy { from, to } => {
            clausters_core::platform::files::copy(from, to)
                .map_err(|e| format!("copying {from} to {to} failed: {e}"))?;
        }
        Step::PutBack { path, kept } => {
            kept.put_back(path)
                .map_err(|e| format!("saving {path} again failed: {e}"))?;
        }
        Step::Store { path, contents } => {
            clausters_core::platform::files::write(path, contents)
                .map_err(|e| format!("writing {path} failed: {e}"))?;
        }
        Step::Mark { path, points } => {
            clausters_core::formats::pcm::write_cue_points(path, points)?;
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

/// **A file measured**: read once, in blocks, while `live` holds, and
/// folded into its peaks and its statistics, each written where it is
/// named (an empty name is not written).
fn measure(
    path: &str,
    peaks: &str,
    statistics: &str,
    live: &AtomicBool,
    mut progress: impl FnMut(u64),
) -> Result<(), String> {
    use clausters_core::analysis::{peaks::measure::Measure, statistics::Statistics};
    let layout = clausters_core::formats::pcm::Layout::open(path).map_err(|e| failed(path, e))?;
    let mut summary = (!peaks.is_empty()).then(|| Measure::new(layout.channels));
    let mut stats =
        (!statistics.is_empty()).then(|| Statistics::new(layout.channels, layout.sample_rate));
    clausters_core::formats::pcm::fold_blocks(
        path,
        live,
        |done, _| progress(done),
        |block| {
            if let Some(summary) = summary.as_mut() {
                summary.push(block);
            }
            if let Some(stats) = stats.as_mut() {
                stats.push(block);
            }
        },
    )
    .map_err(|e| failed(path, e))?;
    if let Some(summary) = summary {
        summary.write(peaks).map_err(|e| failed(peaks, e))?;
    }
    if let Some(stats) = stats {
        stats
            .finish()
            .write(statistics)
            .map_err(|e| failed(statistics, e))?;
    }
    Ok(())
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
        workers: crate::workers(),
        aligned: true,
        ..RenderConfig::default()
    };
    // the rate of the file, which the measures are of too
    let rate = job.to_rate.unwrap_or(job.rate);
    let mut writer = if job.path.is_empty() {
        None
    } else {
        Some(
            clausters::dsp::pcm::Writer::create(&job.path, cfg.channels, rate, &job.format)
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
    let mut statistics = (!job.statistics.is_empty())
        .then(|| clausters_core::analysis::statistics::Statistics::new(cfg.channels, rate));
    // **The lists it reads, read by this application**: each fed into its
    // buffers by a take's reader, the one that feeds the engine it plays
    // on, for as long as the render runs
    let (_feeds, buffers) = fed(&job.reads)?;
    let mut finish = Finish::of(job, cfg.channels)?;
    let encoding = clausters_core::formats::pcm::Encoding::named(&job.format)?;
    let mut held = Vec::new();
    let mut write = |samples: &[f32]| -> Result<(), String> {
        if let Some(writer) = writer.as_mut() {
            writer.write(samples)?;
        }
        // the picture is of the file; the measures say what it cut
        if let Some(measure) = measure.as_mut() {
            held.clear();
            held.extend(samples.iter().map(|s| encoding.held(*s)));
            measure.push(&held);
        }
        if let Some(statistics) = statistics.as_mut() {
            statistics.push(samples);
        }
        Ok(())
    };
    let stats = render_into_while(
        &score,
        &cfg,
        buffers,
        live,
        |chunk: &[f32]| write(finish.run(chunk)),
        progress,
    )
    .map_err(|e| failed(&job.path, e))?;
    write(finish.end()).map_err(|e| failed(&job.path, e))?;
    if let Some(writer) = writer {
        writer.finalize().map_err(|e| failed(&job.path, e))?;
    }
    if let Some(measure) = measure {
        measure
            .write(&job.peaks)
            .map_err(|e| failed(&job.peaks, e))?;
    }
    if let Some(statistics) = statistics {
        statistics
            .finish()
            .write(&job.statistics)
            .map_err(|e| failed(&job.statistics, e))?;
    }
    Ok(stats)
}

/// **What a render's samples go through on their way to its file**: taken to
/// the file's rate, then rounded to its format through its dither. What the
/// file holds is what is measured.
struct Finish {
    converter: Option<clausters_core::dsp::resample::Converter>,
    quantizer: Option<clausters_core::dsp::dither::Quantizer>,
    made: Vec<f32>,
}

impl Finish {
    fn of(job: &Render, channels: usize) -> Result<Finish, String> {
        let rate = job.to_rate.unwrap_or(job.rate);
        Ok(Finish {
            converter: (job.to_rate)
                .map(|to| clausters_core::dsp::resample::Converter::new(channels, job.rate, to))
                .transpose()?,
            quantizer: clausters_core::dsp::dither::Quantizer::new(
                job.dither,
                &job.format,
                channels,
                rate,
            ),
            made: Vec::new(),
        })
    }

    /// What the next `samples` rendered are in the file.
    fn run<'a>(&'a mut self, samples: &'a [f32]) -> &'a [f32] {
        if self.converter.is_none() && self.quantizer.is_none() {
            return samples;
        }
        self.made.clear();
        match self.converter.as_mut() {
            Some(converter) => converter.push(samples, &mut self.made),
            None => self.made.extend_from_slice(samples),
        }
        self.rounded()
    }

    /// What is left once everything was rendered.
    fn end(&mut self) -> &[f32] {
        self.made.clear();
        if let Some(converter) = self.converter.as_mut() {
            converter.finish(&mut self.made);
        }
        self.rounded()
    }

    fn rounded(&mut self) -> &[f32] {
        if let Some(quantizer) = self.quantizer.as_mut() {
            quantizer.run(&mut self.made);
        }
        &self.made
    }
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
    let counts = Arc::new(crate::take::Counts::default());
    for read in reads {
        let channels = read.channels.max(1) as usize;
        // **a multitrack's track**, its regions read as it plays them
        let list: crate::take::TakeRead = match &read.placed {
            Some(placed) => Arc::new(crate::take::PlacedRead::over(
                &placed.0,
                channels,
                &mut headers,
                &counts,
            )?)
            .into(),
            None => {
                let list = Arc::new(crate::take::ReadList::of(
                    &read.parts,
                    channels,
                    read.rate,
                    &mut headers,
                )?);
                if read.backwards {
                    crate::take::TakeRead::Backwards(list)
                } else {
                    crate::take::TakeRead::Parts(list)
                }
            }
        };
        let frames = list.frames() as usize;
        let feed = crate::take::TakeFeed::start(channels);
        feed.set(list);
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
    if e == CALLED_OFF {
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

    /// **A take's markers are written into the file a save wrote**, as its
    /// cue points.
    #[test]
    fn markers_are_written_into_the_file_a_save_wrote() {
        let dir = std::env::temp_dir().join(format!("clausters-mark-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("saved.wav");
        let at = path.to_string_lossy().into_owned();
        let mut writer =
            clausters_core::formats::pcm::Writer::create(&at, 1, 100.0, "float").unwrap();
        writer.write(&[0.0; 10]).unwrap();
        writer.finalize().unwrap();
        let points = vec![(4, "hit".to_string())];
        carry(
            &[Step::Mark {
                path: at.clone(),
                points: points.clone(),
            }],
            |_, _, _| {},
        )
        .unwrap();
        assert_eq!(clausters_core::formats::pcm::cue_points(&at), points);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// **Steps called off are not begun**: a file is not replaced after the
    /// call, and the answer says the steps were called off.
    #[test]
    fn a_file_is_not_replaced_once_the_steps_are_called_off() {
        let dir = std::env::temp_dir().join(format!("clausters-off-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = |name: &str| dir.join(name).to_string_lossy().into_owned();
        std::fs::write(path("file"), b"the file").unwrap();
        std::fs::write(path("render"), b"saved").unwrap();
        let steps = [Step::Replace {
            from: path("render"),
            to: path("file"),
            held: path("held"),
        }];
        let off = AtomicBool::new(false);
        assert_eq!(
            carry_while(&steps, &off, |_, _, _| {}),
            Err("called off".into())
        );
        assert_eq!(std::fs::read(path("file")).unwrap(), b"the file");
        assert!(!dir.join("held").exists(), "nothing was kept");
        assert_eq!(carry(&steps, |_, _, _| {}), Ok(()));
        assert_eq!(std::fs::read(path("file")).unwrap(), b"saved");
        assert_eq!(std::fs::read(path("held")).unwrap(), b"the file");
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
        let store = |path: String| {
            let contents = "after".into();
            carry(&[Step::Store { path, contents }], |_, _, _| {})
        };
        store(name).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "after");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let nowhere = dir
            .join("no-folder")
            .join("x")
            .to_string_lossy()
            .into_owned();
        assert!(store(nowhere).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "after");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **A render let go stops at the end of its run**: a save of hours is
    /// one render, so the call-off is heard while it writes, not after.
    /// Here the render of ten seconds is let go after its first second, and
    /// the file it was to replace is as it was.
    #[test]
    fn a_render_called_off_stops_while_it_writes() {
        use clausters::rosc::{OscBundle, OscMessage, OscPacket, OscTime, encoder};
        let dir = std::env::temp_dir().join(format!("clausters-calloff-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("long.wav").to_string_lossy().into_owned();
        std::fs::write(&path, b"the take").unwrap();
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
            statistics: String::new(),
            reads: Vec::new(),
            path: path.clone(),
            rate: 48_000.0,
            channels: 2,
            format: "float".into(),
            to_rate: None,
            dither: Default::default(),
            label: String::new(),
            part: clausters_editing::apply::WHOLE,
        };
        let live = AtomicBool::new(true);
        let mut runs = 0;
        let answer = render_while(&job, &live, |_, _| {
            runs += 1;
            live.store(false, Ordering::Release);
        });
        assert_eq!(answer.unwrap_err(), "called off");
        assert_eq!(runs, 1, "one run, then it stopped");
        assert_eq!(std::fs::read(&path).unwrap(), b"the take");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **An edit of a spectrum is told of and let go of while it is made**:
    /// all of it is before the first frame of its render, so the bar moves
    /// through it and a call-off in its middle is heard there.
    #[test]
    fn an_edit_of_a_spectrum_is_called_off_in_its_middle() {
        use clausters::rosc::{OscBundle, OscMessage, OscPacket, OscTime, OscType, encoder};
        const FRAMES: i32 = 96_000;
        let at = |seconds, messages: Vec<(&str, Vec<OscType>)>| {
            let packet = OscPacket::Bundle(OscBundle {
                timetag: OscTime {
                    seconds,
                    fractional: 0,
                },
                content: (messages.into_iter())
                    .map(|(addr, args)| {
                        OscPacket::Message(OscMessage {
                            addr: addr.into(),
                            args,
                        })
                    })
                    .collect(),
            });
            let bytes = encoder::encode(&packet).unwrap();
            [&(bytes.len() as i32).to_be_bytes()[..], &bytes].concat()
        };
        let (int, float) = (OscType::Int, OscType::Float);
        let made = vec![
            ("/buffer_alloc", vec![int(0), int(FRAMES), int(1)]),
            (
                "/buffer_fill",
                vec![int(0), int(0), int(FRAMES), float(0.5)],
            ),
            (
                "/buffer_spectral",
                vec![
                    int(0),
                    OscType::String("gain".into()),
                    int(0),
                    int(FRAMES),
                    float(0.0),
                    float(400.0),
                    float(-20.0),
                ],
            ),
        ];
        let score = OscScore::from_bytes(
            &[at(0, made), at(2, vec![("/buffer_free", vec![int(0)])])].concat(),
        )
        .unwrap();
        let cfg = RenderConfig {
            sample_rate: 48_000.0,
            channels: 1,
            ..RenderConfig::default()
        };
        let (live, mut told) = (AtomicBool::new(true), Vec::new());
        let whole = render_into_while(
            &score,
            &cfg,
            vec![],
            &live,
            |_| Ok(()),
            |done, of| {
                told.push((done, of));
            },
        );
        whole.unwrap();
        assert!(told.is_sorted() && told.iter().all(|(_, of)| *of == FRAMES as u64));
        assert!(told.len() > 20, "{told:?}");
        assert_eq!(told.last().unwrap().0, FRAMES as u64);
        let (mut heard, mut looks) = (0, 0);
        let off = render_into_while(
            &score,
            &cfg,
            vec![],
            &live,
            |_| {
                heard += 1;
                Ok(())
            },
            |_, _| {
                looks += 1;
                live.store(looks < told.len() / 2, Ordering::Release);
            },
        );
        assert_eq!(off.unwrap_err(), CALLED_OFF);
        assert_eq!((heard, looks), (0, told.len() / 2), "no frame was made");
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
            statistics: String::new(),
            reads: Vec::new(),
            path: path.clone(),
            rate: 48_000.0,
            channels: 2,
            format: "float".into(),
            to_rate: None,
            dither: Default::default(),
            label: String::new(),
            part: clausters_editing::apply::WHOLE,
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
