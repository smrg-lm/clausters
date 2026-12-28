//! The module's own suite: it engraves a page from a display list, then asks
//! the questions the fronts ask -- what is under this point, where does the
//! playhead sit, what does a drag of this many pixels mean in steps -- and
//! checks the geometry that comes back.

use serde_json::{Map, Value};

use super::*;
use clausters_gui_draw::paint::Mesh;
use clausters_gui_draw::path::build_path;
use clausters_gui_draw::path::triangles;
use clausters_gui_draw::rect::Rect;

/// One opaque palette for the render tests: they assert that geometry
/// lands, not which role painted it.
const INK: ScoreColors = ScoreColors {
    ink: [1.0; 4],
    playhead: [1.0; 4],
    selection: [1.0; 4],
};

#[test]
fn affine_composition_matches_manual() {
    let a = Affine::scaled(10.0, 20.0, 2.0, -2.0);
    let b = Affine::scaled(1.0, 1.0, 0.5, 0.5);
    let c = a.then(b);
    // c should map (4,4) the same as a(b(4,4))
    let manual = a.apply(b.apply(4.0, 4.0)[0], b.apply(4.0, 4.0)[1]);
    assert_eq!(c.apply(4.0, 4.0), manual);
}

/// **A turned map composes, inverts and boxes as a map**: a glyph the
/// engraver turns upright (an arpeggio's wiggle) is placed by six numbers,
/// its box holds it turned, and a press is mapped back into it.
#[test]
fn a_turned_map_composes_inverts_and_boxes() {
    // a quarter turn: x along the page's -y, y along its +x
    let turn = Affine {
        tx: 100.0,
        ty: 50.0,
        sx: 0.0,
        sy: 0.0,
        kx: 2.0,
        ky: -2.0,
    };
    let b = Affine::scaled(1.0, 3.0, 0.5, 0.5);
    let [x, y] = turn.then(b).apply(4.0, 6.0);
    let [mx, my] = b.apply(4.0, 6.0);
    assert_eq!([x, y], turn.apply(mx, my));
    let back = turn.invert().unwrap().apply(x, y);
    assert!((back[0] - mx).abs() < 1e-4 && (back[1] - my).abs() < 1e-4);
    let boxed = Bounds {
        x0: 0.0,
        y0: 0.0,
        x1: 10.0,
        y1: 1.0,
    }
    .transformed(turn);
    // ten along x stands twenty tall, one along y lies two wide
    assert_eq!((boxed.x1 - boxed.x0, boxed.y1 - boxed.y0), (2.0, 20.0));
    assert_eq!(turn.scales(), (2.0, 2.0));
}

#[test]
fn fit_centres_and_preserves_aspect() {
    let data = ScoreData {
        vb_w: 100.0,
        vb_h: 50.0,
        ..Default::default()
    };
    let fit = data.fit(Rect::new(0.0, 0.0, 200.0, 200.0));
    // width-bound: scale 2, page height 100 centred in 200 -> ty = 50
    assert_eq!(fit.sx, 2.0);
    assert_eq!(fit.sy, 2.0);
    assert_eq!(fit.ty, 50.0);
    assert_eq!(fit.tx, 0.0);
}

#[test]
fn parses_absolute_moveto_lineto_close() {
    // a unit triangle
    let p = build_path("M0 0 L10 0 L0 10 Z").expect("path");
    // lyon builds it; a filled triangle tessellates to >=1 triangle
    assert!(
        !triangles("M0 0 L10 0 L0 10 Z", 0.1).is_empty(),
        "closed triangle should tessellate to geometry"
    );
    drop(p);
}

#[test]
fn parses_relative_cubic_like_a_glyph_outline() {
    // the notehead U+E0A4 outline shape (relative cubics), from verovio
    let d = "M0 -39c0 68 73 172 200 172c66 0 114 -37 114 -95c0 -84 -106 -171 -218 -171c-58 0 -96 34 -96 93Z";
    assert!(
        !triangles(d, 0.5).is_empty(),
        "glyph outline should tessellate to geometry"
    );
}

#[test]
fn malformed_path_is_skipped_not_panicked() {
    assert!(triangles("M0 0 Q nonsense", 0.5).is_empty());
}

#[test]
fn parses_display_list_props_and_renders() {
    // the shape the Python `notation.engrave` builder sends: a glyph table,
    // a placed glyph (flip folded into a negative sy) and a staff line.
    let props: Map<String, Value> = serde_json::from_str(
        r#"{
            "vb": [1000, 400],
            "glyphs": {"E0A4": "M0 -39c0 68 73 172 200 172c66 0 114 -37 114 -95c0 -84 -106 -171 -218 -171c-58 0 -96 34 -96 93Z"},
            "prims": [
                {"k": "glyph", "cp": "E0A4", "xf": [500, 200, 0.72, -0.72], "id": "n1"},
                {"k": "line", "pts": [[0, 100], [1000, 100]], "w": 13, "id": "s1"}
            ]
        }"#,
    )
    .unwrap();
    let data = ScoreData::parse(&props);
    assert_eq!(data.glyphs.len(), 1);
    assert_eq!(data.prims.len(), 2);
    assert_eq!(data.prims[0].id(), Some("n1"));
    let mut mesh = Mesh::new();
    data.render(
        &mut mesh,
        Rect::new(0.0, 0.0, 500.0, 200.0),
        None,
        -1.0,
        INK,
        None,
    );
    assert!(
        !mesh.is_empty(),
        "a parsed score should tessellate to geometry"
    );
}

