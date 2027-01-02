//! **A render of a multitrack, asked of its window**: the document's plan
//! ([`clausters_document::multitrack::render`]) made the scores the
//! application renders ([`clausters_editing::render`]), the files they
//! write, and what lands on the multitrack once they are written.
//!
//! Three verbs ask for one: a render over its four axes (a mixdown, stems,
//! a glue, a render in place, a consolidation), a freeze of a track, and an
//! offline process of a region. Each is one operation of the window's
//! multitrack (`super::operations::Command::Render`): the scores rendered
//! as one batch, the sources it made the window's takes, and then -- the
//! files written -- one entry of the history, as an import lands.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use clausters_core::analysis::statistics::Report;
use clausters_core::dsp::stretch::{RealTimeStretch, Tier, reading};
use clausters_core::platform::files::Claims;
use clausters_core::wire::osc::OscMessage;
use clausters_document::multitrack::edit::MultitrackIntent;
use clausters_document::multitrack::effects::DEFAULT_INSTRUMENT;
use clausters_document::multitrack::nodes::EffectDef;
use clausters_document::multitrack::read::{self, PlacedSource, SourceShape};
use clausters_document::multitrack::render::{self, Destination, Job, Render};
use clausters_document::multitrack::{Effect, Multitrack, Region, picture};
use clausters_document::parts::TakeFile;
use clausters_document::{NodeId, SourceId};
use clausters_editing::apply::Step;
use clausters_editing::multitrack::Buffers;
use clausters_editing::notes_playback::{self, Placement};

use super::editor::Sequences;
use super::sources::Place;
use crate::kinds::FileFormat;

/// Tracks off the wire: a list of ids, or one alone.
fn one_or_several<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Vec<NodeId>, D::Error> {
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Tracks {
        One(NodeId),
        Several(Vec<NodeId>),
    }
    Ok(match <Tracks as serde::Deserialize>::deserialize(from)? {
        Tracks::One(track) => vec![track],
        Tracks::Several(tracks) => tracks,
    })
}

/// **What a render is asked to do.**
#[derive(Clone, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(tag = "verb", rename_all = "snake_case")]
pub enum Asked {
    /// A render over its axes.
    Render {
        render: Render,
        /// Where a render to files writes: the file, or the folder a file
        /// per track or per region goes into. None for one that lands on
        /// the multitrack.
        #[serde(default)]
        path: Option<String>,
        /// The kind of the files it writes into a folder, by its extension
        /// (`wav`, `w64`, `rf64`); a WAV when none is said. One file is of
        /// the kind its path names.
        #[serde(default)]
        container: Option<String>,
        /// What they are written in: at the rate it renders at and in 32-bit
        /// float where it says no other.
        #[serde(flatten)]
        file: FileFormat,
    },
    /// Tracks rendered after their effects, and played from that render; a
    /// group or a folder freezes every track it holds that plays something
    /// ([`render::to_freeze`]). A script names one, as `track`.
    Freeze {
        #[serde(alias = "track", deserialize_with = "one_or_several")]
        tracks: Vec<NodeId>,
        #[serde(default)]
        tail: f64,
    },
    /// **What reaches a group or a folder, measured** ([`render::measured`]):
    /// its mix rendered to a file of the window's working folder, which its
    /// row draws while what it was measured over is what the multitrack
    /// holds. No edit, and no source of the multitrack.
    MeasureSum { track: NodeId },
    /// A region's list of processes, applied over what it read before the
    /// first: the list empty puts the original back.
    Process {
        region: NodeId,
        processes: Vec<Effect>,
    },
    /// Frozen tracks played from their regions and their effects again; a
    /// group or a folder unfreezes every frozen track it holds.
    Unfreeze {
        #[serde(alias = "track", deserialize_with = "one_or_several")]
        tracks: Vec<NodeId>,
    },
    /// A region's processes forgotten: its render is what it reads, with
    /// nothing under it.
    ClearProcesses { region: NodeId },
    /// **A join over `regions`** (the boxes held, by their ids), once the
    /// ones of them `rendered` names are rendered as they read: a box read
    /// backwards, at another speed or around a loop, which no part of a
    /// join can say (`picture::join_renders`).
    Join {
        regions: Vec<NodeId>,
        rendered: Vec<NodeId>,
    },
}

