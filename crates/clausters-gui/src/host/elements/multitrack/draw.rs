//! **The picture**: the stack, the boxes on it, the curves over them.
//!
//! Pure composition. What each thing looks like is `graphics::track`'s and
//! `graphics::multitrack`'s -- this says which of them to draw, where, and in
//! what order, and hands each body its own rectangle and its own local axis.

use super::*;

impl Multitrack {
    /// **Where each box is on screen, and the slice of its own span it shows** --
    /// the geometry the drawing and the texture pass both read, so a picture
    /// drawn on the mesh and one uploaded to the GPU land on the same pixels.
    ///
    /// A box whose track is gone, whose track is scrolled off, or which is off
    /// the window is absent rather than reported at zero size: what a caller
    /// wants is what it can draw.
    ///
    /// **A walk over every box, answered once a frame**
    /// ([`once`](crate::host::graphics::once)): the passes of a picture and
    /// every rect of a frame of rects ask it with the same rect and axis,
    /// and read the one answer.
    pub(super) fn boxes_on_screen(
        &self,
        rect: Rect,
        indent: f32,
        metrics: &Metrics,
        time: Option<TimeSpace>,
    ) -> std::rc::Rc<Vec<(usize, Rect, View)>> {
        let key = (
            std::ptr::from_ref(self) as usize,
            rect,
            indent,
            *metrics,
            time,
        );
        crate::host::graphics::once::once(key, || {
            self.every_box_on_screen(rect, indent, metrics, time)
        })
    }

    /// What [`boxes_on_screen`](Self::boxes_on_screen) answers, walked.
    fn every_box_on_screen(
        &self,
        rect: Rect,
        indent: f32,
        metrics: &Metrics,
        time: Option<TimeSpace>,
    ) -> Vec<(usize, Rect, View)> {
        #[cfg(test)]
        WALKS.with(|n| n.set(n.get() + 1));
        let nav = self.view(time);
        let at = self.track_rects(rect, metrics);
        let lanes = self.lane_rects(rect, metrics);
        let shown = |r: Rect| Self::on_screen(r, rect);
        let mut out = Vec::new();
        for (n, clip) in self.every_box().enumerate() {
            // **a box of a take lane, on its lane's row**
            let row = if self.on_lane(n) {
                self.lanes
                    .iter()
                    .position(|l| l.name == clip.track)
                    .map(|i| lanes[i])
            } else {
                self.track_of(clip).map(|i| at[i])
            };
            let Some(row) = row.filter(|r| shown(*r)) else {
                continue;
            };
            let body = track::track_body(row, false, indent, metrics);
            if body.w <= 0.0 || body.h <= 0.0 {
                continue;
            }
            let Some((x0, x1)) = stack::clip_x(clip, body, &nav, MIN_CLIP_W) else {
                continue;
            };
            let cr = track::clip_rect(body, x0, x1);
            let local = track::clip_local_view(body, &nav, clip.place.offset, clip.place.dur, cr);
            out.push((n, cr, local));
        }
        out
    }

    /// **Where every drawn curve is, and the space it is drawn against** -- the
    /// rows under their tracks and the layers inside their boxes, in the order
    /// they are drawn.
    ///
    /// One answer for the drawing and for the hit test, which is what keeps a
    /// break-point grabbed on the pixels it was painted on. A hidden layer is
    /// absent: what is not drawn is not edited either.
    ///
    /// The two placements differ in exactly two facts, and this is where they
    /// are decided. A **row** spans the whole timeline -- a track's gain does not
    /// begin and end with a box -- so it is handed the shared window over the
    /// multitrack's own extent. A **layer** spans its box, so it is handed the box's
    /// local window over the box's own duration, the same [`TimeSpace`] the base
    /// view under it draws through.
    pub(super) fn curves_on_screen(
        &self,
        rect: Rect,
        indent: f32,
        metrics: &Metrics,
        time: Option<TimeSpace>,
    ) -> Vec<(&str, Rect, TimeSpace)> {
        let nav = self.view(time);
        let stack = self.stack(metrics);
        let rows = stack.rects(rect, self.scrolled(rect, metrics));
        let shown = |r: Rect| Self::on_screen(r, rect);
        let span = model::extent(&self.clips).max(nav.start + nav.len);
        let mut out = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            let Some(stack::Row::Curve(n)) = stack.row(i) else {
                continue;
            };
            let Some(curve) = self.curves.get(n).filter(|c| !self.is_hidden(&c.name)) else {
                continue;
            };
            if !shown(*row) {
                continue;
            }
            let body = track::track_body(*row, false, indent, metrics);
            if body.w <= 0.0 || body.h <= 0.0 {
                continue;
            }
            out.push((
                curve.name.as_str(),
                body,
                self.space(nav, span, &curve.name),
            ));
        }
        for &(n, cr, local) in self.boxes_on_screen(rect, indent, metrics, time).iter() {
            let clip = self.drawn_box(n);
            for curve in &self.layers {
                if curve.owner != clip.name || self.is_hidden(&curve.name) {
                    continue;
                }
                let mut space = self.space(local, clip.place.dur, &curve.name);
                space.window = SourceWindow {
                    start: clip.place.start,
                    looping: self.wraps(&clip.name),
                    ..SourceWindow::default()
                };
                out.push((curve.name.as_str(), cr, space));
            }
        }
        out
    }
}

