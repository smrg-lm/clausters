//! `number` -- the same value a `knob` holds, read as a figure in a field.
//!
//! Its drag is a field's ([`super::control::Scrub`]): a step a pixel of
//! travel, Shift for ten and Alt for a tenth, since a knob's drag spreads the
//! range over a few heights of a body that here is one line tall.
//!
//! **And it is typed into**, as a numeric field is: with the focus, a digit,
//! a point or a minus starts a figure in place of the value shown, Backspace
//! takes its last character back, and Enter, or the focus going elsewhere,
//! sets the value to it, within the range and on the step. An arrow drops
//! what was typed and steps the value. While a figure is being typed the
//! editing verbs are the field's, as they are a text field's: an undo gives
//! it up, and none of them reaches the document behind. The field draws the figure alone, with
//! no level behind it: it is read, not watched.
//!
//! **One that names a ruler is a time** ([`time`]): its value is seconds, and
//! it is shown and edited in the unit that ruler counts in, part by part.
//!
//! **And one that names what it `shows` of that ruler's axis is a clock**, or
//! the start, the end or the length of the selection there: the host tells it
//! where the mark stands, and what is typed into it moves the mark.
//!
//! **What several things held at once show in one field** is two props of any
//! number. `change` is how far they are moved: the figure has its sign, `+0`
//! for none. `mixed` is a value they do not share: the field shows no figure,
//! has nothing to step or drag, and takes the one typed.

mod time;
pub(super) use time::named;

use serde_json::{Map, Value};

use clausters_core::wire::osc::OscType;

use crate::host::clipboard::Clip;
use crate::host::graphics::controls;
use crate::host::graphics::controls::{Figure, field_h};
use crate::host::pointer::Pointer;
use crate::host::widget::element::{
    Claim, Control, ControlPart, Ctx, Element, Events, HitArea, Input, Key, KeyInput, Marks, Needs,
    Shown, Shows, Verb,
};
use crate::host::widget::size::Natural;
use crate::host::widget::{Held, Range, TimeCount, Warp};
use clausters_editing::verbs::{ActionState, ActionTarget, Verb as ActionVerb};
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;

use super::control::{self, Scrub};
use super::text::{Has, text_state};
use time::Time;

/// A continuous value over `min`..`max`, shown as a number and dragged
/// vertically.
#[derive(Debug, Clone)]
pub struct Number {
    pub range: Range,
    /// The `stepper` prop: a pair of arrows at the field's right edge that
    /// move the value one step each.
    pub stepper: bool,
    /// The `change` prop: the value is how far something is moved, shown with
    /// its sign.
    change: bool,
    /// The `mixed` prop: what it is of has several values, so it shows none.
    mixed: bool,
    /// The `exact` prop: a figure typed is taken as it is, and `step` is only
    /// how far an arrow and a drag move it.
    exact: bool,
    caption: controls::CaptionPlace,
    drag: Scrub,
    turned: control::Turned,
    /// The figure being typed, until Enter or the focus going elsewhere
    /// sets it.
    typed: Option<String>,
    /// Whether the value is selected whole, as a press or a Tab leaves it:
    /// what is typed next takes its place, and a cut and a delete empty it.
    whole: bool,
    /// The time it is, for one that names a ruler (the `ruler` prop): its
    /// value is then here and not in `range`.
    time: Option<Time>,
}

pub(super) fn build(
    props: &Map<String, Value>,
    _blobs: &[Vec<u8>],
) -> Result<Box<dyn Element>, String> {
    Ok(Box::new(from_props(props)))
}

fn from_props(props: &Map<String, Value>) -> Number {
    Number {
        range: Range::parse(props),
        stepper: props
            .get("stepper")
            .and_then(crate::host::widget::parse::truthy)
            .unwrap_or(false),
        change: time::flag(props, "change"),
        mixed: time::flag(props, "mixed"),
        exact: time::flag(props, "exact"),
        caption: controls::CaptionPlace::of(props),
        drag: Scrub::default(),
        turned: control::Turned::default(),
        typed: None,
        whole: false,
        time: Time::from_props(props),
    }
}

impl Number {
    /// The key an arrow of the stepper at `at` steps as, if one is there.
    fn step_at(&self, at: (f64, f64), input: &Input) -> Option<Key> {
        if !self.stepper || self.shows_none() {
            return None;
        }
        let size = self.range.text_size.at(input.metrics, input.scale);
        let body = self.body(input);
        let (up, down) = controls::stepper_cells(body, size, input.metrics);
        if up.contains(at.0, at.1) {
            Some(Key::Up)
        } else if down.contains(at.0, at.1) {
            Some(Key::Down)
        } else {
            None
        }
    }

    /// **Sets the value to the figure typed**, within the range and on the
    /// step unless it is `exact`, and reports it; nothing for no figure or one that is no number.
    fn commit(&mut self) -> Events {
        if let Some(time) = &mut self.time {
            return time.commit(self.typed.take());
        }
        let Some(typed) = self.typed.take() else {
            return Events::none();
        };
        let Some(value) = self.range.typed(&typed) else {
            return Events::none();
        };
        let (lo, hi) = (
            self.range.min.min(self.range.max),
            self.range.min.max(self.range.max),
        );
        let mut value = value.clamp(lo, hi);
        if self.range.step > 0.0 && !self.exact {
            // a change is so many steps from none
            let from = if self.change { 0.0 } else { lo };
            value =
                (from + ((value - from) / self.range.step).round() * self.range.step).clamp(lo, hi);
        }
        self.range.value = value;
        // the one value everything it is of takes
        self.mixed = false;
        Events::value(OscType::Float(value)).at_once()
    }
}

