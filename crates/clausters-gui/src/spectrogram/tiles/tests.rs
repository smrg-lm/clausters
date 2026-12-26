use super::*;

/// Four minutes at 48 kHz, analyzed in windows of 2048 every 512.
fn grid() -> Grid {
    Grid::of_take((2048, 512, 0), 48_000.0, 260 * 48_000)
}

/// `secs` seconds from `at`, `width` pixels wide, over `bins`.
fn shown(at: f64, secs: f64, width: f64, bins: Range<usize>) -> Shown {
    Shown {
        start: at * 48_000.0,
        len: secs * 48_000.0,
        width,
        bins,
    }
}

const HALF: ((f64, f64), (f64, f64)) = ((0.0, 0.0), (0.5, 0.5));

/// **A view as it is drawn and answered**: each run it is owed comes at once.
struct Viewed {
    grid: Grid,
    index: Index,
    asked: usize,
}

impl Viewed {
    fn new(grid: Grid) -> Self {
        Self {
            grid,
            index: Index::default(),
            asked: 0,
        }
    }

    /// Draws `shown` until nothing is owed: the tiles that came for it.
    fn settle(&mut self, shown: &Shown, whole: Whole) -> usize {
        self.settle_reaching(shown, HALF, whole)
    }

    fn settle_reaching(
        &mut self,
        shown: &Shown,
        reach: ((f64, f64), (f64, f64)),
        whole: Whole,
    ) -> usize {
        let before = self.asked;
        for _ in 0..64 {
            self.index.look(&self.grid, shown);
            let held = |tile| self.index.holds(tile);
            let Some(run) = self.grid.owed(shown, reach, whole, held) else {
                return self.asked - before;
            };
            let blank = vec![1u8; self.grid.tile_bytes()];
            for tile in run.each() {
                self.index.place(&self.grid, tile, &blank);
                self.asked += 1;
            }
        }
        panic!("still owed after 64 runs: {shown:?}");
    }
}

/// **A view of the low bins is owed no other**, at the analysis's own hop or
/// about a column to the pixel, whichever is wider.
#[test]
fn a_view_is_owed_the_bands_it_shows_at_the_screens_level() {
    let g = grid();
    assert_eq!((g.rows(), g.bands()), (256, 4));
    let low = shown(100.0, 18.0, 2000.0, 0..174);
    assert_eq!(g.level(&low), 0, "431 frames a pixel, under the hop");
    assert_eq!(g.seen(&low).bands, (0, 1));
    assert_eq!(g.seen(&shown(100.0, 18.0, 2000.0, 0..1024)).bands, (0, 4));
    assert_eq!(g.seen(&shown(100.0, 18.0, 2000.0, 250..260)).bands, (0, 2));
    let all = shown(0.0, 260.0, 2000.0, 0..1024);
    assert_eq!(g.level(&all), 3, "between one and two columns to the pixel");
    let seen = g.seen(&all);
    assert_eq!(seen.tiles, (0, g.tiles(3)));
}

/// **What a gesture brings is the tiles it uncovers.** A pan of a view of 18
/// seconds through four minutes is owed each tile of the band once and the
/// whole take's once, however many steps it took, and a pan inside what is
/// held nothing.
#[test]
fn a_pan_is_owed_each_tile_it_uncovers_once() {
    let g = grid();
    let band = |at: f64| shown(at, 18.0, 2000.0, 0..174);
    let of_level = g.tiles(0);
    let overview = g.tiles(g.overview()) * g.bands();
    for steps in [200, 2_000] {
        let mut view = Viewed::new(g);
        for i in 0..=steps {
            view.settle(&band(242.0 * f64::from(i) / f64::from(steps)), Whole::Last);
        }
        assert_eq!(view.asked, of_level + overview, "in {steps} steps");
        let back = (0..=steps).rev().fold(0, |n, i| {
            n + view.settle(&band(242.0 * f64::from(i) / f64::from(steps)), Whole::Last)
        });
        assert_eq!(back, 0, "and going back over it brings nothing");
    }
    let mut view = Viewed::new(g);
    view.settle(&band(100.0), Whole::Never);
    assert_eq!(view.settle(&band(100.5), Whole::Never), 0, "half a second");
    let more = view.settle(&shown(100.5, 18.0, 2000.0, 0..1024), Whole::Never);
    assert!(more > 0, "a vertical zoom out asks for the bands it shows");
}

/// **A view is never owed a tile that takes the place of one it needs**: any
/// size of view, on every reach, settles, so one at rest asks for nothing.
#[test]
fn a_view_of_any_size_comes_to_rest() {
    let ahead = ((0.0, 0.5), (0.0, 2.0));
    for (window, hop) in [(2048, 512), (4096, 256), (256, 32), (1024, 512)] {
        let g = Grid::of_take((window, hop, 0), 48_000.0, 1_800 * 48_000);
        for width in [300.0, 1500.0, 3840.0, 7680.0] {
            for secs in [0.01, 1.0, 17.0, 90.0, 1_000.0, 1_800.0] {
                for reach in [HALF, ahead] {
                    let mut view = Viewed::new(g);
                    for at in [0.0, 400.0, 400.0 + secs, 1_700.0] {
                        let shown = shown(at, secs, width, 0..g.bins());
                        view.settle_reaching(&shown, reach, Whole::First);
                        assert!(view.index.layers() <= MAX_LAYERS);
                        let drawn = view.index.draw(&g, &shown);
                        assert_eq!(drawn.level, g.level(&shown));
                        assert!(drawn.map.len() <= ROOM, "{}", drawn.map.len());
                        // each at its own level: no coarser one stands in
                        assert!(drawn.map.iter().all(|e| e >> 12 == 0), "{shown:?}");
                    }
                }
            }
        }
    }
}