#[test]
fn parses_and_renders_text_prim() {
    let props: Map<String, Value> = serde_json::from_str(
        r#"{"vb":[1000,400],"glyphs":{},
            "prims":[{"k":"text","s":"mf","x":500,"y":200,"size":80,"id":"d1"}]}"#,
    )
    .unwrap();
    let data = ScoreData::parse(&props);
    assert_eq!(data.prims.len(), 1);
    assert_eq!(data.prims[0].id(), Some("d1"));
    let mut mesh = Mesh::new();
    data.render(
        &mut mesh,
        Rect::new(0.0, 0.0, 500.0, 200.0),
        None,
        -1.0,
        INK,
        None,
    );
    assert!(
        !mesh.is_empty(),
        "score text should paint through the host font"
    );
}

/// **A note's own time finds its cursor**, whose time is written to a tenth
/// of a millisecond: eighths at 165 quarters a minute, some rounded up.
#[test]
fn an_onset_is_at_its_own_cursor() {
    let eighth = 60_000.0 / 165.0 / 2.0;
    let mut data = ScoreData::parse(&Map::new());
    data.cursors = (0..24)
        .map(|n| Cursor {
            t: (f64::from(n) * eighth * 10.0).round() / 10.0,
            x: n as f32,
            y0: 0.0,
            y1: 1.0,
        })
        .collect();
    for n in 0..24 {
        let at = data.cursor_at(f64::from(n) * eighth).expect("a cursor");
        assert_eq!(at.x, n as f32);
    }
}

#[test]
fn playhead_selects_the_active_cursor_and_draws() {
    let props: Map<String, Value> = serde_json::from_str(
        r#"{"vb":[1000,400],"glyphs":{},"prims":[],
            "cursors":[{"t":0,"x":100,"y0":50,"y1":150},
                       {"t":500,"x":300,"y0":50,"y1":150},
                       {"t":1000,"x":500,"y0":50,"y1":150}],
            "playhead":600}"#,
    )
    .unwrap();
    let data = ScoreData::parse(&props);
    assert_eq!(data.cursors.len(), 3);
    assert_eq!(data.playhead, 600.0);
    // active cursor at t=600 is the one at t=500 (x=300)
    let fit = data.fit(Rect::new(0.0, 0.0, 1000.0, 400.0));
    let idx = data
        .cursors
        .partition_point(|c| c.t <= data.playhead)
        .saturating_sub(1);
    assert_eq!(data.cursors[idx].x, 300.0);
    let mut mesh = Mesh::new();
    data.render(
        &mut mesh,
        Rect::new(0.0, 0.0, 1000.0, 400.0),
        None,
        data.head_ms(0.0, 0.0),
        INK,
        None,
    );
    assert!(!mesh.is_empty(), "the playhead line should paint");
    let _ = fit;
}

#[test]
fn playhead_off_when_negative() {
    let mut data = ScoreData {
        vb_w: 1000.0,
        vb_h: 400.0,
        ..Default::default()
    };
    data.cursors.push(Cursor {
        t: 0.0,
        x: 100.0,
        y0: 50.0,
        y1: 150.0,
    });
    data.playhead = -1.0;
    let mut mesh = Mesh::new();
    data.render(
        &mut mesh,
        Rect::new(0.0, 0.0, 1000.0, 400.0),
        None,
        data.head_ms(0.0, 0.0),
        INK,
        None,
    );
    assert!(mesh.is_empty(), "no playhead when time is negative");
}

#[test]
fn playhead_at_sweeps_off_the_engine_clock() {
    let props: Map<String, Value> = serde_json::from_str(
        r#"{"vb":[1000,400],"glyphs":{},"prims":[],
            "cursors":[{"t":0,"x":100,"y0":50,"y1":150},
                       {"t":500,"x":300,"y0":50,"y1":150}],
            "playhead":250,"playhead_at":48000,"sample_rate":48000}"#,
    )
    .unwrap();
    let data = ScoreData::parse(&props);
    // one second of clock past the origin is one second of musical time
    assert_eq!(data.head_ms(96_000.0, 44_100.0), 1000.0);
    // the widget's own rate wins over the server's; without one, the
    // server's places the time
    let host_rate = ScoreData {
        sample_rate: 0.0,
        ..data.clone()
    };
    assert_eq!(host_rate.head_ms(96_000.0, 24_000.0), 2000.0);
    // not playing: the static time stands still whatever the clock says
    let stopped = ScoreData {
        playhead_at: -1.0,
        ..data.clone()
    };
    assert_eq!(stopped.head_ms(96_000.0, 48_000.0), 250.0);
    // a rate nobody knows leaves the static time in place too
    let no_rate = ScoreData {
        sample_rate: 0.0,
        ..data
    };
    assert_eq!(no_rate.head_ms(96_000.0, 0.0), 250.0);
}

/// A page with a notehead glyph at (500, 200) sitting on a full-width staff
/// line -- the two overlapping hit targets a click has to choose between.
fn indexed_page() -> ScoreData {
    let props: Map<String, Value> = serde_json::from_str(
        r#"{
            "vb": [1000, 400],
            "glyphs": {"E0A4": "M0 -39c0 68 73 172 200 172c66 0 114 -37 114 -95c0 -84 -106 -171 -218 -171c-58 0 -96 34 -96 93Z"},
            "prims": [
                {"k": "line", "pts": [[0, 200], [1000, 200]], "w": 13, "id": "staff"},
                {"k": "glyph", "cp": "E0A4", "xf": [500, 200, 0.72, -0.72], "id": "n1"}
            ],
            "elements": ["n1"]
        }"#,
    )
    .unwrap();
    ScoreData::parse(&props)
}

#[test]
fn a_click_names_the_element_under_it() {
    let data = indexed_page();
    assert_eq!(data.hits.len(), 2);
    // fitted 1:1 (a 1000x400 page into a 1000x400 rect), so page == screen
    let rect = Rect::new(0.0, 0.0, 1000.0, 400.0);
    assert_eq!(data.fit(rect).sx, 1.0);
    // over the notehead, where both boxes overlap: the note wins
    assert_eq!(data.hit(rect, 550.0, 190.0, 0.0), Some("n1"));
    // on the staff line away from the note: only the line is there
    assert_eq!(data.hit(rect, 100.0, 200.0, 0.0), Some("staff"));
    // blank paper names nothing
    assert_eq!(data.hit(rect, 100.0, 380.0, 0.0), None);
}

