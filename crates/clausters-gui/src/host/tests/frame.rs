//! The frame's tests that draw a window through a host: offscreen frames,
//! the live layers over a whole one, what a frame and a change cost.

use crate::gpu::Gpu;
use crate::host::frame::*;
use crate::host::status;
use crate::host::world::World;
use crate::view::Renderers;
use clausters_gui_draw::paint::Mesh;
use clausters_gui_draw::rect::Rect;
use draw::*;
use std::collections::HashMap;

/// **A window drawn offscreen and read back is the window's picture**:
/// the size of its framebuffer, the theme's background where nothing is
/// drawn and something else where a slider is -- through the one pass the
/// screen's frame takes. Skipped, and said so, on a machine where no
/// adapter answers at all, a software one included.
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn a_window_is_drawn_offscreen_and_read_back() {
    use clausters_core::wire::osc::{OscMessage, OscPacket, OscType};

    let Ok(mut gpu) = pollster::block_on(Gpu::offscreen(320, 200, 4)) else {
        eprintln!("no adapter on this machine: nothing to draw offscreen with");
        return;
    };
    let mut host = crate::host::Host::new();
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: crate::host::protocol::GUI_DEF.into(),
            args: vec![
                OscType::Int(1),
                OscType::String(
                    r#"{"type":"window","w":320,"h":200,"children":[
                            {"id":2,"type":"slider","value":0.7}]}"#
                        .into(),
                ),
            ],
        }),
        crate::host::protocol::ClientId::Udp(std::net::SocketAddr::from((
            std::net::Ipv4Addr::LOCALHOST,
            9000,
        ))),
    );
    let mut renderers = Renderers::new(&gpu.device, gpu.target());
    let mut batches = Batches::new(&gpu.device, gpu.target());
    let inputs = FrameInputs {
        metrics: host.metrics_for(1),
        world: World {
            timelines: host.timelines(),
            ..World::default()
        },
        ..FrameInputs::default()
    };
    let readback = capture(
        &mut gpu,
        &mut renderers,
        &mut batches,
        &mut HashMap::new(),
        &mut HashMap::new(),
        &mut HashMap::new(),
        host.window_def(1).expect("the window is defined"),
        &inputs,
        &host.theme,
    )
    .expect("a plain window reads back");
    readback.wait(&gpu.device).expect("the card maps it");
    let (w, h, rgba) = readback.pixels();
    assert_eq!((w, h), (320, 200));
    let background = clear_color(&host.theme);
    let bg = [background.r, background.g, background.b].map(|c| (c * 255.0).round() as i32);
    let differs = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| (0..3).any(|c| (i32::from(px[c]) - bg[c]).abs() > 2))
        .count();
    assert_eq!(
        &rgba[..3].iter().map(|&c| i32::from(c)).collect::<Vec<_>>(),
        &bg,
        "the corner is the background"
    );
    assert!(
        differs > 500,
        "the slider is drawn: {differs} pixels differ"
    );
}

/// **The work of a dock stands on the window's ground**, as the work it
/// holds did before its dock gathered it into one leaf: the group a work
/// is drawn in has no wash of its own, while a panel beside it keeps its
/// panel's ground. Skipped, and said so, where no adapter answers.
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn a_dock_s_work_stands_on_the_window_s_ground() {
    use clausters_core::wire::osc::{OscMessage, OscPacket, OscType};

    let Ok(mut gpu) = pollster::block_on(Gpu::offscreen(400, 200, 1)) else {
        eprintln!("no adapter on this machine: nothing to draw offscreen with");
        return;
    };
    let mut host = crate::host::Host::new();
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: crate::host::protocol::GUI_DEF.into(),
            args: vec![
                OscType::Int(1),
                OscType::String(
                    r#"{"type":"window","w":400,"h":200,"margin":0,"status":0,"children":[
                        {"id":5,"type":"dock","children":[
                            {"id":10,"type":"layout","flow":"col","children":[
                                {"id":11,"type":"label","text":"work","h":20}]},
                            {"id":12,"type":"layout","title":"Panel","w":150,
                             "remember":"panel","children":[
                                {"id":13,"type":"label","text":"a","h":20}]}]}]}"#
                        .into(),
                ),
            ],
        }),
        crate::host::protocol::ClientId::Udp(std::net::SocketAddr::from((
            std::net::Ipv4Addr::LOCALHOST,
            9000,
        ))),
    );
    let mut renderers = Renderers::new(&gpu.device, gpu.target());
    let mut batches = Batches::new(&gpu.device, gpu.target());
    let inputs = FrameInputs {
        metrics: host.metrics_for(1),
        ..FrameInputs::default()
    };
    let readback = capture(
        &mut gpu,
        &mut renderers,
        &mut batches,
        &mut HashMap::new(),
        &mut HashMap::new(),
        &mut HashMap::new(),
        host.window_def(1).expect("the window is defined"),
        &inputs,
        &host.theme,
    )
    .expect("the window reads back");
    readback.wait(&gpu.device).expect("the card maps it");
    let (w, _, rgba) = readback.pixels();
    let at = |x: usize, y: usize| {
        let i = 4 * (y * w as usize + x);
        [0, 1, 2].map(|c| i32::from(rgba[i + c]))
    };
    let near = |a: [i32; 3], b: [i32; 3]| (0..3).all(|c| (a[c] - b[c]).abs() <= 2);
    let to_px = |c: [f32; 4]| [0, 1, 2].map(|i| (c[i] * 255.0).round() as i32);
    let background = clear_color(&host.theme);
    let ground = [background.r, background.g, background.b].map(|c| (c * 255.0).round() as i32);
    assert!(near(at(120, 150), ground), "the work: {:?}", at(120, 150));
    assert!(
        near(at(330, 150), to_px(host.theme.panel)),
        "the panel: {:?}",
        at(330, 150)
    );
}

/// **A frame of the kept picture is the single pass's frame**: a window
/// of everything that moves, drawn with its live layers in their boxes
/// over the kept picture, reads back as the same window drawn in one
/// pass: exactly when single-sampled, and multisampled but for the few
/// pixels where a live edge crosses an edge of the picture. Skipped, and
/// said so, where no adapter answers.
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn a_kept_picture_frame_is_the_single_pass_frame() {
    use crate::host::world::HeadClocks;
    use clausters_core::wire::osc::{OscMessage, OscPacket, OscType};

    struct Flat(f32);
    impl crate::host::seams::BusSource for Flat {
        fn control(&self, _index: usize) -> f32 {
            self.0
        }
    }
    for (samples, def) in [(1, MOVING), (4, MOVING), (1, BARRED), (4, BARRED)] {
        let Ok(mut gpu) = pollster::block_on(Gpu::offscreen(360, 420, samples)) else {
            eprintln!("no adapter on this machine: nothing to draw offscreen with");
            return;
        };
        let mut host = crate::host::Host::new();
        host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: crate::host::protocol::GUI_DEF.into(),
                args: vec![OscType::Int(1), OscType::String(def.into())],
            }),
            crate::host::protocol::ClientId::Udp(std::net::SocketAddr::from((
                std::net::Ipv4Addr::LOCALHOST,
                9000,
            ))),
        );
        let bus = Flat(0.6);
        let inputs = FrameInputs {
            metrics: host.metrics_for(1),
            world: World {
                bus: Some(&bus),
                clocks: HeadClocks::uniform(0.4),
                timelines: host.timelines(),
                ..World::default()
            },
            ..FrameInputs::default()
        };
        let mut renderers = Renderers::new(&gpu.device, gpu.target());
        let mut batches = Batches::new(&gpu.device, gpu.target());
        let mut read = |one_pass: bool| {
            batches.one_pass = one_pass;
            let readback = capture(
                &mut gpu,
                &mut renderers,
                &mut batches,
                &mut HashMap::new(),
                &mut HashMap::new(),
                &mut HashMap::new(),
                host.window_def(1).expect("the window is defined"),
                &inputs,
                &host.theme,
            )
            .expect("the window reads back");
            readback.wait(&gpu.device).expect("the card maps it");
            (readback.pixels().2, batches.underlay.holds((360, 420)))
        };
        let (kept, held) = read(false);
        assert!(held, "{samples} samples: the window keeps its picture");
        let (single, _) = read(true);
        // A live edge that crosses an edge of the picture inside one
        // pixel blends over the picture's resolved color rather than
        // over each sample of it: both antialiased, a few levels apart
        // on those pixels alone.
        let (mut off, mut worst) = (0, 0);
        for (a, b) in kept
            .as_chunks::<4>()
            .0
            .iter()
            .zip(single.as_chunks::<4>().0)
        {
            let d = (0..3)
                .map(|c| (i32::from(a[c]) - i32::from(b[c])).abs())
                .max()
                .unwrap_or(0);
            off += usize::from(d > 2);
            worst = worst.max(d);
        }
        let edges = if samples == 1 { 0 } else { 360 * 420 / 2000 };
        assert!(
            off <= edges && worst <= 32,
            "{samples} samples: {off} pixels differ, by up to {worst}"
        );
    }
}

/// **A pane's frame of what moves, brought up to date in parts, is the
/// single pass's frame.** A pane's texture keeps its pixels between frames,
/// so a frame of what moves copies the kept picture only into the boxes the
/// live layers were in and are in now: drawn over a frame whose playhead,
/// meter and caret stood elsewhere, the texture reads back as the window
/// drawn in one pass where they stand now. Skipped, and said so, where no
/// adapter answers.
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn a_pane_s_frame_of_what_moves_is_the_single_pass_frame() {
    use crate::host::dock::{Composer, Overlay, PaneRect};
    use crate::host::world::HeadClocks;
    use clausters_core::wire::osc::{OscMessage, OscPacket, OscType};

    struct Flat(f32);
    impl crate::host::seams::BusSource for Flat {
        fn control(&self, _index: usize) -> f32 {
            self.0
        }
    }
    let (w, h) = (360, 420);
    for (samples, def) in [(1, MOVING), (4, MOVING), (1, BARRED), (4, BARRED)] {
        let Ok(dock) = pollster::block_on(Gpu::offscreen(w, h, samples)) else {
            eprintln!("no adapter on this machine: nothing to draw offscreen with");
            return;
        };
        let mut host = crate::host::Host::new();
        host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: crate::host::protocol::GUI_DEF.into(),
                args: vec![OscType::Int(1), OscType::String(def.into())],
            }),
            crate::host::protocol::ClientId::Udp(std::net::SocketAddr::from((
                std::net::Ipv4Addr::LOCALHOST,
                9000,
            ))),
        );
        let (before, now) = (Flat(0.6), Flat(0.2));
        fn inputs<'h>(host: &'h crate::host::Host, bus: &'static Flat, at: f64) -> FrameInputs<'h> {
            FrameInputs {
                metrics: host.metrics_for(1),
                world: World {
                    bus: Some(bus),
                    clocks: HeadClocks::uniform(at),
                    timelines: host.timelines(),
                    ..World::default()
                },
                damage: host.damage(1),
                ..FrameInputs::default()
            }
        }
        let before: &'static Flat = Box::leak(Box::new(before));
        let now: &'static Flat = Box::leak(Box::new(now));
        // the pane: a whole frame, then one of what moves
        let mut pane = Gpu::pane(&dock, w, h);
        let mut renderers = Renderers::new(&pane.device, pane.target());
        let mut batches = Batches::new(&pane.device, pane.target());
        for (bus, at, whole) in [(before, 0.0, true), (now, 24_000.0, false)] {
            let drawn = render(
                &mut pane,
                &mut renderers,
                &mut batches,
                &mut HashMap::new(),
                &mut HashMap::new(),
                &mut HashMap::new(),
                host.window_def(1).expect("the window is defined"),
                &inputs(&host, bus, at),
                &host.theme,
                whole,
            );
            assert_eq!(
                drawn,
                if whole { Drawn::Whole } else { Drawn::Live },
                "{samples} samples"
            );
        }
        assert!(
            batches.partial,
            "{samples} samples: the frame of what moves is drawn in parts"
        );
        // a control the bar crosses, drawn again under it
        if def == BARRED {
            host.damage_drawn(1);
            host.handle_packet(
                OscPacket::Message(OscMessage {
                    addr: crate::host::protocol::GUI_SET.into(),
                    args: vec![
                        OscType::Int(3),
                        OscType::String("value".into()),
                        OscType::Int(1),
                    ],
                }),
                crate::host::protocol::ClientId::Udp(std::net::SocketAddr::from((
                    std::net::Ipv4Addr::LOCALHOST,
                    9000,
                ))),
            );
            batches.want_parts();
            let drawn = render(
                &mut pane,
                &mut renderers,
                &mut batches,
                &mut HashMap::new(),
                &mut HashMap::new(),
                &mut HashMap::new(),
                host.window_def(1).expect("the window is defined"),
                &inputs(&host, now, 24_000.0),
                &host.theme,
                false,
            );
            assert_eq!(drawn, Drawn::Parts, "{samples} samples");
        }
        let rect = PaneRect { x: 0, y: 0, w, h };
        let views = [(rect, pane.pane_view().expect("a pane"))];
        let readback = Composer::new(&dock.device, dock.config.format)
            .capture(
                &dock,
                clear_color(&host.theme),
                &views,
                &Overlay {
                    chrome: Mesh::new(),
                    hand: Mesh::new(),
                    floats: Vec::new(),
                    dialogs: Vec::new(),
                },
                &[],
            )
            .expect("the dock reads back");
        readback.wait(&dock.device).expect("the card maps it");
        let parts = readback.pixels().2;
        // the same window, where everything stands now, in one pass
        let mut alone = Gpu::pane(&dock, w, h);
        let mut alone_renderers = Renderers::new(&alone.device, alone.target());
        let mut alone_batches = Batches::new(&alone.device, alone.target());
        alone_batches.one_pass = true;
        let readback = capture(
            &mut alone,
            &mut alone_renderers,
            &mut alone_batches,
            &mut HashMap::new(),
            &mut HashMap::new(),
            &mut HashMap::new(),
            host.window_def(1).expect("the window is defined"),
            &inputs(&host, now, 24_000.0),
            &host.theme,
        )
        .expect("the window reads back");
        readback.wait(&alone.device).expect("the card maps it");
        let single = readback.pixels().2;
        // as for any kept picture: a live edge crossing an edge of the
        // picture inside a pixel is a few levels off, multisampled
        let (mut off, mut worst) = (0, 0);
        for (a, b) in parts
            .as_chunks::<4>()
            .0
            .iter()
            .zip(single.as_chunks::<4>().0)
        {
            let d = (0..3)
                .map(|c| (i32::from(a[c]) - i32::from(b[c])).abs())
                .max()
                .unwrap_or(0);
            off += usize::from(d > 2);
            worst = worst.max(d);
        }
        let edges = if samples == 1 {
            0
        } else {
            (w * h / 2000) as usize
        };
        assert!(
            off <= edges && worst <= 32,
            "{samples} samples: {off} pixels differ, by up to {worst}"
        );
    }
}

