//! **The renders an audio editor's edits are**, as the scores that make them.
//!
//! A take lives on disk as a list of segments over files that never change,
//! so an edit that makes new samples -- a gain applied, a span reversed, a
//! block mixed in, a stroke of the pencil, a block pasted, a file of silence,
//! and the peaks of a file opened without them -- is an offline render that
//! writes a new file, and the list then names it. Each function here answers
//! the [`Step::Render`] that does one: a binary score for an offline server,
//! and the file it is rendered into, whose peaks the endpoint measures as it
//! writes them. Nothing here does I/O; the endpoint renders the score on an
//! offline instance of its own.
//!
//! **How a score reads a list.** The engine reads no file and no list: the
//! render names the lists it reads ([`Read`]) and the endpoint's own reader
//! of takes feeds each into one buffer a channel, read by a `TransportDiskIn`
//! each (a reverse is the list read from its end), on a transport the score
//! binds to a group of its own and
//! rolls from frame 0 (an offline score takes the transport commands the
//! engine carries out itself). Offline the reader waits for what it reads, so
//! the list is there from its first frame. The render runs at the list's
//! rate, one frame a sample, and is exactly as long as what it writes.

use clausters_core::dsp::channel_matrix::ChannelMatrix;
use clausters_core::wire::osc::{OscMessage, OscType, score};
use clausters_document::clipboard::SegmentPart;
use clausters_editing::apply::{Read, Render, Step, count_arg};
use serde_json::{Value, json};

/// The first of the buffers the list a score reads is fed into, one a
/// channel.
const LIST: i32 = 64;
/// The first of a second list's (a mix's).
const OTHER: i32 = 128;
/// The buffer a block of samples the score carries is written into.
const BLOCK: i32 = 3;
/// The group the score's transport governs.
const GROUP: i32 = 100;
/// The synth that renders.
const NODE: i32 = 1000;
/// Samples one `/buffer_setRange` of a score carries.
const CHUNK: usize = 8192;

/// **A list a render reads**: its parts, by location, and its shape.
#[derive(Clone, Debug, PartialEq)]
pub struct List {
    /// The parts, in the order they play.
    pub parts: Vec<SegmentPart>,
    /// The list's channels.
    pub channels: u32,
    /// The list's rate, which the render runs at.
    pub rate: f64,
}

impl List {
    /// How many frames the list comes to.
    pub fn frames(&self) -> u64 {
        self.parts.iter().map(|p| p.frames).sum()
    }

    /// **The list with `channels` of its own alone**, in that order: each
    /// part's map read through them.
    #[must_use]
    pub fn narrowed(mut self, channels: &[u32]) -> List {
        let width = self.channels as usize;
        for part in &mut self.parts {
            let map = clausters_core::takes::segments::channel_map(
                part.channels.as_deref(),
                part.source_channels as usize,
                width,
            );
            part.channels = Some(
                channels
                    .iter()
                    .map(|c| map.get(*c as usize).copied().unwrap_or(-1))
                    .collect(),
            );
        }
        self.channels = channels.len() as u32;
        self
    }
}

/// **Where a render writes**: the file, its peaks beside it, and the sample
/// format.
#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    pub path: String,
    pub peaks: String,
    /// Where the statistics of what it writes go, as JSON; empty for none.
    pub statistics: String,
    pub format: String,
    /// What the render is for, as its progress is shown ([`operation`]).
    pub label: String,
}

/// **The words a render's progress is shown with**: those of the verb that
/// asked for it, without the ellipsis of a verb that opens a dialog first.
pub fn operation(verb: &str) -> String {
    let words = clausters_editing::verbs::label(clausters_editing::verbs::AUDIO, verb);
    words.trim_end_matches("...").to_string()
}

/// One segment of a gain curve: its start in seconds from the list's origin,
/// its level there, and the shape and curvature of the ramp to the next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GainPoint {
    pub at: f64,
    pub value: f64,
    pub shape: f64,
    pub curve: f64,
}

/// A binary score being written: timed bundles.
#[derive(Default)]
struct Score {
    events: Vec<(f64, Vec<OscMessage>)>,
}

impl Score {
    fn at(&mut self, secs: f64, messages: Vec<OscMessage>) {
        self.events.push((secs, messages));
    }

    /// The `--nrt` format: each bundle after its big-endian byte count.
    fn bytes(self) -> Vec<u8> {
        score::write(self.events)
    }
}

fn msg(addr: &str, args: Vec<OscType>) -> OscMessage {
    OscMessage {
        addr: addr.into(),
        args,
    }
}