/// A staff line with a notehead written **on** it -- the box that traps the
/// tightest-box rule, since a hairline the width of the system covers less area
/// than the oval sitting on it.
fn note_on_a_line() -> ScoreData {
    let props: Map<String, Value> = serde_json::from_str(
        r#"{
            "vb": [1000, 400],
            "glyphs": {"E0A4": "M-100 -80 L100 -80 L100 80 L-100 80 Z"},
            "prims": [
                {"k": "line", "pts": [[0, 200], [1000, 200]], "w": 13, "id": "staff"},
                {"k": "glyph", "cp": "E0A4", "xf": [500, 200, 1, -1], "id": "n1"}
            ],
            "elements": ["n1"]
        }"#,
    )
    .unwrap();
    ScoreData::parse(&props)
}

/// **A note written on a line is still the note.** The staff line's box is a
/// hairline the width of the system, so its *area* is smaller than the
/// notehead's and the tightest box is the wrong answer for half the page: every
/// note on a line rather than in a space. The page says which ids sound, and
/// that is what decides -- which is also what keeps a note under a beam, a slur
/// or a hairpin reachable.
#[test]
fn a_note_on_a_staff_line_wins_over_the_line() {
    let data = note_on_a_line();
    let rect = Rect::new(0.0, 0.0, 1000.0, 400.0);
    let (staff, note) = (&data.hits[0], &data.hits[1]);
    assert_eq!((staff.id.as_str(), note.id.as_str()), ("staff", "n1"));
    assert!(
        staff.bounds.area() < note.bounds.area(),
        "the line is the thinner box, which is the whole trap"
    );
    // the notehead's own centre, which is exactly on the line it is written on
    assert_eq!(data.hit(rect, 500.0, 200.0, 0.0), Some("n1"));
    // and away from it the line is still selectable
    assert_eq!(data.hit(rect, 100.0, 200.0, 0.0), Some("staff"));
}

/// A page whose client named no elements still answers something: the tightest
/// box, as before. Nothing this project engraves comes that way, but a display
/// list from before the walk named them should degrade rather than stop
/// selecting.
#[test]
fn a_page_that_names_no_elements_falls_back_to_the_tightest_box() {
    let mut data = note_on_a_line();
    data.elements.clear();
    let rect = Rect::new(0.0, 0.0, 1000.0, 400.0);
    assert_eq!(data.hit(rect, 500.0, 200.0, 0.0), Some("staff"));
}

/// **A notehead is an oval, and the corners of the box around it are paper.**
/// The index measures extents, so every entry arrives as a rectangle; a
/// notehead's is a quarter larger than the glyph and that quarter is where the
/// stem, the beam and the note on the next line live. The entry carries the
/// shape it stands for, so the test is the ellipse inscribed in the box.
#[test]
fn a_notehead_is_hit_as_the_oval_it_is_drawn_as() {
    let data = indexed_page();
    let rect = Rect::new(0.0, 0.0, 1000.0, 400.0);
    let head = data
        .hits
        .iter()
        .find(|h| h.id == "n1")
        .expect("the notehead is indexed");
    assert!(matches!(head.shape, HitShape::Ellipse));
    let b = head.bounds;
    // Inside the oval, off the staff line that crosses it (the smaller box
    // wins where two overlap, and that rule is untouched).
    assert_eq!(
        data.hit(rect, 550.0, 190.0, 0.0),
        Some("n1"),
        "the head itself"
    );
    // A hair inside the box's top-left corner: inside the rectangle, outside
    // the oval -- and it used to name the note.
    assert_ne!(data.hit(rect, b.x0 + 1.0, b.y0 + 1.0, 0.0), Some("n1"));
    // The staff line, whose own extent is a stroke, is unaffected.
    assert_eq!(data.hit(rect, 100.0, 200.0, 0.0), Some("staff"));
}

#[test]
fn hit_testing_follows_the_page_fit() {
    let data = indexed_page();
    // half scale, so the notehead's page x=500 lands at screen x=250
    let rect = Rect::new(0.0, 0.0, 500.0, 200.0);
    assert_eq!(data.fit(rect).sx, 0.5);
    assert_eq!(data.hit(rect, 275.0, 95.0, 0.0), Some("n1"));
    // the same screen point on the unscaled page is blank paper
    assert_eq!(
        data.hit(Rect::new(0.0, 0.0, 1000.0, 400.0), 275.0, 95.0, 0.0),
        None
    );
}

#[test]
fn a_selected_element_is_highlighted() {
    let props: Map<String, Value> = serde_json::from_str(
        r#"{"vb":[1000,400],"glyphs":{},
            "prims":[{"k":"line","pts":[[0,200],[1000,200]],"w":13,"id":"staff"}],
            "selected":"staff"}"#,
    )
    .unwrap();
    let mut data = ScoreData::parse(&props);
    assert_eq!(data.selected, vec!["staff".to_string()]);
    let rect = Rect::new(0.0, 0.0, 1000.0, 400.0);
    let mut with = Mesh::new();
    data.render(&mut with, rect, None, -1.0, INK, None);
    data.selected = Vec::new();
    let mut without = Mesh::new();
    data.render(&mut without, rect, None, -1.0, INK, None);
    assert!(
        with.positions().count() > without.positions().count(),
        "the highlight should add geometry over the engraving"
    );
}

