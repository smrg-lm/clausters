//! **What a group's row draws: the sum of what reaches it**, one signal on the
//! row's own axis rather than a picture of each box over the others.
//!
//! A group sums its tracks, so its row is read as one signal. Its column is
//! the **sum of the columns** of what it holds there -- the peaks summed where
//! the zoom reads peaks, the samples summed where it reads samples -- each
//! part at the level it sounds at ([`super::gain`]). Summing peaks gives the
//! envelope a sum can reach, which is what a row read as a level wants; it
//! costs one column read per part, the reads the overlaid pictures cost
//! before, and one quad per column instead of one per part.
//!
//! **A group inside a group is a part of it**, and its sum is read once: the
//! column a nested group answers is kept for the frame ([`Columns`]), so the
//! row of the group around it adds it rather than reading its tracks again.
//!
//! **A sum of many parts is kept between frames**, by level of the pyramid:
//! the row's axis cut in buckets a power of two frames wide, the widest
//! under a column, each bucket the sum of its parts' columns over it, kept
//! in chunks of buckets ([`Sum::column`]). A column folds the buckets that
//! start in it, so a zoom inside one level, a scroll and a frame drawn again
//! read what is kept rather than every part. **A draw never sums a chunk**:
//! one it does not find kept is drawn from the parts, as a sum is with
//! nothing kept, and left owed ([`take_owed`]); the window sums what it owes
//! after the frame, a slice at a time while nothing else waits
//! ([`fill_owed`]), so no draw costs more than it did with nothing kept. A chunk is checked once a draw
//! against a hash of the parts that reach it -- where they are, their gains,
//! the stamp of the samples they read -- so an edit, a fader or samples
//! that arrive refill the chunks they touch and no other. **A level is
//! folded from the one under it** where that one is kept, two buckets into
//! one, as a pyramid's levels are, and that a draw does: a zoom out sums
//! nothing again. A column
//! that meets few parts is read directly, as it costs no more than a kept
//! one.
//!
//! [`SumDef`] is the owned statement a multitrack hands the frame; [`Sum`] is
//! that statement resolved against the frame's slots, which is what the trace
//! reads ([`super::trace::Trace::Sum`]).

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use super::gain::Gain;
use super::trace::Trace;

/// **A group's sum, as stated**: its key, which names its columns in the
/// frame's memo, its parts, and whether a group holds it -- the one case its
/// columns are read twice in a frame, and so the one case they are kept.
#[derive(Debug, Clone, PartialEq)]
pub struct SumDef {
    /// The number its picture is kept under, which also names its columns:
    /// the drawing element's slot key, which this layer only carries.
    pub key: i64,
    pub parts: Vec<SumPart>,
    pub nested: bool,
}

/// What a part of a sum reads.
#[derive(Debug, Clone, PartialEq)]
pub enum SumSource {
    /// A run of a box over its take, by the number of the slot its picture
    /// is in.
    Take(i64),
    /// A group the group holds, summed already.
    Group(Arc<SumDef>),
}

/// **One part of a sum**: what it reads, where it is on the row's axis
/// (`from..to`, in the row's frames), the source frame at `from` and how
/// many source frames one frame of the row is, signed for a box read
/// backwards. Its level is what the faders it passes do to it; a take's
/// part carries its box's gain and the channel each of
/// the row's channels reads of it.
#[derive(Debug, Clone, PartialEq)]
pub struct SumPart {
    pub source: SumSource,
    pub from: f64,
    pub to: f64,
    pub origin: f64,
    pub rate: f64,
    /// What reaches the group of it: its track's fader, and those of the
    /// groups between.
    pub level: f32,
    /// **What the pans it passes leave of it on each of the row's two
    /// channels**; none where no pan is said.
    pub image: Option<[f32; 2]>,
    pub gain: Option<Gain>,
    pub route: Option<Vec<i32>>,
    /// **How many of the row's channels it reaches**: its route's, its
    /// take's, a group's its own sum's -- known where the part is made, so
    /// nothing asks for it again while the row is drawn.
    pub channels: usize,
}

