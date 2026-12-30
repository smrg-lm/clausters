//! The dock's tests that draw windows through a host: the composed picture
//! against each pane's own, and a pane's dialog over its textured view.

use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::paint::Mesh;
use clausters_gui_draw::rect::Rect;

use crate::host::dock::*;

/// The size roles the tests lay out with: the shipped ones, a divider of
/// `divider` pixels.
fn metrics(divider: f32) -> Metrics {
    Metrics {
        divider_w: divider,
        ..Metrics::default()
    }
}

/// **The composed picture is each pane's own picture, in its place**: two
/// windows drawn as panes of one dock read back, region by region, as
/// each window's own capture at the same size does -- within the two levels
/// a channel two draws of one picture may differ by -- and the divider
/// between them is the clear color.
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn the_composed_picture_is_each_panes_own_picture() {
    use std::collections::HashMap;

    use clausters_core::wire::osc::{OscMessage, OscPacket, OscType};

    use crate::gpu::Gpu;
    use crate::host::frame::{self, Batches, FrameInputs, clear_color};
    use crate::host::world::World;
    use crate::view::Renderers;

    let (w, h, gap) = (200u32, 150u32, 4u32);
    let Ok(dock) = pollster::block_on(Gpu::offscreen(2 * w + gap, h, 4)) else {
        eprintln!("no adapter on this machine: nothing to draw offscreen with");
        return;
    };
    let mut host = crate::host::Host::new();
    let from = crate::host::ClientId::Udp(std::net::SocketAddr::from((
        std::net::Ipv4Addr::LOCALHOST,
        9000,
    )));
    let defs = [
        (
            1,
            r#"{"type":"window","w":200,"h":150,"children":[
                {"id":2,"type":"slider","value":0.7}]}"#,
        ),
        (
            3,
            r#"{"type":"window","w":200,"h":150,"children":[
                {"id":4,"type":"button","text":"play"},
                {"id":5,"type":"knob","value":0.25}]}"#,
        ),
    ];
    for (id, json) in defs {
        host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: crate::host::GUI_DEF.into(),
                args: vec![OscType::Int(id), OscType::String(json.into())],
            }),
            from,
        );
    }
    let mut ws = Dock::new((2 * w + gap, h), metrics(gap as f32));
    let mut panes = Vec::new();
    let mut own = Vec::new();
    for (id, _) in defs {
        ws.add(id);
    }
    let strip = ws.groups()[0].body.y;
    for (id, _) in defs {
        let rect = ws.rect(id).expect("placed");
        // the panel's bar over it, and no page strip for one page
        assert_eq!((rect.w, rect.h), (w, h - strip));
        let mut gpu = Gpu::pane(&dock, rect.w, rect.h);
        let mut renderers = Renderers::new(&gpu.device, gpu.target());
        let mut batches = Batches::new(&gpu.device, gpu.target());
        let inputs = FrameInputs {
            metrics: host.metrics_for(id),
            world: World {
                timelines: host.timelines(),
                ..World::default()
            },
            ..FrameInputs::default()
        };
        let tree = host.window_def(id).expect("defined");
        frame::render(
            &mut gpu,
            &mut renderers,
            &mut batches,
            &mut HashMap::new(),
            &mut HashMap::new(),
            &mut HashMap::new(),
            tree,
            &inputs,
            &host.theme,
            true,
        );
        // the window's own picture, at the pane's size, by the capture path
        let mut alone = Gpu::pane(&dock, rect.w, rect.h);
        let mut alone_renderers = Renderers::new(&alone.device, alone.target());
        let mut alone_batches = Batches::new(&alone.device, alone.target());
        let readback = frame::capture(
            &mut alone,
            &mut alone_renderers,
            &mut alone_batches,
            &mut HashMap::new(),
            &mut HashMap::new(),
            &mut HashMap::new(),
            tree,
            &inputs,
            &host.theme,
        )
        .expect("reads back");
        readback.wait(&alone.device).expect("mapped");
        own.push((rect, readback.pixels().2));
        panes.push((rect, gpu));
    }
    let clear = clear_color(&host.theme);
    let views: Vec<_> = panes
        .iter()
        .map(|(rect, gpu)| (*rect, gpu.pane_view().expect("a pane")))
        .collect();
    let mut composer = Composer::new(&dock.device, dock.config.format);
    let readback = composer
        .capture(
            &dock,
            clear,
            &views,
            &Overlay {
                chrome: Mesh::new(),
                hand: Mesh::new(),
                floats: Vec::new(),
                dialogs: Vec::new(),
            },
            &[],
        )
        .expect("reads back");
    readback.wait(&dock.device).expect("mapped");
    let (cw, ch, composed) = readback.pixels();
    assert_eq!((cw, ch), (2 * w + gap, h));
    for (rect, pixels) in &own {
        let mut differ = 0;
        let mut drawn = 0;
        for y in 0..rect.h {
            for x in 0..rect.w {
                let a = ((y * rect.w + x) * 4) as usize;
                let b = (((rect.y + y) * cw + rect.x + x) * 4) as usize;
                if (0..3).any(|c| (i32::from(pixels[a + c]) - i32::from(composed[b + c])).abs() > 2)
                {
                    differ += 1;
                }
                if (0..3).any(|c| pixels[a + c] != pixels[c]) {
                    drawn += 1;
                }
            }
        }
        assert!(drawn > 300, "the window draws something: {drawn} pixels");
        assert_eq!(differ, 0, "pane at x={} is its own picture", rect.x);
    }
    let bg = [clear.r, clear.g, clear.b].map(|c| (c * 255.0).round() as i32);
    let x = w + gap / 2;
    for y in [strip, h / 2, h - strip - 1] {
        let at = ((y * cw + x) * 4) as usize;
        let px: Vec<i32> = composed[at..at + 3].iter().map(|&c| i32::from(c)).collect();
        assert!(
            px.iter().zip(bg).all(|(a, b)| (a - b).abs() <= 2),
            "the divider is the clear color at y={y}: {px:?} against {bg:?}"
        );
    }
}

