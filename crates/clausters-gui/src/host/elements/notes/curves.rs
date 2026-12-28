//! **A roll's curves**: the sequence's under its plane and each note's own.
//!
//! A roll is a plane of events, and it holds curves the way a multitrack
//! holds automation: the **sequence's** is a curve over the whole sequence
//! (a CC, a bend, a pressure, a control), drawn as a row of its own under the
//! plane; a **note's** is a curve over that note alone, drawn as a layer
//! inside its box -- and past the box's end when it runs into the release,
//! the box itself staying the span between the note's on and its off. A bend
//! is the one note curve drawn in the plane rather than normalized inside the
//! box: its layer spans the pitches its range covers, so
//! the line is the trajectory the note's pitch takes.
//!
//! Each curve is a `curve` element's body -- the same one a multitrack's rows
//! and layers are -- so its break-points are pressed, dragged and bent the way
//! they are everywhere, and the whole gesture reports once, on release, as a
//! `points` message listing every curve's points (a curve names itself).
//!
//! The wire:
//!
//! - `curves`: flat `name label min max height` quintuples, one row each;
//! - `layers`: flat `name note label min max pitch` sextuples -- `note` the id
//!   of the note it is over, `pitch` true for a bend drawn in the plane;
//! - `points`: flat `name at value shape curve` quintuples, `at` in the roll's
//!   own units, a layer's measured from its note's start.

use std::collections::HashMap;

use super::*;
use crate::host::elements::curve::{self, POINT_REMOVE};
use crate::host::graphics::bpf;
use crate::host::graphics::choice::{self, View as ChoiceView};
use crate::host::graphics::track;
use crate::host::menu::Entry;
use crate::host::pointer::Pointer;
use crate::host::structures::points::BpfPoint;
use crate::host::values::RulerDir;

/// A curve of the sequence, as a row under the plane.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Row {
    pub(super) name: String,
    pub(super) label: String,
    pub(super) min: f64,
    pub(super) max: f64,
    pub(super) height: f32,
}

/// A curve over one note.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Layer {
    pub(super) name: String,
    pub(super) note: u64,
    pub(super) label: String,
    pub(super) min: f64,
    pub(super) max: f64,
    /// A bend, drawn in the plane over the pitches `min..max` semitones from
    /// the note, rather than normalized inside its box.
    pub(super) pitch: bool,
}

/// The rows' share of a roll's height is at most this much of it, so a roll
/// with many rows still has a plane.
const MAX_ROWS_SHARE: f32 = 0.5;

/// The size the tabs over the lane are written at: a control's, at the
/// window's scale.
fn tab_size(m: &Metrics) -> f32 {
    m.text_scale
}

/// **The share of a roll one lane takes** when its owner shows one at a time
/// (`lane`): room for a value ruler beside it and a hand to draw in it.
const LANE_SHARE: f32 = 0.28;

/// The lane of the notes' velocities, by its name.
pub(super) const VELOCITY: &str = "velocity";

/// How wide a velocity bar is drawn, in pixels.
const BAR_W: f32 = 3.0;

/// **How the velocities' lane is drawn** (`velocities`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Velocities {
    /// **A curve, as every other lane is**: a break-point at each note's
    /// start and the line between them. The notes hold the values, so the
    /// curve is read only where one starts.
    #[default]
    Curve,
    /// A bar at each note's start, as tall as its velocity.
    Bars,
}

impl Velocities {
    /// The drawing a word names, the curve for any other.
    pub(super) fn named(name: &str) -> Self {
        match name {
            "bars" => Self::Bars,
            _ => Self::Curve,
        }
    }
}

/// The velocity the height `y` is in a lane drawn on `ax`: 1 at least, since
/// a note-on of 0 is a note-off.
fn velocity_at(y: f64, ax: &bpf::Axes) -> i32 {
    ax.value(y).round().clamp(1.0, 127.0) as i32
}

/// The least a hand leaves of the lane, and of the plane over it.
fn least_h(m: &Metrics) -> f32 {
    2.0 * m.control_h
}

/// The lanes offered as tabs (`lane_tabs`): flat `name label` pairs.
pub(super) fn parse_lane_tabs(v: &Value) -> Vec<(String, String)> {
    let flat: Vec<String> = v
        .as_array()
        .map(|a| {
            a.iter()
                .map(|x| x.as_str().unwrap_or_default().to_string())
                .collect()
        })
        .unwrap_or_default();
    flat.as_chunks::<2>()
        .0
        .iter()
        .map(|[name, label]| (name.clone(), label.clone()))
        .collect()
}

pub(super) fn parse_rows(props: &Map<String, Value>) -> Vec<Row> {
    let Some(Value::Array(items)) = props.get("curves") else {
        return Vec::new();
    };
    items
        .as_chunks::<5>()
        .0
        .iter()
        .filter_map(|c| {
            Some(Row {
                name: c[0].as_str()?.to_string(),
                label: c[1].as_str().unwrap_or("").to_string(),
                min: c[2].as_f64().unwrap_or(0.0),
                max: c[3].as_f64().unwrap_or(1.0),
                height: c[4].as_f64().unwrap_or(40.0) as f32,
            })
        })
        .collect()
}

pub(super) fn parse_layers(props: &Map<String, Value>) -> Vec<Layer> {
    let Some(Value::Array(items)) = props.get("layers") else {
        return Vec::new();
    };
    items
        .as_chunks::<6>()
        .0
        .iter()
        .filter_map(|c| {
            Some(Layer {
                name: c[0].as_str()?.to_string(),
                note: c[1]
                    .as_f64()
                    .or_else(|| c[1].as_str()?.parse().ok())?
                    .max(0.0) as u64,
                label: c[2].as_str().unwrap_or("").to_string(),
                min: c[3].as_f64().unwrap_or(0.0),
                max: c[4].as_f64().unwrap_or(1.0),
                pitch: truthy(&c[5]).unwrap_or(false),
            })
        })
        .collect()
}

