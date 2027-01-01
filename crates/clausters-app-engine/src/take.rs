//! **The application reads its takes**: a take's parts over files, rendered
//! into the rings of the engine's fed streams as the readers ask.
//!
//! The take is the application's, as the editor holds it (a [`FileList`]: its
//! tree of parts, each a file's span with its fades and its channel map, and
//! the files they read, shared with the editor), and so is its reading: the engine plays frames it is handed through a fed
//! stream (`clausters::dsp::fed`) and knows nothing of parts or files. What
//! a part *is* when read is the core's, the one every reader of a list binds:
//! [`PartSpan::read_with`] composes a frame from its source through the
//! part's map, rate and fades, and [`Reader`] reads a span of a PCM file.
//!
//! A multitrack's track is read the same way, from its regions rather than
//! from parts back to back ([`PlacedRead`]): each region is a window onto
//! its source placed on the track, read through the core's
//! [`RegionSpan::read_with`], and the regions that cross a frame are summed.
//! What a reading thread renders is either ([`TakeRead`]).
//!
//! [`TakeFeed`] is one take's reading: a fed stream per channel of the take,
//! each mono, and one thread of the application serving all of them. A
//! request is a frame and an epoch from that channel's reader, and the
//! thread renders from there, reading the transport's loop straight
//! through, and publishes the epoch once the first frames are in -- the
//! protocol `clausters::dsp::fed` states. [`TakeFeed::set`] puts a new list
//! in place after an edit, and every reader fades into it from where it is.
//! With nothing to render the thread opens the files a play from there would
//! read first (`TakeRead::ahead`), so the play does not wait for them.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

use clausters_apps::takes::HeardGain;
use clausters_core::platform::threads::Spawned;

use clausters::dsp::ListWrap;
use clausters::dsp::fed::{FED_RING_SAMPLES, Fed, Feeder, ReadAhead, feed};
use clausters_core::dsp::resample::Interpolator;
use clausters_core::dsp::stretch::grains::{self, Grains};
use clausters_core::dsp::stretch::vocoder::{Input, Stretched};
use clausters_core::dsp::stretch::{RealTimeStretch, Stretch, Tier};
use clausters_core::formats::pcm::{Layout, Reader};
use clausters_core::takes::regions::{RegionCut, RegionSpan};
use clausters_core::takes::segments::{Cut, FadeShape, PartSpan, rate_between};
use clausters_document::clipboard::SegmentPart;
use clausters_document::file::Part;
use clausters_document::multitrack::nodes::values_over;
use clausters_document::parts::tree::Node;
use clausters_document::parts::{FileList, TakeFile, Tree, contributed};
use clausters_document::{Lifetime, Range, SourceId, SourceRef};

/// The frames rendered in one turn for a channel.
const CHUNK: usize = 4096;

/// The first turn after a refill renders this few, so the frames the reader
/// is waiting for arrive as soon as one short read allows.
const FIRST_CHUNK: usize = 256;

/// How long the thread sleeps with nothing to do, as a safety net: a
/// request, a list put in place and a reader's ring fallen to half wake it
/// (`clausters::dsp::stream`), so a take that is not playing costs no turn of
/// a core five hundred times a second.
const PARK: Duration = Duration::from_millis(100);

/// How many files the thread keeps open.
const OPEN_FILES: usize = 8;

/// **A take as it is read**: its parts, shared with the take the editor
/// holds ([`Tree`]), and the layout of each file they name.
///
/// A part is found where it is read by descending the tree from the frame
/// asked, so making one costs the files the take names and reading from any
/// frame costs the tree's height: an edit of a take of thousands of parts
/// hands the reader a new tree and nothing is placed again. At the list's
/// own rate a node fills the frames the tree counts; at another each part
/// fills its span at the ratio of the two ([`contributed`]), and what a node
/// fills is counted once, the first time it is read, and kept by the node's
/// identity ([`Counts`]) -- so a take read at another rate is not counted
/// again by every edit either.
#[derive(Debug)]
pub struct ReadList {
    tree: Tree,
    files: Arc<BTreeMap<SourceId, TakeFile>>,
    layouts: HashMap<SourceId, Arc<Layout>>,
    rate: f64,
    list_rate: f64,
    channels: usize,
    counts: Arc<Counts>,
    /// **A gain over the whole take, heard as it is read** ([`Self::heard_through`]).
    gain: Option<HeardGain>,
}

/// **What each node of a take fills at a rate other than its list's**, by
/// the node's identity: kept by whoever reads one take after another (the
/// engine an application holds), since the nodes an edit did not make are
/// the ones the take before it had. A node's identity is never reused.
#[derive(Debug, Default)]
pub struct Counts {
    filled: Mutex<HashMap<u64, u64>>,
}

/// Nodes whose count is kept at most; past it they are counted again.
const COUNTS_HELD: usize = 1 << 20;

impl ReadList {
    /// The list `parts` make, `channels` wide at `rate`, each file's header
    /// read once through `headers` (a file a later list names again is not
    /// opened again). A file that cannot be read is a refusal naming it.
    pub fn of(
        parts: &[SegmentPart],
        channels: usize,
        rate: f64,
        headers: &mut Headers,
    ) -> Result<ReadList, String> {
        let mut files: BTreeMap<SourceId, TakeFile> = BTreeMap::new();
        let mut ids: HashMap<&str, SourceId> = HashMap::new();
        let counted = parts.iter().map(|part| {
            let next = SourceId(ids.len() as u64);
            let id = *ids.entry(part.path.as_str()).or_insert(next);
            files.entry(id).or_insert_with(|| TakeFile {
                path: part.path.as_str().into(),
                peaks: None,
                channels: part.source_channels,
                frames: part.source_frames,
                rate: part.source_rate,
                version: 0,
            });
            let read = Part {
                source: SourceRef {
                    source: id,
                    lifetime: Lifetime::Temporary,
                    generation: 0,
                    range: Some(Range {
                        start: part.start,
                        end: part.start + part.frames,
                    }),
                },
                fade_in: part.fade_in,
                fade_out: part.fade_out,
                fade_in_shape: part.fade_in_shape,
                fade_out_shape: part.fade_out_shape,
                channels: part.channels.clone(),
            };
            // a segment part's frames are the list's already
            (read, part.frames)
        });
        let tree = Tree::from_counted(counted.collect::<Vec<_>>());
        let list = FileList {
            channels: channels as u32,
            rate,
            tree,
            files: Arc::new(files),
        };
        ReadList::over(&list, rate, headers, &Arc::default())
    }

    /// **`list` read at `rate`**, each file's header read once through
    /// `headers`, what its nodes fill at `rate` kept in `counts`.
    pub fn over(
        list: &FileList,
        rate: f64,
        headers: &mut Headers,
        counts: &Arc<Counts>,
    ) -> Result<ReadList, String> {
        let mut layouts = HashMap::new();
        for (id, file) in list.files.iter() {
            layouts.insert(*id, headers.layout(&file.path)?);
        }
        Ok(ReadList {
            tree: list.tree.clone(),
            files: Arc::clone(&list.files),
            layouts,
            rate,
            list_rate: list.rate,
            channels: list.channels.max(1) as usize,
            counts: Arc::clone(counts),
            gain: None,
        })
    }

    /// **The take read through the gain curve `gain`**, whose points are in
    /// seconds of the take: each sample times what the curve says there, as
    /// a render of the curve writes it, with nothing written; the channels it
    /// is not heard on are as they are.
    #[must_use]
    pub fn heard_through(mut self, gain: Option<HeardGain>) -> ReadList {
        self.gain = gain.filter(|gain| !gain.points.is_empty());
        self
    }

    /// How many frames the take comes to, at the rate it is read.
    pub fn frames(&self) -> u64 {
        self.tree.root().map_or(0, |root| self.filled(root))
    }

    /// How many channels it is.
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// **The frames `node` fills at the rate it is read**: the tree's own
    /// count at the list's rate, and at another each part's span at the
    /// ratio, summed and kept.
    fn filled(&self, node: &Node) -> u64 {
        if self.rate == self.list_rate {
            return node.frames();
        }
        if let Some(n) = self
            .counts
            .filled
            .lock()
            .ok()
            .and_then(|f| f.get(&node.id()).copied())
        {
            return n;
        }
        let n = match (node.part(), node.children()) {
            (Some(part), _) => {
                let span = part.source.range.map_or(0, |r| r.len());
                let from = self
                    .files
                    .get(&part.source.source)
                    .map_or(self.rate, |f| f.rate);
                contributed(span, from, self.rate)
            }
            (None, Some((l, r))) => self.filled(l) + self.filled(r),
            (None, None) => 0,
        };
        if let Ok(mut filled) = self.counts.filled.lock() {
            if filled.len() >= COUNTS_HELD {
                filled.clear();
            }
            filled.insert(node.id(), n);
        }
        n
    }