#[test]
fn a_vertical_drag_counts_whole_diatonic_steps() {
    let data = indexed_page();
    // fitted 1:1, so a step is the page's own 90 units
    let rect = Rect::new(0.0, 0.0, 1000.0, 400.0);
    assert_eq!(data.step, STEP);
    // up the staff is up in pitch, and the count rounds to whole steps
    assert_eq!(data.steps_for(rect, -90.0), 1);
    assert_eq!(data.steps_for(rect, -44.0), 0);
    assert_eq!(data.steps_for(rect, -46.0), 1);
    assert_eq!(data.steps_for(rect, 270.0), -3);
    // half the scale halves the pixels a step takes
    assert_eq!(data.steps_for(Rect::new(0.0, 0.0, 500.0, 200.0), -90.0), 2);
}

#[test]
fn a_dragged_element_is_drawn_displaced() {
    let mut data = indexed_page();
    let rect = Rect::new(0.0, 0.0, 1000.0, 400.0);
    let fit = data.fit(rect);
    // the note travels a step up; the staff line it sat on does not move
    data.drag = Some(ScoreDrag {
        id: "n1".into(),
        steps: 1,
    });
    assert_eq!(data.prim_fit(fit, Some("n1")).ty, fit.ty - STEP);
    assert_eq!(data.prim_fit(fit, Some("staff")).ty, fit.ty);
    assert_eq!(data.prim_fit(fit, None).ty, fit.ty);
    // and down again the other way
    data.drag = Some(ScoreDrag {
        id: "n1".into(),
        steps: -2,
    });
    assert_eq!(data.prim_fit(fit, Some("n1")).ty, fit.ty + 2.0 * STEP);
}

#[test]
fn the_drag_moves_the_drawn_geometry_by_whole_steps() {
    // one notehead alone on the page, so every triangle drawn is its own
    let mut data = ScoreData {
        vb_w: 1000.0,
        vb_h: 400.0,
        ..indexed_page()
    };
    data.prims.retain(|p| p.id() == Some("n1"));
    let rect = Rect::new(0.0, 0.0, 1000.0, 400.0); // fitted 1:1
    let top = |data: &ScoreData| {
        let mut mesh = Mesh::new();
        data.render(&mut mesh, rect, None, -1.0, INK, None);
        mesh.positions().map(|p| p.1).fold(f32::MAX, f32::min)
    };
    let before = top(&data);
    // down the staff, which on the page is down in y (and keeps the whole
    // notehead inside the page, where the render clips)
    data.drag = Some(ScoreDrag {
        id: "n1".into(),
        steps: -2,
    });
    assert!((top(&data) - (before + 2.0 * STEP)).abs() < 0.01);
}

/// A treble staff with a middle C below it, in verovio's own numbers (the
/// engraved page of `4CDEF/` at scale 40): five lines 180 apart, the
/// notehead a whole line position below the last, and the ledger line the
/// engraver drew for it -- tagged with the staff, as verovio tags it.
fn staffed_page() -> ScoreData {
    let props: Map<String, Value> = serde_json::from_str(
        r#"{
            "vb": [11000, 3000], "step": 90,
            "glyphs": {"E0A4": "M0 -39c0 68 73 172 200 172c66 0 114 -37 114 -95c0 -84 -106 -171 -218 -171c-58 0 -96 34 -96 93Z"},
            "prims": [
                {"k": "line", "pts": [[600, 1040], [10400, 1040]], "w": 13, "id": "staff"},
                {"k": "line", "pts": [[600, 1220], [10400, 1220]], "w": 13, "id": "staff"},
                {"k": "line", "pts": [[600, 1400], [10400, 1400]], "w": 13, "id": "staff"},
                {"k": "line", "pts": [[600, 1580], [10400, 1580]], "w": 13, "id": "staff"},
                {"k": "line", "pts": [[600, 1760], [10400, 1760]], "w": 13, "id": "staff"},
                {"k": "glyph", "cp": "E0A4", "xf": [1783, 1940, 0.72, -0.72], "id": "n1"},
                {"k": "line", "pts": [[1735, 1940], [2057, 1940]], "w": 22, "id": "staff"}
            ]
        }"#,
    )
    .unwrap();
    ScoreData::parse(&props)
}

#[test]
fn the_staves_are_read_back_out_of_the_engraving() {
    let data = staffed_page();
    assert_eq!(
        data.staves,
        vec![Staff {
            y0: 1040.0,
            y1: 1760.0,
            width: 13.0
        }]
    );
    // the ledger line is too short to be a staff line, and the notehead is
    // not a line at all
    assert_eq!(data.staff_at(1940.0), data.staves.first().copied());
}

#[test]
fn ledger_lines_follow_the_engraving_rule() {
    let data = staffed_page();
    let staff = data.staves[0];
    let ys = |y: f32| data.ledger_ys(staff, y);
    // on the staff, and in the space just outside it: nothing to draw
    assert!(ys(1400.0).is_empty());
    assert!(ys(1850.0).is_empty()); // one step below the last line
    assert!(ys(950.0).is_empty()); // one step above the first
    // on the first ledger position, and in the space beyond it: one line
    assert_eq!(ys(1940.0), vec![1940.0]);
    assert_eq!(ys(2030.0), vec![1940.0]);
    // two positions out: two lines, and upward is symmetrical
    assert_eq!(ys(2120.0), vec![1940.0, 2120.0]);
    assert_eq!(ys(860.0), vec![860.0]);
    assert_eq!(ys(680.0), vec![860.0, 680.0]);
}