impl SumDef {
    /// **The row's channels**: the most any part reaches, so the row has a
    /// lane for each of them.
    pub fn channels(&self) -> usize {
        self.parts
            .iter()
            .map(|p| p.channels)
            .max()
            .unwrap_or(1)
            .max(1)
    }

    /// **The slots of the takes it reads**, at any depth, in order.
    pub fn takes(&self) -> Box<dyn Iterator<Item = i64> + '_> {
        Box::new(
            self.parts
                .iter()
                .flat_map(|p| -> Box<dyn Iterator<Item = i64> + '_> {
                    match &p.source {
                        SumSource::Take(key) => Box::new(std::iter::once(*key)),
                        SumSource::Group(group) => group.takes(),
                    }
                }),
        )
    }
}

impl SumPart {
    /// Its level on the row's channel `ch`.
    pub fn level_on(&self, ch: usize) -> f32 {
        let side = self.image.and_then(|image| image.get(ch).copied());
        self.level * side.unwrap_or(1.0)
    }

    /// The source frame the row's frame `x` reads.
    pub fn source_at(&self, x: f64) -> f64 {
        self.origin + (x - self.from) * self.rate
    }

    /// **The source span the row's span `[a, b)` reads**, in order, clipped
    /// to the part; `None` where the two do not meet.
    pub fn source_span(&self, a: f64, b: f64) -> Option<(f64, f64)> {
        let (a, b) = (a.max(self.from), b.min(self.to));
        if b <= a {
            return None;
        }
        let (x, y) = (self.source_at(a), self.source_at(b));
        Some((x.min(y), x.max(y)))
    }

    /// **Which of its source's `channels` the row's channel `ch` reads**:
    /// the route's, a mono take's one channel for every row, or the same
    /// channel where the take has it.
    pub fn channel(&self, ch: usize, channels: usize) -> Option<usize> {
        match &self.route {
            Some(route) => route
                .get(ch)
                .and_then(|&c| usize::try_from(c).ok())
                .filter(|&c| c < channels),
            None if channels == 1 => Some(0),
            None => (ch < channels).then_some(ch),
        }
    }
}

/// **The columns a frame has summed**, by the sum, the channel and the span:
/// what lets a group read a group it holds once per frame.
pub type Columns = RefCell<HashMap<(i64, usize, u64, u64), (f32, f32)>>;

/// **Buckets kept together**: a chunk is checked and filled whole, so the
/// edges of a span read past what is drawn by less than a chunk.
const CHUNK: i64 = 16;
/// **The parts a column has to meet before its sum is kept**: below that a
/// column read directly costs what a kept one does.
const KEPT_FROM: usize = 4;
/// The chunks kept at most, of every sum drawn: about two megabytes.
const KEPT_MAX: usize = 16_384;
/// **The part reads a window spends on what it owes in one turn of its
/// loop**: about a millisecond, so a hand's next event waits no longer.
pub const FILL_BUDGET: usize = 16_384;
/// The chunks a window owes at most; past it the oldest are let go, as a
/// view since left no longer needs them.
const OWED_MAX: usize = 4_096;

/// **Which chunk of which sum**: the element that draws it, the sum, the
/// channel, the level (a bucket is `2^level` frames) and the chunk.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct ChunkKey {
    owner: i32,
    sum: i64,
    ch: usize,
    level: i32,
    chunk: i64,
}

impl ChunkKey {
    /// The row's span the chunk covers, its buckets `bucket` frames each.
    fn span(&self, bucket: f64) -> (f64, f64) {
        let wide = CHUNK as f64 * bucket;
        (self.chunk as f64 * wide, (self.chunk + 1) as f64 * wide)
    }
}

/// A chunk's buckets, each a `(lo, hi)` column.
type Buckets = Rc<[(f32, f32)]>;

/// A chunk kept: the hash of the parts it was summed from, when it was last
/// read, and its buckets.
struct Chunk {
    hash: u64,
    used: u64,
    buckets: Buckets,
}

/// **The sums kept between frames**, every window's: the front is one
/// thread, and a chunk is named by its element and checked by its hash, so
/// one store serves them all.
#[derive(Default)]
struct Kept {
    chunks: HashMap<ChunkKey, Chunk>,
    clock: u64,
}

