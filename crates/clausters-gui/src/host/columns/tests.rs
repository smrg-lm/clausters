use super::*;

const VIEW: (i32, SlotKey) = (7, SlotKey::SELF);

/// Tiles `tiles` of the lowest band of the finest level of a stereo take, ten
/// tiles and a half long, analyzed in windows of 256 every 100.
fn run(tiles: (usize, usize)) -> TileRun {
    let grid = Grid::of_take((256, 100, 0), 48_000.0, (10 * COLUMNS + COLUMNS / 2) * 100);
    TileRun {
        grid,
        run: Run {
            level: 0,
            tiles,
            bands: (0, 1),
        },
        keep: false,
        together: false,
    }
}

/// `columns` columns from column `from`, every magnitude `value`.
fn reply(from: usize, columns: usize, value: u8) -> Vec<OscType> {
    vec![
        OscType::Int(-2),
        OscType::Long((from * 100) as i64),
        OscType::Int(100),
        OscType::Int(256),
        OscType::Int(2),
        OscType::Int(0),
        OscType::Int(64),
        OscType::Blob(vec![value; columns * 2 * 64]),
    ]
}

/// The first tile and how many each of `done` is.
fn tiles(done: Option<TilesDone>) -> Vec<usize> {
    done.map_or(Vec::new(), |d| {
        d.batch.tiles.iter().map(|(t, _)| t.column).collect()
    })
}

/// **A view is handed each tile as its last column comes**, and the next
/// columns are asked from where the last answer ended, of its bins alone.
#[test]
fn a_views_tiles_are_handed_over_as_each_is_whole() {
    let mut asks = ColumnAsks::default();
    let ask = asks.want(-2, 1, VIEW, run((2, 5))).expect("asked");
    assert_eq!(ask.args[1], OscType::Long(2 * 256 * 100));
    assert_eq!(ask.args[3], OscType::Int(3 * 256));
    assert_eq!(ask.args[8..], [OscType::Int(0), OscType::Int(64)]);
    assert!(asks.want(-2, 1, VIEW, run((2, 5))).is_none(), "on its way");
    let (next, done) = asks.on_reply(&reply(512, 300, 9));
    let next = next.expect("the rest is asked for");
    assert_eq!(next.args[1], OscType::Long(812 * 100));
    assert_eq!(next.args[3], OscType::Int(3 * 256 - 300));
    let done = done.expect("the first tile");
    assert_eq!((done.def_id, done.widget_id), (1, 7));
    assert_eq!((done.batch.channels, done.batch.tiles.len()), (2, 1));
    let (tile, bytes) = &done.batch.tiles[0];
    assert_eq!((tile.level, tile.column, tile.band), (0, 2, 0));
    assert_eq!(bytes, &vec![9u8; 2 * 256 * 64]);
    let (next, done) = asks.on_reply(&reply(812, 468, 0));
    assert!(next.is_none());
    let done = done.expect("the others");
    let bytes = &done.batch.tiles[0].1;
    // the columns that came before it and after, in one row
    assert_eq!((bytes[43], bytes[44]), (9, 0));
    assert_eq!(tiles(Some(done)), [3, 4]);
    assert!(!asks.pending());
}

/// A bin is a row, a channel after the other, and the last tile of a take is
/// dark past its last column.
#[test]
fn a_tile_is_a_row_a_bin_and_dark_past_the_take() {
    let mut asks = ColumnAsks::default();
    asks.want(-2, 1, VIEW, run((10, 11))).expect("asked");
    let mut args = reply(2560, 128, 0);
    let mut blob = Vec::new();
    for column in 0..128u8 {
        for channel in 0..2u8 {
            blob.extend((0..64u8).map(|bin| column ^ (channel << 7) ^ bin));
        }
    }
    args[7] = OscType::Blob(blob);
    let (next, done) = asks.on_reply(&args);
    assert!(next.is_none(), "the take ends in it");
    let bytes = &done.unwrap().batch.tiles[0].1;
    let at = |channel: usize, bin: usize, x: usize| bytes[(channel * 64 + bin) * 256 + x];
    assert_eq!(at(0, 5, 100), 100 ^ 5);
    assert_eq!(at(1, 63, 7), 7 ^ 128 ^ 63);
    assert_eq!(at(1, 63, 128), 0);
}

