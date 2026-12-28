//! The frame path's tests: the slots a view's data hangs on, what a view owes
//! at a zoom, and the passes of a frame, with no window.

use super::*;

/// **A redefine keeps the pictures of the views that read what they
/// read**: a view on the same buffer keeps every slot it had, a view moved
/// to another buffer or gone keeps none, and a slot the new load filled
/// is not replaced by the old one.
#[test]
fn a_redefine_keeps_the_pictures_of_views_on_the_same_buffer() {
    use crate::host::widget::element::SlotKey;
    let before = reads_of(&[(1, 7, false), (2, 8, false), (3, 9, false)]);
    let now = [(1, 7, false), (2, 5, false), (4, 9, false)];
    let body = SlotKey(0);
    let old: HashMap<SlotAt, &str> = [
        ((1, SlotKey::SELF), "one"),
        ((1, body), "one's body"),
        ((2, SlotKey::SELF), "two"),
        ((3, SlotKey::SELF), "three"),
    ]
    .into();
    let mut into: HashMap<SlotAt, &str> = HashMap::new();
    carry_slots(&before, &now, old.clone(), &mut into);
    let mut kept: Vec<_> = into.values().copied().collect();
    kept.sort_unstable();
    assert_eq!(kept, ["one", "one's body"]);
    let mut loaded: HashMap<SlotAt, &str> = [((1, SlotKey::SELF), "new")].into();
    carry_slots(&before, &now, old, &mut loaded);
    assert_eq!(loaded[&(1, SlotKey::SELF)], "new");
    assert_eq!(loaded[&(1, body)], "one's body");
}

/// **Tiles kept across a redefine are current for its own fetch and for no
/// edit after it**: the placement of the redefine's fetch, over a take as
/// long, owes nothing; a view told to read again owes the new take's tiles
/// even when that fetch never came and the edit is as long as the take was --
/// an undo after a Save as once kept drawing the edit it undid.
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn tiles_kept_across_a_redefine_are_not_current_for_an_edit() {
    use crate::host::widget::element::SlotKey;
    let Ok(gpu) = pollster::block_on(Gpu::offscreen(64, 64, 1)) else {
        eprintln!("no adapter on this machine: nothing to draw offscreen with");
        return;
    };
    let renderers = Renderers::new(&gpu.device, gpu.target());
    let total = 96_000;
    let slot = || {
        SpectrogramSlot::new(SpectrogramView::of_batch(
            &gpu.device,
            &gpu.queue,
            &renderers.spectrogram,
            &whole_take((512, 256, 0), total),
        ))
    };
    let carry = |slot: SpectrogramSlot| {
        let before = reads_of(&[(1, 7, false)]);
        let old: HashMap<SlotAt, SpectrogramSlot> = [((1, SlotKey::SELF), slot)].into();
        let mut into = HashMap::new();
        carry_spectrograms(&before, &[(1, 7, false)], old, &mut into);
        into
    };

    let kept = carry(slot());
    let at = (1, SlotKey::SELF);
    assert!(kept[&at].keeps_tiles(total));
    assert_eq!(kept[&at].stale.get(), None, "the redefine's own fetch");

    let kept = carry(slot());
    reread_spectrograms(&kept, &[(1, 7, false)]);
    assert!(kept[&at].keeps_tiles(total));
    assert_eq!(kept[&at].stale.get(), Some(total), "an edit as long");

    let kept = carry(slot());
    reread_spectrograms(&kept, &[(2, 7, false)]);
    assert!(kept[&at].keeps_tiles(total));
    assert_eq!(kept[&at].stale.get(), None, "another view's edit");
}

/// **A picture that is behind says what it waits for**: one of the take
/// before an edit, or with no tile where the view is, shows how far the
/// summary being made is, and one that has what it shows, or whose tiles come
/// one after another, nothing.
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn a_spectrogram_behind_what_it_shows_says_how_far_its_analysis_is() {
    let Ok(gpu) = pollster::block_on(Gpu::offscreen(64, 64, 1)) else {
        eprintln!("no adapter on this machine: nothing to draw offscreen with");
        return;
    };
    let renderers = Renderers::new(&gpu.device, gpu.target());
    let total = 4_800_000;
    // the first tiles alone, of the finest level
    let grid = tiles::Grid::of_take((512, 256, 0), 48_000.0, total);
    let run = tiles::Run {
        level: 0,
        tiles: (0, 1),
        bands: (0, grid.bands()),
    };
    let batch = tiles::Batch {
        grid,
        channels: 1,
        tiles: (run.each())
            .map(|tile| (tile, vec![128; grid.tile_bytes()]))
            .collect(),
    };
    let (device, queue) = (&gpu.device, &gpu.queue);
    let slot = SpectrogramSlot::new(SpectrogramView::of_batch(
        device,
        queue,
        &renderers.spectrogram,
        &batch,
    ));
    let look = crate::host::widget::element::TextureLook {
        db_floor: -90.0,
        db_ceil: 0.0,
        freq_scale: crate::spectrogram::FreqScale::Linear,
        colormap: 0,
        normalize: false,
        interpolate: false,
        tuning: 440.0,
        analysis: (512, 256, 0),
        keep: true,
    };
    let seen = |start: f64, len: f64| {
        let nav = View { start, len };
        slot.behind
            .set(behind(&slot, &nav, 800.0, &look, (0.0, 1.0)));
        slot.on_its_way()
    };
    slot.progress.set(Some((0.25, true)));
    assert_eq!(seen(0.0, 40_000.0), None, "where its tiles are");
    assert_eq!(seen(2_000_000.0, 40_000.0), Some(0.25), "where none is");
    slot.progress.set(Some((0.25, false)));
    assert_eq!(seen(2_000_000.0, 40_000.0), None, "tiles that are coming");
    slot.progress.set(Some((0.5, true)));
    slot.stale.set(Some(total));
    assert_eq!(seen(0.0, 40_000.0), Some(0.5), "the take before an edit");
}

