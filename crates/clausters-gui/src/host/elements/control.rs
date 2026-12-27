//! What the three continuous controls share: the [`Range`] props and the two
//! ways a pointer moves one.
//!
//! `slider`, `knob` and `number` are one value over one range, differing in the
//! picture and in **how a drag reaches the value** -- which is exactly the split
//! the gesture seam makes an element's own business. Two of the three families
//! the trait was designed against are here, side by side, so the difference
//! between them is a few lines rather than two enum variants and two arms in
//! each phase:
//!
//! - **absolute** ([`Track`]) -- a position inside a rectangle *is* the value.
//!   The rectangle is snapshotted at the press, because the groove a drag is
//!   measured against may not move under it.
//! - **offset from the press** ([`Dial`]) -- how far the cursor has travelled
//!   *since the press*, against the value the press found. There is no groove
//!   on screen to point at, so the gesture is a distance rather than a
//!   position -- but it is measured from one fixed anchor, which is what a
//!   curve's bend already does, and for the same two reasons: a per-step delta
//!   drifts out of phase once the pointer leaves the element, and the clamp at
//!   an end eats the motion spent past it.
//!
//! The third family -- snapshotted, a press-time origin plus a container's axis
//! and a snap -- belongs to the leaves placed on a time axis and lands with
//! them.

use clausters_core::wire::osc::OscType;
use clausters_document::clipboard::Content;
use clausters_editing::verbs::{ActionState, ActionTarget, Verb as ActionVerb};
use serde_json::Value;

use crate::host::clipboard::Clip;
use crate::host::graphics::controls;
use crate::host::values::Warp;
use crate::host::widget::element::{
    Claim, Control, Ctx, Events, Held, Input, Key, KeyInput, Mods, Needs, Verb,
};
use crate::host::widget::{Range, parse};
use clausters_gui_draw::rect::Rect;
use clausters_gui_draw::theme::Touch;

/// Applies one `/gui_set` key to a control's range -- the props all three share.
pub(super) fn set(r: &mut Range, key: &str, v: &Value) -> bool {
    match key {
        "value" => parse::set_f(&mut r.value, v),
        "min" => parse::set_f(&mut r.min, v),
        "max" => parse::set_f(&mut r.max, v),
        "curve" => parse::set_f(&mut r.curve, v),
        "warp" => v.as_str().map(|s| r.warp = Warp::from_name(s)).is_some(),
        "step" => parse::set_f(&mut r.step, v),
        "default" => {
            r.default = v.as_f64().map(|d| d as f32);
            v.is_null() || r.default.is_some()
        }
        "suffix" => {
            r.suffix = crate::host::widget::suffix(Some(v));
            true
        }
        "label" => parse::set_label(&mut r.label, v),
        "text_size" => parse::set_size(&mut r.text_size, v),
        _ => false,
    }
}

/// **The value brought inside its range**, once every prop of a set is in: a
/// bound moved past it leaves it at the bound, as building it there does.
/// Whether it moved.
pub(super) fn settle(r: &mut Range) -> bool {
    let inside = r.value.clamp(r.min.min(r.max), r.min.max(r.max));
    std::mem::replace(&mut r.value, inside) != inside
}

/// **A double click puts a control back at its default** *(asked by the
/// user 2026-12-10; the field's programs differ on the gesture, Ctrl, Alt or a
/// double click, and the double click is the one that takes no modifier the
/// host already spends: `docs/decisions/gui.md`, "A double click puts a
/// control back at its default (2026-12-10)")*: reported as the value it
/// now holds, as a drag's last step is. `None` for a single press, and for
/// a control whose script named no default.
pub(super) fn reset(r: &mut Range, input: &Input) -> Option<Claim> {
    let default = r.default.filter(|_| input.clicks >= 2)?;
    r.set_value(default);
    Some(Claim::value(OscType::Float(r.value)))
}

/// **A control a bus drives** (its parameter's `reads`) asks for it each frame, as a
/// control-rate meter does, and costs no message. **It draws on its live
/// layer, whole** ([`on_live_layer`]): what it shows moves with the bus, and
/// a control drawn into the picture made every tick in which anything moved
/// a whole frame of its window.
pub(super) fn needs(r: &Range) -> Needs {
    needs_of(r.reads)
}

