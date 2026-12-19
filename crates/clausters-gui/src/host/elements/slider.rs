//! `slider` -- a value in a groove, dragged where you point.
//!
//! The **absolute** drag, and the leaf the family was designed against: the
//! press jumps the value to where it landed and holds the groove, and every
//! motion after it is the same question asked again. The groove is the one the
//! renderer drew (`controls::slider_track`), snapshotted at the press, which is
//! the state the gesture machine used to hold because the widget could not.

use serde_json::{Map, Value};

use clausters_core::wire::osc::OscType;

use crate::host::clipboard::Clip;
use crate::host::graphics::controls;
use crate::host::graphics::controls::{slider_across, slider_thick};
use crate::host::pointer::Pointer;
use crate::host::widget::element::{
    Claim, Ctx, Element, Events, HitArea, Input, Key, KeyInput, Live, Needs, Verb,
};
use crate::host::widget::size::Natural;
use crate::host::widget::{Range, parse};
use clausters_editing::verbs::{ActionState, ActionTarget, Verb as ActionVerb};
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::metrics::Metrics;

use super::control::{self, Track};

/// A continuous value over `min`..`max`, dragged along its groove -- across the
/// cell, or up it when `vertical`.
#[derive(Debug, Clone)]
pub struct Slider {
    pub range: Range,
    pub vertical: bool,
    /// The `readout` prop: whether the number is drawn under the groove (the
    /// default). Off gives its strip back -- for a slider whose value is read
    /// elsewhere, as a generic node editor shows it as the server's text.
    pub readout: bool,
    drag: Track,
}

pub(super) fn build(
    props: &Map<String, Value>,
    _blobs: &[Vec<u8>],
) -> Result<Box<dyn Element>, String> {
    Ok(Box::new(from_props(props)))
}

fn from_props(props: &Map<String, Value>) -> Slider {
    Slider {
        range: Range::parse(props),
        vertical: props
            .get("vertical")
            .and_then(parse::truthy)
            .unwrap_or(false),
        readout: props.get("readout").and_then(parse::truthy).unwrap_or(true),
        drag: Track::default(),
    }
}

impl Slider {
    /// **How wide a vertical slider is**: its grip, or its read-out where
    /// that is wider -- the widest of its ends and of a value with two
    /// decimals inside them, which is how a value between them is written.
    fn across(&self, m: &Metrics, scale: f32) -> f32 {
        let grip = slider_across(m);
        if !self.readout {
            return grip;
        }
        let size = self.range.text_size * scale;
        let inside = clausters_gui_draw::font::width(&format!("{:.2}", self.range.max), size).max(
            clausters_gui_draw::font::width(&format!("{:.2}", self.range.min), size),
        ) + 3.0 * m.pad;
        grip.max(controls::readout_w(&self.range, size, m))
            .max(inside)
    }

    /// The groove, not the whole body: the grab has to agree with what the
    /// renderer drew, at the placement's own size table.
    fn track(&self, input: &Input) -> clausters_gui_draw::rect::Rect {
        controls::slider_track(
            input.rect,
            self.range.label.is_some(),
            self.readout,
            self.range.text_size * input.scale,
            input.metrics,
        )
    }
}

impl Slider {
    /// **The whole control**, in whichever pass draws it (`draw`, `draw_live`).
    fn paint(&self, d: &mut Draw, ctx: &Ctx) {
        controls::slider(
            d,
            &self.range,
            ctx.rect,
            self.vertical,
            self.readout,
            self.range.text_size * ctx.scale,
        );
    }
}

impl Element for Slider {
    /// The control under the pointer says its name and value.
    fn held(&self) -> Option<(Option<&str>, crate::host::widget::Held<'_>)> {
        Some((
            self.range.label.as_deref(),
            crate::host::widget::Held::Number(f64::from(self.range.value)),
        ))
    }

