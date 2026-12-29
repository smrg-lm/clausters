//! **A box of samples is the audio editor's view of its take, placed.**
//!
//! Each box over a take holds a signal element -- the very one the audio
//! editor draws a file with -- and is drawn through that element's own slot,
//! at the box's window onto the take: the same layers, the same summary and
//! the same reads past it, so zooming a box to the samples, its spectral
//! picture and whatever that view learns next are the audio editor's and are
//! never written here again. What the multitrack keeps is what is its own:
//! where a box is, its frame, its fades, its label and its grips.
//!
//! The take's summary is read once, by the take's own body ([`Multitrack`]'s
//! `takes`), and every view of it shares that summary; what a view holds of
//! its own is what its zoom asked for -- the window of samples and the finer
//! grid under the span it shows.

use std::sync::Arc;

use super::*;
use crate::host::graphics::signal::gain::{Envelope, Gain};
use crate::host::graphics::signal::sum::{SumDef, SumPart, SumSource};
use crate::spectrogram::tiles::{Batch, Grid};

/// **One box's view of its take**: the signal element it is drawn through,
/// under the slot key that addresses its picture, and the take it is of.
#[derive(Debug, Clone)]
pub(super) struct BoxView {
    pub key: SlotKey,
    pub source: i32,
    pub body: SignalElement,
    /// **The take its spectrogram was begun over**, by the list's key: what
    /// its slot holds tiles of, whichever picture is shown. A box turned to
    /// its waveform and back finds them there; one whose list is another
    /// begins again.
    pub begun: Option<i32>,
}

impl Multitrack {
    /// **Keeps a view per box of samples**: one made for a box that has a
    /// take to view and none yet (or one of another take), and the view of a
    /// box that is gone let go of.
    ///
    /// A view is made from its take's body as it stands, so a box drawn
    /// before its summary arrived is drawn once it does
    /// ([`Self::refresh_views`]).
    pub(super) fn sync_views(&mut self) {
        let names: HashSet<&str> = self
            .clips
            .iter()
            .chain(&self.lane_clips)
            .chain(&self.sums)
            .map(|c| c.name.as_str())
            .collect();
        self.views.retain(|name, _| names.contains(name.as_str()));
        for clip in self.clips.iter().chain(&self.lane_clips).chain(&self.sums) {
            let Some(take) = self.takes.get(&clip.source) else {
                continue;
            };
            // a view of the take as it is named: the list a host keyed after
            // the view was made is what its reads are asked of
            let held = self.views.get(&clip.name);
            if held.is_some_and(|v| {
                v.source == clip.source && v.body.source_buffer() == take.source_buffer()
            }) {
                continue;
            }
            let (key, begun) = match held {
                Some(view) => (view.key, view.begun),
                None => {
                    self.next_view += 1;
                    (SlotKey(self.next_view), None)
                }
            };
            self.views.insert(
                clip.name.clone(),
                BoxView {
                    key,
                    source: clip.source,
                    body: fresh(take),
                    begun,
                },
            );
        }
    }

    /// **A view for each box `was` drew**, under the key it had: what its
    /// pictures are kept by where the window is composed again.
    pub(super) fn carry_views(&mut self, was: &Multitrack) {
        // the keys this one gave out are nobody's yet, and may be theirs
        self.views.clear();
        for (name, view) in &was.views {
            let Some(take) = self.takes.get(&view.source) else {
                continue;
            };
            let view = BoxView {
                key: view.key,
                source: view.source,
                body: fresh(take),
                begun: None,
            };
            self.views.insert(name.clone(), view);
        }
        self.next_view = self.next_view.max(was.next_view);
    }

    /// **Every view of take `source` takes it as it now stands** -- its
    /// summary arrived, or arrived again after the take changed. What a view
    /// had read past the summary was of the take before, and goes with it.
    pub(super) fn refresh_views(&mut self, source: i32) {
        self.sync_views();
        let Some(take) = self.takes.get(&source) else {
            return;
        };
        for view in self.views.values_mut().filter(|v| v.source == source) {
            // what it had read was of the take before; the columns it holds
            // are kept until the ones it asks next replace them
            view.body = fresh(take);
        }
    }

