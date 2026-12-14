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
use crate::host::widget::element::{Claim, Events, Input, Key, KeyInput, Live, Mods, Needs, Verb};
use crate::host::widget::{Range, parse};
use clausters_gui_draw::rect::Rect;

/// Applies one `/gui_set` key to a control's range -- the props all three share.
///
/// **A value sent to a control that reads a bus moves nothing**: it stands
/// where its bus is, or where a hand holds it ([`follow`]). The owner that
/// corrects every view after an edit sends each its value, and one over a
/// curve would be drawn at the value the curve overrides until its bus
/// next moved -- a fader jumping whenever another one was touched.
pub(super) fn set(r: &mut Range, key: &str, v: &Value) -> bool {
    match key {
        "value" if r.reads.is_some() => v.as_f64().is_some(),
        "value" => parse::set_f(&mut r.value, v),
        "min" => parse::set_f(&mut r.min, v),
        "max" => parse::set_f(&mut r.max, v),
        "curve" => parse::set_f(&mut r.curve, v),
        "warp" => v.as_str().map(|s| r.exponential = s == "exp").is_some(),
        "step" => parse::set_f(&mut r.step, v),
        "default" => {
            r.default = v.as_f64().map(|d| d as f32);
            v.is_null() || r.default.is_some()
        }
        "reads" => {
            r.reads = v.as_i64().filter(|bus| *bus >= 0).map(|bus| bus as i32);
            v.is_null() || v.as_i64().is_some()
        }
        "label" => parse::set_label(&mut r.label, v),
        "text_size" => parse::set_size(&mut r.text_size, v),
        _ => false,
    }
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

/// **A control that reads a bus** (`reads`) asks for it each frame, as a
/// control-rate meter does, and costs no message. **It draws on its live
/// layer, whole** ([`on_live_layer`]): what it shows moves with the bus, and
/// a control drawn into the picture made every tick in which anything moved
/// a whole frame of its window.
pub(super) fn needs(r: &Range) -> Needs {
    Needs {
        buses: r.reads.into_iter().collect(),
        live: r.reads.is_some(),
        ..Needs::default()
    }
}

/// **Whether a control draws in this pass**: one that reads a bus draws all
/// of itself on its live layer and nothing in the picture, as a meter does,
/// so a window keeps its picture while the bus moves the control
/// ([`Needs::live`]); one that does not draws in the picture alone. `live`
/// is whether the pass is the live one.
pub(super) fn on_live_layer(reads: bool, live: bool) -> bool {
    reads == live
}

/// **How long a switch's own state stands after a hand set it** before it
/// follows its bus again, in seconds: the owner's answer moves the bus to
/// it well inside this, and one it refused leaves the bus where it was.
const SWITCH_WAIT: f64 = 0.5;

/// **A switch that reads a bus** (the `reads` prop of a `toggle` and a
/// `choice`): one of a few values something else drives, a curve over a
/// mute or a plugin's mode. While no hand has just set it, it stands where
/// the bus is; a hand's click is a value reported as any other, and the
/// state it set stands until the bus agrees with it or [`SWITCH_WAIT`]
/// passes, so the owner's answer is not drawn as a flicker back and forth.
#[derive(Debug, Clone, Default)]
pub(super) struct SwitchReads {
    /// The bus, `None` for a switch that shows only what it is sent.
    pub bus: Option<i32>,
    /// Seconds left of a hand's state standing over the bus.
    waits: f64,
}

impl SwitchReads {
    /// The `reads` prop: a bus, or `null` for none. Whether it was one.
    pub fn set(&mut self, v: &Value) -> bool {
        self.bus = v.as_i64().filter(|bus| *bus >= 0).map(|bus| bus as i32);
        self.waits = 0.0;
        v.is_null() || v.as_i64().is_some()
    }

    /// The bus asked for each frame, and the switch drawn on its live layer
    /// while it reads one ([`on_live_layer`]).
    pub fn needs(&self) -> Needs {
        Needs {
            buses: self.bus.into_iter().collect(),
            live: self.bus.is_some(),
            ..Needs::default()
        }
    }

    /// **Whether a state sent to the switch moves nothing**: one that reads
    /// a bus stands where the bus is, or where a hand's click left it, as a
    /// continuous control does ([`set`]).
    pub fn stands(&self) -> bool {
        self.bus.is_some()
    }

    /// A hand set the switch: its state stands for a while.
    pub fn handed(&mut self) {
        if self.bus.is_some() {
            self.waits = SWITCH_WAIT;
        }
    }

    /// **The value the switch stands at now**, read off its bus, given
    /// whether `agrees` with the state it shows: `None` while it shows
    /// what it is sent, or a hand's state still stands.
    pub fn follow(&mut self, live: &Live, agrees: impl Fn(f32) -> bool) -> Option<f32> {
        let bus = self.bus.filter(|_| live.bus.is_some())?;
        let value = live.control(bus);
        if !value.is_finite() {
            return None;
        }
        if self.waits > 0.0 {
            if agrees(value) {
                self.waits = 0.0;
            } else {
                self.waits -= live.dt.max(0.0);
            }
            return None;
        }
        Some(value)
    }
}

/// **It stands where its bus is**, unless a hand holds it (`held`): then it
/// stands where the hand puts it, and the owner hears that until the hand
/// lets go ([`let_go`]). The value is drawn as read, as a value sent is.
/// Whether the picture moved.
pub(super) fn follow(r: &mut Range, live: &Live, held: bool) -> bool {
    let Some(bus) = r.reads.filter(|_| !held && live.bus.is_some()) else {
        return false;
    };
    let value = live.control(bus);
    if !value.is_finite() || value == r.value {
        return false;
    }
    r.value = value;
    true
}

/// **What a hand letting go of a control says**: nothing, or `"release"`
/// for one that reads a bus, whose owner gave the hand what the bus drives
/// only while it holds the control. The wheel, the keys and a paste have no
/// let-go, so such a control takes none of them ([`key`], [`wheel`],
/// [`clip_verb`]): it is moved by a hand on it.
pub(super) fn let_go(r: &Range) -> Events {
    if r.reads.is_some() {
        Events::none().and_interface(vec![OscType::String("release".into())])
    } else {
        Events::none()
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
/// the press is. `None` when nothing is being dragged.
#[derive(Debug, Clone, Default)]
pub(super) struct Track(Option<(Rect, bool)>);

impl Track {
    /// Whether a hand holds it.
    pub(super) fn held(&self) -> bool {
        self.0.is_some()
    }

    /// Takes the press: the value jumps to where it landed and the groove is
    /// held. `body` is the track the *renderer* drew, so the grab and the
    /// picture cannot disagree about where the value is.
    pub(super) fn press(
        &mut self,
        r: &mut Range,
        body: Rect,
        vertical: bool,
        at: (f64, f64),
    ) -> Claim {
        self.0 = Some((body, vertical));
        r.set_fraction(fraction(body, vertical, at));
        Claim::value(OscType::Float(r.value))
    }

    /// Follows the cursor. Nothing when no press is held (a stray motion).
    pub(super) fn drag(&self, r: &mut Range, at: (f64, f64)) -> Events {
        let Some((body, vertical)) = self.0 else {
            return Events::none();
        };
        r.set_fraction(fraction(body, vertical, at));
        Events::value(OscType::Float(r.value))
    }

    /// Ends it: the groove is only meaningful while the press is held.
    pub(super) fn release(&mut self) {
        self.0 = None;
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
    /// Whether a hand holds it.
    pub(super) fn held(&self) -> bool {
        self.0.is_some()
    }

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
    /// Whether a hand holds it.
    pub(super) fn held(&self) -> bool {
        self.0.is_some()
    }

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

/// **The wheel over a ranged control**: a notch is one step of the arrow keys
/// (`key`), up for up; Shift takes ten. A touchpad's fraction of a notch moves
/// it by that fraction, so a slow swipe is fine and a fast one is fast.
pub(super) fn wheel(r: &mut Range, steps: f64, mods: Mods) -> Option<Events> {
    if r.reads.is_some() {
        return None;
    }
    let span = (r.max - r.min).abs();
    let unit = if r.step > 0.0 && span > 0.0 {
        (r.step / span).min(1.0)
    } else {
        0.01
    };
    let unit = if mods.shift { unit * 10.0 } else { unit };
    let before = r.value;
    r.set_fraction((r.fraction() + unit * steps as f32).clamp(0.0, 1.0));
    // A stepped control rounds a fraction of a notch back to where it was;
    // a whole notch always moves it.
    if r.value == before && r.step > 0.0 && steps.abs() >= 1.0 {
        let dir = if steps > 0.0 { Key::Up } else { Key::Down };
        return Some(key(r, &dir, Mods::default()).unwrap_or_default());
    }
    Some(Events::value(OscType::Float(r.value)))
}

/// The control body of a placement, at the size table and text size the
/// renderer drew it with -- the geometry every one of these presses measures
/// against.
pub(super) fn body(r: &Range, input: &Input) -> Rect {
    controls::body_rect_at(
        input.rect,
        r.label.is_some(),
        r.text_size * input.scale,
        input.metrics,
    )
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
            if let Err(why) = pasted(clip) {
                state.refuse(&why);
            }
        }
        _ => return None,
    }
    Some(state)
}

/// [`clip_state`]'s verbs, performed on range `r`.
pub(super) fn clip_verb(r: &mut Range, verb: Verb, input: &mut KeyInput) -> Option<Events> {
    match verb {
        Verb::Copy => {
            input.clipboard.set_text(&copied(r.value));
            Some(Events::none())
        }
        Verb::Paste if r.reads.is_some() => Some(Events::refused(
            "paste",
            "it shows what drives it: hold it by hand",
        )),
        Verb::Paste => Some(match pasted(input.clipboard) {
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
fn pasted(clip: &Clip) -> Result<f32, String> {
    let Some(doc) = clip.doc().filter(|d| !d.is_empty()) else {
        return Err("the clipboard is empty".into());
    };
    let Content::Text { text } = &doc.content else {
        return Err(format!("the clipboard holds {}, not a number", doc.kind()));
    };
    let text = text.trim();
    text.parse::<f32>()
        .or_else(|_| text.replace(',', ".").parse::<f32>())
        .ok()
        .filter(|v| v.is_finite())
        .ok_or_else(|| "the clipboard holds text that is not a number".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(min: f32, max: f32, curve: f32, step: f32) -> Range {
        Range {
            value: min,
            min,
            max,
            curve,
            exponential: false,
            step,
            default: None,
            reads: None,
            label: None,
            text_size: 2.0,
        }
    }

    /// **An exponential control travels by ratios**: halfway is the
    /// geometric mean, and the handle is drawn where the value is.
    #[test]
    fn exponential_travel_uses_equal_ratios_and_draws_its_inverse() {
        let mut r = range(20.0, 20000.0, 0.0, 0.0);
        r.exponential = true;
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
        let mut r = range(0.0, 127.0, 0.0, 1.0);
        r.set_fraction(0.5);
        wheel(&mut r, 1.0, Mods::default());
        assert_eq!(r.value, 65.0);
        wheel(&mut r, -2.0, Mods::default());
        assert_eq!(r.value, 63.0);
        let mut free = range(0.0, 1.0, 0.0, 0.0);
        wheel(&mut free, 3.0, Mods::default());
        assert!((free.value - 0.03).abs() < 1e-6);
        wheel(&mut free, 1000.0, Mods::default());
        assert_eq!(free.value, 1.0, "it stops at the end");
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
