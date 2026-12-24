//! **An equalizer's bands over its spectrum** (the `bands` prop): the response
//! they make together, drawn over what the effect is given, and a point for
//! each that a hand moves.
//!
//! The rules are the core's ([`clausters_core::graphs::bands`]): what a band
//! is, what its width says in the unit its control has, and the response, the
//! server's own sections'. What is here is where a point stands on the
//! spectrum's frequency axis and on the axis of gains beside it, and what a
//! hand on it does: a drag is its frequency and its gain, the wheel its width.
//!
//! **A value of a band is a control's**, so one that names a declared
//! parameter ([`Shown::params`]) is a view of it as a dial is: the hand's
//! gestures on it are the parameter's, and a curve that drives it moves the
//! point. One that names none is said to whoever owns the view, `"band"` with
//! the band's name and the values that moved.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use clausters_core::graphs::bands::{Band, Response};
use clausters_core::wire::osc::OscType;

use super::SignalElement;
use crate::host::graphics::signal::spectrum;
use crate::host::ruler;
use crate::host::widget::element::{Claim, ControlPart, Events, Input, PointTip, Take};
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;

/// How much sharper a notch of the wheel makes a band.
const NOTCH: f64 = 1.1;

/// How wide the axis of gains is each way from zero, where no `band_range`
/// says it, in dB.
pub const RANGE: f32 = 24.0;

/// One band as the wire says it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Shown {
    #[serde(flatten)]
    pub band: Band,
    /// The declared parameter each of its parts shows, by the part's name.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub params: HashMap<String, i32>,
}

/// The point a hand has: which, and how far from it the hand took it.
#[derive(Debug, Clone, PartialEq)]
struct Held {
    name: String,
    off: (f64, f64),
}

/// **The bands a spectrum shows**.
#[derive(Debug, Clone, Default)]
pub struct Bands {
    list: Vec<Shown>,
    /// The bus that drives each part a curve does.
    reads: HashMap<ControlPart, i32>,
    held: Option<Held>,
}

/// **The `bands` prop read**: a list, or its JSON text. `None` for what is
/// neither, and for no band at all.
pub fn parse(v: &Value) -> Option<Bands> {
    let list: Vec<Shown> = match v {
        Value::String(text) => serde_json::from_str(text).ok()?,
        other => serde_json::from_value(other.clone()).ok()?,
    };
    (!list.is_empty()).then(|| Bands {
        list,
        ..Bands::default()
    })
}

/// Where the bands are drawn: the field, and what its two axes span.
struct Field {
    body: Rect,
    nyquist: f64,
    scale: crate::spectrogram::FreqScale,
    f_lo: f64,
    /// The window of the frequency axis: its start and its length.
    view: (f64, f64),
    /// The gain at the top, in dB.
    range: f64,
}

impl Field {
    fn x(&self, hz: f64) -> f64 {
        let hz = hz.clamp(0.0, self.nyquist);
        let at = ruler::hz_to_display(hz, self.nyquist, self.scale, self.f_lo);
        f64::from(self.body.x) + (at - self.view.0) / self.view.1 * f64::from(self.body.w)
    }

    fn hz(&self, x: f64) -> f64 {
        let at = self.view.0 + (x - f64::from(self.body.x)) / f64::from(self.body.w) * self.view.1;
        ruler::display_to_hz(at.clamp(0.0, 1.0), self.nyquist, self.scale, self.f_lo)
    }

    fn y(&self, db: f64) -> f64 {
        let at = (0.5 - db / (2.0 * self.range)).clamp(0.0, 1.0);
        f64::from(self.body.y) + at * f64::from(self.body.h)
    }

    fn db(&self, y: f64) -> f64 {
        let at = (y - f64::from(self.body.y)) / f64::from(self.body.h);
        (0.5 - at.clamp(0.0, 1.0)) * 2.0 * self.range
    }

    /// Where `band`'s point stands.
    fn point(&self, band: &Band) -> (f64, f64) {
        (self.x(band.freq), self.y(band.db()))
    }
}

/// What a band is at, in words: what the status bar and its tip say.
fn said(band: &Band) -> String {
    let hz = if band.freq >= 1000.0 {
        format!("{:.2} kHz", band.freq / 1000.0)
    } else {
        format!("{:.0} Hz", band.freq)
    };
    let gain = band
        .gain
        .filter(|_| band.shape.has_gain())
        .map_or(String::new(), |g| format!(", {g:.1} dB"));
    let off = if band.on { "" } else { ", off" };
    format!("{hz}{gain}, Q {:.2}{off}", band.q())
}