    /// **Every box of samples drawn as `view`** now: each take's body as it
    /// was the last time it was drawn so ([`Self::unshown`]), or made in it,
    /// carrying what it had read of the same take as a redefine carries it --
    /// a list's key always, and its summary where the new picture is of the
    /// same form -- and every view of it made afresh. A take is asked for
    /// the first time a picture of it is shown and not each time: its
    /// summary is kept here and the tiles of its spectrogram in the slot
    /// ([`BoxView::begun`]).
    pub(super) fn set_view(&mut self, view: Presentation) {
        if view == self.view {
            return;
        }
        self.view = view;
        let mut unshown = std::mem::take(&mut self.unshown);
        let sources: Vec<i32> = self.takes.keys().copied().collect();
        for source in sources {
            // a list's alone: a server buffer is one resource, which the new
            // body is made from as it stands
            let kept = unshown.remove(&source).filter(|body| {
                body.presentation == view
                    && body.sample_shape().is_some()
                    && self
                        .takes
                        .get(&source)
                        .is_some_and(|t| t.source_buffer() == body.source_buffer())
            });
            if self.listed.contains_key(&source)
                && let Some(was) = self.takes.get(&source)
            {
                self.unshown.insert(source, was.clone());
            }
            if let Some(body) = kept {
                self.takes.insert(source, body);
                continue;
            }
            let made = match self.listed.get(&source) {
                Some(list) => props::take_list_body(list, view, self.keep_analysis),
                None => self
                    .takes
                    .get(&source)
                    .and_then(|t| t.source_buffer())
                    .map(|bufnum| take_body(bufnum, view)),
            };
            let (Some(mut made), Some(was)) = (made, self.takes.get(&source)) else {
                continue;
            };
            if !made.carry_resolved(was)
                && let Some(bufnum) = made.source_buffer()
            {
                self.asked.remove(&bufnum);
            }
            self.takes.insert(source, made);
        }
        for view in self.views.values_mut() {
            if let Some(take) = self.takes.get(&view.source) {
                view.body = fresh(take);
            }
        }
    }

    /// The view slot `key` draws.
    pub(super) fn view_of(&self, key: SlotKey) -> Option<&BoxView> {
        self.views.values().find(|v| v.key == key)
    }

    /// [`view_of`](Self::view_of), mutably.
    pub(super) fn view_of_mut(&mut self, key: SlotKey) -> Option<&mut BoxView> {
        self.views.values_mut().find(|v| v.key == key)
    }

    /// **What each box's view draws this frame**: the view's own slot frame,
    /// in the box's rectangle and over the box's window onto the take -- one
    /// per run of it, since a box that loops reads its take once per lap.
    pub(super) fn view_slots(&self, ctx: &Ctx) -> Vec<(SlotKey, SlotFrame)> {
        let mut out = Vec::new();
        let gains = self.gain_curves();
        for &at in self
            .boxes_on_screen(ctx.rect, ctx.indent, ctx.metrics, ctx.time)
            .iter()
        {
            let (n, rect, local) = at;
            self.box_slots(self.drawn_box(n), rect, local, &gains, ctx, &mut out);
        }
        // **a group's row draws the sum of what reaches it** and nothing
        // else ([`Self::sum_slots`]): the peaks of its parts added at the
        // zoom's level of their pyramids. A spectral picture does not add,
        // so in that view a row that is not measured draws no samples.
        self.sum_slots(ctx, &gains, &mut out);
        self.growing_slots(ctx, &mut out);
        out
    }

    /// **Where the boxes `held` reach the groups' rows on screen**: each
    /// one's span of time on every group row that sums its track, which is
    /// where a drag changes the sum and nowhere else.
    pub(super) fn sum_rects(&self, ctx: &Ctx, held: &[usize]) -> Vec<Rect> {
        let nav = self.view(ctx.time);
        let at = self.track_rects(ctx.rect, ctx.metrics);
        let mut out = Vec::new();
        let sums = self.tracks.iter().any(|t| self.shows_sum(&t.name));
        if held.is_empty() || !sums {
            return out;
        }
        let reached = self.reached();
        for (row, track) in self.tracks.iter().enumerate() {
            if !self.shows_sum(&track.name) {
                continue;
            }
            let Some(place) = at
                .get(row)
                .copied()
                .filter(|r| r.h > 0.0 && Self::on_screen(*r, ctx.rect))
            else {
                continue;
            };
            let body = track::track_body(place, false, ctx.indent, ctx.metrics);
            let of = self.reach_back(&reached, &track.name);
            for &n in held {
                let clip = self.drawn_box(n);
                if !of.contains(clip.track.as_str()) {
                    continue;
                }
                if let Some((x0, x1)) =
                    track::clip_x_range(body, &nav, clip.place.offset, clip.place.dur, 1.0)
                {
                    out.push(track::clip_rect(body, x0, x1));
                }
            }
        }
        out
    }