/// A window whose time axis follows the playing cursor: a ruler, a
/// multitrack with boxes that run past either end of the view and a roll,
/// on one navigation group -- and two rolls the scroll must not move whole:
/// one with a button standing over it, and one cut by the scroll it is in.
const SCROLLING: &str = r#"{"type":"window","children":[
        {"id":2,"type":"field","h":40,
         "axes":{"x":{"link":1,"unit":"seconds","sample_rate":48000,"follow":"continuous",
                      "markers":[[24000,"one"],[110000,"two"]]}}},
        {"id":5,"type":"multitrack","link":1,"sample_rate":48000,"weight":3,
         "tempo":2,"grid":0.25,"bars":[0,4,1,3,3,2],
         "tracks":["one","",100,0, "two","",100,0, "more","",400,0],
         "clips":["a","one",0,96000,0,"the first take",-1,
                  "b","two",60000,200000,0,"second",-1,
                  "c","one",150000,30000,0,"c",-1]},
        {"id":6,"type":"notes","link":1,"sample_rate":48000,"autofit":false,"weight":2,
         "tempo":2,"grid":0.25,"bars":[0,4,1,3,3,2],
         "min":56,"max":72,
         "notes":[0,48000,60,100,0, 50000,20000,64,100,0, 130000,9000,67,90,0]},
        {"type":"layout","flow":"free","h":130,"children":[
          {"id":12,"type":"notes","link":1,"sample_rate":48000,"autofit":false,
           "x":0,"y":0,"w":1400,"h":130,"notes":[20000,30000,62,100,0, 90000,40000,65,100,0]},
          {"id":13,"type":"button","label":"over the roll","x":700,"y":40,"w":200,"h":40}]},
        {"type":"scroll","h":90,"children":[
          {"id":14,"type":"notes","link":1,"sample_rate":48000,"autofit":false,"h":260,
           "notes":[10000,60000,61,100,0, 100000,20000,66,100,0]}]}]}"#;

