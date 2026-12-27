//! `slider` -- a value in a groove, dragged where you point.
//!
//! The **absolute** drag, and the leaf the family was designed against: the
//! press jumps the value to where it landed and holds the groove, and every
//! motion after it is the same question asked again; a press on the handle
//! holds it where it was taken, and moves nothing. The groove is the one the
//! renderer drew (`controls::slider_track`), snapshotted at the press, which is
//! the state the gesture machine used to hold because the widget could not.

use serde_json::{Map, Value};

use clausters_core::wire::osc::OscType;

use crate::host::clipboard::Clip;
use crate::host::graphics::controls;
use crate::host::graphics::controls::{slider_across, slider_thick};
use crate::host::pointer::Pointer;
use crate::host::ruler::{Ruler, Scale, Shared};
use crate::host::widget::element::{
    Claim, Control, ControlPart, Ctx, Element, Events, HitArea, Input, Key, KeyInput, Needs, Verb,
};
use crate::host::widget::size::Natural;
use crate::host::widget::{Range, RulerDir, Warp, parse};
use clausters_editing::verbs::{ActionState, ActionTarget, Verb as ActionVerb};
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;

use super::control::{self, Track};
use super::meter::side_of;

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
    /// The `ruler` prop: the way the scale beside the groove faces it, and
    /// `None` for none, the default.
    ruler: Option<RulerDir>,
    drag: Track,
    turned: control::Turned,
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
        ruler: props.get("ruler").and_then(|v| side_of(v, None)),
        drag: Track::default(),
        turned: control::Turned::default(),
    }
}

impl Slider {
    /// **The scale beside the groove**, along the axis the slider turns on: a
    /// fader's levels, or the plain value of a linear range. A travel that is
    /// neither has no scale here.
    fn scale(&self) -> Option<Ruler<'static>> {
        let dir = match (self.ruler?, self.vertical) {
            (dir @ (RulerDir::Left | RulerDir::Right), true) => dir,
            (dir @ (RulerDir::Up | RulerDir::Down), false) => dir,
            _ => return None,
        };
        let r = &self.range;
        // a bent travel or one by ratios has no scale of its own
        if r.law() == Warp::Ratios || (r.law() == Warp::Curve && r.curve != 0.0) {
            return None;
        }
        let scale = Scale::of_law(r.warp, r.min, r.max);
        Some(Ruler::new(scale, dir))
    }

    /// How much of the cell the scale takes across the groove.
    fn scale_across(&self, m: &Metrics) -> f32 {
        self.scale().map_or(0.0, |ruler| ruler.thickness(m))
    }

    /// **How wide a vertical slider is**: its grip, or its read-out where
    /// that is wider -- the widest of its ends and of a value with two
    /// decimals inside them, which is how a value between them is written.
    fn across(&self, m: &Metrics, scale: f32) -> f32 {
        let grip = if self.is_fader() {
            controls::fader_across(m)
        } else {
            slider_across(m)
        };
        if !self.readout {
            return grip;
        }
        let size = self.range.text_size.at(m, scale);
        let inside = clausters_gui_draw::font::width(&format!("{:.2}", self.range.max), size).max(
            clausters_gui_draw::font::width(&format!("{:.2}", self.range.min), size),
        ) + 3.0 * m.pad;
        grip.max(controls::readout_w(&self.range, size, m))
            .max(inside)
    }

    /// The groove, not the whole body: the grab has to agree with what the
    /// renderer drew, at the placement's own size table.
    fn track(&self, input: &Input) -> Rect {
        self.placed(input.rect, input.scale, input.metrics).0
    }

    /// Where the groove goes in the cell `rect`, and the strip of its scale
    /// beside it where it has one.
    fn placed(&self, rect: Rect, scale: f32, m: &Metrics) -> (Rect, Option<Rect>) {
        let mut track = controls::slider_track(
            rect,
            self.range.label.is_some(),
            self.readout,
            self.range.text_size.at(m, scale),
            m,
        );
        let strip = self
            .scale()
            .map(|ruler| ruler.reserve(&mut track, ruler.thickness(m)));
        // a cap stands whole at either end of its travel
        if self.is_fader() {
            let over = (m.cap_h * 0.5).min(track.h * 0.5);
            track.y += over;
            track.h -= 2.0 * over;
        }
        (track, strip)
    }

    /// Whether it is drawn with a cap ([`controls::is_fader`]).
    fn is_fader(&self) -> bool {
        controls::is_fader(&self.range, self.vertical)
    }

    /// How long what a hand takes is along the groove.
    fn handle(&self, m: &Metrics) -> f32 {
        if self.is_fader() {
            m.cap_h
        } else {
            m.handle_thick
        }
    }
}