impl Kept {
    /// **Room for one more**: past [`KEPT_MAX`], the half read longest ago
    /// goes.
    fn make_room(&mut self) {
        if self.chunks.len() < KEPT_MAX {
            return;
        }
        let mut used: Vec<u64> = self.chunks.values().map(|c| c.used).collect();
        let mid = used.len() / 2;
        let (_, &mut median, _) = used.select_nth_unstable(mid);
        self.chunks.retain(|_, c| c.used > median);
    }
}

/// **A chunk a draw did not find kept**: what to sum it from (the sum, as
/// the frame stated it, over the span the draw resolved it on) and which.
pub struct OwedChunk {
    def: Arc<SumDef>,
    span: (f64, f64),
    key: ChunkKey,
    bucket: f64,
}

thread_local! {
    static KEPT: RefCell<Kept> = RefCell::new(Kept::default());
    /// The chunks the draws since the last [`take_owed`] did not find.
    static OWED: RefCell<Vec<OwedChunk>> = const { RefCell::new(Vec::new()) };
}

/// **The chunks the draws left owed**, taken: the window that drew them
/// keeps them ([`owe`]) and sums them after the frame ([`fill_owed`]).
pub fn take_owed() -> Vec<OwedChunk> {
    OWED.take()
}

/// **`more` added to what a window owes**: one entry per chunk, the newest
/// kept, at most [`OWED_MAX`].
pub fn owe(owed: &mut Vec<OwedChunk>, more: Vec<OwedChunk>) {
    if more.is_empty() {
        return;
    }
    owed.retain(|o| !more.iter().any(|m| m.key == o.key));
    owed.extend(more);
    let over = owed.len().saturating_sub(OWED_MAX);
    owed.drain(..over);
}

/// **Sums what a window owes, newest first, up to `budget` part reads**,
/// reading each part's samples by `take` (the element and the slot key);
/// answers whether any is left. A chunk summed is kept with the hash of the
/// parts it was summed from, so the next draw that reaches it reads it; a
/// group a chunk holds may owe chunks of its own, which join the list.
pub fn fill_owed<'a>(
    owed: &mut Vec<OwedChunk>,
    take: &impl Fn(i32, i64) -> Option<Trace<'a>>,
    budget: usize,
) -> bool {
    let mut spent = 0;
    while let Some(next) = owed.pop() {
        let owner = next.key.owner;
        let columns = Columns::default();
        let sum = Sum::resolve(
            &next.def,
            next.span,
            &|key| take(owner, key),
            &columns,
            owner,
        );
        let (a, b) = next.key.span(next.bucket);
        let cost = CHUNK as usize * sum.near_range(a, b).len().max(1);
        if spent > 0 && spent + cost > budget {
            drop(sum);
            owed.push(next);
            break;
        }
        spent += cost;
        sum.sum_chunk(next.key, next.bucket);
    }
    owe(owed, take_owed());
    !owed.is_empty()
}

/// A part resolved against the frame's slots.
pub struct Part<'a> {
    pub trace: Trace<'a>,
    pub def: &'a SumPart,
}

/// **A sum resolved against the frame's slots**: what the trace reads.
pub struct Sum<'a> {
    pub key: i64,
    /// The element that draws it, which names its chunks with its key.
    owner: i32,
    /// The sum as stated, and the span it is resolved on: what a chunk owed
    /// is summed from after the frame.
    def: &'a Arc<SumDef>,
    span: (f64, f64),
    /// Only the parts the span drawn meets, in the order they start: a
    /// column asks only those that reach it ([`Sum::near`]).
    pub parts: Vec<Part<'a>>,
    /// How far the parts up to each one reach, the most of their ends, which
    /// rises with the order they start in.
    reach: Vec<f64>,
    pub columns: &'a Columns,
    channels: usize,
    nested: bool,
    frames: usize,
    /// Each part's hash ([`part_hash`]), made the first time a chunk is
    /// checked, so a sum read directly never makes one.
    hashes: RefCell<Option<Vec<u64>>>,
    /// The chunks looked at in this draw and what was found, which are not
    /// looked at again.
    checked: RefCell<HashMap<ChunkKey, Option<Buckets>>>,
    /// The chunk the last column looked at and what was found, which the
    /// next one most often looks at too.
    last: RefCell<Option<(ChunkKey, Option<Buckets>)>>,
}