/// **`list`, read for the score by the endpoint**: fed into the buffers from
/// `index` on, one a channel, forwards or `backwards`.
fn fed(index: i32, list: &List, backwards: bool) -> Read {
    Read {
        buffer: index,
        parts: list.parts.clone(),
        channels: list.channels,
        rate: list.rate,
        backwards,
        placed: None,
    }
}

/// The transport rolled from frame 0, governing a group of the score's own.
fn roll() -> Vec<OscMessage> {
    vec![
        msg(
            "/group_new",
            vec![OscType::Int(GROUP), OscType::Int(0), OscType::Int(0)],
        ),
        msg(
            "/transport_group",
            vec![OscType::Int(0), OscType::Int(GROUP)],
        ),
        msg("/transport_play", vec![OscType::Int(0)]),
    ]
}

/// The writes that put `samples` into buffer `index` (`channels` wide).
fn block(index: i32, channels: u32, samples: &[f32]) -> Vec<OscMessage> {
    let frames = samples.len() / channels.max(1) as usize;
    let mut out = vec![msg(
        "/buffer_alloc",
        vec![
            OscType::Int(index),
            count_arg(frames as u64),
            OscType::Int(channels as i32),
        ],
    )];
    for (i, run) in samples.chunks(CHUNK).enumerate() {
        out.push(msg(
            "/buffer_setRange",
            vec![
                OscType::Int(index),
                OscType::Int((i * CHUNK) as i32),
                OscType::Blob(clausters_core::wire::osc::sample_blob(run)),
            ],
        ));
    }
    out
}

/// A def being written: its UGens, and the index each is at.
struct Def {
    ugens: Vec<Value>,
}

impl Def {
    fn new() -> Self {
        Def { ugens: Vec::new() }
    }

    fn push(&mut self, ugen: Value) -> usize {
        self.ugens.push(ugen);
        self.ugens.len() - 1
    }

    /// One channel of the list fed from buffer `index` on, at the transport.
    fn list_channel(&mut self, index: i32, channel: u32) -> usize {
        self.push(json!({"kind": "TransportDiskIn", "inputs": [
            {"const": (index + channel as i32) as f64}, {"const": 0.0},
            {"const": 0.0}, {"const": 0.0}, {"const": 0.0}]}))
    }

    /// One channel of the block in buffer `index`, at the transport, from its
    /// `start`th frame at `rate` frames a frame (`-1` backwards).
    fn block_channel(&mut self, index: i32, channel: u32, rate: f64, start: f64) -> usize {
        self.push(json!({"kind": "TransportBufRd", "inputs": [
            {"const": index as f64}, {"const": channel as f64}, {"const": 0.0},
            {"const": rate}, {"const": start}, {"const": 0.0}]}))
    }

    /// `a` times a constant.
    fn scaled(&mut self, a: usize, gain: f32) -> usize {
        self.push(json!({"kind": "Mul", "inputs": [{"ugen": a}, {"const": gain}]}))
    }

    fn binary(&mut self, kind: &str, a: usize, b: usize) -> usize {
        self.push(json!({"kind": kind, "inputs": [{"ugen": a}, {"ugen": b}]}))
    }

    /// The channels out on buses `0..`.
    fn finish(mut self, name: &str, channels: &[usize]) -> Value {
        for (bus, ugen) in channels.iter().enumerate() {
            self.push(json!({"kind": "Out", "inputs": [{"const": bus as f64}, {"ugen": ugen}]}));
        }
        json!({"name": name, "ugens": self.ugens})
    }
}

/// **The render a score is**: the def sent and played from the top, the
/// synth freed at `frames`, the list's or block's setup before it.
fn render(
    setup: Vec<OscMessage>,
    reads: Vec<Read>,
    def: Value,
    frames: u64,
    rate: f64,
    channels: u32,
    out: &Output,
) -> Step {
    let mut score = Score::default();
    let name = def["name"].as_str().unwrap_or("x").to_string();
    let mut first = setup;
    first.push(msg(
        "/def_send",
        vec![
            OscType::String("synth".into()),
            OscType::String(def.to_string()),
        ],
    ));
    first.extend(roll());
    first.push(msg(
        "/synth_new",
        vec![
            OscType::String(name),
            OscType::Int(NODE),
            OscType::Int(0),
            OscType::Int(GROUP),
        ],
    ));
    score.at(0.0, first);
    score.at(
        frames as f64 / rate,
        vec![msg("/node_free", vec![OscType::Int(NODE)])],
    );
    Step::Render(Render {
        score: score.bytes(),
        path: out.path.clone(),
        rate,
        channels: channels as usize,
        format: out.format.clone(),
        to_rate: None,
        dither: Default::default(),
        label: out.label.clone(),
        peaks: out.peaks.clone(),
        statistics: out.statistics.clone(),
        reads,
        part: clausters_editing::apply::WHOLE,
    })
}