/// **A picture only begun over the list the old one was of is the old
/// one**: a multitrack composed again begins its boxes' spectrograms again,
/// under the keys they had, and no tile of a file that did not change is
/// asked for twice. Another list's, or one with no old picture, stays begun.
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn a_spectrogram_begun_again_over_its_list_keeps_its_tiles() {
    use crate::host::widget::element::SlotKey;
    let Ok(gpu) = pollster::block_on(Gpu::offscreen(64, 64, 1)) else {
        eprintln!("no adapter on this machine: nothing to draw offscreen with");
        return;
    };
    let renderers = Renderers::new(&gpu.device, gpu.target());
    let list = |path: &str| {
        let said = serde_json::json!({"channels": 1, "sample_rate": 48000.0, "parts": [
            {"path": path, "start": 0, "frames": 96_000, "source_channels": 1,
             "source_frames": 96_000, "source_rate": 48000.0}]});
        crate::host::disk::List::parse(&said).expect("a list")
    };
    let slot = |path: &str, begun: bool| {
        let mut batch = whole_take((1024, 512, 0), 96_000);
        if begun {
            batch.tiles.clear();
        }
        let mut slot = SpectrogramSlot::new(SpectrogramView::of_batch(
            &gpu.device,
            &gpu.queue,
            &renderers.spectrogram,
            &batch,
        ));
        slot.of = Some(list(path));
        slot
    };
    let (a, b, c) = ((1, SlotKey(0)), (1, SlotKey(1)), (1, SlotKey(2)));
    let old = HashMap::from([(a, slot("/a.wav", false)), (b, slot("/b.wav", false))]);
    let mut into = HashMap::from([
        (a, slot("/a.wav", true)),
        (b, slot("/other.wav", true)),
        (c, slot("/a.wav", true)),
    ]);
    carry_spectrograms(&HashMap::new(), &[], old, &mut into);
    assert!(!into[&a].empty(), "the tiles it had");
    assert!(into[&b].empty() && into[&c].empty(), "another picture");
}

/// **A span is drawn to the take's edges it reaches**: a run read back
/// from the take's first frame is drawn from the start and one whose
/// windows reach the end to it, as a whole transform is, where they once
/// left half a window dark (a strip at the start of a page's
/// spectrogram). A run inside the take is drawn where its columns are.
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn a_span_reaches_the_edges_of_the_take_it_reaches() {
    let Ok(gpu) = pollster::block_on(Gpu::offscreen(64, 64, 1)) else {
        eprintln!("no adapter on this machine: nothing to draw offscreen with");
        return;
    };
    let renderers = Renderers::new(&gpu.device, gpu.target());
    let total = 96_000;
    let run = |a: usize, b: usize| {
        let samples: Vec<f32> = (a..b).map(|k| (k as f32 * 0.05).sin()).collect();
        let stft = Stft::compute(&samples, 2048, 128, 48_000.0).placed_at(a, total);
        spectrogram_slot(vec![stft], &gpu, &renderers).expect("a slot")
    };
    let whole = run(0, total);
    let covers = |slot: &SpectrogramSlot| slot.view.covers().expect("a run");
    assert_eq!(covers(&whole), (f64::NEG_INFINITY, f64::INFINITY));
    let (a, b) = covers(&run(0, 30_000));
    assert!(a == f64::NEG_INFINITY && b < 30_000.0, "from the start");
    let (a, b) = covers(&run(60_000, total));
    assert!(a > 60_000.0 && b == f64::INFINITY, "to the end");
    let (a, b) = covers(&run(20_000, 40_000));
    assert!(a > 20_000.0 && b < 40_000.0, "where its columns are");
}

/// Every tile of the whole take at the level it is kept at, all of them of
/// one magnitude.
#[cfg(not(target_arch = "wasm32"))]
fn whole_take(analysis: (usize, usize, i32), total: usize) -> tiles::Batch {
    let grid = tiles::Grid::of_take(analysis, 48_000.0, total);
    let level = grid.overview();
    let run = tiles::Run {
        level,
        tiles: (0, grid.tiles(level)),
        bands: (0, grid.bands()),
    };
    tiles::Batch {
        grid,
        channels: 1,
        tiles: run
            .each()
            .map(|tile| (tile, vec![128; grid.tile_bytes()]))
            .collect(),
    }
}

