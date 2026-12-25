//! **A `number` that is a time**: its value is seconds, shown, typed, dragged
//! and turned in the unit a time ruler counts in -- bars and beats, clock
//! time, samples or a timecode.
//!
//! It names the ruler it is written by (the `ruler` prop, a widget's id) and
//! the host hands it what that one counts in ([`Counting`]'s unit, rate, tempo
//! and bars), at once and whenever it changes, so a field and the ruler over
//! it never read one place in two ways and no window states the unit twice.
//! How a time is written and read is `clausters_core::timing::counting`, the
//! rulers' own; what is here is the hand on it.
//!
//! **Each part is a figure of its own**: the bar, the beat and its
//! thousandths; the minutes, the seconds and the milliseconds. A press takes
//! the one under it, which is then the one typed, stepped and dragged; the
//! wheel turns the one under the pointer. With none in hand what is typed is
//! the whole time. A length says where it lies, `start` or `end` in seconds,
//! since under a changing tempo its bars and beats depend on it.
//!
//! **One that is a change** (`change`) is how far a time is moved: a length
//! with its sign, counted from `start` or `end` on the side it goes to. **One
//! that is `mixed`** shows no time, since the things it is of have several,
//! and is typed whole.
//!
//! **One that `shows` a mark of its ruler's axis** is no value of its own: it
//! stands where the play cursor does, or an edge of the selection, or is as
//! long as the selection ([`Time::stand`]), and what a hand puts in it moves
//! that mark. While a hand is on it, it is the hand's and the mark waits.
//!
//! The value is an `f64` and is reported as one: a time in an `f32` is off by
//! a sample before a minute of audio.

use std::ops::Range as Span;

use serde_json::{Map, Value};

use clausters_core::timing::counting::{Counting, Place, TimeUnit};
use clausters_core::wire::osc::OscType;

use crate::host::widget::TimeCount;
use crate::host::widget::element::{Events, Key, Marks, Mods, Shows};
use crate::host::widget::parse::{number_f64, set_f64};

/// How many logical pixels a drag travels to turn a whole part -- a bar, a
/// beat, a second, a frame -- by one. A fine part takes one a pixel.
const WHOLE_PX: f64 = 8.0;

/// What a time with no `max` is as wide as, in seconds: the last under ten
/// hours.
const WIDE: f64 = 35_999.999;

/// What a time in bars is as wide as at the most, whatever its tempo and its
/// meter: a bar under ten thousand.
const WIDE_BARS: &str = "9999:9.999";

/// A drag under way: where it is counted from, and the time there.
#[derive(Debug, Clone, Copy)]
struct Held {
    y: f64,
    secs: f64,
    mods: Mods,
}

/// The time a `number` is.
#[derive(Debug, Clone)]
pub(super) struct Time {
    /// The widget whose time axis it is written by.
    ruler: i32,
    secs: f64,
    min: f64,
    max: f64,
    step: f64,
    default: Option<f64>,
    /// Where a length starts or ends, in seconds; neither for a place.
    start: Option<f64>,
    end: Option<f64>,
    /// Whether it is a change, written with its sign.
    change: bool,
    /// Whether what it is of has several times: it shows none.
    mixed: bool,
    /// The mark of its ruler's axis it stands at, for one that is no value.
    shows: Option<Shows>,
    /// What its ruler counts in.
    count: TimeCount,
    /// The time as it is written, kept with what it is written from.
    text: String,
    /// Whether `text` holds parts typed and not set yet ([`Self::draft`]).
    drafted: bool,
    /// What `text` was before them.
    before: Option<String>,
    /// The part in hand, counted back from the last: a time that passes the
    /// hour gains one before the rest.
    hand: Option<usize>,
    held: Option<Held>,
    /// What the wheel has turned short of one.
    turned: f64,
}

/// What a field shows for a value that is several.
pub(super) const MIXED: &str = "--";

/// Whether the prop `key` of `props` is on.
pub(super) fn flag(props: &Map<String, Value>, key: &str) -> bool {
    let on = props.get(key).and_then(crate::host::widget::parse::truthy);
    on.unwrap_or(false)
}

/// **Whether a character is one typed**, which a figure being written keeps
/// from the window: not a chord, nor the space, which plays.
pub(super) fn is_letter(c: char, mods: Mods) -> bool {
    c != ' ' && !mods.ctrl && !mods.alt
}

/// The widget `v` names, by its id.
pub(in crate::host::elements) fn named(v: &Value) -> Option<i32> {
    let id = v.as_f64().filter(|id| id.fract() == 0.0)?;
    i32::try_from(id as i64).ok()
}