impl Asked {
    /// **The tier a region whose pitch is not its speed is read with**:
    /// the render's own, and the real-time one, what was heard, for a freeze
    /// and a process.
    pub fn tier(&self) -> Tier {
        match self {
            Asked::Render { render, .. } => render.tier,
            _ => Tier::RealTime,
        }
    }

    /// The words its progress and its entry of the history are shown with:
    /// the menu's, for what a menu asks.
    pub fn label(&self) -> &'static str {
        match self {
            Asked::Render { render, .. } => match render.destination {
                Destination::File | Destination::FilePerTrack | Destination::FilePerRegion => {
                    "Render"
                }
                Destination::InPlace if render.originals == render::Originals::Removed => "Glue",
                Destination::InPlace => "Render in place",
                Destination::NewTrack => "Render to a new track",
                Destination::NewLane => "Render to a new take lane",
            },
            Asked::Freeze { .. } => "Freeze",
            Asked::MeasureSum { .. } => "Measure sum",
            Asked::Unfreeze { .. } => "Unfreeze",
            Asked::Process { .. } => "Process",
            Asked::ClearProcesses { .. } => "Clear processes",
            Asked::Join { .. } => "Join",
        }
    }
}

/// **A file a job writes**: the source it is the window's under, for one
/// that lands on the multitrack, and the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    pub source: Option<SourceId>,
    pub file: TakeFile,
}

/// **A render prepared**: what was asked, its jobs, a file a job, the
/// steps that write them, and where a process reads from.
#[derive(Clone, Debug, PartialEq)]
pub struct Rendering {
    /// What its progress and its report say: what it is, and the algorithm
    /// and its variant that read what it stretched.
    pub label: String,
    pub asked: Asked,
    pub jobs: Vec<Job>,
    pub made: Vec<Made>,
    pub steps: Vec<Step>,
    /// **What each job's boxes of notes play**, at the jobs' indices.
    pub notes: Vec<Placement>,
    /// Where in its original a process's render starts, in its seconds.
    pub at: f64,
    /// **The boxes a join rendered, as they were** when it was asked, at
    /// their jobs' indices: a join lands only over the boxes it rendered.
    pub boxes: Vec<Region>,
}

/// **What the application holds that a render reads**: the rate it runs
/// at, the sources' shapes and files, the sequences among them, what each
/// def an effect names is, and the `/def_send`s of the ones its store keeps.
pub struct Held<'a> {
    pub rate: f64,
    pub shapes: &'a HashMap<SourceId, SourceShape>,
    pub sources: Arc<BTreeMap<SourceId, PlacedSource>>,
    pub sequences: &'a Sequences,
    pub defs: HashMap<String, EffectDef>,
    pub sends: Vec<OscMessage>,
    /// The defs a note or an effect names that the store has no record of.
    pub missing: Vec<String>,
}