/// **An ask of what the view left is let go at its next answer**: the tile
/// that answer completes is kept, no more is asked, and the view asks for
/// where it is. One it still lies over is carried on.
#[test]
fn an_ask_the_view_left_is_let_go_and_what_came_is_kept() {
    let mut asks = ColumnAsks::default();
    asks.want(-2, 1, VIEW, run((0, 3))).expect("asked");
    assert!(asks.want(-2, 1, VIEW, run((2, 5))).is_none());
    let (next, _) = asks.on_reply(&reply(0, 100, 1));
    assert!(next.is_some(), "a tile of it is still what is owed");
    assert!(asks.want(-2, 1, VIEW, run((6, 9))).is_none(), "on its way");
    let (next, done) = asks.on_reply(&reply(100, 200, 1));
    assert!(next.is_none(), "nothing more asked");
    assert_eq!(tiles(done), [0], "what was whole");
    assert!(asks.want(-2, 1, VIEW, run((6, 9))).is_some());
    // left and come back to before the answer: carried on
    assert!(asks.want(-2, 1, VIEW, run((0, 2))).is_none());
    assert!(asks.want(-2, 1, VIEW, run((8, 9))).is_none());
    assert!(asks.on_reply(&reply(1536, 100, 1)).0.is_some());
}

/// **An ask of another analysis is let go with nothing kept**: its columns
/// are no picture of what the view shows now, and a setting dragged through
/// many values analyzes the take at none of them to the end.
#[test]
fn an_ask_of_another_analysis_is_let_go_at_its_next_answer() {
    let mut asks = ColumnAsks::default();
    asks.want(-2, 1, VIEW, run((0, 3))).expect("asked");
    let other = TileRun {
        grid: Grid::of_take((256, 50, 0), 48_000.0, 268_800),
        ..run((0, 3))
    };
    assert!(asks.want(-2, 1, VIEW, other).is_none(), "one on its way");
    let (next, done) = asks.on_reply(&reply(0, 300, 9));
    assert!(next.is_none(), "nothing more asked");
    assert!(done.expect("for a redraw").batch.tiles.is_empty());
    assert!(!asks.pending());
    assert!(asks.want(-2, 1, VIEW, other).is_some());
}

/// Tiles that take the place of another picture come together, or its view
/// would be dark around the first of them.
#[test]
fn tiles_that_replace_a_picture_come_together() {
    let mut asks = ColumnAsks::default();
    let owed = TileRun {
        together: true,
        ..run((0, 2))
    };
    asks.want(-2, 1, VIEW, owed).expect("asked");
    let (next, done) = asks.on_reply(&reply(0, 300, 1));
    assert!(next.is_some() && done.is_none(), "one is whole, and waits");
    assert_eq!(tiles(asks.on_reply(&reply(300, 212, 1)).1), [0, 1]);
}