impl Number {
    /// **What the field shows**: the figure being typed with its caret, or the
    /// value; for a time, with the part in hand marked.
    fn figure(&self) -> Figure<'_> {
        let typed = self.typed.as_deref();
        let whole = |text: &str| self.whole.then_some(0..text.len());
        match (&self.time, typed) {
            (Some(time), Some(typed)) => {
                let (text, over) = time.with(typed);
                Figure {
                    room: 0.0,
                    text: text.into(),
                    caret: Some(over.end),
                    hand: time.in_hand().map(|_| over),
                }
            }
            (Some(time), None) => Figure {
                room: 0.0,
                text: time.text().into(),
                caret: None,
                hand: time.in_hand().or_else(|| whole(time.text())),
            },
            (None, Some(typed)) => Figure {
                room: 0.0,
                text: typed.into(),
                caret: Some(typed.len()),
                hand: None,
            },
            (None, None) => {
                let text = self.reading();
                Figure {
                    room: 0.0,
                    hand: whole(&text),
                    text: text.into(),
                    caret: None,
                }
            }
        }
    }

    /// Whether it shows no value, what it is of having several.
    fn shows_none(&self) -> bool {
        self.time.as_ref().map_or(self.mixed, Time::mixed)
    }

    /// The value as it is shown: a change with its sign, and none of several.
    fn reading(&self) -> String {
        let value = controls::reading(&self.range);
        match (self.mixed, self.change) {
            (true, _) => time::MIXED.to_string(),
            (_, true) if !value.starts_with('-') => format!("+{value}"),
            _ => value,
        }
    }

    /// Whether a figure, or parts of a time, are typed and not set.
    fn writing(&self) -> bool {
        self.typed.is_some() || self.time.as_ref().is_some_and(Time::drafted)
    }

    /// Whether the value is selected, whole or a part of a time, and nothing
    /// typed over it.
    fn marked(&self) -> bool {
        self.typed.is_none()
            && (self.whole || self.time.as_ref().is_some_and(|t| t.in_hand().is_some()))
    }

    /// **Whether a copy and a paste are the window's while it has the keys**:
    /// a time that is its axis' (`shows`) and that no hand is writing. It is
    /// where the window's cursor or its selection is, so what is copied is
    /// what is selected there, and a paste lands at it.
    fn gives_the_clipboard(&self) -> bool {
        self.of_axis() && !self.writing() && !self.marked()
    }

    /// Whether it is a mark of its ruler's axis, and no value of its own.
    fn of_axis(&self) -> bool {
        self.time.as_ref().is_some_and(|t| t.shows().is_some())
    }

    /// Whether what it shows moves on its own, a bus' value or the play
    /// cursor: it is then drawn on the window's live layer.
    fn moves(&self) -> bool {
        let time = self.time.as_ref().and_then(Time::shows);
        self.range.reads.is_some() || time == Some(Shows::Playhead)
    }

    /// The box it is drawn as.
    fn body(&self, input: &Input) -> Rect {
        let size = self.range.text_size.at(input.metrics, input.scale);
        let label = self.range.label.as_deref();
        let cell = self
            .caption
            .cell(input.rect, label, size, input.metrics, input.scale);
        controls::field_box(
            cell,
            self.caption.over(label.is_some()),
            size,
            input.metrics,
        )
    }

    /// **How wide its widest reading is**, for what is read while it moves (a
    /// time, a fader's level, a figure with its suffix), whose last figure then stands still; `0` for
    /// any other number, which is centred by itself.
    fn room(&self, size: f32) -> f32 {
        match &self.time {
            Some(time) => controls::widest_of(&time.ends(), size),
            None if self.range.law() == Warp::Fader || !self.range.suffix.is_empty() => {
                controls::widest_reading(&self.range, size)
            }
            None => 0.0,
        }
    }

    /// The part of `time` under `x`, where the field drew it.
    fn part_at(&self, time: &Time, x: f64, input: &Input) -> usize {
        let size = self.range.text_size.at(input.metrics, input.scale);
        let body = self.body(input);
        let run = controls::figure_run(body, size, self.stepper, input.metrics);
        time.part_at(x as f32, |at| {
            controls::figure_x(run, time.text(), self.room(size), at, size)
        })
    }

    /// A key over a number that is no time.
    fn figure_key(&mut self, key: &Key, input: &mut KeyInput) -> Option<Events> {
        match key {
            Key::Char(c)
                if c.is_ascii_digit()
                    || matches!(c, '.' | ',' | '-')
                    || (self.range.law() == Warp::Fader
                        && c.is_ascii()
                        && "infINF".contains(*c))
                    || (self.typed.is_some() && self.range.suffix.contains(*c))
                    || (*c == '+' && self.change) =>
            {
                let c = if *c == ',' { '.' } else { *c };
                self.typed.get_or_insert_with(String::new).push(c);
                Some(Events::none())
            }
            // no letter is the window's while a figure is being typed
            Key::Char(c) => {
                (time::is_letter(*c, input.mods) && self.typed.is_some()).then(Events::none)
            }
            Key::Backspace => {
                let shown = if self.mixed {
                    String::new()
                } else {
                    self.reading()
                };
                let suffix = self.range.suffix.as_str();
                let shown = shown.strip_suffix(suffix).unwrap_or(&shown).to_string();
                let typed = self.typed.get_or_insert(shown);
                typed.pop();
                Some(Events::none())
            }
            Key::Enter => Some(self.commit()),
            Key::Up | Key::Down if self.mixed => Some(Events::none()),
            Key::Escape if self.typed.is_some() => {
                self.typed = None;
                Some(Events::none())
            }
            _ => {
                let stepped = control::key(&mut self.range, key, input.mods);
                if stepped.is_some() {
                    self.typed = None;
                }
                stepped
            }
        }
    }

    /// **The whole control**, in whichever pass draws it (`draw`, `draw_live`).
    fn paint(&self, d: &mut Draw, ctx: &Ctx) {
        let size = self.range.text_size.at(ctx.metrics, ctx.scale);
        let label = self.range.label.as_deref();
        let (over, cell) = self.caption.draw(d, label, ctx.rect, size, ctx.scale);
        controls::number(
            d,
            over,
            cell,
            size,
            self.stepper,
            &Figure {
                room: self.room(size),
                ..self.figure()
            },
        );
    }
}

/// The text a paste reads as a time, or why there is none.
fn pasted_time(time: &Time, clip: &Clip) -> Result<String, String> {
    let text = control::pasted_text(clip, "time")?;
    if time.reads(text) {
        Ok(text.to_string())
    } else {
        Err("the clipboard holds text that is not a time in this unit".into())
    }
}

impl Number {
    /// **A press on a time**: an arrow of the stepper steps it, a double click
    /// puts it back at its default, and anywhere else takes the part under
    /// the pointer in hand. What was being typed is set first.
    fn press_time(&mut self, at: (f64, f64), input: &Input) -> Claim {
        let step = self.step_at(at, input);
        self.whole = false;
        let typed = self.commit();
        let back = match &self.time {
            Some(time) => self.part_at(time, at.0, input),
            None => 0,
        };
        if let Some(time) = &mut self.time {
            let ten = if input.mods.shift { 10 } else { 1 };
            let moved = match step {
                Some(key) => Some(time.step(if key == Key::Up { ten } else { -ten })),
                None if input.clicks >= 2 => time.reset(),
                None => None,
            };
            match moved {
                // the value it lands on says what was typed too
                Some(moved) if !moved.is_empty() => return Claim::events(moved),
                Some(_) => {}
                None => time.press(back, at.1, input.mods),
            }
        }
        Claim::events(typed)
    }
}

impl Element for Number {
    /// The control under the pointer says its name and value.
    fn held(&self) -> Option<(Option<&str>, crate::host::widget::Held<'_>)> {
        let value = f64::from(self.range.value);
        let held = match &self.time {
            Some(time) => Held::Written(time.set_text()),
            None if self.mixed => Held::Written(time::MIXED),
            None if self.change => Held::Change(value),
            None => control::held(&self.range),
        };
        Some((self.range.label.as_deref(), held))
    }