impl Bands {
    fn at(&self, name: &str) -> Option<usize> {
        self.list.iter().position(|b| b.band.name == name)
    }

    /// Whether a curve drives any of them.
    pub fn driven(&self) -> bool {
        !self.reads.is_empty()
    }

    /// The buses the curves that drive them write.
    pub fn buses(&self) -> impl Iterator<Item = i32> {
        self.reads.values().copied()
    }

    /// The prop as it stands.
    pub fn props(&self) -> Value {
        serde_json::to_value(&self.list).unwrap_or_default()
    }

    /// Whether any part shows a declared parameter.
    pub fn shows_params(&self) -> bool {
        self.list.iter().any(|b| !b.params.is_empty())
    }

    /// **What is stated anew is what it shows**, the point a hand has still in
    /// its hand.
    pub fn restated(&mut self, new: Option<Bands>) -> Option<Bands> {
        let mut new = new?;
        new.held = self.held.take().filter(|h| new.at(&h.name).is_some());
        Some(new)
    }

    /// The parts that show a parameter, each with it.
    pub fn parts(&self) -> Vec<(ControlPart, i32)> {
        let mut parts: Vec<(ControlPart, i32)> = self
            .list
            .iter()
            .flat_map(|b| {
                let of =
                    move |(part, id): (&String, &i32)| ((b.band.name.clone(), part.clone()), *id);
                b.params.iter().map(of)
            })
            .collect();
        parts.sort();
        parts
    }

    pub fn drive(&mut self, part: &ControlPart, bus: Option<i32>) {
        match bus {
            Some(bus) => self.reads.insert(part.clone(), bus),
            None => self.reads.remove(part),
        };
    }

    pub fn show(&mut self, (name, part): &ControlPart, value: &Value) {
        let at = self.at(name);
        if let (Some(at), Some(value)) = (at, value.as_f64()) {
            self.list[at].band.put(part, value);
        }
    }

    /// What a reading of the bus that drives `part` shows it at: its value,
    /// held to its range; a list's step stays where it stands.
    pub fn bus_value(&self, (name, part): &ControlPart, read: f32) -> Value {
        let Some(at) = self.at(name) else {
            return Value::from(read);
        };
        let mut band = self.list[at].band.clone();
        if part != "shape" {
            band.put(part, f64::from(read));
        }
        band.worth(part).map_or(Value::from(read), Value::from)
    }

    pub fn part_said(&self, (name, _): &ControlPart) -> Option<String> {
        self.at(name).map(|at| said(&self.list[at].band))
    }