impl Multitrack {
    /// **What moves of a multitrack**: each track's meters, over the level the
    /// track is making, and the playhead across the stack. Everything else it
    /// draws is the description, which a tick does not change.
    pub(super) fn paint_live(&self, d: &mut Draw, ctx: &Ctx) {
        let at = self.track_rects(ctx.rect, ctx.metrics);
        let shown = |r: Rect| Self::on_screen(r, ctx.rect);
        for (i, track) in self.tracks.iter().enumerate() {
            if shown(at[i]) && self.meters.contains_key(&track.name) {
                track::draw_meters(d, at[i], &self.live_header(track, ctx), ctx.indent);
            }
            let live = rows::DIAL_PORTS
                .iter()
                .any(|port| self.automation_of(track, port).is_some());
            if shown(at[i]) && live {
                track::draw_dials(d, at[i], &self.live_header(track, ctx), ctx.indent);
            }
        }
        if let Some(time) = ctx.time
            && let Some(pos) = time.head
        {
            let nav = self.view(ctx.time);
            for (name, from, to) in &self.recording {
                let row = self.track_named(name).map(|i| at[i]);
                if let Some(row) = row.filter(|r| shown(*r)) {
                    let body = track::track_body(row, false, ctx.indent, ctx.metrics);
                    let to = if *to < 0.0 { pos } else { pos.min(*to) };
                    track::draw_recording(d, body, &nav, *from, to);
                }
            }
            let over = track::track_body(ctx.rect, false, ctx.indent, ctx.metrics);
            if let Some(x) = track::playhead_x(over, &nav, pos) {
                let (mesh, m, theme) = d.parts();
                mesh.rect(Rect::new(x, over.y, m.trace_w, over.h), theme.playhead);
            }
        }
    }

    /// **The boxes a hand holds, where they are drawn**: the block a body
    /// carries or the box an edge trims, with the strips that show them on
    /// a folder's row and their spans on a group's sum; none while the hand holds anything else (a curve, a
    /// track carried or sized, a dial, a comp), which reaches past a box.
    /// A drag's step changes nothing of the multitrack but these.
    pub(super) fn held_rects(&self, ctx: &Ctx) -> Vec<Rect> {
        if self.grab.is_none()
            || self.holding.is_some()
            || self.carrying.is_some()
            || self.sizing.is_some()
            || self.fading.is_some()
            || self.comping.is_some()
        {
            return Vec::new();
        }
        let held: Vec<usize> = self
            .hold
            .at(&self.clips)
            .unwrap_or_default()
            .into_iter()
            .map(|(i, _)| i)
            .collect();
        let mut out: Vec<Rect> = self
            .boxes_on_screen(ctx.rect, ctx.indent, ctx.metrics, ctx.time)
            .iter()
            .filter(|(n, ..)| held.contains(n))
            .map(|&(_, r, _)| r)
            .collect();
        out.extend(
            self.summaries(ctx.rect, ctx.indent, ctx.metrics, ctx.time)
                .into_iter()
                .filter(|s| held.contains(&s.clip))
                .map(|s| s.rect),
        );
        // and where they reach a group's sum
        out.extend(self.sum_rects(ctx, &held));
        out
    }