    /// **The parts frames `a..b` cross**, each with where it starts and how
    /// many frames it fills at the rate it is read.
    fn crossing<'a>(
        &self,
        node: &'a Node,
        start: u64,
        (a, b): (u64, u64),
        out: &mut Vec<(u64, u64, &'a Part)>,
    ) {
        let end = start + self.filled(node);
        if end <= a || start >= b {
            return;
        }
        match (node.part(), node.children()) {
            (Some(part), _) => out.push((start, end - start, part)),
            (None, Some((l, r))) => {
                let mid = start + self.filled(l);
                self.crossing(l, start, (a, b), out);
                self.crossing(r, mid, (a, b), out);
            }
            (None, None) => {}
        }
    }

    /// One part where it is read: its span over its file, and the file's
    /// layout.
    fn placed(&self, start: u64, frames: u64, part: &Part) -> Option<(PartSpan, &Arc<Layout>)> {
        let id = part.source.source;
        let (file, layout) = (self.files.get(&id)?, self.layouts.get(&id)?);
        let range = part.source.range?;
        let map = clausters_core::takes::segments::channel_map(
            part.channels.as_deref(),
            file.channels as usize,
            self.channels,
        );
        let cut = Cut {
            src_start: range.start as usize,
            frames: frames as usize,
            fade_in: part.fade_in as usize,
            fade_out: part.fade_out as usize,
            fade_in_shape: FadeShape {
                shape: part.fade_in_shape.shape,
                curve: part.fade_in_shape.curve as f32,
            },
            fade_out_shape: FadeShape {
                shape: part.fade_out_shape.shape,
                curve: part.fade_out_shape.curve as f32,
            },
            map,
        };
        let ratio = rate_between(file.rate, self.rate).unwrap_or(1.0);
        let span = PartSpan::new(cut, layout.frames as usize, ratio, start as usize);
        Some((span, layout))
    }

    /// Adds the files frames `a..b` are read from to `out`, in order.
    fn reads(&self, a: u64, b: u64, out: &mut Vec<Arc<Layout>>) {
        let mut parts = Vec::new();
        if let Some(root) = self.tree.root() {
            self.crossing(root, 0, (a, b), &mut parts);
        }
        let of = |part: &Part| self.layouts.get(&part.source.source).cloned();
        out.extend(parts.into_iter().filter_map(|(_, _, part)| of(part)));
    }

    /// Renders `n` frames of channel `channel` from `at` into `out`; a span
    /// past the end, or of a file that does not read, is silence.
    fn render(&self, at: u64, n: usize, channel: usize, out: &mut Vec<f32>, files: &mut Files) {
        out.clear();
        out.resize(n, 0.0);
        let Some(root) = self.tree.root() else {
            return;
        };
        let mut parts = Vec::new();
        self.crossing(root, 0, (at, at + n as u64), &mut parts);
        let at = at as usize;
        for (start, frames, part) in parts {
            let Some((part, layout)) = self.placed(start, frames, part) else {
                continue;
            };
            let from = part.start().max(at);
            let k = from - at;
            let inner = from - part.start();
            let len = (part.end() - from).min(n - k);
            let (first, end) = part.source_span(inner, inner + len);
            let width = layout.channels.max(1);
            let span = files.read(layout, first as u64, end - first);
            for (j, cell) in out[k..k + len].iter_mut().enumerate() {
                *cell = part.read_with(inner + j, channel, |f, sc| {
                    f.checked_sub(first)
                        .and_then(|f| span.get(f * width + sc))
                        .copied()
                        .unwrap_or(0.0)
                });
            }
        }
        let on = |gain: &&HeardGain| {
            let on = gain.channels.as_ref();
            on.is_none_or(|on| on.contains(&(channel as u32)))
        };
        if let Some(gain) = self.gain.as_ref().filter(on) {
            let (from, step) = (at as f64 / self.rate, 1.0 / self.rate);
            values_over(&gain.points, from, step, n, |k, gain| out[k] *= gain as f32);
        }
    }
}

/// **What a region reads**, as its reader holds it: a file's layout, or a
/// join's parts read as a take of their own.
#[derive(Debug)]
enum Source {
    File(Arc<Layout>),
    Parts(ReadList),
}

/// **A multitrack's track as it is read**: its regions, each a window onto
/// a source placed on the track's frames, and what each source is.
///
/// A frame is the sum of the regions that cross it. They are kept by where
/// they start, with the longest one's length, so the regions that cross a
/// span are found by two searches and read one by one: a track of
/// thousands of regions costs, per turn, the regions under the span.
#[derive(Debug)]
pub struct PlacedRead {
    regions: Vec<RegionSpan>,
    sources: Vec<Arc<Source>>,
    /// Per region, how it is stretched when its pitch is not its speed.
    stretched: Vec<Option<Stretching>>,
    longest: u64,
    channels: usize,
    frames: u64,
}

/// **A region read at a pitch that is not its speed**, by the tier its
/// track is read with: its grains and the slides planned for them, when
/// the multitrack reads real time in grains, or the vocoder, started where
/// it is first read and run on as it is read.
struct Stretching {
    tier: Tier,
    grains: Grains,
    stretch: Stretch,
    /// How many channels its source is, and its rate.
    width: usize,
    source_rate: f64,
    /// The slides of each block of grains planned so far.
    plans: Mutex<HashMap<i64, Arc<[i32]>>>,
    offline: Mutex<Option<Stretched>>,
}

impl std::fmt::Debug for Stretching {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Stretching")
            .field("tier", &self.tier)
            .field("wsola", &self.grains)
            .finish_non_exhaustive()
    }
}

impl Stretching {
    /// How `region` is read in `tier`, its source `width` channels at
    /// `source_rate`; `None` for one read as a tape.
    fn of(region: &RegionSpan, tier: Tier, width: usize, source_rate: f64) -> Option<Self> {
        let (grains, stretch) = region.grains().zip(region.cut().stretch)?;
        Some(Stretching {
            tier,
            grains,
            stretch,
            width,
            source_rate,
            plans: Mutex::default(),
            offline: Mutex::default(),
        })
    }
}

/// Blocks of slides kept per region at most; past it they are planned again.
const PLANS_HELD: usize = 256;

impl PlacedRead {
    /// **`list` read as a track `channels` wide**, each file's header read
    /// once through `headers`, a join's parts read at the join's own rate
    /// (each region's step counts the source's rate). A file that cannot be
    /// read is a refusal naming it; a region whose source the list does not
    /// hold is silent.
    pub fn over(
        list: &clausters_document::multitrack::read::PlacedList,
        channels: usize,
        headers: &mut Headers,
        counts: &Arc<Counts>,
    ) -> Result<PlacedRead, String> {
        use clausters_document::multitrack::read::PlacedSource;
        let mut read: HashMap<SourceId, (Arc<Source>, usize, usize, f64)> = HashMap::new();
        for (id, source) in list.sources.iter() {
            let (source, frames, width, rate) = match source {
                PlacedSource::File(file) => {
                    let layout = headers.layout(&file.path)?;
                    let frames = layout.frames as usize;
                    let (width, rate) = (layout.channels, layout.sample_rate);
                    (Source::File(layout), frames, width, rate)
                }
                PlacedSource::Parts(parts) => {
                    let rate = parts.rate;
                    let parts = ReadList::over(parts, parts.rate, headers, counts)?;
                    let frames = parts.frames() as usize;
                    let width = parts.channels();
                    (Source::Parts(parts), frames, width, rate)
                }
            };
            read.insert(*id, (Arc::new(source), frames, width.max(1), rate));
        }
        let mut regions = Vec::new();
        let mut sources = Vec::new();
        let mut stretched = Vec::new();
        for placed in list.regions.iter() {
            let Some((source, frames, width, rate)) = read.get(&placed.source) else {
                continue;
            };
            let span = RegionSpan::new(placed.cut.clone(), *frames);
            if span.end() > span.first() {
                stretched.push(Stretching::of(&span, list.tier, *width, *rate));
                regions.push(span);
                sources.push(Arc::clone(source));
            }
        }
        let mut order: Vec<usize> = (0..regions.len()).collect();
        order.sort_by_key(|&i| regions[i].first());
        let regions: Vec<RegionSpan> = order.iter().map(|&i| regions[i].clone()).collect();
        let sources: Vec<Arc<Source>> = order.iter().map(|&i| Arc::clone(&sources[i])).collect();
        let mut stretched: Vec<Option<Stretching>> = stretched;
        let stretched: Vec<Option<Stretching>> =
            order.iter().map(|&i| stretched[i].take()).collect();
        let longest = regions
            .iter()
            .map(|r| r.end() - r.first())
            .max()
            .unwrap_or(0);
        Ok(PlacedRead {
            regions,
            sources,
            stretched,
            longest,
            channels: channels.max(1),
            frames: list.frames,
        })
    }

