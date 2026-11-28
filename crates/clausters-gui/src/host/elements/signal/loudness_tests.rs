//! The loudness layer's tests, over the signal element that holds one.

use crate::host::graphics::signal::loudness::*;
use crate::host::guidef::GuiNode;
use crate::host::widget::Widget;
use crate::host::widget::element::Element;
use crate::viewport::View;
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::paint::Mesh;
use clausters_gui_draw::rect::Rect;
use clausters_gui_draw::theme::Theme;

/// A **stereo** take of `seconds` at `db` dBFS per channel, interleaved --
/// the EBU test tone, whose peak level in dBFS is its loudness in LUFS
/// (a mono one reads 3 dB under, which is the calibration and not an
/// error).
fn tone(seconds: f64, db: f64, rate: f64) -> Vec<f32> {
    let n = (seconds * rate) as usize;
    let amp = 10f64.powf(db / 20.0);
    (0..n)
        .flat_map(|i| {
            let v = (amp * (core::f64::consts::TAU * 1000.0 * i as f64 / rate).sin()) as f32;
            [v, v]
        })
        .collect()
}

fn element(json: &str) -> crate::host::elements::signal::SignalElement {
    let w = Widget::from_node(1, &GuiNode::parse(json.as_bytes()).unwrap(), &[]).unwrap();
    w.signal().expect("a signal element").clone()
}

fn def(measure: &str, samples: &[f32], rate: f64) -> String {
    let data: Vec<String> = samples.iter().map(|v| format!("{v}")).collect();
    format!(
        r#"{{"id":1,"type":"signal","view":"trace","navigable":1,"measure":"{measure}",
            "channels":2,"sample_rate":{rate},"data":[{}]}}"#,
        data.join(",")
    )
}

/// **The layer is measured when it is asked for, and not before.** A view
/// that measures amplitude holds no profile at all -- a curve nobody draws
/// should not cost a pass over the take, nor keep its blocks.
#[test]
fn a_profile_is_measured_only_where_a_measure_asks_for_one() {
    let samples = tone(1.0, -20.0, 8000.0);
    let plain = element(&def("peak", &samples, 8000.0));
    assert!(plain.loudness.profile.is_none(), "nothing asked for one");
    let measured = element(&def("peak momentary", &samples, 8000.0));
    assert!(measured.loudness.profile.is_some(), "a measure did");
    // And it is dropped again when the measure goes, live.
    let mut off = measured.clone();
    assert!(off.set("measure", &serde_json::json!("peak")));
    assert!(off.loudness.profile.is_none(), "and dropped when it goes");
}

/// **A loudness layer needs the source's rate**, since its windows are
/// counted in samples: a view that states none draws no curve rather than
/// a curve of the wrong length.
#[test]
fn a_take_with_no_rate_measures_nothing() {
    let samples = tone(1.0, -20.0, 8000.0);
    let e = element(&def("momentary", &samples, 0.0));
    assert!(e.loudness.profile.is_none());
}

/// The numbers name the span they measured, and the span is the selection
/// where there is one -- which is what an editor's statistics window does,
/// and what makes the figures answer the question a reader asked.
#[test]
fn the_read_out_measures_the_selection_where_there_is_one() {
    let rate = 8000.0;
    let mut samples = tone(4.0, -30.0, rate);
    samples.extend(tone(4.0, -14.0, rate));
    let frames = (samples.len() / 2) as u64;
    let mut e = element(&def("momentary", &samples, rate));
    let whole = e.loudness.summary.expect("the take is measured").loudness;
    assert!(
        (whole.integrated - -14.0).abs() < 1.5,
        "the take is dominated by its loud half: {whole:?}"
    );
    // The quiet half, selected.
    assert!(e.set("sel_start", &serde_json::json!(0.0)));
    assert!(e.set("sel_len", &serde_json::json!(4.0 * rate)));
    let selected = e.loudness.summary.expect("a selection is measured");
    assert_eq!(selected.span, (0, (4.0 * rate) as u64));
    assert_eq!(frames, (8.0 * rate) as u64, "the take is both halves");
    assert!(
        (selected.loudness.integrated - -30.0).abs() < 0.5,
        "the quiet half reads its own loudness: {:?}",
        selected.loudness
    );
}

/// **The curve is drawn, and on its own scale.** The proof it is not the
/// picture's axis: the same take at two targets draws the curve at two
/// heights, because a scale is a scale and not a normalization.
#[test]
fn the_curve_is_drawn_on_the_scale_the_layer_states() {
    let rate = 8000.0;
    let samples = tone(4.0, -20.0, rate);
    let rect = Rect::new(0.0, 0.0, 200.0, 100.0);
    let height = |target: f64| {
        let mut e = element(&def("momentary", &samples, rate));
        assert!(e.set("loudness_target", &serde_json::json!(target)));
        let (m, theme) = (Metrics::default(), Theme::default());
        let mut mesh = Mesh::default();
        let mut d = Draw::new(&mut mesh, &m, &theme);
        draw(
            &mut d,
            rect,
            &View::full(samples.len()),
            &LoudnessParams {
                layer: &e.loudness.frame(),
                layers: &e.layers,
                selection: false,
                y: (0.0, 1.0),
            },
        );
        let ys: Vec<f32> = mesh.positions().map(|(_, y)| y).collect();
        assert!(!ys.is_empty(), "something was drawn");
        ys.iter().copied().fold(f32::INFINITY, f32::min)
    };
    let (low, high) = (height(-23.0), height(-40.0));
    assert!(
        high < low,
        "a target further under the signal draws it higher: {high} against {low}"
    );
}

/// A layer with nothing measured draws its guides and no curve -- the
/// picture says "this is the scale", not "the loudness is zero".
#[test]
fn a_layer_with_no_profile_draws_no_curve() {
    let (m, theme) = (Metrics::default(), Theme::default());
    let mut mesh = Mesh::default();
    let mut d = Draw::new(&mut mesh, &m, &theme);
    let layer = crate::host::elements::signal::LoudnessLayer::default();
    draw(
        &mut d,
        Rect::new(0.0, 0.0, 200.0, 100.0),
        &View::full(1000),
        &LoudnessParams {
            layer: &layer.frame(),
            layers: &crate::host::graphics::signal::layers::Stack::parse(&serde_json::json!(
                "momentary"
            ))
            .unwrap(),
            selection: false,
            y: (0.0, 1.0),
        },
    );
    // The target line and nothing else: one quad, which is two triangles.
    assert_eq!(mesh.vertex_count(), 6, "the guide, and no curve");
}