/// The `points` prop, by curve: each curve's own flat `at value shape curve`
/// list, as a `curve` body reads it.
pub(super) fn parse_points(props: &Map<String, Value>) -> HashMap<String, Vec<f64>> {
    let Some(Value::Array(items)) = props.get("points") else {
        return HashMap::new();
    };
    let mut out: HashMap<String, Vec<f64>> = HashMap::new();
    for p in items.as_chunks::<5>().0 {
        let Some(name) = p[0].as_str() else {
            continue;
        };
        out.entry(name.to_string())
            .or_default()
            .extend(p[1..].iter().map(|v| v.as_f64().unwrap_or(0.0)));
    }
    out
}

impl Notes {
    /// Every curve's body, built from the rows, the layers and the points the
    /// owner last sent.
    pub(super) fn rebuild_bodies(&mut self) {
        let bodies = self
            .rows
            .iter()
            .map(|r| (&r.name, r.min, r.max))
            .chain(self.layers.iter().map(|l| (&l.name, l.min, l.max)))
            .map(|(name, min, max)| {
                let mut props = Map::new();
                props.insert("min".into(), Value::from(min));
                props.insert("max".into(), Value::from(max));
                if let Some(flat) = self.curve_points.get(name) {
                    props.insert("points".into(), Value::from(flat.clone()));
                }
                let mut body = curve::body(&props);
                // one that was there keeps what the hand has of it
                if let Some(was) = self.bodies.get(name) {
                    body.keeps_hand(was);
                }
                (name.clone(), body)
            })
            .collect();
        self.bodies = bodies;
    }

    /// **Every curve's points as the owner states them**, under the hand
    /// ([`curve::Curve`]): one the list says nothing of is as it is made.
    pub(super) fn state_points(&mut self) {
        let names: Vec<String> = self.bodies.keys().cloned().collect();
        for name in names {
            match self.curve_points.get(&name) {
                Some(flat) => {
                    let flat = Value::from(flat.clone());
                    if let Some(body) = self.bodies.get_mut(&name) {
                        body.set("points", &flat);
                    }
                }
                None => {
                    self.bodies.remove(&name);
                }
            }
        }
        self.rebuild_bodies();
    }

    /// How tall the rows are drawn under a plane of `height`: their own
    /// heights, together at most half of it.
    ///
    /// A row's height is logical, as the wire states it, and `height` is in
    /// device pixels, so the rows are resolved at the window's scale first.
    ///
    /// **A roll whose owner shows one lane at a time** (`lane`) gives the lane
    /// shown a share of its height, a row's or the velocities', and none
    /// when nothing is shown.
    ///
    /// **A height the hand gave it is the one it has** (`lane_height`, by the
    /// divider over it), whatever the roll's own is, as a panel's: only a
    /// roll too short for it and a plane takes it down.
    pub(super) fn rows_h(&self, height: f32, m: &Metrics) -> f32 {
        let shown = match &self.lane {
            Some(lane) => lane == VELOCITY || self.rows.iter().any(|r| &r.name == lane),
            None => !self.rows.is_empty(),
        };
        if !shown {
            return 0.0;
        }
        if let Some(given) = self.lane_height {
            let room = height - self.tabs_h(m) - least_h(m);
            return (given * m.ui_scale).max(least_h(m)).min(room).max(0.0);
        }
        if self.lane.is_some() {
            return (height * LANE_SHARE).max(0.0);
        }
        let want: f32 = self.rows.iter().map(|r| r.height).sum::<f32>() * m.ui_scale;
        want.min(height * MAX_ROWS_SHARE).max(0.0)
    }

    /// **How tall the tabs over the lane are**: one row of tabs where the
    /// owner shows one lane at a time and names the lanes it offers
    /// (`lane_tabs`), none otherwise.
    pub(super) fn tabs_h(&self, m: &Metrics) -> f32 {
        if self.lane.is_none() || self.lane_tabs.is_empty() {
            return 0.0;
        }
        choice::body_h(ChoiceView::Tabs, self.lane_tabs.len(), tab_size(m), m)
    }

    /// **The divider between the plane and what stands under it**, dragged up
    /// and down to size the lane as a dock's sizes a panel; `None` where
    /// nothing stands there.
    pub(super) fn divider_rect(&self, rect: Rect, indent: f32, m: &Metrics) -> Option<Rect> {
        let full = self.strips(rect, indent, m);
        let room = self.rows_h(full.grid.h, m);
        if room <= 0.0 {
            return None;
        }
        let y = full.grid.y + full.grid.h - room - self.tabs_h(m);
        Some(Rect::new(
            full.keyboard.x,
            y,
            full.keyboard.w + full.grid.w,
            m.divider_w,
        ))
    }

    /// Whether `at` is on the divider, within a hand's reach of it.
    pub(super) fn on_divider(&self, at: (f64, f64), rect: Rect, indent: f32, m: &Metrics) -> bool {
        self.divider_rect(rect, indent, m)
            .is_some_and(|d| divider_reach(d, m).contains(at.0, at.1))
    }

    /// The divider, lit under the pointer and in the hand as a dock's is.
    pub(super) fn draw_divider(&self, d: &mut Draw, ctx: &Ctx) {
        let Some(divider) = self.divider_rect(ctx.rect, ctx.indent, ctx.metrics) else {
            return;
        };
        let held = matches!(self.drag, Some(Drag::Lane { .. }));
        let over = self.drag.is_none()
            && ctx.hovered
            && ctx
                .world
                .cursor
                .is_some_and(|at| self.on_divider(at, ctx.rect, ctx.indent, ctx.metrics));
        let (mesh, _, theme) = d.parts();
        let ink = if held || over {
            theme.focus
        } else {
            theme.separator
        };
        mesh.rect(divider, ink);
    }

    /// **A press on the divider** takes it.
    pub(super) fn press_divider(&mut self, at: (f64, f64), input: &Input) -> Option<Claim> {
        if !self.on_divider(at, input.rect, input.indent, input.metrics) {
            return None;
        }
        let height = self.strips(input.rect, input.indent, input.metrics).grid.h;
        self.drag = Some(Drag::Lane {
            press_y: at.1,
            height: self.rows_h(height, input.metrics),
        });
        Some(Claim::take())
    }