impl<'a> Sum<'a> {
    /// **Resolves `def` over the row's `span`** with `take`, which finds a
    /// slot's samples: the parts the span does not meet are left out, so a
    /// column asks only what is on screen, and so is a part whose samples
    /// are not there yet. `owner` is the element that draws it.
    pub fn resolve(
        def: &'a Arc<SumDef>,
        span: (f64, f64),
        take: &impl Fn(i64) -> Option<Trace<'a>>,
        columns: &'a Columns,
        owner: i32,
    ) -> Sum<'a> {
        let mut parts: Vec<Part<'a>> = def
            .parts
            .iter()
            .filter(|part| part.to > span.0 && part.from < span.1)
            .filter_map(|part| {
                let trace = match &part.source {
                    SumSource::Take(key) => take(*key)?,
                    // a group's part is on the row's own axis
                    SumSource::Group(group) => {
                        Trace::Sum(Box::new(Sum::resolve(group, span, take, columns, owner)))
                    }
                };
                Some(Part { trace, def: part })
            })
            .collect();
        parts.sort_by(|a, b| a.def.from.total_cmp(&b.def.from));
        let reach = parts
            .iter()
            .scan(f64::NEG_INFINITY, |most, p| {
                *most = most.max(p.def.to);
                Some(*most)
            })
            .collect();
        Sum {
            key: def.key,
            owner,
            def,
            span,
            parts,
            reach,
            columns,
            channels: def.channels(),
            nested: def.nested,
            frames: def
                .parts
                .iter()
                .map(|p| p.to.max(0.0).ceil() as usize)
                .max()
                .unwrap_or(0),
            hashes: RefCell::new(None),
            checked: RefCell::new(HashMap::new()),
            last: RefCell::new(None),
        }
    }

    /// How far the row's axis reaches: the end of the last part.
    pub fn frames(&self) -> usize {
        self.frames
    }

    /// The row's channels ([`SumDef::channels`]).
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// **The parts that may meet the row's span `[a, b]`**: those that start
    /// by `b`, from the first whose run of parts reaches past `a` -- two
    /// searches, so a column asks the parts near it and not every part of
    /// the row. Each still says whether it meets the span.
    fn near(&self, a: f64, b: f64) -> &[Part<'a>] {
        self.parts.get(self.near_range(a, b)).unwrap_or_default()
    }

    /// [`Sum::near`], as the range of the parts it gives.
    fn near_range(&self, a: f64, b: f64) -> Range<usize> {
        let first = self.reach.partition_point(|&r| r <= a);
        let end = self.parts.partition_point(|p| p.def.from <= b);
        first..end.max(first)
    }

    /// Whether every part can read its samples one by one.
    pub fn has_raw(&self) -> bool {
        self.parts.iter().all(|p| p.trace.has_raw())
    }

    /// **Whether every part the row's span `[a, b)` meets has its samples
    /// there**.
    pub fn reads(&self, a: usize, b: usize) -> bool {
        // a span no part meets has no samples to read, so the line stops
        let near = self.near(a as f64, b as f64);
        let met = near
            .iter()
            .any(|p| p.def.source_span(a as f64, b as f64).is_some());
        met && near.iter().all(|p| {
            p.def.source_span(a as f64, b as f64).is_none_or(|(x, y)| {
                let (x, y) = (x.floor().max(0.0) as usize, y.ceil().max(0.0) as usize);
                p.trace.reads(x, (y + 1).min(p.trace.frames()).max(x + 1))
            })
        })
    }

    /// **The column of the row's channel `ch` over `[s0, s1)`**: each part's
    /// column at its gain, summed -- or what is kept of it, the buckets that
    /// start in the column folded, where it meets enough parts to be kept --
    /// or what this frame already summed.
    pub fn column(&self, ch: usize, per_px: f64, s0: f64, s1: f64) -> (f32, f32) {
        let near = self.near_range(s0, s1);
        if near.len() >= KEPT_FROM
            && let Some(kept) = self.kept_column(ch, per_px, s0, s1)
        {
            return kept;
        }
        let key = (self.key, ch, s0.to_bits(), s1.to_bits());
        if self.nested
            && let Some(&kept) = self.columns.borrow().get(&key)
        {
            return kept;
        }
        let (lo, hi) = self.direct(ch, per_px, s0, s1, near);
        if self.nested {
            self.columns.borrow_mut().insert(key, (lo, hi));
        }
        (lo, hi)
    }

    /// **The column summed from its parts**, those of `near` that meet it.
    fn direct(&self, ch: usize, per_px: f64, s0: f64, s1: f64, near: Range<usize>) -> (f32, f32) {
        let (mut lo, mut hi) = (0.0f32, 0.0f32);
        let mut met = false;
        for part in self.parts.get(near).unwrap_or_default() {
            let Some((a, b)) = part.def.source_span(s0, s1) else {
                continue;
            };
            let Some(c) = part.def.channel(ch, part.trace.channels()) else {
                continue;
            };
            let (l, h) = part
                .trace
                .column(c, per_px * part.def.rate.abs(), a, b.max(a + 1e-9));
            if l > h {
                continue;
            }
            let g = part.def.level_on(ch)
                * part.def.gain.as_ref().map_or(1.0, |g| {
                    let (fade, amp) = g.factors(a, b);
                    fade * amp
                });
            lo += l * g;
            hi += h * g;
            met = true;
        }
        // **where no part is there is nothing to draw**, as between two
        // boxes on a track, and not a silence
        if !met {
            (lo, hi) = (f32::INFINITY, f32::NEG_INFINITY);
        }
        (lo, hi)
    }

    /// **The column folded from the kept buckets** that start in it, at the
    /// level of the widest bucket under `per_px`; `None` for a column
    /// narrower than a bucket, and for one a chunk of which is not kept,
    /// which is read directly and owed.
    fn kept_column(&self, ch: usize, per_px: f64, s0: f64, s1: f64) -> Option<(f32, f32)> {
        if per_px.is_nan() || per_px <= 1.0 {
            return None;
        }
        let level = per_px.log2().floor() as i32;
        let bucket = 2f64.powi(level);
        let (k0, k1) = ((s0 / bucket).ceil() as i64, (s1 / bucket).ceil() as i64);
        if k1 <= k0 {
            return None;
        }
        let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
        let mut k = k0;
        while k < k1 {
            let chunk = k.div_euclid(CHUNK);
            let first = chunk * CHUNK;
            let to = (first + CHUNK).min(k1);
            let key = ChunkKey {
                owner: self.owner,
                sum: self.key,
                ch,
                level,
                chunk,
            };
            let buckets = self.kept(key, bucket)?;
            for &(l, h) in &buckets[(k - first) as usize..(to - first) as usize] {
                lo = lo.min(l);
                hi = hi.max(h);
            }
            k = to;
        }
        Some((lo, hi))
    }

    /// **The buckets of chunk `key` where they are kept and current**: the
    /// last one read, one looked at already in this draw, one kept from the
    /// parts that reach it now, or one folded from the two finer chunks
    /// under it where both are. None is summed here: a chunk that is none of
    /// those is owed, for the window to sum after the frame.
    fn kept(&self, key: ChunkKey, bucket: f64) -> Option<Buckets> {
        if let Some((last, found)) = &*self.last.borrow()
            && *last == key
        {
            return found.clone();
        }
        let seen = self.checked.borrow().get(&key).cloned();
        let found = match seen {
            Some(found) => found,
            None => {
                let found = self.current(key, bucket);
                if found.is_none() {
                    OWED.with_borrow_mut(|owed| {
                        owed.push(OwedChunk {
                            def: self.def.clone(),
                            span: self.span,
                            key,
                            bucket,
                        })
                    });
                }
                self.checked.borrow_mut().insert(key, found.clone());
                found
            }
        };
        *self.last.borrow_mut() = Some((key, found.clone()));
        found
    }

    /// **Chunk `key` as kept, if it is current**: kept from the parts that
    /// reach it now, or folded two buckets into one from the two finer
    /// chunks under it, both current, and kept so.
    fn current(&self, key: ChunkKey, bucket: f64) -> Option<Buckets> {
        let finer = [0, 1].map(|side| ChunkKey {
            level: key.level - 1,
            chunk: key.chunk * 2 + side,
            ..key
        });
        // **nothing is hashed for what is not kept**: a first view keeps
        // nothing, and checks nothing
        let (whole, halves) = KEPT.with_borrow(|kept| {
            (
                kept.chunks.contains_key(&key),
                finer.iter().all(|f| kept.chunks.contains_key(f)),
            )
        });
        if !whole && !halves {
            return None;
        }
        let (a, b) = key.span(bucket);
        let hash = self.span_hash(a, b);
        if whole {
            let kept = KEPT.with_borrow_mut(|kept| {
                let clock = kept.clock;
                let chunk = kept.chunks.get_mut(&key).filter(|c| c.hash == hash)?;
                chunk.used = clock;
                Some(chunk.buckets.clone())
            });
            if kept.is_some() || !halves {
                return kept;
            }
        }
        let mid = (a + b) * 0.5;
        let hashes = [(a, mid), (mid, b)].map(|(x, y)| self.span_hash(x, y));
        let folded: Option<Vec<(f32, f32)>> = KEPT.with_borrow(|kept| {
            let mut out = Vec::with_capacity(CHUNK as usize);
            for (finer, hash) in finer.iter().zip(hashes) {
                let chunk = kept.chunks.get(finer).filter(|c| c.hash == hash)?;
                out.extend(
                    chunk
                        .buckets
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|[x, y]| (x.0.min(y.0), x.1.max(y.1))),
                );
            }
            Some(out)
        });
        let buckets: Buckets = folded?.into();
        keep(key, hash, buckets.clone());
        Some(buckets)
    }

    /// **Chunk `key` summed from its parts** and kept, with the hash of the
    /// parts it was summed from: what a window does with a chunk owed.
    fn sum_chunk(&self, key: ChunkKey, bucket: f64) {
        let (a, b) = key.span(bucket);
        let hash = self.span_hash(a, b);
        let buckets: Buckets = (0..CHUNK)
            .map(|i| {
                let s = a + i as f64 * bucket;
                let near = self.near_range(s, s + bucket);
                self.direct(key.ch, bucket, s, s + bucket, near)
            })
            .collect();
        keep(key, hash, buckets);
    }

    /// **What the parts that reach `[a, b)` are**, as one hash: each one's
    /// ([`part_hash`]) and, for a group, what of its own parts reach the
    /// span.
    fn span_hash(&self, a: f64, b: f64) -> u64 {
        if self.hashes.borrow().is_none() {
            let made = self.parts.iter().map(part_hash).collect();
            *self.hashes.borrow_mut() = Some(made);
        }
        let mut h = DefaultHasher::new();
        let hashes = self.hashes.borrow();
        let hashes = hashes.as_deref().unwrap_or_default();
        for i in self.near_range(a, b) {
            let part = &self.parts[i];
            let Some((x, y)) = part.def.source_span(a, b) else {
                continue;
            };
            h.write_u64(hashes[i]);
            if let Trace::Sum(inner) = &part.trace {
                h.write_u64(inner.span_hash(x, y));
            }
        }
        h.finish()
    }

    /// **The row's sample at `s`**: each part's there, at its gain, summed.
    pub fn at(&self, ch: usize, s: f64) -> f32 {
        let mut sum = 0.0;
        for part in self.near(s, s) {
            if s < part.def.from || s >= part.def.to {
                continue;
            }
            let Some(c) = part.def.channel(ch, part.trace.channels()) else {
                continue;
            };
            let at = part.def.source_at(s);
            let g = part.def.level_on(ch) * part.def.gain.as_ref().map_or(1.0, |g| g.at(at));
            sum += part.trace.at(c, at) * g;
        }
        sum
    }
}