    /// A mark of its ruler's axis is the axis' to keep.
    fn kept(&self) -> &'static [&'static str] {
        if self.of_axis() { &[] } else { &["value"] }
    }

    /// None for a mark of its ruler's axis: it is no parameter's view, and
    /// what it shows is told it by the host ([`Element::stand`]).
    fn value_prop(&self) -> Option<&'static str> {
        (!self.of_axis()).then_some("value")
    }

    fn control(&self) -> Option<Control> {
        let mut control = control::control(&self.range);
        if let Some(time) = &self.time {
            control.value = Value::from(time.secs());
        }
        Some(control)
    }

    fn counts_by(&self) -> Option<i32> {
        self.time.as_ref().map(Time::ruler)
    }

    fn count_in(&mut self, count: &TimeCount) -> bool {
        let news = self.time.as_mut().is_some_and(|time| time.count_in(count));
        if news {
            self.typed = None;
        }
        news
    }

    fn shows(&self) -> Option<Shown> {
        let time = self.time.as_ref()?;
        Some(Shown {
            what: time.shows()?,
            held: time.dragged(),
        })
    }

    fn stand(&mut self, marks: &Marks) -> bool {
        let typed = self.typed.is_some();
        let moved = self.time.as_mut().is_some_and(|t| t.stand(marks, typed));
        moved && !self.moves()
    }

    fn drive(&mut self, _part: Option<&ControlPart>, bus: Option<i32>) {
        self.range.reads = bus;
    }

    /// A drag under way goes on over a window defined again.
    fn carry_view(&mut self, from: &dyn Element) {
        if let Some(was) = from.as_any().and_then(|a| a.downcast_ref::<Number>()) {
            self.drag = was.drag.clone();
            if let (Some(time), Some(was)) = (&mut self.time, &was.time) {
                time.carry(was);
            }
        }
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn set(&mut self, key: &str, v: &Value) -> bool {
        let own = match key {
            "change" => Some(&mut self.change),
            "mixed" => Some(&mut self.mixed),
            _ => None,
        };
        if let Some(own) = own {
            let Some(on) = crate::host::widget::parse::truthy(v) else {
                return false;
            };
            // a drag of what it was is over
            if std::mem::replace(own, on) != on {
                self.drag.release();
            }
            if let Some(time) = &mut self.time {
                time.set(key, v);
            }
            return true;
        }
        if let Some(time) = &mut self.time
            && time.set(key, v)
        {
            // the range's own copy of its ends, which nothing of a time reads
            control::set(&mut self.range, key, v);
            return true;
        }
        match key {
            "stepper" => crate::host::widget::parse::truthy(v)
                .map(|b| self.stepper = b)
                .is_some(),
            "exact" => crate::host::widget::parse::truthy(v)
                .map(|b| self.exact = b)
                .is_some(),
            "label_w" => self.caption.set(v),
            _ => control::set(&mut self.range, key, v),
        }
    }

    /// A time's ends hold the hand, and not what its script states.
    fn set_whole(&mut self) -> bool {
        self.time.is_none() && control::settle(&mut self.range)
    }

    /// In the picture, unless it moves on its own
    /// ([`control::on_live_layer`]).
    fn draw(&self, d: &mut Draw, ctx: &Ctx) {
        if control::on_live_layer(self.moves(), false) {
            self.paint(d, ctx);
        }
    }

    /// On the live layer, while it reads a bus or the play cursor.
    fn draw_live(&self, d: &mut Draw, ctx: &Ctx) {
        if control::on_live_layer(self.moves(), true) {
            self.paint(d, ctx);
        }
    }

    fn natural(&self, m: &Metrics, scale: f32) -> Natural {
        (
            None,
            Some(field_h(
                &self.range,
                self.caption.over(self.range.label.is_some()),
                m,
                scale,
            )),
        )
    }

    fn one_line(&self) -> bool {
        true
    }

    /// In a parent that hugs, its box is as wide as its widest value, or as
    /// its label.
    fn hug(&self, m: &Metrics, scale: f32) -> Natural {
        let label = self.range.label.as_deref();
        let label = label.filter(|_| self.caption.over(true)).map_or(0.0, |t| {
            controls::caption_w(t, self.range.text_size.at(m, scale), m)
        });
        let w = self.floor(m, scale).0.map(|w| w.max(label));
        (w, self.natural(m, scale).1)
    }

    /// Squeezed, a field gives up its **label strip** and keeps its box: the
    /// value is the whole widget, and a box shorter than the glyphs inside it
    /// is a drawing that lies.
    /// And it is never narrower than its widest value: a number cut to an
    /// ellipsis shows a wrong number.
    fn floor(&self, m: &Metrics, scale: f32) -> Natural {
        let size = self.range.text_size.at(m, scale);
        let reading = match &self.time {
            Some(time) => controls::figures_w(&time.ends(), size, m),
            None if self.change => {
                let far = self.range.min.abs().max(self.range.max.abs());
                let whole = self.range.step >= 1.0 && self.range.step.fract() == 0.0;
                let far = format!("+{}{}", controls::fmt(far), if whole { "" } else { ".00" });
                controls::figures_w(&[far], size, m)
            }
            None => controls::readout_w(&self.range, size, m),
        };
        (
            Some(
                reading
                    + self
                        .caption
                        .column(self.range.label.as_deref(), size, m, scale),
            ),
            Some(field_h(&self.range, false, m, scale)),
        )
    }

    fn value(&self) -> Option<OscType> {
        match &self.time {
            Some(time) => Some(OscType::Double(time.secs())),
            None => control::value(&self.range),
        }
    }

    fn info(&self) -> Vec<(String, Value)> {
        match &self.time {
            Some(time) => vec![("value".into(), Value::from(time.secs()))],
            None => control::info(&self.range),
        }
    }

    /// **The field, not the cell.** A number is a strip under its label, and
    /// the run of the cell a row stretched around it is the window's: a drag
    /// begun on that air used to turn the value.
    fn hit_area(&self, input: &Input) -> HitArea {
        HitArea::Rect(self.body(input))
    }

    /// The value is dragged up and down, and an arrow of the stepper is
    /// clicked.
    fn pointer(&self, at: (f64, f64), input: &Input) -> Option<Pointer> {
        Some(if self.step_at(at, input).is_some() {
            Pointer::Default
        } else {
            Pointer::NsResize
        })
    }

    fn press(&mut self, at: (f64, f64), input: &Input) -> Claim {
        if self.time.is_some() {
            return self.press_time(at, input);
        }
        self.whole = true;
        if self.shows_none() {
            // it has no value to drag: the press is the focus, to type one
            return Claim::events(Events::none());
        }
        if let Some(reset) = control::reset(&mut self.range, input) {
            return reset;
        }
        // An arrow of the stepper is a step, by the same rule the keys step
        // it; the rest of the field is the drag it always was.
        if let Some(key) = self.step_at(at, input) {
            self.whole = false;
            return Claim::events(
                control::key(&mut self.range, &key, input.mods).unwrap_or_default(),
            );
        }
        self.drag.press(&self.range, at, input.mods)
    }

    fn drag(&mut self, at: (f64, f64), input: &Input) -> Events {
        if let Some(time) = &mut self.time {
            return time.drag(at.1, input.scale, input.mods);
        }
        let moved = self.drag.drag(&mut self.range, at, input.scale, input.mods);
        // turned, it is no longer about to be typed over
        self.whole &= moved.is_empty();
        moved
    }

    fn release(&mut self, _at: (f64, f64), _inside: bool, _input: &Input) -> Events {
        self.drag.release();
        if let Some(time) = &mut self.time
            && time.release()
            && time.shows().is_some()
        {
            // the mark is where the hand let go of it
            return Events::value(OscType::Double(time.secs()));
        }
        Events::none()
    }

    fn needs(&self) -> Needs {
        Needs {
            live: self.moves(),
            ..control::needs(&self.range)
        }
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn submits(&self) -> bool {
        true
    }

    fn reports_focus(&self) -> bool {
        false
    }

    fn key(&mut self, key: &Key, input: &mut KeyInput) -> Option<Events> {
        // a chord is no figure, whatever its key writes alone
        if matches!(key, Key::Char(_)) && (input.mods.ctrl || input.mods.alt) {
            return None;
        }
        // **A field that reads a bus is moved by a hand on it**
        // (`control::control`): a figure typed over it is refused with the
        // reason, and so is what would correct one, which never reaches what
        // is behind the field
        if self.range.reads.is_some() {
            return match key {
                Key::Char(c) if c.is_ascii_digit() || matches!(c, '.' | ',' | '-') => {
                    Some(Events::refused("", control::DRIVEN))
                }
                Key::Backspace => Some(Events::refused("", control::DRIVEN)),
                _ => None,
            };
        }
        if self.whole && *key == Key::Backspace {
            self.whole = false;
            self.typed = Some(String::new());
            return Some(Events::none());
        }
        if let Some(time) = &mut self.time {
            let taken = time.key(key, &mut self.typed, input.mods);
            self.whole &= taken.is_none();
            return taken;
        }
        let taken = self.figure_key(key, input);
        self.whole &= taken.is_none();
        taken
    }

    fn focused_by_keys(&mut self) {
        self.whole = true;
    }

    fn gives_the_keys_back(&self) -> bool {
        true
    }
    fn blur(&mut self) -> Events {
        self.whole = false;
        let events = self.commit();
        if let Some(time) = &mut self.time {
            time.let_go();
        }
        events
    }

    /// The wheel turns it, a notch a step, wherever the pointer is on it.
    /// Over a time, the part under it.
    fn wheel(&mut self, at: (f64, f64), delta: (f64, f64), input: &Input) -> Option<Events> {
        if self.shows_none() {
            return None;
        }
        if let Some(time) = &self.time {
            if self.range.reads.is_some() {
                return None;
            }
            let back = self.part_at(time, at.0, input);
            let typed = self.typed.take();
            let time = self.time.as_mut()?;
            return Some(time.wheel(typed, back, delta.1, input.mods));
        }
        control::wheel(&mut self.range, &mut self.turned, delta.1, input.mods)
    }

    /// Copy and paste of the value (`control::clip_verb`); a paste drops
    /// what was being typed. **While a figure is being typed the other
    /// editing verbs are the field's too**: there is no caret in it and
    /// nothing of it is selected, so a cut and a delete say so. The part of a
    /// time in hand is selected: a cut and a delete empty it, to be typed.
    fn action_state(
        &self,
        verb: &ActionVerb,
        target: ActionTarget,
        clipboard: &Clip,
    ) -> Option<ActionState> {
        let given = self.gives_the_clipboard();
        let mut clip = control::clip_state(verb, target.clone(), clipboard).filter(|_| !given);
        if let (true, "copy", Some(state)) = (self.shows_none(), verb.name, &mut clip) {
            state.refuse("it shows no value: what it is of has several");
        }
        if let (Some(time), "paste", false) = (&self.time, verb.name, given) {
            let mut state = ActionState::new(verb, target.clone());
            if let Err(why) = pasted_time(time, clipboard) {
                state.refuse(&why);
            }
            clip = Some(state);
        }
        clip.or_else(|| {
            let marked = self.marked() && matches!(verb.name, "cut" | "delete" | "select_all");
            if !self.writing() && !marked {
                return None;
            }
            let has = Has {
                undo: true,
                redo: false,
                selection: marked,
            };
            text_state(verb, target, clipboard, has, Some("the field"))
        })
    }

    fn leaves_clipboard(&self) -> bool {
        !self.writing() && !self.marked()
    }

    fn verb(&mut self, verb: Verb, input: &mut KeyInput) -> Option<Events> {
        if self.gives_the_clipboard() && matches!(verb, Verb::Copy | Verb::Paste) {
            return None;
        }
        let done = match (&mut self.time, verb) {
            (Some(time), Verb::Copy) => {
                input.clipboard.set_text(time.text());
                Some(Events::none())
            }
            (Some(_), Verb::Paste) if self.range.reads.is_some() => {
                Some(Events::refused("paste", control::DRIVEN))
            }
            (Some(time), Verb::Paste) => Some(match pasted_time(time, input.clipboard) {
                Ok(text) => time.paste(&text),
                Err(why) => Events::refused("paste", &why),
            }),
            _ => control::clip_verb(&mut self.range, verb, input),
        };
        if let (Some(events), Verb::Paste) = (&done, verb) {
            self.typed = None;
            self.whole = false;
            self.mixed &= events.is_refusal();
        }
        if done.is_some() || !matches!(verb, Verb::Cut | Verb::Delete | Verb::SelectAll) {
            return done;
        }
        let writing = self.writing();
        match &mut self.time {
            Some(time) if verb == Verb::SelectAll && time.in_hand().is_some() => {
                // what is typed next is the whole time
                time.let_go();
                self.whole = self.typed.is_none();
            }
            _ if self.typed.is_none() && self.whole => {
                if verb == Verb::SelectAll {
                    return Some(Events::none());
                }
                if verb == Verb::Cut {
                    input.clipboard.set_text(&self.figure().text);
                }
                self.whole = false;
                self.typed = Some(String::new());
            }
            Some(time) if self.typed.is_none() && time.in_hand().is_some() => {
                if verb == Verb::Cut {
                    let part = time.in_hand().unwrap_or_default();
                    input.clipboard.set_text(&time.text()[part]);
                }
                self.typed = Some(String::new());
            }
            _ if !writing => return None,
            _ => {}
        }
        Some(Events::none())
    }

    /// An undo gives up the figure being typed.
    fn command(&mut self, name: &str, _input: &mut KeyInput) -> Option<Events> {
        if !self.writing() {
            return None;
        }
        match name {
            "undo" => {
                self.typed = None;
                if let Some(time) = &mut self.time {
                    time.rewrite();
                }
            }
            "redo" => {}
            _ => return None,
        }
        Some(Events::none())
    }

    fn clone_box(&self) -> Box<dyn Element> {
        Box::new(self.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::widget::element::Mods;
    use clausters_gui_draw::rect::Rect;

    fn props(json: &str) -> Map<String, Value> {
        serde_json::from_str(json).unwrap()
    }

    /// The props are a knob's; what a `number` declares for itself is the
    /// field's height and the figure in it.
    #[test]
    fn it_is_a_knob_in_a_field() {
        let m = Metrics::default();
        let mut n = from_props(&props(r#"{"min":0,"max":10,"value":5}"#));
        assert_eq!(
            n.natural(&m, 1.0),
            (None, Some(field_h(&n.range, false, &m, 1.0)))
        );

        let input = Input {
            metrics: &m,
            indent: 0.0,
            rect: Rect::new(0.0, 0.0, 80.0, 24.0),
            scale: 1.0,
            mods: Mods::default(),
            viewport: (400.0, 300.0),
            clicks: 1,
            time: None,
            header: None,
        };
        n.press((40.0, 12.0), &input);
        n.drag((40.0, -8.0), &input);
        assert!(n.range.value > 5.0, "up is more: {}", n.range.value);
        assert_eq!(n.value(), Some(OscType::Float(n.range.value)));
    }

    /// **A figure is typed over a suffix with it or without it**, and
    /// Backspace takes the figure's last character, not the suffix.
    #[test]
    fn a_suffix_is_typed_or_left_out() {
        let mut clipboard = Clip::default();
        let mut input = KeyInput {
            mods: Mods::default(),
            clipboard: &mut clipboard,
            cursor: None,
            range: None,
            now_ms: 0.0,
        };
        let speed = r#"{"min":0.25,"max":4,"step":0.01,"value":1.25,"suffix":"x"}"#;
        for typed in ["1.5x", "1.5"] {
            let mut n = from_props(&props(speed));
            assert_eq!(n.reading(), "1.25x");
            for c in typed.chars() {
                n.key(&Key::Char(c), &mut input);
            }
            n.key(&Key::Enter, &mut input);
            assert_eq!(n.range.value, 1.5, "{typed}");
        }
        let mut n = from_props(&props(speed));
        assert!(n.key(&Key::Char('x'), &mut input).is_none());
        n.key(&Key::Backspace, &mut input);
        assert_eq!(n.typed.as_deref(), Some("1.2"));
    }

    /// **The editing verbs are the field's while a figure is being typed**: a
    /// select all, a delete, a cut and an undo reach nothing behind it, and
    /// with nothing typed they are the document's.
    #[test]
    fn a_figure_being_typed_keeps_the_editing_verbs() {
        let mut n = from_props(&props(r#"{"min":0,"max":10,"value":5}"#));
        let mut clipboard = Clip::default();
        let state = |n: &Number, name: &str| {
            let verb = clausters_editing::verbs::find(clausters_editing::verbs::WINDOW, name)
                .expect("a verb of the window");
            n.action_state(&verb, ActionTarget::Window, &Clip::default())
        };
        let taken = ["undo", "select_all", "delete", "cut"];
        for name in taken {
            assert!(state(&n, name).is_none(), "{name}: nothing is typed");
        }
        let mut input = KeyInput {
            mods: Mods::default(),
            clipboard: &mut clipboard,
            cursor: None,
            range: None,
            now_ms: 0.0,
        };
        n.key(&Key::Char('7'), &mut input);
        assert!(n.key(&Key::Delete, &mut input).is_none(), "the table's");
        for name in taken {
            let refused = matches!(name, "delete" | "cut");
            assert_eq!(state(&n, name).map(|s| !s.enabled), Some(refused), "{name}");
        }
        for verb in [Verb::SelectAll, Verb::Delete, Verb::Cut] {
            assert!(n.verb(verb, &mut input).is_some(), "{verb:?}");
        }
        assert_eq!(n.typed.as_deref(), Some("7"), "and it is still typed");
        assert!(n.command("undo", &mut input).is_some());
        assert_eq!((n.typed.as_deref(), n.range.value), (None, 5.0));
        assert!(n.command("undo", &mut input).is_none(), "the document's");
    }

    /// **A press selects the value whole**: a select all, a delete and a cut
    /// are the field's from then on, a figure takes its place, and one dragged
    /// is not about to be typed over.
    #[test]
    fn a_press_selects_the_value() {
        let m = Metrics::default();
        let mut clipboard = Clip::default();
        let at = Input {
            metrics: &m,
            indent: 0.0,
            rect: Rect::new(0.0, 0.0, 80.0, 24.0),
            scale: 1.0,
            mods: Mods::default(),
            viewport: (400.0, 300.0),
            clicks: 1,
            time: None,
            header: None,
        };
        let mut n = from_props(&props(r#"{"min":0,"max":100,"step":1,"value":50}"#));
        let enabled = |n: &Number, name: &str| {
            let verb = clausters_editing::verbs::find(clausters_editing::verbs::WINDOW, name)
                .expect("a verb of the window");
            let state = n.action_state(&verb, ActionTarget::Window, &Clip::default());
            state.map(|s| s.enabled)
        };
        n.press((10.0, 12.0), &at);
        n.release((10.0, 12.0), true, &at);
        assert_eq!(
            n.figure().hand,
            Some(0..n.reading().len()),
            "and it is seen"
        );
        for name in ["select_all", "delete", "cut"] {
            assert_eq!(enabled(&n, name), Some(true), "{name}");
        }
        let mut input = KeyInput {
            mods: Mods::default(),
            clipboard: &mut clipboard,
            cursor: None,
            range: None,
            now_ms: 0.0,
        };
        assert!(n.verb(Verb::SelectAll, &mut input).is_some());
        assert!(n.verb(Verb::Delete, &mut input).is_some());
        assert_eq!(n.typed.as_deref(), Some(""), "emptied, to be typed");
        n.key(&Key::Char('7'), &mut input);
        n.key(&Key::Enter, &mut input);
        assert_eq!(n.range.value, 7.0);
        assert_eq!(enabled(&n, "delete"), None, "the document's again");

        n.press((10.0, 12.0), &at);
        n.drag((10.0, 2.0), &at);
        assert_eq!(enabled(&n, "delete"), None, "turned, and not selected");
    }

    /// **A field drags a step a pixel**: ten pixels up take a tuning a
    /// hertz at a step of a tenth, Shift ten steps a pixel and Alt a tenth
    /// of one, and a modifier pressed mid-drag goes on from where the value
    /// is rather than jumping.
    #[test]
    fn a_field_drags_a_step_a_pixel() {
        let m = Metrics::default();
        let mut n = from_props(&props(r#"{"min":200,"max":1000,"step":0.1,"value":440}"#));
        let mut input = Input {
            metrics: &m,
            indent: 0.0,
            rect: Rect::new(0.0, 0.0, 80.0, 24.0),
            scale: 1.0,
            mods: Mods::default(),
            viewport: (400.0, 300.0),
            clicks: 1,
            time: None,
            header: None,
        };
        n.press((40.0, 12.0), &input);
        n.drag((40.0, 2.0), &input);
        assert!((n.range.value - 441.0).abs() < 1e-3, "{}", n.range.value);
        input.mods.shift = true;
        n.drag((40.0, 2.0), &input);
        assert!(
            (n.range.value - 441.0).abs() < 1e-3,
            "no jump: {}",
            n.range.value
        );
        n.drag((40.0, -8.0), &input);
        assert!((n.range.value - 451.0).abs() < 1e-3, "{}", n.range.value);
        input.mods = Mods {
            alt: true,
            ..Mods::default()
        };
        n.drag((40.0, -8.0), &input);
        n.drag((40.0, -18.0), &input);
        assert!((n.range.value - 451.1).abs() < 1e-3, "{}", n.range.value);
        n.release((40.0, -18.0), true, &input);
        // at twice the scale, a logical pixel is two device ones
        input.mods = Mods::default();
        input.scale = 2.0;
        n.press((40.0, 12.0), &input);
        n.drag((40.0, -8.0), &input);
        assert!((n.range.value - 452.1).abs() < 1e-3, "{}", n.range.value);
    }

    /// **A number is typed into**: a figure replaces the value shown, Enter
    /// sets it within the range and on the step, the focus going elsewhere
    /// sets it too, and an arrow drops what was typed and steps the value.
    #[test]
    fn a_figure_typed_sets_the_value_on_enter_or_blur() {
        let mut clip = crate::host::clipboard::Clip::default();
        let mut n = from_props(&props(r#"{"min":200,"max":1000,"step":0.1,"value":440}"#));
        let mut type_in = |n: &mut Number, keys: &[Key]| {
            let mut input = KeyInput {
                mods: Mods::default(),
                clipboard: &mut clip,
                cursor: None,
                range: None,
                now_ms: 0.0,
            };
            keys.iter().map(|k| n.key(k, &mut input)).last().flatten()
        };
        let digits = |s: &str| s.chars().map(Key::Char).collect::<Vec<_>>();
        type_in(&mut n, &digits("432,57"));
        assert_eq!(n.range.value, 440.0, "nothing is set while typing");
        assert_eq!(n.typed.as_deref(), Some("432.57"));
        let set = type_in(&mut n, &[Key::Backspace, Key::Enter]).expect("consumed");
        assert!((n.range.value - 432.5).abs() < 1e-3, "{}", n.range.value);
        assert_eq!(set, Events::value(OscType::Float(n.range.value)).at_once());
        type_in(&mut n, &digits("5000"));
        n.blur();
        assert_eq!(n.range.value, 1000.0, "within the range");
        type_in(&mut n, &digits("3"));
        assert_eq!(
            type_in(&mut n, &[Key::Char('x')]),
            Some(Events::none()),
            "a letter reaches nothing behind the figure"
        );
        type_in(&mut n, &[Key::Down]);
        assert!(n.typed.is_none(), "an arrow drops the figure");
        assert!((n.range.value - 999.9).abs() < 1e-3, "{}", n.range.value);
        assert_eq!(
            type_in(&mut n, &[Key::Char('x')]),
            None,
            "a letter is the window's"
        );
    }

    /// A time field in bars of four at two beats a second.
    fn bars(more: &str) -> Number {
        let json = format!(r#"{{"ruler":9,"min":0,"max":3600,"step":0.1{more}}}"#);
        let mut n = from_props(&props(&json));
        let count = TimeCount {
            ruler: crate::host::widget::Ruler::Beats,
            sample_rate: 48_000.0,
            tempo: 2.0,
            quant: 4.0,
            ..TimeCount::default()
        };
        assert!(n.count_in(&count) && !n.count_in(&count), "told once");
        n
    }

    fn shown(n: &Number) -> &str {
        n.time.as_ref().expect("a time").text()
    }

    fn typed(n: &mut Number, keys: &[Key]) -> Vec<Option<Events>> {
        let mut clip = Clip::default();
        let mut input = KeyInput {
            mods: Mods::default(),
            clipboard: &mut clip,
            cursor: None,
            range: None,
            now_ms: 0.0,
        };
        keys.iter().map(|k| n.key(k, &mut input)).collect()
    }

    fn chars(text: &str) -> Vec<Key> {
        text.chars().map(Key::Char).collect()
    }

    /// **A number that names a ruler is written as that ruler counts**, and
    /// reports seconds whole: an `f64`, since an `f32` of ten minutes is off
    /// by samples.
    #[test]
    fn a_number_that_names_a_ruler_is_a_time_in_its_unit() {
        let plain = from_props(&props(r#"{"ruler":9,"max":3600,"value":62.5}"#));
        assert_eq!(shown(&plain), "1:02.500", "clock time until it is told");
        assert_eq!(plain.counts_by(), Some(9));
        let mut n = bars(r#","value":601.0000208333333"#);
        assert_eq!(shown(&n), "301:3.000");
        assert_eq!(n.value(), Some(OscType::Double(601.000_020_833_333_3)));
        assert!(n.set("value", &Value::from(1.25)));
        assert_eq!(shown(&n), "1:3.500");
        // a length is counted from where it starts, from zero
        assert!(n.set("start", &Value::from(1.0)) && n.set("value", &Value::from(2.5)));
        assert_eq!(shown(&n), "1:1.000");
    }

    /// **The whole time is typed, or one part of it**: with no part in hand
    /// a figure replaces them all, and a separator or an arrow goes through
    /// them. One typed as it is shown keeps what is finer.
    #[test]
    fn a_time_is_typed_whole_or_by_its_parts() {
        let mut n = bars(r#","value":0"#);
        typed(&mut n, &chars("5:3,5"));
        assert_eq!(n.figure().text, "5:3.5");
        let set = typed(&mut n, &[Key::Enter]).pop().flatten();
        assert_eq!(set, Some(Events::value(OscType::Double(9.25)).at_once()));
        // Home takes the bar, a separator goes on to the beat, and Escape
        // gives up both
        typed(&mut n, &[Key::Home, Key::Char('7')]);
        assert_eq!(n.figure().text, "7:3.500");
        assert_eq!((n.figure().hand, n.figure().caret), (Some(0..1), Some(1)));
        typed(&mut n, &chars(":2"));
        assert_eq!(shown(&n), "7:3.500", "the beat is typed, not set");
        assert_eq!(n.figure().text, "7:2.500");
        assert_eq!(n.value(), Some(OscType::Double(9.25)), "not set yet");
        typed(&mut n, &[Key::Escape]);
        assert_eq!(n.figure().text, "5:3.500");
        let set = typed(&mut n, &[Key::Home, Key::Char('7'), Key::Right, Key::Enter]).pop();
        assert_eq!(
            set,
            Some(Some(Events::value(OscType::Double(13.25)).at_once()))
        );
        // a letter is no key of the window's while a part is in hand
        assert_eq!(typed(&mut n, &chars("g")), [Some(Events::none())]);
        typed(&mut n, &[Key::Up, Key::Right, Key::Down]);
        assert_eq!(shown(&n), "7:4.499");
        // what is no time changes nothing
        let bad = typed(&mut n, &[Key::Home, Key::Backspace, Key::Enter]);
        assert_eq!(bad.last(), Some(&Some(Events::none())));
        assert_eq!(shown(&n), "7:4.499");
        let mut exact = bars(r#","value":1.2345678"#);
        let text = shown(&exact).to_string();
        typed(&mut exact, &chars(&text));
        assert!(exact.blur().is_empty());
        assert_eq!(exact.value(), Some(OscType::Double(1.234_567_8)));
    }

    /// **The part in hand is what a delete and a cut act on**, and what the
    /// field holds selected is not the view's; with none, both are the
    /// window's.
    #[test]
    fn a_delete_empties_the_part_in_hand() {
        let mut n = bars(r#","value":4.75"#);
        let mut clip = Clip::default();
        let asks = |n: &Number, name: &str, clip: &Clip| {
            let verb = clausters_editing::verbs::find(clausters_editing::verbs::WINDOW, name)
                .expect("a verb of the window");
            n.action_state(&verb, ActionTarget::Window, clip)
        };
        assert!(asks(&n, "delete", &clip).is_none(), "nothing in hand");
        typed(&mut n, &[Key::Home]);
        assert!(asks(&n, "delete", &clip).unwrap().enabled);
        assert!(asks(&n, "undo", &clip).is_none(), "the window's");
        let mut input = KeyInput {
            mods: Mods::default(),
            clipboard: &mut clip,
            cursor: None,
            range: None,
            now_ms: 0.0,
        };
        assert_eq!(n.verb(Verb::Cut, &mut input), Some(Events::none()));
        assert_eq!(clip.text(), "3");
        assert_eq!(n.figure().text, ":2.500");
        let set = typed(&mut n, &[Key::Char('5'), Key::Enter]).pop().flatten();
        assert_eq!(set, Some(Events::value(OscType::Double(8.75)).at_once()));
    }

    /// **A time's last figure stands still**: while its bar goes from one
    /// digit to two, and whichever digits it is written in, what follows the
    /// bar is drawn where it was.
    #[test]
    fn a_time_s_last_figure_stands_still() {
        let run = Rect::new(0.0, 0.0, 200.0, 24.0);
        let end = |value: &str| {
            let n = bars(&format!(r#","value":{value}"#));
            let size = n.range.text_size.declared();
            let text = shown(&n);
            controls::figure_x(run, text, n.room(size), text.len(), size)
        };
        let still = end("4.75");
        for value in ["0", "1.111", "44.25", "400"] {
            assert!((end(value) - still).abs() < 1e-3, "{value}");
        }
    }

    /// **A press takes the part under it**, which a drag turns: eight pixels
    /// a bar, one a thousandth of a beat; and the wheel turns the part it is
    /// over with none in hand.
    #[test]
    fn a_part_is_dragged_and_wheeled_by_itself() {
        let m = Metrics::default();
        let mut n = bars(r#","value":4.75"#);
        assert_eq!(shown(&n), "3:2.500");
        let input = Input {
            metrics: &m,
            indent: 0.0,
            rect: Rect::new(0.0, 0.0, 160.0, 24.0),
            scale: 1.0,
            mods: Mods::default(),
            viewport: (400.0, 300.0),
            clicks: 1,
            time: None,
            header: None,
        };
        let size = n.range.text_size.declared();
        let run = controls::figure_run(n.body(&input), size, false, &m);
        let x = |n: &Number, at: usize| {
            f64::from(controls::figure_x(run, shown(n), n.room(size), at, size)) + 1.0
        };
        let bar = (x(&n, 0), 12.0);
        n.press(bar, &input);
        n.drag((bar.0, 12.0 - 17.0), &input);
        assert_eq!(shown(&n), "5:2.500");
        n.drag((bar.0, 12.0 + 8.0), &input);
        assert_eq!(shown(&n), "2:2.500", "from where the press found it");
        n.release(bar, true, &input);
        let fine = (x(&n, 4), 12.0);
        n.press(fine, &input);
        n.drag((fine.0, 12.0 - 25.0), &input);
        assert_eq!(shown(&n), "2:2.525");
        n.release(fine, true, &input);
        let beat = (x(&n, 2), 12.0);
        n.wheel(beat, (0.0, 1.0), &input);
        assert_eq!(shown(&n), "2:3.525");
        n.wheel(beat, (0.0, -0.5), &input);
        assert_eq!(shown(&n), "2:3.525", "half a notch waits for the other");
        n.wheel(beat, (0.0, -0.5), &input);
        assert_eq!(shown(&n), "2:2.525");
    }

    /// A copy is the time as it is shown, and a paste reads one in the unit.
    #[test]
    fn a_time_is_copied_and_pasted_as_it_is_written() {
        let mut n = bars(r#","value":4.75"#);
        let mut clip = Clip::default();
        let mut input = KeyInput {
            mods: Mods::default(),
            clipboard: &mut clip,
            cursor: None,
            range: None,
            now_ms: 0.0,
        };
        n.verb(Verb::Copy, &mut input);
        n.set("value", &Value::from(0.0));
        let pasted = n.verb(Verb::Paste, &mut input);
        assert_eq!(pasted, Some(Events::value(OscType::Double(4.75))));
        input.clipboard.set_text("soon");
        let refused = n.verb(Verb::Paste, &mut input).expect("answered");
        assert!(refused.is_refusal());
    }

    /// Keys typed into `n`, the last one's events.
    fn keys(n: &mut Number, keys: &str) -> Events {
        let mut clip = crate::host::clipboard::Clip::default();
        let mut input = KeyInput {
            mods: Mods::default(),
            clipboard: &mut clip,
            cursor: None,
            range: None,
            now_ms: 0.0,
        };
        for c in keys.chars() {
            assert!(n.key(&Key::Char(c), &mut input).is_some(), "{c}");
        }
        n.key(&Key::Enter, &mut input).expect("taken")
    }

    /// **A chord reaches the window**, whatever its key writes alone: a
    /// comma, a point and a digit are figures of a time and of a number, and
    /// `Ctrl+,` is neither's.
    #[test]
    fn a_chord_is_no_figure() {
        let mut clip = crate::host::clipboard::Clip::default();
        let mut input = KeyInput {
            mods: Mods {
                ctrl: true,
                ..Mods::default()
            },
            clipboard: &mut clip,
            cursor: None,
            range: None,
            now_ms: 0.0,
        };
        for field in [r#"{"value":0.5}"#, r#"{"value":4800,"unit":"time"}"#] {
            let mut n = from_props(&props(field));
            for c in [',', '.', '-', '1'] {
                assert_eq!(n.key(&Key::Char(c), &mut input), None, "Ctrl+{c}");
            }
            assert!(n.typed.is_none(), "nothing typed in {field}");
        }
    }

    /// **A field a bus drives refuses what is typed over it**, a figure and
    /// the key that would correct one, with the reason: neither reaches what
    /// is behind the field. What starts no figure is not the field's.
    #[test]
    fn a_driven_field_refuses_a_figure() {
        let mut n = from_props(&props(r#"{"value":0.5}"#));
        n.drive(None, Some(30));
        let mut clip = crate::host::clipboard::Clip::default();
        let mut input = KeyInput {
            mods: Mods::default(),
            clipboard: &mut clip,
            cursor: None,
            range: None,
            now_ms: 0.0,
        };
        for key in [Key::Char('-'), Key::Char('6'), Key::Backspace] {
            let refused = n.key(&key, &mut input).expect("answered");
            assert!(refused.is_refusal(), "{key:?}");
        }
        assert_eq!(n.key(&Key::Char('m'), &mut input), None);
        assert_eq!(n.range.value, 0.5);
    }

    /// **In a parent that hugs it is as wide as its widest value**, so what
    /// holds it is measured whole.
    #[test]
    fn a_field_has_a_width_in_a_parent_that_hugs() {
        let m = Metrics::default();
        let n = from_props(&props(r#"{"min":0,"max":2,"warp":"fader"}"#));
        assert_eq!(n.natural(&m, 1.0).0, None, "elastic elsewhere");
        assert_eq!(n.hug(&m, 1.0).0, n.floor(&m, 1.0).0);
        assert!(n.hug(&m, 1.0).0.is_some());
    }

    /// **A figure typed in an `exact` field is taken as it is**, its step being
    /// its arrows' alone.
    #[test]
    fn an_exact_field_takes_the_figure_typed() {
        let json = r#"{"min":1,"max":999,"step":0.1,"value":60,"exact":1}"#;
        let mut n = from_props(&props(json));
        keys(&mut n, "123.45");
        assert_eq!(n.range.value, 123.45);
        assert!(n.set("exact", &serde_json::json!(0)));
        keys(&mut n, "123.45");
        assert!((n.range.value - 123.5).abs() < 0.06, "on its step");
    }

    /// **A time in bars is as wide at any tempo and in any meter**, so what is
    /// beside it stays as they change.
    #[test]
    fn a_time_in_bars_keeps_its_width_as_the_tempo_changes() {
        let m = Metrics::default();
        let floor = |ends: &str, tempo: f64, quant: f64| {
            let mut n = from_props(&props(&format!(r#"{{"ruler":9{ends}}}"#)));
            n.count_in(&TimeCount {
                ruler: crate::host::widget::Ruler::Beats,
                sample_rate: 48_000.0,
                tempo,
                quant,
                ..TimeCount::default()
            });
            n.floor(&m, 1.0).0
        };
        for ends in ["", r#","max":1000000.0"#, r#","change":1,"start":0"#] {
            let at = floor(ends, 1.0, 4.0);
            for (tempo, quant) in [(130.0 / 60.0, 4.0), (130.0 / 60.0, 3.0), (0.5, 4.0)] {
                assert_eq!(floor(ends, tempo, quant), at, "{tempo} {quant} {ends}");
            }
        }
    }

    /// **A change is shown with its sign**, `+0` for none, typed with one or
    /// without, and lands so many steps from none whatever its range begins at.
    #[test]
    fn a_change_has_its_sign() {
        let mut n = from_props(&props(
            r#"{"change":1,"min":-7.3,"max":7.3,"step":0.5,"value":0}"#,
        ));
        assert_eq!(n.figure().text, "+0");
        assert_eq!(
            keys(&mut n, "+2.4"),
            Events::value(OscType::Float(2.5)).at_once()
        );
        assert_eq!(n.figure().text, "+2.50");
        keys(&mut n, "-1");
        assert_eq!(n.figure().text, controls::fmt(-1.0));
        keys(&mut n, "3");
        assert_eq!(n.figure().text, format!("+{}", controls::fmt(3.0)));
        assert_eq!(n.held().unwrap().1, Held::Change(3.0));
    }

    /// **Several values are shown as none**, with nothing to step, turn or
    /// drag, and the one typed is what it shows from there on, the value it
    /// held included.
    #[test]
    fn several_values_show_none_and_take_the_one_typed() {
        let m = Metrics::default();
        for json in [
            r#"{"mixed":1,"min":0,"max":127,"step":1,"value":60,"stepper":1}"#,
            r#"{"mixed":1,"ruler":9,"max":127,"value":60,"stepper":1}"#,
        ] {
            let mut n = from_props(&props(json));
            assert_eq!(n.figure().text, "--");
            let input = Input {
                metrics: &m,
                indent: 0.0,
                rect: Rect::new(0.0, 0.0, 120.0, 24.0),
                scale: 1.0,
                mods: Mods::default(),
                clicks: 1,
                viewport: (400.0, 300.0),
                time: None,
                header: None,
            };
            assert!(n.wheel((10.0, 10.0), (0.0, 1.0), &input).is_none());
            let _ = n.press((10.0, 10.0), &input);
            assert!(n.drag((10.0, -90.0), &input).is_empty());
            let _ = n.release((10.0, -90.0), true, &input);
            assert_eq!(n.figure().text, "--");
            let set = keys(&mut n, "60");
            assert!(!set.is_empty(), "set, though it is the one it held");
            assert_ne!(n.figure().text, "--");
        }
    }

    /// A time that is a change counts from where it is moved from.
    #[test]
    fn a_time_changed_is_written_in_the_ruler_s_unit() {
        let mut n = bars(r#","change":1,"min":-3600,"value":0,"start":4"#);
        assert_eq!(n.figure().text, "+0:0.000");
        assert_eq!(
            keys(&mut n, "-1"),
            Events::value(OscType::Double(-2.0)).at_once()
        );
        assert_eq!(n.figure().text, "-1:0.000");
    }

    /// **A fader's field is typed in decibels**: the figure is a level, what
    /// it reports a gain, and `-inf` is silence.
    #[test]
    fn a_level_is_typed_in_decibels() {
        let json = r#"{"min":0,"max":1.9952623,"value":0.5,"warp":"fader"}"#;
        let mut n = from_props(&props(json));
        assert_eq!(n.figure().text, "-6.0");
        let enter = |n: &mut Number, text: &str| {
            n.typed = Some(text.into());
            n.commit();
            n.range.value
        };
        assert!((enter(&mut n, "-20") - 0.1).abs() < 1e-6);
        assert_eq!(enter(&mut n, "0"), 1.0);
        assert_eq!(enter(&mut n, "-inf"), 0.0);
        assert_eq!(n.figure().text, controls::SILENCE);
        assert_eq!(enter(&mut n, "40"), 1.995_262_3, "no louder than its top");
        let keys = [
            Key::Char('-'),
            Key::Char('i'),
            Key::Char('n'),
            Key::Char('f'),
        ];
        typed(&mut n, &keys);
        assert_eq!(n.typed.as_deref(), Some("-inf"));
    }
}
