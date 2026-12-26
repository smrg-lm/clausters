//! `label` -- static text in a rect.
//!
//! The first leaf to move behind the trait, and the smallest complete one: four
//! props, one draw, a natural height, and the wheel falling through it. What
//! used to be an arm in `build`, `apply`, `size`, the frame's walk and the
//! bare-surface query is this file.

use clausters_core::wire::osc::OscType;
use serde_json::{Map, Value};

use crate::host::graphics::controls;
use crate::host::widget::element::{Ctx, Element, Marks, Needs, Shown, Shows};
use crate::host::widget::size::{Natural, ellipsis_w, line_box};
use crate::host::widget::{Align, TextSize, TimeCount, parse};
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::font;
use clausters_gui_draw::metrics::Metrics;

/// Static text. `wrap` word-wraps it on the font's advance (off, a single line
/// clipped with an ellipsis); `align` places each line in the rect.
///
/// `live` makes the text a **reading**: something written many times a
/// second, as a clock's is. It is then drawn on the window's live layer, so a
/// write costs the label's own triangles and not the window's picture -- and
/// it sizes nothing, since a container that followed it would be laid out on
/// every write.
#[derive(Debug, Clone)]
pub struct Label {
    pub text: String,
    pub text_size: TextSize,
    pub wrap: bool,
    pub align: Align,
    pub live: bool,
    /// The `dot` prop: a role of the theme a dot before the text is drawn
    /// in -- a state, as a status line shows one.
    pub dot: Option<String>,
    /// The `muted` prop: the text in the theme's dimmed role.
    pub muted: bool,
    /// The `variant` prop: what the label is -- text, a field's caption,
    /// the help under a field, a badge ([`controls::LabelVariant`]).
    pub variant: controls::LabelVariant,
    /// The `widest` prop: the widest text it will show, whose room it keeps
    /// whatever it shows now. It is then a number that changes, in figures as
    /// wide as one another.
    pub widest: Option<String>,
    /// **What it reads of a ruler's axis** (`shows`, with `ruler`): its text
    /// is then the axis' to say and it is a reading whatever `live` says.
    axis: Option<Axis>,
    /// Whether its `text_size` was named: a variant's text is otherwise at
    /// its size of the type scale.
    sized: bool,
}

/// The tempo or the time signature at the play cursor of a ruler's axis.
#[derive(Debug, Clone)]
struct Axis {
    ruler: i32,
    what: Shows,
    count: TimeCount,
    /// Where the play cursor stood when the text was written.
    head: Option<f64>,
}

impl Axis {
    fn from_props(props: &Map<String, Value>) -> Option<Self> {
        let what = Shows::of_name(props.get("shows")?.as_str()?)?;
        Some(Axis {
            ruler: i32::try_from(props.get("ruler")?.as_i64()?).ok()?,
            what: matches!(what, Shows::Tempo | Shows::Meter).then_some(what)?,
            count: TimeCount::default(),
            head: None,
        })
    }

    /// The text at second `head`: nothing where the axis states none.
    fn read(&self, head: f64) -> String {
        match self.what {
            Shows::Tempo => self.count.tempo_at(head).map(|bpm| {
                let bpm = (bpm * 100.0).round() / 100.0;
                format!("{bpm} BPM")
            }),
            _ => self.count.meter_at(head),
        }
        .unwrap_or_default()
    }
}

pub(super) fn build(
    props: &Map<String, Value>,
    _blobs: &[Vec<u8>],
) -> Result<Box<dyn Element>, String> {
    Ok(Box::new(from_props(props)))
}

/// The props a `label` node carries, read once -- shared by the constructor
/// and by the tests beside it.
fn from_props(props: &Map<String, Value>) -> Label {
    let axis = Axis::from_props(props);
    Label {
        text: props
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        text_size: parse::text_size(props),
        wrap: props.get("wrap").and_then(parse::truthy).unwrap_or(false),
        align: Align::parse(props),
        live: axis.is_some() || props.get("live").and_then(parse::truthy).unwrap_or(false),
        axis,
        dot: props
            .get("dot")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        muted: props.get("muted").and_then(parse::truthy).unwrap_or(false),
        variant: props
            .get("variant")
            .and_then(Value::as_str)
            .and_then(controls::LabelVariant::from_str)
            .unwrap_or_default(),
        widest: props.get("widest").and_then(widest_of),
        sized: props.contains_key("text_size"),
    }
}