    /// **The band whose point is under `at`**, the nearest of those in reach.
    fn under(&self, field: &Field, at: (f64, f64), m: &Metrics) -> Option<usize> {
        let reach = f64::from((m.point_radius + m.hit_slop).max(6.0));
        let far = |b: &Shown| {
            let (x, y) = field.point(&b.band);
            (x - at.0).hypot(y - at.1)
        };
        let near = self.list.iter().enumerate().map(|(i, b)| (i, far(b)));
        near.filter(|(_, d)| *d <= reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// **Band `at` changed by `change`**, and what moved of it said: each part
    /// under the parameter it shows, the rest together to the owner.
    fn moved(&mut self, at: usize, change: impl FnOnce(&mut Band)) -> Events {
        let shown = &mut self.list[at];
        let was = shown.band.clone();
        change(&mut shown.band);
        let mut out = Events::none();
        let mut own = Vec::new();
        for part in ["freq", "gain", "width"] {
            let value = shown
                .band
                .worth(part)
                .filter(|v| was.worth(part) != Some(*v));
            let Some(value) = value else { continue };
            if shown.params.contains_key(part) {
                let part = (was.name.clone(), part.to_string());
                out = out.chain(Events::part(part, value, true));
            } else {
                own.extend([OscType::String(part.into()), OscType::Float(value as f32)]);
            }
        }
        if own.is_empty() {
            return out;
        }
        let mut args = vec![OscType::String("band".into()), OscType::String(was.name)];
        args.extend(own);
        out.and(args)
    }

    /// The response, the line of no gain and the points.
    fn draw(&self, d: &mut Draw, field: &Field) {
        let (mesh, m, theme) = d.parts();
        let body = field.body;
        let zero = field.y(0.0) as f32;
        mesh.line(
            [body.x, zero],
            [body.x + body.w, zero],
            m.divider_w,
            theme.grid,
        );
        let response = Response::new(self.list.iter().map(|b| &b.band), 2.0 * field.nyquist);
        let columns = body.w.max(1.0) as usize;
        let at = |c: usize| {
            let x = body.x + body.w * c as f32 / columns as f32;
            let db = response.db(field.hz(f64::from(x)));
            [x, field.y(db) as f32]
        };
        let mut prev = at(0);
        for c in 1..=columns {
            let next = at(c);
            mesh.line(prev, next, m.trace_w, theme.trace);
            prev = next;
        }
        for shown in &self.list {
            let (x, y) = field.point(&shown.band);
            let inside = x >= f64::from(body.x) && x <= f64::from(body.x + body.w);
            if !inside {
                continue;
            }
            let held = self
                .held
                .as_ref()
                .is_some_and(|h| h.name == shown.band.name);
            let color = if shown.band.on {
                theme.point
            } else {
                theme.text_dim
            };
            let radius = m.point_radius * if held { 1.5 } else { 1.0 };
            mesh.disc(x as f32, y as f32, radius, color);
        }
    }
}

impl SignalElement {
    /// Where its bands are drawn in `rect`, at the rate they were last drawn
    /// at; `None` with none, or no room.
    fn band_field(&self, rect: Rect, m: &Metrics) -> Option<Field> {
        self.bands.as_ref()?;
        let rate = self.freq_rate(self.band_rate.get());
        let (nyquist, f_lo) =
            spectrum::axis_geometry(rate, self.spectral.freq_scale, self.spectral.tuning);
        let body = spectrum::regions(
            rect,
            self.display.label.is_some(),
            self.editor.strip(),
            self.editor.y_strip(),
            (self.spectral.db_floor, self.spectral.db_ceil),
            m,
        )
        .body;
        (body.w > 0.0 && body.h > 0.0).then(|| Field {
            body,
            nyquist,
            scale: self.spectral.freq_scale,
            f_lo,
            view: self.freq_window(rate),
            range: f64::from(self.band_range),
        })
    }

    /// The bands drawn over the spectrum, at `rate`.
    pub(super) fn draw_bands(&self, d: &mut Draw, rect: Rect, rate: f64) {
        self.band_rate.set(rate);
        if let (Some(bands), Some(field)) = (&self.bands, self.band_field(rect, d.m)) {
            bands.draw(d, &field);
        }
    }

    /// The band under `at` and the field it is on.
    fn band_under(&self, at: (f64, f64), input: &Input) -> Option<(usize, Field)> {
        let field = self.band_field(input.rect, input.metrics)?;
        let under = self.bands.as_ref()?.under(&field, at, input.metrics)?;
        Some((under, field))
    }

    /// Whether a band's point is under `at`, or in the hand.
    pub(super) fn on_band(&self, at: (f64, f64), input: &Input) -> bool {
        self.bands.as_ref().is_some_and(|b| b.held.is_some())
            || self.band_under(at, input).is_some()
    }

    /// A point's name and what its band is at.
    pub(super) fn band_tip(&self, at: (f64, f64), input: &Input) -> Option<PointTip> {
        let (under, field) = self.band_under(at, input)?;
        let band = &self.bands.as_ref()?.list[under].band;
        let (x, y) = field.point(band);
        let r = input.metrics.point_radius;
        Some(PointTip {
            text: format!("{}: {}", band.name, said(band)),
            anchor: Rect::new(x as f32 - r, y as f32 - r, 2.0 * r, 2.0 * r),
        })
    }

    /// A press on a point takes it, and moves nothing.
    pub(super) fn band_press(&mut self, at: (f64, f64), input: &Input) -> Claim {
        let Some((under, field)) = self.band_under(at, input) else {
            return Claim::Decline;
        };
        let bands = self.bands.as_mut().expect("one is under the hand");
        let band = &bands.list[under].band;
        let (x, y) = field.point(band);
        bands.held = Some(Held {
            name: band.name.clone(),
            off: (x - at.0, y - at.1),
        });
        Claim::Take(Take::default())
    }

    /// The point in the hand goes with it: along the axis its frequency, up
    /// and down its gain, where it has one that does anything.
    pub(super) fn band_drag(&mut self, at: (f64, f64), input: &Input) -> Events {
        let field = self.band_field(input.rect, input.metrics);
        let (Some(field), Some(bands)) = (field, self.bands.as_mut()) else {
            return Events::none();
        };
        let Some((held, i)) = bands
            .held
            .clone()
            .and_then(|h| bands.at(&h.name).map(|i| (h, i)))
        else {
            return Events::none();
        };
        let (x, y) = (at.0 + held.off.0, at.1 + held.off.1);
        let (was_x, was_y) = field.point(&bands.list[i].band);
        bands.moved(i, |band| {
            // an axis the hand did not move along leaves its value as it is
            if (x - was_x).abs() > 1e-3 {
                band.put("freq", field.hz(x));
            }
            if band.shape.has_gain() && (y - was_y).abs() > 1e-3 {
                band.put("gain", field.db(y));
            }
        })
    }

    pub(super) fn band_release(&mut self) {
        if let Some(bands) = &mut self.bands {
            bands.held = None;
        }
    }

    /// **The wheel over a point is its width**, a notch up sharper; elsewhere,
    /// or over one with no width to set, it is what holds the view's.
    pub(super) fn band_wheel(
        &mut self,
        at: (f64, f64),
        steps: f64,
        input: &Input,
    ) -> Option<Events> {
        let (under, _) = self.band_under(at, input)?;
        let bands = self.bands.as_mut()?;
        bands.list[under].band.width?;
        Some(bands.moved(under, |band| band.sharpen(NOTCH.powf(steps))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::widget::element::{Element, Mods};
    use serde_json::json;

    fn view(bands: Value) -> SignalElement {
        let props = json!({"view": "spectrum", "bus": -1, "bands": bands, "sample_rate": 48000,
                           "ruler_y": "value", "ruler": 1});
        let props = props.as_object().unwrap().clone();
        crate::host::elements::build::signal_element(&props, &[]).unwrap()
    }

    fn two(params: Value) -> Value {
        json!([
            {"name": "body", "freq": 1000.0, "gain": 6.0, "width": 0.5, "unit": "rq",
             "gain_range": [-12.0, 12.0], "width_range": [0.1, 2.0], "params": params},
            {"name": "low", "freq": 60.0, "shape": "high_pass"},
        ])
    }

    fn input(m: &Metrics) -> Input<'_> {
        Input {
            metrics: m,
            indent: 0.0,
            rect: Rect::new(0.0, 0.0, 400.0, 200.0),
            scale: 1.0,
            mods: Mods::default(),
            viewport: (400.0, 300.0),
            clicks: 1,
            time: None,
            header: None,
        }
    }

    fn at(el: &SignalElement, i: usize, m: &Metrics) -> (f64, f64) {
        let field = el.band_field(input(m).rect, m).unwrap();
        field.point(&el.bands.as_ref().unwrap().list[i].band)
    }

    /// **A drag of a point is its frequency and its gain**, said to the owner
    /// with the band's name and only what moved; a filter's point, which no
    /// gain moves, goes along its axis alone.
    #[test]
    fn a_point_is_moved_by_the_hand() {
        let m = Metrics::default();
        let mut el = view(two(json!({})));
        let from = at(&el, 0, &m);
        assert_eq!(
            Element::press(&mut el, from, &input(&m)),
            Claim::Take(Take::default()),
            "a press moves nothing"
        );
        let up = el.drag((from.0, from.1 - 10.0), &input(&m));
        let said = up.into_messages();
        let [
            OscType::String(tag),
            OscType::String(name),
            OscType::String(part),
            OscType::Float(db),
        ] = &said[0][..]
        else {
            panic!("one value moved: {said:?}");
        };
        assert_eq!((&**tag, &**name, &**part), ("band", "body", "gain"));
        assert!(*db > 6.0 && *db <= 12.0, "{db}");
        let past = el.drag((from.0 + 40.0, -500.0), &input(&m));
        assert_eq!(past.into_messages()[0].len(), 6, "both");
        let body = el.bands.as_ref().unwrap().list[0].band.clone();
        assert_eq!(body.gain, Some(12.0), "to its range");
        assert!(body.freq > 1000.0);
        assert!(el.drag((from.0 + 40.0, -500.0), &input(&m)).is_empty());
        let mut again = view(two(json!({})));
        again.carry_view(&el);
        let goes_on = again.drag((from.0 + 40.0, -500.0), &input(&m));
        assert_eq!(
            goes_on.into_messages()[0].len(),
            6,
            "a window defined again"
        );
        again.carry_view(&view(json!([])));
        assert!(again.bands.is_some(), "whatever it was before");
        el.release((0.0, 0.0), true, &input(&m));

        let low = at(&el, 1, &m);
        Element::press(&mut el, low, &input(&m));
        el.drag((low.0 + 20.0, low.1 - 50.0), &input(&m));
        let low = el.bands.as_ref().unwrap().list[1].band.clone();
        assert!(low.freq > 60.0 && low.gain.is_none());
        assert_eq!(
            Element::press(&mut el, (200.0, 199.0), &input(&m)),
            Claim::Decline
        );
    }

    /// **The wheel over a point is its width**, in the unit its control has;
    /// it goes on to what holds the view elsewhere.
    #[test]
    fn the_wheel_over_a_point_is_its_width() {
        let m = Metrics::default();
        let mut el = view(two(json!({})));
        let (body, low) = (at(&el, 0, &m), at(&el, 1, &m));
        let up = Element::wheel(&mut el, body, (0.0, 1.0), &input(&m));
        assert!(up.is_some());
        let width = el.bands.as_ref().unwrap().list[0].band.width.unwrap();
        assert!((width - 0.5 / NOTCH).abs() < 1e-9, "sharper: {width}");
        assert!(Element::wheel(&mut el, low, (0.0, 1.0), &input(&m)).is_none());
        assert!(Element::wheel(&mut el, (200.0, 199.0), (0.0, 1.0), &input(&m)).is_none());
    }

    /// **A part that names a parameter is a view of it**: what the hand does
    /// goes under it, each part's its own, and what drives it moves the point
    /// on the live layer.
    #[test]
    fn a_part_is_a_view_of_its_parameter() {
        let m = Metrics::default();
        let mut el = view(two(json!({"freq": 71, "gain": 72})));
        let part = |name: &str| ("body".to_string(), name.to_string());
        assert_eq!(
            Element::parts(&el),
            [(part("freq"), 71), (part("gain"), 72)]
        );
        let from = at(&el, 0, &m);
        Element::press(&mut el, from, &input(&m));
        let mut moved = el.drag((from.0 + 30.0, from.1 + 30.0), &input(&m));
        let wrote: Vec<_> = std::iter::from_fn(|| moved.take_wrote()).collect();
        let parts: Vec<_> = wrote.iter().map(|w| w.part.1.as_str()).collect();
        assert_eq!(parts, ["freq", "gain"]);
        assert!(moved.is_empty(), "and nothing is said twice");
        el.release((0.0, 0.0), true, &input(&m));

        assert!(!el.needs().live, "nothing it reads moves");
        el.drive(Some(&part("gain")), Some(9));
        assert!(el.needs().live && el.needs().buses == [9]);
        let shown = el.bus_value(Some(&part("gain")), 40.0);
        assert_eq!(shown, json!(12.0), "held to its range");
        el.show(Some(&part("gain")), &shown);
        assert_eq!(el.bands.as_ref().unwrap().list[0].band.gain, Some(12.0));
        el.drive(Some(&part("gain")), None);
        assert!(!el.needs().live);
    }

    /// **What a hand left is what it reads back as**, and what its owner
    /// states anew is what it shows.
    #[test]
    fn the_bands_read_back_as_they_were_left() {
        let m = Metrics::default();
        let mut el = view(two(json!({})));
        let from = at(&el, 0, &m);
        Element::press(&mut el, from, &input(&m));
        el.drag((from.0, from.1 + 20.0), &input(&m));
        let info = Element::info(&el);
        let left = &info.iter().find(|(k, _)| k == "bands").unwrap().1;
        assert!(left[0]["gain"].as_f64().unwrap() < 6.0);
        assert!(Element::set(
            &mut el,
            "bands",
            &json!(two(json!({})).to_string())
        ));
        assert_eq!(at(&el, 0, &m), from);
        assert!(Element::set(&mut el, "bands", &json!([])));
        assert!(el.bands.is_none());
        assert!(!Element::set(&mut el, "bands", &json!([3])), "no band");
    }

    /// **The response is drawn where the points stand**: with one peak alone,
    /// the curve passes through its point.
    #[test]
    fn the_response_passes_through_a_lone_peak() {
        let m = Metrics::default();
        let el = view(json!([{"name": "a", "freq": 1000.0, "gain": 12.0, "width": 1.0}]));
        let field = el.band_field(input(&m).rect, &m).unwrap();
        let (x, y) = at(&el, 0, &m);
        let bands = &el.bands.as_ref().unwrap().list;
        let response = Response::new(bands.iter().map(|b| &b.band), 48_000.0);
        assert!((field.y(response.db(field.hz(x))) - y).abs() < 0.1);
        assert!((field.db(y) - 12.0).abs() < 1e-6);
        assert!((field.y(0.0) - f64::from(field.body.y + field.body.h * 0.5)).abs() < 1e-3);
    }
}