/// **A scrolled frame is the whole frame**: a window whose view follows the
/// cursor, moved by the host on each tick, keeps its picture and moves it,
/// drawing only the strips the move uncovered -- and the picture that comes
/// of it reads back as the window drawn whole at the view where it stands.
/// The multitrack holds more than it shows, so its bar stands still over what
/// moves. Skipped, and said so, where no adapter answers.
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn a_scrolled_frame_is_the_whole_frame() {
    use crate::host::dock::{Composer, Overlay, PaneRect};
    use crate::host::gestures::GestureEffect;
    use crate::host::world::HeadClocks;
    use clausters_core::wire::osc::{OscMessage, OscPacket, OscType};

    // a take of four seconds under them, in a pane as the audio editor
    // shows one: a sweep slow enough to draw a curve, so no two of its
    // columns are alike and an edge out by part of a pixel shows
    let take: Vec<String> = (0..192_000)
        .map(|i| {
            let t = f64::from(i) / 48_000.0;
            format!("{:.4}", (t * t * 0.7 * std::f64::consts::TAU).sin() * 0.8)
        })
        .collect();
    let changes = r#""changes":[0,"120","fixed",-1, 72000,"60","moves",0, 72000,"3/4","moves",0],"#;
    let ruled = SCROLLING.replace("\"markers\"", &format!("{changes}\"markers\""));
    let scrolling = ruled.replace(
        "{\"id\":6,",
        &format!(
            r#"{{"id":30,"type":"field","axes":{{"x":{{"overviews":5}}}}}},
               {{"id":31,"type":"field","axes":{{"x":{{"overviews":8}}}}}},
               {{"id":8,"type":"pane","weight":2,"axes":{{"x":{{"link":1,"sample_rate":48000}}}},
                "children":[{{"id":9,"type":"signal","view":"trace","channels":1,
                    "axes":{{"x":{{"sample_rate":48000}}}},"data":[{take}]}}]}},
               {{"id":10,"type":"pane","weight":2,"axes":{{"x":{{"link":1,"sample_rate":48000}}}},
                "children":[{{"id":11,"type":"signal","view":"spectrogram","channels":1,
                    "axes":{{"x":{{"sample_rate":48000}}}},"data":[{take}]}}]}},
               {{"id":6,"#,
            take = take.join(",")
        ),
    );
    let mut failed = Vec::new();
    // the heights leave the views' edges at every part of a pixel
    for (h, samples) in [882, 884, 888, 893]
        .into_iter()
        .flat_map(|h| [(h, 1), (h, 4)])
    {
        let w = 1400;
        let Ok(dock) = pollster::block_on(Gpu::offscreen(w, h, samples)) else {
            eprintln!("no adapter on this machine: nothing to draw offscreen with");
            return;
        };
        let mut host = crate::host::Host::new();
        host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: crate::host::protocol::GUI_DEF.into(),
                args: vec![OscType::Int(1), OscType::String(scrolling.clone())],
            }),
            crate::host::protocol::ClientId::Udp(std::net::SocketAddr::from((
                std::net::Ipv4Addr::LOCALHOST,
                9000,
            ))),
        );
        host.set_timeline_total(5, 480_000);
        host.set_timeline_view(5, Some(0.0), Some(96_000.0));
        // the transport plays from the start
        host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: crate::host::protocol::GUI_SET.into(),
                args: vec![
                    OscType::Int(5),
                    OscType::String("playhead_at".into()),
                    OscType::Double(0.0),
                ],
            }),
            crate::host::protocol::ClientId::Udp(std::net::SocketAddr::from((
                std::net::Ipv4Addr::LOCALHOST,
                9000,
            ))),
        );
        let mut pane = Gpu::pane(&dock, w, h);
        let mut renderers = Renderers::new(&pane.device, pane.target());
        let mut batches = Batches::new(&pane.device, pane.target());
        // the take's picture, handed to the window as a front hands it
        let (mut waveforms, mut spectrograms) = (HashMap::new(), HashMap::new());
        let fill = |host: &mut crate::host::Host,
                    gpu: &Gpu,
                    renderers: &Renderers,
                    waveforms: &mut HashMap<_, _>,
                    spectrograms: &mut HashMap<_, _>| {
            let tree = host.window_def_mut(1).expect("the window is defined");
            // each card is handed the pictures whole, as after a lost device
            slots_dropped(tree);
            let mut extents = Vec::new();
            fill_slots(
                tree,
                None,
                gpu,
                renderers,
                waveforms,
                spectrograms,
                &mut extents,
            );
            host.apply_extents(extents);
        };
        fill(
            &mut host,
            &pane,
            &renderers,
            &mut waveforms,
            &mut spectrograms,
        );
        assert!(!waveforms.is_empty(), "the take is drawn");
        host.set_timeline_total(5, 480_000);
        host.set_timeline_view(5, Some(0.0), Some(96_000.0));
        let mut draw = |host: &crate::host::Host, at: f64, scroll: bool| {
            if scroll {
                batches.want_scroll();
            }
            let whole = !scroll || batches.whole_wanted();
            let inputs = FrameInputs {
                metrics: host.metrics_for(1),
                world: World {
                    clocks: HeadClocks::uniform(at),
                    timelines: host.timelines(),
                    ..World::default()
                },
                ..FrameInputs::default()
            };
            render(
                &mut pane,
                &mut renderers,
                &mut batches,
                &mut waveforms,
                &mut spectrograms,
                &mut HashMap::new(),
                host.window_def(1).expect("the window is defined"),
                &inputs,
                &host.theme,
                whole,
            )
        };
        assert_eq!(draw(&host, 0.0, false), Drawn::Whole);
        let heavy_before = crate::host::frame::heavy_rects_drawn();
        let mut at = 0.0;
        for clock in [60_000.0, 61_000.0, 61_330.0, 75_000.0] {
            at = clock;
            let effects = host.follow_heads(1, &HeadClocks::uniform(at));
            assert!(
                effects.contains(&GestureEffect::Scroll(1)),
                "{samples} samples, at {at}: {effects:?}"
            );
            assert_eq!(
                draw(&host, at, true),
                Drawn::Scroll,
                "{samples} samples, at {at}: the picture moved"
            );
        }
        assert!(
            crate::host::frame::heavy_rects_drawn() > heavy_before,
            "{samples} samples: a strip over the spectrogram was drawn in a pass of its own"
        );
        let rect = PaneRect { x: 0, y: 0, w, h };
        let views = [(rect, pane.pane_view().expect("a pane"))];
        let readback = Composer::new(&dock.device, dock.config.format)
            .capture(
                &dock,
                clear_color(&host.theme),
                &views,
                &Overlay {
                    chrome: Mesh::new(),
                    hand: Mesh::new(),
                    floats: Vec::new(),
                    dialogs: Vec::new(),
                },
                &[],
            )
            .expect("the dock reads back");
        readback.wait(&dock.device).expect("the card maps it");
        let scrolled = readback.pixels().2;
        // the same window, where the view stands now, drawn whole
        let mut alone = Gpu::pane(&dock, w, h);
        let mut alone_renderers = Renderers::new(&alone.device, alone.target());
        let mut alone_batches = Batches::new(&alone.device, alone.target());
        let (mut alone_waves, mut alone_spectra) = (HashMap::new(), HashMap::new());
        fill(
            &mut host,
            &alone,
            &alone_renderers,
            &mut alone_waves,
            &mut alone_spectra,
        );
        let inputs = FrameInputs {
            metrics: host.metrics_for(1),
            world: World {
                clocks: HeadClocks::uniform(at),
                timelines: host.timelines(),
                ..World::default()
            },
            ..FrameInputs::default()
        };
        let readback = capture(
            &mut alone,
            &mut alone_renderers,
            &mut alone_batches,
            &mut alone_waves,
            &mut alone_spectra,
            &mut HashMap::new(),
            host.window_def(1).expect("the window is defined"),
            &inputs,
            &host.theme,
        )
        .expect("the window reads back");
        readback.wait(&alone.device).expect("the card maps it");
        let whole = readback.pixels().2;
        let (mut off, mut worst) = (0, 0);
        let mut bounds = [u32::MAX, u32::MAX, 0, 0];
        for (i, (a, b)) in scrolled
            .as_chunks::<4>()
            .0
            .iter()
            .zip(whole.as_chunks::<4>().0)
            .enumerate()
        {
            let d = (0..3)
                .map(|c| (i32::from(a[c]) - i32::from(b[c])).abs())
                .max()
                .unwrap_or(0);
            if d > 2 {
                off += 1;
                let (x, y) = (i as u32 % w, i as u32 / w);
                bounds = [
                    bounds[0].min(x),
                    bounds[1].min(y),
                    bounds[2].max(x),
                    bounds[3].max(y),
                ];
            }
            worst = worst.max(d);
        }
        // a stroke whose edge passes through the middle of a pixel may light it
        // in one of the two and not in the other, since the card rounds its
        // vertices in a target of another size: single pixels, never a row
        if off > 3 {
            failed.push(format!(
                "{h} high, {samples} samples: {off} pixels differ, by up to {worst}, within {bounds:?}"
            ));
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

/// **A frame of parts is the whole frame**: a window whose widgets change
/// through the host's doors (a toggle, a slider and a knob set, the focus
/// moved, a selection on its timeline, a number set, a hand over the
/// slider, then pressing, dragging and letting it go) draws again only
/// the rects they cover over the picture it keeps -- and the picture that
/// comes of it reads back as the window drawn whole. A set that moves a
/// placement draws a whole frame. Skipped, and said so, where no adapter
/// answers.
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn a_frame_of_parts_is_the_whole_frame() {
    use crate::host::dock::{Composer, Overlay, PaneRect};
    use crate::host::gestures::GestureEffect;
    use crate::host::world::HeadClocks;
    use clausters_core::wire::osc::{OscMessage, OscPacket, OscType};

    let take: Vec<String> = (0..96_000)
        .map(|i| {
            let t = f64::from(i) / 48_000.0;
            format!("{:.4}", (t * t * 0.9 * std::f64::consts::TAU).sin() * 0.7)
        })
        .collect();
    let tree = SCROLLING.replace(
        r#"{"type":"window","children":["#,
        &format!(
            r#"{{"type":"window","children":[
               {{"id":19,"type":"layout","flow":"row","h":64,"children":[
                 {{"id":20,"type":"toggle","label":"loop"}},
                 {{"id":21,"type":"slider","value":0.3}},
                 {{"id":22,"type":"knob","value":0.5}},
                 {{"id":23,"type":"number","value":1.5}},
                 {{"id":24,"type":"button","label":"play"}},
                 {{"id":25,"type":"text","text":"a name"}}]}},
                {{"id":26,"type":"score","h":160,"vb":[1000,1000],"step":90,"editable":true,
                 "glyphs":{{"E0A4":"M0 0 L100 0 L100 -100 L0 -100 Z"}},
                 "prims":[
                   {{"k":"line","pts":[[0,320],[1000,320]],"w":4}},
                   {{"k":"line","pts":[[0,410],[1000,410]],"w":4}},
                   {{"k":"line","pts":[[0,500],[1000,500]],"w":4}},
                   {{"k":"line","pts":[[0,590],[1000,590]],"w":4}},
                   {{"k":"line","pts":[[0,680],[1000,680]],"w":4}},
                   {{"k":"glyph","cp":"E0A4","xf":[300,500,1,-1],"id":"n1"}},
                   {{"k":"glyph","cp":"E0A4","xf":[600,590,1,-1],"id":"n2"}}],
                 "kinds":{{"n1":"note","n2":"note"}}}},
               {{"id":40,"type":"signal","view":"spectrogram","h":90,"channels":1,
                 "fft_size":512,"hop":128,"brush":30,"gestures":{{"drag":"brush"}},
                 "axes":{{"x":{{"sample_rate":48000}}}},"data":[{short}]}},
               {{"id":30,"type":"field","axes":{{"x":{{"overviews":5}}}}}},
               {{"id":31,"type":"field","axes":{{"x":{{"overviews":8}}}}}},
               {{"id":8,"type":"pane","weight":2,"axes":{{"x":{{"link":3,"sample_rate":48000}}}},
                "children":[{{"id":9,"type":"signal","view":"trace","channels":1,
                    "axes":{{"x":{{"sample_rate":48000}}}},"data":[{take}]}}]}},"#,
            short = take[..19_200].join(","),
            take = take.join(",")
        ),
    );
    let from = crate::host::protocol::ClientId::Udp(std::net::SocketAddr::from((
        std::net::Ipv4Addr::LOCALHOST,
        9000,
    )));
    let set = |host: &mut crate::host::Host, id: i32, key: &str, value: OscType| {
        host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: crate::host::protocol::GUI_SET.into(),
                args: vec![OscType::Int(id), OscType::String(key.into()), value],
            }),
            from,
        );
    };
    let (w, h) = (1200, 1080);
    for samples in [1, 4] {
        let Ok(dock) = pollster::block_on(Gpu::offscreen(w, h, samples)) else {
            eprintln!("no adapter on this machine: nothing to draw offscreen with");
            return;
        };
        let mut host = crate::host::Host::new();
        host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: crate::host::protocol::GUI_DEF.into(),
                args: vec![OscType::Int(1), OscType::String(tree.clone())],
            }),
            from,
        );
        host.set_timeline_total(5, 480_000);
        host.set_timeline_view(5, Some(0.0), Some(96_000.0));
        // a playhead, so the window keeps its picture under a live layer
        set(&mut host, 5, "playhead_at", OscType::Double(0.0));
        let mut pane = Gpu::pane(&dock, w, h);
        let mut renderers = Renderers::new(&pane.device, pane.target());
        let mut batches = Batches::new(&pane.device, pane.target());
        let (mut waveforms, mut spectrograms) = (HashMap::new(), HashMap::new());
        let fill = |host: &mut crate::host::Host,
                    gpu: &Gpu,
                    renderers: &Renderers,
                    waveforms: &mut HashMap<_, _>,
                    spectrograms: &mut HashMap<_, _>| {
            let tree = host.window_def_mut(1).expect("the window is defined");
            slots_dropped(tree);
            let mut extents = Vec::new();
            fill_slots(
                tree,
                None,
                gpu,
                renderers,
                waveforms,
                spectrograms,
                &mut extents,
            );
            host.apply_extents(extents);
        };
        fill(
            &mut host,
            &pane,
            &renderers,
            &mut waveforms,
            &mut spectrograms,
        );
        host.set_timeline_total(5, 480_000);
        host.set_timeline_view(5, Some(0.0), Some(96_000.0));
        // where the pointer is, as the front hands it to the frame
        let pointer = std::cell::Cell::new(None);
        fn inputs_of(host: &crate::host::Host, cursor: Option<(f64, f64)>) -> FrameInputs<'_> {
            FrameInputs {
                metrics: host.metrics_for(1),
                focused: host.focused().filter(|(d, _)| *d == 1).map(|(_, id)| id),
                ring: host.focus_ring(1),
                world: World {
                    clocks: HeadClocks::uniform(1_000.0),
                    timelines: host.timelines(),
                    cursor,
                    ..World::default()
                },
                damage: host.damage(1),
                ..FrameInputs::default()
            }
        }
        // the elements a frame drew where their hand is, not whole
        let in_hand = std::cell::RefCell::new(Vec::new());
        let drew = std::cell::Cell::new(0u64);
        // a frame asked for the whole window, its parts or a scroll
        let mut draw = |host: &mut crate::host::Host, asked: &str| {
            match asked {
                "parts" => batches.want_parts(),
                "scroll" => batches.want_scroll(),
                _ => {}
            }
            let whole = asked == "whole" || batches.whole_wanted();
            let drawn = render(
                &mut pane,
                &mut renderers,
                &mut batches,
                &mut waveforms,
                &mut spectrograms,
                &mut HashMap::new(),
                host.window_def(1).expect("the window is defined"),
                &inputs_of(host, pointer.get()),
                &host.theme,
                whole,
            );
            if matches!(drawn, Drawn::Whole | Drawn::Parts | Drawn::Scroll) {
                host.damage_drawn(1);
            }
            in_hand.replace(batches.in_hand());
            drew.set(batches.drew());
            (drawn, pane.pane_view().expect("a pane").clone())
        };
        // what the pane holds against the window drawn whole as it stands
        let compare = |host: &mut crate::host::Host, view: wgpu::TextureView, step: &str| {
            let rect = PaneRect { x: 0, y: 0, w, h };
            let readback = Composer::new(&dock.device, dock.config.format)
                .capture(
                    &dock,
                    clear_color(&host.theme),
                    &[(rect, &view)],
                    &Overlay {
                        chrome: Mesh::new(),
                        hand: Mesh::new(),
                        floats: Vec::new(),
                        dialogs: Vec::new(),
                    },
                    &[],
                )
                .expect("the dock reads back");
            readback.wait(&dock.device).expect("the card maps it");
            let parted = readback.pixels().2;
            let mut alone = Gpu::pane(&dock, w, h);
            let mut alone_renderers = Renderers::new(&alone.device, alone.target());
            let mut alone_batches = Batches::new(&alone.device, alone.target());
            let (mut alone_waves, mut alone_spectra) = (HashMap::new(), HashMap::new());
            fill(
                host,
                &alone,
                &alone_renderers,
                &mut alone_waves,
                &mut alone_spectra,
            );
            // the fill reached the tree whole: what it marked is drawn
            host.damage_drawn(1);
            let readback = capture(
                &mut alone,
                &mut alone_renderers,
                &mut alone_batches,
                &mut alone_waves,
                &mut alone_spectra,
                &mut HashMap::new(),
                host.window_def(1).expect("the window is defined"),
                &inputs_of(host, pointer.get()),
                &host.theme,
            )
            .expect("the window reads back");
            readback.wait(&alone.device).expect("the card maps it");
            let whole = readback.pixels().2;
            let (mut off, mut worst) = (0, 0);
            let mut bounds = [u32::MAX, u32::MAX, 0, 0];
            for (i, (a, b)) in parted
                .as_chunks::<4>()
                .0
                .iter()
                .zip(whole.as_chunks::<4>().0)
                .enumerate()
            {
                let d = (0..3)
                    .map(|c| (i32::from(a[c]) - i32::from(b[c])).abs())
                    .max()
                    .unwrap_or(0);
                if d > 2 {
                    off += 1;
                    let (x, y) = (i as u32 % w, i as u32 / w);
                    bounds = [
                        bounds[0].min(x),
                        bounds[1].min(y),
                        bounds[2].max(x),
                        bounds[3].max(y),
                    ];
                }
                worst = worst.max(d);
            }
            assert!(
                off == 0,
                "{samples} samples, {step}: {off} pixels differ, by up to {worst}, within {bounds:?}"
            );
        };
        host.damage_drawn(1);
        assert_eq!(draw(&mut host, "whole").0, Drawn::Whole);
        type Change<'a> = &'a dyn Fn(&mut crate::host::Host);
        let steps: [(&str, Change); 7] = [
            ("a toggle set", &|host| {
                set(host, 20, "value", OscType::Int(1))
            }),
            ("a slider set", &|host| {
                set(host, 21, "value", OscType::Float(0.8));
            }),
            ("a knob set", &|host| {
                set(host, 22, "value", OscType::Float(0.1))
            }),
            ("the focus moved by the keyboard", &|host| {
                host.set_focus_visible(true);
                set(host, 25, "focus", OscType::Int(1));
            }),
            ("the focus moved on", &|host| {
                set(host, 21, "focus", OscType::Int(1));
            }),
            ("a selection", &|host| {
                set(host, 9, "sel_start", OscType::Double(12_000.0));
                set(host, 9, "sel_len", OscType::Double(20_000.0));
            }),
            ("a number set", &|host| {
                set(host, 23, "value", OscType::Float(7.25));
            }),
        ];
        for (step, change) in steps {
            change(&mut host);
            let (drawn, view) = draw(&mut host, "parts");
            assert_eq!(
                drawn,
                Drawn::Parts,
                "{samples} samples, {step}: drawn in parts"
            );
            compare(&mut host, view, step);
        }
        // a hand over the slider, then a drag of it through the gesture
        // machine: each step asks for parts and is drawn so
        let ctx = crate::host::gestures::GestureCtx::new(1, w, h);
        let slider = host
            .layout_window(1, w, h)
            .expect("the window lays out")
            .iter()
            .find(|p| p.widget.id == Some(21))
            .expect("the slider is placed")
            .rect;
        let (x0, y) = (
            f64::from(slider.x + slider.w * 0.25),
            f64::from(slider.y + slider.h * 0.5),
        );
        let x1 = f64::from(slider.x + slider.w * 0.75);
        let mut g = crate::host::gestures::Gestures::default();
        pointer.set(Some((x0, y)));
        let (drawn, view) = draw(&mut host, "parts");
        assert_eq!(drawn, Drawn::Parts, "{samples} samples: a hover");
        compare(&mut host, view, "a hover");
        type Hand<'a> = &'a dyn Fn(
            &mut crate::host::gestures::Gestures,
            &mut crate::host::Host,
        ) -> Vec<GestureEffect>;
        let hand: [(&str, (f64, f64), Hand); 3] = [
            ("a press on the slider", (x0, y), &|g, host| {
                g.press(host, &ctx, x0, y)
            }),
            ("the slider dragged", (x1, y), &|g, host| {
                g.drag_to(host, &ctx, x1, y)
            }),
            ("the slider let go", (x1, y), &|g, host| {
                g.release(host, &ctx, x1, y)
            }),
        ];
        for (step, at, gesture) in hand {
            pointer.set(Some(at));
            let effects = gesture(&mut g, &mut host);
            assert!(
                effects.contains(&GestureEffect::Parts(1)),
                "{samples} samples, {step}: asks for parts, {effects:?}"
            );
            let (drawn, view) = draw(&mut host, "parts");
            assert_eq!(
                drawn,
                Drawn::Parts,
                "{samples} samples, {step}: drawn in parts"
            );
            compare(&mut host, view, step);
        }
        // **the marks of a pane's axis, and the pointer over it**: a
        // selection that moves, a cursor placed, a hover and a sweep each
        // draw the columns they reach, not the pane
        let pane = host
            .layout_window(1, w, h)
            .expect("the window lays out")
            .iter()
            .find(|p| p.widget.id == Some(8))
            .map(|p| p.rect)
            .expect("the pane is placed");
        let narrow = |step: &str| {
            let whole = pane.w.min(w as f32) * pane.h;
            assert!(
                (drew.get() as f32) < whole,
                "{samples} samples, {step}: {} pixels drawn, the pane is {whole}",
                drew.get()
            );
        };
        let marks: [(&str, Change); 3] = [
            ("a selection's end moved", &|host| {
                set(host, 9, "sel_len", OscType::Double(30_000.0));
            }),
            ("a cursor placed", &|host| {
                set(host, 9, "cursor", OscType::Double(50_000.0));
            }),
            ("a cursor moved", &|host| {
                set(host, 9, "cursor", OscType::Double(70_000.0));
            }),
        ];
        for (step, change) in marks {
            change(&mut host);
            let (drawn, view) = draw(&mut host, "parts");
            assert_eq!(drawn, Drawn::Parts, "{samples} samples, {step}");
            narrow(step);
            compare(&mut host, view, step);
        }
        let (py, px0, px1) = (
            f64::from(pane.y + pane.h * 0.4),
            f64::from(pane.x + pane.w * 0.3),
            f64::from(pane.x + pane.w * 0.6),
        );
        // the slider the pointer left is drawn whole, for what it lit
        for (step, x) in [("a hover onto the pane", px0), ("the hover moved", px1)] {
            pointer.set(Some((x, py)));
            let (drawn, view) = draw(&mut host, "parts");
            assert_eq!(drawn, Drawn::Parts, "{samples} samples, {step}");
            if x == px1 {
                narrow(step);
            }
            compare(&mut host, view, step);
        }
        let px2 = px1 + 30.0;
        let sweep: [(&str, f64, Hand); 4] = [
            ("a press on the pane", px0, &|g, host| {
                g.press(host, &ctx, px0, py)
            }),
            ("a selection swept", px1, &|g, host| {
                g.drag_to(host, &ctx, px1, py)
            }),
            ("the sweep went on", px2, &|g, host| {
                g.drag_to(host, &ctx, px2, py)
            }),
            ("the sweep let go", px2, &|g, host| {
                g.release(host, &ctx, px2, py)
            }),
        ];
        // the press lets go of the selection there was, whose span it draws
        // again, and of the focus the slider had
        for (step, x, gesture) in sweep {
            pointer.set(Some((x, py)));
            gesture(&mut g, &mut host);
            let (drawn, view) = draw(&mut host, "parts");
            assert_eq!(drawn, Drawn::Parts, "{samples} samples, {step}");
            if x != px0 {
                narrow(step);
            }
            compare(&mut host, view, step);
        }
        // **the brush in hand over a spectrogram**: its circle goes with the
        // pointer, and a move draws where it was and where it is
        let picture = host
            .layout_window(1, w, h)
            .expect("the window lays out")
            .iter()
            .find(|p| p.widget.id == Some(40))
            .map(|p| p.rect)
            .expect("the spectrogram is placed");
        let y = f64::from(picture.y + picture.h * 0.4);
        for (step, along) in [("the brush brought", 0.4), ("the brush moved", 0.43)] {
            let x = f64::from(picture.x + picture.w * along);
            pointer.set(Some((x, y)));
            let (drawn, view) = draw(&mut host, "parts");
            assert_eq!(drawn, Drawn::Parts, "{samples} samples, {step}");
            if along > 0.4 {
                // the status bar says where the pointer is, a line of the
                // window; the circles are the rest
                let bar = w as f32 * host.metrics_for(1).status_h;
                let circles = drew.get() as f32 - bar;
                assert!(
                    (0.0..0.1 * picture.w * picture.h).contains(&circles),
                    "{samples} samples, {step}: {circles} pixels drawn beside the bar"
                );
            }
            compare(&mut host, view, step);
        }
        // **a box of the multitrack carried**: its drag's steps draw the
        // box where it was and is, and a step held against the edge moves
        // the picture with the view and draws the box under the hand
        let lanes = host
            .layout_window(1, w, h)
            .expect("the window lays out")
            .iter()
            .find(|p| p.widget.id == Some(5))
            .map(|p| (p.rect, p.indent))
            .expect("the multitrack is placed");
        let (body_x, body_w) = (lanes.0.x + lanes.1, lanes.0.w - lanes.1);
        let y = f64::from(lanes.0.y + 30.0);
        let from = f64::from(body_x + body_w * 0.3);
        let to = f64::from(body_x + body_w * 0.45);
        let edge = f64::from(body_x + body_w - 8.0);
        pointer.set(Some((from, y)));
        g.press(&mut host, &ctx, from, y);
        let (drawn, view) = draw(&mut host, "parts");
        compare(&mut host, view, "a box pressed");
        assert_ne!(drawn, Drawn::Live, "{samples} samples: a box pressed");
        for (step, x) in [("a box carried", to), ("a box carried to the edge", edge)] {
            pointer.set(Some((x, y)));
            let effects = g.drag_to(&mut host, &ctx, x, y);
            assert!(
                effects.contains(&GestureEffect::Parts(1)),
                "{samples} samples, {step}: asks for parts, {effects:?}"
            );
            assert!(
                host.damage(1).is_some_and(|d| d.held() == [5]),
                "{samples} samples, {step}: marks what the hand holds, {:?}",
                host.damage(1)
            );
            let (drawn, view) = draw(&mut host, "parts");
            assert_eq!(drawn, Drawn::Parts, "{samples} samples, {step}");
            assert_eq!(
                *in_hand.borrow(),
                [5],
                "{samples} samples, {step}: drawn where the hand is"
            );
            let whole = host
                .layout_window(1, w, h)
                .expect("the window lays out")
                .iter()
                // the element, and the overview that shows the box carried
                .filter(|p| [Some(5), Some(30)].contains(&p.widget.id))
                .map(|p| p.rect.w.min(w as f32) * p.rect.h)
                .sum::<f32>();
            assert!(
                (drew.get() as f32) < whole,
                "{samples} samples, {step}: {} pixels drawn, the element is {whole}",
                drew.get()
            );
            compare(&mut host, view, step);
        }
        for tick in 0..3 {
            let effects = g.tick(&mut host, &ctx, edge, y, 1.0 / 60.0);
            assert!(
                effects.contains(&GestureEffect::Scroll(1)),
                "{samples} samples, edge step {tick}: asks for a scroll, {effects:?}"
            );
            let (drawn, view) = draw(&mut host, "scroll");
            assert_eq!(drawn, Drawn::Scroll, "{samples} samples, edge step {tick}");
            compare(&mut host, view, "a box held against the edge");
        }
        g.release(&mut host, &ctx, edge, y);
        let (_, view) = draw(&mut host, "parts");
        compare(&mut host, view, "a box let go");
        // **a note of the roll carried**, the same way
        let roll = host
            .layout_window(1, w, h)
            .expect("the window lays out")
            .iter()
            .find(|p| p.widget.id == Some(6))
            .map(|p| p.rect)
            .expect("the roll is placed");
        let grid = {
            let at = (
                f64::from(roll.x + roll.w * 0.5),
                f64::from(roll.y + roll.h * 0.5),
            );
            let hit = crate::host::interact::hit(&host, 1, w, h, at.0, at.1, &|_, _| 1)
                .expect("the roll is hit");
            crate::host::interact::time_of(&hit.chain)
                .expect("the roll is on an axis")
                .1
                .body
        };
        let key = host.timeline_key(6).expect("the roll is on a group");
        let nav = host.timelines().state(key).expect("its group").nav;
        let x_of = |t: f64| f64::from(grid.x) + (t - nav.start) / nav.len * f64::from(grid.w);
        let y64 = f64::from(crate::host::graphics::pianoroll::pitch_to_y(
            64.0, 56.0, 72.0, grid,
        ));
        let from = x_of(60_000.0);
        let edge = f64::from(grid.x + grid.w - 8.0);
        pointer.set(Some((from, y64)));
        g.press(&mut host, &ctx, from, y64);
        let (_, view) = draw(&mut host, "parts");
        compare(&mut host, view, "a note pressed");
        for (step, at) in [
            ("a note carried", (from + 40.0, y64 - 20.0)),
            ("a note carried to the edge", (edge, y64 - 20.0)),
        ] {
            pointer.set(Some(at));
            let effects = g.drag_to(&mut host, &ctx, at.0, at.1);
            assert!(
                effects.contains(&GestureEffect::Parts(1)),
                "{samples} samples, {step}: asks for parts, {effects:?}"
            );
            assert!(
                host.damage(1).is_some_and(|d| d.held() == [6]),
                "{samples} samples, {step}: marks what the hand holds, {:?}",
                host.damage(1)
            );
            let (drawn, view) = draw(&mut host, "parts");
            assert_eq!(drawn, Drawn::Parts, "{samples} samples, {step}");
            assert_eq!(
                *in_hand.borrow(),
                [6],
                "{samples} samples, {step}: drawn where the hand is"
            );
            let whole = host
                .layout_window(1, w, h)
                .expect("the window lays out")
                .iter()
                .find(|p| p.widget.id == in_hand.borrow().first().copied())
                .map_or(0.0, |p| p.rect.w.min(w as f32) * p.rect.h);
            assert!(
                (drew.get() as f32) < whole,
                "{samples} samples, {step}: {} pixels drawn, the element is {whole}",
                drew.get()
            );
            compare(&mut host, view, step);
        }
        for tick in 0..2 {
            let effects = g.tick(&mut host, &ctx, edge, y64 - 20.0, 1.0 / 60.0);
            assert!(
                effects.contains(&GestureEffect::Scroll(1)),
                "{samples} samples, roll edge step {tick}: asks for a scroll, {effects:?}"
            );
            let (drawn, view) = draw(&mut host, "scroll");
            assert_eq!(
                drawn,
                Drawn::Scroll,
                "{samples} samples, roll edge step {tick}"
            );
            compare(&mut host, view, "a note held against the edge");
        }
        g.release(&mut host, &ctx, edge, y64 - 20.0);
        let (_, view) = draw(&mut host, "parts");
        compare(&mut host, view, "a note let go");
        // (the page is the notation family's, which a build may leave out)
        #[cfg(feature = "notation")]
        {
            // **a note of a page dragged up the staff**, its ledger lines with it
            let page = host
                .layout_window(1, w, h)
                .expect("the window lays out")
                .iter()
                .find(|p| p.widget.id == Some(26))
                .map(|p| p.rect)
                .expect("the page is placed");
            let fit = page.w.min(page.h) / 1000.0;
            let (px, py) = (
                f64::from(page.x + (page.w - 1000.0 * fit) * 0.5 + 350.0 * fit),
                f64::from(page.y + (page.h - 1000.0 * fit) * 0.5 + 550.0 * fit),
            );
            pointer.set(Some((px, py)));
            // a press selects it, and a press on it selected holds it
            g.press(&mut host, &ctx, px, py);
            g.release(&mut host, &ctx, px, py);
            let (_, view) = draw(&mut host, "parts");
            compare(&mut host, view, "a page's note selected");
            g.press(&mut host, &ctx, px, py);
            let (_, view) = draw(&mut host, "parts");
            compare(&mut host, view, "a page's note pressed");
            for (step, dy) in [
                ("a page's note dragged up", -30.0),
                ("off the staff", -80.0),
            ] {
                pointer.set(Some((px, py + dy)));
                let effects = g.drag_to(&mut host, &ctx, px, py + dy);
                assert!(
                    effects.contains(&GestureEffect::Parts(1)),
                    "{samples} samples, {step}: asks for parts, {effects:?}"
                );
                assert!(
                    host.damage(1).is_some_and(|d| d.held() == [26]),
                    "{samples} samples, {step}: marks what the hand holds, {:?}",
                    host.damage(1)
                );
                let (drawn, view) = draw(&mut host, "parts");
                assert_eq!(drawn, Drawn::Parts, "{samples} samples, {step}");
                assert_eq!(
                    *in_hand.borrow(),
                    [26],
                    "{samples} samples, {step}: drawn where the hand is"
                );
                let whole = host
                    .layout_window(1, w, h)
                    .expect("the window lays out")
                    .iter()
                    .find(|p| p.widget.id == in_hand.borrow().first().copied())
                    .map_or(0.0, |p| p.rect.w.min(w as f32) * p.rect.h);
                assert!(
                    (drew.get() as f32) < whole,
                    "{samples} samples, {step}: {} pixels drawn, the element is {whole}",
                    drew.get()
                );
                compare(&mut host, view, step);
            }
            g.release(&mut host, &ctx, px, py - 80.0);
            let (_, view) = draw(&mut host, "parts");
            compare(&mut host, view, "a page's note let go");
        }
        pointer.set(None);
        // a placement moved: the whole window
        set(&mut host, 8, "h", OscType::Float(300.0));
        let (drawn, view) = draw(&mut host, "parts");
        compare(&mut host, view, "a pane grew");
        assert_eq!(drawn, Drawn::Whole, "{samples} samples: a pane grew");
    }
}