#[test]
fn dragging_off_the_staff_draws_ledger_lines_and_back_on_drops_them() {
    let mut data = staffed_page();
    let rect = Rect::new(0.0, 0.0, 1100.0, 300.0);
    let verts = |data: &ScoreData| {
        let mut mesh = Mesh::new();
        data.render(&mut mesh, rect, None, -1.0, INK, None);
        mesh.positions().count()
    };
    let engraved = verts(&data); // one ledger line, the engraved one
    // dragged up onto the staff: its ledger line goes with it, which means
    // it stops being drawn
    data.drag = Some(ScoreDrag {
        id: "n1".into(),
        steps: 2,
    });
    let on_staff = verts(&data);
    // dragged two positions below: the engraved one plus a second
    data.drag = Some(ScoreDrag {
        id: "n1".into(),
        steps: -2,
    });
    let below = verts(&data);
    assert!(on_staff < engraved && engraved < below);
    assert_eq!(engraved - on_staff, below - engraved);
    // and the drag that moves nothing redraws exactly what was engraved
    data.drag = Some(ScoreDrag {
        id: "n1".into(),
        steps: 0,
    });
    assert_eq!(verts(&data), engraved);
}

#[test]
fn the_page_carries_its_own_step() {
    // the step follows verovio's `unit`, not the staff scale, so the client
    // sends it with the page; a nonsensical one falls back to the default.
    let props: Map<String, Value> =
        serde_json::from_str(r#"{"vb":[1000,400],"step":120}"#).unwrap();
    assert_eq!(ScoreData::parse(&props).step, 120.0);
    let props: Map<String, Value> = serde_json::from_str(r#"{"vb":[1000,400],"step":0}"#).unwrap();
    assert_eq!(ScoreData::parse(&props).step, STEP);
}

#[test]
fn line_prim_renders_within_clip() {
    let mut data = ScoreData {
        vb_w: 100.0,
        vb_h: 100.0,
        ..Default::default()
    };
    data.prims.push(Prim::Line {
        pts: vec![[0.0, 50.0], [100.0, 50.0]],
        width: 2.0,
        id: None,
    });
    let mut mesh = Mesh::new();
    data.render(
        &mut mesh,
        Rect::new(0.0, 0.0, 200.0, 200.0),
        None,
        -1.0,
        INK,
        None,
    );
    assert!(!mesh.is_empty(), "a staff line should paint");
}

/// **A press in note entry names a place, in the ids the client engraved.**
/// The host is the only one that can measure where the finger went; it says so
/// and stops there -- no pitch, because that needs a clef and a key it does not
/// have, and no duration, because a click implies none.
#[test]
fn a_press_on_a_staff_names_the_staff_the_step_and_the_column() {
    let mut data = staffed_page();
    // The client says which ids are sounding elements. Without that a staff
    // line, which carries the staff's id, would be a column of its own -- to
    // a renderer an id is an id.
    data.elements.insert("n1".to_string());
    let rect = Rect::new(0.0, 0.0, 11000.0, 3000.0);
    assert_eq!(data.fit(rect).sx, 1.0);

    // On the staff, nearer the note than anything else: its column.
    let entry = data
        .entry_at(rect, 2400.0, 1400.0)
        .expect("a staff is there");
    assert_eq!(entry.at.as_deref(), Some("n1"));
    assert_eq!(entry.staff, 0);
    // the staff's top line is 1040 and a step is 90, so 1400 is four steps
    // below it
    assert_eq!(entry.position, -4);
    let top = data.entry_at(rect, 700.0, 1040.0).expect("still the staff");
    assert_eq!(top.position, 0, "the top line itself");
    // and far from every staff, a press is on none
    assert_eq!(data.entry_at(rect, 2400.0, 2900.0), None);
}

/// **The furniture is not a column.** A staff's lines carry the staff's id,
/// so without the client's list a staff line would be what a press names --
/// and a time "at the staff" is nothing a model can resolve.
#[test]
fn a_staff_line_is_never_the_column_a_press_names() {
    let data = staffed_page();
    assert!(data.elements.is_empty(), "nothing was declared an element");
    let rect = Rect::new(0.0, 0.0, 11000.0, 3000.0);
    let entry = data
        .entry_at(rect, 4000.0, 1400.0)
        .expect("a staff is there");
    assert_eq!(entry.at, None, "the staff line is not a candidate");
}

/// **The edit cursor covers its element's column over the staff it names**,
/// or a notehead past it at the end of a voice.
#[test]
fn the_edit_cursor_stands_on_its_column_over_its_staff() {
    let mut data = staffed_page();
    assert_eq!(data.edit_cursor_box(), None, "no cursor, nothing drawn");
    data.edit_cursor = Some(EditCursor {
        at: "n1".into(),
        staff: 0,
        end: false,
        into: 0.0,
    });
    let on = data.edit_cursor_box().expect("a box");
    assert!(
        on.x0 < 1783.0 && on.x1 > 1783.0,
        "over the notehead: {on:?}"
    );
    assert_eq!((on.y0, on.y1), (1040.0 - 90.0, 1760.0 + 90.0));
    // the scalar wire's JSON string, and the empty string that is none
    let wired = Value::String(r#"{"at": "n1", "staff": 0, "end": true}"#.into());
    assert_eq!(edit_cursor(&wired).map(|c| c.end), Some(true));
    assert_eq!(edit_cursor(&Value::String(String::new())), None);
    // inside what the element lasts, each time has a place of its own, and
    // none reaches the end of the lines
    let mut at = |into: f32| {
        data.edit_cursor.as_mut().unwrap().into = into;
        data.edit_cursor_box().expect("a box")
    };
    let (some, more) = (at(0.25), at(0.75));
    assert!(on.x0 < some.x0 && some.x0 < more.x0, "{some:?} {more:?}");
    assert!(more.x1 < 10400.0, "{more:?}");
    at(0.0);
    data.edit_cursor.as_mut().unwrap().end = true;
    let past = data.edit_cursor_box().expect("a box");
    assert!(past.x0 > on.x1 - 90.0, "past the note: {past:?}");
    assert!(
        more.x0 < past.x0 && past.x1 < 10400.0,
        "against the barline: {past:?}"
    );
}

/// The measurement follows the page fit, exactly as hit testing does: the same
/// screen point on a half-scale page is a different place on the page.
#[test]
fn an_insertion_point_follows_the_page_fit() {
    let data = staffed_page();
    let full = data.entry_at(Rect::new(0.0, 0.0, 11000.0, 3000.0), 4000.0, 1400.0);
    let half = data.entry_at(Rect::new(0.0, 0.0, 5500.0, 1500.0), 2000.0, 700.0);
    assert_eq!(full.map(|e| e.position), half.map(|e| e.position));
}

/// A page of one mark, fitted 1:1 into a 1000x400 rect, so page == screen.
fn one_mark(prims: &str, glyphs: &str) -> ScoreData {
    let props: Map<String, Value> = serde_json::from_str(&format!(
        r#"{{"vb": [1000, 400], "glyphs": {{{glyphs}}}, "prims": [{prims}]}}"#
    ))
    .unwrap();
    ScoreData::parse(&props)
}

const ONE: Rect = Rect {
    x: 0.0,
    y: 0.0,
    w: 1000.0,
    h: 400.0,
};

/// **A glyph is hit by its outline, not by its box.** A clef, a rest or a
/// dynamic leaves most of its box as paper, and on a dense page that paper is
/// where the next element is.
#[test]
fn a_glyph_is_hit_by_its_outline_not_its_box() {
    // a right triangle in a 200x200 box: the lower-left half is the glyph
    let data = one_mark(
        r#"{"k": "glyph", "cp": "E050", "xf": [400, 300, 1, -1], "id": "c1"}"#,
        r#""E050": "M0 0 L200 0 L0 200 Z""#,
    );
    assert_eq!(
        data.hit(ONE, 430.0, 280.0, 0.0),
        Some("c1"),
        "inside the ink"
    );
    assert_eq!(
        data.hit(ONE, 590.0, 110.0, 0.0),
        None,
        "inside the box, off the ink"
    );
}

/// **A thin mark is reached within the slop.** A slur is a few page units
/// thick; a press that misses it by a hair still names it.
#[test]
fn a_thin_mark_is_reached_within_the_slop() {
    let data = one_mark(
        r#"{"k": "fill", "d": "M0 0 L600 0 L600 6 L0 6 Z", "xf": [200, 200, 1, 1], "id": "s1"}"#,
        "",
    );
    assert_eq!(data.hit(ONE, 500.0, 203.0, 0.0), Some("s1"), "on it");
    assert_eq!(data.hit(ONE, 500.0, 210.0, 0.0), None, "a hair under it");
    assert_eq!(
        data.hit(ONE, 500.0, 210.0, 6.0),
        Some("s1"),
        "within the slop"
    );
    assert_eq!(data.hit(ONE, 500.0, 230.0, 6.0), None, "beyond it");
}

/// **What is drawn under the point wins over the slop.** A press on a slur
/// that passes just over a note is the slur's, though the note is an element
/// and within reach.
#[test]
fn what_is_drawn_under_the_point_wins_over_the_slop() {
    let data = one_mark(
        r#"{"k": "glyph", "cp": "E0A4", "xf": [500, 230, 1, -1], "id": "n1"},
           {"k": "fill", "d": "M0 0 L600 0 L600 6 L0 6 Z", "xf": [200, 200, 1, 1], "id": "s1"}"#,
        r#""E0A4": "M-40 -20 L40 -20 L40 20 L-40 20 Z""#,
    );
    let mut data = data;
    data.elements.insert("n1".into());
    assert_eq!(data.hit(ONE, 500.0, 203.0, 8.0), Some("s1"));
    assert_eq!(data.hit(ONE, 500.0, 230.0, 8.0), Some("n1"));
}

/// **A stroke is hit by its distance from the line.** A hairpin's wedge is two
/// diagonals whose box is mostly paper.
#[test]
fn a_stroke_is_hit_by_its_distance_from_the_line() {
    let data = one_mark(
        r#"{"k": "line", "pts": [[100, 100], [500, 300]], "w": 4, "id": "h1"}"#,
        "",
    );
    assert_eq!(data.hit(ONE, 300.0, 200.0, 0.0), Some("h1"), "on the line");
    assert_eq!(
        data.hit(ONE, 150.0, 280.0, 6.0),
        None,
        "in its box, far from it"
    );
    assert_eq!(data.hit(ONE, 300.0, 205.0, 6.0), Some("h1"), "beside it");
}

/// **The staff's own lines take no slop, and its paper is the measure.** A
/// press a hair off a line, beside a note, is the note's: the slop that
/// reaches the note is tried before the staff. A press on the staff's paper,
/// near nothing, names the staff of the measure it fell in, so a measure is
/// pressed anywhere on its staff and not only on a line; off the staff it
/// names nothing.
#[test]
fn the_staff_lines_take_no_slop_and_their_paper_is_the_measure() {
    let data = one_mark(
        r#"{"k": "line", "pts": [[0, 200], [1000, 200]], "w": 2, "id": "staff"},
           {"k": "line", "pts": [[0, 300], [1000, 300]], "w": 2, "id": "staff"},
           {"k": "line", "pts": [[500, 210], [520, 210]], "w": 4, "id": "n1"}"#,
        "",
    );
    assert!(data.staff_ids.contains("staff") && !data.staff_ids.contains("n1"));
    assert_eq!(data.hit(ONE, 100.0, 200.0, 6.0), Some("staff"), "on a line");
    assert_eq!(
        data.hit(ONE, 510.0, 204.0, 6.0),
        Some("n1"),
        "beside a note"
    );
    assert_eq!(data.hit(ONE, 100.0, 250.0, 6.0), Some("staff"), "its paper");
    let off = 300.0 + data.step + 5.0;
    assert_eq!(data.hit(ONE, 100.0, off, 6.0), None, "off the staff");
}

/// **A staff line is what the page says is one**: a measure narrower than
/// half the widest still has staff lines, where the page names its ids
/// `staff` -- the engraver draws a staff measure by measure, and an empty
/// measure is a narrow one.
#[test]
fn a_narrow_measure_has_staff_lines_where_the_page_says_so() {
    let props: Map<String, Value> = serde_json::from_str(
        r#"{"vb": [1000, 400], "glyphs": {}, "prims": [
            {"k": "line", "pts": [[0, 200], [800, 200]], "w": 2, "id": "m1s1"},
            {"k": "line", "pts": [[0, 240], [800, 240]], "w": 2, "id": "m1s1"},
            {"k": "line", "pts": [[800, 200], [900, 200]], "w": 2, "id": "m2s1"},
            {"k": "line", "pts": [[800, 240], [900, 240]], "w": 2, "id": "m2s1"}],
            "kinds": {"m1s1": "staff", "m2s1": "staff"}}"#,
    )
    .unwrap();
    let data = ScoreData::parse(&props);
    assert!(data.staff_ids.contains("m2s1"), "{:?}", data.staff_ids);
    assert_eq!(data.hit(ONE, 850.0, 220.0, 6.0), Some("m2s1"));
    assert_eq!(data.hit(ONE, 400.0, 220.0, 6.0), Some("m1s1"));
}

/// **A ledger line is not the staff it is drawn under.** The engraver draws
/// a measure's ledger lines inside its staff, under the staff's id and kind:
/// the staff still ends at its last line, a press below the ledger lines
/// names no measure, and a notehead dragged under the staff gets ledger lines
/// counted from that last line.
#[test]
fn a_ledger_line_under_a_staff_s_id_is_not_the_staff() {
    let mut prims: Vec<String> = (0..5)
        .map(|i| {
            let y = 200 + 20 * i;
            format!(r#"{{"k": "line", "pts": [[0, {y}], [800, {y}]], "w": 2, "id": "m1s1"}}"#)
        })
        .collect();
    for y in [300, 320, 340] {
        prims.push(format!(
            r#"{{"k": "line", "pts": [[400, {y}], [430, {y}]], "w": 3, "id": "m1s1"}}"#
        ));
    }
    let props: Map<String, Value> = serde_json::from_str(&format!(
        r#"{{"vb": [1000, 400], "step": 10, "glyphs": {{}}, "prims": [{}],
            "kinds": {{"m1s1": "staff"}}}}"#,
        prims.join(",")
    ))
    .unwrap();
    let data = ScoreData::parse(&props);
    assert_eq!(data.staves.len(), 1);
    let staff = data.staves[0];
    assert_eq!((staff.y0, staff.y1), (200.0, 280.0));
    let (_, paper) = &data.staff_boxes[0];
    assert!(
        paper.y1 < 290.0 && paper.x0 < 1.0 && paper.x1 > 799.0,
        "{paper:?}"
    );
    assert_eq!(data.hit(ONE, 600.0, 330.0, 0.0), None);
    assert_eq!(data.hit(ONE, 600.0, 285.0, 0.0), Some("m1s1"));
    assert_eq!(data.ledger_ys(staff, 320.0), vec![300.0, 320.0]);
}

