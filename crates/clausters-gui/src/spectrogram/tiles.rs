//! **A stored spectrogram cut into tiles**: what a view shows of it, what it
//! has of that, and what it is owed.
//!
//! A tile is [`COLUMNS`] columns of one level of the transform by a quarter
//! of its bins ([`Grid::rows`]), at a fixed place of a grid laid over the
//! whole take, so the one under a second of the take is the same tile
//! whichever view asks for it: a pan brings the tiles it uncovers and no
//! other, going back to where a view was brings none, and a view of the low
//! kilohertz never brings the bins over them.
//!
//! A level's columns stand for twice the frames of the level's under it, so
//! a view is drawn at about a column to the pixel however far it is zoomed
//! out, and a tile that is not here yet is drawn from the finest level over
//! it that is ([`Index::draw`]).
//!
//! No device and no window here: what goes on the card is decided and
//! counted in this file, and written by [`super::SpectrogramView`].

use std::collections::HashMap;
use std::ops::Range;

use clausters_core::analysis::{spectra, stft::Stft};

/// The columns of a tile, a power of two so that a tile lies inside one tile
/// of every level over it.
pub const COLUMNS: usize = 256;

/// How many tiles a transform's bins are cut into: a view of the low octave
/// or two reads a quarter of them, and a whole axis four tiles a stretch
/// rather than sixteen.
pub const BANDS: usize = 4;

/// The fewest bins a tile holds: a short window's are not worth cutting.
const MIN_ROWS: usize = 64;

/// The most tiles a view is drawn from at one level, and the most it is owed
/// at once: with the whole take's ([`WHOLE_TILES`] stretches of [`BANDS`])
/// they fit the layers every device has ([`MAX_LAYERS`]), so a view is never
/// owed a tile that would take the place of another it needs.
pub const ROOM: usize = 224;

/// The most tiles the whole take is kept in, across.
const WHOLE_TILES: usize = 4;

/// A map's entry for a tile nothing held can draw.
pub const MISSING: u32 = u32::MAX;

/// What a view keeps of a take beyond what it shows, in bytes a channel:
/// four minutes of the low quarter of a 2048 window's bins every 512.
const KEPT_BYTES: usize = 8 << 20;

/// The most layers an array texture has on every device drawn on.
const MAX_LAYERS: u32 = 256;

/// **What a transform's tiles are laid over**: the analysis its columns come
/// from, and the take they cover.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub window: usize,
    /// The hop between two columns of level 0.
    pub hop: usize,
    pub wintype: i32,
    pub sample_rate: f32,
    /// The length of the take, in frames.
    pub total: usize,
    /// The frame column 0 starts at: `0`, or where a run of the take begins.
    pub origin: usize,
    /// The columns of level 0.
    pub frames: usize,
}

/// **One tile**: a level, and its place in time and in frequency.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Tile {
    pub level: usize,
    pub column: usize,
    pub band: usize,
}

/// **A run of tiles side by side**: from one to before another of a level,
/// and of the bands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub level: usize,
    pub tiles: (usize, usize),
    pub bands: (usize, usize),
}

impl Run {
    /// Whether it has a tile of `other`.
    pub fn meets(&self, other: &Run) -> bool {
        let across = |a: (usize, usize), b: (usize, usize)| a.0 < b.1 && b.0 < a.1;
        self.level == other.level
            && across(self.tiles, other.tiles)
            && across(self.bands, other.bands)
    }

    /// Its tiles.
    pub fn each(self) -> impl Iterator<Item = Tile> {
        (self.tiles.0..self.tiles.1).flat_map(move |column| {
            (self.bands.0..self.bands.1).map(move |band| Tile {
                level: self.level,
                column,
                band,
            })
        })
    }
}

/// **What a view shows of a take**: the frames across it, its width in
/// pixels, and the bins its height reads.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub start: f64,
    pub len: f64,
    pub width: f64,
    pub bins: Range<usize>,
}

