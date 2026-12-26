//! `choice` -- one of several, picked from a list that opens over the window.
//!
//! A combobox with no typing: a field showing the chosen option, and a list of
//! all of them under it. What it holds is the options and which one is
//! current; **the list is not its own**. It asks the host to open one
//! ([`Events::and_popup`]) and is told which row was picked
//! ([`Element::picked`]), so where the list goes, how it scrolls and which
//! keys walk it are the popup layer's ([`crate::host::popup`]) and the same
//! for every list in the window.
//!
//! It was called `menu`, which is the name of the other thing: a tree of
//! entries that report verbs ([`crate::host::menu`]). This one reports a
//! value -- the index of the option -- like every other control.
//!
//! **Or the number the option stands for**, when it has `values`: a list of
//! a plugin's parameter is "Room", "Hall", "Plate" over the values 0, 1, 2 --
//! or 0, 0.5, 1 -- and what it reports, and a `value` set to it, is that
//! number, so a binding to `/node_set` writes the parameter and not the row.

use serde_json::{Map, Value};

use clausters_core::wire::osc::OscType;

use super::control;
use crate::host::graphics::choice::{self, Part, View};
use crate::host::graphics::controls;
use crate::host::menu::Entry;
use crate::host::pointer::Pointer;
use crate::host::widget::element::{
    Claim, Control, ControlPart, Ctx, Element, Events, HitArea, Input, Key, KeyInput, Needs,
    PopupRequest,
};
use crate::host::widget::size::{Natural, label_strip};
use crate::host::widget::{TextSize, parse};
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;

/// A one-of-several chooser: the options, which one is current, and how it is
/// presented.
#[derive(Debug, Clone)]
pub struct Choice {
    pub options: Vec<String>,
    pub index: usize,
    /// The index last asked for, which a list with fewer options than that
    /// does not reach.
    asked: usize,
    pub label: Option<String>,
    caption: controls::CaptionPlace,
    pub text_size: TextSize,
    /// The `view` prop: the picture -- a combobox by default, or a radio
    /// group, a segmented control, tabs, a pager, a list
    /// ([`crate::host::graphics::choice`]). The data, the value and the event
    /// are the same in all of them.
    pub view: View,
    /// The `values` prop: the number each option stands for, when the
    /// choice is over numbers. Empty reports the index.
    pub values: Vec<f64>,
    /// The option the first row of the open list stands for: `0` for a
    /// combobox's, the first gathered tab for a row of tabs that did not fit.
    list_from: usize,
    /// The `reads` prop: a control bus the choice follows, at the option
    /// whose number is nearest it, or its index without `values`.
    reads: Option<i32>,
}

pub(super) fn build(
    props: &Map<String, Value>,
    _blobs: &[Vec<u8>],
) -> Result<Box<dyn Element>, String> {
    Ok(Box::new(from_props(props)))
}

fn view_of(v: &Value) -> Option<View> {
    v.as_str().and_then(View::from_str)
}

fn from_props(props: &Map<String, Value>) -> Choice {
    let options = parse::options(props);
    let asked = props.get("index").and_then(place).unwrap_or(0);
    Choice {
        index: asked.min(options.len().saturating_sub(1)),
        asked,
        options,
        label: parse::label(props),
        caption: controls::CaptionPlace::of(props),
        text_size: parse::text_size(props),
        view: props.get("view").and_then(view_of).unwrap_or_default(),
        values: props.get("values").map(values_of).unwrap_or_default(),
        list_from: 0,
        reads: None,
    }
}

/// The place an `index` says, a whole number however it is written: a
/// parameter's value is a float.
fn place(v: &Value) -> Option<usize> {
    let n = v.as_f64().filter(|n| *n >= 0.0)?;
    Some(n.round() as usize)
}

/// The one of `values` nearest `value`, by its place.
fn nearest(values: &[f64], value: f64) -> Option<usize> {
    values
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| (*a - value).abs().total_cmp(&(*b - value).abs()))
        .map(|(i, _)| i)
}

/// **The option of `count` a value read off a bus stands for**: the one of
/// `values` nearest it, or without them the index it rounds to.
fn read(values: &[f64], count: usize, value: f32) -> Option<usize> {
    let last = count.checked_sub(1)?;
    if values.is_empty() {
        return Some((value.round().max(0.0) as usize).min(last));
    }
    nearest(values, f64::from(value)).map(|at| at.min(last))
}