/// **The grid finds what it indexed, across its cells.** A press far from a
/// mark tests nothing, and a mark spanning many cells is found from any of
/// them.
#[test]
fn the_grid_finds_a_mark_from_any_cell_it_crosses() {
    let data = one_mark(
        r#"{"k": "line", "pts": [[10, 50], [990, 50]], "w": 4, "id": "long"},
           {"k": "line", "pts": [[600, 300], [610, 300]], "w": 4, "id": "short"}"#,
        "",
    );
    for x in [20.0, 400.0, 980.0] {
        assert_eq!(data.hit(ONE, x, 50.0, 0.0), Some("long"), "at {x}");
    }
    assert_eq!(data.hit(ONE, 605.0, 300.0, 0.0), Some("short"));
    assert_eq!(data.hit(ONE, 100.0, 300.0, 0.0), None);
}

/// **A page's fills are tessellated once and kept.** A glyph placed twice is
/// one fill, a frame drawn again makes none, and the triangles are the ones
/// the same path gives tessellated afresh; a zoom of more than an octave
/// flattens finer, and the page replaced starts over.
#[test]
fn a_page_keeps_the_fills_it_tessellated() {
    let props: serde_json::Map<String, serde_json::Value> = serde_json::from_str(
        r#"{"vb":[1000,1000],"step":90,
            "glyphs":{"E0A4":"M0 0c0 60 40 100 100 100s100 -40 100 -100s-40 -100 -100 -100s-100 40 -100 100z"},
            "prims":[{"k":"glyph","cp":"E0A4","xf":[100,200,1,-1],"id":"n1"},
                     {"k":"glyph","cp":"E0A4","xf":[400,200,1,-1],"id":"n2"},
                     {"k":"fill","d":"M0 0L50 0L50 50L0 50Z","xf":[10,10,1,1],"id":"b1"}]}"#,
    )
    .unwrap();
    let data = ScoreData::parse(&props);
    let colors = ScoreColors {
        ink: [1.0; 4],
        playhead: [1.0; 4],
        selection: [1.0; 4],
    };
    let draw = |rect: Rect| {
        let mut mesh = Mesh::new();
        data.render(&mut mesh, rect, None, -1.0, colors, None);
        mesh.positions().collect::<Vec<_>>()
    };
    let small = Rect::new(0.0, 0.0, 500.0, 500.0);
    let first = draw(small);
    assert_eq!(
        data.fills.len(),
        2,
        "the notehead once, and the page's own path"
    );
    assert_eq!(
        draw(small),
        first,
        "the same frame, and nothing tessellated for it"
    );
    assert_eq!(data.fills.len(), 2);
    // the kept triangles are the path's own, at the level the frame asked for
    let fit = data.fit(small);
    let tol = 0.33 / fit.sx;
    let level = tol.log2().floor() as i32;
    let fresh = triangles(
        "M0 0c0 60 40 100 100 100s100 -40 100 -100s-40 -100 -100 -100s-100 40 -100 100z",
        2.0f32.powi(level),
    );
    assert_eq!(
        first.len(),
        fresh.len() * 2 + 6,
        "two placements and a square"
    );
    // four times the size is two octaves finer: new fills, with more corners
    let large = draw(Rect::new(0.0, 0.0, 2000.0, 2000.0));
    assert_eq!(data.fills.len(), 4);
    assert!(
        large.len() > first.len(),
        "a curve is flattened finer when it is larger"
    );
}