    /// **A take heard `speed` times as fast, at its own pitch**, read at
    /// `rate`: one region over the whole of it, in the algorithm a
    /// multitrack reads real time with. The take is read at the rate of its
    /// own list, which the region's step crosses to `rate`.
    pub fn at_speed(take: ReadList, speed: f64, rate: f64) -> PlacedRead {
        let (channels, frames) = (take.channels(), take.frames());
        let own = rate_between(take.rate, rate).unwrap_or(1.0);
        let cut = RegionCut {
            at: 0.0,
            span: frames as f64 / (own * speed),
            start: 0.0,
            step: own * speed,
            looping: false,
            fade_in: 0.0,
            fade_out: 0.0,
            fade_in_shape: FadeShape::default(),
            fade_out_shape: FadeShape::default(),
            map: RegionCut::implicit_map(channels, channels),
            mix: None,
            gain: None,
            level: 1.0,
            stretch: Some(Stretch {
                pitch: own,
                formants: false,
                real_time: RealTimeStretch::default(),
                rate,
            }),
        };
        let source_rate = take.rate;
        let region = RegionSpan::new(cut, frames as usize);
        let stretched = Stretching::of(&region, Tier::RealTime, channels, source_rate);
        PlacedRead {
            longest: region.end() - region.first(),
            frames: region.end(),
            channels,
            stretched: vec![stretched],
            sources: vec![Arc::new(Source::Parts(take))],
            regions: vec![region],
        }
    }

    /// How many frames the track comes to.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// How many channels it is.
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// **Frames `at..at + n` of channel `channel`**, read now on the
    /// caller's thread: what a measure or a test reads of a track.
    pub fn read(&self, at: u64, n: usize, channel: usize) -> Vec<f32> {
        let mut files = Files {
            open: Vec::new(),
            span: Vec::new(),
        };
        let mut out = Vec::new();
        self.render(at, n, channel, &mut out, &mut files);
        out
    }

    /// The regions that cross frames `a..b`, by index.
    fn crossing(&self, a: u64, b: u64) -> impl Iterator<Item = usize> + '_ {
        let low = a.saturating_sub(self.longest);
        let from = self.regions.partition_point(|r| r.first() < low);
        let to = self.regions.partition_point(|r| r.first() < b);
        (from..to).filter(move |&i| self.regions[i].end() > a)
    }

    /// Adds the files frames `a..b` are read from to `out`, in order.
    fn reads(&self, a: u64, b: u64, out: &mut Vec<Arc<Layout>>) {
        for i in self.crossing(a, b) {
            let region = &self.regions[i];
            match &*self.sources[i] {
                Source::File(layout) => out.push(Arc::clone(layout)),
                Source::Parts(list) => {
                    let (lo, hi) = (region.first().max(a), region.end().min(b));
                    let (s0, s1) = region.source_span(lo, region.run_end(lo, hi));
                    list.reads(s0 as u64, s1 as u64, out);
                }
            }
        }
    }

    /// **Renders `n` frames of channel `channel` from `at` into `out`**:
    /// every region that crosses them, summed; silence where none does.
    fn render(&self, at: u64, n: usize, channel: usize, out: &mut Vec<f32>, files: &mut Files) {
        out.clear();
        out.resize(n, 0.0);
        let end = at + n as u64;
        // each source channel the region reads for this one, its frames and
        // the first frame of the source, where a loop's last frame reads
        // towards it
        let mut fetched: Vec<(usize, Vec<f32>, f32)> = Vec::new();
        for i in self.crossing(at, end) {
            let region = &self.regions[i];
            let reads = region.cut().reads(channel);
            if reads.is_empty() {
                continue;
            }
            if let Some(stretching) = &self.stretched[i] {
                let (lo, hi) = (region.first().max(at), region.end().min(end));
                if hi > lo {
                    let part = &mut out[(lo - at) as usize..(hi - at) as usize];
                    let grains = stretching.tier == Tier::RealTime
                        && stretching.stretch.real_time == RealTimeStretch::Wsola;
                    if grains {
                        self.grained(i, stretching, lo, channel, &reads, part, files)
                    } else {
                        self.vocoded(i, stretching, lo, channel, &reads, part, files)
                    }
                }
                continue;
            }
            fetched.resize_with(reads.len(), Default::default);
            let (lo, hi) = (region.first().max(at), region.end().min(end));
            let mut k = lo;
            while k < hi {
                let run = region.run_end(k, hi);
                let (s0, s1) = region.source_span(k, run);
                let wraps = region.cut().looping && s1 >= region.src_frames() && s0 > 0;
                for (slot, &src_ch) in fetched.iter_mut().zip(&reads) {
                    slot.0 = src_ch;
                    slot.2 = if wraps {
                        self.fetch(i, src_ch, 0, 1, &mut slot.1, files);
                        slot.1.first().copied().unwrap_or(0.0)
                    } else {
                        0.0
                    };
                    self.fetch(i, src_ch, s0, s1, &mut slot.1, files);
                }
                for j in k..run {
                    out[(j - at) as usize] += region.read_with(j, channel, |f, sc| {
                        let Some((_, frames, head)) = fetched.iter().find(|s| s.0 == sc) else {
                            return 0.0;
                        };
                        if f >= s0 && f < s1 {
                            frames.get(f - s0).copied().unwrap_or(0.0)
                        } else if f == 0 {
                            *head
                        } else {
                            0.0
                        }
                    });
                }
                k = run;
            }
        }
    }

    /// **Region `i` read in grains** onto `out`, frames of the track from
    /// `lo`, channel `channel`, from the source channels `reads`: the
    /// grains over them, at the slides planned for their blocks.
    #[allow(clippy::too_many_arguments)] // the render's own state, passed down
    fn grained(
        &self,
        i: usize,
        stretching: &Stretching,
        lo: u64,
        channel: usize,
        reads: &[usize],
        out: &mut [f32],
        files: &mut Files,
    ) {
        let region = &self.regions[i];
        let grains = &stretching.grains;
        let hop = grains.hop() as f64;
        let hi = lo + out.len() as u64;
        let g0 = (region.inner(lo) / hop).floor() as i64 - 1;
        let g1 = (region.inner(hi - 1) / hop).floor() as i64;
        let mut blocks: HashMap<i64, Arc<[i32]>> = HashMap::new();
        for b in Grains::block(g0)..=Grains::block(g1) {
            blocks.insert(b, self.plan(i, stretching, b, files));
        }
        let slide = |g: i64| {
            let b = Grains::block(g);
            blocks
                .get(&b)
                .and_then(|plan| plan.get((g - b * grains::BLOCK) as usize).copied())
                .unwrap_or(0)
        };
        // every source frame the grains over the run read
        let (mut s0, mut s1) = (i64::MAX, i64::MIN);
        for g in g0..=g1 {
            let (a, b) = grains.reads(g, slide(g), 0.0, 2.0 * hop);
            s0 = s0.min(a);
            s1 = s1.max(b);
        }
        let mut fetched: Vec<(usize, Vec<f32>)> = Vec::with_capacity(reads.len());
        for &sc in reads {
            let mut span = Vec::new();
            self.unwrapped(i, sc, s0, s1, &mut span, files);
            fetched.push((sc, span));
        }
        let at = |span: &[f32], pos: f64| -> f32 {
            let x = pos - s0 as f64;
            if x < 0.0 {
                return 0.0;
            }
            let f = x as usize;
            let frac = x - f as f64;
            let a = span.get(f).copied().unwrap_or(0.0);
            if frac == 0.0 {
                return a;
            }
            let b = span.get(f + 1).copied().unwrap_or(0.0);
            Interpolator::played(a, b, frac)
        };
        for (j, o) in out.iter_mut().enumerate() {
            let k = lo + j as u64;
            *o += region.mixed(k, channel, |sc| {
                let Some((_, span)) = fetched.iter().find(|f| f.0 == sc) else {
                    return 0.0;
                };
                region.grained(grains, k, slide, |pos| at(span, pos))
            });
        }
    }

    /// **The slides of block `b` of region `i`'s grains**, planned over
    /// the sum of its source's channels the first time they are asked.
    fn plan(&self, i: usize, stretching: &Stretching, b: i64, files: &mut Files) -> Arc<[i32]> {
        if let Some(plan) = stretching.plans.lock().expect("plans").get(&b) {
            return Arc::clone(plan);
        }
        let (lo, hi) = stretching.grains.plan_reads(b);
        let mut guide = vec![0.0f32; (hi - lo).max(0) as usize];
        let mut span = Vec::new();
        for sc in 0..stretching.width {
            self.unwrapped(i, sc, lo, hi, &mut span, files);
            for (g, s) in guide.iter_mut().zip(&span) {
                *g += s;
            }
        }
        let plan: Arc<[i32]> = stretching
            .grains
            .plan(b, |f| {
                if f < lo {
                    0.0
                } else {
                    guide.get((f - lo) as usize).copied().unwrap_or(0.0)
                }
            })
            .into();
        let mut plans = stretching.plans.lock().expect("plans");
        if plans.len() >= PLANS_HELD {
            plans.clear();
        }
        plans.insert(b, Arc::clone(&plan));
        plan
    }

    /// **Region `i` read by the vocoder** onto `out`, frames of the track
    /// from `lo`, channel `channel`, from the source channels `reads`, in
    /// the settings of the region's tier: the region's vocoder run on from
    /// where it was first read, and started again where the reader went
    /// when it went back past what it holds or far ahead of it.
    #[allow(clippy::too_many_arguments)] // the render's own state, passed down
    fn vocoded(
        &self,
        i: usize,
        stretching: &Stretching,
        lo: u64,
        channel: usize,
        reads: &[usize],
        out: &mut [f32],
        files: &mut Files,
    ) {
        let region = &self.regions[i];
        let cut = region.cut();
        let mut input = SourceInput {
            read: self,
            region: i,
            files,
            start: cut.start.round() as i64,
            backwards: cut.step < 0.0,
            span: Vec::new(),
        };
        let mut held = stretching.offline.lock().expect("offline");
        let from = region.inner(lo);
        let made = || {
            Stretched::new(
                stretching.width,
                stretching.source_rate,
                cut.step,
                &stretching.stretch,
                stretching.tier,
                from,
            )
        };
        let mut each: Vec<(usize, Vec<f32>)> = Vec::with_capacity(reads.len());
        for &sc in reads {
            let mut z = vec![0.0f32; out.len()];
            let stretched = held.get_or_insert_with(made);
            if !stretched.read(from, sc, &mut input, &mut z) {
                let again = held.insert(made());
                again.read(from, sc, &mut input, &mut z);
            }
            each.push((sc, z));
        }
        for (j, o) in out.iter_mut().enumerate() {
            let k = lo + j as u64;
            *o += region.mixed(k, channel, |sc| {
                each.iter().find(|e| e.0 == sc).map_or(0.0, |(_, z)| z[j])
            });
        }
    }

    /// **Source frames `lo..hi` of region `i`'s source, channel `channel`,
    /// unwrapped**: a loop's frames past its end are its first again, and
    /// what is outside a source that does not loop is silence.
    fn unwrapped(
        &self,
        i: usize,
        channel: usize,
        lo: i64,
        hi: i64,
        into: &mut Vec<f32>,
        files: &mut Files,
    ) {
        into.clear();
        let region = &self.regions[i];
        let frames = region.src_frames() as i64;
        let looping = region.cut().looping && frames > 0;
        let mut piece = Vec::new();
        let mut a = lo;
        while a < hi {
            let (s, len) = if looping {
                let s = a.rem_euclid(frames);
                (s, (hi - a).min(frames - s))
            } else if a < 0 || a >= frames {
                let len = if a < 0 {
                    (hi.min(0) - a).max(1)
                } else {
                    hi - a
                };
                into.resize(into.len() + len as usize, 0.0);
                a += len;
                continue;
            } else {
                (a, hi.min(frames) - a)
            };
            self.fetch(
                i,
                channel,
                s as usize,
                (s + len) as usize,
                &mut piece,
                files,
            );
            piece.resize(len as usize, 0.0);
            into.extend_from_slice(&piece);
            a += len;
        }
    }

    /// **Source frames `s0..s1` of region `i`'s source, channel `channel`**,
    /// into `into`, one sample a frame; what does not read is silence.
    fn fetch(
        &self,
        i: usize,
        channel: usize,
        s0: usize,
        s1: usize,
        into: &mut Vec<f32>,
        files: &mut Files,
    ) {
        into.clear();
        if s1 <= s0 {
            return;
        }
        match &*self.sources[i] {
            Source::File(layout) => {
                let width = layout.channels.max(1);
                let span = files.read(layout, s0 as u64, s1 - s0);
                into.extend(
                    (0..s1 - s0).map(|f| span.get(f * width + channel).copied().unwrap_or(0.0)),
                );
            }
            Source::Parts(parts) => {
                let channel = channel.min(parts.channels().saturating_sub(1));
                parts.render(s0 as u64, s1 - s0, channel, into, files);
            }
        }
    }
}