    /// **Every box over the whole timeline**, a row a track, folded or
    /// scrolled away or not, in the box's color; one that does not sound is
    /// greyed, as on a folder's row ([`super::summary`]). A folder that holds
    /// no boxes takes no row.
    pub(super) fn paint_whole(&self, d: &mut Draw, strip: Rect, total: f64) {
        let rows: HashMap<&str, usize> = self
            .tracks
            .iter()
            .filter(|t| !self.is_folder(&t.name))
            .enumerate()
            .map(|(n, t)| (t.name.as_str(), n))
            .collect();
        if rows.is_empty() || total <= 0.0 {
            return;
        }
        let (mesh, _, theme) = d.parts();
        let row_h = strip.h / rows.len() as f32;
        let h = (row_h - 1.0).max(1.0);
        let per_unit = f64::from(strip.w) / total;
        for clip in &self.clips {
            let Some(&n) = rows.get(clip.track.as_str()) else {
                continue;
            };
            let x = strip.x + (clip.place.offset * per_unit) as f32;
            let w = ((clip.place.dur * per_unit) as f32).max(1.0);
            let quiet = self.silent.contains(&clip.name) || self.silent.contains(&clip.track);
            let ink = if quiet {
                theme.text_disabled
            } else {
                self.box_color(clip)
                    .map_or(theme.object_edge, |tint| tint.on(theme))
            };
            let row = Rect::new(x, strip.y + row_h * n as f32, w, h);
            mesh.rect(row.intersect(strip), ink);
        }
    }

