//! **A spectrogram's tiles**, asked of a list.
//!
//! A take that is a list of segments over files is never read whole, so its
//! spectrogram is never analyzed whole either: a view asks for the tiles it
//! lies over and does not hold ([`crate::spectrogram::tiles`]), a run of them
//! at a time, and is handed each as its columns come. What it costs is the
//! tiles a view uncovers, whatever the take's length.
//!
//! The conversation is the summary walks' (`super::fetch`): one request out
//! at a time per view, each from where the last answer ended.
//!
//! **An ask is let go once nothing of it is what its view is owed next**:
//! its next answer asks for no more of it, and the view asks for where it is
//! by then. What came of it stays, since a tile is a tile wherever the view
//! went, so a view that moves without stopping is still handed tiles at the
//! pace they come. One of another analysis, or of a take of another length,
//! is let go with nothing kept: its columns are no picture of what the view
//! shows now.

use clausters_core::wire::osc::{OscMessage, OscType};

use crate::host::widget::element::SlotKey;
use crate::spectrogram::tiles::{Batch, COLUMNS, Grid, Run, Tile};

/// **What a view is owed**: a run of tiles of the grid of its take.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TileRun {
    pub grid: Grid,
    pub run: Run,
    /// Whether the files' summary of the analysis is to be made
    /// (`keep_analysis`).
    pub keep: bool,
    /// **Handed over whole**: they take the place of a picture of another
    /// analysis or of the take before an edit, which a first tile of them
    /// alone would leave dark around it.
    pub together: bool,
}

impl TileRun {
    /// The frame its first column starts at.
    fn start(&self) -> usize {
        self.grid.origin + self.run.tiles.0 * COLUMNS * self.hop()
    }

    fn hop(&self) -> usize {
        self.grid.hop_at(self.run.level)
    }

    /// Its columns, as far as the take has them.
    fn columns(&self) -> usize {
        (self.run.tiles.1 * COLUMNS)
            .min(self.grid.columns(self.run.level))
            .saturating_sub(self.run.tiles.0 * COLUMNS)
    }

    /// Its first bin and how many follow.
    fn bins(&self) -> (usize, usize) {
        let rows = self.grid.rows();
        let first = self.run.bands.0 * rows;
        (
            first,
            (self.run.bands.1 * rows).min(self.grid.bins()) - first,
        )
    }
}

/// What becomes of an ask at its next answer.
#[derive(Clone, Copy, Debug, PartialEq)]
enum LetGo {
    No,
    /// The view is owed something else now: what came of it stays and no
    /// more is asked.
    Moved,
    /// It is of another analysis: nothing of it is kept.
    Another,
}

/// One view's tiles on their way.
struct TilesAsk {
    key: i32,
    def_id: i32,
    widget_id: i32,
    picture: SlotKey,
    owed: TileRun,
    /// The columns that came and are in no tile handed over yet:
    /// column-major and channel-minor, a byte a magnitude.
    got: Vec<u8>,
    channels: usize,
    /// Columns answered so far, and the stretches of tiles handed over.
    answered: usize,
    handed: usize,
    /// Ticks since the request went with no answer.
    stalled: usize,
    let_go: LetGo,
    /// It waits for a summary being made, and holds nothing up meanwhile.
    waiting: bool,
    /// The list it was asked of is another now, under the same key: its
    /// answer is on its way and is nobody's.
    left: bool,
    /// **How far its view is shown to be**, `0..1`, and whether that is a
    /// summary being made: how far the summary is while it waits for one,
    /// and the columns answered otherwise, never less than was shown.
    shown: (f32, bool),
}

impl TilesAsk {
    /// The frame the next answer starts at.
    fn at(&self) -> i64 {
        (self.owed.start() + self.answered * self.owed.hop()) as i64
    }

    fn request(&self) -> OscMessage {
        let grid = &self.owed.grid;
        let (bin, bins) = self.owed.bins();
        OscMessage {
            addr: "/buffer_spectrum".into(),
            args: vec![
                OscType::Int(self.key),
                OscType::Long(self.at()),
                OscType::Int(self.owed.hop() as i32),
                OscType::Int((self.owed.columns() - self.answered) as i32),
                OscType::Int(grid.window as i32),
                OscType::Int(grid.hop as i32),
                OscType::Int(grid.wintype),
                OscType::Int(i32::from(self.owed.keep)),
                OscType::Int(bin as i32),
                OscType::Int(bins as i32),
            ],
        }
    }