/// **The render `asked` of `multitrack`**: its jobs planned, a file for
/// each -- under `place` for one that becomes a source, numbered as an
/// import's are, with `fresh` naming the source -- and its scores.
pub fn prepare(
    asked: Asked,
    multitrack: &Multitrack,
    place: Option<&Place>,
    held: Held<'_>,
    fresh: &mut dyn FnMut() -> SourceId,
) -> Result<Rendering, String> {
    let mut at = 0.0;
    let mut boxes = Vec::new();
    // a track is rendered as wide as it plays, and a box as wide as it reads
    let multitrack = &match &asked {
        Asked::Process { .. } | Asked::Join { .. } => {
            read::as_wide_as_read(multitrack, held.shapes)
        }
        _ => read::as_wide_as_played(multitrack, held.shapes),
    };
    let jobs = match &asked {
        Asked::Render { render, .. } => render::plan(multitrack, render)?,
        Asked::Freeze { tracks, tail } => render::to_freeze(multitrack, tracks)?
            .into_iter()
            .map(|t| render::freeze(multitrack, t, *tail))
            .collect::<Result<_, _>>()?,
        Asked::MeasureSum { track } => vec![render::measured(multitrack, *track)?],
        Asked::Unfreeze { .. } | Asked::ClearProcesses { .. } => Vec::new(),
        Asked::Process { region, processes } => {
            if processes.is_empty() {
                Vec::new()
            } else {
                let (job, start) = render::process(multitrack, *region, processes)?;
                at = start;
                vec![job]
            }
        }
        Asked::Join { rendered, .. } => {
            let mut jobs = Vec::with_capacity(rendered.len());
            for region in rendered {
                let held = multitrack
                    .regions()
                    .find(|r| r.id == *region)
                    .ok_or("one of these boxes is not one the multitrack has")?;
                boxes.push(held.clone());
                jobs.push(render::for_join(multitrack, *region)?);
            }
            jobs
        }
    };
    let tier = asked.tier();
    // **the render says which algorithm, in which variant, read what it
    // stretched**, where it stretched anything
    let label = match jobs.iter().find(|job| stretches(&job.multitrack)) {
        Some(job) => format!(
            "{}, stretched with {}",
            asked.label(),
            reading(tier, job.multitrack.defaults.real_time_stretch)
        ),
        None => asked.label().to_string(),
    };
    let mut claims = Claims::default();
    // the paths a render to files names, which go over what is there
    let mut chosen = HashSet::new();
    let mut made = Vec::with_capacity(jobs.len());
    let mut steps = Vec::with_capacity(jobs.len());
    let mut notes = Vec::with_capacity(jobs.len());
    let names = match &asked {
        Asked::Render {
            path: Some(path),
            render,
            container,
            ..
        } => files_named(render, path, &jobs, kind_of(container.as_deref())?),
        _ => Vec::new(),
    };
    for (at, job) in jobs.iter().enumerate() {
        let placed = clausters_editing::multitrack::placed_notes(&job.multitrack, held.sequences);
        // **a note the render could not play is said, not left out**, as an
        // effect is
        if let Some(def) = notes_playback::instruments(&placed.events)
            .into_iter()
            .find(|def| def != DEFAULT_INSTRUMENT && held.missing.contains(def))
        {
            return Err(format!(
                "the render would leave out the notes played by {def}: the engine keeps no such def"
            ));
        }
        let mut written = (held.rate, Default::default());
        let (path, peaks, format, source) = match &asked {
            Asked::Render {
                path: Some(_),
                file,
                ..
            } if job.replaces == render::Replaces::Nothing => {
                let to = names[at].clone();
                if !chosen.insert(to.clone()) {
                    return Err(format!("two files of the render are both {to}"));
                }
                let format = (file.format.clone()).unwrap_or_else(|| crate::kinds::FLOAT.into());
                if !crate::kinds::writes(&format) {
                    return Err(crate::kinds::not_written(&format));
                }
                let rate = match file.sample_rate {
                    Some(rate) if rate != held.rate => crate::kinds::whole_rate(Some(rate))?,
                    _ => held.rate,
                };
                written = (rate, file.dither.of(&format)?);
                (to, String::new(), format, None)
            }
            Asked::Render { path: None, .. } if job.replaces == render::Replaces::Nothing => {
                return Err("a render to files needs a path".into());
            }
            Asked::Render {
                container, file, ..
            } if container.is_some() || *file != FileFormat::default() => {
                return Err(
                    "a format is of the files a render writes to a path: what lands on \
                            the multitrack is in 32-bit float, at the rate it plays at"
                        .into(),
                );
            }
            Asked::MeasureSum { .. } => {
                let place = place.ok_or("a sum that is measured needs a working folder")?;
                let to = place.own(super::import::AUDIO, &format!("sum-{}.w64", fresh().0));
                let peaks = place.peaks_for(&to);
                (to, peaks, crate::kinds::FLOAT.to_string(), None)
            }
            _ => {
                let place = place
                    .ok_or("the multitrack has no folder to render into yet: save it first")?;
                let to = super::import::unique(
                    place,
                    super::import::AUDIO,
                    &format!("{}.w64", job_file_name(&job.name)),
                    &mut claims,
                )?;
                let peaks = place.peaks_for(&to);
                (to, peaks, crate::kinds::FLOAT.to_string(), Some(fresh()))
            }
        };
        let takes = clausters_editing::render::takes(
            &job.multitrack,
            tier,
            held.rate,
            held.shapes,
            &held.sources,
        );
        let (job, defs, sends) =
            clausters_editing::render::with_plugin_states(job, &held.defs, &held.sends);
        let step = clausters_editing::render::render(
            &job,
            held.rate,
            takes,
            placed.clone(),
            defs,
            sends,
            &clausters_editing::render::Output {
                path: path.clone(),
                peaks: peaks.clone(),
                format,
                label: label.clone(),
            },
        )?;
        let (rate, dither) = written;
        steps.push(step.at_rate(rate).dithered(dither));
        notes.push(placed);
        made.push(Made {
            source,
            file: TakeFile {
                path: path.as_str().into(),
                peaks: (!peaks.is_empty()).then(|| peaks.as_str().into()),
                channels: job.channels.max(1) as u32,
                frames: clausters_core::dsp::resample::converted(
                    (job.seconds() * held.rate).round() as u64,
                    held.rate,
                    rate,
                ),
                rate,
                version: 0,
            },
        });
    }
    claims.keep();
    Ok(Rendering {
        label,
        asked,
        jobs,
        made,
        steps,
        notes,
        at,
        boxes,
    })
}