/// The numbers a `values` prop lists.
fn values_of(v: &Value) -> Vec<f64> {
    v.as_array()
        .map(|items| items.iter().filter_map(Value::as_f64).collect())
        .unwrap_or_default()
}

impl Choice {
    /// The option currently chosen (empty when there are none).
    #[cfg(test)]
    fn current(&self) -> &str {
        self.options.get(self.index).map_or("", String::as_str)
    }

    /// The **body** the parts are drawn in -- the cell minus its label strip
    /// and inset, the same rectangle the renderer draws them in.
    fn body(&self, input: &Input) -> Rect {
        self.body_in(input.rect, input.scale, input.metrics)
    }

    fn body_in(&self, rect: Rect, scale: f32, m: &Metrics) -> Rect {
        let label = self.label.as_deref();
        let size = self.text_size.at(m, scale);
        choice::body_of(
            self.view,
            self.caption.cell(rect, label, size, m, scale),
            self.caption.over(label.is_some()),
            size,
            m,
        )
    }

    fn parts(&self, input: &Input) -> Vec<(Part, Rect)> {
        self.parts_in(input.rect, input.scale, input.metrics)
    }

    /// The parts in a cell `rect`: what the press, the drawing and the part
    /// lit all read.
    fn parts_in(&self, rect: Rect, scale: f32, m: &Metrics) -> Vec<(Part, Rect)> {
        choice::parts(
            self.view,
            &self.options,
            self.body_in(rect, scale, m),
            self.text_size.at(m, scale),
            m,
        )
    }

    /// The list a press opens under `anchor`: the options from `from` on, the
    /// chosen one marked.
    fn list(&mut self, from: usize, anchor: Rect, size: f32) -> PopupRequest {
        self.list_from = from;
        PopupRequest {
            entries: self
                .options
                .iter()
                .enumerate()
                .skip(from)
                .map(|(i, o)| Entry::option(o, i == self.index))
                .collect(),
            anchor,
            text_size: size,
        }
    }

    /// The choice at `to`, or at the last option while there are fewer.
    fn point_at(&mut self, to: usize) {
        self.asked = to;
        self.index = to.min(self.options.len().saturating_sub(1));
    }

    /// Moves the choice to `to` and reports it -- nothing, when it is already
    /// there.
    fn choose(&mut self, to: usize) -> Events {
        if to == self.index || to >= self.options.len() {
            return Events::none();
        }
        self.point_at(to);
        Events::value(self.reported(to))
    }

    /// What option `at` reports: the number it stands for, or its index.
    fn reported(&self, at: usize) -> OscType {
        match self.values.get(at) {
            Some(v) => OscType::Float(*v as f32),
            None => OscType::Int(at as i32),
        }
    }

    /// The option whose number is nearest `value`, which is where a value set
    /// from outside lands.
    fn nearest(&self, value: f64) -> Option<usize> {
        nearest(&self.values, value)
    }
}

impl Choice {
    /// **The whole control**, in whichever pass draws it (`draw`, `draw_live`).
    fn paint(&self, d: &mut Draw, ctx: &Ctx) {
        let size = self.text_size.at(ctx.metrics, ctx.scale);
        // The part under the pointer, read off the same parts the press reads.
        let hover = ctx
            .hovered
            .then_some(ctx.world.cursor)
            .flatten()
            .and_then(|(x, y)| {
                let parts = self.parts_in(ctx.rect, ctx.scale, ctx.metrics);
                choice::part_at(&parts, x, y)
            });
        let label = self.label.as_deref();
        let (over, cell) = self.caption.draw(d, label, ctx.rect, size, ctx.scale);
        choice::draw(
            d,
            self.view,
            &self.options,
            self.index,
            over,
            cell,
            size,
            hover,
        );
    }
}

impl Element for Choice {
    /// The choice under the pointer says its name and the option chosen.
    fn held(&self) -> Option<(Option<&str>, crate::host::widget::Held<'_>)> {
        let chosen = self.options.get(self.index)?;
        Some((
            self.label.as_deref(),
            crate::host::widget::Held::Option(chosen),
        ))
    }