    /// **What reaches each holder's sum**, by row in the stack's order: what
    /// the owner says (the `reaching` prop), else every track with a strip a
    /// holder holds, past the folders between that have none.
    fn reached(&self) -> HashMap<&str, Vec<Part>> {
        let mut out: HashMap<&str, Vec<Part>> = HashMap::new();
        if let Some(reaching) = &self.reaching {
            let rows: HashMap<&str, usize> = self
                .tracks
                .iter()
                .enumerate()
                .map(|(i, t)| (t.name.as_str(), i))
                .collect();
            for r in reaching {
                if let Some(&row) = rows.get(r.track.as_str()) {
                    out.entry(r.folder.as_str()).or_default().push(Part {
                        row,
                        level: r.level,
                        after_fader: r.after_fader,
                    });
                }
            }
            return out;
        }
        for (row, track) in self.tracks.iter().enumerate() {
            if self.is_folder(&track.name) && !self.has_strip(&track.name) {
                continue;
            }
            let mut at = track.name.as_str();
            for _ in 0..self.tracks.len() {
                let Some(holder) = self.folders.get(at) else {
                    break;
                };
                out.entry(holder.as_str()).or_default().push(Part {
                    row,
                    level: 1.0,
                    after_fader: true,
                });
                if self.has_strip(holder) {
                    break;
                }
                at = holder;
            }
        }
        out
    }