/// **The peaks of a file opened without them**: the file read in blocks and
/// measured by the endpoint, no render at all; its progress shown as
/// `label`'s.
pub fn measure(file: &SegmentPart, peaks: &str, label: &str) -> Step {
    Step::Measure {
        path: file.path.clone(),
        peaks: peaks.into(),
        statistics: String::new(),
        label: label.into(),
    }
}

/// **A gain curve applied to the whole list**: each channel times the
/// curve, which holds its first value before its first point and its last
/// after its last, each ramp of the shape its point names.
pub fn gain(list: &List, curve: &[GainPoint], out: &Output) -> Step {
    let mut def = Def::new();
    let env = envelope(curve);
    let level = def.push(json!({"kind": "EnvGen", "inputs": env}));
    let channels: Vec<usize> = (0..list.channels)
        .map(|c| {
            let read = def.list_channel(LIST, c);
            def.binary("Mul", read, level)
        })
        .collect();
    let def = def.finish("ae.gain_render", &channels);
    render(
        Vec::new(),
        vec![fed(LIST, list, false)],
        def,
        list.frames(),
        list.rate,
        list.channels,
        out,
    )
}

/// **The whole list at another level**: each channel times `gain`.
pub fn level(list: &List, gain: f64, out: &Output) -> Step {
    let mut def = Def::new();
    let channels: Vec<usize> = (0..list.channels)
        .map(|c| {
            let read = def.list_channel(LIST, c);
            def.scaled(read, gain as f32)
        })
        .collect();
    let def = def.finish("ae.level", &channels);
    render(
        Vec::new(),
        vec![fed(LIST, list, false)],
        def,
        list.frames(),
        list.rate,
        list.channels,
        out,
    )
}

/// The `EnvGen` inputs of a gain curve from time 0: the gate held open, no
/// release and no loop, a step to the first point's level held to it, and a
/// segment between each two points.
fn envelope(curve: &[GainPoint]) -> Vec<Value> {
    let first = curve.first().map_or(1.0, |p| p.value);
    let mut segments: Vec<[f64; 4]> = Vec::new();
    // Held at the first level up to the first point.
    if let Some(p) = curve.first()
        && p.at > 0.0
    {
        segments.push([first, p.at, 1.0, 0.0]);
    }
    for pair in curve.windows(2) {
        segments.push([
            pair[1].value,
            (pair[1].at - pair[0].at).max(0.0),
            pair[0].shape,
            pair[0].curve,
        ]);
    }
    let mut inputs: Vec<Value> = [
        1.0,
        1.0,
        0.0,
        1.0,
        0.0,
        first,
        segments.len() as f64,
        -99.0,
        -99.0,
    ]
    .iter()
    .map(|v| json!({"const": v}))
    .collect();
    for segment in segments {
        inputs.extend(segment.iter().map(|v| json!({"const": v})));
    }
    inputs
}

/// **A span reversed**: the list read from its last frame to its first by
/// the application's reader, which fills the stream in the order it is
/// played (`TakeRead::Backwards`), and written as it comes. Nothing holds
/// the span: the reading is a ring ahead of the render, as a play's is.
pub fn reverse(list: &List, out: &Output) -> Step {
    let mut def = Def::new();
    let channels: Vec<usize> = (0..list.channels)
        .map(|c| def.list_channel(LIST, c))
        .collect();
    let def = def.finish("ae.reverse", &channels);
    render(
        Vec::new(),
        vec![fed(LIST, list, true)],
        def,
        list.frames(),
        list.rate,
        list.channels,
        out,
    )
}

/// **A list mixed into a span of another**: `onto`, the frames the mix
/// lands on, plus `added` from its first frame, as long as `onto`.
pub fn mix_lists(onto: &List, added: &List, out: &Output) -> Step {
    let mut def = Def::new();
    let channels: Vec<usize> = (0..onto.channels)
        .map(|c| {
            let a = def.list_channel(LIST, c);
            let b = def.list_channel(OTHER, c);
            def.binary("Add", a, b)
        })
        .collect();
    let def = def.finish("ae.mix", &channels);
    render(
        Vec::new(),
        vec![fed(LIST, onto, false), fed(OTHER, added, false)],
        def,
        onto.frames(),
        onto.rate,
        onto.channels,
        out,
    )
}

