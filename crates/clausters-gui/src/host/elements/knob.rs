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
use crate::host::widget::Range;
use crate::host::widget::element::{
    Claim, Control, ControlPart, Ctx, Element, Events, HitArea, Input, Key, KeyInput, Needs, Verb,
};
use crate::host::widget::size::{Natural, body_inset};
use clausters_editing::verbs::{ActionState, ActionTarget, Verb as ActionVerb};
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::metrics::Metrics;

use super::control::{self, Dial};

/// A continuous value over `min`..`max`, turned by a vertical drag.
#[derive(Debug, Clone)]
pub struct Knob {
    pub range: Range,
    drag: Dial,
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
        drag: Dial::default(),
    }
}

impl Knob {
    /// **The whole control**, in whichever pass draws it (`draw`, `draw_live`).
    fn paint(&self, d: &mut Draw, ctx: &Ctx) {
        controls::knob(
            d,
            &self.range,
            ctx.rect,
            self.range.text_size.at(ctx.metrics, ctx.scale),
            control::touch(ctx, self.drag.holds()),
        );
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
        control::set(&mut self.range, key, v)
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
        (None, Some(knob_h(&self.range, m, scale)))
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
    use crate::host::widget::element::{Mods, Take};
    use clausters_gui_draw::rect::Rect;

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
}