    pub(super) fn paint(&self, d: &mut Draw, ctx: &Ctx) {
        self.seen.set((ctx.rect.h, ctx.metrics.ui_scale));
        let at = self.track_rects(ctx.rect, ctx.metrics);
        // A track scrolled off either end is skipped rather than drawn and
        // clipped: `stack` reports every track so a hit test reads the same
        // rects, and the drawing is what decides it has nothing to do. So is
        // a row its clip leaves out, which a rect of the window drawn again
        // leaves most of them.
        let shown = |r: Rect| Self::on_screen(r, ctx.rect) && reaches(r, ctx.clip);
        // a name being typed is the field's to draw, over a label with none
        let named = self.naming.as_ref().map(|n| n.track.as_str());
        for (i, track) in self.tracks.iter().enumerate() {
            if shown(at[i]) {
                // The header as it stands with nothing sounding: its meters
                // are a level's to move, and are drawn again over these on
                // the live layer ([`Self::paint_live`]).
                let label = if named == Some(track.name.as_str()) {
                    String::new()
                } else {
                    self.header_label(track)
                };
                track::draw(
                    d,
                    at[i],
                    Some(&label),
                    &self.header(track, ctx.indent),
                    false,
                    ctx.indent,
                    if self.held_tracks.contains(&track.name) {
                        track::Hold::Held
                    } else if self.under_held(&track.name) {
                        track::Hold::Within
                    } else {
                        track::Hold::No
                    },
                );
            }
        }
        // **A track automation is a row of its own**, under the track it names
        // and with no boxes on it: what it draws runs the whole timeline the
        // track does, so it is a row and not a layer.
        let stack = self.stack(ctx.metrics);
        for (i, row) in stack
            .rects(ctx.rect, self.scrolled(ctx.rect, ctx.metrics))
            .iter()
            .enumerate()
        {
            let Some(stack::Row::Curve(n)) = stack.row(i) else {
                continue;
            };
            let Some(curve) = self.curves.get(n) else {
                continue;
            };
            if shown(*row) {
                let named = if self.is_off(&curve.name) {
                    format!("{} (off)", self.row_name(curve))
                } else {
                    self.row_name(curve).to_string()
                };
                track::draw(
                    d,
                    *row,
                    Some(&named),
                    &self.curve_header(curve, ctx.indent),
                    false,
                    ctx.indent,
                    // held apart from its track, by its own header
                    if self.held_curves.contains(&curve.name) {
                        track::Hold::Held
                    } else {
                        track::Hold::No
                    },
                );
                // **its regions**, each a named band along the row's top over
                // the span it covers: the ruler's spans, in the row
                if let Some(spans) = self.curve_regions.get(&curve.name) {
                    let body = track::track_body(*row, false, ctx.indent, ctx.metrics);
                    let (band, _) = crate::host::frame::span_lane(
                        ctx.metrics,
                        body,
                        crate::host::widget::RulerDir::Down,
                    );
                    if band.w > 0.0 && band.h > 0.0 {
                        crate::host::frame::draw_spans(d, band, &self.view(ctx.time), spans);
                    }
                }
            }
        }
        // **A take lane is a row of its own** under the track that holds it,
        // named in its header and with no controls: what is on it is drawn
        // with the boxes below.
        for (i, row) in stack
            .rects(ctx.rect, self.scrolled(ctx.rect, ctx.metrics))
            .iter()
            .enumerate()
        {
            let Some(stack::Row::Lane(n)) = stack.row(i) else {
                continue;
            };
            let Some(lane) = self.lanes.get(n) else {
                continue;
            };
            if shown(*row) {
                track::draw(
                    d,
                    *row,
                    Some(lane.shown()),
                    &track::Header {
                        w: (ctx.indent > 0.0).then_some(ctx.indent),
                        nest: self.depth(&lane.track) + 1,
                        ..track::Header::default()
                    },
                    false,
                    ctx.indent,
                    track::Hold::No,
                );
            }
        }
        // **The grid down every row**, under the boxes and the curves: from
        // the first row to the last one in sight
        let rows = stack.rects(ctx.rect, self.scrolled(ctx.rect, ctx.metrics));
        if let (Some(first), Some(last)) = (rows.first(), rows.last()) {
            let all = Rect::new(first.x, first.y, first.w, last.y + last.h - first.y);
            let body = track::track_body(all, false, ctx.indent, ctx.metrics).intersect(ctx.rect);
            let rate = self.editor.sample_rate;
            crate::host::grid::draw(d, body, &self.view(ctx.time), rate, &self.editor);
        }
        // **One pass over the clips, each onto the track it names.** A clip
        // whose track is gone draws nowhere and is still held, which is what
        // lets it come back in a report to be re-homed.
        // **Each box is kept**, its frame and its body: a box whose key is
        // the one it was drawn under is copied, so a drag draws the box under
        // the hand again and no other.
        // **A folder's row shows its tracks' boxes as strips** (`summary`)
        self.paint_summaries(d, ctx);
        // **the nesting band**, over the headers it takes its width from
        self.paint_nest(d, ctx);
        // **a name being typed**, over the header it names
        self.paint_naming(d, ctx);
        self.kept.keep(self.clips.len() + self.lane_clips.len());
        let boxes = self.boxes_on_screen(ctx.rect, ctx.indent, ctx.metrics, ctx.time);
        let shown: Vec<_> = boxes
            .iter()
            .filter(|(_, cr, _)| reaches(*cr, ctx.clip))
            .collect();
        // **Every ground first, then what is in them**: where two boxes cross,
        // the one in front covers the ground behind it and not the notes, as
        // the takes are drawn after every ground
        for &&(n, cr, local) in &shown {
            let clip = self.drawn_box(n);
            let muted = self.silent.contains(&clip.name);
            self.quieted(d, muted, |d| {
                let color = if muted { None } else { self.box_color(clip) };
                track::draw_clip(
                    d,
                    cr,
                    self.selected.contains(&n),
                    color.map(|tint| tint.on(d.theme)),
                );
            });
            if let Some((fade_in, fade_out)) = self.veils_of(clip) {
                let lines = track::fade_lines(cr, &local, clip.place.dur, fade_in, fade_out);
                track::draw_clip_fades(d, cr, &lines);
            }
        }
        self.paint_growing(d, ctx);
        for &&(n, cr, local) in &shown {
            let clip = self.drawn_box(n);
            // **The base view is what its contents are.** Samples are the
            // audio editor's view of the take, drawn in the box's own slot
            // over the box's window onto it ([`Self::view_slots`]) -- so they
            // are not drawn here. Notes draw as the roll's body, handed the
            // box's own axis and drawing no chrome of their own. A box with
            // neither draws its frame and nothing in it, which is the honest
            // picture of a window onto something nobody loaded.
            let Some(roll) = self.rolls.get(&clip.name) else {
                continue;
            };
            let space = TimeSpace::of(local, clip.place.dur).with_window(SourceWindow {
                start: clip.place.start,
                // Frames of the sequence per sample of the box: one, unless
                // the multitrack said this box plays at another speed.
                rate: self.rate_of(&clip.name),
                looping: self.wraps(&clip.name),
                ..SourceWindow::default()
            });
            let muted = self.silent.contains(&clip.name);
            let fades = self.veils_of(clip);
            let key = BoxKey {
                rect: cr,
                area: ctx.rect,
                indent: ctx.indent,
                ink: d.mesh.ink(),
                theme: d.theme.clone(),
                metrics: *d.m,
                muted,
                fades,
                space,
                contents: self.contents,
                text: clausters_gui_draw::font::generation(),
            };
            let (m, theme) = (d.m, d.theme);
            self.kept.draw(d.mesh, n, key, |mesh| {
                self.quieted(&mut Draw::new(mesh, m, theme), muted, |d| {
                    roll.draw_body(d, cr, &space);
                });
                let Some((fade_in, fade_out)) = fades else {
                    return;
                };
                for line in track::fade_lines(cr, &local, clip.place.dur, fade_in, fade_out) {
                    mesh.veil_above(&line, track::fade_veil(theme));
                }
            });
        }
    }