/// The window the reference picture is of, drawn offscreen -- on a
/// software adapter when `software` -- as `(width, height, rgba)`.
#[cfg(all(not(target_arch = "wasm32"), feature = "font-atlas"))]
fn draw_reference(software: bool) -> Option<(u32, u32, Vec<u8>)> {
    use clausters_core::wire::osc::{OscMessage, OscPacket, OscType};

    const TREE: &str = r#"{"type":"window","w":240,"h":150,"layout":"col","children":[
            {"id":2,"type":"label","text":"Eight bars, 0123"},
            {"id":3,"type":"slider","value":0.37},
            {"id":4,"type":"notes","h":70,"min":58,"max":70,
             "sample_rate":48000.0,"notes":[0,24000,60,100,0, 18000,30000,64,100,0,
                                            41000,12000,67,100,0]}]}"#;
    let mut gpu = pollster::block_on(Gpu::offscreen_on(240, 150, 4, software)).ok()?;
    let mut host = crate::host::Host::new();
    #[cfg(feature = "font-atlas")]
    host.load_default_face();
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: crate::host::protocol::GUI_DEF.into(),
            args: vec![OscType::Int(1), OscType::String(TREE.into())],
        }),
        crate::host::protocol::ClientId::Udp(std::net::SocketAddr::from((
            std::net::Ipv4Addr::LOCALHOST,
            9000,
        ))),
    );
    let mut renderers = Renderers::new(&gpu.device, gpu.target());
    let mut batches = Batches::new(&gpu.device, gpu.target());
    let inputs = FrameInputs {
        metrics: host.metrics_for(1),
        world: World {
            timelines: host.timelines(),
            ..World::default()
        },
        ..FrameInputs::default()
    };
    let readback = capture(
        &mut gpu,
        &mut renderers,
        &mut batches,
        &mut HashMap::new(),
        &mut HashMap::new(),
        &mut HashMap::new(),
        host.window_def(1)?,
        &inputs,
        &host.theme,
    )
    .ok()?;
    readback.wait(&gpu.device).ok()?;
    Some(readback.pixels())
}

/// **How far a software adapter's picture is from a card's**, for the
/// same window: text, controls with rounded ends, and a roll's notes,
/// drawn at four samples through each adapter and compared pixel by
/// pixel. A measurement, run by hand on a machine that has both:
/// `cargo test --lib -- --ignored --nocapture software_against`.
#[test]
#[ignore = "a measurement; needs a card and a software adapter"]
#[cfg(not(target_arch = "wasm32"))]
fn software_against_hardware() {
    use clausters_core::wire::osc::{OscMessage, OscPacket, OscType};

    const TREE: &str = r#"{"type":"window","w":480,"h":320,"layout":"col","children":[
            {"id":2,"type":"label","text":"The quick brown fox, 0123456789"},
            {"id":3,"type":"slider","value":0.37},
            {"id":4,"type":"knob","value":0.62,"h":90},
            {"id":5,"type":"notes","h":140,"min":48,"max":72,
             "sample_rate":48000.0,"notes":[0,24000,60,100,0, 18000,30000,64,100,0,
                                            41000,12000,67,100,0]}]}"#;
    let draw = |software: bool, samples: u32| -> Option<(String, Vec<u8>)> {
        let mut gpu = pollster::block_on(Gpu::offscreen_on(480, 320, samples, software)).ok()?;
        let mut host = crate::host::Host::new();
        // Text through the typeface where the build rasterizes one.
        #[cfg(feature = "font-atlas")]
        host.load_default_face();
        host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: crate::host::protocol::GUI_DEF.into(),
                args: vec![OscType::Int(1), OscType::String(TREE.into())],
            }),
            crate::host::protocol::ClientId::Udp(std::net::SocketAddr::from((
                std::net::Ipv4Addr::LOCALHOST,
                9000,
            ))),
        );
        let mut renderers = Renderers::new(&gpu.device, gpu.target());
        let mut batches = Batches::new(&gpu.device, gpu.target());
        let inputs = FrameInputs {
            metrics: host.metrics_for(1),
            world: World {
                timelines: host.timelines(),
                ..World::default()
            },
            ..FrameInputs::default()
        };
        let readback = capture(
            &mut gpu,
            &mut renderers,
            &mut batches,
            &mut HashMap::new(),
            &mut HashMap::new(),
            &mut HashMap::new(),
            host.window_def(1)?,
            &inputs,
            &host.theme,
        )
        .ok()?;
        readback.wait(&gpu.device).ok()?;
        let name = format!("{}, {}x", gpu.adapter, gpu.target().samples);
        Some((name, readback.pixels().2))
    };
    let compare = |what: &str, a: &[u8], b: &[u8]| {
        let mut differ = 0usize;
        let mut largest = 0u8;
        for (pa, pb) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
            let d = (0..3).map(|c| pa[c].abs_diff(pb[c])).max().unwrap_or(0);
            differ += usize::from(d > 0);
            largest = largest.max(d);
        }
        let total = a.len() / 4;
        eprintln!(
            "{what}: {differ} of {total} pixels differ ({:.2}%), by at most {largest}",
            100.0 * differ as f64 / total as f64,
        );
    };
    for samples in [4, 1] {
        let (Some((card, a)), Some((software, b))) = (draw(false, samples), draw(true, samples))
        else {
            eprintln!("this machine does not have both adapters");
            return;
        };
        eprintln!("card: {card}\nsoftware: {software}");
        compare("card against software", &a, &b);
        if let (Some((_, a2)), Some((_, b2))) = (draw(false, samples), draw(true, samples)) {
            compare("card against itself", &a, &a2);
            compare("software against itself", &b, &b2);
        }
    }
}

/// A host holding `json` as window 1.
fn host_holding(json: &str) -> crate::host::Host {
    use clausters_core::wire::osc::{OscMessage, OscPacket, OscType};
    let mut host = crate::host::Host::new();
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: crate::host::protocol::GUI_DEF.into(),
            args: vec![OscType::Int(1), OscType::String(json.into())],
        }),
        crate::host::protocol::ClientId::Udp(std::net::SocketAddr::from((
            std::net::Ipv4Addr::LOCALHOST,
            9000,
        ))),
    );
    host
}

/// [`picture_at`] of a host already holding its window.
fn picture_of(host: &crate::host::Host, clock: f64, level: f32) -> Picture {
    use crate::host::world::HeadClocks;

    /// Every control bus at one value: a meter's level, moved by a test.
    struct Flat(f32);
    impl crate::host::seams::BusSource for Flat {
        fn control(&self, _index: usize) -> f32 {
            self.0
        }
    }

    let bus = Flat(level);
    let inputs = FrameInputs {
        metrics: host.metrics_for(1),
        world: World {
            bus: Some(&bus),
            clocks: HeadClocks::uniform(clock),
            timelines: host.timelines(),
            ..World::default()
        },
        ..FrameInputs::default()
    };
    picture(
        host.window_def(1).expect("the window is defined"),
        &inputs,
        &host.theme,
        &HashMap::new(),
        &HashMap::new(),
        (800, 600),
    )
}

/// **Only a view that draws its spectrogram owes tiles.** One that shows
/// its waveform again keeps the slot of the spectrogram it showed, and asks
/// nothing for it at any zoom.
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn a_waveform_owes_no_tiles_of_the_spectrogram_it_showed() {
    use crate::spectrogram::tiles::{Batch, Grid};
    let Ok(gpu) = pollster::block_on(Gpu::offscreen(64, 64, 1)) else {
        eprintln!("no adapter on this machine: nothing to draw offscreen with");
        return;
    };
    let renderers = Renderers::new(&gpu.device, gpu.target());
    let data = vec!["0.5"; 4_000].join(",");
    let owes = |layers: &str| {
        let def = format!(
            r#"{{"type":"window","children":[{{"id":40,"type":"signal","layers":"{layers}",
                 "window_size":512,"channels":1,"sample_rate":48000,"data":[{data}]}}]}}"#
        );
        let host = host_holding(&def);
        let at = (40, crate::host::widget::element::SlotKey::SELF);
        let begun = Batch {
            grid: Grid::of_take((512, 0, 0), 48_000.0, 4_000),
            channels: 1,
            tiles: Vec::new(),
        };
        let mut slots = HashMap::new();
        tiles_into_slot(&mut slots, at, &begun, &gpu, &renderers);
        let inputs = FrameInputs {
            metrics: host.metrics_for(1),
            world: World {
                timelines: host.timelines(),
                ..World::default()
            },
            ..FrameInputs::default()
        };
        let tree = host.window_def(1).expect("the window");
        let none = HashMap::new();
        picture(tree, &inputs, &host.theme, &none, &slots, (400, 300));
        slots[&at].owed.get().is_some()
    };
    assert!(owes("spectrogram"), "nothing of what it shows is here");
    assert!(!owes("peak"), "nothing of it is drawn");
}