/// **A region's source as the offline tier reads it**: from the frame its
/// zero reads, in the direction it reads, unwrapped.
struct SourceInput<'a> {
    read: &'a PlacedRead,
    region: usize,
    files: &'a mut Files,
    start: i64,
    backwards: bool,
    span: Vec<f32>,
}

impl Input for SourceInput<'_> {
    fn read(&mut self, channel: usize, first: i64, out: &mut [f32]) {
        let n = out.len() as i64;
        let lo = if self.backwards {
            self.start - first - n + 1
        } else {
            self.start + first
        };
        self.read
            .unwrapped(self.region, channel, lo, lo + n, &mut self.span, self.files);
        out.copy_from_slice(&self.span[..out.len()]);
        if self.backwards {
            out.reverse();
        }
    }

    fn extent(&self) -> Option<(i64, i64)> {
        let region = &self.read.regions[self.region];
        if region.cut().looping {
            return None;
        }
        let frames = region.src_frames() as i64;
        Some(if self.backwards {
            // input frame `f` reads source frame `start - f`
            (self.start - frames + 1, self.start + 1)
        } else {
            (-self.start, frames - self.start)
        })
    }
}

/// **What a reading thread renders**: a take's parts back to back, or a
/// track's regions placed on it.
#[derive(Debug, Clone)]
pub enum TakeRead {
    /// An audio editor's take.
    Parts(Arc<ReadList>),
    /// A multitrack's track.
    Placed(Arc<PlacedRead>),
    /// **A take read from its last frame to its first**: what a reverse
    /// renders, frame `at` of it being frame `frames - 1 - at` of the take.
    Backwards(Arc<ReadList>),
}

impl From<Arc<ReadList>> for TakeRead {
    fn from(list: Arc<ReadList>) -> Self {
        TakeRead::Parts(list)
    }
}

impl From<Arc<PlacedRead>> for TakeRead {
    fn from(list: Arc<PlacedRead>) -> Self {
        TakeRead::Placed(list)
    }
}

impl TakeRead {
    /// How many frames it comes to.
    pub fn frames(&self) -> u64 {
        match self {
            TakeRead::Parts(list) | TakeRead::Backwards(list) => list.frames(),
            TakeRead::Placed(list) => list.frames(),
        }
    }

    /// How many channels it is.
    pub fn channels(&self) -> usize {
        match self {
            TakeRead::Parts(list) | TakeRead::Backwards(list) => list.channels(),
            TakeRead::Placed(list) => list.channels(),
        }
    }

    /// **The files a play from frame `from` reads first**: the ones a ring's
    /// length from there crosses, each once and in the order they are come
    /// to, no more than the thread keeps open.
    fn ahead(&self, from: u64) -> VecDeque<Arc<Layout>> {
        let (from, ring) = (from.min(self.frames()), FED_RING_SAMPLES as u64);
        let to = (from + ring).min(self.frames());
        let mut found = Vec::new();
        match self {
            TakeRead::Parts(list) => list.reads(from, to, &mut found),
            TakeRead::Placed(list) => list.reads(from, to, &mut found),
            TakeRead::Backwards(list) => {
                let total = list.frames();
                list.reads(total - to, total - from, &mut found);
                found.reverse();
            }
        }
        let mut ahead: VecDeque<Arc<Layout>> = VecDeque::new();
        for layout in found {
            if ahead.len() == OPEN_FILES {
                break;
            }
            if !ahead.iter().any(|a| Arc::ptr_eq(a, &layout)) {
                ahead.push_back(layout);
            }
        }
        ahead
    }

    fn render(&self, at: u64, n: usize, channel: usize, out: &mut Vec<f32>, files: &mut Files) {
        match self {
            TakeRead::Parts(list) => list.render(at, n, channel, out, files),
            TakeRead::Placed(list) => list.render(at, n, channel, out, files),
            TakeRead::Backwards(list) => {
                // the same frames read forwards, then turned around
                let total = list.frames();
                let end = total.saturating_sub(at);
                let from = end.saturating_sub(n as u64);
                list.render(from, (end - from) as usize, channel, out, files);
                out.reverse();
            }
        }
    }
}

/// **The headers of the files a take names**, read once each version of a
/// file.
#[derive(Debug, Default)]
pub struct Headers {
    read: HashMap<String, (u64, Arc<Layout>)>,
}

impl Headers {
    /// **The layout of the file at `path` as it is now**, the same one while
    /// the file is the same: a take handed over again after the file was
    /// written anew has another, which is what its reader opens it again by.
    /// **A file gone is the one last read**, which a reader that has it open
    /// goes on reading, and which is silent in one that has not.
    pub fn layout(&mut self, path: &str) -> Result<Arc<Layout>, String> {
        let version = clausters_core::platform::files::version(path);
        if let Some((held, layout)) = self.read.get(path)
            && (*held == version || !clausters_core::platform::files::exists(path))
        {
            return Ok(Arc::clone(layout));
        }
        let layout = Arc::new(Layout::open(path)?);
        self.read
            .insert(path.to_string(), (version, Arc::clone(&layout)));
        Ok(layout)
    }
}

/// The files the reading thread has open, the most recently read first, and
/// the span last read.
struct Files {
    /// Each with the layout it was opened by, which tells the file from
    /// another put at its path since.
    open: Vec<(Arc<Layout>, Reader)>,
    span: Vec<f32>,
}

