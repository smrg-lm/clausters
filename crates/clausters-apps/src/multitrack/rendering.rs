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

use clausters_core::dsp::stretch::{RealTimeStretch, Tier, reading};
use clausters_core::wire::osc::OscMessage;
use clausters_document::multitrack::edit::MultitrackIntent;
use clausters_document::multitrack::nodes::EffectDef;
use clausters_document::multitrack::read::{PlacedSource, SourceShape};
use clausters_document::multitrack::render::{self, Destination, Job, Render};
use clausters_document::multitrack::{Effect, Multitrack, Region, picture};
use clausters_document::parts::TakeFile;
use clausters_document::{NodeId, SourceId};
use clausters_editing::apply::Step;
use clausters_editing::multitrack::Buffers;

use super::sources::Place;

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
        /// The sample format of the files it writes to a path.
        #[serde(default)]
        format: Option<String>,
    },
    /// A track rendered after its effects, and played from that render.
    Freeze {
        track: NodeId,
        #[serde(default)]
        tail: f64,
    },
    /// A region's list of processes, applied over what it read before the
    /// first: the list empty puts the original back.
    Process {
        region: NodeId,
        processes: Vec<Effect>,
    },
    /// A frozen track played from its regions and its effects again.
    Unfreeze { track: NodeId },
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

    /// The words its progress and its entry of the history are shown with.
    pub fn label(&self) -> &'static str {
        match self {
            Asked::Render { render, .. } => match render.destination {
                Destination::File | Destination::FilePerTrack | Destination::FilePerRegion => {
                    "Render"
                }
                _ => "Render in place",
            },
            Asked::Freeze { .. } => "Freeze",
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
    /// Where in its original a process's render starts, in its seconds.
    pub at: f64,
    /// **The boxes a join rendered, as they were** when it was asked, at
    /// their jobs' indices: a join lands only over the boxes it rendered.
    pub boxes: Vec<Region>,
}

/// **What the application holds that a render reads**: the rate it runs
/// at, the sources' shapes and files, what each def an effect names is,
/// and the `/def_send`s of the ones its store keeps.
pub struct Held<'a> {
    pub rate: f64,
    pub shapes: &'a HashMap<SourceId, SourceShape>,
    pub sources: Arc<BTreeMap<SourceId, PlacedSource>>,
    pub defs: HashMap<String, EffectDef>,
    pub sends: Vec<OscMessage>,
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
    let jobs = match &asked {
        Asked::Render { render, .. } => render::plan(multitrack, render)?,
        Asked::Freeze { track, tail } => vec![render::freeze(multitrack, *track, *tail)?],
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
    let mut chosen = HashSet::new();
    let mut made = Vec::with_capacity(jobs.len());
    let mut steps = Vec::with_capacity(jobs.len());
    for job in &jobs {
        let (path, peaks, format, source) = match &asked {
            Asked::Render {
                path: Some(path),
                format,
                render,
            } if job.replaces == render::Replaces::Nothing => {
                let to = match render.destination {
                    Destination::File => path.clone(),
                    _ => format!(
                        "{}/{}.wav",
                        path.trim_end_matches('/'),
                        job_file_name(&job.name)
                    ),
                };
                if !chosen.insert(to.clone()) {
                    return Err(format!("two files of the render are both {to}"));
                }
                let format = format.clone().unwrap_or_else(|| crate::kinds::FLOAT.into());
                (to, String::new(), format, None)
            }
            Asked::Render { path: None, .. } if job.replaces == render::Replaces::Nothing => {
                return Err("a render to files needs a path".into());
            }
            _ => {
                let place = place
                    .ok_or("the multitrack has no folder to render into yet: save it first")?;
                let to = super::import::unique(
                    place,
                    &format!("{}.w64", job_file_name(&job.name)),
                    &mut chosen,
                );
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
        let step = clausters_editing::render::render(
            job,
            held.rate,
            takes,
            held.defs.clone(),
            held.sends.clone(),
            &clausters_editing::render::Output {
                path: path.clone(),
                peaks: peaks.clone(),
                format,
                label: label.clone(),
            },
        )?;
        steps.push(step);
        made.push(Made {
            source,
            file: TakeFile {
                path: path.as_str().into(),
                peaks: (!peaks.is_empty()).then(|| peaks.as_str().into()),
                channels: job.channels.max(1) as u32,
                frames: (job.seconds() * held.rate).round() as u64,
                rate: held.rate,
            },
        });
    }
    Ok(Rendering {
        label,
        asked,
        jobs,
        made,
        steps,
        at,
        boxes,
    })
}

impl Rendering {
    /// **The folders its files go into**, for the caller to make before
    /// they are written.
    pub fn folders(&self) -> Vec<String> {
        let mut folders: Vec<String> = self
            .made
            .iter()
            .filter_map(|m| {
                std::path::Path::new(&*m.file.path)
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
                    &|source| held.parts(source),
                    &|source| held.frames(source),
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
            Asked::Freeze { track, .. } => {
                let (source, job) = sources
                    .first()
                    .zip(self.jobs.first())
                    .ok_or("nothing was frozen")?;
                render::frozen(multitrack, *track, render::session(*source), job.seconds())
                    .map(Some)
            }
            Asked::Process { region, processes } => {
                let source = sources
                    .first()
                    .zip(self.jobs.first())
                    .map(|(source, job)| (*source, self.at, job.seconds()));
                render::processed(multitrack, *region, processes.clone(), source).map(Some)
            }
            Asked::Unfreeze { track } => render::unfreeze(multitrack, *track).map(Some),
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

/// A job's name as a file's: what a path cannot hold made a dash.
fn job_file_name(name: &str) -> String {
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
                format: None,
            };
            let held = Held {
                rate: 48_000.0,
                shapes: &shapes,
                sources: Arc::clone(&sources),
                defs: HashMap::new(),
                sends: Vec::new(),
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
}