    /// `draw` in the inks of a box: **one muted is drawn greyed**, its ground
    /// untinted and its notes in the quieter roles a control out of reach is
    /// drawn in; its samples are greyed by its view ([`Self::view_slots`]).
    fn quieted(&self, d: &mut Draw, muted: bool, draw: impl FnOnce(&mut Draw)) {
        let (mesh, m, theme) = d.parts();
        if muted {
            draw(&mut Draw::new(mesh, m, &theme.disabled()));
        } else {
            draw(&mut Draw::new(mesh, m, theme));
        }
    }

    /// **The fades that veil a box**, read off its own fade layer -- the
    /// envelope a hand drags -- so the veil moves with the curve while it is
    /// dragged, rather than waiting for what the owner answers. `None` for a
    /// box of samples, which is drawn at its fades, nothing of what they take
    /// away.
    fn veils_of(&self, clip: &Clip) -> Option<(track::FadeEdge, track::FadeEdge)> {
        if self.views.contains_key(&clip.name) {
            return None;
        }
        let (fade_in, fade_out, _) = self.fade_edges(&clip.name)?;
        Some((fade_in, fade_out))
    }

    /// What the name line of the box `name` says of it.
    fn marks_of(&self, name: &str) -> track::ClipMarks {
        track::ClipMarks {
            locked: self.locked.contains(name),
            muted: self.silent.contains(name),
            effects: self.chain_of(name),
        }
    }

    /// **The box whose switch of its effects is under `at`**: what was drawn
    /// in its name line, the last drawn first. One on a take lane is not a
    /// hand's to work, so it has none.
    pub(super) fn effects_switch_at(&self, at: (f64, f64), input: &Input) -> Option<usize> {
        self.effects.as_ref().filter(|chains| !chains.is_empty())?;
        let boxes = self.boxes_on_screen(input.rect, input.indent, input.metrics, input.time);
        let rooms = name_rooms(&boxes);
        let over = |(&(n, ..), room): (&(usize, Rect, View), &Rect)| -> Option<usize> {
            let marks = self.marks_of(&self.clips.get(n)?.name);
            track::clip_effects_switch(*room, marks, input.metrics)
                .is_some_and(|r| r.contains(at.0, at.1))
                .then_some(n)
        };
        boxes.iter().zip(&rooms).rev().find_map(over)
    }