    /// The tracks that reach `holder`'s sum, through any number of others.
    fn reach_back<'s>(
        &'s self,
        reached: &HashMap<&str, Vec<Part>>,
        holder: &str,
    ) -> HashSet<&'s str> {
        let mut found = HashSet::new();
        let mut left = vec![holder];
        while let Some(at) = left.pop() {
            for part in reached.get(at).into_iter().flatten() {
                let name = self.tracks[part.row].name.as_str();
                if found.insert(name) {
                    left.push(name);
                }
            }
        }
        found
    }

    /// **The curve over each box's gain**, by box name: the box's layer
    /// whose `targets` port is the strip's gain and that is not turned off.
    /// Read once a frame, for every box at once.
    pub(super) fn gain_curves(&self) -> HashMap<&str, &str> {
        self.layers
            .iter()
            .filter(|c| {
                self.targets
                    .get(&c.name)
                    .is_some_and(|port| port == clausters_core::graphs::mixer::GAIN)
                    && !self.is_off(&c.name)
            })
            .map(|c| (c.owner.as_str(), c.name.as_str()))
            .collect()
    }

    /// **The level box `clip` plays its samples at, over its own time**:
    /// its fades as its `fade:` layer draws them (so the picture follows the
    /// envelope while a hand drags it), its level -- the layer's top where it
    /// is under one, the `levels` prop's where the top cannot say it -- and
    /// the curve over its gain where one drives it (`gains`,
    /// [`Self::gain_curves`]). `None` for a box that plays its samples as
    /// they are.
    pub(super) fn envelope_of(
        &self,
        clip: &Clip,
        gains: &HashMap<&str, &str>,
    ) -> Option<Arc<Envelope>> {
        let fades = self.fade_edges(&clip.name);
        let stated = self.levels.get(&clip.name).map_or(1.0, |l| *l as f32);
        let level = match fades {
            Some((_, _, top)) if top < 1.0 => top,
            Some(_) => stated.max(1.0),
            None => stated,
        };
        let edge = |e: track::FadeEdge| (e.length > 0.0).then_some(e);
        let curve = gains
            .get(clip.name.as_str())
            .and_then(|name| self.bodies.get(*name))
            .map(|body| body.points().to_vec())
            .filter(|points| !points.is_empty());
        let envelope = Envelope {
            dur: clip.place.dur,
            fade_in: fades.and_then(|f| edge(f.0)),
            fade_out: fades.and_then(|f| edge(f.1)),
            level,
            curve,
        };
        (!envelope.is_unity()).then(|| Arc::new(envelope))
    }

    /// **Each group's row on screen, as the sum it draws**: one slot per
    /// row, in the picture its boxes are drawn with, over the row's own
    /// axis and greyed, its columns read off the parts' slots by the frame
    /// ([`SumDef`]). What the rows sum is gathered once for all of them
    /// ([`Holdings`]), of the boxes the window shows.
    fn sum_slots(
        &self,
        ctx: &Ctx,
        gains: &HashMap<&str, &str>,
        out: &mut Vec<(SlotKey, SlotFrame)>,
    ) {
        let nav = self.view(ctx.time);
        let at = self.track_rects(ctx.rect, ctx.metrics);
        let mut holdings: Option<Holdings> = None;
        for (row, track) in self.tracks.iter().enumerate() {
            if !self.shows_sum(&track.name) {
                continue;
            }
            let Some(place) = at
                .get(row)
                .copied()
                .filter(|r| r.h > 0.0 && Self::on_screen(*r, ctx.rect))
            else {
                continue;
            };
            let body = track::track_body(place, false, ctx.indent, ctx.metrics);
            if body.w <= 0.0 || body.h <= 0.0 {
                continue;
            }
            // **A sum measured is the mix itself**: one take over the row,
            // drawn as a box draws its own, in either picture
            if let Some(sum) = self.sum_of(&track.name) {
                if let Some((x0, x1)) = track::clip_x_range(body, &nav, 0.0, sum.place.dur, 1.0) {
                    let rect = track::clip_rect(body, x0, x1);
                    let local = track::clip_local_view(body, &nav, 0.0, sum.place.dur, rect);
                    self.box_slots(sum, rect, local, gains, ctx, out);
                }
                continue;
            }
            if self.view != Presentation::Signal {
                continue;
            }
            let holdings = holdings.get_or_insert_with(|| self.holdings(&nav, gains));
            let def = self.sum_def(row, holdings, 0);
            // the picture of the first take it reads, which is the one every
            // box here is drawn in
            let Some(view) = def
                .takes()
                .next()
                .and_then(|key| self.view_of(SlotKey(key)))
            else {
                continue;
            };
            let rect = track::clip_rect(body, body.x, body.x + body.w);
            let frame =
                view.body.slots(&inside(ctx, rect)).into_iter().find_map(
                    |(_, frame)| match frame {
                        SlotFrame::Signal {
                            layers,
                            axis,
                            domain,
                            y,
                            lanes,
                            loudness,
                            look,
                            ..
                        } => Some(SlotFrame::Signal {
                            body: rect,
                            layers,
                            axis,
                            domain,
                            y,
                            // **a row per channel**, each the sum of what
                            // reaches that channel, as a box's channels are
                            overlay: false,
                            lanes: placed_lanes(
                                lanes,
                                false,
                                def.channels(),
                                rect.h,
                                ctx.metrics.control_h,
                            ),
                            loudness,
                            look,
                            placed: Some(View {
                                start: nav.start,
                                len: nav.len,
                            }),
                            mirrored: false,
                            route: None,
                            greyed: true,
                            gain: None,
                            sum: Some(def.clone()),
                        }),
                        _ => None,
                    },
                );
            if let Some(frame) = frame {
                out.push((SlotKey(def.key), frame));
            }
        }
    }

    /// The measured sum of `folder`, where there is one with a view to draw.
    fn sum_of(&self, folder: &str) -> Option<&Clip> {
        let sum = self.sums.iter().find(|sum| sum.track == folder)?;
        let view = self.views.get(&sum.name)?;
        take_frames(&view.body).map(|_| sum)
    }

    /// **What the groups' rows sum, gathered once a frame**: each holder's
    /// tracks, each track's boxes the window `nav` shows, and the sums made.
    fn holdings<'s>(&'s self, nav: &View, gains: &'s HashMap<&'s str, &'s str>) -> Holdings<'s> {
        let held = self.reached();
        let nested = held
            .iter()
            .filter(|(holder, _)| self.has_strip(holder) || self.shows_sum(holder))
            .flat_map(|(_, parts)| parts.iter().map(|part| part.row))
            .collect();
        let rows = self.tracks.iter().map(|t| (t.name.as_str(), t)).collect();
        let end = nav.start + nav.len;
        let mut boxes: HashMap<&str, Vec<&Clip>> = HashMap::new();
        let mut wide = HashSet::new();
        for clip in &self.clips {
            if self.channels_of(clip).is_some_and(|channels| channels > 1) {
                wide.insert(clip.track.as_str());
            }
            if clip.place.offset < end && clip.place.offset + clip.place.dur > nav.start {
                boxes.entry(clip.track.as_str()).or_default().push(clip);
            }
        }
        Holdings {
            held,
            nested,
            rows,
            boxes,
            wide,
            gains,
            sums: HashMap::new(),
        }
    }

    /// **What the group at row `group` sums**: the boxes of the tracks that
    /// reach it, at their faders and their sends' levels, and a group that
    /// reaches it as one part, summed once.
    fn sum_def(&self, group: usize, holdings: &mut Holdings, depth: usize) -> Arc<SumDef> {
        if let Some(def) = holdings.sums.get(&group) {
            return def.clone();
        }
        let mut parts = Vec::new();
        let name = &self.tracks[group].name;
        let quiet = self.quiet_on(name);
        match self.sum_of(name) {
            Some(sum) => self.box_parts(sum, 1.0, None, holdings.gains, &mut parts),
            None => self.sum_parts(name, 1.0, quiet, &mut parts, holdings, depth),
        }
        let def = Arc::new(SumDef {
            key: -1 - group as i64,
            parts,
            nested: holdings.nested.contains(&group),
        });
        holdings.sums.insert(group, def.clone());
        def
    }

    /// **The parts of what reaches `holder` that are heard**, at `level`,
    /// into `parts`: a track muted, a box muted and -- where the row reads it
    /// (`quiet`, [`Self::quiet_on`]) -- what the owner says is silent are no
    /// part of it ([`Self::heard_on`] is the same rule for one box).
    fn sum_parts(
        &self,
        holder: &str,
        level: f32,
        quiet: bool,
        parts: &mut Vec<SumPart>,
        holdings: &mut Holdings,
        depth: usize,
    ) {
        // a folder that holds itself, however far round, stops here
        if depth > self.tracks.len() {
            return;
        }
        let held = holdings.held.get(holder).cloned().unwrap_or_default();
        for Part {
            row: i,
            level: carried,
            after_fader,
        } in held
        {
            let track = &self.tracks[i];
            // what is read before the fader is read before the mute too
            if after_fader && !self.heard_on(&track.name, holder, quiet, &holdings.rows) {
                continue;
            }
            let fader = track
                .port(clausters_core::graphs::mixer::GAIN)
                .filter(|_| after_fader)
                .map_or(1.0, |gain| gain.value);
            let level = level * carried * fader;
            // what is read before the fader is read before the pan too
            let pan = track
                .port(clausters_core::graphs::mixer::PAN)
                .filter(|_| after_fader)
                .map(|pan| f64::from(pan.value));
            if !self.is_folder(&track.name) {
                let boxes = holdings.boxes.get(track.name.as_str()).cloned();
                let wide = holdings.wide.contains(track.name.as_str());
                for clip in boxes.into_iter().flatten() {
                    if !self.silent.contains(&clip.name) {
                        let image = self.image_of(clip, wide, holder, pan);
                        self.box_parts(clip, level, image, holdings.gains, parts);
                    }
                }
            } else {
                // **a group that reaches it is summed already**: one part, read
                // once a frame whatever rows draw it
                let def = self.sum_def(i, holdings, depth + 1);
                let to = def.parts.iter().map(|p| p.to).fold(0.0, f64::max);
                let channels = def.channels();
                parts.push(SumPart {
                    source: SumSource::Group(def),
                    from: 0.0,
                    to,
                    origin: 0.0,
                    rate: 1.0,
                    level,
                    image: pan
                        .filter(|_| channels == 2)
                        .map(|pan| strip_image(channels, pan)),
                    gain: None,
                    route: None,
                    channels,
                });
            }
        }
    }

    /// **What box `clip` is worth on each side of `holder`'s two channels**:
    /// its own strip's pan, a law over one channel and a balance over two (a
    /// mono one beside a `wide` one is on both sides of its track, and is
    /// balanced), then its track's (`pan`, none where the track is read before its strip).
    /// `None` where either has another width, which has no image, or where
    /// the owner says none of either.
    pub(super) fn image_of(
        &self,
        clip: &Clip,
        wide_track: bool,
        holder: &str,
        pan: Option<f64>,
    ) -> Option<[f32; 2]> {
        let wide = |track: &str| self.meters.get(track).map(|m| m.channels);
        let own = wide(&clip.track)?;
        if wide(holder)? != 2 || own > 2 {
            return None;
        }
        let source = self.channels_of(clip)?;
        let boxed = match (source, own) {
            (1 | 2, 2) => {
                let pan = self.pans.get(&clip.name).copied().unwrap_or(0.0);
                strip_image(if wide_track { 2 } else { source }, pan)
            }
            _ => [1.0; 2],
        };
        let track = pan.map_or([1.0; 2], |pan| strip_image(own, pan));
        Some([boxed[0] * track[0], boxed[1] * track[1]])
    }

    /// How many channels box `clip` gives its track.
    fn channels_of(&self, clip: &Clip) -> Option<usize> {
        match self.routes.get(&clip.name).and_then(Option::as_ref) {
            Some(route) => Some(route.len()),
            None => Some(self.views.get(&clip.name)?.body.channels()),
        }
    }

    /// **Box `clip`'s parts of a sum**: one per run of it over its take, at
    /// its envelope and `level`, and on each side by its `image`.
    fn box_parts(
        &self,
        clip: &Clip,
        level: f32,
        image: Option<[f32; 2]>,
        gains: &HashMap<&str, &str>,
        parts: &mut Vec<SumPart>,
    ) {
        let Some(view) = self.views.get(&clip.name) else {
            return;
        };
        let Some(frames) = take_frames(&view.body) else {
            return;
        };
        // a matrix that mixes is drawn as recorded
        let route = self.routes.get(&clip.name).cloned().flatten();
        let window = SourceWindow {
            start: clip.place.start,
            rate: self.rate_of(&clip.name),
            looping: self.wraps(&clip.name),
            ..SourceWindow::default()
        };
        let rate = window.signed_rate();
        let envelope = self.envelope_of(clip, gains);
        let channels = route
            .as_ref()
            .map_or_else(|| view.body.channels(), Vec::len);
        // one channel panned reaches both sides
        let channels = image.map_or(channels, |_| 2);
        // and a route of one channel is read by both
        let route = route.map(|route| match (image, route.as_slice()) {
            (Some(_), &[one]) => vec![one; 2],
            _ => route,
        });
        for (from, to, source) in window.runs(0.0, clip.place.dur, clip.place.dur, frames) {
            parts.push(SumPart {
                source: SumSource::Take(view.key.0),
                from: clip.place.offset + from,
                to: clip.place.offset + to,
                origin: source,
                rate,
                level,
                image,
                gain: envelope.as_ref().map(|e| run_gain(e, from, source, rate)),
                route: route.clone(),
                channels,
            });
        }
    }

    /// **Box `clip`'s view, drawn in `cr`** over `local`, its window onto its
    /// own time: the slots of each run of its take it reads.
    fn box_slots(
        &self,
        clip: &Clip,
        cr: Rect,
        local: View,
        gains: &HashMap<&str, &str>,
        ctx: &Ctx,
        out: &mut Vec<(SlotKey, SlotFrame)>,
    ) {
        if let Some(view) = self.views.get(&clip.name) {
            let rate = self.rate_of(&clip.name);
            self.view_slots_of(view, clip, rate, cr, local, gains, ctx, out);
        }
    }

    /// **`view` drawn in `cr` as the view of box `clip`**, which reads `rate`
    /// frames of what the view holds per frame of its own.
    #[allow(
        clippy::too_many_arguments,
        reason = "a box's place on the screen, on its take and in the frame"
    )]
    pub(super) fn view_slots_of(
        &self,
        view: &BoxView,
        clip: &Clip,
        rate: f64,
        cr: Rect,
        local: View,
        gains: &HashMap<&str, &str>,
        ctx: &Ctx,
        out: &mut Vec<(SlotKey, SlotFrame)>,
    ) {
        let Some(frames) = take_frames(&view.body) else {
            return;
        };
        let window = SourceWindow {
            start: clip.place.start,
            rate,
            looping: self.wraps(&clip.name),
            ..SourceWindow::default()
        };
        let x = |t: f64| cr.x + ((t - local.start) / local.len) as f32 * cr.w;
        // **A box read backwards is drawn mirrored**: each run shows the
        // span of the take it reads, its first frame at the run's right
        let rate = window.signed_rate();
        // **A box draws its samples at the level it plays them**: its fades,
        // its level and its gain curve, read per column by the renderer
        let envelope = self.envelope_of(clip, gains);
        // **A box draws its channels as its matrix routes them**: its
        // rows are the matrix's, each drawing the take's channel it
        // reads; a matrix that mixes is drawn as recorded and named
        let route = self.routes.get(&clip.name).cloned().flatten();
        let rows = route
            .as_ref()
            .map_or_else(|| view.body.channels(), Vec::len);
        for (from, to, source) in
            window.runs(local.start, local.start + local.len, clip.place.dur, frames)
        {
            let rect = Rect::new(x(from), cr.y, x(to) - x(from), cr.h);
            if rect.w <= 0.0 {
                continue;
            }
            let gain = envelope.as_ref().map(|e| run_gain(e, from, source, rate));
            for (_, frame) in view.body.slots(&inside(ctx, rect)) {
                if let SlotFrame::Signal {
                    layers,
                    axis,
                    domain,
                    y,
                    overlay,
                    lanes,
                    loudness,
                    look,
                    ..
                } = frame
                {
                    let lanes = placed_lanes(lanes, overlay, rows, cr.h, ctx.metrics.control_h);
                    out.push((
                        view.key,
                        SlotFrame::Signal {
                            body: rect,
                            layers,
                            axis,
                            domain,
                            y,
                            overlay,
                            lanes,
                            loudness,
                            look,
                            placed: Some(View {
                                start: source.min(source + (to - from) * rate),
                                len: (to - from) * rate.abs(),
                            }),
                            mirrored: rate < 0.0,
                            route: route.clone(),
                            // a box muted is greyed on its own track
                            greyed: self.silent.contains(&clip.name),
                            gain: gain.clone(),
                            sum: None,
                        },
                    ));
                }
            }
        }
    }

    /// **What the views have for their slots**, each under its own key.
    ///
    /// The views are kept here first: a fill is what runs before every
    /// repaint, so a box a hand just made -- the tail of a split, a paste --
    /// has its view by the frame that draws it.
    pub(super) fn view_fills(&mut self) -> Vec<(SlotKey, SlotFill)> {
        self.sync_views();
        let mut out = Vec::new();
        self.growing_fills(&mut out);
        for view in self.views.values_mut() {
            let key = view.key;
            out.extend(view.body.fills().into_iter().map(|(_, fill)| (key, fill)));
            // **A spectrogram of a list starts with no tile**, as a window's
            // view of a list does: its first draw asks those of what it
            // shows, under this view's key
            // -- once per take: what the slot holds stays there while the
            // box shows its waveform
            if view
                .begun
                .is_none_or(|key| Some(key) != view.body.source_buffer())
                && let Some(SlotKind::Texture {
                    window_size,
                    hop,
                    wintype,
                    sample_rate,
                    ..
                }) = view.body.slot_kind()
                && let Some(list) = view.body.segments()
            {
                let rate = if sample_rate > 0.0 {
                    sample_rate as f32
                } else {
                    list.sample_rate as f32
                };
                let begun = Batch {
                    grid: Grid::of_take((window_size, hop, wintype), rate, list.frames),
                    channels: list.channels,
                    tiles: Vec::new(),
                };
                out.push((
                    key,
                    SlotFill::Tiles {
                        of: list,
                        batch: begun,
                    },
                ));
                view.begun = view.body.source_buffer();
            }
        }
        out
    }
}

