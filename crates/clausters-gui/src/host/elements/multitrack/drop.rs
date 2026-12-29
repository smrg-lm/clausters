//! **What is carried onto the tracks**: an application's sources, or files
//! of the platform's filesystem, let go over a track.
//!
//! The multitrack takes a carry of `"sources"` -- its owner's, each item
//! `{"source", "seconds"}` -- and one of `"files"` that are sound or MIDI.
//! While it is over the tracks it draws where each would land: the first on
//! the track under the pointer, each further one on the track below, at the
//! second under the pointer snapped as a box's move is, a box as long as the
//! source where the carry says how long, a line where it cannot. Let go, it
//! reports `"dropped" kind items {"at", "track"}`, the second and the track
//! by its name (`null` under the last track, where the owner makes one),
//! and placing is the owner's: the host holds no document.

use serde_json::{Value, json};

use super::{LANE_H, Multitrack};
use crate::host::graphics::track;
use crate::host::structures::boxes;
use crate::host::widget::element::{Carry, Ctx, Events, Input};
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::rect::Rect;

/// A carry of the owner's sources.
pub(super) const SOURCES: &str = "sources";
/// A carry of files ([`crate::host::elements::files`]).
const FILES: &str = "files";

/// **Where a carry would land**: the second, in timeline samples, the track
/// under the pointer (`None` under the last one), and how long each item
/// is, in samples (`0` where the carry does not say).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Landing {
    at: f64,
    track: Option<usize>,
    lengths: Vec<f64>,
}

/// **Whether a file is one the multitrack imports**: a sound file or MIDI
/// ([`clausters_apps::kinds::imported`]).
fn imports(path: &str) -> bool {
    use clausters_apps::kinds;
    kinds::is_of(path, &kinds::imported())
}

