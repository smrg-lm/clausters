//! **A length a def says**: a number of logical pixels, or the size table's
//! role that holds it.
//!
//! A number is the author's own and the window's scale is all that moves it. A
//! role is a name out of the table every widget is sized from
//! ([`Metrics`]), so a layout that names one follows the table: a density, a
//! theme's sizes and a window's own reach it as they reach a button.

use clausters_gui_draw::font;
use clausters_gui_draw::metrics::{Metrics, snap_px};
use serde_json::Value;

/// The most roles one length adds up.
const TERMS: usize = 4;

/// The longest length there is, in logical pixels: past any content a hand
/// scrolls through, and short of where adding a pixel to an `f32` is lost.
const LONGEST: f32 = 1_000_000.0;

/// A declared length: see the module.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Length {
    /// Logical pixels.
    Px(f32),
    /// One role of the size table, or the sum of several: a strip as tall as
    /// the rows it is made of. Each is its place in [`Metrics::NAMES`].
    Roles([Option<usize>; TERMS]),
}

impl Length {
    /// The wire's form: a number, a role's name, or an array of names, which
    /// is their sum. `None` for anything else, a name that is no role
    /// included, and the prop is as though it were not there.
    pub fn parse(v: &Value) -> Option<Length> {
        let place = |v: &Value| {
            let name = v.as_str()?;
            Metrics::NAMES.iter().position(|role| *role == name)
        };
        match v {
            Value::Number(n) => n
                .as_f64()
                .map(|n| Length::Px((n as f32).clamp(-LONGEST, LONGEST))),
            Value::String(_) => Some(Length::Roles([Some(place(v)?), None, None, None])),
            Value::Array(names) if (1..=TERMS).contains(&names.len()) => {
                let mut roles = [None; TERMS];
                for (slot, name) in roles.iter_mut().zip(names) {
                    *slot = Some(place(name)?);
                }
                Some(Length::Roles(roles))
            }
            _ => None,
        }
    }

    /// [`parse`](Length::parse) of `key` among `props`.
    pub fn of(props: &serde_json::Map<String, Value>, key: &str) -> Option<Length> {
        props.get(key).and_then(Length::parse)
    }

    /// The length in the pixels of a placement at `scale`, whose table is `m`.
    pub fn px(self, m: &Metrics, scale: f32) -> f32 {
        match self {
            Length::Px(v) => snap_px(v, scale),
            Length::Roles(roles) => roles.iter().flatten().map(|i| m.nth(*i)).sum(),
        }
    }

    /// The length in logical pixels, whatever scale `m` is at.
    pub fn logical(self, m: &Metrics) -> f32 {
        match self {
            Length::Px(v) => v,
            Length::Roles(_) => self.px(m, m.ui_scale) / m.ui_scale.max(0.01),
        }
    }

    /// The wire's form of it.
    pub fn to_json(self) -> Value {
        match self {
            Length::Px(v) => Value::from(v),
            Length::Roles(roles) => {
                let mut names: Vec<Value> = roles
                    .iter()
                    .flatten()
                    .map(|i| Value::from(Metrics::NAMES[*i]))
                    .collect();
                if names.len() == 1 {
                    names.remove(0)
                } else {
                    Value::Array(names)
                }
            }
        }
    }
}

/// **The size a widget's text is written at**: a glyph scale the script
/// sent, or the text role of the size table it takes. A widget that names
/// none takes [`TextSize::default`], the host's text, so a density or a theme
/// resizes it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TextSize {
    /// A glyph scale, in the window's logical units.
    Scale(f32),
    /// A role, by its place in [`Metrics::NAMES`].
    Role(usize),
}

impl Default for TextSize {
    /// The table's own text.
    fn default() -> Self {
        TextSize::named("text_scale").expect("a role of the table")
    }
}

impl TextSize {
    /// The text role called `name`, one of those the table keeps as glyph
    /// scales (its name ends in `_scale`).
    pub fn named(name: &str) -> Option<TextSize> {
        let i = Metrics::NAMES.iter().position(|role| *role == name)?;
        name.ends_with("_scale").then_some(TextSize::Role(i))
    }

    /// The wire's form: a number, held to a legible range, or a text role.
    pub fn parse(v: &Value) -> Option<TextSize> {
        match v {
            Value::String(name) => TextSize::named(name),
            v => v
                .as_f64()
                .map(|n| TextSize::Scale((n as f32).clamp(1.0, 16.0))),
        }
    }

    /// The scale it draws at in a placement at `scale`, whose table is `m`.
    pub fn at(self, m: &Metrics, scale: f32) -> f32 {
        match self {
            TextSize::Scale(v) => font::quantize_size(v) * scale,
            TextSize::Role(i) => m.nth(i),
        }
    }

    /// The scale it draws at in the default table: what a width worked out
    /// before there is a placement to ask is measured at.
    pub fn declared(self) -> f32 {
        self.at(&Metrics::default(), 1.0)
    }

    /// How large it is against the table's own text.
    pub fn over_text(self, m: &Metrics) -> f32 {
        self.at(m, m.ui_scale) / m.text_scale.max(0.01)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// **A length is a number, a role or a sum of roles**, reads back as it
    /// was said, and a role follows the table it is read from.
    #[test]
    fn a_length_is_a_number_or_the_roles_it_names() {
        let mut m = Metrics::default();
        for said in [json!(12.5), json!("button_h"), json!(["ruler_h", "pad"])] {
            let length = Length::parse(&said).expect("a length");
            assert_eq!(length.to_json(), said);
        }
        let of = |v: Value| Length::parse(&v).expect("a length");
        assert_eq!(of(json!(12.0)).px(&m.resolved(2.0), 2.0), 24.0);
        assert_eq!(of(json!("button_h")).px(&m, 1.0), m.button_h);
        assert_eq!(of(json!(["ruler_h", "pad"])).px(&m, 1.0), m.ruler_h + m.pad);
        let twice = m.resolved(2.0);
        assert_eq!(of(json!("button_h")).px(&twice, 2.0), twice.button_h);
        assert_eq!(of(json!("button_h")).logical(&twice), m.button_h);
        m.overlay([("button_h", 18.0)]);
        assert_eq!(of(json!("button_h")).px(&m, 1.0), 18.0);
        for bad in [
            json!("no_such_role"),
            json!([]),
            json!(["pad", 3]),
            json!(null),
        ] {
            assert_eq!(Length::parse(&bad), None, "{bad}");
        }
    }

    /// **A text with no size of its own is the table's**, so a density or a
    /// role set by hand resizes it, and one that names a number is its own.
    #[test]
    fn a_text_size_follows_the_table_unless_it_is_a_number() {
        let mut m = Metrics::default();
        let (table, own) = (TextSize::default(), TextSize::parse(&json!(2.0)).unwrap());
        assert_eq!(table.at(&m, 1.0), m.text_scale);
        assert_eq!(own.over_text(&m), 2.0 / m.text_scale);
        m.overlay([("text_scale", 1.0)]);
        assert_eq!((table.at(&m, 1.0), own.at(&m, 1.0)), (1.0, 2.0));
        assert_eq!(own.at(&m.resolved(2.0), 2.0), 4.0);
        assert_eq!(
            TextSize::parse(&json!("caption_scale")),
            TextSize::named("caption_scale")
        );
        assert_eq!(TextSize::parse(&json!("button_h")), None, "no text role");
        assert_eq!(TextSize::parse(&json!(99.0)), Some(TextSize::Scale(16.0)));
    }
}