/// **When the whole take is asked**, at the level that fits a few tiles
/// ([`Grid::overview`]): what is drawn wherever nothing finer is here yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whole {
    /// Ahead of the view: read from a summary, or the take was edited and
    /// what the view has is of the take it was.
    First,
    /// Once the view and what is beside it are here.
    Last,
    /// Only by a view that shows it: it reads and analyzes all of the take.
    Never,
}

impl Grid {
    /// The grid of an analysis (a window, the hop between windows, `0` for
    /// half of one, and their shape) over a whole take.
    pub fn of_take(
        (window, hop, wintype): (usize, usize, i32),
        sample_rate: f32,
        total: usize,
    ) -> Self {
        let hop = if hop == 0 { window / 2 } else { hop }.max(1);
        Self {
            window,
            hop,
            wintype,
            sample_rate,
            total,
            origin: 0,
            frames: total.div_ceil(hop).max(1),
        }
    }

    /// The grid of a transform held in memory.
    pub fn of_stft(stft: &Stft) -> Self {
        Self {
            window: stft.window_size(),
            hop: stft.hop(),
            wintype: stft.analysis().1,
            sample_rate: stft.sample_rate(),
            total: stft.total_samples(),
            origin: stft.origin(),
            frames: stft.n_frames().max(1),
        }
    }

    pub fn bins(&self) -> usize {
        (self.window / 2).max(1)
    }

    /// The bins of a tile.
    pub fn rows(&self) -> usize {
        self.bins()
            .div_ceil(BANDS)
            .max(MIN_ROWS)
            .min(self.bins())
            .max(1)
    }

    /// How many tiles the bins are cut into.
    pub fn bands(&self) -> usize {
        self.bins().div_ceil(self.rows())
    }

    /// The bytes of a tile.
    pub fn tile_bytes(&self) -> usize {
        COLUMNS * self.rows()
    }

    /// The frames a column of level `level` stands for.
    pub fn hop_at(&self, level: usize) -> usize {
        self.hop << level
    }

    /// The columns of level `level`.
    pub fn columns(&self, level: usize) -> usize {
        self.frames.div_ceil(1 << level).max(1)
    }

    /// The tiles across level `level`.
    pub fn tiles(&self, level: usize) -> usize {
        self.columns(level).div_ceil(COLUMNS)
    }

    /// The highest level: the first that fits one tile.
    pub fn levels(&self) -> usize {
        (0..).find(|&l| self.columns(l) <= COLUMNS).unwrap_or(0)
    }

    /// **Whether every file has these columns summarized beside its peaks**
    /// (`clausters_core::analysis::spectra`), so the whole take is read from
    /// there with no sample.
    pub fn summarized(&self) -> bool {
        self.analysis() == (spectra::WINDOW, spectra::HOP, 0)
    }

    /// **The level the whole take is kept at under a view**: the first that
    /// fits [`WHOLE_TILES`], at which a column is a few pixels of a window
    /// showing all of it; and where the files have it summarized no finer
    /// than their summary, which a narrower column is not read from.
    pub fn overview(&self) -> usize {
        let finest = if self.summarized() {
            spectra::COLUMN_FRAMES
        } else {
            0
        };
        (0..self.levels())
            .find(|&l| self.tiles(l) <= WHOLE_TILES && self.hop_at(l) >= finest)
            .unwrap_or(self.levels())
    }

    /// Nyquist, in hertz: the top of its frequency axis.
    pub fn nyquist(&self) -> f32 {
        self.sample_rate * 0.5
    }

    /// The bytes a summary of the analysis takes over `channels` channels
    /// of the take: its columns, and as much again of the levels over them.
    pub fn summary_bytes(&self, channels: usize) -> u64 {
        2 * (self.frames * self.bins() * channels) as u64
    }

    /// The analysis its columns come from.
    pub fn analysis(&self) -> (usize, usize, i32) {
        (self.window, self.hop, self.wintype)
    }

    /// **Where column 0 is drawn from**: the frame its first window starts
    /// at, moved on by half of what a window reaches past its hop. A column's
    /// windows start where it does and reach a window further, so one drawn
    /// from where they start shows what happened up to half a window early --
    /// a click lit the block before the one it is in.
    pub fn drawn_origin(&self) -> f64 {
        self.origin as f64 + self.window.saturating_sub(self.hop) as f64 * 0.5
    }