/// **Whether a control draws in this pass**: one that reads a bus draws all
/// of itself on its live layer and nothing in the picture, as a meter does,
/// so a window keeps its picture while the bus moves the control
/// ([`Needs::live`]); one that does not draws in the picture alone. `live`
/// is whether the pass is the live one.
pub(super) fn on_live_layer(reads: bool, live: bool) -> bool {
    reads == live
}

/// [`needs`] for a switch, which has no range: the bus that drives it.
pub(super) fn needs_of(reads: Option<i32>) -> Needs {
    Needs {
        buses: reads.into_iter().collect(),
        live: reads.is_some(),
        ..Needs::default()
    }
}

/// What the status bar says a ranged control holds: a level on a fader, else
/// its number.
pub(super) fn held(r: &Range) -> Held<'static> {
    match r.law() {
        Warp::Fader => Held::Level(r.value),
        _ => Held::Number(f64::from(r.value)),
    }
}

/// **A ranged control's value as a parameter** ([`Control`]).
///
/// One a bus drives is held by a hand and gives it back as the hand lets go.
/// The wheel, the keys and a paste have no let-go, so such a control takes
/// none of them ([`key`], [`wheel`], [`clip_verb`]): it is moved by a hand on
/// it.
pub(super) fn control(r: &Range) -> Control {
    Control {
        value: Value::from(r.value),
        continuous: true,
    }
}

/// A control's current value, as `/gui_event` and `/gui_query` carry it.
pub(super) fn value(r: &Range) -> Option<OscType> {
    Some(OscType::Float(r.value))
}

/// What a drag left behind, under the key that sets it -- the whole of what a
/// ranged control's `/gui_query` has to correct, since `min`, `max` and the
/// label are the script's and are already current in the document.
pub(super) fn info(r: &Range) -> Vec<(String, Value)> {
    vec![("value".into(), Value::from(r.value))]
}

/// The **absolute** drag: the groove the press landed in, held for as long as
/// the press is, and how far from the handle's middle it was taken, in pixels
/// along the groove. `None` when nothing is being dragged.
#[derive(Debug, Clone, Default)]
pub(super) struct Track(Option<(Rect, bool, f64)>);

impl Track {
    /// Takes the press: the value jumps to where it landed and the groove is
    /// held. `body` is the track the *renderer* drew, so the grab and the
    /// picture cannot disagree about where the value is.
    ///
    /// **A press on the handle, `handle` thick, holds it where it was taken**,
    /// as a scroll bar's thumb is held: the value it stands at is the one
    /// written, so a level set exactly is not moved by taking hold of it.
    pub(super) fn press(
        &mut self,
        r: &mut Range,
        body: Rect,
        vertical: bool,
        handle: f32,
        at: (f64, f64),
    ) -> Claim {
        let off = if vertical {
            at.1 - f64::from(body.y + body.h * (1.0 - r.fraction()))
        } else {
            at.0 - f64::from(body.x + body.w * r.fraction())
        };
        let on_handle = off.abs() <= f64::from(handle) * 0.5;
        self.0 = Some((body, vertical, if on_handle { off } else { 0.0 }));
        if !on_handle {
            r.set_fraction(fraction(body, vertical, at));
        }
        Claim::value(OscType::Float(r.value))
    }

    /// Follows the cursor. Nothing when no press is held (a stray motion).
    pub(super) fn drag(&self, r: &mut Range, at: (f64, f64)) -> Events {
        let Some((body, vertical, off)) = self.0 else {
            return Events::none();
        };
        let at = if vertical {
            (at.0, at.1 - off)
        } else {
            (at.0 - off, at.1)
        };
        r.set_fraction(fraction(body, vertical, at));
        Events::value(OscType::Float(r.value))
    }

    /// Whether a press holds it.
    pub(super) fn holds(&self) -> bool {
        self.0.is_some()
    }

    /// Ends it: the groove is only meaningful while the press is held.
    pub(super) fn release(&mut self) {
        self.0 = None;
    }
}

/// **What the hand does over a control**, which its moving part is drawn by:
/// `holds` while a drag of it is under way, else whether the pointer is over.
pub(super) fn touch(ctx: &Ctx, holds: bool) -> Touch {
    if holds {
        Touch::Holds
    } else if ctx.hovered {
        Touch::Over
    } else {
        Touch::Away
    }
}

/// Where `at` falls in `body`, as a 0..1 fraction along the control's axis.
fn fraction(body: Rect, vertical: bool, at: (f64, f64)) -> f32 {
    if vertical {
        controls::slider_fraction_v(body, at.1)
    } else {
        controls::slider_fraction(body, at.0)
    }
}