/// **What a strip gives each of its two channels** of a source `inputs` wide at
/// `pan`: the strip's own law, which the core keeps.
fn strip_image(inputs: usize, pan: f64) -> [f32; 2] {
    let (left, right) = clausters_core::graphs::recorder::levels(inputs, 2, 1.0, pan);
    [left as f32, right as f32]
}

/// **One track that reaches a sum**: its row, the level it is carried at and
/// whether after its fader and mute.
#[derive(Debug, Clone, Copy)]
struct Part {
    row: usize,
    level: f32,
    after_fader: bool,
}

/// **What the groups' rows of one frame sum from**: what reaches each holder in
/// the stack's order, each track's boxes on screen, the boxes' gain curves
/// and the sums already made, by row.
struct Holdings<'s> {
    held: HashMap<&'s str, Vec<Part>>,
    /// The rows that are a part of another's sum.
    nested: HashSet<usize>,
    rows: HashMap<&'s str, &'s TrackRow>,
    boxes: HashMap<&'s str, Vec<&'s Clip>>,
    /// The tracks with a box of more than one channel.
    wide: HashSet<&'s str>,
    gains: &'s HashMap<&'s str, &'s str>,
    sums: HashMap<usize, Arc<SumDef>>,
}

/// **A box's envelope on one run of it over its take**: the box time a
/// source frame sounds at, for a run that starts at box time `from` on source
/// frame `source` and reads `rate` source frames per frame.
fn run_gain(envelope: &Arc<Envelope>, from: f64, source: f64, rate: f64) -> Gain {
    Gain {
        origin: from - source / rate,
        per_frame: 1.0 / rate,
        envelope: envelope.clone(),
    }
}