    /// **The level `shown` is drawn at**: between one and two columns to the
    /// pixel where the transform is that fine, and its own columns where it
    /// is not.
    pub fn level(&self, shown: &Shown) -> usize {
        let per_px = shown.len / shown.width.max(1.0) / self.hop as f64;
        let mut level = if per_px >= 2.0 {
            per_px.log2().floor() as usize
        } else {
            0
        }
        .min(self.levels());
        let bands = self.bands_of(shown).len();
        while level < self.levels() && self.across(level, shown, (0.0, 0.0)).len() * bands > ROOM {
            level += 1;
        }
        level
    }

    /// The tiles `shown` lies over at `level`, and `reach` views past either
    /// edge, a column more on each side, which a smooth picture reads.
    fn across(&self, level: usize, shown: &Shown, reach: (f64, f64)) -> Range<usize> {
        let hop = self.hop_at(level) as f64;
        let last = self.columns(level) - 1;
        let column = |frame: f64| ((frame - self.drawn_origin()) / hop).floor();
        let a = column(shown.start - shown.len * reach.0) - 1.0;
        let b = column(shown.start + shown.len * (1.0 + reach.1)) + 1.0;
        let tile = |c: f64| (c.max(0.0) as usize).min(last) / COLUMNS;
        tile(a)..tile(b) + 1
    }

    /// The bands `shown` lies over.
    fn bands_of(&self, shown: &Shown) -> Range<usize> {
        let last = self.bins() - 1;
        let a = shown.bins.start.min(last) / self.rows();
        let b = shown.bins.end.saturating_sub(1).min(last) / self.rows();
        a..b.max(a) + 1
    }

    /// **What `shown` is drawn from** at its own level.
    pub fn seen(&self, shown: &Shown) -> Run {
        self.around(shown, (0.0, 0.0))
    }

    /// The tiles of `shown` and `reach` views past its edges, as many of
    /// those as there is [`ROOM`] for.
    fn around(&self, shown: &Shown, reach: (f64, f64)) -> Run {
        let level = self.level(shown);
        let bands = self.bands_of(shown);
        let seen = self.across(level, shown, (0.0, 0.0));
        let far = self.across(level, shown, reach);
        let spare = (ROOM / bands.len()).saturating_sub(seen.len());
        let before = (seen.start - far.start).min(spare / 2);
        let after = (far.end - seen.end).min(spare - before);
        Run {
            level,
            tiles: (seen.start - before, seen.end + after),
            bands: (bands.start, bands.end),
        }
    }

    /// The first run of tiles of `run` that `held` has not got.
    fn missing(&self, run: Run, held: &impl Fn(Tile) -> bool) -> Option<Run> {
        let lacks = |column: usize| {
            let mut bands = (run.bands.0..run.bands.1).filter(|&band| {
                !held(Tile {
                    level: run.level,
                    column,
                    band,
                })
            });
            let first = bands.next()?;
            Some((first, bands.last().unwrap_or(first) + 1))
        };
        let (start, mut bands) =
            (run.tiles.0..run.tiles.1).find_map(|c| lacks(c).map(|bands| (c, bands)))?;
        let mut end = start + 1;
        while end < run.tiles.1
            && let Some(more) = lacks(end)
        {
            bands = (bands.0.min(more.0), bands.1.max(more.1));
            end += 1;
        }
        Some(Run {
            level: run.level,
            tiles: (start, end),
            bands,
        })
    }