/// The drag **measured from the press**: where the cursor went down, the
/// fraction the value stood at there, and the height the travel is scaled
/// against. `None` when nothing is being dragged.
#[derive(Debug, Clone, Default)]
pub(super) struct Dial(Option<Anchor>);

/// What the press fixes, and what every step of the drag is read against.
#[derive(Debug, Clone, Copy)]
pub(super) struct Anchor {
    /// Where the press landed.
    y: f64,
    /// The value's fraction at that moment.
    t: f32,
    /// The control body's height at the press: how far a full range is.
    body_h: f32,
}

impl Dial {
    /// Takes the press and anchors on it. Nothing is reported -- the press alone
    /// changes no value, and a knob that emitted on every click would send a
    /// value nobody turned.
    pub(super) fn press(&mut self, r: &Range, body_h: f32, at: (f64, f64)) -> Claim {
        self.0 = Some(Anchor {
            y: at.1,
            t: r.fraction(),
            body_h,
        });
        Claim::take()
    }

    /// One step: the value the press found, moved by how far the cursor has
    /// travelled since. A given cursor position has **one** answer, so leaving
    /// the element and coming back leaves the value where the pointer says it
    /// is -- the same rule a curve's bend follows, and the reason neither needs
    /// the pointer captured to stay in phase with the hand.
    pub(super) fn drag(&mut self, r: &mut Range, at: (f64, f64)) -> Events {
        let Some(a) = self.0 else {
            return Events::none();
        };
        let t = (a.t + controls::drag_fraction_delta(at.1 - a.y, a.body_h)).clamp(0.0, 1.0);
        r.set_fraction(t);
        Events::value(OscType::Float(r.value))
    }

    /// Whether a press holds it.
    pub(super) fn holds(&self) -> bool {
        self.0.is_some()
    }

    pub(super) fn release(&mut self) {
        self.0 = None;
    }
}

/// **A field's drag, a step a pixel**: where the cursor went down, the fraction
/// the value stood at there, and the modifiers it is read with. `None` when
/// nothing is being dragged.
///
/// A knob's drag spreads the range over a few heights of its body, and a
/// field's body is one line: forty pixels crossed a tuning's whole range.
/// A field is read to its step, so its drag moves one step a pixel of travel
/// up or down -- a thousandth of the range where it has no step -- with
/// Shift for ten and Alt for a tenth, the scrubbing fields' convention. The
/// value is read from the cursor's place, as a knob's is, so a fine drag
/// under a step does not stall; a modifier pressed or let go mid-drag
/// anchors again where the hand is, so the value does not jump.
#[derive(Debug, Clone, Default)]
pub(super) struct Scrub(Option<(f64, f32, Mods)>);

impl Scrub {
    pub(super) fn press(&mut self, r: &Range, at: (f64, f64), mods: Mods) -> Claim {
        self.0 = Some((at.1, r.fraction(), mods));
        Claim::take()
    }

    /// One step of the drag at `at`, `scale` device pixels a logical one.
    pub(super) fn drag(&mut self, r: &mut Range, at: (f64, f64), scale: f32, mods: Mods) -> Events {
        let Some((y, t, held)) = self.0 else {
            return Events::none();
        };
        let (y, t) = if held == mods {
            (y, t)
        } else {
            (at.1, r.fraction())
        };
        self.0 = Some((y, t, mods));
        let span = (r.max - r.min).abs();
        let unit = if r.step > 0.0 && span > 0.0 {
            (r.step / span).min(1.0)
        } else {
            0.001
        };
        let rate = match (mods.shift, mods.alt) {
            (true, false) => 10.0,
            (false, true) => 0.1,
            _ => 1.0,
        };
        let pixels = (y - at.1) / f64::from(scale.max(f32::MIN_POSITIVE));
        r.set_fraction((t + pixels as f32 * unit * rate).clamp(0.0, 1.0));
        Events::value(OscType::Float(r.value))
    }

    pub(super) fn release(&mut self) {
        self.0 = None;
    }
}