    /// The lane as tall as the pointer has made it, from the `height` it had
    /// where the divider was pressed.
    pub(super) fn drag_divider(&mut self, press_y: f64, height: f32, y: f64, input: &Input) {
        let m = input.metrics;
        let full = self.strips(input.rect, input.indent, m);
        let wanted = (height + (press_y - y) as f32).max(least_h(m));
        self.lane_height = Some(wanted / m.ui_scale);
        // what it is held at, where the roll has no more room to give
        self.lane_height = Some(self.rows_h(full.grid.h, m) / m.ui_scale);
    }

    /// **The tabs that choose the lane, right over it**, across the plane's
    /// column: where a hand looking at the lane finds what it shows.
    pub(super) fn tabs_rect(&self, rect: Rect, indent: f32, m: &Metrics) -> Option<Rect> {
        let h = self.tabs_h(m);
        if h <= 0.0 {
            return None;
        }
        let full = self.strips(rect, indent, m);
        let room = self.rows_h(full.grid.h, m);
        let y = full.grid.y + full.grid.h - room - h;
        Some(Rect::new(full.grid.x, y, full.grid.w, h))
    }

    /// The tabs' labels, and which one is the lane shown.
    pub(super) fn tabs_said(&self) -> (Vec<String>, usize) {
        let shown = self.lane.as_deref().unwrap_or_default();
        let index = self
            .lane_tabs
            .iter()
            .position(|(name, _)| name == shown)
            .unwrap_or(0);
        let labels = self.lane_tabs.iter().map(|(_, l)| l.clone()).collect();
        (labels, index)
    }

    /// Draws the tabs over the lane, the one under the pointer lit.
    pub(super) fn draw_lane_tabs(&self, d: &mut Draw, ctx: &Ctx) {
        let Some(rect) = self.tabs_rect(ctx.rect, ctx.indent, ctx.metrics) else {
            return;
        };
        let size = tab_size(ctx.metrics);
        let (labels, index) = self.tabs_said();
        let hover = ctx
            .hovered
            .then_some(ctx.world.cursor)
            .flatten()
            .and_then(|(x, y)| {
                let parts = choice::parts(ChoiceView::Tabs, &labels, rect, size, ctx.metrics);
                choice::part_at(&parts, x, y)
            });
        let (mesh, _, theme) = d.parts();
        mesh.rect(rect, theme.lane);
        choice::draw(d, ChoiceView::Tabs, &labels, index, None, rect, size, hover);
    }

    /// **A tab pressed**: the owner asked to show its lane (`lane` and the
    /// lane's name), which it answers with the lane shown. The tabs that did
    /// not fit gather behind one, which steps through them.
    pub(super) fn press_lane_tabs(&mut self, at: (f64, f64), input: &Input) -> Option<Claim> {
        let rect = self.tabs_rect(input.rect, input.indent, input.metrics)?;
        if !rect.contains(at.0, at.1) {
            return None;
        }
        let (labels, index) = self.tabs_said();
        let parts = choice::parts(
            ChoiceView::Tabs,
            &labels,
            rect,
            tab_size(input.metrics),
            input.metrics,
        );
        let chosen = match choice::part_at(&parts, at.0, at.1) {
            Some(choice::Part::Option(i)) => Some(i),
            Some(choice::Part::More(fit)) => Some(if index >= fit && index + 1 < labels.len() {
                index + 1
            } else {
                fit
            }),
            _ => None,
        };
        let events =
            chosen
                .and_then(|i| self.lane_tabs.get(i))
                .map_or_else(Events::none, |(name, _)| {
                    Events::message(vec![
                        OscType::String("lane".into()),
                        OscType::String(name.clone()),
                    ])
                });
        Some(Claim::Take(Take {
            events,
            ..Take::default()
        }))
    }

    /// **The rows drawn**: every one, or the lane shown where the owner shows
    /// one at a time.
    pub(super) fn shown_rows(&self) -> Vec<&Row> {
        match &self.lane {
            None => self.rows.iter().collect(),
            Some(lane) => self.rows.iter().filter(|r| &r.name == lane).collect(),
        }
    }

    /// **The velocities' lane**, label cell and body, when it is the lane
    /// shown.
    pub(super) fn velocity_rects(
        &self,
        rect: Rect,
        indent: f32,
        m: &Metrics,
    ) -> Option<(Rect, Rect)> {
        if self.lane.as_deref() != Some(VELOCITY) {
            return None;
        }
        let full = self.strips(rect, indent, m);
        let room = self.rows_h(full.grid.h, m);
        let y = full.grid.y + full.grid.h - room;
        Some((
            Rect::new(full.keyboard.x, y, full.keyboard.w, room),
            Rect::new(full.grid.x, y, full.grid.w, room),
        ))
    }

    /// Each row's label cell (in the keyboard's column) and body, top to
    /// bottom under the plane, scaled into the share the rows get.
    pub(super) fn row_rects(&self, rect: Rect, indent: f32, m: &Metrics) -> Vec<(Rect, Rect)> {
        let full = self.strips(rect, indent, m);
        let room = self.rows_h(full.grid.h, m);
        let shown = self.shown_rows();
        let total: f32 = shown.iter().map(|r| r.height).sum();
        let scale = if total > 0.0 { room / total } else { 0.0 };
        let mut y = full.grid.y + full.grid.h - room;
        shown
            .into_iter()
            .map(|row| {
                let h = row.height * scale;
                let label = Rect::new(full.keyboard.x, y, full.keyboard.w, h);
                let body = Rect::new(full.grid.x, y, full.grid.w, h);
                y += h;
                (label, body)
            })
            .collect()
    }