    /// **The tiles a view is owed next**, or `None` when it has all it wants:
    /// what it shows, reaching `first` past its edges where it moves by
    /// itself, then what lies `far` past them, so a pan at a hand's pace
    /// finds the next tiles here; and the whole take ([`Self::overview`]), by
    /// `whole`. One run at a time, each asked by where the view is by then:
    /// a view that moved on is never owed what it left behind.
    pub fn owed(
        &self,
        shown: &Shown,
        (first, far): ((f64, f64), (f64, f64)),
        whole: Whole,
        held: impl Fn(Tile) -> bool,
    ) -> Option<Run> {
        if shown.len <= 0.0 || shown.width <= 0.0 || self.total == 0 {
            return None;
        }
        let all = || {
            let level = self.overview();
            let run = Run {
                level,
                tiles: (0, self.tiles(level)),
                bands: (0, self.bands()),
            };
            self.missing(run, &held)
        };
        let around = |reach| self.missing(self.around(shown, reach), &held);
        (whole == Whole::First)
            .then(all)
            .flatten()
            .or_else(|| around(first))
            .or_else(|| around(far))
            .or_else(|| (whole == Whole::Last).then(all).flatten())
    }
}

/// **Tiles as they come**: of every channel, for the views of one take.
pub struct Batch {
    pub grid: Grid,
    pub channels: usize,
    /// Each tile's channels in turn, [`Grid::tile_bytes`] each, a row of
    /// [`COLUMNS`] a bin from the lowest. None is a picture not begun.
    pub tiles: Vec<(Tile, Vec<u8>)>,
}

/// A tile on the card, on the same layer of every channel's texture.
struct Held {
    layer: u32,
    /// The last frame that drew it.
    used: u64,
    /// The loudest of each of its rows, its channels in turn.
    loudest: Box<[u8]>,
}

/// **Which tiles are on the card, and on which layer of its textures.**
#[derive(Default)]
pub struct Index {
    held: HashMap<Tile, Held>,
    layers: u32,
    clock: u64,
    /// The tiles the last view looked at and what is beside it take.
    wanted: usize,
}

/// **What a view is drawn from**: the tiles across it at one level, each
/// entry the layer it is read from, how many levels over it that layer's tile
/// is, and the column of that tile its own first falls on ([`entry`]);
/// [`MISSING`] where nothing held is of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drawn {
    pub level: usize,
    /// The first tile across, and how many.
    pub first: usize,
    pub across: usize,
    /// The first band, a row of entries each from there.
    pub band: usize,
    pub map: Vec<u32>,
}

/// A map's entry: `layer`, `over` levels up, from its column `from`.
pub fn entry(layer: u32, over: usize, from: usize) -> u32 {
    layer | (over as u32) << 12 | (from as u32) << 20
}

impl Index {
    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    /// The layers its texture has.
    pub fn layers(&self) -> u32 {
        self.layers
    }

    pub fn holds(&self, tile: Tile) -> bool {
        self.held.contains_key(&tile)
    }

    /// Whether it has the whole of `level`.
    fn holds_level(&self, grid: &Grid, level: usize) -> bool {
        (0..grid.tiles(level)).all(|column| {
            (0..grid.bands()).all(|band| {
                self.holds(Tile {
                    level,
                    column,
                    band,
                })
            })
        })
    }

    /// **The layer `tile` goes on**, its bytes given for what they say of
    /// its rows: its own when it is here, a free one, or that of the tile
    /// longest undrawn once a view's keep is full. The textures need
    /// [`Self::layers`] layers from then on. The whole take's tiles
    /// ([`Grid::overview`]) stay, and so do those of the last view looked at.
    pub fn place(&mut self, grid: &Grid, tile: Tile, bytes: &[u8]) -> u32 {
        let loudest = bytes
            .as_chunks::<COLUMNS>()
            .0
            .iter()
            .map(|row| row.iter().copied().max().unwrap_or(0))
            .collect();
        let used = self.clock;
        if let Some(held) = self.held.get_mut(&tile) {
            held.loudest = loudest;
            held.used = used;
            return held.layer;
        }
        let keep = (KEPT_BYTES / grid.tile_bytes()).max(self.wanted) as u32;
        let taken = self.held.len() as u32;
        let layer = if taken < self.layers {
            // layers are given in order and taken back one for one
            taken
        } else if self.layers < keep.min(MAX_LAYERS) {
            self.layers = (self.layers * 2).clamp(2, MAX_LAYERS);
            taken
        } else {
            let overview = grid.overview();
            let stays = |t: &Tile, h: &Held| t.level == overview || h.used == used;
            let oldest = self
                .held
                .iter()
                .min_by_key(|(t, h)| (stays(t, h), h.used, t.column))
                .map(|(t, _)| *t);
            match oldest.and_then(|t| self.held.remove(&t)) {
                Some(gone) => gone.layer,
                None => 0,
            }
        };
        self.held.insert(
            tile,
            Held {
                layer,
                used,
                loudest,
            },
        );
        layer
    }