/// A page of `systems` systems of two staves, each staff `notes` noteheads
/// across with a stem beside each -- a dense page, as `(data, rect)` fitted
/// one to one. A third of the noteheads are rests' furniture rather than
/// elements, so a search has to step over what does not sound.
pub(crate) fn dense_page(systems: usize, notes: usize) -> (ScoreData, Rect) {
    let (w, step) = (20.0 * notes as f32 + 200.0, 90.0);
    let mut prims = Vec::new();
    let mut elements = Vec::new();
    let mut y = 300.0;
    for s in 0..systems {
        for staff in 0..2 {
            for line in 0..5 {
                let ly = y + line as f32 * 2.0 * step;
                prims.push(
                    serde_json::json!({"k": "line", "pts": [[100, ly], [w - 100.0, ly]],
                    "w": 13, "id": format!("st{s}-{staff}")}),
                );
            }
            for n in 0..notes {
                let (x, id) = (120.0 + 20.0 * n as f32, format!("n{s}-{staff}-{n}"));
                let ny = y + ((n * 7) % 12) as f32 * step;
                prims.push(serde_json::json!({"k": "glyph", "cp": "E0A4",
                    "xf": [x, ny, 0.05, -0.05], "id": id}));
                prims.push(
                    serde_json::json!({"k": "line", "pts": [[x + 14.0, ny], [x + 14.0, ny - 300.0]],
                    "w": 4, "id": id}),
                );
                if n % 3 != 0 {
                    elements.push(id);
                }
            }
            y += 8.0 * step + 600.0;
        }
        y += 800.0;
    }
    let props: Map<String, Value> = serde_json::from_value(serde_json::json!({
        "vb": [w, y],
        "step": step,
        "glyphs": {"E0A4": "M0 -39c0 68 73 172 200 172c66 0 114 -37 114 -95c0 -84 -106 -171 -218 -171c-58 0 -96 34 -96 93Z"},
        "prims": prims,
        "elements": elements,
    }))
    .unwrap();
    (ScoreData::parse(&props), Rect::new(0.0, 0.0, w, y))
}