/// **The tiles of an analysis left are kept, and going back to it draws them
/// again with nothing asked**, and the ones they replace are kept in their
/// place. An edit keeps none.
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn the_tiles_of_an_analysis_left_are_brought_back() {
    let Ok(gpu) = pollster::block_on(Gpu::offscreen(64, 64, 1)) else {
        eprintln!("no adapter on this machine: nothing to draw offscreen with");
        return;
    };
    let renderers = Renderers::new(&gpu.device, gpu.target());
    let total = 480_000;
    let (a, b) = (
        whole_take((1024, 256, 0), total),
        whole_take((4096, 2048, 0), total),
    );
    let mut view = SpectrogramView::of_batch(&gpu.device, &gpu.queue, &renderers.spectrogram, &a);
    let place = |view: &mut SpectrogramView, batch: &tiles::Batch, edited: bool| {
        let (device, queue) = (&gpu.device, &gpu.queue);
        view.place(device, queue, &renderers.spectrogram, batch, edited);
    };
    assert!(view.held(&b.grid).is_none());
    place(&mut view, &b, false);
    assert_eq!(view.list(), Some(&b.grid));
    assert!(view.held(&a.grid).is_some(), "the analysis left is kept");
    assert!(view.recall(&a.grid));
    assert_eq!(view.list(), Some(&a.grid), "the take is drawn by it again");
    assert!(view.held(&b.grid).is_some(), "and the one it replaced kept");
    assert!(!view.recall(&a.grid), "it is the one drawn");
    let grid = a.grid;
    let shown = tiles::Shown {
        start: 0.0,
        len: total as f64,
        width: 400.0,
        bins: 0..grid.bins(),
    };
    assert!(
        tiles_owed_of(
            &grid,
            view.held(&grid),
            (false, false),
            false,
            &shown,
            Reach::Around
        )
        .is_none_or(|owed| !matches!(owed, Owed::Tiles(run) if run.together)),
        "nothing takes the place of what is drawn"
    );
    place(&mut view, &a, true);
    assert!(view.held(&b.grid).is_none(), "an edit keeps none");
}

/// **A frame is the least it may be and never less.** Asked for what
/// moves alone it may keep the picture; asked for the whole by anyone, or
/// by nobody of this host, it is whole -- and a tick asking beside a set
/// does not take the set's frame away.
#[test]
fn a_frame_is_whole_unless_only_a_tick_asked_for_it() {
    let asked = Asked::default();
    assert!(asked.whole(), "nobody asked: the platform's frame is whole");
    asked.want_live();
    assert!(!asked.whole(), "a tick alone asks for what moves");
    asked.want_whole();
    asked.want_live();
    assert!(asked.whole(), "a set beside a tick is still drawn whole");
    asked.drawn();
    assert!(asked.whole(), "and the next one starts from nobody asking");
}

/// The viewport is the rect **intersected** with the framebuffer, not its
/// origin clamped into it: a lane starting above the window keeps its far
/// edge where it is instead of sliding down, and the framing built from the
/// pair then cuts the picture there.
#[test]
fn a_viewport_is_the_intersection_and_the_framing_follows() {
    let (fb_w, fb_h) = (800u32, 600u32);
    // Wholly inside: the viewport is the rect and nothing is framed.
    let inside = Rect::new(10.0, 20.0, 300.0, 120.0);
    assert_eq!(
        clamp_viewport(inside, fb_w, fb_h),
        (10.0, 20.0, 300.0, 120.0)
    );
    assert_eq!(framing_of(inside, fb_w, fb_h), Framing::IDENTITY);

    // Past the bottom: the height is what is left, and the picture keeps
    // its size (a scale of 2 for half of it showing).
    let below = Rect::new(0.0, 560.0, 300.0, 80.0);
    assert_eq!(clamp_viewport(below, fb_w, fb_h), (0.0, 560.0, 300.0, 40.0));
    assert_eq!(framing_of(below, fb_w, fb_h).scale[1], 2.0);

    // Above the top: the far edge stays at y 40, so 40 px are visible -
    // where clamping the origin would have kept the full 80 and slid the
    // whole picture down into the window.
    let above = Rect::new(0.0, -40.0, 300.0, 80.0);
    assert_eq!(clamp_viewport(above, fb_w, fb_h), (0.0, 0.0, 300.0, 40.0));
    let f = framing_of(above, fb_w, fb_h);
    assert_eq!(f.scale[1], 2.0);
    assert!(
        (f.apply(0.0, -1.0).1 + 1.0).abs() < 1e-6,
        "the bottom edge holds"
    );

    // Entirely outside: an empty viewport, which the caller skips.
    let gone = Rect::new(0.0, 700.0, 300.0, 80.0);
    assert_eq!(clamp_viewport(gone, fb_w, fb_h).3, 0.0);
}