/// The `widest` text a label is told, none for an empty one.
fn widest_of(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

impl Label {
    /// How it is drawn: what every measure of it reads too.
    fn look(&self) -> controls::LabelLook {
        controls::LabelLook {
            dot: None,
            muted: self.muted,
            variant: self.variant,
            figures: self.widest.is_some(),
        }
    }

    /// The scale its text is drawn at: its `text_size`, or its variant's
    /// size of the type scale when it named none.
    fn size(&self, m: &Metrics, scale: f32) -> f32 {
        match self.variant.size(m).filter(|_| !self.sized) {
            Some(size) => size,
            None => self.text_size.at(m, scale),
        }
    }

    /// The line one line of it stands on.
    fn line(&self, m: &Metrics, scale: f32) -> f32 {
        let size = self.size(m, scale);
        match self.variant.line(m) {
            Some(line) if !self.sized => line.max(font::height(size)),
            _ => line_box(size, m),
        }
    }

    fn paint(&self, d: &mut Draw, ctx: &Ctx) {
        let look = controls::LabelLook {
            dot: self.dot.as_deref().and_then(|role| d.theme.get(role)),
            ..self.look()
        };
        controls::draw_label_as(
            d,
            &self.text,
            ctx.rect,
            self.size(ctx.metrics, ctx.scale),
            self.wrap,
            self.align,
            look,
        );
    }
}

impl Element for Label {
    fn kept(&self) -> &'static [&'static str] {
        &[]
    }

    fn set(&mut self, key: &str, v: &Value) -> bool {
        match key {
            "text" => v.as_str().map(|s| self.text = s.to_string()).is_some(),
            "text_size" => {
                let set = parse::set_size(&mut self.text_size, v);
                self.sized |= set;
                set
            }
            "wrap" => parse::truthy(v).map(|b| self.wrap = b).is_some(),
            "live" => parse::truthy(v).map(|b| self.live = b).is_some(),
            "dot" => {
                self.dot = v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
                true
            }
            "widest" => {
                self.widest = widest_of(v);
                true
            }
            "muted" => parse::truthy(v).map(|b| self.muted = b).is_some(),
            "variant" => v
                .as_str()
                .and_then(controls::LabelVariant::from_str)
                .map(|x| self.variant = x)
                .is_some(),
            "align" => v
                .as_str()
                .and_then(Align::from_str)
                .map(|a| self.align = a)
                .is_some(),
            _ => false,
        }
    }

    fn counts_by(&self) -> Option<i32> {
        self.axis.as_ref().map(|axis| axis.ruler)
    }

    fn count_in(&mut self, count: &TimeCount) -> bool {
        let Some(axis) = self.axis.as_mut().filter(|axis| axis.count != *count) else {
            return false;
        };
        axis.count = count.clone();
        axis.head = None;
        true
    }

    fn shows(&self) -> Option<Shown> {
        let what = self.axis.as_ref()?.what;
        Some(Shown { what, held: false })
    }

    fn stand(&mut self, marks: &Marks) -> bool {
        if let Some(axis) = self.axis.as_mut().filter(|a| a.head != Some(marks.head)) {
            axis.head = Some(marks.head);
            self.text = axis.read(marks.head);
        }
        false
    }

    fn draw(&self, d: &mut Draw, ctx: &Ctx) {
        if !self.live {
            self.paint(d, ctx);
        }
    }

    /// A reading is the whole of what a live label draws: its rect is the
    /// window's picture, and the text over it is what a write changes.
    fn draw_live(&self, d: &mut Draw, ctx: &Ctx) {
        if self.live {
            self.paint(d, ctx);
        }
    }

    fn live_prop(&self, key: &str) -> bool {
        self.live && key == "text"
    }

    fn natural(&self, m: &Metrics, scale: f32) -> Natural {
        (
            None,
            // A wrapped label's line count follows its string, which is data:
            // it stays elastic and clips what does not fit.
            (!self.wrap).then(|| self.line(m, scale)),
        )
    }

    /// One line high, wrapped or not -- a wrapped label shorter than its
    /// text clips the lines that do not fit, never the first -- and as narrow
    /// as an ellipsis: a line that does not fit is cut, so the text sets no
    /// width of its own.
    fn floor(&self, m: &Metrics, scale: f32) -> Natural {
        let size = self.size(m, scale);
        (Some(ellipsis_w(size)), Some(self.line(m, scale)))
    }

    /// A label's `text` is a presentation prop resolved at a mutation point, so
    /// a container fitted to its content is as wide as the line it draws. A
    /// **wrapped** label is the exception on both axes: its width is what wraps
    /// it, so it has none of its own.
    fn hug(&self, m: &Metrics, scale: f32) -> Natural {
        let size = self.size(m, scale);
        let family = self.look().family();
        // what it keeps room for, or what it says
        let text = self.widest.as_deref();
        let sizes = text.is_some() || !self.live;
        let words = |text: &str| font::width_in(family, text, size);
        let text = text.map_or(words(&self.text), |widest| {
            words(widest).max(words(&self.text))
        });
        (
            // A reading sizes nothing: its text is written on a tick, and a
            // container fitted to it would be laid out on each one.
            (!self.wrap && sizes).then(|| match self.variant {
                controls::LabelVariant::Text => text + 2.0 * m.pad,
                variant => (text + 2.0 * variant.inset(m)).ceil(),
            }),
            self.natural(m, scale).1,
        )
    }

    /// A wrapped label is as tall as the lines its text wraps into at `w`,
    /// inside the inset it draws its text in -- and never less than a line.
    fn height_for(&self, w: f32, m: &Metrics, scale: f32) -> Option<f32> {
        if !self.wrap || self.live {
            return None;
        }
        let size = self.size(m, scale);
        let mut avail = (w - 2.0 * self.variant.inset(m)).max(1.0);
        if self.dot.is_some() {
            avail = (avail - 2.0 * (font::height(size) * 0.4).max(1.0) - m.pad).max(1.0);
        }
        let lines = font::wrap_in(self.variant.family(), &self.text, avail, size)
            .len()
            .max(1) as f32;
        let advance = match self.variant.line(m) {
            Some(line) if !self.sized => line,
            _ => font::line_advance(size),
        };
        Some((lines * advance).max(self.line(m, scale)))
    }

    fn value(&self) -> Option<OscType> {
        None
    }

    fn info(&self) -> Vec<(String, Value)> {
        vec![("text".into(), Value::from(self.text.clone()))]
    }

    fn needs(&self) -> Needs {
        Needs {
            live: self.live,
            ..Needs::default()
        }
    }

    /// A label puts marks on its rect and navigates nothing: in a window with
    /// one navigation group, its pixels are that axis with something written
    /// on them, so the wheel means there what it means over a lane.
    fn is_bare_surface(&self) -> bool {
        true
    }

    fn clone_box(&self) -> Box<dyn Element> {
        Box::new(self.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(json: &str) -> Map<String, Value> {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn text_props_parse_and_default() {
        let l = from_props(&props(
            r#"{"text":"hi","text_size":3.5,"wrap":1,"align":"center"}"#,
        ));
        assert_eq!(l.text, "hi");
        assert_eq!(l.text_size, TextSize::Scale(3.5));
        assert!(l.wrap);
        assert_eq!(l.align, Align::Center);

        let l = from_props(&props(r#"{"text":"hi"}"#));
        assert_eq!(l.text_size, TextSize::default());
        assert!(!l.wrap);
        assert_eq!(l.align, Align::Start);
    }

    /// **A label told the widest text it shows keeps that room**: what it
    /// says now moves nothing, and every figure of it is as wide.
    #[test]
    fn a_label_told_its_widest_text_keeps_its_room() {
        let m = Metrics::default();
        let wide = |text: &str| {
            let l = from_props(&props(&format!(
                r#"{{"text":"{text}","live":1,"widest":"-60.0 dB"}}"#
            )));
            l.hug(&m, 1.0).0
        };
        let kept = wide("-60.0 dB");
        assert!(kept.is_some());
        assert_eq!(wide("0 dB"), kept);
        assert_eq!(wide("-11.1 dB"), kept);
    }

    /// **A reading is drawn on the live layer and sizes nothing.** A label
    /// that says `live` leaves its rect to the window's picture and draws its
    /// text over it, where a write of the text is the only thing redrawn; a
    /// container fitted to its content does not follow it.
    #[test]
    fn a_live_label_draws_its_text_on_the_live_layer() {
        use crate::host::world::World;
        use clausters_gui_draw::paint::Mesh;
        use clausters_gui_draw::rect::Rect;
        use clausters_gui_draw::theme::Theme;

        let m = Metrics::default();
        let theme = Theme::default();
        let world = World::default();
        let ctx = Ctx {
            world: &world,
            metrics: &m,
            rect: Rect::new(0.0, 0.0, 200.0, 20.0),
            indent: 0.0,
            clip: None,
            scale: 1.0,
            time: None,
            focused: false,
            hovered: false,
            clock: 0.0,
            text_fit: 1.0,
            covered: 0.0,
            header: None,
        };
        let drawn = |label: &Label, live: bool| {
            let mut mesh = Mesh::new();
            let mut d = Draw::new(&mut mesh, &m, &theme);
            if live {
                label.draw_live(&mut d, &ctx);
            } else {
                label.draw(&mut d, &ctx);
            }
            !mesh.is_empty()
        };
        let plain = from_props(&props(r#"{"text":"12.3 s"}"#));
        assert!(drawn(&plain, false) && !drawn(&plain, true));
        assert!(!plain.live_prop("text") && !plain.needs().live);
        assert!(plain.hug(&m, 1.0).0.is_some());

        let reading = from_props(&props(r#"{"text":"12.3 s","live":true}"#));
        assert!(!drawn(&reading, false) && drawn(&reading, true));
        assert!(reading.live_prop("text") && reading.needs().live);
        assert!(!reading.live_prop("text_size"), "its size is the picture's");
        assert!(reading.hug(&m, 1.0).0.is_none(), "it sizes nothing");
    }

    /// **A status line's label**: a dot before the text in its state's role,
    /// and the text muted -- the dot's role set again as the state moves.
    #[test]
    fn a_label_with_a_dot_draws_it_in_its_role_and_mutes_its_text() {
        use crate::host::world::World;
        use clausters_gui_draw::paint::Mesh;
        use clausters_gui_draw::rect::Rect;
        use clausters_gui_draw::theme::Theme;

        let m = Metrics::default();
        let theme = Theme::default();
        let world = World::default();
        let ctx = Ctx {
            world: &world,
            metrics: &m,
            rect: Rect::new(0.0, 0.0, 300.0, 24.0),
            indent: 0.0,
            clip: None,
            scale: 1.0,
            time: None,
            focused: false,
            hovered: false,
            clock: 0.0,
            text_fit: 1.0,
            covered: 0.0,
            header: None,
        };
        let colors = |label: &Label| {
            let mut mesh = Mesh::new();
            label.draw(&mut Draw::new(&mut mesh, &m, &theme), &ctx);
            mesh.colors_by_y().map(|(_, c)| c).collect::<Vec<_>>()
        };
        let mut l = from_props(&props(
            r#"{"text":"Python | system | ready","dot":"success","muted":1}"#,
        ));
        let drawn = colors(&l);
        assert!(drawn.contains(&theme.success), "the dot");
        assert!(!drawn.contains(&theme.text), "no text at full strength");
        assert!(l.set("dot", &Value::from("warning")));
        assert!(colors(&l).contains(&theme.warning));
        assert!(l.set("dot", &Value::from("")));
        assert!(!colors(&l).contains(&theme.warning), "no dot");
    }

    /// A wrapped label's line count follows its string, which is data -- so it
    /// stays elastic and clips, while an unwrapped one knows its one line.
    #[test]
    fn only_an_unwrapped_label_knows_its_height() {
        let m = Metrics::default();
        let one = from_props(&props(r#"{"text":"hi"}"#));
        assert_eq!(
            one.natural(&m, 1.0).1,
            Some(line_box(one.text_size.at(&m, 1.0), &m))
        );
        assert_eq!(
            from_props(&props(r#"{"text":"hi","wrap":1}"#))
                .natural(&m, 1.0)
                .1,
            None
        );
    }

    #[test]
    fn a_set_lands_on_its_own_key_and_declines_the_rest() {
        let mut l = from_props(&props(r#"{"text":"hi"}"#));
        assert!(l.set("text", &Value::from("bye")));
        assert_eq!(l.text, "bye");
        assert!(l.set("align", &Value::from("end")));
        assert_eq!(l.align, Align::End);
        assert!(!l.set("nonesuch", &Value::from(1)));
    }

    /// **A `text_size` set live is the one its def would give**: clamped to the
    /// legible range, as every element's is.
    #[test]
    fn a_live_text_size_is_clamped_as_the_defs() {
        let from_def = from_props(&props(r#"{"text":"hi","text_size":40}"#));
        let mut live = from_props(&props(r#"{"text":"hi"}"#));
        assert!(live.set("text_size", &serde_json::json!(40)));
        assert_eq!(live.text_size, from_def.text_size);
    }
}