impl Slider {
    /// **The whole control**, in whichever pass draws it (`draw`, `draw_live`).
    fn paint(&self, d: &mut Draw, ctx: &Ctx) {
        let (track, strip) = self.placed(ctx.rect, ctx.scale, d.m);
        if let (Some(ruler), Some(strip)) = (self.scale(), strip) {
            ruler.draw(d, strip, track, (0.0, 1.0), Shared::default());
        }
        controls::slider(
            d,
            &self.range,
            ctx.rect,
            track,
            self.vertical,
            self.readout,
            self.ruler.is_none(),
            self.range.text_size.at(ctx.metrics, ctx.scale),
            control::touch(ctx, self.drag.holds()),
        );
    }
}

impl Element for Slider {
    /// The control under the pointer says its name and value.
    fn held(&self) -> Option<(Option<&str>, crate::host::widget::Held<'_>)> {
        Some((self.range.label.as_deref(), control::held(&self.range)))
    }

    fn kept(&self) -> &'static [&'static str] {
        &["value"]
    }

    fn value_prop(&self) -> Option<&'static str> {
        Some("value")
    }

    fn control(&self) -> Option<Control> {
        Some(control::control(&self.range))
    }

    fn drive(&mut self, _part: Option<&ControlPart>, bus: Option<i32>) {
        self.range.reads = bus;
    }

    /// A drag under way goes on over a window defined again.
    fn carry_view(&mut self, from: &dyn Element) {
        if let Some(was) = from.as_any().and_then(|a| a.downcast_ref::<Slider>()) {
            self.drag = was.drag.clone();
        }
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn set(&mut self, key: &str, v: &Value) -> bool {
        match key {
            "vertical" => parse::truthy(v).map(|b| self.vertical = b).is_some(),
            "readout" => parse::truthy(v).map(|b| self.readout = b).is_some(),
            "ruler" => {
                self.ruler = side_of(v, None);
                true
            }
            _ => control::set(&mut self.range, key, v),
        }
    }

    fn set_whole(&mut self) -> bool {
        control::settle(&mut self.range)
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
            (Some(self.across(m, scale) + self.scale_across(m)), None)
        } else {
            (
                None,
                Some(slider_thick(&self.range, self.readout, m, scale) + self.scale_across(m)),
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
        let size = self.range.text_size.at(m, scale);
        let along = controls::slider_travel(m).max(controls::readout_w(&self.range, size, m))
            + m.handle_grip.max(m.handle_thick);
        if self.vertical {
            let strip = controls::label_give(&self.range, m, scale)
                + if self.readout {
                    controls::readout_h(size, m)
                } else {
                    0.0
                };
            (
                Some(self.across(m, scale) + self.scale_across(m)),
                Some(along + strip),
            )
        } else {
            (
                Some(along),
                Some(
                    slider_thick(&self.range, self.readout, m, scale) + self.scale_across(m)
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
            self.is_fader(),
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
        let handle = self.handle(input.metrics);
        self.drag
            .press(&mut self.range, track, self.vertical, handle, at)
    }

    fn drag(&mut self, at: (f64, f64), _input: &Input) -> Events {
        self.drag.drag(&mut self.range, at)
    }

    fn release(&mut self, _at: (f64, f64), _inside: bool, _input: &Input) -> Events {
        self.drag.release();
        Events::none()
    }

    fn needs(&self) -> Needs {
        control::needs(&self.range)
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn turns(&self) -> bool {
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
        control::wheel(&mut self.range, &mut self.turned, delta.1, input.mods)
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

    /// **A press on the handle moves nothing**, on either axis: it is held
    /// where it was taken, and a drag moves the value as far as the hand.
    #[test]
    fn a_press_on_the_handle_keeps_the_value() {
        let m = Metrics::default();
        for (vertical, w, h) in [(0, 200.0, 40.0), (1, 40.0, 200.0)] {
            let rect = clausters_gui_draw::rect::Rect::new(0.0, 0.0, w, h);
            let mut s = from_props(&props(&format!(
                r#"{{"value":0.5,"vertical":{vertical},"readout":0}}"#
            )));
            let groove = s.track(&input(&m, rect));
            let off = f64::from(m.handle_thick * 0.5 - 1.0);
            let at = |along: f64| match vertical {
                0 => (f64::from(groove.x + groove.w * 0.5) + along, 20.0),
                _ => (20.0, f64::from(groove.y + groove.h * 0.5) - along),
            };
            let claim = s.press(at(off), &input(&m, rect));
            assert_eq!(claim, Claim::value(OscType::Float(0.5)));
            let length = f64::from(if vertical == 0 { groove.w } else { groove.h });
            s.drag(at(off + length * 0.25), &input(&m, rect));
            assert!((s.range.value - 0.75).abs() < 1e-3, "{}", s.range.value);
        }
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
        let shown = clausters_gui_draw::font::width("1.00", s.range.text_size.declared());
        assert!(w.unwrap() >= shown.max(slider_across(&m)), "{w:?}");
        assert_eq!(h, None);
        // and as its grip alone with none
        let bare = from_props(&props(r#"{"vertical":1,"readout":0}"#));
        assert_eq!(bare.natural(&m, 1.0), (Some(slider_across(&m)), None));
    }

    /// **A slider a bus drives** asks for it and draws on its live layer, and
    /// takes no wheel: one view of a parameter something else drives. What it
    /// shows meanwhile is the host's to say (`host::parameters`).
    #[test]
    fn a_slider_a_bus_drives_reads_it_and_takes_no_wheel() {
        let m = Metrics::default();
        let rect = clausters_gui_draw::rect::Rect::new(0.0, 0.0, 200.0, 40.0);
        let mut s = from_props(&props(r#"{"value": 0.2}"#));
        s.drive(None, Some(30));
        assert_eq!(s.needs().buses, vec![30], "it asks for its bus");
        s.press((20.0, 20.0), &input(&m, rect));
        s.release((20.0, 20.0), true, &input(&m, rect));
        assert_eq!(s.wheel((20.0, 20.0), (0.0, 1.0), &input(&m, rect)), None);

        s.drive(None, None);
        assert!(s.needs().buses.is_empty());
        assert!(
            s.wheel((20.0, 20.0), (0.0, 1.0), &input(&m, rect))
                .is_some()
        );
    }

    /// **A fader's press lands on its law, and its scale takes room beside
    /// the groove**: the marks stand where a press gives their level.
    #[test]
    fn a_fader_rules_its_levels_beside_the_groove() {
        let m = Metrics::default();
        let plain = r#"{"min":0,"max":1.9952623,"warp":"fader","vertical":1,"readout":0}"#;
        let ruled = plain.replace("}", r#","ruler":"left"}"#);
        let (bare, mut s) = (from_props(&props(plain)), from_props(&props(&ruled)));
        let wide = |s: &Slider| s.natural(&m, 1.0).0.unwrap();
        assert_eq!(wide(&s), wide(&bare) + m.ruler_w);
        let rect = Rect::new(0.0, 0.0, wide(&s), 200.0);
        let input = input(&m, rect);
        let track = s.track(&input);
        assert_eq!(track.x, bare.track(&input).x + m.ruler_w);
        let ticks = s.scale().unwrap().ticks((0.0, 1.0), f64::from(track.h), &m);
        let labels: Vec<&str> = ticks.iter().filter_map(|t| t.label.as_deref()).collect();
        assert_eq!((labels[0], *labels.last().unwrap()), ("-INF", "6"));
        assert!(labels.contains(&"0") && labels.contains(&"-10"));
        for tick in &ticks {
            let y = f64::from(track.y + track.h) - tick.frac * f64::from(track.h);
            s.press((f64::from(track.x + track.w * 0.5), y), &input);
            let read = controls::decibels(s.range.value);
            let label = tick.label.as_deref().unwrap();
            let same = read == label || read == format!("{label}.0");
            assert!(same, "{label} gives {read}");
        }
        assert!(matches!(
            s.held(),
            Some((_, crate::host::widget::Held::Level(_)))
        ));
    }

    /// A plain slider rules its values, and one by ratios has no scale.
    #[test]
    fn a_plain_slider_rules_its_values() {
        let of = |json: &str| from_props(&props(json)).scale().is_some();
        assert!(of(r#"{"ruler":"bottom"}"#));
        assert!(!of(r#"{"ruler":"left"}"#), "the side is the other axis'");
        assert!(!of("{}"));
        assert!(!of(
            r#"{"ruler":"bottom","min":20,"max":2000,"warp":"exp"}"#
        ));
    }

    /// **A fader's cap is whole at either end of its travel**, a press on it
    /// moves nothing, and none of it wears the accent.
    #[test]
    fn a_fader_has_a_neutral_cap() {
        let m = Metrics::default();
        let rect = clausters_gui_draw::rect::Rect::new(0.0, 0.0, 24.0, 200.0);
        let mut s = from_props(&props(
            r#"{"warp":"fader","min":0,"max":2,"value":1,"vertical":1,"readout":0}"#,
        ));
        assert!(s.is_fader());
        let track = s.track(&input(&m, rect));
        assert!(track.y >= m.cap_h * 0.5 && track.y + track.h <= 200.0 - m.cap_h * 0.5);
        let cap = f64::from(track.y + track.h * (1.0 - s.range.fraction()));
        s.press((12.0, cap + 3.0), &input(&m, rect));
        assert_eq!(s.range.value, 1.0);

        let theme = clausters_gui_draw::theme::Theme::default();
        let mut mesh = clausters_gui_draw::paint::Mesh::default();
        let mut d = Draw::new(&mut mesh, &m, &theme);
        controls::fader(&mut d, &s.range, track, true, Default::default());
        let worn = |color| mesh.colors_by_y().any(|(_, c)| c == color);
        assert!(worn(theme.cap) && worn(theme.cap_line));
        assert!(!worn(theme.accent) && !worn(theme.accent_dim));
    }
}