/// **What an edit made of some channels, over the others**: channel
/// `chosen[i]` is channel `i` of `made`, and every other what `over` holds
/// there. `frames` long, which is as long as `made`; past the end of `over`
/// the others are silent.
pub fn over_channels(over: &List, chosen: &[u32], made: &List, frames: u64, out: &Output) -> Step {
    let mut def = Def::new();
    let reads = !over.parts.is_empty();
    // each channel of a list has one reader, so a silent one is made of a
    // channel already read
    let put: Vec<usize> = (0..chosen.len())
        .map(|i| def.list_channel(OTHER, i as u32))
        .collect();
    let channels: Vec<usize> = (0..over.channels)
        .map(|c| match chosen.iter().position(|k| *k == c) {
            Some(i) => put[i],
            None if reads => def.list_channel(LIST, c),
            // nothing is under a block put past the end
            None => def.scaled(put[0], 0.0),
        })
        .collect();
    let def = def.finish("ae.channels", &channels);
    let under = reads.then(|| fed(LIST, over, false));
    render(
        Vec::new(),
        under.into_iter().chain([fed(OTHER, made, false)]).collect(),
        def,
        frames,
        over.rate,
        over.channels,
        out,
    )
}

/// **A block of samples mixed into a span of a list**: the block,
/// interleaved at the list's width and rate, added to `onto` from its first
/// frame. The render is as long as `onto`.
pub fn mix_block(onto: &List, samples: &[f32], out: &Output) -> Step {
    let mut def = Def::new();
    let channels: Vec<usize> = (0..onto.channels)
        .map(|c| {
            let a = def.list_channel(LIST, c);
            let b = def.block_channel(BLOCK, c, 1.0, 0.0);
            def.binary("Add", a, b)
        })
        .collect();
    let def = def.finish("ae.mix_block", &channels);
    render(
        block(BLOCK, onto.channels, samples),
        vec![fed(LIST, onto, false)],
        def,
        onto.frames(),
        onto.rate,
        onto.channels,
        out,
    )
}

/// **A list taken to another width through `matrix`**: each output channel
/// the sum of the list's channels at their gains, what a paste that mixes a
/// block to the take's width writes. As long as the list, `matrix.outputs()`
/// wide.
pub fn convert(list: &List, matrix: &ChannelMatrix, out: &Output) -> Step {
    let mut def = Def::new();
    let read: Vec<usize> = (0..list.channels)
        .map(|c| def.list_channel(LIST, c))
        .collect();
    let channels: Vec<usize> = (0..matrix.outputs())
        .map(|o| {
            let mut sum: Option<usize> = None;
            for (i, &ugen) in read.iter().enumerate().take(matrix.inputs()) {
                let gain = matrix.gain(o, i);
                if gain == 0.0 {
                    continue;
                }
                let term = if gain == 1.0 {
                    ugen
                } else {
                    def.scaled(ugen, gain)
                };
                sum = Some(match sum {
                    Some(a) => def.binary("Add", a, term),
                    None => term,
                });
            }
            // an output no input reaches is silence: any channel at zero
            sum.unwrap_or_else(|| def.scaled(read[0], 0.0))
        })
        .collect();
    let def = def.finish("ae.convert", &channels);
    render(
        Vec::new(),
        vec![fed(LIST, list, false)],
        def,
        list.frames(),
        list.rate,
        matrix.outputs() as u32,
        out,
    )
}

/// **An edit of a region of a spectrum**, as `/buffer_spectral` takes it: a
/// stretch of the file it reads, in frames, by a band in hertz.
pub struct Spectral<'a> {
    pub edit: &'a str,
    pub start: u64,
    pub frames: u64,
    pub band: (f64, f64),
    pub db: f64,
    pub window: usize,
    pub mask: Option<&'a clausters_document::selection::Mask>,
}