/// **An ask that waits for a summary is kept under way and shows how far it
/// is**, and holds its view up from nothing: what the view is owed meanwhile
/// is asked at once.
#[test]
fn an_ask_that_waits_shows_how_far_it_is_and_holds_nothing_up() {
    let mut asks = ColumnAsks::default();
    asks.want(-2, 1, VIEW, run((0, 3))).expect("asked");
    let wait = |start: i64, done: i64| {
        vec![
            OscType::Int(-2),
            OscType::Long(start),
            OscType::Long(done),
            OscType::Long(400),
        ]
    };
    for _ in 0..5 {
        asks.tick(3);
        assert!(asks.on_wait(&wait(0, 100)), "its own column");
    }
    assert!(asks.pending(), "kept under way past the stall");
    assert_eq!(asks.progress(), vec![(1, VIEW, 0.25, true)]);
    assert!(!asks.clocked(), "told as it is made, not by the frames");
    assert!(!asks.on_wait(&wait(900, 300)), "another ask's");
    assert!(asks.want(-2, 1, VIEW, run((1, 2))).is_none(), "of the same");
    assert!(asks.want(-2, 1, VIEW, run((5, 7))).is_some(), "of another");
    assert_eq!(asks.on_reply(&reply(0, 768, 1)).0, None);
    asks.on_reply(&reply(1280, 256, 1));
    assert_eq!(asks.progress()[0].2, 0.5, "one of two tiles");
    assert!(asks.clocked() && !asks.progress()[0].3, "answered now");
}

/// **What a view shows of its wait never goes back**: one that moves while a
/// summary is made is asked for where it is, and shown as far as it was, and
/// the columns read once the summary is there do not begin it again. Each
/// move put the bar at nothing until the next word of the summary, and its
/// first answer did after.
#[test]
fn a_view_that_moves_while_it_waits_is_shown_as_far_as_it_was() {
    let mut asks = ColumnAsks::default();
    let shown = |asks: &ColumnAsks| (asks.progress()[0].2, asks.progress()[0].3);
    let wait = |start: i64, done: i64| {
        [OscType::Int(-2), OscType::Long(start * 100)]
            .into_iter()
            .chain([OscType::Long(done), OscType::Long(400)])
            .collect::<Vec<_>>()
    };
    asks.want(-2, 1, VIEW, run((0, 3))).expect("asked");
    asks.on_wait(&wait(0, 300));
    asks.want(-2, 1, VIEW, run((5, 7))).expect("asked again");
    assert_eq!(shown(&asks), (0.75, true), "where it was in the wait");
    assert!(asks.clocked(), "and not known to wait yet");
    asks.on_wait(&wait(1280, 320));
    assert_eq!(shown(&asks), (0.8, true));
    asks.on_reply(&reply(1280, 256, 1));
    assert_eq!(shown(&asks), (0.8, false), "one of two tiles");
}

/// **A key given another list answers for it alone**: the answer to what
/// was asked of the list before is dropped, though it names the same key
/// and span, and the next one is the new list's.
#[test]
fn a_late_answer_of_the_list_before_is_dropped() {
    let mut asks = ColumnAsks::default();
    assert!(asks.want(-2, 1, VIEW, run((0, 1))).is_some());
    asks.forget(-2);
    assert!(!asks.pending() && asks.progress().is_empty());
    assert!(asks.want(-2, 1, VIEW, run((0, 1))).is_some());
    let (next, done) = asks.on_reply(&reply(0, 256, 255));
    assert!(next.is_none() && done.is_none(), "the old list's");
    let done = asks.on_reply(&reply(0, 256, 0)).1.expect("the new list's");
    assert!(done.batch.tiles[0].1.iter().all(|&m| m == 0));
    // one that never comes is waited for no longer than any
    asks.want(-2, 1, VIEW, run((0, 1)));
    asks.forget(-2);
    asks.tick(1);
    asks.want(-2, 1, VIEW, run((0, 1)));
    assert!(asks.on_reply(&reply(0, 256, 0)).1.is_some());
}

#[test]
fn a_reply_nobody_waits_for_and_an_ask_gone_quiet_are_let_go() {
    let mut asks = ColumnAsks::default();
    assert_eq!(asks.on_reply(&reply(0, 1, 1)).1.map(|d| d.key), None);
    asks.want(-2, 1, VIEW, run((0, 5)));
    asks.tick(3);
    asks.tick(3);
    assert!(asks.pending());
    asks.tick(3);
    assert!(!asks.pending());
}