/// **The rows of a picture placed in a box `h` tall**, as its waveform
/// lays them: the view's folds at a floor of one control and no scroll, or
/// shared evenly when they do not fit. **Overlaid, they are one row as tall
/// as the box**: none of the view's floor, scroll or folds, which are its
/// stacked rows' -- kept, a box shorter than the view's floor drew its
/// samples in a row taller than itself, cut at its edges.
fn placed_lanes(
    lanes: crate::host::bands::Lanes,
    overlay: bool,
    rows: usize,
    h: f32,
    floor: f32,
) -> crate::host::bands::Lanes {
    let free = crate::host::bands::Lanes {
        min: 0.0,
        scroll: 0.0,
        ..lanes
    };
    if overlay {
        crate::host::bands::Lanes { folded: 0, ..free }
    } else {
        lanes.placed(rows, h, floor).unwrap_or(free)
    }
}

/// **The context a view is drawn in at `rect`**: the container's world and
/// metrics, its own rectangle and no chrome.
fn inside<'a>(ctx: &Ctx<'a>, rect: Rect) -> Ctx<'a> {
    Ctx {
        world: ctx.world,
        metrics: ctx.metrics,
        rect,
        indent: 0.0,
        clip: ctx.clip,
        scale: ctx.scale,
        time: None,
        focused: false,
        hovered: false,
        clock: ctx.clock,
        text_fit: 1.0,
        covered: 0.0,
        header: None,
    }
}