fn editor(ruler: Ruler, ruler_y: RulerY) -> EditorProps {
    EditorProps {
        // A test fixture's axis has no air: what it checks is placement,
        // not how far a hand may open the vertical.
        y_headroom: 1.0,
        y_measure: crate::host::widget::YMeasure::Value,
        edit_window: 0.0,
        y_parked: None,
        ruler,
        ruler_strip: true,
        dir: crate::host::widget::RulerDir::Up,
        ruler_y,
        ruler_y_strip: true,
        sample_rate: 0.0,
        bit_depth: 16,
        tempo: 1.0,
        tempo_map: None,
        beat_at: 0.0,
        quant: 4.0,
        bars: Default::default(),
        meter_map: Default::default(),
        grid: 0.0,
        grid_snap: true,
        grid_relative: false,
        grid_lines: true,
        autofit: true,
        sel_start: 0.0,
        sel_len: 0.0,
        x_start: 0.0,
        x_len: 1.0,
        playhead_at: -1.0,
        playhead: -1.0,
        cursor: -1.0,
        playhead_loop_start: 0.0,
        playhead_loop_len: 0.0,
        y_start: 0.0,
        y_len: 1.0,
        sel_min: 0.0,
        sel_max: 0.0,
        sel_mask: None,
        brush: 16.0,
        drawn: None,
        link: None,
        offset: 0.0,
        markers: None,
        spans: None,
        changes: None,
        punch: Vec::new(),
        held_marker: Default::default(),
        held_span: Default::default(),
        held_punch: Default::default(),
        held_change: Default::default(),
        ruler_menu: Vec::new(),
        span_menu: Vec::new(),
    }
}

/// The two paint props reach the frame through one door, and each in its
/// own units: the opacity is already resolved (it composed down the tree at
/// the mutation point), while the radius is a **logical** length that the
/// placement's own table turns into pixels -- so a widget seen at a HiDPI
/// scale rounds by as much as it grew, and one that asked for neither draws
/// exactly what it always drew.
#[test]
fn the_ink_of_a_placement_carries_the_opacity_and_scales_the_radius() {
    use crate::host::guidef::GuiNode;
    use crate::host::widget::{Widget, resolve_style};

    let json = r#"{"type":"window","margin":0,"opacity":0.5,"children":[
            {"id":7,"type":"button","label":"go","radius":6},
            {"id":8,"type":"button","label":"plain"}]}"#;
    let mut tree = Widget::from_node(1, &GuiNode::parse(json.as_bytes()).unwrap(), &[]).unwrap();
    resolve_style(&mut tree, &Arc::new(Theme::default()));
    for (scale, want_radius) in [(1.0, 6.0), (2.0, 12.0)] {
        let m = Metrics::default().resolved(scale);
        let placed = layout::layout(Rect::new(0.0, 0.0, 400.0, 200.0), &tree, &m);
        let ink = |id: i32| {
            ink_of(
                placed
                    .iter()
                    .find(|p| p.widget.id == Some(id))
                    .expect("placed"),
            )
        };
        assert_eq!(ink(7).radius, want_radius);
        assert_eq!(ink(7).alpha, 0.5, "the window's fade reaches its buttons");
        assert_eq!(ink(8).radius, 0.0, "a widget that said nothing is square");
    }
}

#[test]
fn timeline_body_reserves_the_ruler_strip_and_the_group_gutter() {
    let rect = Rect::new(10.0, 10.0, 400.0, 200.0);
    let m = Metrics::default();
    // The x ruler takes the bottom strip; the gutter is the group's, so a
    // view alone with its value ruler indents by that ruler's width.
    let body = timeline_body(
        rect,
        &editor(Ruler::Time, RulerY::Norm),
        false,
        m.ruler_w,
        &m,
    );
    assert_eq!(body.h, 200.0 - m.ruler_h);
    assert_eq!(body.x, 10.0 + m.ruler_w);
    assert_eq!(body.w, 400.0 - m.ruler_w);
    // Each is independently optional.
    let x_only = timeline_body(rect, &editor(Ruler::Time, RulerY::Off), false, 0.0, &m);
    assert_eq!((x_only.x, x_only.w), (10.0, 400.0));
    assert_eq!(x_only.h, 200.0 - m.ruler_h);
    let y_only = timeline_body(rect, &editor(Ruler::Off, RulerY::Hz), false, m.ruler_w, &m);
    assert_eq!(y_only.h, 200.0);
    assert_eq!(y_only.x, 10.0 + m.ruler_w);
    assert_eq!(
        timeline_body(rect, &editor(Ruler::Off, RulerY::Off), false, 0.0, &m),
        rect
    );
    // A **labelled** view gives up the same strip a labelled control does:
    // the picture starts below the caption instead of under it. It stacks
    // with the ruler, since the two take opposite ends of the rect.
    let strip = crate::host::widget::size::label_strip(true, m.text_scale, &m) + m.pad;
    assert!(strip > 0.0, "a labelled widget reserves a strip");
    let titled = timeline_body(rect, &editor(Ruler::Off, RulerY::Off), true, 0.0, &m);
    assert_eq!(titled.y, 10.0 + strip);
    assert_eq!(titled.h, 200.0 - strip);
    let titled_ruled = timeline_body(rect, &editor(Ruler::Time, RulerY::Off), true, 0.0, &m);
    assert_eq!(titled_ruled.y, 10.0 + strip);
    assert_eq!(titled_ruled.h, 200.0 - strip - m.ruler_h);
    // The caption's own gap is the reason the strip is not just the text's
    // height: the picture starts a pad below the line, exactly as a
    // control's body does, and never against it.
    assert_eq!(
        titled.y,
        10.0 + crate::host::graphics::controls::label_height(rect.h, true, m.text_scale, &m)
            + m.pad,
        "the same formula controls::body_rect uses vertically"
    );

    // Sharing an axis with a lane, the same view starts its trace where the
    // lane starts its clips -- the indent is the axis', not the widget's.
    let shared = timeline_body(
        rect,
        &editor(Ruler::Off, RulerY::Norm),
        false,
        m.header_w,
        &m,
    );
    assert_eq!(shared.x, 10.0 + m.header_w);
}