/// **A region of the spectrum of file `path` edited**, `list` consolidated:
/// the file read into a buffer whole, the region edited in it, and the
/// `written` frames of it (the first and how many) played out.
pub fn spectral(
    path: &str,
    list: &List,
    over: &Spectral,
    (skip, frames): (u64, u64),
    out: &Output,
) -> Step {
    let mut edit = vec![
        OscType::Int(BLOCK),
        OscType::String(over.edit.into()),
        count_arg(over.start),
        count_arg(over.frames),
        OscType::Double(over.band.0),
        OscType::Double(over.band.1),
        OscType::Float(over.db as f32),
        OscType::Int(over.window as i32),
    ];
    if let Some(mask) = over.mask {
        edit.extend([
            OscType::Int(mask.cols as i32),
            OscType::Int(mask.rows as i32),
            OscType::Blob(mask.bits.clone()),
        ]);
    }
    let mut def = Def::new();
    let read: Vec<usize> = (0..list.channels)
        .map(|c| def.block_channel(BLOCK, c, 1.0, skip as f64))
        .collect();
    let def = def.finish("ae.spectral", &read);
    render(
        vec![
            msg(
                "/buffer_allocRead",
                vec![OscType::Int(BLOCK), OscType::String(path.into())],
            ),
            msg("/buffer_spectral", edit),
        ],
        Vec::new(),
        def,
        frames,
        list.rate,
        list.channels,
        out,
    )
}

/// **A block of samples, as a file**: what a paste of a block the host
/// carried is, at the block's own rate and width.
pub fn block_file(samples: &[f32], channels: u32, rate: f64, out: &Output) -> Step {
    let frames = (samples.len() / channels.max(1) as usize) as u64;
    let mut def = Def::new();
    let read: Vec<usize> = (0..channels)
        .map(|c| def.block_channel(BLOCK, c, 1.0, 0.0))
        .collect();
    let def = def.finish("ae.block", &read);
    render(
        block(BLOCK, channels, samples),
        Vec::new(),
        def,
        frames,
        rate,
        channels,
        out,
    )
}

/// **A pencil stroke over a span of a list**: channel `drawn` is the values
/// drawn, the others what the list holds there. As long as the stroke.
pub fn stroke(over: &List, drawn: u32, values: &[f32], out: &Output) -> Step {
    let mut def = Def::new();
    let channels: Vec<usize> = (0..over.channels)
        .map(|c| {
            if c == drawn {
                def.block_channel(BLOCK, 0, 1.0, 0.0)
            } else {
                def.list_channel(LIST, c)
            }
        })
        .collect();
    let def = def.finish("ae.stroke", &channels);
    render(
        block(BLOCK, 1, values),
        vec![fed(LIST, over, false)],
        def,
        values.len() as u64,
        over.rate,
        over.channels,
        out,
    )
}

/// **A list written into a file as it plays**: a consolidation, what a save
/// writes. Its peaks are written when `out` names where.
pub fn consolidate(list: &List, out: &Output) -> Step {
    // **An empty list is a file of no frames**: a header, and nothing read.
    if list.parts.is_empty() {
        let def = json!({"name": "ae.consolidate", "ugens": []});
        return render(
            Vec::new(),
            Vec::new(),
            def,
            0,
            list.rate,
            list.channels,
            out,
        );
    }
    let mut def = Def::new();
    let channels: Vec<usize> = (0..list.channels)
        .map(|c| def.list_channel(LIST, c))
        .collect();
    let def = def.finish("ae.consolidate", &channels);
    render(
        Vec::new(),
        vec![fed(LIST, list, false)],
        def,
        list.frames(),
        list.rate,
        list.channels,
        out,
    )
}

/// **A file a part cannot read in place, decoded into `out`**: the file
/// streamed a run at a time, as an offline render reads a stream, and
/// written with its peaks, so an hour of a compressed file never sits in
/// memory. `frames` is its length as its header says.
pub fn decode(path: &str, channels: u32, frames: u64, rate: f64, out: &Output) -> Step {
    let mut def = Def::new();
    let read: Vec<usize> = (0..channels)
        .map(|c| def.push(json!({"kind": "DiskIn", "inputs": [{"const": c as f64}], "path": path})))
        .collect();
    let def = def.finish("ae.decode", &read);
    render(
        Vec::new(),
        Vec::new(),
        def,
        frames.max(1),
        rate,
        channels,
        out,
    )
}

/// **A file of silence**: what a new file is before anything is put in it.
pub fn silence(frames: u64, channels: u32, rate: f64, out: &Output) -> Step {
    let ugens: Vec<Value> = (0..channels)
        .map(|bus| json!({"kind": "Out", "inputs": [{"const": bus as f64}, {"const": 0.0}]}))
        .collect();
    let def = json!({"name": "ae.silence", "ugens": ugens});
    render(
        Vec::new(),
        Vec::new(),
        def,
        frames.max(1),
        rate,
        channels,
        out,
    )
}
