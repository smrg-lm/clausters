//! **A render job as the score an offline server sounds.**
//!
//! [`clausters_document::multitrack::render::plan`] says what to render: a
//! multitrack whose stages past the tap are neutral, and a span. This makes
//! it a score: the very steps a multitrack's playback answers when it is
//! sounded on a server ([`MultitrackPlayback`] in a [`crate::apply::Applier`]) -- its defs,
//! its graph, its curves and its effects -- put at the score's first
//! instant, the transport rolled over the span and freed at its end. So a
//! render sounds what the multitrack plays, by the same plan and the same
//! defs, and an offline server renders it sample for sample as a live one
//! would.
//!
//! What its boxes of notes play goes with it, on the lane a playback puts it
//! on ([`MultitrackPlayback::notes`]).
//!
//! The tracks are read as the application reads them when it plays them
//! ([`Read::placed`]): each track's regions, placed on its frames, fed into
//! buffers of the score's by the endpoint that carries the render out.

use std::collections::HashMap;
use std::sync::Arc;

use clausters_core::wire::ids::{IdShare, IdSpaces, ServerShape, Space};
use clausters_core::wire::osc::{OscMessage, OscType, score};
use clausters_document::NodeId;
use clausters_document::multitrack::Multitrack;
use clausters_document::multitrack::effects::ChainOwner;
use clausters_document::multitrack::nodes::{EffectDef, PlannedFeed};
use clausters_document::multitrack::read::PlacedList;
use clausters_document::multitrack::render::Job;

use crate::apply::{Endpoint, Placed, Read, Render, Step};
use crate::notes_playback::Placement;
use crate::pass::View;
use crate::playback::MultitrackPlayback;

/// **What a job reads**: each reader's regions, by the identity its feed
/// is planned under (a track, or a region read apart), and how wide.
pub struct Take {
    pub reader: NodeId,
    pub list: TakeList,
    pub channels: usize,
}

/// **What a reader of a job reads**: a multitrack's track as it plays, or
/// a take's parts back to back -- what an audio editor's process renders.
pub enum TakeList {
    Placed(Arc<PlacedList>),
    Parts(Vec<clausters_document::clipboard::SegmentPart>),
}

impl TakeList {
    /// How many frames it comes to.
    fn frames(&self) -> u64 {
        match self {
            TakeList::Placed(list) => list.frames,
            TakeList::Parts(parts) => parts.iter().map(|p| p.frames).sum(),
        }
    }
}

/// **What the readers of `multitrack` read at `rate`**: its tracks' takes
/// and its regions read apart ([`clausters_document::multitrack::read::takes`]),
/// over the sources `sources` says each is, as wide as `shapes` makes them,
/// a region whose pitch is not its speed read through `tier`.
pub fn takes(
    multitrack: &clausters_document::multitrack::Multitrack,
    tier: clausters_core::dsp::stretch::Tier,
    rate: f64,
    shapes: &HashMap<
        clausters_document::SourceId,
        clausters_document::multitrack::read::SourceShape,
    >,
    sources: &Arc<
        std::collections::BTreeMap<
            clausters_document::SourceId,
            clausters_document::multitrack::read::PlacedSource,
        >,
    >,
) -> Vec<Take> {
    use clausters_document::multitrack::read;
    let reads = read::track_reads(
        multitrack,
        rate,
        shapes,
        &Default::default(),
        &mut Default::default(),
    );
    read::takes(&reads)
        .into_iter()
        .map(|(reader, regions, frames, channels)| Take {
            reader,
            list: TakeList::Placed(Arc::new(PlacedList {
                tier,
                regions: regions.into(),
                sources: Arc::clone(sources),
                frames,
            })),
            channels,
        })
        .collect()
}

/// **Where a render goes**: the file, its peaks, its format and what its
/// progress is shown as.
pub struct Output {
    pub path: String,
    pub peaks: String,
    pub format: String,
    pub label: String,
}

/// Whose chain `holder` is, as a person knows it: a track by its name or its
/// place, a box by its name.
fn holder_named(multitrack: &Multitrack, holder: ChainOwner) -> String {
    let named = |name: Option<&String>| name.filter(|name| !name.is_empty()).cloned();
    match holder {
        ChainOwner::Master => "the master".into(),
        ChainOwner::Track(id) => {
            let place = multitrack.tracks.iter().position(|track| track.id == id);
            named(multitrack.track(id).and_then(|track| track.name.as_ref()))
                .unwrap_or_else(|| format!("Track {}", place.unwrap_or(0) + 1))
        }
        ChainOwner::Region(id) | ChainOwner::Processes(id) => {
            let region = multitrack.locate(id).map(|(_, _, region)| region);
            named(region.and_then(|region| region.name.as_ref()))
                .map_or_else(|| "a box".into(), |name| format!("the box {name}"))
        }
    }
}