impl Rendering {
    /// **What a depth of integers may cut is measured**: the files it writes
    /// in one are folded into their statistics too, each written into
    /// `folder` under the number `run`.
    pub(crate) fn measure_cuts(&mut self, folder: &str, run: u64) {
        if !matches!(self.asked, Asked::Render { path: Some(_), .. }) {
            return;
        }
        for (at, step) in self.steps.iter_mut().enumerate() {
            if let Step::Render(render) = step
                && render.format.starts_with("int")
            {
                render.statistics = format!("{folder}/render-{run}-{at}.json");
            }
        }
    }

    /// **What the status bar says once its files are written**: the file, or
    /// how many and where, and what a depth of integers cut of the loudest.
    /// Answers it with the measures it read, which nothing reads after.
    pub(crate) fn wrote(&self) -> (String, Vec<String>) {
        let path = |made: &Made| made.file.path.to_string();
        let mut said = match self.made.as_slice() {
            [one] => format!("{} rendered", crate::files::name(&path(one))),
            many => format!("{} files rendered", many.len()),
        };
        let mut read = Vec::new();
        let mut loudest: Option<(f64, String, &str)> = None;
        for (step, made) in self.steps.iter().zip(&self.made) {
            let Step::Render(render) = step else { continue };
            if render.statistics.is_empty() {
                continue;
            }
            read.push(render.statistics.clone());
            let Ok(report) = Report::read(&render.statistics) else {
                continue;
            };
            let peak = report.channels.iter().map(|c| c.peak).fold(0.0, f32::max);
            let peak = f64::from(peak);
            if loudest.as_ref().is_none_or(|(most, ..)| peak > *most) {
                loudest = Some((peak, path(made), &render.format));
            }
        }
        if let Some((peak, file, format)) = loudest
            && let Some(cut) = crate::kinds::cut_at_full_scale(peak, format)
        {
            let of = match self.made.len() {
                1 => String::new(),
                _ => format!("of {}, ", crate::files::name(&file)),
            };
            said = format!("{said}: {of}{cut}");
        }
        (said, read)
    }