impl Multitrack {
    /// **A carry over the tracks**: taken when it is the owner's sources or
    /// files it imports, and where it would land kept for the drawing.
    pub(super) fn carried_over(&mut self, carry: &Carry, at: (f64, f64), input: &Input) -> bool {
        let rate = self.editor.sample_rate.max(1.0);
        let lengths: Vec<f64> = match carry.kind.as_str() {
            SOURCES => carry
                .items
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .map(|item| item["seconds"].as_f64().unwrap_or(0.0) * rate)
                        .collect()
                })
                .unwrap_or_default(),
            FILES => {
                let paths = carry.strings();
                if paths.is_empty() || !paths.iter().all(|p| imports(p)) {
                    Vec::new()
                } else {
                    vec![0.0; paths.len()]
                }
            }
            _ => Vec::new(),
        };
        if lengths.is_empty() {
            self.landing = None;
            return false;
        }
        let now = self.time_at(input, at.0).max(0.0);
        let track = self.track_at(input.rect, input.metrics, at.1);
        // **A track that plays no regions takes no box**: a carry over a
        // bus track, a folder or a VCA marks nothing and lands nowhere.
        if track
            .and_then(|i| self.tracks.get(i))
            .is_some_and(|row| self.boxless.contains(&row.name))
        {
            self.landing = None;
            return false;
        }
        let at = match self.grid() {
            grid @ boxes::Grid::Beats { .. } => grid.snap(now),
            _ => boxes::snap(now, self.snap),
        }
        .max(0.0);
        self.landing = Some(Landing { at, track, lengths });
        true
    }

    /// The carry went elsewhere: nothing is marked.
    pub(super) fn carried_away(&mut self) {
        self.landing = None;
    }

    /// **The carry let go**: where it lands, reported for the owner to place.
    pub(super) fn carried_in(&mut self, carry: &Carry) -> Events {
        let Some(landing) = self.landing.take() else {
            return Events::none();
        };
        let rate = self.editor.sample_rate.max(1.0);
        let track = landing
            .track
            .and_then(|i| self.tracks.get(i))
            .map(|row| Value::from(row.name.clone()))
            .unwrap_or(Value::Null);
        Events::dropped(carry, json!({"at": landing.at / rate, "track": track}))
    }

    /// **Where the carry would land, drawn**: a box on each track it would
    /// take, as long as its item where that is known, a line where it is
    /// not; below the last track, on the rows new ones would take, each with
    /// a line across its top.
    pub(super) fn paint_landing(&self, d: &mut Draw, ctx: &Ctx) {
        let Some(landing) = &self.landing else {
            return;
        };
        let nav = self.view(ctx.time);
        let rows = self.track_rects(ctx.rect, ctx.metrics);
        let body = track::track_body(ctx.rect, false, ctx.indent, ctx.metrics);
        let (mesh, m, theme) = d.parts();
        let tint = clausters_gui_draw::theme::with_alpha(theme.selection, 0.35);
        let first = landing.track.unwrap_or(rows.len());
        for (k, length) in landing.lengths.iter().enumerate() {
            let row = match rows.get(first + k) {
                Some(row) => Rect::new(body.x, row.y, body.w, row.h),
                // under the last track: the row a new one would take, as
                // tall as the last
                None => {
                    let below = rows.last().map_or(ctx.rect.y, |r| r.y + r.h);
                    let h = rows.last().map_or(LANE_H * m.ui_scale, |r| r.h);
                    let new = (first + k).saturating_sub(rows.len()) as f32;
                    let y = below + new * h;
                    let row = Rect::new(body.x, y, body.w, h.min(ctx.rect.y + ctx.rect.h - y));
                    if row.h <= 0.0 {
                        break;
                    }
                    let across = Rect::new(row.x, row.y, row.w, 2.0 * m.divider_w);
                    mesh.rect(across, theme.selection);
                    row
                }
            };
            let span = track::clip_x_range(body, &nav, landing.at, *length, m.trace_w);
            match span {
                Some((x0, x1)) if *length > 0.0 => {
                    let cell = Rect::new(x0, row.y, (x1 - x0).max(m.trace_w), row.h);
                    mesh.rect(cell, tint);
                    mesh.border(cell, m.divider_w, theme.selection);
                }
                _ => {
                    if let Some(x) = track::playhead_x(body, &nav, landing.at) {
                        mesh.rect(Rect::new(x, row.y, 2.0 * m.trace_w, row.h), theme.selection);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::world::World;
    use clausters_gui_draw::metrics::Metrics;
    use clausters_gui_draw::paint::Mesh;
    use clausters_gui_draw::theme::Theme;

    /// **What lands under the last track is marked on the row a new one would
    /// take**, across its top and as tall as the tracks, a file of a length
    /// nobody said included, and nothing of it below the view.
    #[test]
    fn a_landing_under_the_tracks_is_marked_as_a_row() {
        let serde_json::Value::Object(props) = json!({
            "sample_rate": 48000, "tracks": ["one", "", 60, 1]})
        else {
            unreachable!()
        };
        let mut mt = super::super::props::from_props(&props);
        let metrics = Metrics::default();
        let world = World::default();
        let rect = Rect::new(0.0, 0.0, 800.0, 300.0);
        let ctx = Ctx {
            world: &world,
            metrics: &metrics,
            rect,
            indent: 120.0,
            scale: 1.0,
            time: None,
            clip: None,
            focused: false,
            hovered: false,
            clock: 0.0,
            text_fit: 1.0,
            covered: 0.0,
            header: None,
        };
        let below = mt.track_rects(rect, &metrics)[0];
        let marked = |mt: &mut Multitrack, items: usize| {
            mt.landing = Some(Landing {
                at: 0.0,
                track: None,
                lengths: vec![0.0; items],
            });
            let mut mesh = Mesh::new();
            let theme = Theme::default();
            mt.paint_landing(&mut Draw::new(&mut mesh, &metrics, &theme), &ctx);
            mesh.extent().expect("something is marked")
        };
        let one = marked(&mut mt, 1);
        assert!((one.y - (below.y + below.h)).abs() < 1.0, "{one:?}");
        assert!((one.h - below.h).abs() < 1.0, "{one:?}");
        assert!(one.w > 600.0, "a line across: {one:?}");
        let many = marked(&mut mt, 20);
        assert!(many.y + many.h <= rect.y + rect.h + 0.5, "{many:?}");
    }
}