/// **Keeps chunk `key`**, summed from the parts `hash` says.
fn keep(key: ChunkKey, hash: u64, buckets: Buckets) {
    KEPT.with_borrow_mut(|kept| {
        kept.make_room();
        kept.clock += 1;
        let used = kept.clock;
        kept.chunks.insert(
            key,
            Chunk {
                hash,
                used,
                buckets,
            },
        );
    });
}

/// **What a part is, as a hash**: what it reads (a take by its slot and the
/// stamp of its samples, a group by its key), where it is on the row, how it
/// reads its source and at what gain -- everything a column of it depends
/// on but a group's own parts, which [`Sum::span_hash`] adds.
fn part_hash(part: &Part) -> u64 {
    let mut h = DefaultHasher::new();
    let def = part.def;
    match &def.source {
        SumSource::Take(key) => {
            (0u8, key, part.trace.stamp()).hash(&mut h);
        }
        SumSource::Group(group) => (1u8, group.key).hash(&mut h),
    }
    for v in [def.from, def.to, def.origin, def.rate] {
        v.to_bits().hash(&mut h);
    }
    let image = def.image.map(|sides| sides.map(f32::to_bits));
    (def.level.to_bits(), image, &def.route, def.channels).hash(&mut h);
    if let Some(gain) = &def.gain {
        let env = &gain.envelope;
        for v in [gain.origin, gain.per_frame, env.dur] {
            v.to_bits().hash(&mut h);
        }
        for edge in [env.fade_in, env.fade_out] {
            edge.map(|e| (e.length.to_bits(), e.shape, e.curve.to_bits()))
                .hash(&mut h);
        }
        env.level.to_bits().hash(&mut h);
        for p in env.curve.iter().flatten() {
            (
                p.time.to_bits(),
                p.value.to_bits(),
                p.shape,
                p.curve.to_bits(),
            )
                .hash(&mut h);
        }
    }
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(key: i64, from: f64, to: f64) -> SumPart {
        SumPart {
            source: SumSource::Take(key),
            from,
            to,
            origin: 0.0,
            rate: 1.0,
            level: 1.0,
            image: None,
            gain: None,
            route: None,
            channels: 1,
        }
    }

    /// **A group's column is its parts' summed, and a group inside it is
    /// read once**: two takes overlapping add their peaks where they meet,
    /// and the outer group reads the inner one's column from the memo.
    #[test]
    fn a_sum_adds_its_parts_columns_and_reads_a_nested_group_once() {
        let a: Vec<f32> = vec![0.5; 100];
        let b: Vec<f32> = vec![-0.25; 100];
        let take = |key: i64| match key {
            1 => Some(Trace::samples(&a, 1)),
            2 => Some(Trace::samples(&b, 1)),
            _ => None,
        };
        let inner = Arc::new(SumDef {
            key: -2,
            parts: vec![part(2, 50.0, 150.0)],
            nested: true,
        });
        let outer = Arc::new(SumDef {
            key: -1,
            nested: false,
            parts: vec![
                part(1, 0.0, 100.0),
                SumPart {
                    source: SumSource::Group(inner.clone()),
                    origin: 0.0,
                    ..part(0, 0.0, 150.0)
                },
            ],
        });
        // the inner group's own part reads its take from where it starts
        let columns = Columns::default();
        let sum = Sum::resolve(&outer, (0.0, 150.0), &take, &columns, 0);
        assert_eq!(sum.frames(), 150);
        assert_eq!(sum.column(0, 10.0, 0.0, 10.0), (0.5, 0.5));
        let (lo, hi) = sum.column(0, 10.0, 60.0, 70.0);
        assert!((lo - 0.25).abs() < 1e-6 && (hi - 0.25).abs() < 1e-6);
        assert_eq!(sum.column(0, 10.0, 120.0, 130.0), (-0.25, -0.25));
        // the nested group's column was kept for its own row
        assert!(
            columns
                .borrow()
                .contains_key(&(-2, 0, 60f64.to_bits(), 70f64.to_bits()))
        );
        assert!((sum.at(0, 75.0) - 0.25).abs() < 1e-6);
        assert!(
            !columns.borrow().keys().any(|k| k.0 == -1),
            "a group no group holds keeps nothing"
        );
        // **a column asks the parts near it**, not every part of the row:
        // a hundred boxes in a row, and a column inside one meets that one
        let row: Vec<SumPart> = (0..100)
            .map(|i| part(1, i as f64 * 10.0, i as f64 * 10.0 + 10.0))
            .collect();
        let long = Arc::new(SumDef {
            key: -3,
            nested: false,
            parts: row,
        });
        let many = Sum::resolve(&long, (0.0, 1000.0), &take, &columns, 0);
        assert_eq!(many.parts.len(), 100);
        assert!(many.near(502.0, 504.0).len() <= 2);
        assert_eq!(many.column(0, 1.0, 502.0, 504.0), (0.5, 0.5));
        // a span that meets only the first take resolves only it
        assert_eq!(
            Sum::resolve(&outer, (0.0, 20.0), &take, &columns, 0)
                .parts
                .len(),
            2
        );
        assert_eq!(
            Sum::resolve(&outer, (110.0, 150.0), &take, &columns, 0)
                .parts
                .len(),
            1
        );
    }

    /// **A draw reads what is kept and sums nothing; the window sums what
    /// it owes after it**: a first draw is the parts' sum and leaves its
    /// chunk owed, a fill keeps it, and the next draw reads the kept buckets
    /// (a take written in place, under the same stamp, does not reach them);
    /// a part at another level is a new hash, read directly again; a level
    /// out is folded from the one under it by the draw itself; a column
    /// meeting few parts owes nothing.
    #[test]
    fn a_draw_reads_what_is_kept_and_the_window_sums_what_it_owes() {
        let mut take_a: Vec<f32> = vec![0.25; 1024];
        let five = |level: f32| {
            Arc::new(SumDef {
                key: -9,
                nested: false,
                parts: (0..5)
                    .map(|i| SumPart {
                        level,
                        ..part(1, 0.0, 1024.0 + i as f64)
                    })
                    .collect(),
            })
        };
        let draw_at = |take_a: &[f32], def: &Arc<SumDef>, per_px: f64, at: f64| {
            let take = |_: i64| Some(Trace::samples(take_a, 1));
            let columns = Columns::default();
            let sum = Sum::resolve(def, (0.0, 1024.0), &take, &columns, 77);
            sum.column(0, per_px, at, at + per_px)
        };
        let draw =
            |take_a: &[f32], def: &Arc<SumDef>, per_px: f64| draw_at(take_a, def, per_px, 256.0);
        let fill = |take_a: &[f32], owed: &mut Vec<OwedChunk>| {
            owe(owed, take_owed());
            let take = |_: i32, _: i64| Some(Trace::samples(take_a, 1));
            while fill_owed(owed, &take, 64) {}
        };
        let mut owed = Vec::new();
        let def = five(1.0);
        assert_eq!(
            draw(&take_a, &def, 16.0),
            (1.25, 1.25),
            "five parts at a quarter"
        );
        assert_eq!(
            OWED.with_borrow(Vec::len),
            1,
            "the chunk is owed, not summed"
        );
        // the chunk before it, which a level out folds with it
        assert_eq!(draw_at(&take_a, &def, 16.0, 0.0), (1.25, 1.25));
        fill(&take_a, &mut owed);
        assert!(owed.is_empty());
        take_a.iter_mut().for_each(|v| *v = 0.5);
        assert_eq!(
            draw(&take_a, &def, 16.0),
            (1.25, 1.25),
            "the next draw reads what is kept"
        );
        assert!(take_owed().is_empty());
        assert_eq!(
            draw(&take_a, &five(0.25), 16.0),
            (0.625, 0.625),
            "a part at another level is read directly"
        );
        assert_eq!(take_owed().len(), 1, "and owed");
        // **a level out is folded from the one under it**, kept as it was
        assert_eq!(
            draw(&take_a, &def, 32.0),
            (1.25, 1.25),
            "folded from the finer"
        );
        assert!(take_owed().is_empty());
        // few parts: read directly, nothing owed
        let three = Arc::new(SumDef {
            key: -9,
            nested: false,
            parts: (0..3).map(|_| part(1, 0.0, 1024.0)).collect(),
        });
        assert_eq!(draw(&take_a, &three, 16.0), (1.5, 1.5));
        assert!(take_owed().is_empty());
    }
}