/// **The note the draw pass leaves**: a zoom past the summary over a span
/// nothing covers is a fetch owed, and every other case is silence.
#[test]
fn only_a_zoom_past_the_summary_over_uncovered_samples_asks_for_a_span() {
    use crate::waveform::WaveformData;
    // Long enough that the whole of it, over 800 px, is coarser than a
    // bucket -- which is what "zoomed out" means for this question.
    let (bucket, frames) = (256usize, 256 * 4_000);
    let told = WaveformView::new(WaveformData::with_multi_pyramid(
        clausters_core::analysis::peaks::MultiPyramid::empty(frames, 1, bucket),
    ));
    let wide = View {
        start: 0.0,
        len: frames as f64,
    };
    assert_eq!(
        owed(&told, &wide, 800.0, None, Reach::Around),
        None,
        "zoomed out, the summary is the answer"
    );
    let close = View {
        start: 1_000.0,
        len: 2_000.0,
    };
    assert_eq!(
        owed(&told, &close, 800.0, None, Reach::Around),
        Some(Owed::Samples { a: 0, b: 4_000 }),
        "past the bucket over samples it cannot answer for: the view and \
             half a view past either edge"
    );

    // A run over the view alone is asked again: a pan would leave it
    // at once, so what is held reaches a quarter of a view past it.
    let mut data = WaveformData::with_multi_pyramid(
        clausters_core::analysis::peaks::MultiPyramid::empty(frames, 1, bucket),
    );
    assert!(data.set_window(1_000, 1, &vec![0.0; 2_000]));
    let edge = WaveformView::new(data);
    assert_eq!(
        owed(&edge, &close, 800.0, None, Reach::Around),
        Some(Owed::Samples { a: 0, b: 4_000 })
    );

    // The same view once the run asked has arrived: nothing more is owed.
    let mut data = WaveformData::with_multi_pyramid(
        clausters_core::analysis::peaks::MultiPyramid::empty(frames, 1, bucket),
    );
    assert!(data.set_window(0, 1, &vec![0.0; 4_000]));
    let covered = WaveformView::new(data);
    assert_eq!(owed(&covered, &close, 800.0, None, Reach::Around), None);

    // And a view that owns its samples never asks.
    let owned = WaveformView::new(WaveformData::from_interleaved(
        &vec![0.0; frames],
        1,
        bucket,
    ));
    assert_eq!(owed(&owned, &close, 800.0, None, Reach::Around), None);
}

/// **A view that follows asks two views ahead of it**, and nothing
/// behind, and asks again only when what is held reaches less than a
/// whole view ahead: a page turned is then drawn from what is held.
#[test]
fn a_view_that_follows_asks_ahead_of_it() {
    use crate::waveform::WaveformData;
    let (bucket, frames) = (256usize, 256 * 4_000);
    let held = |a: usize, b: usize| {
        let mut data = WaveformData::with_multi_pyramid(
            clausters_core::analysis::peaks::MultiPyramid::empty(frames, 1, bucket),
        );
        if b > a {
            assert!(data.set_window(a, 1, &vec![0.0; b - a]));
        }
        WaveformView::new(data)
    };
    let close = View {
        start: 1_000.0,
        len: 2_000.0,
    };
    assert_eq!(
        owed(&held(0, 0), &close, 800.0, None, Reach::Ahead),
        Some(Owed::Samples { a: 1_000, b: 7_000 }),
        "the view and two views past its later edge"
    );
    assert_eq!(
        owed(&held(1_000, 5_000), &close, 800.0, None, Reach::Ahead),
        None,
        "a view held ahead is enough"
    );
    assert_eq!(
        owed(&held(1_000, 4_900), &close, 800.0, None, Reach::Ahead),
        Some(Owed::Samples { a: 1_000, b: 7_000 }),
        "less than that asks again"
    );
}