/// **The render a job is**, at `rate`: its score and what it reads.
///
/// `takes` are what the job's tracks read, `notes` what its boxes of notes
/// play (`crate::multitrack::placed_notes` over the job's), `defs` what each def an effect
/// names is (the plan fits a chain to its bus by it), and `sends` the
/// `/def_send`s of those defs and of the notes' instruments, which the
/// offline server holds no store of.
/// Answers the render, or why it cannot be one.
pub fn render(
    job: &Job,
    rate: f64,
    takes: Vec<Take>,
    notes: Placement,
    defs: HashMap<String, EffectDef>,
    sends: Vec<OscMessage>,
    out: &Output,
) -> Result<Step, String> {
    let shape = ServerShape {
        outputs: job.channels.max(1),
        inputs: 0,
        ..ServerShape::DEFAULT
    };
    let mut ids = IdSpaces::new(shape, IdShare::WHOLE);
    let mut reads = Vec::new();
    let mut feeds = HashMap::new();
    for take in takes {
        let channels = take.channels.max(1);
        let first = ids
            .alloc(Space::Buffers, channels)
            .map_err(|e| e.to_string())? as i32;
        feeds.insert(
            take.reader,
            PlannedFeed {
                buffers: (0..channels as i32).map(|c| first + c).collect(),
                frames: take.list.frames() as f64,
            },
        );
        let (parts, placed) = match take.list {
            TakeList::Placed(list) => (Vec::new(), Some(Placed(list))),
            TakeList::Parts(parts) => (parts, None),
        };
        reads.push(Read {
            buffer: first,
            parts,
            channels: channels as u32,
            rate,
            backwards: false,
            placed,
        });
    }
    let mut playback = MultitrackPlayback::new(Endpoint::default());
    playback.set_effect_defs(defs);
    let mut steps = playback
        .sync_fed(&job.multitrack, rate, &feeds, 1.0, &mut ids)
        .map_err(|e| e.to_string())?;
    steps.extend(playback.notes(notes, &mut ids).map_err(|e| e.to_string())?);
    // one that is bypassed is heard as what it is given, in it or out of it
    let left: Vec<String> = (playback.unplayed().iter())
        .filter_map(|left| {
            let effect = job.multitrack.effect(left.holder, left.effect)?;
            let name = effect.name.as_ref().unwrap_or(&effect.def);
            let of = holder_named(&job.multitrack, left.holder);
            (!effect.bypass).then(|| format!("\"{name}\" of {of} ({})", left.why))
        })
        .collect();
    if !left.is_empty() {
        return Err(format!(
            "the render would leave out {}; bypass it to render without it",
            left.join(", ")
        ));
    }
    let from = (job.from * rate).round().max(0.0) as u64;
    let to = (job.to * rate).round().max(0.0) as u64;
    if to <= from {
        return Err("there is nothing to render".into());
    }
    // **no ramp**: a play's fade in declicks a hand's play, and a render
    // starts on its first sample as the multitrack sounds there
    if let Some(transport) = playback.transport() {
        steps.push(Step::Send(OscMessage {
            addr: "/transport_fade".into(),
            args: vec![OscType::Int(transport), OscType::Long(0)],
        }));
    }
    steps.extend(playback.play(
        false,
        View {
            selection: Some((from, to)),
            cursor: from,
        },
    ));
    // **nor an end mark**: the render ends itself, and the transport stopped
    // on the span's last sample would keep what a late effect still holds
    if let Some(transport) = playback.transport() {
        steps.push(Step::Send(OscMessage {
            addr: "/transport_end".into(),
            args: vec![OscType::Int(transport)],
        }));
    }
    let mut first: Vec<OscMessage> = sends;
    first.extend(steps.into_iter().filter_map(|step| match step {
        Step::Send(message) => Some(message),
        _ => None,
    }));
    let mut events = vec![(0.0, first)];
    let end = (to - from) as f64 / rate;
    if let Some(group) = playback.group() {
        events.push((
            end,
            vec![OscMessage {
                addr: "/node_free".into(),
                args: vec![OscType::Int(group)],
            }],
        ));
    }
    Ok(Step::Render(Render {
        score: score::write(events),
        path: out.path.clone(),
        peaks: out.peaks.clone(),
        statistics: String::new(),
        reads,
        rate,
        channels: job.channels.max(1),
        format: out.format.clone(),
        to_rate: None,
        dither: Default::default(),
        label: out.label.clone(),
        part: crate::apply::WHOLE,
    }))
}
/// **`job` with its plugins in the state their effects keep**, and the defs
/// and the `/def_send`s it renders with. An offline render makes a plugin's
/// def in the state its reference states, never in a live node's, so each
/// effect over a plugin whose own state is kept (`Effect::state`, read
/// before the render) plays a def of its own, made from its reference in
/// that state: one def per state, however many effects share it.
pub fn with_plugin_states(
    job: &Job,
    defs: &HashMap<String, EffectDef>,
    sends: &[OscMessage],
) -> (Job, HashMap<String, EffectDef>, Vec<OscMessage>) {
    let (mut job, mut defs, mut sends) = (job.clone(), defs.clone(), sends.to_vec());
    let mut made: Vec<(String, Vec<u8>, String)> = Vec::new();
    for effect in job.multitrack.effects_mut() {
        let (Some(reference), Some(state)) = (&effect.plugin, &effect.state) else {
            continue;
        };
        let Ok(state) = serde_json::from_value::<Vec<u8>>(state.clone()) else {
            continue;
        };
        let name = match made
            .iter()
            .find(|(def, s, _)| *def == effect.def && *s == state)
        {
            Some((_, _, name)) => name.clone(),
            None => {
                let name = format!("{}.state{}", effect.def, made.len() + 1);
                let mut stated = reference.clone();
                stated.state.clone_from(&state);
                sends.push(stated.def_send(&name));
                if let Some(def) = defs.get(&effect.def).cloned() {
                    defs.insert(name.clone(), def);
                }
                made.push((effect.def.clone(), state, name.clone()));
                name
            }
        };
        effect.def = name;
    }
    (job, defs, sends)
}