/// **The keys a focused ranged control answers**: the arrows step it, Home and
/// End take it to its ends. `None` for any other key, which then goes on to
/// the host's key table.
///
/// A step is the control's own `step` where it has one, and a hundredth of its
/// travel where it does not -- measured along the travel rather than the range,
/// so a curved control steps evenly on screen. Shift takes ten at a time.
pub(super) fn key(r: &mut Range, key: &Key, mods: Mods) -> Option<Events> {
    if r.reads.is_some() {
        return None;
    }
    let span = (r.max - r.min).abs();
    let unit = if r.step > 0.0 && span > 0.0 {
        // One step of the grid, in travel: exact for a linear control.
        (r.step / span).min(1.0)
    } else {
        0.01
    };
    let unit = if mods.shift { unit * 10.0 } else { unit };
    let t = r.fraction();
    let to = match key {
        Key::Up | Key::Right => t + unit,
        Key::Down | Key::Left => t - unit,
        Key::Home => 0.0,
        Key::End => 1.0,
        _ => return None,
    };
    r.set_fraction(to.clamp(0.0, 1.0));
    Some(Events::value(OscType::Float(r.value)))
}

/// **What the wheel has turned short of a step**, in notches: a touchpad and a
/// fine wheel report fractions of one, which add up to it.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Turned(f64);

impl Turned {
    /// The whole steps reached with `steps` notches more, ten a notch with
    /// Shift.
    pub(super) fn whole(&mut self, steps: f64, mods: Mods) -> f64 {
        self.0 += steps * if mods.shift { 10.0 } else { 1.0 };
        let by = self.0.trunc();
        self.0 -= by;
        by
    }
}

/// **The wheel over a ranged control**: a notch is one step of the arrow keys
/// (`key`), up for up; Shift takes ten. A touchpad's fraction of a notch moves
/// it by that fraction, so a slow swipe is fine and a fast one is fast; where
/// the control has a `step`, the fractions add up to one (`turned`).
pub(super) fn wheel(r: &mut Range, turned: &mut Turned, steps: f64, mods: Mods) -> Option<Events> {
    if r.reads.is_some() {
        return None;
    }
    let span = (r.max - r.min).abs();
    if r.step <= 0.0 || span <= 0.0 {
        let by = 0.01 * steps as f32 * if mods.shift { 10.0 } else { 1.0 };
        r.set_fraction((r.fraction() + by).clamp(0.0, 1.0));
        return Some(Events::value(OscType::Float(r.value)));
    }
    let by = turned.whole(steps, mods);
    if by == 0.0 {
        return Some(Events::none());
    }
    let before = r.value;
    let unit = (r.step / span).min(1.0);
    r.set_fraction((r.fraction() + unit * by as f32).clamp(0.0, 1.0));
    // where the travel is curved, a step of it may be less than one of the
    // value: a whole notch always moves it
    if r.value == before {
        let dir = if by > 0.0 { Key::Up } else { Key::Down };
        return Some(key(r, &dir, Mods::default()).unwrap_or_default());
    }
    Some(Events::value(OscType::Float(r.value)))
}

/// **Copy and paste on a focused control**, the host's one clipboard: a copy
/// puts the value on it as text, which crosses to the platform's, and a
/// paste reads a number from text and lands it inside the range, on its
/// step -- delivered as a hand's change, so a window that keeps its own
/// order holds it as an entry. Any other kind held (samples, elements) is
/// refused, naming it, with no conversion.
pub(super) fn clip_state(
    verb: &ActionVerb,
    target: ActionTarget,
    clip: &Clip,
) -> Option<ActionState> {
    let mut state = ActionState::new(verb, target);
    match verb.name {
        "copy" => {}
        "paste" => {
            if let Err(why) = pasted_text(clip, "number").and_then(number_in) {
                state.refuse(&why);
            }
        }
        _ => return None,
    }
    Some(state)
}

/// Why a control a bus drives takes no paste.
pub(super) const DRIVEN: &str = "it shows what drives it: hold it by hand";

/// The text a paste reads as a `what`, or why there is none.
pub(super) fn pasted_text<'a>(clip: &'a Clip, what: &str) -> Result<&'a str, String> {
    let Some(doc) = clip.doc().filter(|d| !d.is_empty()) else {
        return Err("the clipboard is empty".into());
    };
    match &doc.content {
        Content::Text { text } => Ok(text.trim()),
        _ => Err(format!("the clipboard holds {}, not a {what}", doc.kind())),
    }
}