/// **A view that follows is owed what is ahead of it and nothing behind**:
/// the view and half a view ahead first, since it moves on while they come,
/// then two views ahead, so the next page is here whole before it turns.
#[test]
fn a_view_that_follows_is_owed_the_tiles_ahead_of_it() {
    let grid = tiles::Grid::of_take((4096, 256, 0), 48_000.0, 14_400_000);
    let (at, len) = (7_344_000.0, 192_000.0);
    let shown = tiles::Shown {
        start: at,
        len,
        width: 800.0,
        bins: 0..200,
    };
    let mut held = tiles::Index::default();
    let blank = vec![0u8; grid.tile_bytes()];
    let mut spans = Vec::new();
    while let Some(Owed::Tiles(owed)) = tiles_owed_of(
        &grid,
        Some(&held),
        (false, false),
        false,
        &shown,
        Reach::Ahead,
    ) {
        let hop = (grid.hop_at(owed.run.level) * tiles::COLUMNS) as f64;
        spans.push((owed.run.tiles.0 as f64 * hop, owed.run.tiles.1 as f64 * hop));
        for tile in owed.run.each() {
            held.place(&grid, tile, &blank);
        }
        // a tile either side is what the grid rounds to
        assert!(spans[0].0 > at - 2.0 * hop, "nothing behind: {spans:?}");
        assert!(spans[0].1 >= at + 1.5 * len, "and ahead at once: {spans:?}");
        assert!(spans.len() < 4, "{spans:?}");
    }
    assert!(spans.last().unwrap().1 >= at + 3.0 * len, "{spans:?}");
}

/// **A texture over a summary asks its samples at any zoom**: zoomed
/// out, where the trace's summary answers, the spectrogram still has
/// nothing to analyze. What is held covers it once it lands, a view
/// past [`TEXTURE_SPAN`] asks that much about its middle and is covered
/// by it, and a view that owns its samples never asks.
#[test]
fn a_texture_over_a_summary_asks_its_samples_at_any_zoom() {
    use crate::waveform::WaveformData;
    let (bucket, frames) = (256usize, 256 * 4_000usize);
    let summary = || {
        WaveformData::with_multi_pyramid(clausters_core::analysis::peaks::MultiPyramid::empty(
            frames, 1, bucket,
        ))
    };
    let wide = View {
        start: 0.0,
        len: frames as f64,
    };
    let told = WaveformView::new(summary());
    assert_eq!(
        owed(&told, &wide, 800.0, None, Reach::Around),
        None,
        "the trace's answer"
    );
    assert_eq!(
        texture_owed(&told, &wide, None, Reach::Around),
        Some(Owed::Run { a: 0, b: frames }),
        "the texture's: the whole take, which the view shows"
    );
    let mut data = summary();
    assert!(data.set_window(0, 1, &vec![0.0; frames]));
    assert_eq!(
        texture_owed(&WaveformView::new(data), &wide, None, Reach::Around),
        None
    );

    let long = 4 * TEXTURE_SPAN;
    let all = View {
        start: 0.0,
        len: long as f64,
    };
    let told = WaveformView::new(WaveformData::with_multi_pyramid(
        clausters_core::analysis::peaks::MultiPyramid::empty(long, 1, bucket),
    ));
    let middle = long / 2 - TEXTURE_SPAN / 2;
    assert_eq!(
        texture_owed(&told, &all, None, Reach::Around),
        Some(Owed::Run {
            a: middle,
            b: middle + TEXTURE_SPAN
        })
    );
    let mut data = WaveformData::with_multi_pyramid(
        clausters_core::analysis::peaks::MultiPyramid::empty(long, 1, bucket),
    );
    assert!(data.set_window(middle, 1, &vec![0.0; TEXTURE_SPAN]));
    assert_eq!(
        texture_owed(&WaveformView::new(data), &all, None, Reach::Around),
        None,
        "the run asked is the run that answers: nothing asked again"
    );

    let owned = WaveformView::new(WaveformData::from_interleaved(
        &vec![0.0; frames],
        1,
        bucket,
    ));
    assert_eq!(texture_owed(&owned, &wide, None, Reach::Around), None);
}

/// **A take being recorded is asked for what is behind its frontier.** The
/// span is clamped to `written` and never crosses it: a page zoomed past
/// its summary reads the samples that are final, and nothing over the zeros
/// the buffer is still holding.
#[test]
fn a_recording_asks_for_the_span_behind_its_frontier_and_no_further() {
    use crate::waveform::WaveformData;
    let (bucket, frames) = (256usize, 256 * 4_000);
    let told = WaveformView::new(WaveformData::with_multi_pyramid(
        clausters_core::analysis::peaks::MultiPyramid::empty(frames, 1, bucket),
    ));
    let close = View {
        start: 1_000.0,
        len: 2_000.0,
    };
    assert_eq!(
        owed(&told, &close, 800.0, Some(10_000), Reach::Around),
        Some(Owed::Samples { a: 0, b: 4_000 }),
        "wholly behind the frontier: the same span a finished take asks for"
    );
    assert_eq!(
        owed(&told, &close, 800.0, Some(2_000), Reach::Around),
        Some(Owed::Samples { a: 0, b: 2_000 }),
        "straddling it: only the settled half"
    );
    assert_eq!(
        owed(&told, &close, 800.0, Some(500), Reach::Around),
        None,
        "wholly past it: there is nothing written to read"
    );
    assert_eq!(
        owed(&told, &close, 800.0, Some(0), Reach::Around),
        None,
        "a take nothing has been written into yet"
    );
    // Zoomed out it is still the summary's answer, recording or not.
    let wide = View {
        start: 0.0,
        len: frames as f64,
    };
    assert_eq!(owed(&told, &wide, 800.0, Some(10_000), Reach::Around), None);
}