    /// **What is drawn over the boxes' pictures**: each box's label
    /// and grip, the curves, the selection and the position cursor -- over
    /// the views of the takes, which the frame draws after the boxes.
    pub(super) fn paint_over(&self, d: &mut Draw, ctx: &Ctx) {
        let nav = self.view(ctx.time);
        let boxes = self.boxes_on_screen(ctx.rect, ctx.indent, ctx.metrics, ctx.time);
        let named = name_rooms(&boxes);
        for (&(n, cr, _), room) in boxes.iter().zip(named) {
            if !reaches(cr, ctx.clip) {
                continue;
            }
            let clip = self.drawn_box(n);
            // **A box of a take lane is veiled**: it is not what plays, and
            // is drawn as a take to choose from
            if self.on_lane(n) {
                track::draw_clip_veil(d, cr);
            }
            // a matrix that mixes the take's channels is not drawn, so said
            let label = if matches!(self.routes.get(&clip.name), Some(None)) {
                std::borrow::Cow::Owned(format!("{} (mix)", clip.shown()))
            } else {
                std::borrow::Cow::Borrowed(clip.shown())
            };
            // a box locked or muted is marked where its name is
            track::draw_clip_label(d, room, &label, self.marks_of(&clip.name));
            if self.selected.contains(&n) {
                track::draw_clip_held(d, cr);
            }
            // **An edge carries no mark**: the pointer says what a press there
            // does (a trim, a stretch with Ctrl), so nothing is drawn over the
            // take to say it.
        }
        // **The light views, over the base ones.** A curve is drawn last of
        // the contents, whether it is a row of its own or a layer inside a box:
        // it is the one thing here a hand may edit, and it has to be on top of
        // what it shapes to be reached.
        for (name, rect, space) in
            self.curves_on_screen(ctx.rect, ctx.indent, ctx.metrics, ctx.time)
        {
            if !reaches(rect, ctx.clip) {
                continue;
            }
            // **a curve turned off is drawn in quieter roles**, as a
            // control out of the hand's reach is: it is there, edited,
            // and drives nothing; so is one with no points yet, drawn as
            // its parameter's resting line until a point is put on it
            if let Some(body) = self.bodies.get(name) {
                if self.is_off(name) || self.is_resting(name) {
                    let (mesh, m, theme) = d.parts();
                    let quiet = theme.disabled();
                    body.draw_body(&mut Draw::new(mesh, m, &quiet), rect, &space);
                } else {
                    body.draw_body(d, rect, &space);
                }
            }
        }
        // **The axis' own chrome, over the clips**: the shared selection band
        // and the playhead. A track widget gets these drawn for it by the frame;
        // an element draws its own, from the same facts (`Ctx::time`).
        if let Some(time) = ctx.time {
            // **Over the whole stack**, down past the last track: a time
            // range is over every lane there is and every one to come
            let over = track::track_body(ctx.rect, false, ctx.indent, ctx.metrics);
            crate::host::graphics::selection::draw_span(
                d,
                over,
                &nav,
                time.sel,
                1,
                None,
                crate::host::graphics::selection::Vertical::Whole,
            );
            // **Two lines, and they mean two things**: the position cursor is
            // where the reader put the mark, the playhead is where the music
            // is. The cursor is drawn here; the playhead goes over it, on the
            // live layer, since a clock moves it.
            if let Some(pos) = time.cursor
                && let Some(x) = track::playhead_x(over, &nav, pos)
            {
                let (mesh, m, theme) = d.parts();
                mesh.rect(Rect::new(x, over.y, m.trace_w, over.h), theme.cursor);
            }
        }
        if let Some(text) = &self.label {
            let (mesh, m, theme) = d.parts();
            font::text(
                mesh,
                text,
                ctx.rect.x + ctx.indent + m.pad,
                ctx.rect.y + 2.0,
                m.caption_scale,
                theme.ruler_text,
            );
        }
        self.paint_comping(d, ctx);
        self.paint_landing(d, ctx);
    }

    /// **The span a hand sweeps over a take lane**, over the lane's row, in
    /// the selection's wash: what a release promotes.
    fn paint_comping(&self, d: &mut Draw, ctx: &Ctx) {
        let Some(comping) = self.comping.as_ref().filter(|c| c.moved) else {
            return;
        };
        let lane = self.lanes.iter().position(|l| l.name == comping.lane);
        let Some(row) = lane.and_then(|i| {
            let rows = self.lane_rects(ctx.rect, ctx.metrics);
            rows.get(i).copied()
        }) else {
            return;
        };
        let body = track::track_body(row, false, ctx.indent, ctx.metrics);
        let nav = self.view(ctx.time);
        let (a, b) = (comping.from.min(comping.to), comping.from.max(comping.to));
        let Some((x0, x1)) = track::clip_x_range(body, &nav, a, b - a, 1.0) else {
            return;
        };
        let (mesh, m, theme) = d.parts();
        let span = Rect::new(x0, body.y, x1 - x0, body.h);
        mesh.rect(span, theme.selected_fill);
        mesh.border(span, m.divider_w, theme.selected_edge);
    }