    /// **Where every drawn curve is, and the space it is drawn against**: the
    /// rows on the roll's own axis, and each layer over its note -- a bend's
    /// over the pitches its range spans, the rest inside the box -- measured
    /// from the note's start and reaching its last point.
    pub(super) fn curves_on_screen(
        &self,
        rect: Rect,
        indent: f32,
        m: &Metrics,
        time: Option<TimeSpace>,
    ) -> Vec<(&str, Rect, TimeSpace)> {
        let nav = self.view(time);
        let span = self.span().max(nav.start + nav.len);
        let active = |name: &str| self.layer.as_deref() == Some(name);
        let mut out = Vec::new();
        for (row, (_, body)) in self
            .shown_rows()
            .into_iter()
            .zip(self.row_rects(rect, indent, m))
        {
            if body.w > 0.0 && body.h > 0.0 {
                let mut space = TimeSpace::of(nav, span);
                space.active = active(&row.name);
                out.push((row.name.as_str(), body, space));
            }
        }
        let grid = self.regions(rect, indent, m).grid;
        let axis = self.axis(m);
        for layer in &self.layers {
            let Some(note) = self.notes.iter().find(|n| n.id == layer.note && n.id != 0) else {
                continue;
            };
            // **A note's curve may run past its off**, into the release: the
            // layer reaches its last point when that is later than the note's
            // end. The box itself stays the span between the on and the off --
            // it draws the message, not what sounds.
            let reach = self
                .bodies
                .get(&layer.name)
                .and_then(|b| b.points().last())
                .map_or(0.0, |p| p.time)
                .max(note.dur);
            let tail = Note {
                dur: reach,
                ..*note
            };
            let Some(boxed) = pianoroll::note_box(grid, &nav, 0.0, &tail, axis) else {
                continue;
            };
            let place = if layer.pitch {
                // The bend's range, in the plane: the curve's `max` at the top,
                // whether the window shows it or not, so a value is at its
                // pitch.
                let top = axis.y(note.pitch + layer.max as f32, grid);
                let bottom = axis.y(note.pitch + layer.min as f32, grid);
                Rect::new(boxed.x, top, boxed.w, (bottom - top).max(1.0))
            } else {
                boxed
            };
            // A point is kept from the note's start to the roll's end, so a
            // hand dragging the last one out lengthens the tail.
            let local = track::clip_local_view(grid, &nav, note.start, reach, boxed);
            let mut space = TimeSpace::of(local, (span - note.start).max(reach));
            space.active = active(&layer.name);
            out.push((layer.name.as_str(), place, space));
        }
        out
    }

    /// The rows' backgrounds and labels, then every curve over its place --
    /// drawn last of the contents, being the one thing a hand edits on top of
    /// what it shapes.
    pub(super) fn draw_curves(&self, d: &mut Draw, ctx: &Ctx) {
        let one = self.lane.is_some();
        let nav = self.view(ctx.time);
        for (row, (label, body)) in
            self.shown_rows()
                .into_iter()
                .zip(self.row_rects(ctx.rect, ctx.indent, ctx.metrics))
        {
            let (mesh, m, theme) = d.parts();
            mesh.rect(body, theme.osc_markers);
            mesh.rect(Rect::new(body.x, body.y, body.w, 1.0), theme.frame);
            if one {
                // **one lane at a time is named by its tab**: its cell holds
                // its value ruler
                let ax = lane_axes(body, &nav, self.span(), (row.min, row.max), m);
                lane_ruler(d, label, &ax);
            } else {
                font::text(
                    mesh,
                    &row.label,
                    label.x + m.pad,
                    label.y + 2.0,
                    m.caption_scale,
                    theme.ruler_text,
                );
            }
        }
        self.draw_velocities(d, ctx);
        self.draw_lane_tabs(d, ctx);
        self.draw_divider(d, ctx);
        // a note's curve is cut at the grid, as its box is
        let grid = self.regions(ctx.rect, ctx.indent, ctx.metrics).grid;
        for (name, rect, space) in
            self.curves_on_screen(ctx.rect, ctx.indent, ctx.metrics, ctx.time)
        {
            if let Some(body) = self.bodies.get(name) {
                let kept = d.mesh.clip();
                if self.layers.iter().any(|layer| layer.name == name) {
                    d.mesh
                        .set_clip(Some(kept.map_or(grid, |k| k.intersect(grid))));
                }
                body.draw_body(d, rect, &space);
                d.mesh.set_clip(kept);
            }
        }
    }

    /// **What the hover reads over a curve**, or `None` when the pointer is on
    /// none: the curve's whole label -- the row's cell is too narrow to hold it
    /// -- and its value, a break-point's own when the pointer is on one. A
    /// row answers anywhere over itself, a layer on its line or its points,
    /// the active layer before the rest.
    pub(super) fn curve_readout(
        &self,
        at: (f64, f64),
        rect: Rect,
        indent: f32,
        m: &Metrics,
        time: Option<TimeSpace>,
    ) -> Option<String> {
        // A row's label cell is too narrow for its label: over it, the whole
        // one is read.
        for (row, (label, _)) in self
            .shown_rows()
            .into_iter()
            .zip(self.row_rects(rect, indent, m))
        {
            if label.contains(at.0, at.1) {
                return Some(row.label.clone());
            }
        }
        if let Some(reading) = self.velocity_readout(at, rect, indent, m, time) {
            return Some(reading);
        }
        let drawn = self.curves_on_screen(rect, indent, m, time);
        let grid = self.regions(rect, indent, m).grid;
        let active = drawn
            .iter()
            .filter(|(name, ..)| self.layer.as_deref() == Some(*name));
        for (name, place, space) in active.chain(drawn.iter().rev()) {
            let row = self.rows.iter().find(|r| r.name == *name);
            let layer = self.layers.iter().find(|l| l.name == *name);
            let (label, min, max, pitch) = match (row, layer) {
                (Some(r), _) => (&r.label, r.min, r.max, false),
                (None, Some(l)) => (&l.label, l.min, l.max, l.pitch),
                (None, None) => continue,
            };
            let Some(body) = self.bodies.get(*name) else {
                continue;
            };
            if row.is_none() && !grid.contains(at.0, at.1) {
                continue;
            }
            let Some((value, on_point)) = body.hover_value(at, *place, *space, m, row.is_some())
            else {
                continue;
            };
            // A bend reads in semitones, signed; anything else to its range.
            let value = if pitch {
                format!("{value:+.2} st")
            } else {
                crate::host::graphics::bpf::column_by(
                    crate::host::values::Warp::Curve,
                    value as f64,
                    min,
                    max,
                )
            };
            return Some(if on_point {
                format!("{label}  point {value}")
            } else {
                format!("{label}  {value}")
            });
        }
        None
    }