    /// **The tiles that are whole and not handed over**, taken from what
    /// came: a stretch once its last column is here, and all of them at the
    /// end where they go together.
    fn whole(&mut self) -> Vec<(Tile, Vec<u8>)> {
        let run = self.owed.run;
        let columns = self.owed.columns();
        let mut out = Vec::new();
        if self.owed.together && self.answered < columns {
            return out;
        }
        while self.handed < run.tiles.1 - run.tiles.0
            && self.answered >= ((self.handed + 1) * COLUMNS).min(columns)
        {
            let n = COLUMNS.min(columns - self.handed * COLUMNS);
            self.cut(run.tiles.0 + self.handed, n, &mut out);
            self.handed += 1;
        }
        out
    }

    /// Cuts the `n` columns at the front of what came into the tiles of
    /// stretch `column`, one a band, a row a bin.
    fn cut(&mut self, column: usize, n: usize, out: &mut Vec<(Tile, Vec<u8>)>) {
        let run = self.owed.run;
        let (rows, tile_bytes) = (self.owed.grid.rows(), self.owed.grid.tile_bytes());
        let (_, bins) = self.owed.bins();
        let per_column = self.channels * bins;
        for band in run.bands.0..run.bands.1 {
            let from = (band - run.bands.0) * rows;
            let height = rows.min(bins - from);
            let mut bytes = vec![0u8; self.channels * tile_bytes];
            for (x, came) in self.got.chunks_exact(per_column).take(n).enumerate() {
                for (channel, tile) in came
                    .chunks_exact(bins)
                    .zip(bytes.chunks_exact_mut(tile_bytes))
                {
                    for (row, m) in channel[from..from + height].iter().enumerate() {
                        tile[row * COLUMNS + x] = *m;
                    }
                }
            }
            let tile = Tile {
                level: run.level,
                column,
                band,
            };
            out.push((tile, bytes));
        }
        self.got.drain(..n * per_column);
    }

    fn done(&self, tiles: Vec<(Tile, Vec<u8>)>) -> TilesDone {
        TilesDone {
            def_id: self.def_id,
            widget_id: self.widget_id,
            picture: self.picture,
            key: self.key,
            batch: Batch {
                grid: self.owed.grid,
                channels: self.channels,
                tiles,
            },
        }
    }
}

/// **Tiles of one view that are whole**; none where an ask was let go, for
/// its view to be drawn and ask for what it shows now.
pub(crate) struct TilesDone {
    pub def_id: i32,
    pub widget_id: i32,
    /// Which of the widget's pictures asked.
    pub picture: SlotKey,
    pub key: i32,
    pub batch: Batch,
}

/// The conversations, one per view.
#[derive(Default)]
pub(crate) struct ColumnAsks {
    asks: Vec<TilesAsk>,
}

impl ColumnAsks {
    /// **Asks for a view's tiles**, or `None` while that view has an ask on
    /// its way, which is let go at its next answer where nothing of it is
    /// what the view is owed now. One that only waits for a summary being
    /// made is let go at once, so the view is not kept from what it shows.
    pub(crate) fn want(
        &mut self,
        key: i32,
        def_id: i32,
        (widget_id, picture): (i32, SlotKey),
        owed: TileRun,
    ) -> Option<OscMessage> {
        if owed.columns() == 0 {
            return None;
        }
        // a view that moved while it waited is where it was in the wait
        let mut shown = (0.0, false);
        let on_way = self.asks.iter().position(|a| {
            !a.left && a.def_id == def_id && a.widget_id == widget_id && a.picture == picture
        });
        if let Some(i) = on_way {
            let ask = &mut self.asks[i];
            ask.let_go = if ask.owed.grid != owed.grid {
                LetGo::Another
            } else if ask.owed.run.meets(&owed.run) {
                LetGo::No
            } else {
                LetGo::Moved
            };
            if !ask.waiting || ask.let_go == LetGo::No {
                return None;
            }
            let was = self.asks.remove(i);
            if was.let_go != LetGo::Another {
                shown = was.shown;
            }
        }
        let ask = TilesAsk {
            key,
            def_id,
            widget_id,
            picture,
            owed,
            got: Vec::new(),
            channels: 0,
            answered: 0,
            handed: 0,
            stalled: 0,
            let_go: LetGo::No,
            waiting: false,
            left: false,
            shown,
        };
        let msg = ask.request();
        self.asks.push(ask);
        Some(msg)
    }