/// **A textured view in a pane's dialog is drawn over the dialog**: the
/// dialog floats over the whole dock and the pane's texture is under it,
/// so the pane draws its dialog's views into a layer of their own and the
/// dock copies them over the card. A canvas that shades red is red on the
/// composed picture, and is not there when the layer is not copied.
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn a_textured_view_in_a_panes_dialog_is_drawn_over_it() {
    use std::collections::HashMap;

    use clausters_core::wire::osc::{OscMessage, OscPacket, OscType};

    use crate::canvas::CanvasView;
    use crate::gpu::Gpu;
    use crate::host::frame::{self, Batches, FrameInputs, clear_color};
    use crate::host::world::World;
    use crate::view::Renderers;

    let (w, h) = (360u32, 280u32);
    let Ok(dock) = pollster::block_on(Gpu::offscreen(w, h, 4)) else {
        eprintln!("no adapter on this machine: nothing to draw offscreen with");
        return;
    };
    let mut host = crate::host::Host::new();
    let from = crate::host::ClientId::Udp(std::net::SocketAddr::from((
        std::net::Ipv4Addr::LOCALHOST,
        9000,
    )));
    let red = "fn shade(uv: vec2<f32>, frag: vec4<f32>) -> vec4<f32> { return vec4<f32>(1.0, 0.0, 0.0, 1.0); }";
    let json = format!(
        r#"{{"type":"window","w":360,"h":280,"children":[
            {{"id":2,"type":"label","text":"behind"}},
            {{"id":5,"type":"layout","modal":1,"title":"A view","children":[
                {{"id":8,"type":"canvas","h":60,"shader":{}}}]}}]}}"#,
        serde_json::to_string(red).unwrap()
    );
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: crate::host::GUI_DEF.into(),
            args: vec![OscType::Int(1), OscType::String(json)],
        }),
        from,
    );
    let mut ws = Dock::new((w, h), metrics(4.0));
    ws.add(1);
    let rect = ws.rect(1).expect("placed");
    let mut gpu = Gpu::pane(&dock, rect.w, rect.h);
    let mut renderers = Renderers::new(&gpu.device, gpu.target());
    let mut batches = Batches::new(&gpu.device, gpu.target());
    let mut canvases = HashMap::new();
    canvases.insert(8, CanvasView::new(&gpu.device, gpu.target(), red));
    let inputs = FrameInputs {
        metrics: host.metrics_for(1),
        world: World {
            timelines: host.timelines(),
            ..World::default()
        },
        // the dock, in the pane's pixels: where its dialog floats
        float: Some(Rect::new(
            -(rect.x as f32),
            -(rect.y as f32),
            w as f32,
            h as f32,
        )),
        ..FrameInputs::default()
    };
    let tree = host.window_def(1).expect("defined");
    frame::render(
        &mut gpu,
        &mut renderers,
        &mut batches,
        &mut HashMap::new(),
        &mut HashMap::new(),
        &mut canvases,
        tree,
        &inputs,
        &host.theme,
        true,
    );
    let copy = batches.dialog_copy().expect("the dialog holds a view");
    assert_eq!(copy.rects.len(), 1);
    let floats = [PaneFloat {
        pane: 1,
        layers: &batches.float,
        keys: false,
        dialog: true,
        views: Some((copy.card, copy.rects)),
    }];
    let over = ws.picture(&host.theme, &floats, None);
    assert_eq!(over.dialogs.len(), 1);
    let views = [(rect, gpu.pane_view().expect("a pane"))];
    let clear = clear_color(&host.theme);
    let mut composer = Composer::new(&dock.device, dock.config.format);
    let reds = |composer: &mut Composer, dialogs: &[(i32, &wgpu::TextureView)]| {
        let readback = composer
            .capture(&dock, clear, &views, &over, dialogs)
            .expect("reads back");
        readback.wait(&dock.device).expect("mapped");
        let (_, _, pixels) = readback.pixels();
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > 200 && p[1] < 40 && p[2] < 40)
            .count()
    };
    let without = reds(&mut composer, &[]);
    let with = reds(&mut composer, &[(1, copy.view)]);
    let r = copy.rects[0];
    let area = (r.w * r.h) as usize;
    assert_eq!(without, 0, "under the dialog, the view is not seen");
    assert!(with * 10 >= area * 9, "{with} red pixels of {area}");
}

/// **A pane out of sight holds no picture on the card**, whatever size it is
/// told, and draws the whole of it when it is seen again.
#[test]
fn a_pane_out_of_sight_holds_no_texture() {
    use crate::gpu::Gpu;

    let Ok(dock) = pollster::block_on(Gpu::offscreen(200, 100, 4)) else {
        return;
    };
    let mut gpu = Gpu::pane(&dock, 80, 60);
    assert!(gpu.pane_view().is_none(), "no frame asked for one yet");
    assert!(gpu.fit(), "the first frame makes them");
    assert!(!gpu.fit(), "and the next has them");
    assert!(gpu.pane_view().is_some() && gpu.msaa_view().is_some());
    gpu.rest();
    for w in 81..90 {
        gpu.resize(w, 60);
        assert!(gpu.pane_view().is_none() && gpu.msaa_view().is_none());
    }
    assert!(gpu.fit(), "seen again, a whole frame");
    let size = gpu.pane_view().expect("made").texture().size();
    assert_eq!((size.width, size.height), (89, 60));
}
