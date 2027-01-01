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
use crate::host::widget::element::{
    Claim, Control, ControlPart, Ctx, Element, Events, HitArea, Input, Needs,
};
use crate::host::widget::size::{Natural, control_box};
use crate::host::widget::{TextSize, parse};
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;
use clausters_gui_draw::theme::Tint;

use super::control;
use super::switch_value;

/// A boolean on/off control.
#[derive(Debug, Clone)]
pub struct Toggle {
    pub value: bool,
    pub label: Option<String>,
    pub text_size: TextSize,
    /// The two values the state stands for on the wire.
    pub on: f32,
    pub off: f32,
    /// The `view` prop: the picture -- a box by default, or a switch, or a
    /// button that stays pressed. The state and the values are the same.
    pub view: ToggleView,
    /// The `icon` prop: a glyph of the font drawn with the label.
    pub icon: Option<char>,
    /// The `variant` prop as a button: `"outline"` stands in a box with an
    /// edge while it is off, where the default has neither.
    outlined: bool,
    /// The `lit` prop: what an outlined one is filled with while it is on, a
    /// color of the theme by name or one of its own.
    lit: Option<Tint>,
    /// The `ring` prop: how strong a border of its `lit` color an outlined one
    /// has, on or off, `0` for none: there is something behind it.
    ring: f32,
    /// The `reads` prop: a control bus the state follows, on where it is
    /// nearer `on` than `off`.
    reads: Option<i32>,
}

/// The state `value` stands for: on where it is nearer `on` than `off`.
fn state_of(on: f32, off: f32, value: f32) -> bool {
    (value - on).abs() < (value - off).abs()
}

fn outlined(v: &Value) -> Option<bool> {
    match v.as_str()? {
        "outline" => Some(true),
        "default" => Some(false),
        _ => None,
    }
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
        outlined: props.get("variant").and_then(outlined).unwrap_or(false),
        lit: props
            .get("lit")
            .and_then(Value::as_str)
            .and_then(Tint::parse),
        ring: parse::number(props, "ring", 0.0).clamp(0.0, 1.0),
        reads: None,
    }
}

impl Toggle {
    /// The value the state stands for.
    fn sent(&self) -> f32 {
        if self.value { self.on } else { self.off }
    }

    /// A hand flips it, and it is reported.
    fn flipped(&mut self) -> OscType {
        self.value = !self.value;
        switch_value(self.sent())
    }
}

impl Toggle {
    /// **The whole control**, in whichever pass draws it (`draw`, `draw_live`).
    fn paint(&self, d: &mut Draw, ctx: &Ctx) {
        let size = match self.lone_symbol() {
            Some((caption, _)) => controls::symbol_size(
                &caption,
                self.text_size.at(ctx.metrics, ctx.scale),
                ctx.text_fit,
                ctx.metrics,
            ),
            None => self.text_size.at(ctx.metrics, ctx.scale),
        };
        let (on, label) = (self.value, self.label.as_deref());
        if self.outlined && self.view == ToggleView::Button {
            let lit = self.lit.map(|lit| lit.on(d.theme));
            controls::lit_switch(d, on, label, self.icon, ctx.rect, lit, ctx.hovered, size);
            if self.ring > 0.0 {
                let ink = lit.unwrap_or(d.theme.text_dim);
                controls::ring_switch(d, ctx.rect, ink, self.ring);
            }
            return;
        }
        controls::toggle(
            d,
            on,
            label,
            self.icon,
            ctx.rect,
            self.view,
            ctx.hovered,
            size,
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
            "variant" => outlined(v).map(|on| self.outlined = on).is_some(),
            "lit" => match v.as_str() {
                Some("") => {
                    self.lit = None;
                    true
                }
                word => word
                    .and_then(Tint::parse)
                    .map(|lit| self.lit = Some(lit))
                    .is_some(),
            },
            "ring" => {
                let set = parse::set_f(&mut self.ring, v);
                self.ring = self.ring.clamp(0.0, 1.0);
                set
            }
            "icon" => {
                self.icon = crate::host::menu::icon_of(v);
                true
            }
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
        if control::on_live_layer(self.reads.is_some(), false) {
            self.paint(d, ctx);
        }
    }

    /// On the live layer, while it reads a bus.
    fn draw_live(&self, d: &mut Draw, ctx: &Ctx) {
        if control::on_live_layer(self.reads.is_some(), true) {
            self.paint(d, ctx);
        }
    }

    /// Drawn as a button, its caption may be a lone symbol, which shares its
    /// container's fit ([`Element::lone_symbol`]).
    fn lone_symbol(&self) -> Option<(String, TextSize)> {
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
        let row = control_box(self.text_size.at(m, scale), m).max(m.check_w);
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
        let size = self.text_size.at(m, scale);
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
        let size = self.text_size.at(m, scale);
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
            self.text_size.at(input.metrics, input.scale),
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
        control::needs_of(self.reads)
    }

    fn value_prop(&self) -> Option<&'static str> {
        Some("value")
    }

    fn control(&self) -> Option<Control> {
        Some(Control {
            value: Value::from(i32::from(self.value)),
            continuous: false,
        })
    }

    fn drive(&mut self, _part: Option<&ControlPart>, bus: Option<i32>) {
        self.reads = bus;
    }

    /// It stands where its bus is: on where that is nearer `on`.
    fn bus_value(&self, _part: Option<&ControlPart>, read: f32) -> Value {
        Value::from(i32::from(state_of(self.on, self.off, read)))
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    /// **One drawn as a button is a tool that stays down**: a press on it
    /// leaves the keys with what it acts on, as any tool's does. A checkbox or
    /// a switch keeps them in a form alone.
    fn press_takes_focus(&self, form: bool) -> bool {
        form && self.view != ToggleView::Button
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

    /// **A toggle a bus drives** asks for it, and a reading of it is the
    /// state it is nearest to.
    #[test]
    fn a_toggle_reads_the_state_its_bus_is_nearest_to() {
        let mut t = from_props(&props(r#"{"value": 0, "on": 0.7}"#));
        t.drive(None, Some(7));
        assert_eq!(t.needs().buses, vec![7]);
        let Some(Control { value, continuous }) = t.control() else {
            panic!("it has one value");
        };
        assert_eq!((value, continuous), (Value::from(0), false));
        assert_eq!(t.bus_value(None, 0.6), Value::from(1));
        assert_eq!(t.bus_value(None, 0.2), Value::from(0));
    }

    #[test]
    fn a_set_lands_on_its_own_key_and_declines_the_rest() {
        let mut t = from_props(&props("{}"));
        assert!(t.set("value", &Value::from(1)));
        assert!(t.value);
        assert!(t.set("label", &Value::from("on")));
        assert!(!t.set("nonesuch", &Value::from(1)));
    }

    /// **An outlined switch says what lights it**, a role or a color; a word
    /// that is neither is refused, and an empty one lets go of it.
    #[test]
    fn an_outlined_switch_takes_its_lit_color() {
        let mut t = from_props(&props(
            r#"{"view":"button","variant":"outline","lit":"mute"}"#,
        ));
        assert!(t.outlined);
        assert_eq!(t.lit, Tint::parse("mute"));
        assert!(!t.set("lit", &Value::from("nothing")));
        assert!(t.set("lit", &Value::from("#ff0000")));
        assert!(t.set("lit", &Value::from("")));
        assert_eq!(t.lit, None);
        assert!(t.set("variant", &Value::from("default")) && !t.outlined);
    }
}
