//! `toggle` -- a boolean that flips where you click it.
//!
//! The click with no drag behind it: a press flips the state and reports it,
//! and everything after the press is nothing. Which is why it is two lines and
//! not a `Drag` variant.
//!
//! **The state is a boolean; the two values it sends need not be.** What is
//! drawn is a box that is filled or empty, and what is sent is `on` or `off` --
//! `1`/`0` unless the def named another pair, since a bypass lives at
//! `0.0`/`0.7` and a mode at `1`/`2` and neither is a span a widget could be
//! drawn over.

use serde_json::{Map, Value};

use clausters_core::wire::osc::OscType;

use crate::host::graphics::controls::{self, ToggleView};
use crate::host::pointer::Pointer;
use crate::host::widget::element::{Claim, Ctx, Element, Events, HitArea, Input, Live, Needs};
use crate::host::widget::parse;
use crate::host::widget::size::{Natural, control_box};
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;

use super::control::{self, SwitchReads};
use super::switch_value;

/// A boolean on/off control.
#[derive(Debug, Clone)]
pub struct Toggle {
    pub value: bool,
    pub label: Option<String>,
    pub text_size: f32,
    /// The two values the state stands for on the wire.
    pub on: f32,
    pub off: f32,
    /// The `view` prop: the picture -- a box by default, or a switch, or a
    /// button that stays pressed. The state and the values are the same.
    pub view: ToggleView,
    /// The `icon` prop: a glyph of the font drawn with the label.
    pub icon: Option<char>,
    /// The `reads` prop: a control bus the state follows, on where it is
    /// nearer `on` than `off` ([`SwitchReads`]).
    reads: SwitchReads,
}

/// The state `value` stands for: on where it is nearer `on` than `off`.
fn state_of(on: f32, off: f32, value: f32) -> bool {
    (value - on).abs() < (value - off).abs()
}

fn view_of(v: &Value) -> Option<ToggleView> {
    v.as_str().and_then(ToggleView::from_str)
}

pub(super) fn build(
    props: &Map<String, Value>,
    _blobs: &[Vec<u8>],
) -> Result<Box<dyn Element>, String> {
    Ok(Box::new(from_props(props)))
}

fn from_props(props: &Map<String, Value>) -> Toggle {
    Toggle {
        value: props.get("value").and_then(parse::truthy).unwrap_or(false),
        label: parse::label(props),
        text_size: parse::text_size(props),
        on: parse::number(props, "on", 1.0),
        off: parse::number(props, "off", 0.0),
        view: props.get("view").and_then(view_of).unwrap_or_default(),
        icon: props.get("icon").and_then(crate::host::menu::icon_of),
        reads: {
            let mut reads = SwitchReads::default();
            if let Some(v) = props.get("reads") {
                reads.set(v);
            }
            reads
        },
    }
}

impl Toggle {
    /// The value the state stands for.
    fn sent(&self) -> f32 {
        if self.value { self.on } else { self.off }
    }

    /// A hand flips it: reported, and standing over its bus a while.
    fn flipped(&mut self) -> OscType {
        self.value = !self.value;
        self.reads.handed();
        switch_value(self.sent())
    }
}

impl Toggle {
    /// **The whole control**, in whichever pass draws it (`draw`, `draw_live`).
    fn paint(&self, d: &mut Draw, ctx: &Ctx) {
        controls::toggle(
            d,
            self.value,
            self.label.as_deref(),
            self.icon,
            ctx.rect,
            self.view,
            ctx.hovered,
            match self.lone_symbol() {
                Some((caption, _)) => controls::symbol_size(
                    &caption,
                    self.text_size * ctx.scale,
                    ctx.text_fit,
                    ctx.metrics,
                ),
                None => self.text_size * ctx.scale,
            },
        );
    }
}

impl Element for Toggle {
    /// The switch under the pointer says its name and whether it is on.
    fn held(&self) -> Option<(Option<&str>, crate::host::widget::Held<'_>)> {
        Some((
            self.label.as_deref(),
            crate::host::widget::Held::Switch(self.value),
        ))
    }