    fn kept(&self) -> &'static [&'static str] {
        &["index"]
    }

    fn set(&mut self, key: &str, v: &Value) -> bool {
        match key {
            "index" => place(v).map(|to| self.point_at(to)).is_some(),
            // A list rides `/gui_set` as its JSON string, the carrier every
            // array prop takes over the scalar wire.
            "options" => {
                self.options = parse::options(&parse::as_array_props("options", v));
                // the two are set in any order
                self.point_at(self.asked);
                true
            }
            "view" => view_of(v).map(|view| self.view = view).is_some(),
            "values" => {
                self.values = values_of(&parse::as_array_props("values", v)["values"]);
                true
            }
            "value" => v
                .as_f64()
                .and_then(|value| self.nearest(value))
                .map(|at| self.point_at(at))
                .is_some(),
            "label" => parse::set_label(&mut self.label, v),
            "label_w" => self.caption.set(v),
            "text_size" => parse::set_size(&mut self.text_size, v),
            _ => false,
        }
    }

    fn needs(&self) -> Needs {
        control::needs_of(self.reads)
    }

    fn value_prop(&self) -> Option<&'static str> {
        Some("index")
    }

    /// Its `index`, or the number an option stands for.
    fn states(&self, key: &str) -> bool {
        matches!(key, "index" | "value")
    }

    fn control(&self) -> Option<Control> {
        Some(Control {
            value: Value::from(self.index),
            continuous: false,
        })
    }

    fn drive(&mut self, _part: Option<&ControlPart>, bus: Option<i32>) {
        self.reads = bus;
    }

    /// It stands where its bus is: at the option that stands for it.
    fn bus_value(&self, _part: Option<&ControlPart>, value: f32) -> Value {
        Value::from(read(&self.values, self.options.len(), value).unwrap_or(self.index))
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

    fn natural(&self, m: &Metrics, scale: f32) -> Natural {
        let size = self.text_size.at(m, scale);
        (
            None,
            Some(
                label_strip(self.caption.over(self.label.is_some()), size, m)
                    + choice::body_air(self.view, m)
                    + choice::body_h(self.view, self.options.len(), size, m),
            ),
        )
    }

    /// Its options side by side, or the chosen one alone, are a line; a list
    /// of them one under another is not.
    fn one_line(&self) -> bool {
        !matches!(self.view, View::Radio | View::List)
    }

    /// Squeezed, a chooser gives up its **label strip** and keeps its body --
    /// the caption names the choice, the body *is* it.
    ///
    /// Across, its body keeps its arrows and marks and cuts its options to an
    /// ellipsis ([`choice::body_min_w`]).
    fn floor(&self, m: &Metrics, scale: f32) -> Natural {
        let size = self.text_size.at(m, scale);
        (
            Some(
                choice::body_min_w(self.view, self.options.len(), size, m)
                    + 2.0 * m.pad
                    + self.caption.column(self.label.as_deref(), size, m, scale),
            ),
            Some(
                choice::body_air(self.view, m)
                    + choice::body_h(self.view, self.options.len(), size, m),
            ),
        )
    }

    /// The **options**, not the chosen one: the set is a prop and the choice is
    /// a value, so a hugged chooser is as wide as its options need and does
    /// not resize when the reader picks a shorter one. A label over it may be
    /// wider still.
    fn hug(&self, m: &Metrics, scale: f32) -> Natural {
        let size = self.text_size.at(m, scale);
        let body = choice::body_w(self.view, &self.options, size, m) + 2.0 * m.pad;
        let label = self
            .label
            .as_deref()
            .filter(|_| self.caption.over(true))
            .map_or(0.0, |t| controls::caption_w(t, size, m));
        let column = self.caption.column(self.label.as_deref(), size, m, scale);
        (Some(body.max(label) + column), self.natural(m, scale).1)
    }

    fn value(&self) -> Option<OscType> {
        Some(self.reported(self.index))
    }

    fn info(&self) -> Vec<(String, Value)> {
        vec![("index".into(), Value::from(self.index))]
    }

    /// **The body the parts are drawn in** -- never the label strip over it or
    /// the cell around it.
    fn hit_area(&self, input: &Input) -> HitArea {
        HitArea::Rect(self.body(input))
    }

    /// The part under the pointer, by its place among the parts.
    fn lit_part(&self, at: (f64, f64), input: &Input) -> Option<usize> {
        self.parts(input)
            .iter()
            .position(|(_, r)| r.contains(at.0, at.1))
    }

    /// The arrow: a press picks, or opens the list.
    fn pointer(&self, _at: (f64, f64), _input: &Input) -> Option<Pointer> {
        Some(Pointer::Default)
    }

    /// A press on a part does what the part is: an option is chosen, a field
    /// or the gathered tabs open their list, an arrow steps. Between the parts
    /// -- the air beside a short row of tabs -- it is still this control's and
    /// does nothing.
    fn press(&mut self, at: (f64, f64), input: &Input) -> Claim {
        let size = self.text_size.at(input.metrics, input.scale);
        let parts = self.parts(input);
        let Some(part) = choice::part_at(&parts, at.0, at.1) else {
            return Claim::take();
        };
        let rect = parts
            .iter()
            .find(|(p, _)| *p == part)
            .map_or(input.rect, |(_, r)| *r);
        Claim::events(match part {
            Part::Option(i) => self.choose(i),
            Part::Prev => self.choose(self.index.saturating_sub(1)),
            Part::Next => self.choose(self.index + 1),
            Part::Field if self.options.is_empty() => Events::none(),
            Part::Field => Events::none().and_popup(self.list(0, rect, size)),
            Part::More(from) => Events::none().and_popup(self.list(from, rect, size)),
        })
    }

    /// The row a hand picked is the option at that position, counted from the
    /// one the list began at.
    fn picked(&mut self, path: &[usize], _input: &Input) -> Events {
        match path {
            [row] => self.choose(self.list_from + row),
            _ => Events::none(),
        }
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    /// **A combobox or a segmented control picked by hand leaves the keys
    /// where they were**: holding them, the one's Space would open its list
    /// again instead of playing, and the other, a strip of tools, would take
    /// the arrows from what its tools act on. Tab reaches them. The options
    /// drawn out keep them in a form alone.
    fn press_takes_focus(&self, form: bool) -> bool {
        form && !matches!(self.view, View::Combo | View::Segmented)
    }

    fn reports_focus(&self) -> bool {
        false
    }

    /// The arrows move the choice, Home and End take it to the first and the
    /// last option -- in every view, the list of a combobox closed.
    fn key(&mut self, key: &Key, _input: &mut KeyInput) -> Option<Events> {
        let last = self.options.len().checked_sub(1)?;
        let to = match key {
            Key::Up | Key::Left => self.index.saturating_sub(1),
            Key::Down | Key::Right => (self.index + 1).min(last),
            Key::Home => 0,
            Key::End => last,
            _ => return None,
        };
        Some(self.choose(to))
    }

    /// Space or Enter opens a combobox's list, as a press on its field does.
    fn activate(&mut self, input: &Input) -> Option<Events> {
        if self.view != View::Combo || self.options.is_empty() {
            return None;
        }
        let size = self.text_size.at(input.metrics, input.scale);
        Some(Events::none().and_popup(self.list(0, self.body(input), size)))
    }

    fn clone_box(&self) -> Box<dyn Element> {
        Box::new(self.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::widget::element::Mods;

    fn props(json: &str) -> Map<String, Value> {
        serde_json::from_str(json).unwrap()
    }

    fn input<'a>(m: &'a Metrics) -> Input<'a> {
        Input {
            metrics: m,
            indent: 0.0,
            rect: Rect::new(0.0, 0.0, 120.0, 24.0),
            scale: 1.0,
            mods: Mods::default(),
            viewport: (400.0, 300.0),
            clicks: 1,
            time: None,
            header: None,
        }
    }

    /// **A choice over numbers reports the number**, and a value set from
    /// outside lands on the option nearest it.
    /// **An index is a whole number however it is written**, a parameter's
    /// value being a float, and it is set before its options or after them.
    #[test]
    fn a_choice_takes_a_float_index_and_its_options_in_any_order() {
        let mut c = from_props(&props(r#"{"options":["a","b","c"],"index":2.0}"#));
        assert_eq!(c.current(), "c");
        assert!(c.set("index", &Value::from(1.0)));
        assert_eq!(c.current(), "b");
        assert!(c.set("index", &Value::from(3)));
        assert_eq!(c.current(), "c", "the last while there are three");
        assert!(c.set("options", &Value::from(r#"["a","b","c","d"]"#)));
        assert_eq!(c.current(), "d");
    }

    #[test]
    fn a_choice_with_values_reports_and_reads_the_number() {
        let mut c = from_props(&props(
            r#"{"options":["Room","Hall","Plate"],"values":[0.0,0.5,1.0]}"#,
        ));
        assert_eq!(c.value(), Some(OscType::Float(0.0)));
        assert_eq!(c.choose(2), Events::value(OscType::Float(1.0)));
        assert!(c.set("value", &Value::from(0.45)));
        assert_eq!(c.current(), "Hall");
        let plain = from_props(&props(r#"{"options":["a","b"],"index":1}"#));
        assert_eq!(plain.value(), Some(OscType::Int(1)), "no values: the index");
        // What `/gui_set` carries a list as: its JSON string.
        assert!(c.set("options", &Value::from(r#"["x","y"]"#)));
        assert_eq!(c.options, ["x", "y"]);
    }

    /// **A choice a bus drives** asks for it, and a reading of it is the
    /// option nearest it.
    #[test]
    fn a_choice_reads_the_option_its_bus_is_nearest_to() {
        let mut c = from_props(&props(
            r#"{"options": ["Room", "Hall", "Plate"], "values": [0, 0.5, 1]}"#,
        ));
        c.drive(None, Some(3));
        assert_eq!(c.needs().buses, vec![3]);
        assert_eq!(c.bus_value(None, 0.45), Value::from(1));
        assert_eq!(c.bus_value(None, 1.0), Value::from(2));
        let plain = from_props(&props(r#"{"options": ["a", "b"]}"#));
        assert_eq!(
            plain.bus_value(None, 7.0),
            Value::from(1),
            "the last there is"
        );
    }

    #[test]
    fn a_combobox_and_a_segmented_control_are_on_the_ring_and_a_press_leaves_the_keys() {
        let combo = from_props(&props(r#"{"options":["a","b"]}"#));
        assert!(combo.accepts_focus() && !combo.press_takes_focus(true));
        let tools = from_props(&props(r#"{"options":["a","b"],"view":"segmented"}"#));
        assert!(tools.accepts_focus() && !tools.press_takes_focus(true));
        let radio = from_props(&props(r#"{"options":["a","b"],"view":"radio"}"#));
        assert!(radio.accepts_focus() && radio.press_takes_focus(true));
        assert!(!radio.press_takes_focus(false), "out of a form");
    }

    #[test]
    fn props_parse_and_the_index_clamps() {
        let m = from_props(&props(r#"{"options":["a","b","c"],"index":9}"#));
        assert_eq!(m.options.len(), 3);
        assert_eq!(m.index, 2, "an index past the end clamps to the last");
        assert_eq!(m.current(), "c");

        let empty = from_props(&props("{}"));
        assert_eq!(empty.index, 0);
        assert_eq!(empty.current(), "", "no options is not a panic");
    }

    /// A press asks for the list and changes nothing; the pick that comes back
    /// is what moves the index and what is reported.
    #[test]
    fn a_press_asks_for_the_list_and_a_pick_chooses_from_it() {
        let metrics = Metrics::default();
        let mut choice = from_props(&props(r#"{"options":["a","b","c"],"index":1}"#));
        let Claim::Take(mut take) = choice.press((10.0, 10.0), &input(&metrics)) else {
            panic!("a chooser takes its press");
        };
        let request = take.events.take_popup().expect("it asks for its list");
        assert_eq!(request.entries.len(), 3);
        assert!(request.entries[1].marked(), "the chosen option is marked");
        assert!(!request.entries[0].marked());
        assert_eq!(request.anchor, choice.body(&input(&metrics)));
        assert_eq!(choice.index, 1, "nothing was chosen by opening it");

        assert_eq!(
            choice.picked(&[2], &input(&metrics)),
            Events::value(OscType::Int(2))
        );
        assert_eq!(choice.index, 2);
        // A row past the options, or a path into a submenu it never had.
        assert_eq!(choice.picked(&[9], &input(&metrics)), Events::none());
        assert_eq!(choice.picked(&[0, 0], &input(&metrics)), Events::none());
        assert_eq!(choice.index, 2);
    }

    #[test]
    fn a_chooser_with_no_options_opens_nothing() {
        let metrics = Metrics::default();
        let mut choice = from_props(&props("{}"));
        assert_eq!(choice.press((10.0, 10.0), &input(&metrics)), Claim::take());
    }

    #[test]
    fn the_options_can_be_set_live_and_the_index_stays_inside_them() {
        let mut choice = from_props(&props(r#"{"options":["a","b","c"],"index":2}"#));
        assert!(choice.set("options", &serde_json::json!(["x"])));
        assert_eq!(choice.options, vec!["x".to_string()]);
        assert_eq!(choice.index, 0);
    }

    fn choice(view: &str) -> Choice {
        from_props(&props(&format!(
            r#"{{"options":["one","two","three"],"index":0,"view":"{view}"}}"#
        )))
    }

    /// The same data and the same event in every view: a press on an option
    /// chooses it.
    #[test]
    fn a_press_on_an_option_chooses_it_in_every_view_that_shows_them() {
        let metrics = Metrics::default();
        for view in ["radio", "segmented", "tabs", "list"] {
            let mut c = choice(view);
            let tall = Input {
                rect: Rect::new(0.0, 0.0, 300.0, 120.0),
                ..input(&metrics)
            };
            let parts = c.parts(&tall);
            let (_, r) = parts[2];
            let at = ((r.x + r.w * 0.5) as f64, (r.y + r.h * 0.5) as f64);
            assert_eq!(
                c.press(at, &tall),
                Claim::value(OscType::Int(2)),
                "view {view}"
            );
            assert_eq!(c.index, 2);
            // The chosen one again is no news.
            assert_eq!(c.press(at, &tall), Claim::take(), "view {view}");
        }
    }

    #[test]
    fn a_pager_steps_and_stops_at_its_ends() {
        let metrics = Metrics::default();
        let mut c = choice("pager");
        let parts = c.parts(&input(&metrics));
        let mid = |r: Rect| ((r.x + r.w * 0.5) as f64, (r.y + r.h * 0.5) as f64);
        let (prev, next) = (mid(parts[0].1), mid(parts[1].1));
        assert_eq!(
            c.press(prev, &input(&metrics)),
            Claim::take(),
            "already first"
        );
        assert_eq!(
            c.press(next, &input(&metrics)),
            Claim::value(OscType::Int(1))
        );
        c.press(next, &input(&metrics));
        assert_eq!(
            c.press(next, &input(&metrics)),
            Claim::take(),
            "already last"
        );
        assert_eq!(c.index, 2);
    }

    /// Tabs that do not fit gather under a last one, whose list holds them: a
    /// pick there counts from the first gathered tab.
    #[test]
    fn gathered_tabs_open_a_list_and_a_pick_counts_from_the_first_of_them() {
        let metrics = Metrics::default();
        let mut c = from_props(&props(
            r#"{"view":"tabs","options":["first tab","second tab","third tab","fourth tab"]}"#,
        ));
        let narrow = Input {
            rect: Rect::new(0.0, 0.0, 150.0, 30.0),
            ..input(&metrics)
        };
        let parts = c.parts(&narrow);
        let (part, r) = *parts.last().unwrap();
        let Part::More(from) = part else {
            panic!("the tabs fit: {parts:?}");
        };
        let at = ((r.x + r.w * 0.5) as f64, (r.y + r.h * 0.5) as f64);
        let Claim::Take(mut take) = c.press(at, &narrow) else {
            panic!("the gathering tab takes its press");
        };
        let request = take.events.take_popup().expect("it lists the rest");
        assert_eq!(request.entries.len(), 4 - from);
        assert_eq!(
            c.picked(&[1], &narrow),
            Events::value(OscType::Int((from + 1) as i32))
        );
    }

    #[test]
    fn a_stacked_view_is_a_row_per_option_tall_and_the_others_are_one_line() {
        let m = Metrics::default();
        let line = choice("pager").natural(&m, 1.0).1.unwrap();
        // a select and the tabs' well are the design system's, a field high
        assert_eq!(choice("combo").natural(&m, 1.0).1, Some(m.field_h));
        assert_eq!(choice("tabs").natural(&m, 1.0).1, Some(m.field_h));
        assert_eq!(choice("segmented").natural(&m, 1.0).1, Some(line));
        assert!(choice("radio").natural(&m, 1.0).1.unwrap() > 2.0 * line);
        // The view is a prop, live like any other.
        let mut c = choice("combo");
        assert!(c.set("view", &serde_json::json!("list")));
        assert_eq!(c.view, View::List);
        assert!(!c.set("view", &serde_json::json!("carousel")));
    }

    #[test]
    fn the_arrows_move_the_choice_and_stop_at_its_ends() {
        let mut c = choice("segmented");
        let mut clip = crate::host::clipboard::Clip::default();
        let mut keys = KeyInput {
            mods: Mods::default(),
            clipboard: &mut clip,
            cursor: None,
            range: None,
            now_ms: 0.0,
        };
        assert_eq!(c.key(&Key::Left, &mut keys), Some(Events::none()));
        assert_eq!(
            c.key(&Key::Right, &mut keys),
            Some(Events::value(OscType::Int(1)))
        );
        assert_eq!(
            c.key(&Key::End, &mut keys),
            Some(Events::value(OscType::Int(2)))
        );
        assert_eq!(c.key(&Key::Enter, &mut keys), None);
    }
}