/// **An analysis on its way shows its bar where its picture goes, and only
/// there**: a view that shows its waveform again draws none, though the
/// analysis of the spectrogram it showed goes on.
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn the_bar_of_an_analysis_is_drawn_over_its_spectrogram_alone() {
    use crate::spectrogram::tiles::{Batch, Grid};
    let Ok(gpu) = pollster::block_on(Gpu::offscreen(64, 64, 1)) else {
        eprintln!("no adapter on this machine: nothing to draw offscreen with");
        return;
    };
    let renderers = Renderers::new(&gpu.device, gpu.target());
    let data = vec!["0.5"; 4_000].join(",");
    let drawn = |layers: &str, fraction: Option<f32>| {
        let def = format!(
            r#"{{"type":"window","children":[{{"id":40,"type":"signal","layers":"{layers}",
                 "window_size":512,"channels":1,"sample_rate":48000,"data":[{data}]}}]}}"#
        );
        let host = host_holding(&def);
        let at = (40, crate::host::widget::element::SlotKey::SELF);
        let begun = Batch {
            grid: Grid::of_take((512, 0, 0), 48_000.0, 4_000),
            channels: 1,
            tiles: Vec::new(),
        };
        let mut slots = HashMap::new();
        tiles_into_slot(&mut slots, at, &begun, &gpu, &renderers);
        slots[&at].progress.set(fraction.map(|f| (f, false)));
        let inputs = FrameInputs {
            metrics: host.metrics_for(1),
            world: World {
                timelines: host.timelines(),
                ..World::default()
            },
            ..FrameInputs::default()
        };
        let tree = host.window_def(1).expect("the window");
        let none = HashMap::new();
        let drawn = picture(tree, &inputs, &host.theme, &none, &slots, (400, 300));
        drawn.base.vertex_count() + drawn.over.vertex_count()
    };
    let same = |layers: &str| drawn(layers, Some(0.5)) == drawn(layers, None);
    assert!(!same("spectrogram"), "the bar is drawn");
    assert!(same("peak"), "a bar over the waveform");
}

/// **The live layers drawn again are the live layers of a whole frame.**
/// A tick finds each element by the way down to it and hands it the
/// placement it was laid out in; what comes out is what a whole frame at
/// the same clock draws there, so a kept picture and a fresh one cannot
/// be told apart.
#[test]
fn a_tick_draws_the_live_layers_a_whole_frame_would() {
    use crate::host::world::HeadClocks;
    use clausters_core::wire::osc::{OscMessage, OscPacket, OscType};

    let mut host = crate::host::Host::new();
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: crate::host::protocol::GUI_DEF.into(),
            args: vec![OscType::Int(1), OscType::String(MOVING.into())],
        }),
        crate::host::protocol::ClientId::Udp(std::net::SocketAddr::from((
            std::net::Ipv4Addr::LOCALHOST,
            9000,
        ))),
    );
    let tree = host.window_def(1).unwrap();
    let at = |clock: f64| FrameInputs {
        metrics: host.metrics_for(1),
        world: World {
            clocks: HeadClocks::uniform(clock),
            timelines: host.timelines(),
            ..World::default()
        },
        ..FrameInputs::default()
    };
    let none = (HashMap::new(), HashMap::new());
    let kept = picture(tree, &at(0.0), &host.theme, &none.0, &none.1, (800, 600));
    let whole = picture(
        tree,
        &at(24_000.0),
        &host.theme,
        &none.0,
        &none.1,
        (800, 600),
    );
    let mut tick = Mesh::new();
    draw_timeline_heads(
        &mut tick,
        &kept.collected,
        &none.0,
        &none.1,
        &at(24_000.0),
        &host.theme,
    );
    draw_live_places(&mut tick, tree, &kept.places, &at(24_000.0), &host.theme);
    assert!(tick.near(&whole.live, 0.0));
}

/// **A multitrack's meters stay inside the multitrack**: tracks taller
/// than the window, so the stack runs past the rectangle it is given at
/// the bottom, with a label under it -- and the live layer, drawn over
/// everything else, paints nothing outside the multitrack's placement.
#[test]
fn a_tall_multitracks_meters_stay_inside_it() {
    use clausters_core::wire::osc::{OscMessage, OscPacket, OscType};
    const TALL: &str = r#"{"type":"window","children":[
            {"id":2,"type":"label","text":"above","h":40},
            {"id":5,"type":"multitrack",
             "tracks":["one","",250,0,0,1.0,1, 0, 1,"two","",250,0,0,1.0,1, 0, 1,"three","",250,0,0,1.0,1, 0, 1],
             "meters":["one",10,12,2,"two",14,16,2,"three",18,20,2],
             "clips":["a","one",0,48000,0,"a",-1]},
            {"id":7,"type":"label","text":"below","h":40}]}"#;
    let mut host = crate::host::Host::new();
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: crate::host::protocol::GUI_DEF.into(),
            args: vec![OscType::Int(1), OscType::String(TALL.into())],
        }),
        crate::host::protocol::ClientId::Udp(std::net::SocketAddr::from((
            std::net::Ipv4Addr::LOCALHOST,
            9000,
        ))),
    );
    let tree = host.window_def(1).unwrap();
    let inputs = FrameInputs {
        metrics: host.metrics_for(1),
        ..FrameInputs::default()
    };
    let none = (HashMap::new(), HashMap::new());
    let frame = picture(tree, &inputs, &host.theme, &none.0, &none.1, (800, 600));
    let place = frame
        .places
        .iter()
        .find(|p| p.path == [1])
        .expect("the multitrack");
    // The work area: the window less its status band and its menu bar,
    // which are drawn over it after everything else.
    let window = Rect::new(0.0, 0.0, 800.0, 600.0);
    let area = status::content(tree, false, window, inputs.metrics);
    let area = crate::host::menubar::content(tree, area, inputs.metrics);
    let bounds = place
        .clip
        .map_or(place.rect, |c| c.intersect(place.rect))
        .intersect(area);
    let drawn = frame.live.extent().expect("the meters drew");
    assert!(
        drawn.y >= bounds.y - 0.5 && drawn.y + drawn.h <= bounds.y + bounds.h + 0.5,
        "the live layer spans {}..{}, the multitrack {}..{}",
        drawn.y,
        drawn.y + drawn.h,
        bounds.y,
        bounds.y + bounds.h
    );
}

/// **Work in progress is drawn over the window**: a window whose owner
/// says it is rendering draws a panel over its content -- the dimming,
/// the panel and its frame, the bar and its fill, the name and the
/// percent -- on the top layer, and one that is not draws none of it.
#[test]
fn work_in_progress_is_drawn_over_the_window() {
    use clausters_core::wire::osc::{OscMessage, OscPacket, OscType};
    let top = |progress: f64| {
        let mut host = crate::host::Host::new();
        let def = format!(
            r#"{{"type":"window","status":false,"progress":{progress},
                    "progress_label":"Reverse",
                    "children":[{{"id":2,"type":"label","text":"take","h":20}}]}}"#
        );
        host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: crate::host::protocol::GUI_DEF.into(),
                args: vec![OscType::Int(1), OscType::String(def)],
            }),
            crate::host::protocol::ClientId::Udp(std::net::SocketAddr::from((
                std::net::Ipv4Addr::LOCALHOST,
                9000,
            ))),
        );
        let tree = host.window_def(1).unwrap();
        let none = (HashMap::new(), HashMap::new());
        let inputs = FrameInputs {
            metrics: host.metrics_for(1),
            ..FrameInputs::default()
        };
        picture(tree, &inputs, &host.theme, &none.0, &none.1, (800, 600))
            .top
            .vertex_count()
    };
    let (idle, working) = (top(-1.0), top(0.5));
    assert!(
        working > idle + 4 * 6,
        "a panel over the window: {idle} -> {working} vertices"
    );
}

/// **The focus ring is over what moves**: a focused multitrack's live layer
/// ends with the ring, so the meters drawn there -- a column the height of
/// its track, at rest -- do not cover the ring where they reach the edge.
#[test]
fn the_focus_ring_is_drawn_over_the_live_layer() {
    use clausters_core::wire::osc::{OscMessage, OscPacket, OscType};
    let mut host = crate::host::Host::new();
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: crate::host::protocol::GUI_DEF.into(),
            args: vec![OscType::Int(1), OscType::String(MOVING.into())],
        }),
        crate::host::protocol::ClientId::Udp(std::net::SocketAddr::from((
            std::net::Ipv4Addr::LOCALHOST,
            9000,
        ))),
    );
    let tree = host.window_def(1).unwrap();
    let none = (HashMap::new(), HashMap::new());
    let live = |focused: Option<i32>| {
        let inputs = FrameInputs {
            metrics: host.metrics_for(1),
            focused,
            ring: focused,
            ..FrameInputs::default()
        };
        picture(tree, &inputs, &host.theme, &none.0, &none.1, (800, 600))
            .live
            .vertex_count()
    };
    // the ring is the picture's own drawing, a rounded band, drawn again
    // as the live layer's last
    assert!(live(Some(5)) > live(None), "the ring, last");
}