impl Files {
    /// **Opens the file `layout` describes**, or finds it open, and puts it
    /// first; whether it is open.
    fn open(&mut self, layout: &Arc<Layout>) -> bool {
        let found = (self.open.iter()).position(|(of, _)| Arc::ptr_eq(of, layout));
        let reader = match found {
            Some(i) => self.open.remove(i).1,
            None => match Reader::open(layout) {
                Ok(reader) => reader,
                Err(e) => {
                    tracing::warn!("take reader: {e}; the part is silent");
                    return false;
                }
            },
        };
        // one of the same path is of a file that is no longer there
        self.open.retain(|(of, _)| of.path != layout.path);
        self.open.insert(0, (Arc::clone(layout), reader));
        self.open.truncate(OPEN_FILES);
        true
    }

    /// Frames `first..first + frames` of the file `layout` describes,
    /// interleaved; none when it does not read, which plays as silence.
    fn read(&mut self, layout: &Arc<Layout>, first: u64, frames: usize) -> &[f32] {
        self.span.clear();
        let whole = layout.frames.saturating_sub(first).min(frames as u64);
        if self.open(layout)
            && let Some((_, reader)) = self.open.first_mut()
            && !matches!(reader.read(first, frames, &mut self.span), Ok(n) if n as u64 == whole)
        {
            self.read_anew(layout, first, frames);
        }
        &self.span
    }

    /// **The file opened again, where another took its place**: a page's
    /// handle on a file is no good once a save put another at its path, so
    /// what plays goes on over the one that is there, until the take is
    /// handed over again. Only one of the same shape; any other is silent.
    fn read_anew(&mut self, layout: &Arc<Layout>, first: u64, frames: usize) {
        self.span.clear();
        let Ok(now) = Layout::open(&layout.path) else {
            return;
        };
        let same = Layout {
            frames: layout.frames,
            ..now.clone()
        } == **layout;
        if !same {
            return;
        }
        if let Ok(mut reader) = Reader::open(&now)
            && reader.read(first, frames, &mut self.span).is_ok()
            && let Some(held) = self.open.first_mut()
        {
            held.1 = reader;
        } else {
            self.span.clear();
        }
    }
}

/// Where one channel's reader is being served.
#[derive(Default)]
struct Served {
    /// The next frame to render, once a request named one.
    next: Option<u64>,
    /// The transport's loop, read straight through.
    wrap: Option<ListWrap>,
    /// Whether the next render is a refill's first.
    first: bool,
}

/// **The list a reading thread takes next**, handed over with no lock: the
/// application's turn may be a page's main thread, which cannot wait on one
/// the reader holds. The newest list placed wins; the reader takes it once.
#[derive(Debug, Default)]
struct Handed(AtomicPtr<TakeRead>);

impl Handed {
    /// Places `list`, dropping one the reader had not taken yet.
    fn put(&self, list: Arc<TakeRead>) {
        let old = self
            .0
            .swap(Arc::into_raw(list).cast_mut(), Ordering::AcqRel);
        if !old.is_null() {
            // SAFETY: every pointer in the slot came from `Arc::into_raw`, and
            // the swap gave this one to no one else.
            drop(unsafe { Arc::from_raw(old) });
        }
    }

    /// The list placed since the last take, if one was.
    fn take(&self) -> Option<Arc<TakeRead>> {
        let new = self.0.swap(std::ptr::null_mut(), Ordering::AcqRel);
        // SAFETY: as in `put`: the swap made this pointer ours alone.
        (!new.is_null()).then(|| unsafe { Arc::from_raw(new) })
    }
}

impl Drop for Handed {
    fn drop(&mut self) {
        drop(self.take());
    }
}

/// **How far a take's reader has got**, for whoever drives an engine by
/// hand: a device gives the reader the time between its bursts, and a test
/// that processes block after block gives it none, so it waits for the
/// reader instead of the wall clock.
#[derive(Debug, Default)]
pub(crate) struct Pace {
    /// The turns the reader ended with nothing to do.
    rested: Mutex<u64>,
    turned: Condvar,
    /// The reader, as it says itself once it runs.
    thread: OnceLock<std::thread::Thread>,
    /// The reader returned, stopped or panicking: it fills nothing more.
    ended: AtomicBool,
    /// The frames every channel was given of a take read ahead.
    ahead: AtomicU64,
}

/// How long [`Pace::wait_filled`] waits for a reader that is running and
/// never ends a turn with nothing to do. A turn renders at most a ring's
/// room, so a live reader rests within milliseconds; one that has not in
/// this long is stuck, and a test driving the engine says so rather than
/// hanging the run.
const STUCK: Duration = Duration::from_secs(60);

impl Pace {
    /// **Whether a take read ahead holds `frames` of them**, or all there
    /// are, or as many as it ever will.
    pub(crate) fn holds(&self, frames: u64) -> bool {
        self.ahead.load(Ordering::Acquire) >= frames || self.ended.load(Ordering::Acquire)
    }

    /// The reader ended a turn with nothing to do.
    fn rest(&self) {
        *self.rested.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        self.turned.notify_all();
    }

    /// The reader returned. Taken under the lock, so a waiter that has just
    /// read `ended` as false is already in the condvar's wait when told.
    fn end(&self) {
        let _held = self.rested.lock().unwrap_or_else(|e| e.into_inner());
        self.ended.store(true, Ordering::Release);
        self.turned.notify_all();
    }

