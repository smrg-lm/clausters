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

/// **Columns kept across a redefine are current for its own fetch and
/// for no edit after it**: the placement of the redefine's fetch, over a
/// take as long, owes nothing; a view told to read again owes the new
/// take's columns even when that fetch never came and the edit is as long
/// as the take was -- an undo after a Save as once kept drawing the edit
/// it undid.
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn columns_kept_across_a_redefine_are_not_current_for_an_edit() {
    use crate::host::widget::element::SlotKey;
    let Ok(gpu) = pollster::block_on(Gpu::offscreen(64, 64, 1)) else {
        eprintln!("no adapter on this machine: nothing to draw offscreen with");
        return;
    };
    let renderers = Renderers::new(&gpu.device, gpu.target());
    let total = 96_000;
    let slot = || {
        let stft = Stft::of_span(
            vec![0.5; 257 * 8],
            257,
            0,
            total / 8 + 1,
            512,
            48_000.0,
            total,
        )
        .expect("a whole take's columns");
        spectrogram_slot(vec![stft], &gpu, &renderers).expect("a slot")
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
    assert!(kept[&at].keeps_columns(total));
    assert_eq!(kept[&at].stale.get(), None, "the redefine's own fetch");

    let kept = carry(slot());
    reread_spectrograms(&kept, &[(1, 7, false)]);
    assert!(kept[&at].keeps_columns(total));
    assert_eq!(kept[&at].stale.get(), Some(total), "an edit as long");

    let kept = carry(slot());
    reread_spectrograms(&kept, &[(2, 7, false)]);
    assert!(kept[&at].keeps_columns(total));
    assert_eq!(kept[&at].stale.get(), None, "another view's edit");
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
    assert_eq!(whole.views[0].covers(), (f64::NEG_INFINITY, f64::INFINITY));
    assert!(whole.views[0].is_whole(), "the run is the whole take");
    let (a, b) = run(0, 30_000).views[0].covers();
    assert!(a == f64::NEG_INFINITY && b < 30_000.0, "from the start");
    let (a, b) = run(60_000, total).views[0].covers();
    assert!(a > 60_000.0 && b == f64::INFINITY, "to the end");
    let inside = run(20_000, 40_000);
    let (a, b) = inside.views[0].covers();
    assert!(a > 20_000.0 && b < 40_000.0, "where its columns are");
    assert!(!inside.views[0].is_whole());
}

/// **A picture of the whole take by an analysis left is kept, and going
/// back to that analysis draws it again with nothing asked**: over the
/// whole take the view becomes it, over a span the overview does, and
/// the one it replaces is kept in its place. An edit keeps none.
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn a_picture_of_an_analysis_left_is_brought_back() {
    let Ok(gpu) = pollster::block_on(Gpu::offscreen(64, 64, 1)) else {
        eprintln!("no adapter on this machine: nothing to draw offscreen with");
        return;
    };
    let renderers = Renderers::new(&gpu.device, gpu.target());
    let total = 480_000;
    let whole = |window: usize| {
        let bins = window / 2 + 1;
        Stft::of_span(
            vec![0.5; bins * 60],
            bins,
            0,
            total / 60 + 1,
            window,
            48_000.0,
            total,
        )
        .expect("a whole take's columns")
        .with_analysis(window / 2, 0)
    };
    let slot = |stft: Stft| spectrogram_slot(vec![stft], &gpu, &renderers).expect("a slot");
    let (a, b) = ((1024, 512, 0), (4096, 2048, 0));
    let nav = View::full(total);

    let mut shown = slot(whole(4096));
    keep_overviews(&mut shown, slot(whole(1024)));
    assert!(shown.views[0].analyzed_as(b));
    assert!(shown.views[0].can_recall(a), "the analysis left is kept");
    assert!(
        columns_owed(&shown, &nav, 400.0, a, Reach::Around).is_none(),
        "nothing is asked"
    );
    assert!(shown.views[0].recall(a));
    assert!(shown.views[0].analyzed_as(a), "the whole take is it again");
    assert!(
        shown.views[0].can_recall(b),
        "and the one it replaced is kept"
    );

    let bins = 2049;
    let span = Stft::of_span(
        vec![0.5; bins * 8],
        bins,
        96_000,
        2048,
        4096,
        48_000.0,
        total,
    )
    .expect("a span's columns")
    .with_analysis(2048, 0);
    let mut zoomed = slot(span);
    keep_overviews(&mut zoomed, shown);
    let view = &mut zoomed.views[0];
    assert!(view.overview().is_some_and(|o| o.analyzed_as(a)));
    assert!(view.recall(b), "the overview of the span's own analysis");
    assert!(view.overview().is_some_and(|o| o.analyzed_as(b)));
    assert!(view.can_recall(a));

    zoomed.stale.set(Some(total));
    let mut edited = slot(whole(1024));
    keep_overviews(&mut edited, zoomed);
    assert!(!edited.views[0].can_recall(b), "an edit keeps none");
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
        held_marker: Default::default(),
        held_span: Default::default(),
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

/// **A view that follows catches up with its columns**: where nothing
/// held draws it (after a jump), what it asks first reaches half a view
/// ahead, so once it lands and the view has moved on, the view is still
/// drawn by it and asks for the span ahead, and not for itself alone again
/// at every step; and that span holds the next page whole.
#[test]
fn a_view_that_follows_catches_up_with_its_columns() {
    let (window, hop, total) = (4096usize, 256usize, 14_400_000usize);
    let analysis = (window, hop, 0);
    let span_of = |owed: Option<Owed>| match owed {
        Some(Owed::Columns(span)) => Some((span.start, span.start + span.columns * span.hop)),
        _ => None,
    };
    let held = |(a, b): (usize, usize)| {
        let bins = window / 2;
        let columns = (b - a) / hop;
        Stft::of_span(
            vec![0.5; bins * columns],
            bins,
            a,
            hop,
            window,
            48_000.0,
            total,
        )
        .expect("a span's columns")
        .with_analysis(hop, 0)
    };
    let len = 192_000.0;
    let view = |start: f64| View { start, len };
    // jumped near the end: what is held is of where the view was
    let before = held((0, 2 * len as usize));
    let at = 13_344_000.0;
    let asked = span_of(columns_owed_of(
        &before,
        None,
        None,
        &view(at),
        800.0,
        analysis,
        Reach::Ahead,
    ))
    .expect("the view is asked for");
    assert!(
        asked.0 as f64 <= at && asked.1 as f64 >= at + 1.5 * len,
        "the view and half a view ahead: {asked:?}"
    );
    assert!(
        (asked.1 as f64) < at + 2.0 * len,
        "and no more, so it comes soon: {asked:?}"
    );
    // it lands, and the view has moved on meanwhile
    let landed = held(asked);
    let moved = at + 0.1 * len;
    let next = span_of(columns_owed_of(
        &landed,
        None,
        None,
        &view(moved),
        800.0,
        analysis,
        Reach::Ahead,
    ))
    .expect("the span ahead is asked");
    assert!(
        next.1 as f64 >= moved + 3.0 * len - hop as f64,
        "two views ahead of where it is, not itself alone: {next:?}"
    );
    // a page turned is drawn from what is held, and asks nothing yet
    let held_far = held(next);
    let turned = moved + len;
    assert_eq!(
        span_of(columns_owed_of(
            &held_far,
            None,
            None,
            &view(turned),
            800.0,
            analysis,
            Reach::Ahead,
        )),
        None,
        "the next page is held whole"
    );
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
    assert!(stacks[0].n_frames() > crate::spectrogram::MAX_FRAMES);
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