/// **What a whole frame of the score editor costs**, the heaviest window
/// this host draws: the toolbar's symbols, the palettes, the menus and a
/// page of two staves, engraved by the real engraver. Prints the median
/// of a whole frame's picture -- the layout, the meshes, no card -- which
/// is what a set, a gesture or a resize asks for.
///
/// Run with `cargo test --release --features score --lib
/// what_a_whole_frame_costs -- --ignored --nocapture`.
#[cfg(feature = "score")]
#[test]
#[ignore = "timing: only meaningful under --release"]
fn what_a_whole_frame_costs() {
    use clausters_core::math::ratio::Ratio;
    use clausters_notation::{Item, Marks, Pitch, Sheet, Staff, Step, Voice};

    clausters_gui_draw::font::atlas::set_embedded();
    let notes = |octave: i32| -> Vec<Item> {
        (0..128u64)
            .map(|i| Item::Note {
                id: 0,
                pitches: vec![Pitch {
                    step: [Step::C, Step::E, Step::G, Step::B][i as usize % 4],
                    alter: if i % 7 == 0 { 1 } else { 0 },
                    octave,
                    forced: false,
                }],
                dur: Ratio::new(1, 8),
                tie: false,
                marks: Marks::default(),
            })
            .collect()
    };
    let mut sheet = Sheet {
        staves: vec![
            Staff {
                clef: "G2".into(),
                voices: vec![Voice { items: notes(5) }],
                ..Staff::default()
            },
            Staff {
                clef: "F4".into(),
                voices: vec![Voice { items: notes(3) }],
                ..Staff::default()
            },
        ],
        ..Sheet::default()
    };
    let mut id = 1;
    for staff in &mut sheet.staves {
        for item in &mut staff.voices[0].items {
            if let Item::Note { id: at, .. } = item {
                *at = id;
                id += 1;
            }
        }
    }
    sheet.next_id = id;
    let mei = clausters_notation::sheet_to_mei(&sheet).unwrap();
    let mut host = crate::host::Host::new();
    let (engine, _processed) = clausters_app_engine::AppEngine::detached(48_000.0, 2);
    host.hold_audio_engine(std::sync::Arc::new(std::sync::Mutex::new(engine)));
    let def = host
        .open_app_score_for(
            None,
            Some(mei),
            None,
            serde_json::json!({"w": 1280, "h": 900}),
            "score",
            None,
        )
        .expect("a window");
    while host.window_def(def).is_none() {
        host.take_effects();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let tree = host.window_def(def).unwrap();
    let inputs = FrameInputs {
        metrics: host.metrics_for(def),
        world: World {
            timelines: host.timelines(),
            ..World::default()
        },
        ..FrameInputs::default()
    };
    let none = (HashMap::new(), HashMap::new());
    let draw = || picture(tree, &inputs, &host.theme, &none.0, &none.1, (1280, 900));
    let first = draw();
    let mut took: Vec<f64> = (0..30)
        .map(|_| {
            let start = std::time::Instant::now();
            std::hint::black_box(draw());
            start.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    took.sort_by(f64::total_cmp);
    let verts = |m: &Mesh| m.vertex_count();
    println!(
        "whole frame: {:.3} ms median, {:.3} ms best; {} + {} + {} vertices",
        took[took.len() / 2],
        took[0],
        verts(&first.base),
        verts(&first.over),
        verts(&first.top),
    );
}

/// **What a change inside a complex element costs a whole frame**: the
/// two cases the partial invalidation is measured on. A score of several
/// pages whose own state changed (the selection set, which lets every
/// kept triangle of the page go today), against the same frame with
/// nothing changed; and a multitrack of many tracks, each with boxes of
/// notes, drawn whole as a drag of one box draws it on every move; and a
/// roll of many notes, which keeps no parts.
///
/// Run with `cargo test --release --features score --lib
/// what_a_change_costs -- --ignored --nocapture`.
#[cfg(feature = "score")]
#[test]
#[ignore = "timing: only meaningful under --release"]
fn what_a_change_costs() {
    use clausters_core::math::ratio::Ratio;
    use clausters_notation::{Item, Marks, Pitch, Sheet, Staff, Step, Voice};
    use serde_json::json;

    clausters_gui_draw::font::atlas::set_embedded();
    let median = |mut took: Vec<f64>| {
        took.sort_by(f64::total_cmp);
        took[took.len() / 2]
    };
    // ---- a score of several pages ----
    let mut id = 1;
    let mut notes = |octave: i32| -> Vec<Item> {
        (0..512u64)
            .map(|i| {
                id += 1;
                Item::Note {
                    id,
                    pitches: vec![Pitch {
                        step: [Step::C, Step::E, Step::G, Step::B][i as usize % 4],
                        alter: if i % 7 == 0 { 1 } else { 0 },
                        octave,
                        forced: false,
                    }],
                    dur: Ratio::new(1, 8),
                    tie: false,
                    marks: Marks::default(),
                }
            })
            .collect()
    };
    let staves = ["G2", "G2", "C3", "F4"]
        .iter()
        .zip([5, 4, 4, 3])
        .map(|(clef, octave)| Staff {
            clef: (*clef).into(),
            voices: vec![Voice {
                items: notes(octave),
            }],
            ..Staff::default()
        })
        .collect();
    let mut sheet = Sheet {
        staves,
        ..Sheet::default()
    };
    sheet.next_id = id + 1;
    let mei = clausters_notation::sheet_to_mei(&sheet).unwrap();
    let mut host = crate::host::Host::new();
    let (engine, _processed) = clausters_app_engine::AppEngine::detached(48_000.0, 2);
    host.hold_audio_engine(std::sync::Arc::new(std::sync::Mutex::new(engine)));
    let def = host
        .open_app_score_for(
            None,
            Some(mei),
            None,
            serde_json::json!({"w": 1280, "h": 900}),
            "score",
            None,
        )
        .expect("a window");
    while host.window_def(def).is_none() {
        host.take_effects();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let page = host.app_widget(def, "widget").unwrap();
    let none = (HashMap::new(), HashMap::new());
    let frame = |host: &crate::host::Host| {
        let inputs = FrameInputs {
            metrics: host.metrics_for(def),
            world: World {
                timelines: host.timelines(),
                ..World::default()
            },
            ..FrameInputs::default()
        };
        let start = std::time::Instant::now();
        let drawn = picture(
            host.window_def(def).unwrap(),
            &inputs,
            &host.theme,
            &none.0,
            &none.1,
            (1280, 900),
        );
        let took = start.elapsed().as_secs_f64() * 1e3;
        (took, drawn.base.vertex_count())
    };
    let (_, vertices) = frame(&host);
    let still = median((0..30).map(|_| frame(&host).0).collect());
    let changed = median(
        (0..30)
            .map(|i| {
                let mut fx = Vec::new();
                let selected = if i % 2 == 0 { "n2" } else { "" };
                host.set_props(page, vec![("selected".into(), json!(selected))], &mut fx);
                frame(&host).0
            })
            .collect(),
    );
    println!(
        "score, 4 x 512 notes: {still:.3} ms unchanged, {changed:.3} ms after its \
             selection changed; {vertices} vertices"
    );

    // ---- a multitrack of many tracks ----
    let (tracks, boxes) = (32, 24);
    let mut track_list = Vec::new();
    let mut clips = Vec::new();
    let mut placed = Vec::new();
    for t in 0..tracks {
        let name = format!("t{t}");
        track_list.extend([
            json!(name),
            json!(name),
            json!(60),
            json!(0),
            json!(0),
            json!(1),
            json!(0),
        ]);
        for b in 0..boxes {
            let clip = format!("c{t}-{b}");
            clips.extend([
                json!(clip),
                json!(name),
                json!(b * 24_000),
                json!(20_000),
                json!(0),
                json!(clip),
                json!(-1),
            ]);
            for n in 0..8 {
                placed.extend([
                    json!(clip),
                    json!(n * 2_500),
                    json!(2_000),
                    json!(48 + (n * 5 + t) % 36),
                    json!(100),
                    json!(0),
                ]);
            }
        }
    }
    let tree = json!({"type": "window", "w": 1280, "h": 900, "children": [
            {"id": 3, "type": "multitrack", "tracks": track_list, "clips": clips,
             "notes": placed, "sample_rate": 48_000}]});
    let mut host = crate::host::Host::new();
    host.handle_packet(
        clausters_core::wire::osc::OscPacket::Message(clausters_core::wire::osc::OscMessage {
            addr: crate::host::protocol::GUI_DEF.into(),
            args: vec![
                clausters_core::wire::osc::OscType::Int(1),
                clausters_core::wire::osc::OscType::String(tree.to_string()),
            ],
        }),
        crate::host::protocol::ClientId::Udp(std::net::SocketAddr::from((
            std::net::Ipv4Addr::LOCALHOST,
            9000,
        ))),
    );
    let inputs = FrameInputs {
        metrics: host.metrics_for(1),
        world: World {
            timelines: host.timelines(),
            ..World::default()
        },
        ..FrameInputs::default()
    };
    let draw = || {
        picture(
            host.window_def(1).unwrap(),
            &inputs,
            &host.theme,
            &none.0,
            &none.1,
            (1280, 900),
        )
    };
    let vertices = draw().base.vertex_count();
    let whole = median(
        (0..30)
            .map(|_| {
                let start = std::time::Instant::now();
                std::hint::black_box(draw());
                start.elapsed().as_secs_f64() * 1e3
            })
            .collect(),
    );
    println!(
        "multitrack, {tracks} tracks x {boxes} boxes of notes: {whole:.3} ms a whole \
             frame, as every move of a drag draws it; {vertices} vertices"
    );
    // ---- a roll of many notes ----
    let mut notes = Vec::new();
    for n in 0..4_000 {
        notes.extend([
            json!(n as f64 * 0.25),
            json!(0.2),
            json!(36 + (n * 7) % 60),
            json!(100),
            json!(0),
        ]);
    }
    let tree = json!({"type": "window", "w": 1280, "h": 900, "children": [
            {"id": 3, "type": "notes", "notes": notes}]});
    let mut host = crate::host::Host::new();
    host.handle_packet(
        clausters_core::wire::osc::OscPacket::Message(clausters_core::wire::osc::OscMessage {
            addr: crate::host::protocol::GUI_DEF.into(),
            args: vec![
                clausters_core::wire::osc::OscType::Int(1),
                clausters_core::wire::osc::OscType::String(tree.to_string()),
            ],
        }),
        crate::host::protocol::ClientId::Udp(std::net::SocketAddr::from((
            std::net::Ipv4Addr::LOCALHOST,
            9000,
        ))),
    );
    let inputs = FrameInputs {
        metrics: host.metrics_for(1),
        world: World {
            timelines: host.timelines(),
            ..World::default()
        },
        ..FrameInputs::default()
    };
    let draw = || {
        picture(
            host.window_def(1).unwrap(),
            &inputs,
            &host.theme,
            &none.0,
            &none.1,
            (1280, 900),
        )
    };
    let vertices = draw().base.vertex_count();
    let whole = median(
        (0..30)
            .map(|_| {
                let start = std::time::Instant::now();
                std::hint::black_box(draw());
                start.elapsed().as_secs_f64() * 1e3
            })
            .collect(),
    );
    println!("a roll of 4000 notes: {whole:.3} ms a whole frame; {vertices} vertices");
}

/// The picture of window 1 of a host holding `json`, with `popups` open over
/// it and what opens there coming in by `entrance`.
fn picture_entering(
    json: &str,
    popups: Option<&crate::host::popup::Popups>,
    entrance: Option<&crate::host::motion::Entrance>,
) -> Picture {
    use clausters_core::wire::osc::{OscMessage, OscPacket, OscType};
    let mut host = crate::host::Host::new();
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: crate::host::protocol::GUI_DEF.into(),
            args: vec![OscType::Int(1), OscType::String(json.into())],
        }),
        crate::host::protocol::ClientId::Udp(std::net::SocketAddr::from((
            std::net::Ipv4Addr::LOCALHOST,
            9000,
        ))),
    );
    let inputs = FrameInputs {
        metrics: host.metrics_for(1),
        world: World {
            timelines: host.timelines(),
            ..World::default()
        },
        popups,
        entrance,
        ..FrameInputs::default()
    };
    picture(
        host.window_def(1).expect("the window is defined"),
        &inputs,
        &host.theme,
        &HashMap::new(),
        &HashMap::new(),
        (800, 600),
    )
}

/// **A window drawn offscreen is the picture kept beside this test**,
/// within two levels a channel: what a change to the drawing of text, a
/// slider, a knob or a roll's notes moves, it shows here. The tolerance
/// is the measured distance between a card and a software adapter
/// (`docs/decisions.md`, "A capture is the same picture on any adapter"),
/// so the picture holds on whatever machine runs the suite.
///
/// A change that is meant to move it writes the picture again:
/// `CLAUSTERS_GUI_BLESS=1 cargo test --lib -- reference_picture`, then
/// look at `tests/references/window.png` before committing it. Skipped,
/// and said so, where no adapter answers.
#[test]
#[cfg(all(not(target_arch = "wasm32"), feature = "font-atlas"))]
fn a_window_is_its_reference_picture() {
    let Some((w, h, rgba)) = draw_reference(false) else {
        eprintln!("no adapter on this machine: nothing to compare");
        return;
    };
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("references")
        .join("window.png");
    if std::env::var_os("CLAUSTERS_GUI_BLESS").is_some() {
        std::fs::create_dir_all(path.parent().expect("a directory")).expect("made");
        std::fs::write(&path, crate::host::png::encode_rgba(w, h, &rgba)).expect("written");
        eprintln!("wrote {}", path.display());
        return;
    }
    let kept = std::fs::read(&path).expect("the reference picture is kept beside the tests");
    let (kw, kh, reference) =
        crate::host::png::decode_stored(&kept).expect("a picture this host wrote");
    assert_eq!((w, h), (kw, kh), "the window's size");
    let far: Vec<(usize, u8)> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(reference.as_chunks::<4>().0)
        .enumerate()
        .filter_map(|(i, (a, b))| {
            let d = (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0);
            (d > 2).then_some((i, d))
        })
        .collect();
    assert!(
        far.is_empty(),
        "{} pixels moved more than two levels, the first at ({}, {}) by {}",
        far.len(),
        far[0].0 % w as usize,
        far[0].0 / w as usize,
        far[0].1
    );
}

/// **The reference picture holds on a software adapter too**: where a
/// machine has one, the picture drawn on it is compared with the kept
/// one exactly as a card's is -- which is what makes two levels the
/// tolerance, rather than a number picked for one machine.
#[test]
#[cfg(all(not(target_arch = "wasm32"), feature = "font-atlas"))]
fn the_reference_picture_holds_on_a_software_adapter() {
    let (Some(card), Some(software)) = (draw_reference(false), draw_reference(true)) else {
        eprintln!("this machine does not have both adapters");
        return;
    };
    assert_eq!((card.0, card.1), (software.0, software.1));
    let largest = card
        .2
        .as_chunks::<4>()
        .0
        .iter()
        .zip(software.2.as_chunks::<4>().0)
        .map(|(a, b)| (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0))
        .max()
        .unwrap_or(0);
    assert!(largest <= 2, "the two adapters differ by {largest} levels");
}

/// The picture of window 1 of a host holding `json`, with every playhead
/// reading `clock` and the control buses reading `level`.
fn picture_at(json: &str, clock: f64, level: f32) -> Picture {
    picture_of(&host_holding(json), clock, level)
}

/// **A value ruler beside a pane rules it with the body in hand's ticks**,
/// at the body's heights and in its own rectangle on the pane's right; the
/// pane's bodies keep no strip of their own, so the body starts at the
/// pane's left edge and nothing is drawn left of it.
#[test]
fn a_value_ruler_beside_a_pane_draws_the_ticks_of_the_body_in_hand() {
    let json = |rules: i32| {
        format!(
            r#"{{"type":"window","flow":"row","margin":0,"children":[
                {{"type":"pane","id":10,"layer":"points","weight":1,"children":[
                    {{"type":"curve","id":11,"duration":100,"min":-1,"max":1,
                      "axes":{{"y":{{"unit":"norm","strip":false}}}},
                      "points":[0,0.2,1,0,100,0.8,1,0]}}]}},
                {{"type":"field","id":12,"axes":{{"y":{{"rules":{rules},"dir":"left"}}}}}}]}}"#
        )
    };
    let host = host_holding(&json(10));
    let placed = host.layout_window(1, 800, 600).expect("laid out");
    let rect_of = |id: i32| {
        placed
            .iter()
            .find(|p| p.widget.id == Some(id))
            .map(|p| p.rect)
            .expect("placed")
    };
    let (pane, ruler) = (rect_of(10), rect_of(12));
    assert!(
        ruler.x >= pane.x + pane.w,
        "the ruler stands on the pane's right"
    );
    assert!(
        ruler.w >= host.metrics_for(1).ruler_w,
        "as wide as its role"
    );
    assert_eq!(
        placed
            .iter()
            .find(|p| p.widget.id == Some(11))
            .unwrap()
            .indent,
        0.0
    );
    // a pane's curves are drawn over its pictures, in the overlay pass
    let inside = |picture: &Picture| {
        picture
            .base
            .positions()
            .chain(picture.over.positions())
            .filter(|(x, y)| ruler.contains(*x as f64, *y as f64))
            .count()
    };
    let ruled = picture_of(&host, 0.0, 0.0);
    let unruled = picture_at(&json(99), 0.0, 0.0);
    assert!(inside(&ruled) > 0, "the ticks are drawn in the ruler");
    assert_eq!(inside(&unruled), 0, "a ruler of nothing draws nothing");
    let left_of_body = |picture: &Picture| {
        picture
            .base
            .positions()
            .chain(picture.over.positions())
            .filter(|(x, y)| *x < pane.x + 2.0 && pane.contains(*x as f64, *y as f64))
            .count()
    };
    assert_eq!(
        left_of_body(&ruled),
        left_of_body(&unruled),
        "no strip of its own"
    );
}

/// **The channels an edit leaves out are outside the selection's band**: a
/// stretch of time over a pane whose take is edited on its second channel is
/// drawn over that one's row and not over the first's.
#[test]
fn a_stretch_is_drawn_over_the_channels_an_edit_acts_on() {
    let drawn = |edited: &str, selected: bool| {
        let mut host = host_holding(&format!(
            r#"{{"type":"window","margin":0,"children":[
                {{"type":"pane","id":10,"weight":1,
                  "axes":{{"x":{{"unit":"samples","strip":false}}}},
                  "children":[
                    {{"type":"signal","view":"trace","id":11,"channels":2,{edited}
                      "data":[0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],"base_bucket":2}}]}}]}}"#
        ));
        host.set_timeline_total(11, 8);
        if selected {
            host.set_timeline_selection(10, Some(2.0), Some(3.0));
        }
        let inputs = FrameInputs {
            metrics: host.metrics_for(1),
            world: World {
                timelines: host.timelines(),
                ..World::default()
            },
            ..FrameInputs::default()
        };
        let mut slots = HashMap::new();
        let mut tree = host.window_def(1).expect("the window is defined").clone();
        for (key, fill) in tree.find_mut(11).expect("a take").kind.fills() {
            if let crate::host::widget::element::SlotFill::Geometry(data) = fill {
                slots.insert((11, key), waveform_slot(data));
            }
        }
        let tree = host.window_def(1).expect("the window is defined");
        let of = |half: std::ops::Range<f32>| {
            let picture = picture(
                tree,
                &inputs,
                &host.theme,
                &slots,
                &HashMap::new(),
                (800, 600),
            );
            let all = picture.base.positions().chain(picture.over.positions());
            all.filter(|(_, y)| half.contains(y)).count()
        };
        (of(0.0..270.0), of(310.0..600.0))
    };
    for edited in [r#""edited":[1],"#, ""] {
        let (bare, swept) = (drawn(edited, false), drawn(edited, true));
        assert_eq!(swept.0 > bare.0, edited.is_empty(), "{edited}: the first");
        assert!(swept.1 > bare.1, "{edited}: the second");
    }
}

/// **The time under the pointer is written in the axis' unit**, over a pane's
/// body too, whose axis is the pane's: a take in a pane ruled in samples says
/// a sample, as the ruler over it does.
#[test]
fn the_time_under_the_pointer_is_in_the_panes_unit() {
    let read = |unit: &str| {
        let host = host_holding(&format!(
            r#"{{"type":"window","margin":0,"children":[
                {{"type":"pane","id":10,"weight":1,
                  "axes":{{"x":{{"unit":"{unit}","strip":false,"sample_rate":1000}}}},
                  "children":[
                    {{"type":"signal","view":"trace","id":11,"sample_rate":1000,
                      "data":[0,0.5,0,0.5],"base_bucket":2}}]}}]}}"#
        ));
        let inputs = FrameInputs {
            metrics: host.metrics_for(1),
            world: World {
                cursor: Some((600.0, 300.0)),
                timelines: host.timelines(),
                ..World::default()
            },
            ..FrameInputs::default()
        };
        // the take's picture, which a front fills from what the tree holds
        let mut slots = HashMap::new();
        let mut tree = host.window_def(1).expect("the window is defined").clone();
        let take = tree.find_mut(11).expect("a take");
        for (key, fill) in take.kind.fills() {
            if let crate::host::widget::element::SlotFill::Geometry(data) = fill {
                slots.insert((11, key), waveform_slot(data));
            }
        }
        assert_eq!(slots.len(), 1);
        picture(
            host.window_def(1).expect("the window is defined"),
            &inputs,
            &host.theme,
            &slots,
            &HashMap::new(),
            (800, 600),
        )
        .reading
        .expect("a reading")
    };
    assert!(read("time").starts_with("0.000"), "{}", read("time"));
    assert!(read("samples").starts_with("1 "), "{}", read("samples"));
}