    /// The notes the velocity lane shows: the ones the roll takes, so in
    /// notation mode the voice edited and in events mode the channel edited.
    pub(super) fn velocity_shown(&self) -> Vec<usize> {
        (0..self.notes.len())
            .filter(|i| !self.written.dimmed(*i))
            .collect()
    }

    /// **The axes the velocities are drawn and taken on**, whichever way they
    /// are drawn: the lane's time, and the range of a velocity laid over it as
    /// every curve's range is.
    pub(super) fn velocity_axes(&self, body: Rect, nav: &View, m: &Metrics) -> bpf::Axes {
        lane_axes(body, nav, self.span(), (0.0, 127.0), m)
    }

    /// Where note `i`'s velocity stands in the lane, when it is in view.
    fn velocity_point(&self, i: usize, ax: &bpf::Axes) -> Option<(f32, f32)> {
        let note = self.notes.get(i)?;
        let x = ax.x(note.start);
        (x >= ax.body.x - 1.0 && x <= ax.body.x + ax.body.w + 1.0)
            .then(|| (x, ax.y(note.velocity.clamp(0, 127) as f32)))
    }

    /// **The curve the velocities make**: a point where notes start, at the
    /// loudest of those that start together, and a straight line between.
    fn velocity_curve(&self) -> Vec<BpfPoint> {
        let mut points: Vec<BpfPoint> = self
            .velocity_shown()
            .into_iter()
            .map(|i| BpfPoint {
                time: self.notes[i].start,
                value: self.notes[i].velocity as f32,
                shape: clausters_core::math::envshape::SHAPE_LINEAR,
                curve: 0.0,
            })
            .collect();
        points.sort_by(|a, b| a.time.total_cmp(&b.time).then(b.value.total_cmp(&a.value)));
        points.dedup_by(|later, first| later.time == first.time);
        points
    }

    /// **The velocity lane**: the curve through each note's velocity at its
    /// start, or a bar for each (`velocities`), the selected ones in the
    /// selection's ink, and its value ruler in the cell beside it. Of notes
    /// that start together the curve passes through the loudest, and the
    /// others hang from it.
    pub(super) fn draw_velocities(&self, d: &mut Draw, ctx: &Ctx) {
        let Some((cell, body)) = self.velocity_rects(ctx.rect, ctx.indent, ctx.metrics) else {
            return;
        };
        let nav = self.view(ctx.time);
        let (mesh, m, theme) = d.parts();
        mesh.rect(body, theme.osc_markers);
        mesh.rect(Rect::new(body.x, body.y, body.w, 1.0), theme.frame);
        let ax = self.velocity_axes(body, &nav, m);
        lane_ruler(d, cell, &ax);
        let (mesh, _, theme) = d.parts();
        let shown = self.velocity_shown();
        let marked: std::collections::HashSet<usize> = self.selected.iter().copied().collect();
        if self.velocities == Velocities::Bars {
            let floor = ax.span().y + ax.span().h;
            for i in shown {
                let Some((x, y)) = self.velocity_point(i, &ax) else {
                    continue;
                };
                let ink = if marked.contains(&i) {
                    theme.cursor
                } else {
                    theme.note_edge
                };
                mesh.rect(Rect::new(x - BAR_W * 0.5, y, BAR_W, floor - y), ink);
                mesh.rect(Rect::new(x - BAR_W * 0.5 - 1.0, y, BAR_W + 2.0, 1.0), ink);
            }
            return;
        }
        let points = self.velocity_curve();
        // the points are the notes', drawn after the line with their marks
        bpf::draw_marked(d, &ax, &points, None, None, &|_| false);
        let (mesh, m, theme) = d.parts();
        for on_top in [false, true] {
            for &i in &shown {
                if marked.contains(&i) != on_top {
                    continue;
                }
                let Some((x, y)) = self.velocity_point(i, &ax) else {
                    continue;
                };
                let top = ax.y(crate::host::structures::points::value_at(
                    &points,
                    self.notes[i].start,
                ));
                if y - top > 1.0 {
                    let w = m.trace_w;
                    mesh.rect(Rect::new(x - w * 0.5, top, w, y - top), theme.trace);
                }
                let ink = if on_top { theme.cursor } else { theme.point };
                mesh.disc(x, y, m.point_radius, ink);
            }
        }
    }

    /// What the hover reads over the velocity lane: the velocity of the bar
    /// under the pointer, or the value the pointer is at.
    pub(super) fn velocity_readout(
        &self,
        at: (f64, f64),
        rect: Rect,
        indent: f32,
        m: &Metrics,
        time: Option<TimeSpace>,
    ) -> Option<String> {
        let (_, body) = self.velocity_rects(rect, indent, m)?;
        if !body.contains(at.0, at.1) {
            return None;
        }
        let ax = self.velocity_axes(body, &self.view(time), m);
        if let Some(i) = self.velocity_under(at, &ax, m) {
            return Some(format!("velocity  {}", self.notes[i].velocity));
        }
        Some(format!("velocity  {}", velocity_at(at.1, &ax)))
    }

    /// **The note whose velocity a press at `at` takes**, the nearest one: a
    /// bar anywhere up its column, a point of the curve where it is drawn.
    fn velocity_under(&self, at: (f64, f64), ax: &bpf::Axes, m: &Metrics) -> Option<usize> {
        let bars = self.velocities == Velocities::Bars;
        let size = if bars { BAR_W * 0.5 } else { m.point_radius };
        let reach = f64::from(size + m.hit_slop);
        self.nearest_velocity(ax, reach, |x, y| {
            let across = at.0 - f64::from(x);
            if bars {
                across.abs()
            } else {
                across.hypot(at.1 - f64::from(y))
            }
        })
    }