    /// **The folders its files and their peaks go into**, for the caller to make before
    /// they are written.
    pub fn folders(&self) -> Vec<String> {
        let mut folders: Vec<String> = self
            .made
            .iter()
            .flat_map(|m| std::iter::once(&m.file.path).chain(&m.file.peaks))
            .filter_map(|path| {
                std::path::Path::new(&**path)
                    .parent()
                    .map(|p| p.to_string_lossy().into_owned())
            })
            .collect();
        folders.sort();
        folders.dedup();
        folders
    }

    /// **What lands on `multitrack`** once the files are written: one edit,
    /// or none for a render to files. A join is read again over what the
    /// window holds now, `rate` its frames per second and `held` its
    /// sources, the files this rendered among them.
    pub fn landing(
        &self,
        multitrack: &Multitrack,
        rate: f64,
        held: &dyn Buffers,
    ) -> Result<Option<MultitrackIntent>, String> {
        let sources: Vec<SourceId> = self.made.iter().filter_map(|m| m.source).collect();
        match &self.asked {
            Asked::Join { regions, rendered } => {
                // **over the boxes it rendered, or not at all**: one edited
                // while it was rendered no longer reads what its render is
                let moved = self
                    .boxes
                    .iter()
                    .any(|was| multitrack.regions().find(|r| r.id == was.id) != Some(was));
                if moved || sources.len() != rendered.len() {
                    return Err("the boxes changed while they were rendered".into());
                }
                let names: Vec<String> = regions.iter().map(|r| r.0.to_string()).collect();
                let render_of = |region: NodeId| {
                    rendered
                        .iter()
                        .position(|r| *r == region)
                        .map(|i| sources[i])
                };
                picture::read_join(
                    multitrack,
                    &names,
                    rate,
                    &held.taken(),
                    &picture::Takes {
                        parts: &|source| held.parts(source),
                        frames: &|source| held.frames(source),
                        sequence: &|source| held.holds_sequence(source),
                    },
                    &render_of,
                )
                .map(|intents| intents.into_iter().next())
                .map_err(String::from)
            }
            Asked::Render { render, .. } => {
                if sources.len() != self.made.len() {
                    return Ok(None);
                }
                render::land(multitrack, render, &self.jobs, &sources)
            }
            Asked::Freeze { .. } => {
                // each job names the track it freezes
                let landed: Vec<_> = self
                    .jobs
                    .iter()
                    .zip(&sources)
                    .filter_map(|(job, source)| match job.replaces {
                        render::Replaces::Track { track } => {
                            Some((track, render::session(*source), job.seconds()))
                        }
                        _ => None,
                    })
                    .collect();
                if landed.is_empty() || landed.len() != self.jobs.len() {
                    return Err("nothing was frozen".into());
                }
                render::frozen(multitrack, &landed).map(Some)
            }
            Asked::Process { region, processes } => {
                let source = sources
                    .first()
                    .zip(self.jobs.first())
                    .map(|(source, job)| (*source, self.at, job.seconds()));
                render::processed(multitrack, *region, processes.clone(), source).map(Some)
            }
            Asked::MeasureSum { .. } => Ok(None),
            Asked::Unfreeze { tracks } => render::unfreeze(multitrack, tracks).map(Some),
            Asked::ClearProcesses { region } => {
                render::clear_processes(multitrack, *region).map(Some)
            }
        }
    }