    /// **Waits until the reader has filled what it can**: until a turn that
    /// began after this call ended with nothing to do, which is every
    /// request seen, every list taken and every ring as full as a turn fills
    /// it. The turn ending as this is called may have begun before a request
    /// the engine just made, so the second one is waited for. Blocks, so it
    /// is never called on a page's main thread. A reader that has returned
    /// fills nothing more, so it is not waited for.
    ///
    /// # Panics
    ///
    /// If the reader is running and has not ended a turn with nothing to do
    /// in [`STUCK`]: it is stuck, and the caller would wait forever.
    pub(crate) fn wait_filled(&self) {
        let mut rested = self.rested.lock().unwrap_or_else(|e| e.into_inner());
        let goal = *rested + 2;
        let since = std::time::Instant::now();
        while *rested < goal && !self.ended.load(Ordering::Acquire) {
            assert!(
                since.elapsed() < STUCK,
                "a take's reader ran for {STUCK:?} without ending a turn with nothing to do"
            );
            if let Some(thread) = self.thread.get() {
                thread.unpark();
            }
            rested = self
                .turned
                .wait_timeout(rested, Duration::from_millis(1))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

/// **One take's reading**: a mono fed stream per channel, and the thread of
/// the application that renders the take into them.
pub struct TakeFeed {
    streams: Vec<Arc<Fed>>,
    placed: Arc<Handed>,
    pace: Arc<Pace>,
    stop: Arc<AtomicBool>,
    reader: Option<Spawned>,
    shared: Vec<Arc<clausters::dsp::fed::FeedShared>>,
}

impl TakeFeed {
    /// The reading of a take `channels` wide, rendering nothing until a list
    /// is [`set`](Self::set).
    pub fn start(channels: usize) -> TakeFeed {
        Self::spawn(channels, None)
    }

    /// **The reading of `list` from `ahead` on, before anything plays it**, so
    /// the reader that comes to it goes on from where the transport is with
    /// nothing missing ([`ReadAhead`]).
    pub fn ahead(channels: usize, list: impl Into<TakeRead>, ahead: ReadAhead) -> TakeFeed {
        Self::spawn(channels, Some((Arc::new(list.into()), ahead)))
    }

    fn spawn(channels: usize, ahead: Option<(Arc<TakeRead>, ReadAhead)>) -> TakeFeed {
        let (streams, feeders): (Vec<Arc<Fed>>, Vec<Feeder>) = (0..channels.max(1))
            .map(|_| {
                let (fed, feeder) = feed();
                (Arc::new(fed), feeder)
            })
            .unzip();
        let shared = feeders.iter().map(|f| Arc::clone(f.shared())).collect();
        let placed = Arc::new(Handed::default());
        let ahead = ahead.map(|(list, ahead)| {
            for feeder in &feeders {
                feeder.read_ahead(ahead);
            }
            placed.put(list);
            ahead
        });
        let stop = Arc::new(AtomicBool::new(false));
        let pace = Arc::new(Pace::default());
        let reader = {
            let (placed, stop, pace) = (Arc::clone(&placed), Arc::clone(&stop), Arc::clone(&pace));
            clausters_core::platform::threads::spawn("take-reader", move || {
                serve(feeders, placed, stop, &pace, ahead)
            })
            .expect("failed to spawn a take's reader")
        };
        TakeFeed {
            streams,
            placed,
            pace,
            stop,
            reader: Some(reader),
            shared,
        }
    }

    /// The fed stream of channel `channel`, for the buffer its reader plays.
    pub fn stream(&self, channel: usize) -> Option<&Arc<Fed>> {
        self.streams.get(channel)
    }

    /// How many channels it reads.
    pub fn channels(&self) -> usize {
        self.streams.len()
    }

    /// How far its reader has got.
    pub(crate) fn pace(&self) -> &Arc<Pace> {
        &self.pace
    }

    /// **Reads `list` from now on**: every channel's reader fades from what
    /// its ring holds into a refill of it, from where it is.
    pub fn set(&self, list: impl Into<TakeRead>) {
        self.placed.put(Arc::new(list.into()));
        self.changed();
    }

    /// **Reads `list` from the next refill on**, whoever plays it told by
    /// what puts it in the pool again ([`AppEngine::install_take`]) and not
    /// here: a take at another speed is played from the sample its transport
    /// is recounted on, which is the engine's, and a reader told before it
    /// asked for the place the old count had.
    ///
    /// [`AppEngine::install_take`]: crate::AppEngine::install_take
    pub fn hand(&self, list: impl Into<TakeRead>) {
        self.placed.put(Arc::new(list.into()));
    }

    fn changed(&self) {
        for shared in &self.shared {
            shared.generation.fetch_add(1, Ordering::AcqRel);
        }
        if let Some(reader) = &self.reader {
            reader.unpark();
        }
    }
}

impl Drop for TakeFeed {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(reader) = self.reader.take() {
            reader.unpark();
            // waited for natively; in a page it ends on its own
            reader.join();
        }
    }
}

/// The reading thread: each turn, every channel's latest request taken and a
/// chunk rendered from where it left off, until nothing is left to do.
///
/// **A list put in place has its files opened before anything asks for a
/// frame**, one a turn that has nothing to render: opening is the slow part of
/// a first read (in a page it goes through the storage's own thread, tens of
/// milliseconds each and hundreds on a loaded machine), and a play that starts
/// has the frames its cue waited for and no more ([`TakeRead::ahead`]).
fn serve(
    mut feeders: Vec<Feeder>,
    placed: Arc<Handed>,
    stop: Arc<AtomicBool>,
    pace: &Pace,
    from: Option<ReadAhead>,
) {
    /// Says the reader ended however it leaves, a panic included.
    struct Ended<'a>(&'a Pace);
    impl Drop for Ended<'_> {
        fn drop(&mut self) {
            self.0.end();
        }
    }
    let _ended = Ended(pace);
    let _ = pace.thread.set(std::thread::current());
    for feeder in &feeders {
        feeder.wake_me();
    }
    let mut served: Vec<Served> = feeders
        .iter()
        .map(|_| Served {
            next: from.map(|from| from.frame),
            wrap: from.and_then(|from| from.wrap),
            first: from.is_some(),
        })
        .collect();
    // the frames each channel was given before anything asked
    let mut given = from.map(|_| vec![0u64; feeders.len()]);
    let mut list: Option<Arc<TakeRead>> = None;
    let mut files = Files {
        open: Vec::new(),
        span: Vec::new(),
    };
    let mut frames = Vec::new();
    let mut ahead = VecDeque::new();
    while !stop.load(Ordering::Acquire) {
        if let Some(new) = placed.take() {
            ahead = new.ahead(served[0].next.unwrap_or(0));
            list = Some(new);
        }
        let mut worked = false;
        for (channel, (feeder, at)) in feeders.iter_mut().zip(&mut served).enumerate() {
            if let Some(request) = feeder.latest() {
                at.next = Some(request.frame);
                at.wrap = request.wrap;
                at.first = true;
            }
            let (Some(l), Some(from)) = (list.as_ref(), at.next) else {
                feeder.publish();
                continue;
            };
            let total = l.frames();
            if from >= total {
                feeder.publish();
                continue;
            }
            let want = if at.first { FIRST_CHUNK } else { CHUNK };
            let room = feeder.room();
            // A read stops at the loop's end, and the next one starts at its
            // start: the ring holds the loop straight through.
            let left = ListWrap::before(at.wrap, from).unwrap_or(total - from) as usize;
            let n = want.min(room).min(left);
            if n == 0 || (!at.first && room < want && left > room) {
                feeder.publish();
                continue;
            }
            l.render(
                from,
                n,
                channel.min(l.channels() - 1),
                &mut frames,
                &mut files,
            );
            feeder.push(&frames);
            if let Some(given) = given.as_mut() {
                given[channel] += n as u64;
            }
            at.next = Some(ListWrap::advance(at.wrap, from, n as u64));
            at.first = false;
            feeder.publish();
            worked = true;
        }
        // as far as the one behind the others, or all it will give for now
        if let Some(channels) = &given {
            let least = channels.iter().min().copied().unwrap_or(0);
            let held = if worked { least } else { u64::MAX };
            pace.ahead.store(held, Ordering::Release);
            if !worked {
                given = None;
            }
        }
        if !worked {
            if let Some(layout) = ahead.pop_front() {
                files.open(&layout);
                continue;
            }
            pace.rest();
            std::thread::park_timeout(PARK);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clausters_document::parts::Rates;

    /// A reader that has ended fills nothing more, so waiting for it returns
    /// rather than waiting for a turn that never comes.
    #[test]
    fn an_ended_reader_is_not_waited_for() {
        let pace = Pace::default();
        pace.end();
        pace.wait_filled();
        let feed = TakeFeed::start(1);
        let pace = Arc::clone(feed.pace());
        drop(feed);
        pace.wait_filled();
    }

    /// **A file whose handle is no good is opened again at its path**: what
    /// plays goes on over the one a save put there, and is silent only while
    /// there is none of its shape.
    #[test]
    fn a_file_put_in_the_place_of_one_that_is_gone_goes_on_playing() {
        let path = file("put-in-place", 48_000, 256);
        let layout = Arc::new(Layout::open(&path).unwrap());
        let mut files = Files {
            open: Vec::new(),
            span: Vec::new(),
        };
        let played = files.read(&layout, 8, 4).to_vec();
        assert_eq!(played.len(), 4);
        let cut = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        cut.set_len(layout.data_offset).unwrap();
        assert!(files.read(&layout, 8, 4).is_empty(), "nothing to read");
        let saved = file("saved", 48_000, 256);
        std::fs::rename(&saved, &path).unwrap();
        assert_eq!(files.read(&layout, 8, 4), played);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            files.read(&layout, 16, 4).len(),
            4,
            "read from what it holds"
        );
    }

    /// A mono float file at `rate`, each frame told apart.
    fn file(name: &str, rate: u32, frames: usize) -> String {
        let path = std::env::temp_dir().join(format!("take-{name}-{}.wav", std::process::id()));
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: rate,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut w = hound::WavWriter::create(&path, spec).unwrap();
        for f in 0..frames {
            w.write_sample(0.25 + f as f32 / (1 << 20) as f32).unwrap();
        }
        w.finalize().unwrap();
        path.to_string_lossy().into_owned()
    }

    fn part(start: u64, end: u64) -> Part {
        Part {
            source: SourceRef {
                source: SourceId(7),
                lifetime: Lifetime::Temporary,
                generation: 0,
                range: Some(Range { start, end }),
            },
            fade_in: 0,
            fade_out: 0,
            fade_in_shape: Default::default(),
            fade_out_shape: Default::default(),
            channels: None,
        }
    }

    fn read(list: &ReadList) -> Vec<f32> {
        let mut files = Files {
            open: Vec::new(),
            span: Vec::new(),
        };
        let mut out = Vec::new();
        list.render(0, list.frames() as usize, 0, &mut out, &mut files);
        out
    }

    /// A float file `channels` wide at `rate`, frame `f` of channel `c`
    /// reading `value(f, c)`.
    pub(crate) fn wide_file(
        name: &str,
        rate: u32,
        frames: usize,
        channels: u16,
        value: impl Fn(usize, usize) -> f32,
    ) -> String {
        let path = std::env::temp_dir().join(format!("take-{name}-{}.wav", std::process::id()));
        let spec = hound::WavSpec {
            channels,
            sample_rate: rate,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut w = hound::WavWriter::create(&path, spec).unwrap();
        for f in 0..frames {
            for c in 0..channels as usize {
                w.write_sample(value(f, c)).unwrap();
            }
        }
        w.finalize().unwrap();
        path.to_string_lossy().into_owned()
    }

    /// One region over the file at `path`, `frames` long and `channels`
    /// wide, read through `cut`.
    pub(crate) fn placed_over(
        path: &str,
        frames: u64,
        channels: usize,
        rate: f64,
        cut: clausters_core::takes::regions::RegionCut,
    ) -> clausters_document::multitrack::read::PlacedList {
        use clausters_document::multitrack::read::{PlacedList, PlacedRegion, PlacedSource};
        let end = (cut.at + cut.span).ceil() as u64;
        let sources: BTreeMap<SourceId, PlacedSource> = [(
            SourceId(3),
            PlacedSource::File(TakeFile {
                path: path.into(),
                peaks: None,
                channels: channels as u32,
                frames,
                rate,
                version: 0,
            }),
        )]
        .into();
        PlacedList {
            tier: Default::default(),
            regions: vec![PlacedRegion {
                region: clausters_document::NodeId(9),
                source: SourceId(3),
                cut,
            }]
            .into(),
            sources: Arc::new(sources),
            frames: end,
        }
    }

    /// A cut that reads a source `channels` wide as it is, from its first
    /// frame, for `span` frames.
    pub(crate) fn plain_cut(
        span: f64,
        channels: usize,
    ) -> clausters_core::takes::regions::RegionCut {
        clausters_core::takes::regions::RegionCut {
            at: 0.0,
            span,
            start: 0.0,
            step: 1.0,
            looping: false,
            fade_in: 0.0,
            fade_out: 0.0,
            fade_in_shape: FadeShape::LINEAR,
            fade_out_shape: FadeShape::LINEAR,
            map: (0..channels as i32).collect(),
            mix: None,
            gain: None,
            level: 1.0,
            stretch: None,
        }
    }

    /// **A region whose channel matrix is a mix sounds it**: a mono sum on
    /// both channels and a polarity inverted, read from every source
    /// channel the matrix names -- not only the one a routing would.
    #[test]
    fn a_region_s_matrix_is_read_from_every_channel_it_names() {
        use clausters_core::dsp::channel_matrix::ChannelMatrix;
        let path = wide_file("mix", 48_000, 64, 2, |_, c| if c == 0 { 0.5 } else { 0.25 });
        let mut cut = plain_cut(32.0, 2);
        let mut m = ChannelMatrix::silent(2, 2);
        m.set(0, 0, -1.0);
        m.set(1, 0, 0.5);
        m.set(1, 1, 0.5);
        cut.map = Vec::new();
        cut.mix = Some(m);
        let list = placed_over(&path, 64, 2, 48_000.0, cut);
        let counts = Arc::new(Counts::default());
        let read = PlacedRead::over(&list, 2, &mut Headers::default(), &counts).unwrap();
        assert_eq!(read.read(4, 4, 0), vec![-0.5; 4], "the polarity inverted");
        assert_eq!(read.read(4, 4, 1), vec![0.375; 4], "the sum of both");
        let _ = std::fs::remove_file(&path);
    }

    /// **A take handed over has its files open before anything plays it**, the
    /// ones a play from its start reads first, each once: a play that starts
    /// waits for no opening. One further on than a ring holds is left for
    /// when it is come to.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_take_handed_over_has_its_first_files_open() {
        let ring = FED_RING_SAMPLES as u64;
        let paths: Vec<String> = ["first", "second", "far"]
            .iter()
            .map(|name| wide_file(&format!("ahead-{name}"), 48_000, 64, 1, |_, _| 0.5))
            .collect();
        let mut headers = Headers::default();
        let mut region = |path: &str, at: u64| {
            let mut cut = plain_cut(64.0, 1);
            cut.at = at as f64;
            let list = placed_over(path, 64, 1, 48_000.0, cut);
            PlacedRead::over(&list, 1, &mut headers, &Arc::default()).unwrap()
        };
        // one track of the regions: the second file twice, the last past a ring
        let mut track = region(&paths[0], 0);
        for (path, at) in [(1, 64), (1, 128), (2, ring + 64)] {
            let one = region(&paths[path], at);
            track.regions.extend(one.regions);
            track.sources.extend(one.sources);
            track.stretched.extend(one.stretched);
            track.frames = one.frames;
        }
        let track = Arc::new(track);
        let names = |list: &TakeRead, from: u64| -> Vec<String> {
            let ahead = list.ahead(from);
            ahead.iter().map(|l| l.path.clone()).collect()
        };
        let list = TakeRead::from(Arc::clone(&track));
        assert_eq!(names(&list, 0), paths[..2]);
        assert_eq!(names(&list, 200), paths[2..]);
        assert!(names(&list, track.frames() + 9).is_empty(), "past the end");

        let feed = TakeFeed::start(1);
        feed.set(track);
        feed.pace().wait_filled();
        let held: Vec<_> = std::fs::read_dir("/proc/self/fd")
            .unwrap()
            .filter_map(|e| std::fs::read_link(e.ok()?.path()).ok())
            .collect();
        let open = |path: &String| held.iter().filter(|h| h.ends_with(path)).count();
        assert_eq!(paths.iter().map(open).collect::<Vec<_>>(), [1, 1, 0]);
        for path in &paths {
            let _ = std::fs::remove_file(path);
        }
    }

    /// **A file replaced at its path is read as it is now** by the take handed
    /// over again, whole though it is longer than the one before, and by the
    /// thread that had the other open.
    #[test]
    fn a_take_handed_over_again_reads_the_file_that_is_there() {
        let path = wide_file("replaced", 48_000, 64, 1, |_, _| 0.5);
        let counts = Arc::new(Counts::default());
        let mut headers = Headers::default();
        let mut files = Files {
            open: Vec::new(),
            span: Vec::new(),
        };
        let mut heard = |frames: u64, at: u64| {
            let list = placed_over(&path, frames, 1, 48_000.0, plain_cut(frames as f64, 1));
            let read = PlacedRead::over(&list, 1, &mut headers, &counts).unwrap();
            let mut out = Vec::new();
            read.render(at, 4, 0, &mut out, &mut files);
            out
        };
        assert_eq!(heard(64, 8), vec![0.5; 4]);
        let other = wide_file("replacing", 48_000, 128, 1, |_, _| 0.25);
        std::fs::rename(other, &path).unwrap();
        assert_eq!(heard(128, 8), vec![0.25; 4]);
        assert_eq!(heard(128, 100), vec![0.25; 4], "past the end it had");
        let _ = std::fs::remove_file(&path);
    }

    /// **A take heard at another speed lasts that much less, at its pitch**,
    /// whatever the rate it was recorded at, and one past its end is silence.
    #[test]
    fn a_take_at_another_speed_keeps_its_pitch() {
        for (name, take_rate, speed) in [("up", 48_000.0, 2.0), ("down", 44_100.0, 0.5)] {
            let path = wide_file(name, take_rate as u32, 88_200, 2, |f, _| {
                let at = std::f64::consts::TAU * 440.0 * f as f64 / take_rate;
                at.sin() as f32 * 0.5
            });
            let take = ReadList::of(
                &[whole(&path, 88_200, 2, take_rate)],
                2,
                take_rate,
                &mut Headers::default(),
            )
            .unwrap();
            let read = PlacedRead::at_speed(take, speed, 48_000.0);
            let lasts = (88_200.0 / take_rate * 48_000.0 / speed).ceil() as u64;
            assert!(read.frames().abs_diff(lasts) <= 1, "{name}");
            for channel in 0..2 {
                let f = frequency(&read.read(12_000, 20_000, channel), 48_000.0);
                assert!((f - 440.0).abs() < 3.0, "{name}: {f} Hz");
            }
            assert_eq!(read.read(lasts + 10, 64, 0), vec![0.0; 64]);
            let _ = std::fs::remove_file(&path);
        }
    }

    /// The whole of the file at `path`, as a take's one part.
    fn whole(path: &str, frames: u64, channels: u32, rate: f64) -> SegmentPart {
        SegmentPart {
            path: path.to_string(),
            start: 0,
            frames,
            fade_in: 0,
            fade_out: 0,
            fade_in_shape: Default::default(),
            fade_out_shape: Default::default(),
            channels: None,
            source_channels: channels,
            source_frames: frames,
            source_rate: rate,
        }
    }

    /// The frequency of `x` at `rate`, by its upward zero crossings.
    fn frequency(x: &[f32], rate: f64) -> f64 {
        let ups: Vec<usize> = (1..x.len())
            .filter(|&i| x[i - 1] < 0.0 && x[i] >= 0.0)
            .collect();
        rate * (ups.len() - 1) as f64 / (ups[ups.len() - 1] - ups[0]) as f64
    }

    /// A stereo tone at 440 Hz, two seconds of it, read twice as slow and
    /// kept at its pitch, through `tier`, real time by `real_time`.
    fn slowed(name: &str, tier: Tier, real_time: RealTimeStretch) -> (PlacedRead, String) {
        let rate = 48_000.0;
        let path = wide_file(name, 48_000, 96_000, 2, |f, c| {
            let phase = if c == 1 { 0.5 } else { 0.0 };
            (std::f64::consts::TAU * 440.0 * f as f64 / rate + phase).sin() as f32 * 0.5
        });
        let mut cut = plain_cut(150_000.0, 2);
        cut.step = 0.5;
        cut.stretch = Some(Stretch {
            pitch: 1.0,
            formants: false,
            rate,
            real_time,
        });
        let mut list = placed_over(&path, 96_000, 2, rate, cut);
        list.tier = tier;
        let counts = Arc::new(Counts::default());
        let read = PlacedRead::over(&list, 2, &mut Headers::default(), &counts).unwrap();
        (read, path)
    }

    /// **A region kept at its pitch is heard at it**, twice as long, in
    /// both tiers and by both real-time algorithms, its channels a half
    /// radian apart as they were.
    #[test]
    fn a_region_kept_at_its_pitch_is_heard_at_it() {
        for (name, tier, real_time) in [
            ("rt", Tier::RealTime, RealTimeStretch::Vocoder),
            ("wsola", Tier::RealTime, RealTimeStretch::Wsola),
            ("off", Tier::Offline, RealTimeStretch::Vocoder),
        ] {
            let (read, path) = slowed(name, tier, real_time);
            let left = read.read(60_000, 24_000, 0);
            let right = read.read(60_000, 24_000, 1);
            let f = frequency(&left, 48_000.0);
            assert!((f - 440.0).abs() < 2.0, "{name}: {f} Hz");
            let level = (left.iter().map(|v| v * v).sum::<f32>() / left.len() as f32).sqrt();
            assert!((level - 0.354).abs() < 0.05, "{name}: {level}");
            let lag = (0..40)
                .min_by_key(|&d| {
                    let e: f32 = (100..20_000).map(|i| (left[i + d] - right[i]).abs()).sum();
                    (e * 1e3) as i64
                })
                .unwrap();
            // half a radian of 440 Hz at 48 kHz
            let want = (0.5 / std::f64::consts::TAU * 48_000.0 / 440.0).round() as usize;
            assert!(
                lag.abs_diff(want) <= 1,
                "{name}: the channels drifted, {lag}"
            );
            let _ = std::fs::remove_file(&path);
        }
    }

    /// **The worst 2 ms of what is not a low tone in `x`**: its fourth
    /// difference (which takes a 440 Hz tone 99 dB down and leaves a click),
    /// in dB under a tone of amplitude 0.5.
    fn worst_click(x: &[f32]) -> f64 {
        let d: Vec<f64> = x
            .windows(5)
            .map(|w| f64::from(w[0] - 4.0 * w[1] + 6.0 * w[2] - 4.0 * w[3] + w[4]))
            .collect();
        d.as_chunks::<96>()
            .0
            .iter()
            .map(|s| {
                10.0 * (s.iter().map(|v| v * v).sum::<f64>() / 96.0 / 0.125)
                    .max(1e-20)
                    .log10()
            })
            .fold(f64::MIN, f64::max)
    }

    /// **A far-stretched box is as clean at its file's edges as in its
    /// middle**, by every reading: a window or a grain taken across the
    /// file's cut carries it, and a stretch of 3.81 lays many of them over
    /// the first and last 160 ms.
    #[test]
    fn a_far_stretch_keeps_a_file_s_edges_clean() {
        let rate = 48_000.0;
        let frames = 190_013;
        // a glide around 660 Hz pulsing twice a second, cut mid-wave at
        // both ends, as the stretch example's phrase is
        let mut phase = 1.0f64;
        let phrase: Vec<f32> = (0..frames)
            .map(|n| {
                let t = n as f64 / rate;
                let pulse = (std::f64::consts::TAU * 2.0 * t).sin() * 0.5 + 0.5;
                let v = phase.sin() * pulse * 0.5;
                phase += std::f64::consts::TAU
                    * (660.0 + 110.0 * (std::f64::consts::TAU * 0.5 * t).sin())
                    / rate;
                v as f32
            })
            .collect();
        let path = wide_file("edges", 48_000, frames, 1, |f, _| phrase[f]);
        let ratio = 3.81;
        let length = (frames as f64 * ratio).floor() as usize;
        for (name, tier, real_time) in [
            ("vocoder", Tier::RealTime, RealTimeStretch::Vocoder),
            ("offline", Tier::Offline, RealTimeStretch::Vocoder),
            ("wsola", Tier::RealTime, RealTimeStretch::Wsola),
        ] {
            let mut cut = plain_cut(length as f64, 1);
            cut.step = 1.0 / ratio;
            cut.stretch = Some(Stretch {
                pitch: 1.0,
                formants: false,
                rate,
                real_time,
            });
            let mut list = placed_over(&path, frames as u64, 1, rate, cut);
            list.tier = tier;
            let counts = Arc::new(Counts::default());
            let read = PlacedRead::over(&list, 1, &mut Headers::default(), &counts).unwrap();
            let out: Vec<f32> = (0..length.div_ceil(4096))
                .flat_map(|k| read.read(k as u64 * 4096, 4096, 0))
                .take(length)
                .collect();
            // each edge as clean as the box's middle, by its own reading
            let mid = worst_click(&out[length / 2..length / 2 + 12_000]);
            let start = worst_click(&out[96..12_000]);
            let end = worst_click(&out[length - 12_000..length - 96]);
            assert!(
                start < mid + 6.0,
                "{name}: {start:.0} dB at the start, {mid:.0} within"
            );
            assert!(
                end < mid + 6.0,
                "{name}: {end:.0} dB at the end, {mid:.0} within"
            );
        }
        let _ = std::fs::remove_file(&path);
    }

    /// **The grains locate exactly**: frames read starting in the middle
    /// are the frames read on the way there.
    #[test]
    fn grains_read_from_the_middle_are_the_ones_read_through() {
        let grains = RealTimeStretch::Wsola;
        let (read, path) = slowed("locate", Tier::RealTime, grains);
        let through: Vec<f32> = (0..20).flat_map(|n| read.read(n * 4096, 4096, 0)).collect();
        let (fresh, path2) = slowed("locate2", Tier::RealTime, grains);
        let middle = fresh.read(50_000, 8_192, 0);
        assert_eq!(&through[50_000..58_192], &middle[..]);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&path2);
    }