    /// **What the hover reads over a curve**: its label and its value -- a
    /// break-point's own value when the pointer is on one -- or `None` off
    /// every curve. A row answers anywhere over its body, a clip envelope on
    /// its line or its points, as a press does. The status bar says it
    /// ([`Element::reading`]).
    pub(super) fn curve_readout(
        &self,
        at: (f64, f64),
        rect: Rect,
        indent: f32,
        m: &Metrics,
        time: Option<TimeSpace>,
    ) -> Option<String> {
        let drawn = self.curves_on_screen(rect, indent, m, time);
        for (name, place, space) in drawn.iter().rev() {
            let (curve, row) = match self.curves.iter().find(|c| c.name == *name) {
                Some(c) => (c, true),
                None => (self.layers.iter().find(|c| c.name == *name)?, false),
            };
            let Some((value, on_point)) = self
                .bodies
                .get(*name)?
                .hover_value(at, *place, *space, m, row)
            else {
                continue;
            };
            let value = crate::host::graphics::bpf::column_by(
                self.bodies.get(*name)?.law().over(curve.min, curve.max),
                value as f64,
                curve.min as f64,
                curve.max as f64,
            );
            let label = self.row_name(curve);
            return Some(if on_point {
                format!("{label}  point {value}")
            } else {
                format!("{label}  {value}")
            });
        }
        None
    }
}

#[cfg(test)]
thread_local! {
    static WALKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many times this thread walked a multitrack's boxes.
#[cfg(test)]
pub(crate) fn box_walks() -> usize {
    WALKS.with(std::cell::Cell::get)
}

/// **Where each of `boxes` has its name**: its own rect less what a box drawn
/// over it covers, so where two cross each name is on the box it is of and
/// none is drawn over another. One covered whole has no room.
fn name_rooms(boxes: &[(usize, Rect, View)]) -> Vec<Rect> {
    let mut rooms: Vec<Rect> = boxes.iter().map(|&(_, r, _)| r).collect();
    let mut order: Vec<usize> = (0..boxes.len()).collect();
    order.sort_by(|&a, &b| {
        let (a, b) = (rooms[a], rooms[b]);
        a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x))
    });
    // only the boxes that begin before another ends are read against it
    for (k, &a) in order.iter().enumerate() {
        let ra = boxes[a].1;
        for &b in &order[k + 1..] {
            let rb = boxes[b].1;
            if rb.y != ra.y || rb.x >= ra.x + ra.w {
                break;
            }
            if b > a {
                // the later one is over the end of this one, or over its middle
                rooms[a].w = rooms[a].w.min((rb.x - rooms[a].x).max(0.0));
            } else {
                // this one is over the start of an earlier one
                let from = rooms[b].x.max(ra.x + ra.w);
                let to = rooms[b].x + rooms[b].w;
                rooms[b] = Rect::new(from, rb.y, (to - from).max(0.0), rb.h);
            }
        }
    }
    rooms
}

/// **Whether what is drawn over `rect` reaches `clip`**: a box, its frame
/// and its fringe, against the clip it is drawn within. What does not is
/// not drawn at all, so a strip a scroll draws costs the boxes that meet it.
pub(super) fn reaches(rect: Rect, clip: Option<Rect>) -> bool {
    const FRINGE: f32 = 2.0;
    clip.is_none_or(|c| {
        rect.x - FRINGE < c.x + c.w
            && c.x < rect.x + rect.w + FRINGE
            && rect.y - FRINGE < c.y + c.h
            && c.y < rect.y + rect.h + FRINGE
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **Where boxes cross, each name is on its own**: the one under ends
    /// where the one over begins, or starts where that ends, and one covered
    /// whole says nothing.
    #[test]
    fn crossing_boxes_names_stand_apart() {
        let at = |x: f32, y: f32, w: f32| (0, Rect::new(x, y, w, 40.0), View::full(1));
        let room = |boxes: &[(usize, Rect, View)]| -> Vec<(f32, f32)> {
            name_rooms(boxes).iter().map(|r| (r.x, r.w)).collect()
        };
        assert_eq!(
            room(&[at(0.0, 0.0, 100.0), at(60.0, 0.0, 100.0)]),
            [(0.0, 60.0), (60.0, 100.0)]
        );
        // the one drawn over is the one that begins first
        assert_eq!(
            room(&[at(60.0, 0.0, 100.0), at(0.0, 0.0, 100.0)]),
            [(100.0, 60.0), (0.0, 100.0)]
        );
        assert_eq!(room(&[at(10.0, 0.0, 20.0), at(0.0, 0.0, 100.0)])[0].1, 0.0);
        // on another track nothing crosses
        assert_eq!(
            room(&[at(0.0, 0.0, 100.0), at(60.0, 50.0, 100.0)]),
            [(0.0, 100.0), (60.0, 100.0)]
        );
    }
}