    /// **What the run answers**: the files written, and the sources the
    /// window holds them as.
    pub fn answer(&self) -> serde_json::Value {
        let files: Vec<&str> = self.made.iter().map(|m| &*m.file.path).collect();
        let sources: Vec<u64> = self
            .made
            .iter()
            .filter_map(|m| m.source.map(|s| s.0))
            .collect();
        // the algorithm, and the phase vocoder's variant, that read what it
        // stretched
        let stretched = self
            .jobs
            .iter()
            .find(|job| stretches(&job.multitrack))
            .map(
                |job| match (self.asked.tier(), job.multitrack.defaults.real_time_stretch) {
                    (Tier::Offline, _) => {
                        serde_json::json!({ "algorithm": "vocoder", "variant": "offline" })
                    }
                    (Tier::RealTime, RealTimeStretch::Vocoder) => {
                        serde_json::json!({ "algorithm": "vocoder", "variant": "real_time" })
                    }
                    (Tier::RealTime, RealTimeStretch::Wsola) => {
                        serde_json::json!({ "algorithm": "wsola" })
                    }
                },
            );
        serde_json::json!({ "files": files, "sources": sources, "stretched": stretched })
    }
}

/// **Whether `multitrack` reads a region whose pitch is not its speed**,
/// which a tier reads.
fn stretches(multitrack: &Multitrack) -> bool {
    multitrack
        .tracks
        .iter()
        .flat_map(|t| t.take_lanes.iter())
        .flat_map(|l| l.regions.iter())
        .any(|r| !r.muted && !r.as_tape())
}

/// **The files `jobs` of `render` write** under the path it was given: the
/// file, or in the folder one named after each job, numbered where another
/// has the name (`Bass.wav`, `Bass-2.wav`), of the kind `extension` names.
fn files_named(
    render: &render::Render,
    path: &str,
    jobs: &[render::Job],
    extension: &str,
) -> Vec<String> {
    let folder = path.trim_end_matches('/');
    let mut chosen: HashSet<String> = HashSet::new();
    let mut named = |job: &render::Job| {
        let stem = job_file_name(&job.name);
        let first = std::iter::once(format!("{folder}/{stem}.{extension}"));
        let file = first
            .chain((2..).map(|n| format!("{folder}/{stem}-{n}.{extension}")))
            // two names in different cases are one file on some disks
            .find(|file| !chosen.contains(&file.to_lowercase()))
            .expect("a number no other has");
        chosen.insert(file.to_lowercase());
        file
    };
    (jobs.iter())
        .map(|job| match render.destination {
            Destination::File => path.to_string(),
            _ => named(job),
        })
        .collect()
}

/// The extension of the files of a render into a folder, `container` as it was
/// asked for, or why no file is of that kind.
fn kind_of(container: Option<&str>) -> Result<&str, String> {
    let kinds = || crate::kinds::AUDIO_WRITES.iter().map(|k| k.extensions[0]);
    match container {
        None => Ok(crate::kinds::WAV.extensions[0]),
        Some(asked) if kinds().any(|kind| kind == asked) => Ok(asked),
        Some(asked) => Err(format!(
            "'{asked}' is not a kind of file sound is written in ({})",
            kinds().collect::<Vec<_>>().join(", ")
        )),
    }
}

/// **The files `render` of `multitrack` would write to `path`**, in the order
/// of its jobs: what is asked about before one that is there is lost.
pub(crate) fn files_of(
    multitrack: &Multitrack,
    render: &render::Render,
    path: &str,
    container: Option<&str>,
) -> Result<Vec<String>, String> {
    let jobs = render::plan(multitrack, render)?;
    Ok(files_named(render, path, &jobs, kind_of(container)?))
}