    /// `/buffer_spectrum.reply key start hop window channels bin bins blob`:
    /// the next request of the view it answers, and its tiles that are whole
    /// by it. A reply nobody is waiting for is dropped.
    pub(crate) fn on_reply(&mut self, args: &[OscType]) -> (Option<OscMessage>, Option<TilesDone>) {
        let int = |i: usize| match args.get(i) {
            Some(OscType::Int(n)) => *n as i64,
            Some(OscType::Long(n)) => *n,
            _ => -1,
        };
        let (key, start, hop, window, channels) = (int(0), int(1), int(2), int(3), int(4));
        let band = (int(5), int(6));
        let Some(OscType::Blob(blob)) = args.get(7) else {
            return (None, None);
        };
        let Some(i) = self.asks.iter().position(|a| {
            let (bin, bins) = a.owed.bins();
            i64::from(a.key) == key
                && a.at() == start
                && a.owed.hop() as i64 == hop
                && a.owed.grid.window as i64 == window
                && (bin as i64, bins as i64) == band
        }) else {
            return (None, None);
        };
        if self.asks[i].left {
            self.asks.remove(i);
            return (None, None);
        }
        if self.asks[i].let_go == LetGo::Another {
            let ask = self.asks.remove(i);
            return (None, Some(ask.done(Vec::new())));
        }
        let ask = &mut self.asks[i];
        let channels = channels.max(1) as usize;
        let per_column = channels * ask.owed.bins().1;
        let came = (blob.len() / per_column.max(1)).min(ask.owed.columns() - ask.answered);
        if came == 0 {
            // Nothing came: the run is past the take, or the file is gone.
            // What came before stands; the view asks again if it still wants.
            self.asks.remove(i);
            return (None, None);
        }
        ask.channels = channels;
        ask.got.extend_from_slice(&blob[..came * per_column]);
        ask.answered += came;
        ask.stalled = 0;
        ask.waiting = false;
        let answered = ask.answered as f32 / ask.owed.columns() as f32;
        ask.shown = (ask.shown.0.max(answered), false);
        let tiles = ask.whole();
        if ask.answered < ask.owed.columns() && ask.let_go == LetGo::No {
            let done = (!tiles.is_empty()).then(|| ask.done(tiles));
            return (Some(ask.request()), done);
        }
        let ask = self.asks.remove(i);
        (None, Some(ask.done(tiles)))
    }

    /// **A view's ask waits for a summary being made**
    /// (`/buffer_spectrum.wait key start done total`): it is still under
    /// way, and has got as far as the summary has. Answers whether it was
    /// one of these asks.
    pub(crate) fn on_wait(&mut self, args: &[OscType]) -> bool {
        let int = |i: usize| match args.get(i) {
            Some(OscType::Int(n)) => *n as i64,
            Some(OscType::Long(n)) => *n,
            _ => -1,
        };
        let (key, start, done, total) = (int(0), int(1), int(2), int(3));
        let Some(ask) = self
            .asks
            .iter_mut()
            .find(|a| i64::from(a.key) == key && a.at() == start)
        else {
            return false;
        };
        ask.stalled = 0;
        ask.waiting = true;
        let made = (done.max(0) as f32 / total.max(1) as f32).clamp(0.0, 1.0);
        ask.shown = (made, true);
        true
    }

    /// **How far each view's ask has got**: its window, its widget and
    /// picture, the fraction, and whether it waits for a summary being made.
    pub(crate) fn progress(&self) -> Vec<(i32, (i32, SlotKey), f32, bool)> {
        self.asks
            .iter()
            .filter(|a| !a.left)
            .map(|a| (a.def_id, (a.widget_id, a.picture), a.shown.0, a.shown.1))
            .collect()
    }

    /// One tick of the frame clock: an ask that stopped answering is dropped,
    /// and its view asks again for what it shows by then.
    pub(crate) fn tick(&mut self, stalled_asks: usize) {
        for ask in &mut self.asks {
            ask.stalled += 1;
        }
        self.asks.retain(|a| a.stalled < stalled_asks);
    }

    /// **Lets go of the asks over take `key`, whose list changed.** The key
    /// is the new list's from here on, and an answer names no more than its
    /// key and its span, so the one still on its way is waited for and
    /// dropped: taken for the new list's, it drew the old take over it.
    pub(crate) fn forget(&mut self, key: i32) {
        for ask in self.asks.iter_mut().filter(|a| a.key == key) {
            ask.left = true;
        }
    }

    /// Forgets the asks of a closed window.
    pub(crate) fn drop_def(&mut self, def_id: i32) {
        self.asks.retain(|a| a.def_id != def_id);
    }

    /// Whether anything is on its way.
    pub(crate) fn pending(&self) -> bool {
        self.asks.iter().any(|a| !a.left)
    }

    /// **Whether an ask needs the frame clock** until it is answered. One
    /// that waits for a summary does not: a summary is made for a minute, the
    /// ask is told how far it is as it is made, and asked again after.
    pub(crate) fn clocked(&self) -> bool {
        self.asks.iter().any(|a| !a.left && !a.waiting)
    }
}

#[cfg(test)]
mod tests;