    /// **The vocoder in real time locates anywhere**: a reader that starts
    /// in the middle, jumps far ahead or goes back hears the tone at its
    /// pitch and level from the first frame it reads.
    #[test]
    fn the_vocoder_in_real_time_is_whole_wherever_a_reader_goes() {
        let (read, path) = slowed("vlocate", Tier::RealTime, RealTimeStretch::Vocoder);
        for at in [50_000, 140_000, 10_000, 12_000] {
            let x = read.read(at, 4_096, 0);
            let f = frequency(&x, 48_000.0);
            assert!((f - 440.0).abs() < 3.0, "at {at}: {f} Hz");
            let level = (x[..1_024].iter().map(|v| v * v).sum::<f32>() / 1_024.0).sqrt();
            assert!((level - 0.354).abs() < 0.05, "at {at}: {level}");
        }
        let _ = std::fs::remove_file(&path);
    }

    /// **A take read at a rate other than its file's** is the same take
    /// counted part by part at that rate -- what the flat list gave -- and
    /// an edit that shares its nodes is counted only where it made new ones.
    #[test]
    fn a_take_read_at_another_rate_is_counted_once_per_node() {
        let path = file("rate", 44_100, 20_000);
        let parts = [part(0, 4_410), part(10_000, 14_410), part(2_000, 6_000)];
        let rates = std::collections::BTreeMap::new();
        let tree = Tree::from_parts(
            &parts,
            &Rates {
                join: 44_100.0,
                of: &rates,
            },
        )
        .unwrap();
        let files: BTreeMap<SourceId, TakeFile> = [(
            SourceId(7),
            TakeFile {
                path: path.as_str().into(),
                peaks: None,
                channels: 1,
                frames: 20_000,
                rate: 44_100.0,
                version: 0,
            },
        )]
        .into();
        let list = FileList {
            channels: 1,
            rate: 44_100.0,
            tree,
            files: Arc::new(files),
        };
        let counts = Arc::new(Counts::default());
        let mut headers = Headers::default();
        let over = ReadList::over(&list, 48_000.0, &mut headers, &counts).unwrap();
        // the flat list at 48 kHz, each part's frames counted at the ratio
        let flat: Vec<SegmentPart> = parts
            .iter()
            .map(|p| {
                let r = p.source.range.unwrap();
                SegmentPart {
                    path: path.clone(),
                    start: r.start,
                    frames: contributed(r.len(), 44_100.0, 48_000.0),
                    fade_in: 0,
                    fade_out: 0,
                    fade_in_shape: Default::default(),
                    fade_out_shape: Default::default(),
                    channels: None,
                    source_channels: 1,
                    source_frames: 20_000,
                    source_rate: 44_100.0,
                }
            })
            .collect();
        let of = ReadList::of(&flat, 1, 48_000.0, &mut headers).unwrap();
        assert_eq!(over.frames(), of.frames());
        assert_eq!(read(&over), read(&of));
        // every node counted once
        let counted = counts.filled.lock().unwrap().len();
        assert_eq!(counted, 2 * parts.len() - 1);
        // an edit sharing the take's nodes counts the few it made
        let edited = FileList {
            tree: list
                .tree
                .insert(
                    0,
                    &list.tree,
                    &Rates {
                        join: 44_100.0,
                        of: &rates,
                    },
                )
                .unwrap(),
            ..list.clone()
        };
        let again = ReadList::over(&edited, 48_000.0, &mut headers, &counts).unwrap();
        assert_eq!(again.frames(), 2 * of.frames());
        let made = counts.filled.lock().unwrap().len() - counted;
        assert!(made <= 4, "the edit was counted again: {made} nodes");
        let _ = std::fs::remove_file(&path);
    }
}