/// **The indexes answer what the walks over the whole page answered**: the
/// nearest staff, the element a press in note entry falls beside, and each
/// id's boxes -- checked against the linear searches they replaced, over a
/// page dense enough that a mistake in a row's order would show.
#[test]
fn the_indexes_answer_what_a_walk_over_the_page_answers() {
    let (data, rect) = dense_page(3, 120);
    assert_eq!(data.staves.len(), 6);
    let walked_staff = |y: f32| {
        data.staves.iter().copied().min_by(|a, b| {
            super::tess::staff_distance(a, y).total_cmp(&super::tess::staff_distance(b, y))
        })
    };
    let walked_entry = |px: f32, py: f32| {
        let staff = walked_staff(py);
        data.hits
            .iter()
            .filter(|h| data.elements.contains(&h.id))
            .filter(|h| walked_staff(0.5 * (h.bounds.y0 + h.bounds.y1)) == staff)
            .min_by(|a, b| {
                let off = |h: &HitBox| (0.5 * (h.bounds.x0 + h.bounds.x1) - px).abs();
                off(a).total_cmp(&off(b))
            })
            .map(|h| h.id.clone())
    };
    let (w, h) = (rect.w, rect.h);
    let mut checked = 0;
    for yi in 0..97 {
        let y = h * yi as f32 / 96.0;
        assert_eq!(data.staff_at(y), walked_staff(y), "staff at {y}");
        for xi in 0..41 {
            let x = w * xi as f32 / 40.0 - 3.0;
            if let Some(entry) = data.entry_at(rect, x, y) {
                assert_eq!(entry.at, walked_entry(x, y), "entry at ({x}, {y})");
                checked += 1;
            }
        }
    }
    assert!(checked > 500, "the presses reached staves: {checked}");
    // each id's boxes are its boxes, in the page's order
    for id in ["n1-0-7", "n2-1-119", "st0-1"] {
        let walked: Vec<&HitBox> = data.hits.iter().filter(|h| h.id == id).collect();
        let indexed: Vec<&HitBox> = data.boxes_of(id).collect();
        assert_eq!(indexed.len(), walked.len());
        assert!(
            indexed
                .iter()
                .zip(&walked)
                .all(|(a, b)| std::ptr::eq(*a, *b))
        );
    }
    assert_eq!(data.boxes_of("nothing").count(), 0);
}

/// **A syllable takes the room the page gave it**: the widths are the ones the
/// engraver spaced these words with, of the serif it measures by.
#[cfg(feature = "font-atlas")]
#[test]
fn a_syllable_is_as_wide_as_the_room_it_was_given() {
    use clausters_gui_draw::font::atlas;
    assert!(atlas::set_face(atlas::INTERFACE));
    for (word, given) in [
        ("through", 3.111),
        ("strength", 3.222),
        ("schlecht", 3.276),
        ("straight", 3.0),
    ] {
        let drawn = clausters_gui_draw::font::width(word, 1.0) * CAP_PER_EM
            / clausters_gui_draw::font::GLYPH_H as f32;
        assert!(
            (0.8..=1.04).contains(&(drawn / given)),
            "{word}: {drawn} em drawn in {given}"
        );
    }
}