/// [`clip_state`]'s verbs, performed on range `r`.
pub(super) fn clip_verb(r: &mut Range, verb: Verb, input: &mut KeyInput) -> Option<Events> {
    match verb {
        Verb::Copy => {
            input.clipboard.set_text(&match r.law() {
                Warp::Fader => controls::decibels(r.value),
                _ => copied(r.value),
            });
            Some(Events::none())
        }
        Verb::Paste if r.reads.is_some() => Some(Events::refused("paste", DRIVEN)),
        Verb::Paste => Some(match pasted(r, input.clipboard) {
            Ok(v) => {
                r.set_value(v);
                Events::value(OscType::Float(r.value))
            }
            Err(why) => Events::refused("paste", &why),
        }),
        _ => None,
    }
}

/// A value as a copy writes it: six significant digits, trailing zeros
/// dropped -- what `f32` holds without its last digit's noise (a step of a
/// tenth lands on `5.2999997`, which is `5.3`).
fn copied(v: f32) -> String {
    if v == 0.0 || !v.is_finite() {
        return "0".into();
    }
    let digits = (5 - f64::from(v.abs()).log10().floor() as i32).clamp(0, 9) as usize;
    let text = format!("{v:.digits$}");
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        text
    }
}

/// The number a paste would land, or why there is none.
fn pasted(r: &Range, clip: &Clip) -> Result<f32, String> {
    let text = pasted_text(clip, "number")?;
    let text = number_in(text.strip_suffix(r.suffix.as_str()).unwrap_or(text))?;
    r.typed(&text).ok_or_else(|| NO_NUMBER.into())
}

/// The number `text` is, its decimal comma written as a point.
fn number_in(text: &str) -> Result<String, String> {
    let text = text.replace(',', ".");
    match text.parse::<f32>() {
        Ok(v) if !v.is_nan() => Ok(text),
        _ => Err(NO_NUMBER.into()),
    }
}

/// Why a paste of a text that is no number lands nothing.
const NO_NUMBER: &str = "the clipboard holds text that is not a number";

#[cfg(test)]
mod tests {
    use super::*;

    fn range(min: f32, max: f32, curve: f32, step: f32) -> Range {
        Range {
            value: min,
            min,
            max,
            curve,
            warp: Warp::Curve,
            step,
            default: None,
            reads: None,
            suffix: String::new(),
            label: None,
            text_size: crate::host::widget::TextSize::Scale(2.0),
        }
    }

    /// **An exponential control travels by ratios**: halfway is the
    /// geometric mean, and the handle is drawn where the value is.
    #[test]
    fn exponential_travel_uses_equal_ratios_and_draws_its_inverse() {
        let mut r = range(20.0, 20000.0, 0.0, 0.0);
        r.warp = Warp::Ratios;
        r.set_fraction(0.5);
        assert!((r.value - (20.0_f32 * 20000.0).sqrt()).abs() < 0.001);
        assert!((r.fraction() - 0.5).abs() < 1e-6);
    }

    #[test]
    fn no_curve_and_no_step_is_the_linear_control_it_always_was() {
        let mut r = range(20.0, 120.0, 0.0, 0.0);
        r.set_fraction(0.25);
        assert_eq!(r.value, 45.0);
        assert_eq!(r.fraction(), 0.25);
    }

    #[test]
    fn a_curve_bends_the_travel_and_reads_back_where_it_left_the_handle() {
        let mut r = range(20.0, 20000.0, -4.0, 0.0);
        r.set_fraction(0.5);
        // Half the travel is well past half the range: the bend spends its
        // first half of the way on most of the span.
        assert!(r.value > 10000.0, "half a curved travel gave {}", r.value);
        // What the renderer draws is what the drag would have to produce.
        assert!(
            (r.fraction() - 0.5).abs() < 1e-3,
            "read back {}",
            r.fraction()
        );
    }

    #[test]
    fn a_step_lands_the_drag_on_its_grid() {
        let mut r = range(0.0, 127.0, 0.0, 1.0);
        r.set_fraction(0.5);
        assert_eq!(r.value, 64.0, "a midinote drag lands on a note");
        r.set_fraction(0.501);
        assert_eq!(r.value, 64.0, "and stays there until the next one");
    }

    #[test]
    fn a_grid_that_does_not_divide_the_range_stops_inside_it() {
        let mut r = range(0.0, 10.0, 0.0, 3.0);
        r.set_fraction(1.0);
        assert_eq!(r.value, 9.0, "the last whole step, not an off-grid end");
    }