/// **What is owed is a finer summary, until a summary stops being worth
/// asking for.** The same view at three zooms answers three ways: the
/// summary it has, a grid it can be sent in one reply, and the samples.
#[test]
fn a_zoom_past_the_summary_asks_for_a_finer_grid_and_not_for_the_samples() {
    use crate::waveform::WaveformData;
    let (bucket, frames) = (256usize, 256 * 4_000);
    let told = WaveformView::new(WaveformData::with_multi_pyramid(
        clausters_core::analysis::peaks::MultiPyramid::empty(frames, 1, bucket),
    ));
    // 800 px over 256 000 frames: 320 samples a pixel, coarser than the
    // bucket, and the summary is already the answer.
    let out = View {
        start: 0.0,
        len: 256_000.0,
    };
    assert_eq!(owed(&told, &out, 800.0, None, Reach::Around), None);

    // 800 px over 51 200 frames: 64 samples a pixel. What draws that is one
    // min/max pair per column, which is 800 pairs -- and asking for the
    // samples would be 51 200 of them, a few hundred kilobytes through a
    // 64 KiB carrier, to compute a few kilobytes' worth.
    let mid = View {
        start: 0.0,
        len: 51_200.0,
    };
    assert_eq!(
        owed(&told, &mid, 800.0, None, Reach::Around),
        Some(Owed::Summary {
            a: 0,
            b: 76_800,
            bucket: 32,
            seen: (0, 51_200),
        }),
        "two buckets a column, finer than the view's own"
    );

    // 800 px over 3 200 frames: four samples a pixel. A grid there would be
    // two samples a bucket -- three floats to describe two -- so the
    // samples are both cheaper and exact.
    let deep = View {
        start: 0.0,
        len: 12_800.0,
    };
    assert_eq!(
        owed(&told, &deep, 800.0, None, Reach::Around),
        Some(Owed::Samples { a: 0, b: 19_200 }),
    );
}

/// The grid a span is asked at: a power of two, two of them to a column,
/// coarsened until one reply holds the span, and `None` where the samples
/// are the better answer.
#[test]
fn the_detail_grid_holds_two_buckets_a_column_and_fits_one_reply() {
    let base = 256;
    for (per_px, want) in [
        (256.0, Some(128)),
        (64.0, Some(32)),
        (63.0, Some(16)),
        (32.0, Some(16)),
        (31.9, None),
        (8.0, None),
        (0.5, None),
    ] {
        assert_eq!(
            detail_bucket(per_px, 8_192, base),
            want,
            "at {per_px} samples a pixel"
        );
    }
    // Never as coarse as the view's own summary: there would be nothing to
    // gain, and the report belongs in the pyramid itself.
    assert_eq!(detail_bucket(512.0, 8_192, base), None);
    assert_eq!(detail_bucket(1_000.0, 8_192, base), None);
    // A span too long for one reply is summarized coarser rather than in
    // two, because a grid is replaced and not extended.
    let long = DETAIL_GRID_BUCKETS * 64;
    assert_eq!(detail_bucket(64.0, long, base), Some(64));
    assert_eq!(
        detail_bucket(64.0, long * 8, base),
        None,
        "not without passing the view's own"
    );
    assert_eq!(detail_bucket(64.0, 0, base), None);
}

#[test]
fn placed_nav_shifts_the_body_window_by_the_offset() {
    let nav = View {
        start: 100.0,
        len: 400.0,
    };
    // The un-placed default is the identity.
    assert_eq!(placed_nav(&nav, 0.0), nav);
    // A member placed at timeline sample 100 draws its data sample 0 there:
    // the local window starts one clip-length earlier.
    let placed = placed_nav(&nav, 100.0);
    assert_eq!((placed.start, placed.len), (0.0, 400.0));
    // Placing further right pushes the local window negative (data before
    // the visible origin) without changing the span.
    let placed = placed_nav(&nav, 250.0);
    assert_eq!((placed.start, placed.len), (-150.0, 400.0));
}

#[test]
fn deinterleave_splits_frames_and_drops_the_partial_tail() {
    let flat = [1.0, -1.0, 2.0, -2.0, 3.0];
    let chans = deinterleave(&flat, 2);
    assert_eq!(chans, vec![vec![1.0, 2.0], vec![-1.0, -2.0]]);
    assert_eq!(deinterleave(&flat, 1).len(), 1);
    assert_eq!(deinterleave(&flat, 1)[0].len(), 5);
}