    /// The note shown whose velocity is the least `off` from the hand, no
    /// farther than `reach`.
    fn nearest_velocity(
        &self,
        ax: &bpf::Axes,
        reach: f64,
        off: impl Fn(f32, f32) -> f64,
    ) -> Option<usize> {
        self.velocity_shown()
            .into_iter()
            .filter_map(|i| {
                let (x, y) = self.velocity_point(i, ax)?;
                let off = off(x, y);
                (off <= reach).then_some((i, off))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// The pointer over the velocity lane: a velocity is drawn up and down, and
    /// the pencil or a ramp is placed precisely ([`Self::press_velocity`]).
    pub(super) fn velocity_pointer(&self, at: (f64, f64), input: &Input) -> Option<Pointer> {
        let (_, body) = self.velocity_rects(input.rect, input.indent, input.metrics)?;
        if !body.contains(at.0, at.1) {
            return None;
        }
        if !self.editable {
            return Some(Pointer::Default);
        }
        let ax = self.velocity_axes(body, &self.view(input.time), input.metrics);
        Some(
            if self.tool != Tool::Draw && self.velocity_under(at, &ax, input.metrics).is_some() {
                Pointer::NsResize
            } else {
                Pointer::Crosshair
            },
        )
    }

    /// **The curve a press at `at` reaches**, where it was drawn and
    /// against what: anywhere on a row, or on a layer's own line and points
    /// (Ctrl on a layer's field too), the active layer asked first.
    fn curve_under(&self, at: (f64, f64), input: &Input) -> Option<(String, Rect, TimeSpace)> {
        let drawn = self.curves_on_screen(input.rect, input.indent, input.metrics, input.time);
        let rows = self.shown_rows().len();
        let grid = self.regions(input.rect, input.indent, input.metrics).grid;
        let wants = |i: usize, name: &str, rect: Rect, space: TimeSpace| {
            if !rect.contains(at.0, at.1) || (i >= rows && !grid.contains(at.0, at.1)) {
                return false;
            }
            if i < rows || input.mods.ctrl {
                return true;
            }
            self.bodies
                .get(name)
                .is_some_and(|b| b.layer_hit(at, &Self::on_curve(input, rect, space)))
        };
        drawn
            .iter()
            .enumerate()
            .find(|(i, (name, rect, space))| {
                self.layer.as_deref() == Some(*name) && wants(*i, name, *rect, *space)
            })
            .or_else(|| {
                drawn
                    .iter()
                    .enumerate()
                    .rev()
                    .find(|(i, (name, rect, space))| wants(*i, name, *rect, *space))
            })
            .map(|(_, (name, rect, space))| (name.to_string(), *rect, *space))
    }

    /// The pointer over a curve the roll draws: the curve's own answer, on
    /// the curve a press would reach ([`Self::press_curve`]).
    pub(super) fn curve_pointer(&self, at: (f64, f64), input: &Input) -> Option<Pointer> {
        if !self.editable {
            return None;
        }
        let (name, rect, mut space) = self.curve_under(at, input)?;
        space.active = true;
        let sub = Self::on_curve(input, rect, space);
        let body = self.bodies.get(&name)?;
        if self.draws_over(&name, body, at, &sub).is_some() {
            return Some(Pointer::Crosshair);
        }
        body.pointer(at, &sub)
            .or_else(|| self.is_lane(&name).then_some(Pointer::Crosshair))
    }

    /// Whether `name` is a curve with a lane of its own, whose whole field is
    /// the curve's, and not a layer over a note.
    fn is_lane(&self, name: &str) -> bool {
        self.rows.iter().any(|row| row.name == name)
    }

    /// **Whether a press at `at` in a curve's lane draws over it**, and if it is
    /// freehand, as in the velocities' lane: with the pencil anywhere, and with
    /// any other tool off its points and off its line, which a hand moves and
    /// bends. `Ctrl` is for the points alone.
    fn draws_over(
        &self,
        name: &str,
        body: &curve::Curve,
        at: (f64, f64),
        sub: &Input,
    ) -> Option<bool> {
        let free = self.tool == Tool::Draw;
        (self.is_lane(name) && !sub.mods.ctrl && (free || !body.layer_hit(at, sub))).then_some(free)
    }

    /// **A press in the velocity lane**: on a note's bar or point it takes
    /// that velocity, or the selection's when the note is selected -- a point
    /// being every note that starts there at that velocity, a chord's --;
    /// anywhere else it starts a ramp.
    pub(super) fn press_velocity(&mut self, at: (f64, f64), input: &Input) -> Option<Claim> {
        let (_, body) = self.velocity_rects(input.rect, input.indent, input.metrics)?;
        if !body.contains(at.0, at.1) {
            return None;
        }
        if !self.editable {
            return Some(Claim::take());
        }
        // **the pencil draws the heights freehand**, from the press on
        if self.tool == Tool::Draw {
            self.hold.take(&self.notes, &[]);
            self.paint_velocities(at, at, input);
            self.drag = Some(Drag::Paint { last: at });
            return Some(Claim::take());
        }
        let ax = self.velocity_axes(body, &self.view(input.time), input.metrics);
        self.drag = Some(match self.velocity_under(at, &ax, input.metrics) {
            Some(i) => {
                let bars = self.velocities == Velocities::Bars;
                let which = if self.selected.contains(&i) {
                    self.selected.clone()
                } else if bars {
                    vec![i]
                } else {
                    let (start, velocity) = (self.notes[i].start, self.notes[i].velocity);
                    let mut one = self.velocity_shown();
                    one.retain(|j| {
                        self.notes[*j].start == start && self.notes[*j].velocity == velocity
                    });
                    one
                };
                // a bar goes to where it was pressed, and the rest with it; a
                // point is pressed where it is
                let jump = if bars {
                    velocity_at(at.1, &ax) - self.notes[i].velocity
                } else {
                    0
                };
                self.hold.take(&self.notes, &which);
                for &j in &which {
                    self.notes[j].velocity = (self.notes[j].velocity + jump).clamp(1, 127);
                }
                self.hold.follow(&self.notes, &which);
                Drag::Bars {
                    press_y: at.1,
                    jump,
                }
            }
            None => {
                self.hold.take(&self.notes, &self.velocity_shown());
                Drag::Ramp { from: at }
            }
        });
        Some(Claim::take())
    }

    /// The bars in hand, moved by the height the pointer travelled.
    pub(super) fn drag_bars(
        &mut self,
        press_y: f64,
        orig: &[(usize, i32)],
        at: (f64, f64),
        input: &Input,
    ) {
        let Some((_, body)) = self.velocity_rects(input.rect, input.indent, input.metrics) else {
            return;
        };
        let ax = self.velocity_axes(body, &self.view(input.time), input.metrics);
        let dv = ((press_y - at.1) / f64::from(ax.span().h.max(1.0)) * 127.0).round() as i32;
        for (i, v) in orig {
            if let Some(n) = self.notes.get_mut(*i) {
                n.velocity = (v + dv).clamp(1, 127);
            }
        }
    }

    /// The ramp drawn so far: the notes that start between the press and the
    /// pointer on its line, every other note at what it had.
    pub(super) fn drag_ramp(
        &mut self,
        from: (f64, f64),
        orig: &[(usize, i32)],
        at: (f64, f64),
        input: &Input,
    ) {
        let Some((_, body)) = self.velocity_rects(input.rect, input.indent, input.metrics) else {
            return;
        };
        let nav = self.view(input.time);
        let ax = self.velocity_axes(body, &nav, input.metrics);
        let (x0, x1) = (from.0.min(at.0), from.0.max(at.0));
        let (v0, v1) = (velocity_at(from.1, &ax), velocity_at(at.1, &ax));
        for (i, v) in orig {
            let x = pianoroll::to_x(self.notes[*i].start, &nav, body);
            let along = if (at.0 - from.0).abs() < 1e-9 {
                0.0
            } else {
                (x - from.0) / (at.0 - from.0)
            };
            self.notes[*i].velocity = if x >= x0 && x <= x1 {
                (f64::from(v0) + (f64::from(v1) - f64::from(v0)) * along)
                    .round()
                    .clamp(1.0, 127.0) as i32
            } else {
                *v
            };
        }
    }

    /// **The pencil's stroke from `from` to `to` over the velocity lane**:
    /// every note shown that starts between the two takes the height the
    /// stroke is at there; a press alone takes the note that starts under it.
    pub(super) fn paint_velocities(&mut self, from: (f64, f64), to: (f64, f64), input: &Input) {
        let Some((_, body)) = self.velocity_rects(input.rect, input.indent, input.metrics) else {
            return;
        };
        let nav = self.view(input.time);
        let ax = self.velocity_axes(body, &nav, input.metrics);
        if (to.0 - from.0).abs() < 1e-9 {
            let reach = f64::from(BAR_W * 0.5 + input.metrics.hit_slop);
            let under = self.nearest_velocity(&ax, reach, |x, _| (to.0 - f64::from(x)).abs());
            if let Some(i) = under {
                self.paint(&[(i, velocity_at(to.1, &ax))]);
            }
            return;
        }
        let (x0, x1) = (from.0.min(to.0), from.0.max(to.0));
        let crossed: Vec<(usize, i32)> = self
            .velocity_shown()
            .into_iter()
            .filter_map(|i| {
                let x = pianoroll::to_x(self.notes[i].start, &nav, body);
                let along = (x - from.0) / (to.0 - from.0);
                let y = from.1 + (to.1 - from.1) * along;
                (x >= x0 && x <= x1).then(|| (i, velocity_at(y, &ax)))
            })
            .collect();
        self.paint(&crossed);
    }

    /// Each of `notes` at the velocity beside it, held by the stroke.
    fn paint(&mut self, notes: &[(usize, i32)]) {
        for &(i, _) in notes {
            self.hold.also(&self.notes, i);
        }
        let held = self.hold.at(&self.notes).unwrap_or_default();
        let places: Vec<usize> = held.into_iter().map(|(i, _)| i).collect();
        for &(i, velocity) in notes {
            self.notes[i].velocity = velocity;
        }
        self.hold.follow(&self.notes, &places);
    }

    fn on_curve<'a>(input: &Input<'a>, rect: Rect, space: TimeSpace) -> Input<'a> {
        Input {
            rect,
            indent: 0.0,
            time: Some(space),
            ..*input
        }
    }

    /// **A press a curve answers**: anywhere on a row (the row is the curve's
    /// own, and off its points and its line a drag draws over it,
    /// [`Self::draws_over`]), or on a layer's line or break-points -- a layer's
    /// field is the note's, which stays draggable under it. Ctrl on a layer's
    /// field adds a point, as on a row. The active layer is asked first.
    pub(super) fn press_curve(&mut self, at: (f64, f64), input: &Input) -> Option<Claim> {
        if !self.editable {
            return None;
        }
        let (name, rect, mut space) = self.curve_under(at, input)?;
        space.active = true;
        self.layer = Some(name.clone());
        let before = self.points_of(&name);
        let sub = Self::on_curve(input, rect, space);
        let lane = self.is_lane(&name);
        let draws = self.draws_over(&name, self.bodies.get(&name)?, at, &sub);
        let body = self.bodies.get_mut(&name)?;
        let claim = match draws {
            Some(free) => body.press_stroke(at, &sub, free),
            // past its last point there is nothing to bend
            None => match body.press(at, &sub) {
                Claim::Decline if lane => body.press_stroke(at, &sub, false),
                claim => claim,
            },
        };
        let Claim::Take(take) = claim else {
            // Nothing of the curve's after all: the press goes on to the note
            // under it, and the layer it moved to stays where it moved.
            return None;
        };
        // A point added or removed at the press is already the edit: it is
        // reported now, and the release reports only what moves after it.
        let mut events = if self.points_of(&name) != before {
            if let Some(body) = self.bodies.get_mut(&name) {
                body.told();
            }
            Events::message(self.points_args())
        } else {
            Events::none()
        };
        // what the curve refused is said, as anything refused is
        for args in take.events.refusals() {
            events = events.and(args);
        }
        self.holding = Some(name);
        Some(Claim::Take(Take {
            events,
            edge_scroll: true,
            ..take
        }))
    }

    /// The note whose bar or point of the velocities' lane is under `at`.
    pub(super) fn velocity_note(&self, at: (f64, f64), input: &Input) -> Option<usize> {
        let (_, body) = self.velocity_rects(input.rect, input.indent, input.metrics)?;
        if !body.contains(at.0, at.1) {
            return None;
        }
        let ax = self.velocity_axes(body, &self.view(input.time), input.metrics);
        self.velocity_under(at, &ax, input.metrics)
    }

    /// **The menu over a curve at `at`**: the removal of the break-point
    /// there, where the roll edits, and what the owner offers of curves.
    /// `None` where no curve answers.
    pub(super) fn curve_context(&self, at: (f64, f64), input: &Input) -> Option<Vec<Entry>> {
        let (name, rect, space) = self.curve_under(at, input)?;
        let mut out = Vec::new();
        if self.editable
            && let Some(body) = self.bodies.get(&name)
            && let Some(i) = body.point_under(at, &Self::on_curve(input, rect, space))
        {
            out.push(body.removal(&format!("{POINT_REMOVE}:{name}:{i}")));
        }
        if !out.is_empty() && !self.curve_menu.is_empty() {
            out.push(Entry::separator());
        }
        out.extend(self.curve_menu.iter().cloned());
        Some(out)
    }

    /// A command an entry of a curve's menu named; `None` for another word.
    pub(super) fn curve_commanded(&mut self, name: &str) -> Option<Events> {
        let (curve, i) = name
            .strip_prefix(POINT_REMOVE)?
            .strip_prefix(':')?
            .rsplit_once(':')?;
        let removed = self.bodies.get_mut(curve)?.remove_point(i.parse().ok()?);
        if removed {
            self.bodies.get_mut(curve)?.told();
            return Some(self.points_event());
        }
        Some(Events::none())
    }

    /// Where a curve by name was drawn, and against what.
    fn curve_place(&self, name: &str, input: &Input) -> Option<(Rect, TimeSpace)> {
        self.curves_on_screen(input.rect, input.indent, input.metrics, input.time)
            .into_iter()
            .find(|(n, ..)| *n == name)
            .map(|(_, rect, space)| (rect, space))
    }

    /// A curve in hand follows it, reporting nothing on the way.
    pub(super) fn drag_curve(&mut self, at: (f64, f64), input: &Input) -> bool {
        let Some(name) = self.holding.clone() else {
            return false;
        };
        if let Some((rect, space)) = self.curve_place(&name, input) {
            let sub = Self::on_curve(input, rect, space);
            if let Some(body) = self.bodies.get_mut(&name) {
                body.drag(at, &sub);
            }
        }
        true
    }

    /// The curve's gesture ends: its points report once, if they moved.
    pub(super) fn release_curve(
        &mut self,
        at: (f64, f64),
        inside: bool,
        input: &Input,
    ) -> Option<Events> {
        let name = self.holding.take()?;
        let (rect, space) = self.curve_place(&name, input)?;
        let sub = Self::on_curve(input, rect, space);
        let said = self.bodies.get_mut(&name)?.release(at, inside, &sub);
        // what it reports is its own points, and every curve's leave here
        Some(if said.is_empty() || said.is_refusal() {
            said
        } else {
            self.points_event()
        })
    }

    fn points_of(&self, name: &str) -> Value {
        self.bodies
            .get(name)
            .map(|b| crate::host::structures::points::points_json(b.points()))
            .unwrap_or(Value::Null)
    }

    pub(super) fn points_event(&self) -> Events {
        Events::message(self.points_args())
    }

    /// The `"points"` report: every curve's break-points, each naming its
    /// curve, in the roll's units (a layer's from its note's start).
    fn points_args(&self) -> Vec<OscType> {
        let mut args = vec![OscType::String("points".into())];
        let names = self
            .rows
            .iter()
            .map(|r| &r.name)
            .chain(self.layers.iter().map(|l| &l.name));
        for name in names {
            let Some(body) = self.bodies.get(name) else {
                continue;
            };
            for p in body.points() {
                args.push(OscType::String(name.clone()));
                args.push(OscType::Double(p.time));
                args.push(OscType::Float(p.value));
                args.push(OscType::Int(p.shape));
                args.push(OscType::Float(p.curve));
            }
        }
        args
    }
}

/// Where a hand reaches the divider `d`: as far on either side of it as a
/// dock's.
pub(super) fn divider_reach(d: Rect, m: &Metrics) -> Rect {
    Rect::new(d.x, d.y - m.hit_slop, d.w, d.h + 2.0 * m.hit_slop)
}

/// **The axes of a lane** over `body`: its time, and the range its values go
/// over, laid a point's radius in as every curve's is.
pub(super) fn lane_axes(
    body: Rect,
    nav: &View,
    span: f64,
    (lo, hi): (f64, f64),
    m: &Metrics,
) -> bpf::Axes {
    bpf::Axes {
        body,
        view: *nav,
        dom: span.max(nav.start + nav.len),
        lo: lo as f32,
        hi: hi as f32,
        warp: Default::default(),
        pad: m.point_radius,
        frames: false,
    }
}

/// **A lane's value ruler**, in the cell left of it: the ruler a curve on its
/// own has, over the span the lane's values are drawn in.
fn lane_ruler(d: &mut Draw, cell: Rect, ax: &bpf::Axes) {
    let span = ax.span();
    lane_ruled(ax).draw(
        d,
        Rect::new(cell.x, span.y, cell.w, span.h),
        span,
        (0.0, 1.0),
        ruler::Shared::default(),
    );
}

/// The ruler of a lane's values, ruled over [`span`](bpf::Axes::span).
pub(super) fn lane_ruled(ax: &bpf::Axes) -> ruler::Ruler<'static> {
    ruler::Ruler::new(
        ruler::Scale::Value {
            lo: f64::from(ax.lo),
            hi: f64::from(ax.hi),
        },
        RulerDir::Right,
    )
}