/// **What a view is owed comes in the order it is seen**: the view, what is
/// beside it, then the whole take; and the whole take ahead of all where it
/// is read from a summary or was edited.
#[test]
fn the_view_comes_first_and_the_whole_take_where_it_is_cheap() {
    let g = grid();
    let view = shown(100.0, 18.0, 2000.0, 0..174);
    let none = |_: Tile| false;
    let run = g.owed(&view, HALF, Whole::Last, none).unwrap();
    assert_eq!(run, g.seen(&view));
    let run = g.owed(&view, HALF, Whole::First, none).unwrap();
    assert_eq!((run.level, run.tiles.0), (g.overview(), 0));
    assert_eq!(run.bands, (0, g.bands()), "every band of it");
    let seen = |tile: Tile| g.seen(&view).each().any(|t| t == tile);
    let run = g.owed(&view, HALF, Whole::Never, seen).unwrap();
    assert!(run.tiles.0 < g.seen(&view).tiles.0, "then beside it");
    // a take the files have summarized is kept no finer than their summary
    let summed = Grid::of_take((1024, 0, 0), 48_000.0, 260 * 48_000);
    assert!(summed.summarized());
    assert!(summed.hop_at(summed.overview()) >= spectra::COLUMN_FRAMES);
}

/// **A tile that is not here is drawn from the finest over it that is**, at
/// the column it starts at there, and from itself once it comes.
#[test]
fn a_missing_tile_is_drawn_from_the_one_over_it() {
    let g = grid();
    let view = shown(100.0, 18.0, 2000.0, 0..174);
    let mut index = Index::default();
    index.look(&g, &view);
    assert!(index.draw(&g, &view).map.iter().all(|&e| e == MISSING));
    let blank = vec![0u8; g.tile_bytes()];
    let level = g.overview();
    for column in 0..g.tiles(level) {
        let tile = Tile {
            level,
            column,
            band: 0,
        };
        index.place(&g, tile, &blank);
    }
    let drawn = index.draw(&g, &view);
    for (i, e) in drawn.map.iter().enumerate() {
        let first = ((drawn.first + i) * COLUMNS) >> level;
        let layer = (first / COLUMNS) as u32;
        assert_eq!(*e, entry(layer, level, first % COLUMNS));
    }
    let own = Tile {
        level: 0,
        column: drawn.first,
        band: 0,
    };
    let layer = index.place(&g, own, &blank);
    assert_eq!(index.draw(&g, &view).map[0], entry(layer, 0, 0));
}

/// **A tile cut of a transform is its columns**, a row a bin, of its own
/// level or of one over it, and dark past the last.
#[test]
fn a_tile_is_cut_from_the_transforms_columns() {
    let samples: Vec<f32> = (0..200_000).map(|i| (i as f32 * 0.07).sin()).collect();
    let mut stft = Stft::compute(&samples, 1024, 256, 48_000.0);
    stft.build_pyramid();
    let g = Grid::of_stft(&stft);
    assert_eq!((g.frames, g.levels()), (stft.n_frames(), stft.levels()));
    let mut column = vec![0u8; g.bins()];
    for (level, tile, band) in [(0, 1, 0), (0, 3, 2), (1, 0, 1)] {
        let bytes = cut(
            &stft,
            &g,
            Tile {
                level,
                column: tile,
                band,
            },
        );
        for x in 0..COLUMNS {
            let at = tile * COLUMNS + x;
            if at < g.columns(level) {
                stft.level_column(level, at, &mut column);
            } else {
                column.fill(0);
            }
            for row in 0..g.rows() {
                assert_eq!(bytes[row * COLUMNS + x], column[band * g.rows() + row]);
            }
        }
    }
}

/// **The loudest of each bin is the whole take's where it is here**, a
/// channel at a time, so a zoom does not change how loud a band looks.
#[test]
fn the_loudest_is_the_whole_takes() {
    let g = grid();
    let mut index = Index::default();
    let tile = |level: usize, column: usize, band: usize| Tile {
        level,
        column,
        band,
    };
    let of = |left: u8, right: u8| {
        let mut bytes = vec![left; g.tile_bytes()];
        bytes.extend(vec![right; g.tile_bytes()]);
        bytes
    };
    index.place(&g, tile(0, 7, 1), &of(200, 90));
    assert_eq!(index.loudest(&g, 0)[g.rows()], 200);
    assert_eq!(index.loudest(&g, 1)[g.rows()], 90);
    assert_eq!(index.loudest(&g, 0)[0], 0);
    let level = g.overview();
    for column in 0..g.tiles(level) {
        for band in 0..g.bands() {
            index.place(&g, tile(level, column, band), &of(100, 60));
        }
    }
    assert!(index.loudest(&g, 0).iter().all(|&m| m == 100));
    assert!(index.loudest(&g, 1).iter().all(|&m| m == 60));
}