/// **A dialog comes in and then stands as it is drawn**: on its first frame
/// it and its scrim are not seen, half way it is smaller than it stands and
/// partly seen, and once it has come in its frame is the frame drawn with
/// no motion at all -- so motion is a transform over the one drawing.
#[test]
fn a_dialog_comes_in_and_then_is_the_frame_drawn_standing() {
    use crate::host::motion::{ENTER_MS, Entrance};
    const DIALOG: &str = r#"{"type":"window","children":[
        {"id":3,"type":"label","text":"behind"},
        {"id":9,"type":"layout","modal":true,"title":"t","children":[
            {"id":10,"type":"label","text":"x"}]}]}"#;
    let standing = picture_entering(DIALOG, None, None);
    let mut e = Entrance::default();
    e.begin(0.0, true);
    let first = picture_entering(DIALOG, None, Some(&e));
    e.end(true);
    assert!(first.live.alphas().all(|a| a == 0.0), "nothing seen yet");
    assert!(!standing.live.alphas().all(|a| a == 0.0));
    e.begin(ENTER_MS * 0.5, true);
    let half = picture_entering(DIALOG, None, Some(&e));
    e.end(true);
    // the card, after the scrim's two triangles
    let card = |p: &Picture| {
        let points: Vec<(f32, f32)> = p.live.positions().skip(6).collect();
        let w = points.iter().map(|p| p.0).fold(f32::MIN, f32::max)
            - points.iter().map(|p| p.0).fold(f32::MAX, f32::min);
        let h = points.iter().map(|p| p.1).fold(f32::MIN, f32::max)
            - points.iter().map(|p| p.1).fold(f32::MAX, f32::min);
        (w, h)
    };
    let (full, mid) = (card(&standing), card(&half));
    assert!(mid.0 < full.0 && mid.1 < full.1, "{mid:?} in {full:?}");
    assert!(half.live.alphas().any(|a| a > 0.0 && a < 1.0));
    e.begin(ENTER_MS, true);
    let rest = picture_entering(DIALOG, None, Some(&e));
    e.end(true);
    assert!(rest.live.near(&standing.live, 0.0));
    assert!(rest.top.near(&standing.top, 0.0));
    assert!(!e.moving(ENTER_MS), "standing, nothing asks for a frame");
}

/// **A tip comes in toward what it is the tip of**: under its widget it
/// starts higher than it stands and slides down into place, unseen on its
/// first frame; standing, it is the tip drawn with no motion.
#[test]
fn a_tip_slides_in_from_what_it_is_the_tip_of() {
    use crate::host::motion::{ENTER_MS, Entrance};
    use crate::host::popup::{Popups, Tip};
    const WINDOW: &str = r#"{"type":"window","children":[
        {"id":3,"type":"label","text":"x"}]}"#;
    let popups = Popups {
        tip: Some(Tip {
            widget: 3,
            text: "a tip".into(),
            key: None,
            // at the top of the window: the tip goes under it
            anchor: Rect::new(100.0, 0.0, 60.0, 20.0),
            fill: None,
            at_once: false,
        }),
        ..Popups::default()
    };
    // what the window's top batch holds with no tip, which the tip follows
    let under = picture_entering(WINDOW, None, None).top.vertex_count() as usize;
    let top = |p: &Picture| -> f32 {
        p.top
            .positions()
            .skip(under)
            .map(|p| p.1)
            .fold(f32::MAX, f32::min)
    };
    let standing = picture_entering(WINDOW, Some(&popups), None);
    let mut e = Entrance::default();
    e.begin(0.0, true);
    let first = picture_entering(WINDOW, Some(&popups), Some(&e));
    e.end(true);
    assert!(first.top.alphas().skip(under).all(|a| a == 0.0));
    assert!(standing.top.alphas().skip(under).any(|a| a > 0.0));
    e.begin(ENTER_MS * 0.25, true);
    let early = picture_entering(WINDOW, Some(&popups), Some(&e));
    e.end(true);
    let (full, now) = (top(&standing), top(&early));
    assert!(now < full, "it comes down into place: {now} {full}");
    e.begin(ENTER_MS, true);
    let rest = picture_entering(WINDOW, Some(&popups), Some(&e));
    e.end(true);
    assert!(rest.top.near(&standing.top, 0.0));
}

#[test]
fn a_panes_playhead_moves_without_a_signal_body() {
    let json = r#"{"type":"window","children":[
            {"type":"pane","id":10,"layer":"points","sample_rate":1,"playhead_at":0,
             "children":[{"type":"curve","id":11,"duration":100,
                "points":[0,0.2,1,0,100,0.8,1,0]}]}]}"#;
    let still = picture_at(json, 0.0, 0.0);
    let moved = picture_at(json, 20.0, 0.0);
    assert!(still.base.near(&moved.base, 0.0));
    assert!(still.over.near(&moved.over, 0.0));
    assert!(
        !still.live.near(&moved.live, LIVE_SLACK),
        "the pane draws its own head without a signal slot"
    );
}

/// A window of everything a clock or a level moves that is drawn into
/// the mesh: a roll and a page, each anchored, a metered multitrack, a
/// meter, a sweeping bar and a clock's reading beside them.
const MOVING: &str = r#"{"type":"window","children":[
        {"id":2,"type":"label","text":"0.000 s","live":true,"h":20},
        {"id":3,"type":"notes","notes":[0.0,50.0,60.0,100.0,0.0],
         "playhead_at":0,"sample_rate":48000},
        {"id":4,"type":"score","playhead_at":0,"vb":[100,100],"prims":[],
         "cursors":[{"t":0,"x":10,"y0":10,"y1":90},{"t":500,"x":60,"y0":10,"y1":90}]},
        {"id":5,"type":"multitrack","playhead_at":0,
         "tracks":["one","",100,0,0,1.0,1, 0, 1],"meters":["one",10,12,2],
         "clips":["a","one",0,48000,0,"a",-1]},
        {"id":6,"type":"meter","bus":20,"rate":"control","h":80},
        {"id":7,"type":"progress","h":30}]}"#;

/// A plane that scrolls both ways, over a meter its right edge cuts: the bar
/// down that edge lies over a live layer for part of its thumb; and a roll,
/// whose playhead moves.
const BARRED: &str = r#"{"type":"window","margin":0,"status":false,"children":[
        {"id":2,"type":"plane","bars":true,"zoom":false,"margin":0,
         "content_w":900,"content_h":900,"weight":1,"children":[
            {"id":3,"type":"toggle","label":"mute","x":240,"y":10,"w":200,"h":40},
            {"id":4,"type":"meter","bus":20,"rate":"control","x":250,"y":60,"w":600,"h":150},
            {"id":5,"type":"notes","x":20,"y":230,"w":200,"h":120,"notes":[0.0,50.0,60.0,100.0,0.0],
             "playhead_at":0,"sample_rate":48000}]}]}"#;

/// **A scroll bar is over what moves under it, drawn once.** Where a meter's
/// live layer reaches a bar the bar is drawn over the live layers, and
/// everywhere else in the picture: the two halves together are the whole of
/// it and meet in no pixel, since it is translucent.
#[test]
fn a_scroll_bar_stands_over_what_moves_under_it() {
    let area =
        |boxes: &[[f32; 4]]| -> f32 { boxes.iter().map(|b| (b[2] - b[0]) * (b[3] - b[1])).sum() };
    let around = |mesh: &Mesh| mesh.extent().expect("it draws");
    // the plane's bars alone: a roll has one of its own
    let barred = BARRED.replace(r#""type":"notes""#, r#""type":"label""#);
    let host = host_holding(&barred);
    let picture = picture_of(&host, 0.0, 0.9);
    let placed = host.layout_window(1, 800, 600).unwrap();
    let plane = placed.iter().find(|p| p.widget.id == Some(2)).unwrap();
    let meter = placed.iter().find(|p| p.widget.id == Some(4)).unwrap();
    let bars = crate::host::chrome::bars(&placed, plane, host.metrics_for(1));
    assert_eq!(bars.len(), 2, "one along each axis");
    let live = meter.clip.map_or(meter.rect, |c| c.intersect(meter.rect));
    assert!(
        bars.iter().any(|b| {
            let met = b.bar.thumb.intersect(live);
            met.w > 0.0 && met.h > 0.0
        }),
        "a bar lies over the meter"
    );
    let standing = around(&picture.standing);
    assert!(
        standing.x >= live.x.floor()
            && standing.y >= live.y.floor()
            && standing.x + standing.w <= (live.x + live.w).ceil()
            && standing.y + standing.h <= (live.y + live.h).ceil(),
        "only over the live layer: {standing:?} in {live:?}"
    );
    // no triangle of the picture's half reaches into the live layer's region
    let inside = |b: &[f32; 4]| {
        b[0] < live.x + live.w && live.x < b[2] && b[1] < live.y + live.h && live.y < b[3]
    };
    let over = picture.over.triangle_bounds();
    assert!(
        area(&over) == 0.0 || !over.iter().any(inside),
        "drawn once: {over:?}"
    );
    // a window whose bars meet nothing live has them all in the picture
    let still = host_holding(&barred.replace(r#""type":"meter""#, r#""type":"label""#));
    let still = picture_of(&still, 0.0, 0.9);
    assert!(still.standing.is_empty() && !still.over.is_empty());
}

/// **Nothing but the live layer follows the clock or a level.** The
/// window's picture -- its base, what is drawn over its textures, the
/// host's own bands -- is the same triangles wherever the transport is
/// and whatever a meter reads, which is what lets a tick keep it; and the
/// live layer is not, which is what a tick draws.
#[test]
fn only_the_live_layer_follows_the_clock_and_the_levels() {
    let still = picture_at(MOVING, 0.0, 0.0);
    assert!(still.kept, "nothing here keeps a frame from being kept");
    assert!(
        !still.places.is_empty(),
        "the elements that move are placed for the next tick"
    );
    for (what, clock, level) in [("the clock", 24_000.0, 0.0), ("a level", 0.0, 0.5)] {
        let moved = picture_at(MOVING, clock, level);
        assert!(
            still.base.near(&moved.base, 0.0),
            "the window's picture does not read {what}"
        );
        assert!(
            still.over.near(&moved.over, 0.0),
            "nor does what is drawn over its textures ({what})"
        );
        assert!(still.top.near(&moved.top, 0.0), "nor the host's bands");
        assert!(
            !still.live.near(&moved.live, LIVE_SLACK),
            "the live layer follows {what}"
        );
    }
}

/// **With a dialog up nothing is kept**, and the window's moving lines and
/// its overlays stay in the batch under the one the scrim and the dialog
/// are drawn in: a batch draws its glyphs after all its flat geometry, so
/// sharing one let the window's text show through the dialog.
#[test]
fn a_window_with_a_dialog_up_keeps_no_picture() {
    let dialog = picture_at(
        r#"{"type":"window","children":[
                {"id":3,"type":"notes","notes":[0.0,50.0,60.0,100.0,0.0],"playhead_at":0},
                {"id":9,"type":"layout","modal":true,"title":"t","children":[
                    {"id":10,"type":"label","text":"x"}]}]}"#,
        0.0,
        0.0,
    );
    assert!(!dialog.kept);
    assert!(
        !dialog.over.is_empty(),
        "the window's lines are under the scrim"
    );
    assert!(
        !dialog.live.is_empty(),
        "the scrim and the dialog are in their own batch"
    );
}

/// **The control under the pointer says its name and what it holds** on the
/// status bar, in the words a line of it says the control when a hand moves
/// it: the tip before the label, a button by its name alone, and nothing
/// off every control.
#[test]
fn the_control_under_the_pointer_is_said() {
    let host = host_holding(
        r#"{"type":"window","children":[
            {"id":5,"type":"button","label":"Go","tip":"Start the pass"},
            {"id":6,"type":"toggle","label":"M","tip":"Mute","value":1},
            {"id":7,"type":"slider","label":"Level","value":0.25},
            {"id":8,"type":"choice","label":"Wave","options":["Sine","Saw"],"index":1}]}"#,
    );
    let placed = host.layout_window(1, 800, 600).expect("laid out");
    let middle = |id: i32| {
        let r = placed
            .iter()
            .find(|p| p.widget.id == Some(id))
            .expect("placed")
            .rect;
        ((r.x + r.w * 0.5) as f64, (r.y + r.h * 0.5) as f64)
    };
    let read = |cursor: (f64, f64)| {
        let inputs = FrameInputs {
            metrics: host.metrics_for(1),
            world: World {
                cursor: Some(cursor),
                timelines: host.timelines(),
                ..World::default()
            },
            ..FrameInputs::default()
        };
        picture(
            host.window_def(1).expect("the window is defined"),
            &inputs,
            &host.theme,
            &HashMap::new(),
            &HashMap::new(),
            (800, 600),
        )
        .reading
    };
    assert_eq!(read(middle(5)).as_deref(), Some("Start the pass"));
    assert_eq!(read(middle(6)).as_deref(), Some("Mute on"));
    assert_eq!(read(middle(7)).as_deref(), Some("Level 0.25"));
    assert_eq!(read(middle(8)).as_deref(), Some("Wave: Saw"));
    assert_eq!(read((790.0, 590.0)), None, "off every control");
}

/// **A host holding a multitrack of `tracks` tracks, `boxes` boxes of notes
/// on each**, under a row of eight buttons, in a window of `w` by `h`.
fn multitrack_host(tracks: usize, boxes: usize, (w, h): (u32, u32)) -> crate::host::Host {
    use serde_json::json;
    let (mut track_list, mut clips, mut placed) = (Vec::new(), Vec::new(), Vec::new());
    for t in 0..tracks {
        let name = format!("t{t}");
        track_list.extend([json!(name), json!(name), json!(60), json!(0), json!(0)]);
        track_list.extend([json!(1), json!(0)]);
        for b in 0..boxes {
            let clip = format!("c{t}-{b}");
            clips.extend([json!(clip), json!(name), json!(b * 24_000), json!(20_000)]);
            clips.extend([json!(0), json!(clip), json!(-1)]);
            for n in 0..8 {
                placed.extend([json!(clip), json!(n * 2_500), json!(2_000)]);
                placed.extend([json!(48 + (n * 5 + t) % 36), json!(100), json!(0)]);
            }
        }
    }
    let buttons: Vec<_> = (0..8)
        .map(|i| json!({"id": 20 + i, "type": "button", "label": format!("tool {i}")}))
        .collect();
    let tree = json!({"type": "window", "w": w, "h": h, "children": [
            {"type": "layout", "flow": "row", "h": 40, "children": buttons},
            {"id": 3, "type": "multitrack", "tracks": track_list, "clips": clips,
             "notes": placed, "sample_rate": 48_000}]});
    let mut host = crate::host::Host::new();
    host.handle_packet(
        clausters_core::wire::osc::OscPacket::Message(clausters_core::wire::osc::OscMessage {
            addr: crate::host::protocol::GUI_DEF.into(),
            args: vec![
                clausters_core::wire::osc::OscType::Int(1),
                clausters_core::wire::osc::OscType::String(tree.to_string()),
            ],
        }),
        crate::host::protocol::ClientId::Udp(std::net::SocketAddr::from((
            std::net::Ipv4Addr::LOCALHOST,
            9000,
        ))),
    );
    host
}