/// The time of an axis `v` names; the tempo, the meter and the markers are
/// none.
fn marked(v: &Value) -> Option<Shows> {
    Shows::of_name(v.as_str()?)
        .filter(|what| !matches!(what, Shows::Tempo | Shows::Meter | Shows::Markers))
}

/// The seconds prop `v` states, or that it states none.
fn stated(slot: &mut Option<f64>, v: &Value) -> bool {
    *slot = v.as_f64();
    v.is_null() || slot.is_some()
}

impl Time {
    /// The time `props` say, for a number that names a ruler.
    pub(super) fn from_props(props: &Map<String, Value>) -> Option<Time> {
        let ruler = named(props.get("ruler")?)?;
        let min = number_f64(props, "min", 0.0);
        let mut time = Time {
            ruler,
            secs: number_f64(props, "value", min),
            min,
            max: number_f64(props, "max", f64::INFINITY),
            step: number_f64(props, "step", 0.0),
            default: props.get("default").and_then(Value::as_f64),
            start: props.get("start").and_then(Value::as_f64),
            end: props.get("end").and_then(Value::as_f64),
            change: flag(props, "change"),
            mixed: flag(props, "mixed"),
            shows: props.get("shows").and_then(marked),
            count: TimeCount::default(),
            text: String::new(),
            drafted: false,
            before: None,
            hand: None,
            held: None,
            turned: 0.0,
        };
        time.secs = time.within(time.secs);
        time.rewrite();
        Some(time)
    }

    /// The value, its range and where it lies; `false` for a key it does not
    /// read.
    pub(super) fn set(&mut self, key: &str, v: &Value) -> bool {
        let applied = match key {
            "ruler" => named(v).map(|id| self.ruler = id).is_some(),
            "value" => set_f64(&mut self.secs, v),
            "min" => set_f64(&mut self.min, v),
            "max" => set_f64(&mut self.max, v),
            "step" => set_f64(&mut self.step, v),
            "default" => stated(&mut self.default, v),
            "start" => stated(&mut self.start, v),
            "end" => stated(&mut self.end, v),
            "change" => self.turned_into(v, |time| &mut time.change),
            "mixed" => self.turned_into(v, |time| &mut time.mixed),
            "shows" => {
                self.shows = marked(v);
                v.is_null() || self.shows.is_some()
            }
            _ => return false,
        };
        self.rewrite();
        applied
    }

    /// The switch `of` set to `v`: another one is another time, so the hand is
    /// off it.
    fn turned_into(&mut self, v: &Value, of: fn(&mut Self) -> &mut bool) -> bool {
        let Some(on) = crate::host::widget::parse::truthy(v) else {
            return false;
        };
        if std::mem::replace(of(self), on) != on {
            self.hand = None;
            self.held = None;
        }
        true
    }

    /// Whether it shows no time, what it is of having several.
    pub(super) fn mixed(&self) -> bool {
        self.mixed
    }

    pub(super) fn ruler(&self) -> i32 {
        self.ruler
    }

    pub(super) fn secs(&self) -> f64 {
        self.secs
    }

    pub(super) fn text(&self) -> &str {
        &self.text
    }

    /// **The time it is set to, written**: what is said of it while another
    /// is typed over it.
    pub(super) fn set_text(&self) -> &str {
        self.before.as_deref().unwrap_or(&self.text)
    }

    /// **Told what its ruler counts in**; whether that is news.
    pub(super) fn count_in(&mut self, count: &TimeCount) -> bool {
        if self.count == *count {
            return false;
        }
        self.count = count.clone();
        self.hand = None;
        self.held = None;
        self.rewrite();
        true
    }

    /// The mark it stands at, if it is one of its ruler's axis.
    pub(super) fn shows(&self) -> Option<Shows> {
        self.shows
    }

    /// Whether a drag of it is under way.
    pub(super) fn dragged(&self) -> bool {
        self.held.is_some()
    }

    /// **Put where its mark stands**, unless a hand is writing it (`typed`,
    /// parts drafted, a drag). Answers whether it reads as another time.
    pub(super) fn stand(&mut self, marks: &Marks, typed: bool) -> bool {
        if typed || self.drafted || self.held.is_some() {
            return false;
        }
        let (secs, start) = match self.shows {
            Some(Shows::Playhead) => (marks.head, None),
            Some(Shows::SelStart) => (marks.start, None),
            Some(Shows::SelEnd) => (marks.end, None),
            Some(Shows::SelLen) => (marks.end - marks.start, Some(marks.start)),
            _ => return false,
        };
        if secs == self.secs && start == self.start {
            return false;
        }
        self.secs = secs;
        self.start = start;
        let was = std::mem::take(&mut self.text);
        self.rewrite();
        self.text != was
    }