    #[test]
    fn a_reversed_range_draws_the_handle_where_the_drag_left_it() {
        let mut r = range(1.0, 0.0, 0.0, 0.0);
        r.set_fraction(0.75);
        assert_eq!(r.value, 0.25);
        assert_eq!(r.fraction(), 0.75);
    }

    #[test]
    fn the_curve_and_the_step_arrive_off_the_wire_and_move_live() {
        let props = serde_json::json!({"min": 0.0, "max": 127.0, "curve": 4.0, "step": 1.0});
        let mut r = Range::parse(props.as_object().unwrap());
        assert_eq!((r.curve, r.step), (4.0, 1.0));
        assert!(set(&mut r, "step", &serde_json::json!(2.0)));
        assert!(set(&mut r, "curve", &serde_json::json!(-2.0)));
        assert_eq!((r.curve, r.step), (-2.0, 2.0));
    }

    #[test]
    fn the_arrows_step_a_focused_control_and_home_and_end_reach_its_ends() {
        let mut r = range(0.0, 127.0, 0.0, 1.0);
        r.set_fraction(0.5);
        assert_eq!(r.value, 64.0);
        key(&mut r, &Key::Up, Mods::default());
        assert_eq!(r.value, 65.0, "one step of its own grid");
        key(&mut r, &Key::Left, Mods::default());
        key(&mut r, &Key::Down, Mods::default());
        assert_eq!(r.value, 63.0);
        assert_eq!(
            key(&mut r, &Key::End, Mods::default()),
            Some(Events::value(OscType::Float(127.0)))
        );
        key(&mut r, &Key::Home, Mods::default());
        assert_eq!(r.value, 0.0);
        // With no grid, a hundredth of the travel; Shift takes ten.
        let mut free = range(0.0, 1.0, 0.0, 0.0);
        key(&mut free, &Key::Right, Mods::default());
        assert!((free.value - 0.01).abs() < 1e-6);
        let shift = Mods {
            shift: true,
            ..Mods::default()
        };
        key(&mut free, &Key::Right, shift);
        assert!((free.value - 0.11).abs() < 1e-6);
        assert_eq!(key(&mut free, &Key::Enter, Mods::default()), None);
    }

    #[test]
    fn a_notch_of_the_wheel_is_a_step_of_the_arrows() {
        let mut turned = Turned::default();
        let mut r = range(0.0, 127.0, 0.0, 1.0);
        r.set_fraction(0.5);
        wheel(&mut r, &mut turned, 1.0, Mods::default());
        assert_eq!(r.value, 65.0);
        wheel(&mut r, &mut turned, -2.0, Mods::default());
        assert_eq!(r.value, 63.0);
        let mut free = range(0.0, 1.0, 0.0, 0.0);
        wheel(&mut free, &mut turned, 3.0, Mods::default());
        assert!((free.value - 0.03).abs() < 1e-6);
        wheel(&mut free, &mut turned, 1000.0, Mods::default());
        assert_eq!(free.value, 1.0, "it stops at the end");
    }

    /// **Fractions of a notch add up to a step** on a control that has one,
    /// where each alone rounds back to where it was.
    #[test]
    fn fractions_of_a_notch_add_up_to_a_step() {
        let mut turned = Turned::default();
        let mut speed = range(0.25, 4.0, 0.0, 0.01);
        speed.warp = Warp::Ratios;
        speed.set_fraction(0.5);
        assert_eq!(speed.value, 1.0);
        for shown in [1.0, 1.0, 1.0, 1.01, 1.01, 1.01, 1.01, 1.02] {
            wheel(&mut speed, &mut turned, 0.25, Mods::default());
            assert!((speed.value - shown).abs() < 1e-6, "{}", speed.value);
        }
    }

    #[test]
    fn a_reversed_range_steps_from_its_own_min() {
        let mut r = range(10.0, 0.0, 0.0, 1.0);
        r.set_fraction(0.66);
        assert_eq!(r.value, 3.0);
    }

    /// A copy writes what the value means, not the last digit's noise.
    #[test]
    fn a_copy_writes_six_digits_without_trailing_zeros() {
        assert_eq!(super::copied(5.299_999_7), "5.3");
        assert_eq!(super::copied(440.25), "440.25");
        assert_eq!(super::copied(0.001), "0.001");
        assert_eq!(super::copied(-12.0), "-12");
        assert_eq!(super::copied(0.0), "0");
    }
}