    fn kept(&self) -> &'static [&'static str] {
        &["value"]
    }

    fn steps(&self) -> &'static [&'static str] {
        if self.drag.held() { &["value"] } else { &[] }
    }

    fn set(&mut self, key: &str, v: &Value) -> bool {
        match key {
            "vertical" => parse::truthy(v).map(|b| self.vertical = b).is_some(),
            "readout" => parse::truthy(v).map(|b| self.readout = b).is_some(),
            _ => control::set(&mut self.range, key, v),
        }
    }

    /// In the picture, unless it reads a bus ([`control::on_live_layer`]).
    fn draw(&self, d: &mut Draw, ctx: &Ctx) {
        if control::on_live_layer(self.range.reads.is_some(), false) {
            self.paint(d, ctx);
        }
    }

    /// On the live layer, while it reads a bus.
    fn draw_live(&self, d: &mut Draw, ctx: &Ctx) {
        if control::on_live_layer(self.range.reads.is_some(), true) {
            self.paint(d, ctx);
        }
    }

    /// A vertical slider is as wide as its grip, or as its read-out under
    /// it where that is wider: the number is the slider's to show whole,
    /// whatever width the column it stands in would have given it.
    fn natural(&self, m: &Metrics, scale: f32) -> Natural {
        if self.vertical {
            (Some(self.across(m, scale)), None)
        } else {
            (
                None,
                Some(slider_thick(&self.range, self.readout, m, scale)),
            )
        }
    }

    /// A horizontal slider gives up its **label strip** across the track and
    /// keeps the groove, the grip and the read-out under them -- the three that
    /// are the control. A vertical one is sized by its *grip* across the track
    /// and its label rides above the axis rather than across it, so there is
    /// nothing on that axis to give.
    ///
    /// Along its track it takes whatever it is given, but never less than
    /// its grip and a least travel (`controls::slider_travel`), nor than its
    /// read-out.
    fn floor(&self, m: &Metrics, scale: f32) -> Natural {
        let size = self.range.text_size * scale;
        let along = controls::slider_travel(m).max(controls::readout_w(&self.range, size, m))
            + m.handle_grip.max(m.handle_thick);
        if self.vertical {
            let strip = controls::label_give(&self.range, m, scale)
                + if self.readout {
                    controls::readout_h(size, m)
                } else {
                    0.0
                };
            (Some(self.across(m, scale)), Some(along + strip))
        } else {
            (
                Some(along),
                Some(
                    slider_thick(&self.range, self.readout, m, scale)
                        - controls::label_give(&self.range, m, scale),
                ),
            )
        }
    }

    fn value(&self) -> Option<OscType> {
        control::value(&self.range)
    }

    fn info(&self) -> Vec<(String, Value)> {
        control::info(&self.range)
    }

    /// **The groove is the control, not the cell.** A slider's track area is
    /// the whole cell minus its label and read-out, and the slider drawn in it
    /// is a thin groove with a short grip -- so a press anywhere in that area,
    /// several times thicker than the drawing, was jumping the value from
    /// blank space beside it.
    fn hit_area(&self, input: &Input) -> HitArea {
        HitArea::Rect(controls::slider_groove(
            self.track(input),
            self.vertical,
            input.metrics,
        ))
    }

    /// The arrow: the value is where the press lands, so there is a place
    /// on screen to point at.
    fn pointer(&self, _at: (f64, f64), _input: &Input) -> Option<Pointer> {
        Some(Pointer::Default)
    }

    fn press(&mut self, at: (f64, f64), input: &Input) -> Claim {
        if let Some(reset) = control::reset(&mut self.range, input) {
            return reset;
        }
        let track = self.track(input);
        self.drag.press(&mut self.range, track, self.vertical, at)
    }

    fn drag(&mut self, at: (f64, f64), _input: &Input) -> Events {
        self.drag.drag(&mut self.range, at)
    }

    fn release(&mut self, _at: (f64, f64), _inside: bool, _input: &Input) -> Events {
        self.drag.release();
        control::let_go(&self.range)
    }

    fn needs(&self) -> Needs {
        control::needs(&self.range)
    }

    fn tick(&mut self, live: &Live) -> bool {
        control::follow(&mut self.range, live, self.drag.held())
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn reports_focus(&self) -> bool {
        false
    }

    fn key(&mut self, key: &Key, input: &mut KeyInput) -> Option<Events> {
        control::key(&mut self.range, key, input.mods)
    }

    /// The wheel turns it, a notch a step, wherever the pointer is on it.
    fn wheel(&mut self, _at: (f64, f64), delta: (f64, f64), input: &Input) -> Option<Events> {
        control::wheel(&mut self.range, delta.1, input.mods)
    }

    /// Copy and paste of the value (`control::clip_verb`).
    fn action_state(
        &self,
        verb: &ActionVerb,
        target: ActionTarget,
        clipboard: &Clip,
    ) -> Option<ActionState> {
        control::clip_state(verb, target, clipboard)
    }

    fn verb(&mut self, verb: Verb, input: &mut KeyInput) -> Option<Events> {
        control::clip_verb(&mut self.range, verb, input)
    }

    fn clone_box(&self) -> Box<dyn Element> {
        Box::new(self.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::widget::element::HitArea;
    use crate::host::widget::element::Mods;

    fn props(json: &str) -> Map<String, Value> {
        serde_json::from_str(json).unwrap()
    }

    fn input<'a>(m: &'a Metrics, rect: clausters_gui_draw::rect::Rect) -> Input<'a> {
        Input {
            metrics: m,
            indent: 0.0,
            rect,
            scale: 1.0,
            mods: Mods::default(),
            viewport: (400.0, 300.0),
            clicks: 1,
            time: None,
            header: None,
        }
    }

    #[test]
    fn props_parse_and_default() {
        let s = from_props(&props(r#"{"min":-1,"max":1,"value":0.5,"vertical":1}"#));
        assert_eq!((s.range.min, s.range.max, s.range.value), (-1.0, 1.0, 0.5));
        assert!(s.vertical);

        let s = from_props(&props("{}"));
        assert_eq!((s.range.min, s.range.max, s.range.value), (0.0, 1.0, 0.0));
        assert!(!s.vertical);
    }

    /// The press *is* the first step of the drag -- a slider jumps to where you
    /// pointed -- and every motion after it asks the same question of the same
    /// groove, which the element holds because it is the element's.
    #[test]
    fn the_press_lands_the_value_and_the_drag_follows_it() {
        let m = Metrics::default();
        let rect = clausters_gui_draw::rect::Rect::new(0.0, 0.0, 200.0, 40.0);
        let mut s = from_props(&props("{}"));
        let claim = s.press((100.0, 20.0), &input(&m, rect));
        let mid = s.range.value;
        assert!(mid > 0.4 && mid < 0.6, "landed mid-groove: {mid}");
        assert_eq!(claim, Claim::value(OscType::Float(mid)));

        s.drag((0.0, 20.0), &input(&m, rect));
        assert_eq!(s.range.value, 0.0, "clamped at the low end");
        s.drag((10_000.0, 20.0), &input(&m, rect));
        assert_eq!(s.range.value, 1.0, "and at the high one");
    }

    /// **The shape it answers on is the groove, not the cell it was given.** A
    /// slider's track area is the whole cell minus its label and read-out --
    /// here 60 pixels tall for a groove a handle's grip thick -- so a press near
    /// the top of it used to jump the value from blank space several times the
    /// drawing's thickness away. The element states the band and the gesture
    /// machine filters against it, which is why this asks `hit_area` rather
    /// than `press`: by the time a press arrives, the point is on the element.
    #[test]
    fn the_hit_area_is_the_groove_and_not_the_cell() {
        let m = Metrics::default();
        let rect = clausters_gui_draw::rect::Rect::new(0.0, 0.0, 200.0, 60.0);
        let s = from_props(&props(r#"{"value":0.25}"#));
        let area = s.hit_area(&input(&m, rect));
        let HitArea::Rect(groove) = area else {
            panic!("a groove is a band: {area:?}");
        };
        assert!(
            groove.h < rect.h * 0.5,
            "the drawing is much thinner than the cell: {}",
            groove.h
        );
        // A hair under the cell's top edge: inside the element, off the band.
        assert!(!area.hit(100.0, 1.0, m.hit_slop));
        // The groove itself, and the slop around it.
        let y = (groove.y + groove.h * 0.5) as f64;
        assert!(area.hit(100.0, y, m.hit_slop));
        assert!(area.hit(100.0, (groove.y - m.hit_slop * 0.5) as f64, m.hit_slop));
    }

    /// A motion with no press behind it moves nothing: the groove is held only
    /// while the press is, and the release drops it.
    #[test]
    fn a_drag_without_a_press_moves_nothing() {
        let m = Metrics::default();
        let rect = clausters_gui_draw::rect::Rect::new(0.0, 0.0, 200.0, 40.0);
        let mut s = from_props(&props(r#"{"value":0.25}"#));
        assert!(s.drag((180.0, 20.0), &input(&m, rect)).is_empty());
        assert_eq!(s.range.value, 0.25);

        s.press((100.0, 20.0), &input(&m, rect));
        s.release((100.0, 20.0), true, &input(&m, rect));
        assert!(s.drag((180.0, 20.0), &input(&m, rect)).is_empty());
    }

    /// A vertical slider reads the same drag up its own axis, and declares its
    /// width instead of its thickness.
    #[test]
    fn a_vertical_slider_reads_the_other_axis() {
        let m = Metrics::default();
        let rect = clausters_gui_draw::rect::Rect::new(0.0, 0.0, 40.0, 200.0);
        let mut s = from_props(&props(r#"{"vertical":1}"#));
        s.press((20.0, 0.0), &input(&m, rect));
        assert_eq!(
            s.range.value, 1.0,
            "the top of a vertical groove is the max"
        );
        // as wide as its read-out under it, a value with two decimals whole
        let (w, h) = s.natural(&m, 1.0);
        let shown = clausters_gui_draw::font::width("1.00", s.range.text_size);
        assert!(w.unwrap() >= shown.max(slider_across(&m)), "{w:?}");
        assert_eq!(h, None);
        // and as its grip alone with none
        let bare = from_props(&props(r#"{"vertical":1,"readout":0}"#));
        assert_eq!(bare.natural(&m, 1.0), (Some(slider_across(&m)), None));
    }

    /// **A slider that reads a bus** stands where the bus is while no hand
    /// holds it, stands where the hand puts it while one does, says
    /// `"release"` as the hand lets go, and takes no wheel: one view of a
    /// parameter something else drives.
    #[test]
    fn a_slider_that_reads_a_bus_follows_it_and_says_when_it_is_let_go() {
        struct Bus;
        impl crate::host::seams::BusSource for Bus {
            fn control(&self, index: usize) -> f32 {
                if index == 30 { 0.75 } else { 0.0 }
            }
            fn level(&self, _bus: i32) -> f32 {
                0.0
            }
        }
        let histories = std::collections::HashMap::new();
        let live = Live {
            bus: Some(&Bus),
            sample_rate: 48_000.0,
            dt: 0.016,
            histories: &histories,
        };
        let m = Metrics::default();
        let rect = clausters_gui_draw::rect::Rect::new(0.0, 0.0, 200.0, 40.0);
        let mut s = from_props(&props(r#"{"value": 0.2, "reads": 30}"#));
        assert_eq!(s.needs().buses, vec![30], "it asks for its bus");
        assert!(s.tick(&live), "and moved to it");
        assert_eq!(s.range.value, 0.75);
        // **a value sent moves nothing**: an owner correcting every view
        // after an edit elsewhere sends the one the bus overrides
        assert!(s.set("value", &serde_json::json!(0.2)));
        assert_eq!(s.range.value, 0.75, "it stands where its bus is");
        assert!(!s.tick(&live));
        // until it reads no bus: `-1` names none, as `null` does
        let mut freed = from_props(&props(r#"{"value": 0.2, "reads": 30}"#));
        assert!(freed.set("reads", &serde_json::json!(-1)));
        assert!(freed.set("value", &serde_json::json!(0.4)));
        assert_eq!(freed.range.value, 0.4, "a value sent stands again");
        assert!(freed.needs().buses.is_empty());

        s.press((20.0, 20.0), &input(&m, rect));
        let hand = s.range.value;
        assert!(!s.tick(&live), "a held control is the hand's");
        assert_eq!(s.range.value, hand);
        let mut let_go = s.release((20.0, 20.0), true, &input(&m, rect));
        assert_eq!(
            let_go.take_interface(),
            vec![vec![OscType::String("release".into())]]
        );
        assert!(s.tick(&live), "and the bus's again");
        assert!(
            s.wheel((20.0, 20.0), (0.0, 1.0), &input(&m, rect))
                .is_none(),
            "no wheel: it has no let-go"
        );
        let plain = from_props(&props(r#"{"value": 0.2}"#));
        assert!(plain.needs().buses.is_empty());
    }
}