/// **How many frames `take` is**: what its samples say, or -- for a take
/// drawn from its files, before its summary has arrived -- what its list
/// does, which is known the moment the list is named.
pub(super) fn take_frames(take: &SignalElement) -> Option<f64> {
    take.sample_shape()
        .map(|(_, frames)| frames as f64)
        .or_else(|| take.segments().map(|list| list.frames as f64))
}

/// A view of `take` as it stands, owing its slot the picture: a view is
/// filled when it is made, as a window's view is when it opens.
fn fresh(take: &SignalElement) -> SignalElement {
    let mut body = take.clone();
    Slotted::slot_dropped(&mut body);
    body
}

#[cfg(test)]
mod tests {
    use super::placed_lanes;
    use crate::host::bands::Lanes;

    /// **An overlaid picture is one row as tall as its box**: the view's
    /// floor, scroll and folds are its stacked rows' and are not carried,
    /// so a row shorter than the view's floor still holds its samples.
    #[test]
    fn an_overlaid_picture_is_one_row_as_tall_as_its_box() {
        let view = Lanes {
            folded: 1,
            strip: 10.0,
            min: 80.0,
            scroll: 30.0,
            ..Default::default()
        };
        let one = placed_lanes(view, true, 2, 40.0, 20.0);
        let row = one.rect(
            clausters_gui_draw::rect::Rect::new(0.0, 100.0, 50.0, 40.0),
            1,
            0,
        );
        assert_eq!((row.y, row.h), (100.0, 40.0));
        // stacked, the folds stay and the floor is the box's
        let stacked = placed_lanes(view, false, 2, 400.0, 20.0);
        assert_eq!(
            (stacked.folded, stacked.min, stacked.scroll),
            (1, 20.0, 0.0)
        );
    }
}