/// **A frame of rects walks the window once**: a widget a rect does not
/// meet is asked nothing there; what an element asks of more than a rect
/// (a multitrack's boxes on screen) is asked once for the frame, as it is
/// once for a whole picture of several passes; and each rect is the whole
/// picture there, its boxes copied cut from the ones the whole frame kept.
#[test]
fn a_frame_of_rects_walks_the_window_once() {
    let fb = (480, 360);
    let host = multitrack_host(6, 6, fb);
    let inputs = FrameInputs {
        metrics: host.metrics_for(1),
        world: World {
            timelines: host.timelines(),
            ..World::default()
        },
        ..FrameInputs::default()
    };
    let tree = host.window_def(1).unwrap();
    let none = (HashMap::new(), HashMap::new());
    let walks = crate::host::elements::box_walks;
    let before = walks();
    let whole = picture(tree, &inputs, &host.theme, &none.0, &none.1, fb);
    assert_eq!(walks() - before, 1, "a whole picture walks the boxes once");
    let rects: [[u32; 4]; 3] = [[0, 60, 90, 300], [390, 60, 90, 300], [200, 100, 80, 50]];
    let (before, asked) = (walks(), elements_asked());
    let parts = rects_drawn(tree, &inputs, &host.theme, fb, &rects).expect("three rects");
    assert_eq!(walks() - before, 1, "and so do three rects of it");
    assert_eq!(
        elements_asked() - asked,
        3,
        "the multitrack in each rect, and none of the buttons above them"
    );
    let (all, parts) = (
        whole.base.rasterize(fb.0, fb.1),
        parts.rasterize(fb.0, fb.1),
    );
    for [x, y, w, h] in rects {
        for row in y..y + h {
            let at = |px: &[u8]| {
                let from = ((row * fb.0 + x) * 4) as usize;
                px[from..from + (w * 4) as usize].to_vec()
            };
            assert_eq!(at(&parts), at(&all), "row {row} of the rect at {x}, {y}");
        }
    }
}

/// **What a frame of rects costs against a whole one**, on a multitrack of
/// many tracks, each with boxes of notes: two margins along its sides and
/// a box in the middle, as a box held against an edge draws them, after a
/// whole frame kept every box. Prints the medians.
///
/// Run with `cargo test --release -p clausters-gui --lib
/// what_a_frame_of_rects_costs -- --ignored --nocapture`.
#[test]
#[ignore = "timing: only meaningful under --release"]
fn what_a_frame_of_rects_costs() {
    #[cfg(feature = "font-atlas")]
    clausters_gui_draw::font::atlas::set_embedded();
    let median = |mut took: Vec<f64>| {
        took.sort_by(f64::total_cmp);
        took[took.len() / 2]
    };
    let fb = (1280, 900);
    let host = multitrack_host(32, 24, fb);
    let inputs = FrameInputs {
        metrics: host.metrics_for(1),
        world: World {
            timelines: host.timelines(),
            ..World::default()
        },
        ..FrameInputs::default()
    };
    let tree = host.window_def(1).unwrap();
    let none = (HashMap::new(), HashMap::new());
    let whole = || picture(tree, &inputs, &host.theme, &none.0, &none.1, fb);
    let timed = |f: &dyn Fn()| {
        median(
            (0..30)
                .map(|_| {
                    let start = std::time::Instant::now();
                    f();
                    start.elapsed().as_secs_f64() * 1e3
                })
                .collect(),
        )
    };
    let rects: [[u32; 4]; 3] = [[0, 0, 200, 900], [1080, 0, 200, 900], [560, 300, 160, 60]];
    let of_rects = || {
        assert!(rects_drawn(tree, &inputs, &host.theme, fb, &rects).is_some());
    };
    let whole_ms = timed(&|| {
        std::hint::black_box(whole());
    });
    std::hint::black_box(whole());
    let rects_ms = timed(&of_rects);
    println!("multitrack 32 x 24: a whole frame {whole_ms:.3} ms, three rects {rects_ms:.3} ms");

    // ---- a take of ten seconds in a pane, under a row of controls ----
    let frames = 480_000;
    let take: Vec<String> = (0..frames * 2)
        .map(|i| {
            let t = (i / 2) as f64 / 48_000.0;
            format!("{:.4}", (t * t * 0.7 * std::f64::consts::TAU).sin() * 0.8)
        })
        .collect();
    let buttons: Vec<String> = (0..8)
        .map(|i| format!(r#"{{"id":{},"type":"button","label":"tool {i}"}}"#, 20 + i))
        .collect();
    let tree = format!(
        r#"{{"type":"window","children":[
            {{"type":"layout","flow":"row","h":40,"children":[{buttons}]}},
            {{"id":8,"type":"pane","weight":1,"axes":{{"x":{{"link":3,"sample_rate":48000}}}},
             "children":[{{"id":9,"type":"signal","view":"trace","channels":2,
               "axes":{{"x":{{"sample_rate":48000}}}},"data":[{take}]}}]}}]}}"#,
        buttons = buttons.join(","),
        take = take.join(","),
    );
    let mut host = crate::host::Host::new();
    host.handle_packet(
        clausters_core::wire::osc::OscPacket::Message(clausters_core::wire::osc::OscMessage {
            addr: crate::host::protocol::GUI_DEF.into(),
            args: vec![
                clausters_core::wire::osc::OscType::Int(1),
                clausters_core::wire::osc::OscType::String(tree),
            ],
        }),
        crate::host::protocol::ClientId::Udp(std::net::SocketAddr::from((
            std::net::Ipv4Addr::LOCALHOST,
            9000,
        ))),
    );
    host.set_timeline_total(3, frames);
    host.set_timeline_view(3, Some(0.0), Some(frames as f64));
    let inputs = FrameInputs {
        metrics: host.metrics_for(1),
        world: World {
            timelines: host.timelines(),
            ..World::default()
        },
        ..FrameInputs::default()
    };
    let tree = host.window_def(1).unwrap();
    let whole = || picture(tree, &inputs, &host.theme, &none.0, &none.1, fb);
    let vertices = whole().base.vertex_count();
    let whole_ms = timed(&|| {
        std::hint::black_box(whole());
    });
    // the columns an edge of a selection swept through in one step
    let rects: [[u32; 4]; 1] = [[600, 40, 8, 860]];
    let of_rects = || {
        assert!(rects_drawn(tree, &inputs, &host.theme, fb, &rects).is_some());
    };
    let rects_ms = timed(&of_rects);
    println!(
        "a stereo take of 10 s in a pane: a whole frame {whole_ms:.3} ms ({vertices} \
         vertices), the columns a sweep's step moved through {rects_ms:.3} ms"
    );
}

/// **What is being written is drawn where it was added**: pieces of a take,
/// of notes and of a curve told to a multitrack are each a frame of parts, a
/// strip of the window, that comes out as the window drawn whole; and one
/// told of a window's width costs the same however long the take is.
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn what_grows_is_drawn_where_it_was_added() {
    use crate::host::world::HeadClocks;
    use serde_json::json;
    let (w, h) = (900, 640);
    let Ok(gpu) = pollster::block_on(Gpu::offscreen(w, h, 1)) else {
        eprintln!("no adapter on this machine: nothing to draw offscreen with");
        return;
    };
    let mut host = crate::host::Host::new();
    let def = json!({"type": "window", "children": [{
        "id": 5, "type": "multitrack", "sample_rate": 48000,
        "tracks": ["1", "a", 100, 1, "2", "b", 100, 1],
        "clips": ["9", "1", 0, 48000, 0, "", -1],
        "curves": ["7", "2", "gain", 0, 1, 60],
        "points": ["7", 0, 0.5, 1, 0, "7", 400000, 0.5, 1, 0],
        "playhead_at": 0,
        "growing": "take played"}, {
        "id": 6, "type": "notes", "sample_rate": 48000, "min": 48, "max": 72,
        "notes": [0, 40_000, 55, 90, 0], "playhead_at": 0, "growing": "1"}]});
    let from = crate::host::protocol::ClientId::Udp(std::net::SocketAddr::from((
        std::net::Ipv4Addr::LOCALHOST,
        9000,
    )));
    let tell = |host: &mut crate::host::Host, addr: &str, args: Vec<OscType>| {
        let msg = OscMessage {
            addr: addr.into(),
            args,
        };
        host.handle_packet(OscPacket::Message(msg), from)
    };
    use clausters_core::wire::osc::{OscMessage, OscPacket, OscType};
    tell(
        &mut host,
        crate::host::protocol::GUI_DEF,
        vec![OscType::Int(1), OscType::String(def.to_string())],
    );
    host.set_timeline_view(5, Some(0.0), Some(480_000.0));
    host.set_timeline_view(6, Some(0.0), Some(480_000.0));
    let mut renderers = Renderers::new(&gpu.device, gpu.target());
    fn inputs_of(host: &crate::host::Host) -> FrameInputs<'_> {
        FrameInputs {
            metrics: host.metrics_for(1),
            world: World {
                clocks: HeadClocks::uniform(1_000.0),
                timelines: host.timelines(),
                ..World::default()
            },
            damage: host.damage(1),
            ..FrameInputs::default()
        }
    }
    let mut pane = Gpu::pane(&gpu, w, h);
    let mut batches = Batches::new(&pane.device, pane.target());
    let (mut waves, mut spectra) = (HashMap::new(), HashMap::new());
    let fill = |host: &mut crate::host::Host, waves: &mut _, spectra: &mut _, renderers: &_| {
        let tree = host.tree_unmarked(1).expect("the window");
        let mut extents = Vec::new();
        fill_slots(tree, None, &gpu, renderers, waves, spectra, &mut extents);
    };
    // samples: a stretch of buckets from `first` on
    let samples = |first: usize, n: usize| {
        let stats: Vec<f64> = (first..first + n)
            .flat_map(|b| {
                let v = 0.2 + 0.6 * ((b as f64) * 0.11).sin().abs();
                [-v, v, v * v / 3.0]
            })
            .collect();
        json!([{"name": "take", "track": "1", "at": 60_000, "rate": 1, "start": 100,
                "channels": 1, "first": first, "stats": stats}])
    };
    let steps = [
        (5, "a take begun", samples(0, 188)),
        (5, "its next second", samples(188, 188)),
        (5, "and one more", samples(376, 188)),
        (
            5,
            "a note held",
            json!([{"name": "played", "track": "2", "at": 50_000, "first": 0,
                    "to": 30_000, "notes": [5_000, 25_000, 60, 90, 0]}]),
        ),
        (
            5,
            "the note let go and another",
            json!([{"name": "played", "track": "2", "at": 50_000, "first": 0,
                    "to": 60_000, "notes": [5_000, 30_000, 60, 90, 0, 40_000, 20_000, 62, 70, 0]}]),
        ),
        (
            5,
            "a curve written",
            json!([{"curve": "7", "from": 100_000, "to": 130_000, "points":
                    [100_000, 0.5, 1, 0, 100_000, 0.2, 1, 0, 130_000, 0.9, 1, 0, 130_000, 0.5, 1, 0]}]),
        ),
        (
            5,
            "and on",
            json!([{"curve": "7", "from": 130_000, "to": 150_000, "points":
                    [130_000, 0.9, 1, 0, 150_000, 0.1, 1, 0, 150_000, 0.5, 1, 0]}]),
        ),
        (
            6,
            "a note held over a roll's",
            json!([{"name": "1", "at": 20_000, "first": 0, "to": 90_000,
                    "notes": [5_000, 30_000, 55, 90, 0]}]),
        ),
        (
            6,
            "held for longer, with another",
            json!([{"name": "1", "at": 20_000, "first": 0, "to": 90_000,
                    "notes": [40_000, 9_000, 62, 40, 0, 5_000, 60_000, 55, 90, 0]}]),
        ),
    ];
    let mut draw = |host: &mut crate::host::Host, renderers: &mut Renderers, whole: bool| {
        fill(host, &mut waves, &mut spectra, renderers);
        if !whole {
            batches.want_parts();
        }
        let whole = whole || batches.whole_wanted();
        let drawn = render(
            &mut pane,
            renderers,
            &mut batches,
            &mut waves,
            &mut spectra,
            &mut HashMap::new(),
            host.window_def(1).expect("the window"),
            &inputs_of(host),
            &host.theme,
            whole,
        );
        host.damage_drawn(1);
        (
            drawn,
            batches.drew(),
            pane.pane_view().expect("a pane").clone(),
        )
    };
    assert_eq!(draw(&mut host, &mut renderers, true).0, Drawn::Whole);
    for (widget, step, pieces) in steps {
        let effects = tell(
            &mut host,
            crate::host::protocol::GUI_SET,
            vec![
                OscType::Int(widget),
                OscType::String("grown".into()),
                OscType::String(pieces.to_string()),
            ],
        );
        assert!(
            effects
                .iter()
                .any(|e| matches!(e, crate::host::HostEffect::RedrawParts(1))),
            "{step}: {effects:?}"
        );
        let (drawn, drew, view) = draw(&mut host, &mut renderers, false);
        assert_eq!(drawn, Drawn::Parts, "{step}");
        assert!(drew > 0, "{step}: something is drawn");
        assert!(
            drew * 4 < u64::from(w) * u64::from(h),
            "{step}: {drew} pixels of {}",
            w * h
        );
        assert_whole(&gpu, &mut host, view, (w, h), step);
    }
    // a piece off the screen draws nothing
    let far = samples(564, 4096);
    host.set_timeline_view(5, Some(0.0), Some(100_000.0));
    draw(&mut host, &mut renderers, true);
    tell(
        &mut host,
        crate::host::protocol::GUI_SET,
        vec![
            OscType::Int(5),
            OscType::String("grown".into()),
            OscType::String(far.to_string()),
        ],
    );
    assert_eq!(draw(&mut host, &mut renderers, false).1, 0);
}

/// The pane at `view` against window 1 drawn whole as it stands.
#[cfg(not(target_arch = "wasm32"))]
fn assert_whole(
    gpu: &Gpu,
    host: &mut crate::host::Host,
    view: wgpu::TextureView,
    (w, h): (u32, u32),
    step: &str,
) {
    use crate::host::dock::{Composer, Overlay, PaneRect};
    use crate::host::world::HeadClocks;
    let rect = PaneRect { x: 0, y: 0, w, h };
    let over = Overlay {
        chrome: Mesh::new(),
        hand: Mesh::new(),
        floats: Vec::new(),
        dialogs: Vec::new(),
    };
    let readback = Composer::new(&gpu.device, gpu.config.format)
        .capture(gpu, clear_color(&host.theme), &[(rect, &view)], &over, &[])
        .expect("the dock reads back");
    readback.wait(&gpu.device).expect("the card maps it");
    let parted = readback.pixels().2;
    let mut alone = Gpu::pane(gpu, w, h);
    let mut renderers = Renderers::new(&alone.device, alone.target());
    let mut batches = Batches::new(&alone.device, alone.target());
    let (mut waves, mut spectra) = (HashMap::new(), HashMap::new());
    let tree = host.tree_unmarked(1).expect("the window");
    slots_dropped(tree);
    fill_slots(
        tree,
        None,
        &alone,
        &renderers,
        &mut waves,
        &mut spectra,
        &mut Vec::new(),
    );
    let inputs = FrameInputs {
        metrics: host.metrics_for(1),
        world: World {
            clocks: HeadClocks::uniform(1_000.0),
            timelines: host.timelines(),
            ..World::default()
        },
        ..FrameInputs::default()
    };
    let readback = capture(
        &mut alone,
        &mut renderers,
        &mut batches,
        &mut waves,
        &mut spectra,
        &mut HashMap::new(),
        host.window_def(1).expect("the window"),
        &inputs,
        &host.theme,
    )
    .expect("the window reads back");
    readback.wait(&alone.device).expect("the card maps it");
    let whole = readback.pixels().2;
    let off: Vec<(u32, u32)> = parted
        .as_chunks::<4>()
        .0
        .iter()
        .zip(whole.as_chunks::<4>().0)
        .enumerate()
        .filter(|(_, (a, b))| (0..3).any(|c| a[c].abs_diff(b[c]) > 2))
        .map(|(i, _)| (i as u32 % w, i as u32 / w))
        .collect();
    assert!(
        off.is_empty(),
        "{step}: {} pixels differ, the first at {:?}, the last at {:?}",
        off.len(),
        off.first(),
        off.last()
    );
}