/// A job's name as a file's: what a path cannot hold made a dash.
pub(crate) fn job_file_name(name: &str) -> String {
    let named: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || " -_.()".contains(c) {
                c
            } else {
                '-'
            }
        })
        .collect();
    let named = named.trim().to_string();
    if named.is_empty() {
        "render".into()
    } else {
        named
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clausters_document::multitrack::{Content, Region, TakeLane, Track, Window};
    use clausters_document::timebase::Second;
    use clausters_document::{Lifetime, SourceRef};

    /// A multitrack of one track whose one region is kept at its pitch,
    /// read in real time with `real_time`.
    fn kept(real_time: RealTimeStretch) -> Multitrack {
        let content = Content::Window {
            window: Window {
                source: SourceRef {
                    source: SourceId(1),
                    lifetime: Lifetime::Session,
                    generation: 0,
                    range: None,
                },
                start: 0.0,
                duration: 1.0,
            },
            playrate: 0.5,
            args: clausters_document::Opaque::none(),
            looping: false,
        };
        let mut region = Region::new(NodeId(3), Second(0.0), Second(2.0), content);
        region.keep_pitch = true;
        let mut track = Track::new(NodeId(1), NodeId(2));
        track.take_lanes[0] = TakeLane {
            regions: vec![region],
            ..TakeLane::new(NodeId(2))
        };
        let mut multitrack = Multitrack {
            tracks: vec![track],
            ..Multitrack::default()
        };
        multitrack.defaults.real_time_stretch = real_time;
        multitrack
    }

    /// **Two tracks of one name are two files**, the second numbered, in any
    /// case: what is asked about before writing over it names both.
    #[test]
    fn stems_of_one_name_are_numbered() {
        let mut multitrack = kept(RealTimeStretch::Wsola);
        for (id, name) in [(10, "Bass"), (20, "bass"), (30, "Lead")] {
            let mut track = multitrack.tracks[0].clone();
            track.id = NodeId(id);
            track.name = Some(name.into());
            track.take_lanes[0].id = NodeId(id + 1);
            track.take_lanes[0].regions[0].id = NodeId(id + 2);
            multitrack.tracks.push(track);
        }
        multitrack.tracks.remove(0);
        let render = render::Render {
            destination: Destination::FilePerTrack,
            ..render::Render::mixdown()
        };
        let files = files_of(&multitrack, &render, "/out/", None).unwrap();
        assert_eq!(files, ["/out/Bass.wav", "/out/bass-2.wav", "/out/Lead.wav"]);
    }

    /// **A plugin renders in the state its effect keeps**: an effect over a
    /// plugin with a state of its own plays a def made from its reference
    /// in that state, one def per state however many effects share it; an
    /// effect with no state keeps its def.
    #[test]
    fn a_plugin_renders_in_the_state_its_effect_keeps() {
        use clausters_core::graphs::plugin_catalog::PluginReference;
        use clausters_core::wire::osc::OscType;
        let reference: PluginReference = serde_json::from_value(serde_json::json!({
            "format": "clap", "path": "/plugins/pverb.clap", "id": "org.example.pverb",
            "inputs": [{"id": 0, "channels": 1}], "outputs": [{"id": 0, "channels": 1}]}))
        .unwrap();
        let plugin = |id: u64, state: Option<serde_json::Value>| Effect {
            plugin: Some(reference.clone()),
            state,
            ..Effect::new(id, "pverb")
        };
        let mut multitrack = kept(RealTimeStretch::Vocoder);
        multitrack.tracks[0].effects = vec![
            plugin(1, Some(serde_json::json!([9, 9]))),
            plugin(2, Some(serde_json::json!([9, 9]))),
            plugin(3, None),
        ];
        multitrack.master.effects = vec![plugin(1, Some(serde_json::json!([5])))];
        let job = render::Job {
            multitrack,
            from: 0.0,
            to: 1.0,
            channels: 1,
            name: "job".into(),
            replaces: render::Replaces::Nothing,
        };
        let defs = HashMap::from([(
            "pverb".to_string(),
            EffectDef {
                inputs: 1,
                outputs: 1,
                controls: Vec::new(),
                ..Default::default()
            },
        )]);
        let (job, defs, sends) = clausters_editing::render::with_plugin_states(&job, &defs, &[]);
        let names: Vec<&str> = job.multitrack.tracks[0]
            .effects
            .iter()
            .map(|e| e.def.as_str())
            .collect();
        assert_eq!(names, ["pverb.state2", "pverb.state2", "pverb"]);
        assert_eq!(job.multitrack.master.effects[0].def, "pverb.state1");
        assert_eq!(sends.len(), 2, "one def per state");
        let stated = |name: &str| {
            let message = sends
                .iter()
                .find(|m| m.args.get(1) == Some(&OscType::String(name.into())))
                .expect("sent");
            let Some(OscType::String(json)) = message.args.get(2) else {
                panic!("{message:?}")
            };
            serde_json::from_str::<PluginReference>(json).unwrap().state
        };
        assert_eq!(
            (stated("pverb.state1"), stated("pverb.state2")),
            (vec![5], vec![9, 9])
        );
        assert!(defs.contains_key("pverb.state1") && defs.contains_key("pverb.state2"));
    }

    /// **A render that stretched says with which algorithm, and which of
    /// the phase vocoder's variants**: in its label and in its answer.
    #[test]
    fn a_render_says_which_algorithm_and_variant_stretched() {
        let shapes = HashMap::from([(
            SourceId(1),
            SourceShape {
                channels: 1,
                frames: 48_000,
                rate: 48_000.0,
            },
        )]);
        let sources = Arc::new(BTreeMap::from([(
            SourceId(1),
            PlacedSource::File(TakeFile {
                path: "/nowhere.wav".into(),
                peaks: None,
                channels: 1,
                frames: 48_000,
                rate: 48_000.0,
                version: 0,
            }),
        )]));
        for (tier, real_time, words, answer) in [
            (
                Tier::RealTime,
                RealTimeStretch::Vocoder,
                "the phase vocoder, real-time variant",
                serde_json::json!({ "algorithm": "vocoder", "variant": "real_time" }),
            ),
            (
                Tier::RealTime,
                RealTimeStretch::Wsola,
                "WSOLA",
                serde_json::json!({ "algorithm": "wsola" }),
            ),
            (
                Tier::Offline,
                RealTimeStretch::Wsola,
                "the phase vocoder, offline variant",
                serde_json::json!({ "algorithm": "vocoder", "variant": "offline" }),
            ),
        ] {
            let asked = Asked::Render {
                render: Render {
                    tier,
                    ..Render::mixdown()
                },
                path: Some("/nowhere/out.wav".into()),
                container: None,
                file: FileFormat::default(),
            };
            let held = Held {
                rate: 48_000.0,
                shapes: &shapes,
                sources: Arc::clone(&sources),
                sequences: &Sequences::default(),
                defs: HashMap::new(),
                sends: Vec::new(),
                missing: Vec::new(),
            };
            let mut next = 10;
            let rendering = prepare(asked, &kept(real_time), None, held, &mut || {
                next += 1;
                SourceId(next)
            })
            .expect("it prepares");
            assert!(
                rendering
                    .label
                    .ends_with(&format!("stretched with {words}")),
                "{}",
                rendering.label
            );
            assert_eq!(rendering.answer()["stretched"], answer);
        }
    }

    /// **What it is called is what was asked**, in the menus' words: a glue
    /// is no render in place, and neither is a render to a new track.
    #[test]
    fn a_render_is_named_by_what_it_does() {
        let label = |render: Render| {
            Asked::Render {
                render,
                path: None,
                container: None,
                file: FileFormat::default(),
            }
            .label()
        };
        let to = |destination| Render {
            destination,
            ..Render::in_place(Vec::new(), render::Tap::Clip)
        };
        assert_eq!(label(Render::glue(Vec::new())), "Glue");
        assert_eq!(label(to(Destination::InPlace)), "Render in place");
        assert_eq!(label(to(Destination::NewTrack)), "Render to a new track");
        assert_eq!(label(to(Destination::NewLane)), "Render to a new take lane");
        assert_eq!(label(Render::mixdown()), "Render");
    }
}