    /// The hand a window defined again finds on it: the part and the drag.
    pub(super) fn carry(&mut self, from: &Time) {
        self.hand = from.hand;
        self.held = from.held;
        if self.ruler == from.ruler {
            self.count = from.count.clone();
            self.rewrite();
        }
    }

    fn counting(&self) -> Counting<'_> {
        let place = match (self.start, self.end) {
            (Some(start), _) => Place::From(start),
            (None, Some(end)) => Place::UpTo(end),
            (None, None) => Place::At,
        };
        Counting {
            unit: self.count.unit(),
            sample_rate: self.count.sample_rate,
            place,
        }
    }

    /// The time written as it is, whatever was being typed over it.
    pub(super) fn rewrite(&mut self) {
        self.drafted = false;
        self.before = None;
        self.text = if self.mixed {
            MIXED.to_string()
        } else {
            self.write(self.secs)
        };
    }

    /// `secs` as it is written: a change with its sign.
    fn write(&self, secs: f64) -> String {
        if self.change {
            self.counting().write_change(secs)
        } else {
            self.counting().write(secs)
        }
    }

    /// The time `text` says.
    fn read(&self, text: &str) -> Option<f64> {
        if self.change {
            self.counting().read_change(text)
        } else {
            self.counting().read(text)
        }
    }

    /// `secs` with its part `back` turned by `by`.
    fn turn(&self, secs: f64, back: usize, by: i64) -> f64 {
        if self.change {
            self.counting().turn_change(secs, back, by)
        } else {
            self.counting().turn(secs, back, by)
        }
    }

    fn within(&self, secs: f64) -> f64 {
        secs.clamp(self.min.min(self.max), self.min.max(self.max))
    }

    /// Takes the time `secs`, within the range, and reports it where it is
    /// another.
    fn take(&mut self, secs: f64) -> Events {
        let secs = self.within(secs);
        // what shows no time has none to be the same as
        let same = (secs == self.secs && !self.mixed) || !secs.is_finite();
        if !same {
            self.secs = secs;
            // the one value everything it is of takes
            self.mixed = false;
        }
        self.rewrite();
        if same {
            return Events::none();
        }
        Events::value(OscType::Double(secs))
    }

    /// Back at its default, for one that has one.
    pub(super) fn reset(&mut self) -> Option<Events> {
        let default = self.default?;
        self.hand = None;
        Some(self.take(default))
    }

    /// Where the part `back` parts before the last is in the time written:
    /// the first for one it has not.
    fn part(&self, back: usize) -> Span<usize> {
        let parts = Counting::parts(&self.text);
        let i = parts.len().saturating_sub(back + 1);
        parts.get(i).cloned().unwrap_or(0..0)
    }

    /// **The part under `x`**, counted back from the last, `at` answering
    /// where a byte of the text is drawn: the one it is on, or the nearest.
    pub(super) fn part_at(&self, x: f32, at: impl Fn(usize) -> f32) -> usize {
        let parts = Counting::parts(&self.text);
        let off = |part: &Span<usize>| {
            let (x0, x1) = (at(part.start), at(part.end));
            (x0 - x).max(x - x1).max(0.0)
        };
        let nearest = (0..parts.len()).min_by(|a, b| off(&parts[*a]).total_cmp(&off(&parts[*b])));
        nearest.map_or(0, |i| parts.len() - 1 - i)
    }

    /// The hand takes the part `back`, a drag of it anchored at `y`.
    pub(super) fn press(&mut self, back: usize, y: f64, mods: Mods) {
        if self.mixed {
            return;
        }
        self.hand = Some(back);
        self.held = Some(Held {
            y,
            secs: self.secs,
            mods,
        });
    }

    /// **One step of a drag up or down**: the time the press found with its
    /// part turned by the travel, Shift ten times as far and Alt a tenth. A
    /// modifier pressed or let go counts on from where the time is.
    pub(super) fn drag(&mut self, y: f64, scale: f32, mods: Mods) -> Events {
        let (Some(mut held), Some(back)) = (self.held, self.hand) else {
            return Events::none();
        };
        if held.mods != mods {
            held = Held {
                y,
                secs: self.secs,
                mods,
            };
            self.held = Some(held);
        }
        let each = if self.counting().fine(back) {
            1.0
        } else {
            WHOLE_PX
        };
        let rate = match (mods.shift, mods.alt) {
            (true, false) => 10.0,
            (false, true) => 0.1,
            _ => 1.0,
        };
        let pixels = (held.y - y) / f64::from(scale.max(f32::MIN_POSITIVE));
        let by = (pixels / each * rate).trunc() as i64;
        let to = self.turn(held.secs, back, by);
        self.take(to)
    }

    /// The drag's end; whether it moved the time.
    pub(super) fn release(&mut self) -> bool {
        self.held.take().is_some_and(|held| held.secs != self.secs)
    }

    /// **A step up or down**: of the part in hand; with none, of the control's
    /// own `step` in clock time and else of a beat, a frame or a sample.
    /// One that shows no time has none to step from.
    pub(super) fn step(&mut self, by: i64) -> Events {
        if self.mixed {
            return Events::none();
        }
        let count = self.counting();
        let to = match self.hand {
            Some(back) => self.turn(self.secs, back, by),
            None if count.is_clock() && self.step > 0.0 => {
                let to = self.secs + by as f64 * self.step;
                (to * 1e9).round() / 1e9
            }
            None => self.turn(self.secs, count.step_part(), by),
        };
        self.take(to)
    }

    /// The wheel over the part `back`: a notch a step, ten with Shift. A
    /// touchpad's fractions add up to one.
    pub(super) fn wheel(
        &mut self,
        typed: Option<String>,
        back: usize,
        steps: f64,
        mods: Mods,
    ) -> Events {
        self.turned += steps * if mods.shift { 10.0 } else { 1.0 };
        let by = self.turned.trunc();
        self.turned -= by;
        self.set_and(typed, |time| {
            let to = time.turn(time.secs, back, by as i64);
            time.take(to)
        })
    }

    /// **The time as it stands with `typed` in it**: over the part in hand,
    /// or instead of all of it; and where what was typed is.
    pub(super) fn with(&self, typed: &str) -> (String, Span<usize>) {
        let over = match self.hand {
            Some(back) => self.part(back),
            None => 0..self.text.len(),
        };
        let text = format!(
            "{}{typed}{}",
            &self.text[..over.start],
            &self.text[over.end..]
        );
        (text, over.start..over.start + typed.len())
    }

    /// Where the part in hand is in the text.
    pub(super) fn in_hand(&self) -> Option<Span<usize>> {
        self.hand.map(|back| self.part(back))
    }

    /// What a Backspace begins from: the part in hand, or the whole.
    fn figure(&self) -> String {
        if self.mixed {
            return String::new();
        }
        self.text[self.in_hand().unwrap_or(0..self.text.len())].to_string()
    }

    /// **Sets the time typed**: nothing for text that is not one, and one
    /// typed as it was shown keeps what is finer than it shows.
    pub(super) fn commit(&mut self, typed: Option<String>) -> Events {
        if typed.is_none() && !self.drafted {
            return Events::none();
        }
        self.draft(typed);
        let text = std::mem::take(&mut self.text);
        self.rewrite();
        if text == self.text {
            return Events::none();
        }
        let read = self.read(&text);
        let set = read.map_or_else(Events::none, |secs| self.take(secs));
        if set.is_empty() { set } else { set.at_once() }
    }

    /// **What was typed, left in the text and not set yet**: a time typed part
    /// by part is one time, set at its end and given up whole. A part left
    /// empty is as it was.
    fn draft(&mut self, typed: Option<String>) {
        if let Some(typed) = typed.filter(|typed| !typed.is_empty()) {
            let text = self.with(&typed).0;
            let was = std::mem::replace(&mut self.text, text);
            self.before.get_or_insert(was);
            self.drafted = true;
        }
    }

    /// Whether parts typed wait to be set.
    pub(super) fn drafted(&self) -> bool {
        self.drafted
    }

    /// What was typed set, and then the time moved by `turn`: one report, of
    /// where it lands.
    fn set_and(&mut self, typed: Option<String>, turn: impl FnOnce(&mut Self) -> Events) -> Events {
        let set = self.commit(typed);
        let moved = turn(self);
        if moved.is_empty() { set } else { moved }
    }

    /// Whether `text` is a time it can take.
    pub(super) fn reads(&self, text: &str) -> bool {
        self.read(text).is_some()
    }

    /// The time `text` says, pasted.
    pub(super) fn paste(&mut self, text: &str) -> Events {
        let read = self.read(text);
        read.map_or_else(Events::none, |secs| self.take(secs))
    }

    /// The hand off it: none of its parts is the one typed.
    pub(super) fn let_go(&mut self) {
        self.hand = None;
        self.turned = 0.0;
    }

    /// The part in hand moved `by` places, from none to the end it moves from.
    fn walk(&mut self, by: i64) {
        if self.mixed {
            return;
        }
        let last = Counting::parts(&self.text).len().saturating_sub(1);
        self.hand = Some(match self.hand {
            Some(back) if by > 0 => back.min(last).saturating_sub(1),
            Some(back) => (back + 1).min(last),
            None if by > 0 => last,
            None => 0,
        });
    }

    /// **The keys**: a figure over the part in hand, or the whole time with
    /// its separators where none is; a separator, Left and Right go to the
    /// next part, Home and End to the first and the last, Up and Down step.
    /// Escape gives up what is typed, in every part, then the part.
    pub(super) fn key(
        &mut self,
        key: &Key,
        typed: &mut Option<String>,
        mods: Mods,
    ) -> Option<Events> {
        let first = |time: &Time| Counting::parts(&time.text).len().saturating_sub(1);
        Some(match key {
            Key::Char(c) if c.is_ascii_digit() => {
                typed.get_or_insert_with(String::new).push(*c);
                Events::none()
            }
            Key::Char('.' | ',' | ':' | ';') if self.hand.is_some() => {
                self.draft(typed.take());
                self.walk(1);
                Events::none()
            }
            Key::Char(c @ ('.' | ',' | ':' | ';' | '-' | '+')) if *c != '+' || self.change => {
                let c = if *c == ',' { '.' } else { *c };
                typed.get_or_insert_with(String::new).push(c);
                Events::none()
            }
            Key::Backspace => {
                typed.get_or_insert_with(|| self.figure()).pop();
                Events::none()
            }
            // **a mark of the axis, given, is no longer in the hand**: what a
            // key or a verb does next is the window's, at that mark
            Key::Enter => {
                let set = self.commit(typed.take());
                if self.shows.is_some() {
                    self.let_go();
                }
                set
            }
            // a letter is no part of a time, and no key of the window's while
            // one is being written
            Key::Char(c)
                if is_letter(*c, mods)
                    && (typed.is_some() || self.drafted || self.hand.is_some()) =>
            {
                Events::none()
            }
            Key::Escape if typed.is_some() || self.drafted => {
                *typed = None;
                self.rewrite();
                Events::none()
            }
            Key::Escape if self.hand.is_some() => {
                self.hand = None;
                Events::none()
            }
            Key::Left | Key::Right => {
                self.draft(typed.take());
                self.walk(if *key == Key::Right { 1 } else { -1 });
                Events::none()
            }
            Key::Home | Key::End if self.mixed => Events::none(),
            // the ends of the axis it is a mark of, with none of it in hand
            Key::Home | Key::End
                if self.shows.is_some()
                    && self.hand.is_none()
                    && typed.is_none()
                    && !self.drafted =>
            {
                return None;
            }
            Key::Home | Key::End => {
                self.draft(typed.take());
                self.hand = Some(if *key == Key::End { 0 } else { first(self) });
                Events::none()
            }
            Key::Up | Key::Down => {
                let by = if mods.shift { 10 } else { 1 };
                let by = if *key == Key::Up { by } else { -by };
                self.set_and(typed.take(), |time| time.step(by))
            }
            _ => return None,
        })
    }

    /// **The times it can be, as wide as they are written**: its ends, each
    /// digit standing for any other. Never the value, so the field keeps one
    /// width while it is turned. In bars, an end far away is a longer or a
    /// shorter figure with every tempo and every meter, so it is no wider than
    /// [`WIDE_BARS`]: what is around the field stays as the tempo changes. A
    /// value past that is as wide as it is written.
    pub(super) fn ends(&self) -> [String; 2] {
        let in_bars = matches!(self.count.unit(), TimeUnit::Beats { .. });
        let far = match self.change {
            true => format!("+{WIDE_BARS}"),
            false => WIDE_BARS.to_string(),
        };
        let past = self.text.len() > far.len();
        [self.min, self.max].map(|end| {
            let written = self.write(if end.is_finite() { end } else { WIDE });
            if !in_bars || written.len() <= far.len() && end.is_finite() {
                written
            } else if past {
                self.text.clone()
            } else {
                far.clone()
            }
        })
    }
}
