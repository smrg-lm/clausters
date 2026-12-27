//! `knob` -- a value turned by how far you drag, not by where you point.
//!
//! The drag **measured from the press**: a knob has no groove on screen to
//! point at, so what turns it is how far the cursor has travelled since it went
//! down -- against the value the press found, never against the value as it
//! stands. That is what keeps it in phase with the hand without capturing the
//! pointer: leave the disc, cross the whole window, come back, and the value is
//! what the cursor's distance says it is. A per-step delta would not be, which
//! is the same defect a curve's bend had, and the same fix. The math itself is
//! [`super::control::Dial`]'s, shared with `number`.

use serde_json::{Map, Value};

use clausters_core::wire::osc::OscType;

use crate::host::clipboard::Clip;
use crate::host::graphics::controls;
use crate::host::graphics::controls::knob_h;
use crate::host::pointer::Pointer;
use crate::host::widget::element::{
    Claim, Control, ControlPart, Ctx, Element, Events, HitArea, Input, Key, KeyInput, Needs,
    PointTip, Verb,
};
use crate::host::widget::size::{Natural, body_inset};
use crate::host::widget::{Range, parse};
use clausters_editing::verbs::{ActionState, ActionTarget, Verb as ActionVerb};
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;

use super::control::{self, Dial, Turned};

/// **How large a knob is** (the `size` prop): the default is the control of a
/// panel, its caption over its disc and its number under it, and the others
/// are a **dial in a line of control**, as wide as their disc and drawn in the
/// neutral roles of a fader's cap, with no caption: their name is their tip's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Size {
    #[default]
    Default,
    Sm,
    Xs,
}

impl Size {
    fn parse(v: &Value) -> Option<Size> {
        Some(match v.as_str()? {
            "default" => Size::Default,
            "sm" => Size::Sm,
            "xs" => Size::Xs,
            _ => return None,
        })
    }

    /// The disc of a dial in a line; `None` for the knob of a panel.
    fn disc(self, m: &Metrics) -> Option<f32> {
        match self {
            Size::Default => None,
            Size::Sm => Some(m.dial_d),
            Size::Xs => Some(m.dial_sm_d),
        }
    }
}

/// A continuous value over `min`..`max`, turned by a vertical drag.
#[derive(Debug, Clone)]
pub struct Knob {
    pub range: Range,
    size: Size,
    /// The `readout` prop: whether the number is drawn, under a panel's knob
    /// or beside a dial.
    readout: bool,
    drag: Dial,
    turned: Turned,
}

pub(super) fn build(
    props: &Map<String, Value>,
    _blobs: &[Vec<u8>],
) -> Result<Box<dyn Element>, String> {
    Ok(Box::new(from_props(props)))
}

fn from_props(props: &Map<String, Value>) -> Knob {
    Knob {
        range: Range::parse(props),
        size: props.get("size").and_then(Size::parse).unwrap_or_default(),
        readout: props.get("readout").and_then(parse::truthy).unwrap_or(true),
        drag: Dial::default(),
        turned: Turned::default(),
    }
}

/// A dial in its line: the disc's centre and radius, and the cell its number
/// is written in where it has one.
struct InLine {
    disc: (f32, f32, f32),
    figure: Option<Rect>,
}

impl Knob {
    /// How wide a dial's number is given: its widest reading.
    fn figure_w(&self, size: f32) -> f32 {
        controls::widest_reading(&self.range, size).ceil()
    }

    /// How wide a dial `disc` across is, with its number beside it.
    fn line_w(&self, disc: f32, size: f32, m: &Metrics) -> f32 {
        if self.readout {
            disc + 2.0 * m.pad + self.figure_w(size)
        } else {
            disc
        }
    }

    /// **Where a dial in a line is drawn** in `rect`: the disc and its number
    /// together in the middle of the cell.
    fn in_line(&self, rect: Rect, scale: f32, m: &Metrics) -> Option<InLine> {
        let disc = self.size.disc(m)?.min(rect.w).min(rect.h);
        let size = self.range.text_size.at(m, scale);
        let whole = self.line_w(disc, size, m).min(rect.w);
        let x = rect.x + (rect.w - whole) * 0.5;
        let r = disc * 0.5;
        let after = disc + 2.0 * m.pad;
        Some(InLine {
            disc: (x + r, rect.y + rect.h * 0.5, r),
            figure: (self.readout && whole > after)
                .then(|| Rect::new(x + after, rect.y, whole - after, rect.h)),
        })
    }