/// A channel is analyzed at the hop asked for, however many textures
/// wide that makes it: what bounds a transform is the memory it takes
/// (`spectrogram::hop_capped`), and the card is shown a window of it.
#[test]
fn stft_channels_keep_the_hop_past_a_textures_width() {
    let n = 200_000;
    let chan: Vec<f32> = (0..n).map(|i| (i as f32 * 0.01).sin()).collect();
    let stacks = stft_channels(vec![chan], (256, 8, 0), 48_000.0);
    assert_eq!(stacks.len(), 1);
    assert_eq!(stacks[0].hop(), 8);
    assert!(stacks[0].n_frames() > 2 * crate::spectrogram::MAX_ROLLING_FRAMES);
    assert!(stacks[0].n_frames() <= crate::spectrogram::max_frames(256));
    assert_eq!(stacks[0].total_samples(), n);
}

/// **A box read backwards turns each layer that displays its take, and
/// nothing drawn after them**: a layer drawn right of the body's middle lands
/// as far left of it, under the mirror of its clip and with the clips put
/// back, while a
/// caption written once the layers are drawn stays where it was placed. A
/// box read forwards draws its layers as they are.
#[test]
fn a_reversed_box_turns_its_layers_and_not_their_captions() {
    let body = Rect::new(0.0, 0.0, 100.0, 20.0);
    let clip = Some(Rect::new(0.0, 0.0, 80.0, 20.0));
    let layer = |mirrored: bool| {
        let (mut mesh, mut over) = (Mesh::new(), Mesh::new());
        mesh.set_clip(clip);
        over.set_clip(clip);
        let mut seen = None;
        super::draw::display_layer(
            &mut mesh,
            &mut over,
            mirrored.then_some(body.x + body.w * 0.5),
            |mesh, over| {
                seen = Some((mesh.clip(), over.clip()));
                mesh.rect(Rect::new(60.0, 0.0, 10.0, 20.0), [1.0; 4]);
                over.rect(Rect::new(90.0, 0.0, 5.0, 5.0), [1.0; 4]);
            },
        );
        assert_eq!((mesh.clip(), over.clip()), (clip, clip), "the clips back");
        // a caption, written after the layers
        mesh.rect(Rect::new(10.0, 0.0, 10.0, 5.0), [1.0; 4]);
        let xs: Vec<f32> = mesh.positions().map(|(x, _)| x).collect();
        let over_xs: Vec<f32> = over.positions().map(|(x, _)| x).collect();
        (xs, over_xs, seen.unwrap())
    };
    let (xs, over_xs, seen) = layer(true);
    let (layer_xs, caption_xs) = xs.split_at(6);
    assert!(
        layer_xs.iter().all(|x| (30.0..=40.0).contains(x)),
        "{layer_xs:?}"
    );
    assert!(
        over_xs.iter().all(|x| (5.0..=10.0).contains(x)),
        "{over_xs:?}"
    );
    assert!(
        caption_xs.iter().all(|x| (10.0..=20.0).contains(x)),
        "{caption_xs:?}"
    );
    let turned = Some(Rect::new(20.0, 0.0, 80.0, 20.0));
    assert_eq!(seen, (turned, turned), "drawn under the mirror of its clip");

    let (xs, _, seen) = layer(false);
    let (layer_xs, _) = xs.split_at(6);
    assert!(
        layer_xs.iter().all(|x| (60.0..=70.0).contains(x)),
        "{layer_xs:?}"
    );
    assert_eq!(seen, (clip, clip));
}

/// **A ruler's spans take a lane along the edge away from its ticks**, as
/// tall as a caption and never more than half the strip, and the ticks keep
/// the rest; the spans parse from their flat quadruples, an empty one
/// dropped.
#[test]
fn a_ruler_s_spans_take_the_far_edge() {
    use crate::host::widget::RulerDir;
    let m = Metrics::default();
    let strip = Rect::new(0.0, 0.0, 400.0, 34.0);
    let (lane, ticks) = span_lane(&m, strip, RulerDir::Down);
    assert_eq!(lane.y, 0.0, "away from ticks that face down");
    assert_eq!(ticks.y, lane.h);
    assert_eq!(lane.h + ticks.h, strip.h);
    assert!(lane.h >= font::height(m.caption_scale));
    let (lane, ticks) = span_lane(&m, strip, RulerDir::Up);
    assert_eq!((ticks.y, lane.y + lane.h), (0.0, strip.h));
    let short = Rect::new(0.0, 0.0, 400.0, 10.0);
    assert!(span_lane(&m, short, RulerDir::Down).0.h <= 5.0);
    let mut editor = crate::host::widget::EditorProps::parse_ruler(&serde_json::Map::new());
    assert!(editor.spans.is_none(), "no spans stated, no lane");
    assert!(editor.apply(
        "spans",
        &serde_json::json!([
            0.0, 10.0, "intro", "", 5.0, 5.0, "empty", "", 10.0, 20.0, "verse", "#ff0000"
        ])
    ));
    let spans = editor.spans.unwrap();
    assert_eq!(spans.len(), 2);
    assert_eq!(spans[1].color.as_deref(), Some("#ff0000"));
}