    fn kept(&self) -> &'static [&'static str] {
        &["value"]
    }

    fn set(&mut self, key: &str, v: &Value) -> bool {
        match key {
            // A number that is the toggle's `on` or its `off` is that state --
            // what a value read back from a bound control arrives as -- and
            // anything else reads as true or false.
            "value" if self.reads.stands() => parse::truthy(v).is_some(),
            "value" => match v.as_f64().map(|x| x as f32) {
                Some(x) if x == self.on && x != self.off => {
                    self.value = true;
                    true
                }
                Some(x) if x == self.off && x != self.on => {
                    self.value = false;
                    true
                }
                _ => parse::truthy(v).map(|b| self.value = b).is_some(),
            },
            "label" => parse::set_label(&mut self.label, v),
            "text_size" => parse::set_size(&mut self.text_size, v),
            "on" => parse::set_f(&mut self.on, v),
            "off" => parse::set_f(&mut self.off, v),
            "view" => view_of(v).map(|view| self.view = view).is_some(),
            "icon" => {
                self.icon = crate::host::menu::icon_of(v);
                true
            }
            "reads" => self.reads.set(v),
            _ => false,
        }
    }

    /// A checkbox's ring is round its box, a switch's round its track, as
    /// the design system's; a toggle button's is the button's.
    fn focus_area(&self, rect: Rect, m: &Metrics) -> Option<(Rect, f32)> {
        let b = controls::toggle_box(rect, self.view, m);
        match self.view {
            ToggleView::Button => None,
            ToggleView::Switch => Some((b, b.h * 0.5)),
            _ => Some((b, m.check_radius)),
        }
    }

    /// In the picture, unless it reads a bus ([`control::on_live_layer`]).
    fn draw(&self, d: &mut Draw, ctx: &Ctx) {
        if control::on_live_layer(self.reads.stands(), false) {
            self.paint(d, ctx);
        }
    }

    /// On the live layer, while it reads a bus.
    fn draw_live(&self, d: &mut Draw, ctx: &Ctx) {
        if control::on_live_layer(self.reads.stands(), true) {
            self.paint(d, ctx);
        }
    }

    /// Drawn as a button, its caption may be a lone symbol, which shares its
    /// container's fit ([`Element::lone_symbol`]).
    fn lone_symbol(&self) -> Option<(String, f32)> {
        if self.view != ToggleView::Button {
            return None;
        }
        let caption = controls::button_text(self.label.as_deref().or(Some("")), self.icon);
        controls::as_lone_symbol(caption.trim_end().to_string(), self.text_size)
    }

    /// A toggle owns its cell: the box and its label sit on one row, so the
    /// box's own side is the floor its height cannot go under -- and drawn as
    /// a button it is one, as tall as a button.
    fn natural(&self, m: &Metrics, scale: f32) -> Natural {
        let row = control_box(self.text_size * scale, m).max(m.check_w);
        (
            None,
            Some(match self.view {
                ToggleView::Button => m.button_h.max(row),
                ToggleView::Switch => row.max(m.switch_h),
                ToggleView::Check => row,
            }),
        )
    }

    /// Its mark whole -- the box, or the switch, or a button's caption cut to
    /// an ellipsis -- and its label cut to nothing: the mark is the control.
    fn floor(&self, m: &Metrics, scale: f32) -> Natural {
        let size = self.text_size * scale;
        let h = control_box(size, m).max(m.check_w);
        let w = match self.view {
            ToggleView::Button => controls::caption_floor(
                controls::button_text(self.label.as_deref().or(Some("")), self.icon).trim_end(),
                size,
                m,
            ),
            ToggleView::Switch => m.switch_w,
            ToggleView::Check => m.check_w,
        };
        (Some(w), Some(h))
    }

    /// The box, and the label beside it when there is one -- the row the drawing
    /// lays out, measured.
    fn hug(&self, m: &Metrics, scale: f32) -> Natural {
        let size = self.text_size * scale;
        let h = self.natural(m, scale).1.unwrap_or(m.button_h);
        let text = controls::button_text(self.label.as_deref().or(Some("")), self.icon);
        let text = text.trim_end();
        // Drawn as a button it is one: as wide as what it says, and never
        // narrower than it is tall.
        if self.view == ToggleView::Button {
            let words = clausters_gui_draw::font::width_in(
                clausters_gui_draw::font::Family::UiMedium,
                text,
                size,
            );
            return (Some((words + 2.0 * m.toggle_x).ceil().max(h)), Some(h));
        }
        let mark = match self.view {
            ToggleView::Switch => m.switch_w,
            _ => m.check_w,
        };
        // The label starts the toggle's gap past the box, and the hug ends
        // where it does, so a hugged toggle never cuts its own words.
        let label = if text.is_empty() {
            0.0
        } else {
            m.check_gap + clausters_gui_draw::font::width(text, size).ceil()
        };
        (Some(mark + label), Some(h))
    }

    fn value(&self) -> Option<OscType> {
        Some(switch_value(self.sent()))
    }

    fn info(&self) -> Vec<(String, Value)> {
        vec![("value".into(), Value::from(self.value))]
    }

    /// **The box and its label, not the row they were placed in.** A toggle is
    /// a small square with a word beside it, and a layout that stretches the
    /// cell across a panel leaves the rest as air -- air that was flipping the
    /// value when it was clicked.
    fn hit_area(&self, input: &Input) -> HitArea {
        HitArea::Rect(controls::toggle_hit(
            input.rect,
            self.view,
            self.label.as_deref(),
            self.text_size * input.scale,
            input.metrics,
        ))
    }

    /// The arrow: a press is a click.
    fn pointer(&self, _at: (f64, f64), _input: &Input) -> Option<Pointer> {
        Some(Pointer::Default)
    }

    fn press(&mut self, _at: (f64, f64), _input: &Input) -> Claim {
        Claim::value(self.flipped())
    }

    fn needs(&self) -> Needs {
        self.reads.needs()
    }

    /// **It stands where its bus is** ([`SwitchReads`]).
    fn tick(&mut self, live: &Live) -> bool {
        let (on, off, state) = (self.on, self.off, self.value);
        let Some(value) = self.reads.follow(live, |v| state_of(on, off, v) == state) else {
            return false;
        };
        let read = state_of(on, off, value);
        let moved = read != self.value;
        self.value = read;
        moved
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn reports_focus(&self) -> bool {
        false
    }

    /// Space or Enter flips it, as a click does.
    fn activate(&mut self, _input: &Input) -> Option<Events> {
        Some(Events::value(self.flipped()))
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

    #[test]
    fn a_press_flips_it_and_reports_the_new_state() {
        let m = Metrics::default();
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
        let mut t = from_props(&props(r#"{"value":1}"#));
        assert_eq!(t.value(), Some(OscType::Int(1)));
        assert_eq!(t.press((10.0, 10.0), &input), Claim::value(OscType::Int(0)));
        assert!(!t.value);
        assert_eq!(t.press((10.0, 10.0), &input), Claim::value(OscType::Int(1)));
    }

    /// **A toggle that reads a bus** stands where the bus is, and a hand's
    /// click stands over it until the bus agrees or the wait runs out.
    #[test]
    fn a_toggle_that_reads_a_bus_follows_it_and_waits_for_a_hand() {
        struct Bus(f32);
        impl crate::host::seams::BusSource for Bus {
            fn control(&self, index: usize) -> f32 {
                if index == 7 { self.0 } else { 0.0 }
            }
            fn level(&self, _bus: i32) -> f32 {
                0.0
            }
        }
        let histories = std::collections::HashMap::new();
        let at = |bus: &'static Bus| Live {
            bus: Some(bus),
            sample_rate: 48_000.0,
            dt: 0.1,
            histories: &histories,
        };
        static ON: Bus = Bus(1.0);
        static OFF: Bus = Bus(0.0);
        let mut t = from_props(&props(r#"{"value": 0, "reads": 7}"#));
        assert_eq!(t.needs().buses, vec![7]);
        assert!(t.tick(&at(&ON)), "it moved to its bus");
        assert!(t.value);
        assert!(t.set("value", &serde_json::json!(0)), "a state sent");
        assert!(t.value, "moves nothing: it stands where its bus is");
        let m = Metrics::default();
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
        assert_eq!(t.press((10.0, 10.0), &input), Claim::value(OscType::Int(0)));
        assert!(!t.tick(&at(&ON)), "a hand's state stands");
        assert!(!t.value);
        for _ in 0..10 {
            t.tick(&at(&ON));
        }
        assert!(t.value, "and the bus takes it back when nobody answers");
        t.press((10.0, 10.0), &input);
        assert!(!t.tick(&at(&OFF)), "the bus agreed");
        assert!(!t.tick(&at(&OFF)));
        assert!(t.tick(&at(&ON)), "and is followed again at once");
    }

    #[test]
    fn a_set_lands_on_its_own_key_and_declines_the_rest() {
        let mut t = from_props(&props("{}"));
        assert!(t.set("value", &Value::from(1)));
        assert!(t.value);
        assert!(t.set("label", &Value::from("on")));
        assert!(!t.set("nonesuch", &Value::from(1)));
    }
}