    /// **The whole control**, in whichever pass draws it (`draw`, `draw_live`).
    fn paint(&self, d: &mut Draw, ctx: &Ctx) {
        let size = self.range.text_size.at(ctx.metrics, ctx.scale);
        let touch = control::touch(ctx, self.drag.holds());
        if let Some(line) = self.in_line(ctx.rect, ctx.scale, d.m) {
            let (cx, cy, r) = line.disc;
            controls::knob_dial(d, cx, cy, r, self.range.fraction(), true, touch);
            if let Some(cell) = line.figure {
                controls::value_beside(d, &self.range, cell, size);
            }
            return;
        }
        controls::knob(d, &self.range, ctx.rect, size, touch);
    }
}

impl Element for Knob {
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
        if let Some(was) = from.as_any().and_then(|a| a.downcast_ref::<Knob>()) {
            self.drag = was.drag.clone();
        }
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn set(&mut self, key: &str, v: &Value) -> bool {
        match key {
            "size" => Size::parse(v).map(|size| self.size = size).is_some(),
            "readout" => parse::truthy(v).map(|on| self.readout = on).is_some(),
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

    /// A knob knows its height, not its width: the disc sizes itself to the
    /// shorter side of its body and centres there, so extra width is slack it
    /// absorbs while extra height would stack it under dead space. Elastic
    /// across, so a row of knobs still spreads.
    fn natural(&self, m: &Metrics, scale: f32) -> Natural {
        match self.size.disc(m) {
            Some(disc) => (
                Some(self.line_w(disc, self.range.text_size.at(m, scale), m)),
                Some(m.control_h),
            ),
            None => (None, Some(knob_h(&self.range, m, scale))),
        }
    }

    /// A dial with no number drawn says it in its tip, after its name.
    fn tip_at(&self, _at: (f64, f64), input: &Input) -> Option<PointTip> {
        let name = self.range.label.as_deref().filter(|_| !self.readout)?;
        Some(PointTip {
            text: format!("{name}: {}", controls::reading(&self.range)),
            anchor: input.rect,
        })
    }

    /// Squeezed, a knob gives up its **label strip** and keeps disc and
    /// read-out: a knob with no caption is terser, a knob with no number is a
    /// control you cannot read, and a disc cut into is a control you cannot
    /// aim. Unlabelled it has nothing to give and floors where it stands.
    ///
    /// Across, it keeps the wider of its disc and its read-out: the disc
    /// sizes itself to its body, so a body narrower than the disc it keeps
    /// in height would shrink the one part a hand aims at.
    fn floor(&self, m: &Metrics, scale: f32) -> Natural {
        let size = self.range.text_size.at(m, scale);
        if let Some(disc) = self.size.disc(m) {
            return (Some(disc), Some(disc));
        }
        (
            Some(
                (controls::knob_disc_d(&self.range, m) + body_inset(m)).max(controls::readout_w(
                    &self.range,
                    size,
                    m,
                )),
            ),
            Some(knob_h(&self.range, m, scale) - controls::label_give(&self.range, m, scale)),
        )
    }

    /// Asked to be fitted, it has a width after all, and it is the width of the
    /// **whole** control: a knob is a label strip over a disc over a read-out,
    /// all three drawn by one element into one cell, so fitting it to the disc
    /// alone would ellipsize the name and clip the number -- parts of the widget
    /// being cut to fit the widget. The three terms, and the widest wins.
    ///
    /// That the natural size says `None` here is not a contradiction: elastic
    /// is the right answer to "how much of the row do you want" -- a row of
    /// knobs spreads -- and the wrong one to "how big are you".
    fn hug(&self, m: &Metrics, scale: f32) -> Natural {
        if self.size != Size::Default {
            return self.natural(m, scale);
        }
        let size = self.range.text_size.at(m, scale);
        let label = self
            .range
            .label
            .as_deref()
            .map_or(0.0, |t| controls::caption_w(t, size, m));
        let w = (controls::knob_disc_d(&self.range, m) + body_inset(m))
            .max(label)
            .max(controls::readout_w(&self.range, size, m));
        (Some(w), Some(knob_h(&self.range, m, scale)))
    }

    fn value(&self) -> Option<OscType> {
        control::value(&self.range)
    }

    fn info(&self) -> Vec<(String, Value)> {
        control::info(&self.range)
    }

    /// **The dial is a disc, and only the disc turns.** A knob's cell is a
    /// label strip over the disc over a read-out, so its rectangle is taller
    /// than what is drawn round in it and wider whenever the row spread it: a
    /// press on the name, on the number, or on the paper in a corner was
    /// grabbing the value and turning it. The disc is read off the same
    /// `knob_disc` the drawing places it with, so the two cannot disagree.
    fn hit_area(&self, input: &Input) -> HitArea {
        let size = self.range.text_size.at(input.metrics, input.scale);
        if let Some(line) = self.in_line(input.rect, input.scale, input.metrics) {
            let (cx, cy, r) = line.disc;
            return HitArea::Disc { cx, cy, r };
        }
        let body = controls::knob_body(&self.range, input.rect, size, input.metrics);
        let (cx, cy, r) = controls::knob_disc(body, size, input.metrics);
        HitArea::Disc { cx, cy, r }
    }

    /// The value is dragged up and down.
    fn pointer(&self, _at: (f64, f64), _input: &Input) -> Option<Pointer> {
        Some(Pointer::NsResize)
    }

    fn press(&mut self, at: (f64, f64), input: &Input) -> Claim {
        if let Some(reset) = control::reset(&mut self.range, input) {
            return reset;
        }
        let size = self.range.text_size.at(input.metrics, input.scale);
        let body_h = controls::knob_body(&self.range, input.rect, size, input.metrics).h;
        self.drag.press(&self.range, body_h, at)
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
    use crate::host::widget::element::{Mods, Take};

    fn props(json: &str) -> Map<String, Value> {
        serde_json::from_str(json).unwrap()
    }

    fn input<'a>(m: &'a Metrics) -> Input<'a> {
        Input {
            metrics: m,
            indent: 0.0,
            rect: Rect::new(0.0, 0.0, 60.0, 80.0),
            scale: 1.0,
            mods: Mods::default(),
            viewport: (400.0, 300.0),
            clicks: 1,
            time: None,
            header: None,
        }
    }

    /// The press takes the drag and reports nothing: turning has not started
    /// yet, and a knob that emitted on every click would send a value nobody
    /// changed. It asks for no pointer capture -- the travel since the press is
    /// the gesture, and it is measured the same way on either front.
    #[test]
    fn the_press_takes_the_drag_and_reports_nothing() {
        let m = Metrics::default();
        let mut k = from_props(&props(r#"{"value":0.5}"#));
        match k.press((30.0, 40.0), &input(&m)) {
            Claim::Take(Take { events, .. }) => {
                assert!(events.is_empty(), "and reports nothing yet")
            }
            other => panic!("expected a take, got {other:?}"),
        }
        assert_eq!(k.range.value, 0.5, "and moves nothing");
    }

    /// **A double click puts the knob back at its default**, reported as the
    /// value it now holds; with no default it is the press it always was, and
    /// `/gui_set default` names one later.
    #[test]
    fn a_double_click_puts_it_back_at_its_default() {
        let m = Metrics::default();
        let twice = Input {
            clicks: 2,
            ..input(&m)
        };
        let mut k = from_props(&props(r#"{"value":0.2,"min":-1,"max":1,"default":0}"#));
        match k.press((30.0, 40.0), &twice) {
            Claim::Take(Take { events, .. }) => assert!(!events.is_empty(), "reported"),
            other => panic!("expected a take, got {other:?}"),
        }
        assert_eq!(k.range.value, 0.0, "the centre");

        let mut k = from_props(&props(r#"{"value":0.2}"#));
        k.press((30.0, 40.0), &twice);
        assert_eq!(k.range.value, 0.2, "no default: a press");
        assert!(control::set(&mut k.range, "default", &Value::from(1.0)));
        k.press((30.0, 40.0), &twice);
        assert_eq!(k.range.value, 1.0, "set later");
    }

    /// Dragging up raises the value and dragging down lowers it, and what the
    /// value is depends only on **where the cursor is**, not on the path it
    /// took: the same position twice is the same value twice.
    #[test]
    fn a_position_has_one_answer_however_it_was_reached() {
        let m = Metrics::default();
        let straight = {
            let mut k = from_props(&props(r#"{"value":0.5}"#));
            k.press((30.0, 40.0), &input(&m));
            k.drag((30.0, 20.0), &input(&m));
            k.range.value
        };
        let wandering = {
            let mut k = from_props(&props(r#"{"value":0.5}"#));
            k.press((30.0, 40.0), &input(&m));
            k.drag((30.0, 30.0), &input(&m));
            k.drag((900.0, 500.0), &input(&m)); // off the disc, off the window
            k.drag((30.0, 20.0), &input(&m));
            k.range.value
        };
        assert!(straight > 0.5, "up is more: {straight}");
        assert_eq!(straight, wandering, "the hand's route is not the gesture");
    }

    /// Pinned at an end, the motion spent past it is **kept**: the anchor does
    /// not move, so coming back down is exactly as far as it says. It is the
    /// same rule the bend follows, and the reason a drag that left the widget
    /// does not come back out of phase.
    #[test]
    fn a_pinned_knob_comes_back_where_the_cursor_says() {
        let m = Metrics::default();
        let mut k = from_props(&props(r#"{"value":1.0}"#));
        k.press((30.0, 40.0), &input(&m));
        k.drag((30.0, -460.0), &input(&m)); // far past the top
        assert_eq!(k.range.value, 1.0);
        k.drag((30.0, 40.0), &input(&m)); // back where it started
        assert_eq!(
            k.range.value, 1.0,
            "the press's own value, not a wound-up one"
        );
        k.drag((30.0, 60.0), &input(&m));
        assert!(k.range.value < 1.0, "below the press is below the value");
    }

    /// Nothing turns without a press behind it, and the release drops the
    /// anchor.
    #[test]
    fn a_drag_without_a_press_turns_nothing() {
        let m = Metrics::default();
        let mut k = from_props(&props(r#"{"value":0.5}"#));
        assert!(k.drag((30.0, 20.0), &input(&m)).is_empty());
        assert_eq!(k.range.value, 0.5);
        k.press((30.0, 40.0), &input(&m));
        k.release((30.0, 40.0), true, &input(&m));
        assert!(k.drag((30.0, 20.0), &input(&m)).is_empty());
    }

    /// **A dial of a line of control** is as wide as its disc and its number,
    /// takes a hand on its disc alone, and says its value in its tip where it
    /// draws none.
    #[test]
    fn a_small_knob_is_a_dial_in_a_line() {
        let m = Metrics::default();
        let build = |json: &str| from_props(&props(json));
        let read = build(r#"{"label":"Pan","min":-1,"max":1,"size":"sm"}"#);
        let (w, h) = read.natural(&m, 1.0);
        assert!(w.unwrap() > m.dial_d);
        assert_eq!(h, Some(m.control_h));
        let bare = build(r#"{"label":"To Reverb","size":"xs","readout":0,"value":0.5}"#);
        assert_eq!(bare.natural(&m, 1.0).0, Some(m.dial_sm_d));
        let rect = Rect::new(0.0, 0.0, m.dial_sm_d, m.control_h);
        let mut input = input(&m);
        input.rect = rect;
        let HitArea::Disc { r, .. } = bare.hit_area(&input) else {
            panic!("a disc is taken by its disc");
        };
        assert_eq!(r, m.dial_sm_d * 0.5);
        let tip = bare.tip_at((6.0, 9.0), &input).expect("its value");
        assert_eq!(tip.text, "To Reverb: 0.50");
        assert_eq!(read.tip_at((6.0, 9.0), &input), None, "written beside it");
    }
}