    /// The finest tile here that `tile` is drawn from: itself, or the one
    /// over it, with how many levels over it and the column it starts at.
    fn found(&self, grid: &Grid, tile: Tile) -> Option<(Tile, usize, usize)> {
        (0..=grid.levels().saturating_sub(tile.level)).find_map(|over| {
            let first = (tile.column * COLUMNS) >> over;
            let from = Tile {
                level: tile.level + over,
                column: first / COLUMNS,
                band: tile.band,
            };
            self.holds(from).then_some((from, over, first % COLUMNS))
        })
    }

    /// **`shown` is what the view shows now**: the tiles it is drawn from
    /// are the last to be let go of, and the keep is as large as it and what
    /// is beside it take.
    pub fn look(&mut self, grid: &Grid, shown: &Shown) {
        self.clock += 1;
        let seen = grid.seen(shown);
        let bands = seen.bands.1 - seen.bands.0;
        self.wanted = 3 * (seen.tiles.1 - seen.tiles.0 + 1) * bands
            + grid.tiles(grid.overview()) * grid.bands();
        for tile in seen.each() {
            if let Some((from, ..)) = self.found(grid, tile)
                && let Some(held) = self.held.get_mut(&from)
            {
                held.used = self.clock;
            }
        }
    }

    /// **What `shown` is drawn from**: each tile across it, or the finest
    /// over it that is here.
    pub fn draw(&self, grid: &Grid, shown: &Shown) -> Drawn {
        let seen = grid.seen(shown);
        let across = seen.tiles.1 - seen.tiles.0;
        let mut map = vec![MISSING; across * (seen.bands.1 - seen.bands.0)];
        for tile in seen.each() {
            if let Some((from, over, at)) = self.found(grid, tile) {
                map[(tile.band - seen.bands.0) * across + tile.column - seen.tiles.0] =
                    entry(self.held[&from].layer, over, at);
            }
        }
        Drawn {
            level: seen.level,
            first: seen.tiles.0,
            across,
            band: seen.bands.0,
            map,
        }
    }

    /// **The loudest each bin of channel `channel` is** over the whole take,
    /// read at the level it is kept at where all of it is here, and over
    /// every tile that is where not.
    pub fn loudest(&self, grid: &Grid, channel: usize) -> Vec<u8> {
        let overview = grid.overview();
        let whole = self.holds_level(grid, overview);
        let rows = grid.rows();
        let mut loudest = vec![0u8; grid.bins()];
        for (tile, held) in &self.held {
            if whole && tile.level != overview {
                continue;
            }
            let of = &held.loudest[channel * rows..(channel + 1) * rows];
            for (row, m) in loudest[tile.band * rows..].iter_mut().zip(of) {
                *row = (*row).max(*m);
            }
        }
        loudest
    }
}

/// **A tile of a transform held in memory**, whose pyramid is built where the
/// tile is of a level over its own.
pub fn cut(stft: &Stft, grid: &Grid, tile: Tile) -> Vec<u8> {
    let rows = grid.rows();
    let from = tile.band * rows;
    let height = rows.min(grid.bins() - from);
    let mut bytes = vec![0u8; grid.tile_bytes()];
    let mut column = vec![0u8; grid.bins()];
    let first = tile.column * COLUMNS;
    for x in 0..COLUMNS.min(grid.columns(tile.level).saturating_sub(first)) {
        stft.level_column(tile.level, first + x, &mut column);
        for (row, m) in column[from..from + height].iter().enumerate() {
            bytes[row * COLUMNS + x] = *m;
        }
    }
    bytes
}

#[cfg(test)]
mod tests;
