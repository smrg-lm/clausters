//! **The stack**: which row is where, how tall it is, and the header beside it.
//!
//! The vertical model, apart from what is drawn on it and from what a hand does
//! to it. A row is a track or one of its automation rows, and everything here
//! answers one of three questions -- where a row is on screen, which row a `y`
//! is in, and how tall each is once a reader has zoomed one. The time axis'
//! half is here too, since a box's rectangle needs both: where a sample lands,
//! and what a box's edges may reach.

use super::*;

impl Multitrack {
    /// The axis this draws against: the navigation group's window when it is on
    /// one, else its own whole extent.
    pub(super) fn view(&self, time: Option<TimeSpace>) -> View {
        match time {
            Some(t) => t.view,
            None => View::full(model::extent(&self.clips).ceil().max(1.0) as usize),
        }
    }

    /// The track a clip sits on, by index -- `None` for a clip naming a track that
    /// is not here.
    ///
    /// **A clip is kept rather than dropped**, because what cannot be placed can
    /// still be reported: a script that renamed a track gets its clips back to
    /// re-home rather than silently losing them.
    pub(super) fn track_of(&self, clip: &Clip) -> Option<usize> {
        self.tracks.iter().position(|l| l.name == clip.track)
    }

    /// The track a pointer is **on**, or `None` off the stack -- the *press*'
    /// question, over the same bands the drawing used.
    pub(super) fn track_at(&self, rect: Rect, m: &Metrics, y: f64) -> Option<usize> {
        self.stack(m).track_at(rect, self.scrolled(m), y)
    }

    /// **The vertical axis**: the tracks and the automation rows under them, in
    /// the order they are drawn. Built per ask rather than kept, because it is
    /// derived from two lists a `/gui_set` replaces whole.
    ///
    /// **Resolved at the window's scale** (`m`): the heights, the gap and the
    /// scroll are kept logical, as the wire states them, and only the stack a
    /// picture or a hit test reads is in device pixels.
    pub(super) fn stack(&self, m: &Metrics) -> stack::Stack {
        stack::Stack::with_lanes(
            &self.tracks,
            &self.lanes,
            &self.curves,
            self.gap,
            m.ui_scale,
            |t| !self.folded_away(&t.name),
            |t| self.shows_lanes(&t.name),
            |c| !self.is_hidden(&c.name),
        )
    }

    /// **Whether this track's take lanes are drawn as rows**: the window
    /// shows them, by `lanes_shown`.
    pub(super) fn shows_lanes(&self, track: &str) -> bool {
        self.lanes_shown
            .as_ref()
            .is_some_and(|shown| shown.iter().any(|t| t == track))
    }

    /// Whether this track holds a take lane it does not play.
    pub(super) fn has_lanes(&self, track: &str) -> bool {
        self.lanes.iter().any(|l| l.track == track)
    }

    /// **Every box drawn**: the tracks' own, then those on the take lanes
    /// shown -- the index of one is its place in this order
    /// ([`Self::drawn_box`]).
    pub(super) fn every_box(&self) -> impl Iterator<Item = &Clip> {
        self.clips.iter().chain(&self.lane_clips)
    }

    /// The box drawn at `n` of [`Self::every_box`].
    pub(super) fn drawn_box(&self, n: usize) -> &Clip {
        self.clips
            .get(n)
            .unwrap_or_else(|| &self.lane_clips[n - self.clips.len()])
    }

    /// Whether the box drawn at `n` is on a take lane: one a hand comps
    /// from, and never holds.
    pub(super) fn on_lane(&self, n: usize) -> bool {
        n >= self.clips.len()
    }

    /// Where each **take lane** lands, by lane index.
    pub(super) fn lane_rects(&self, rect: Rect, m: &Metrics) -> Vec<Rect> {
        self.stack(m)
            .lane_rects(rect, self.scrolled(m), self.lanes.len())
    }

    /// **Track `i` drawn `height` tall**, and every track that shares its
    /// height with it (`heights`, a group's members), each kept as a
    /// reader's zoom.
    pub(super) fn size_track(&mut self, i: usize, height: f32) {
        let Some(name) = self.tracks.get(i).map(|t| t.name.clone()) else {
            return;
        };
        let group = self.heights.get(&name).cloned();
        for track in &mut self.tracks {
            let shared = group.is_some() && self.heights.get(&track.name) == group.as_ref();
            if track.name == name || shared {
                track.height = height;
                self.zoom.insert(track.name.clone(), height);
            }
        }
    }

    /// **Every row taller or shorter by `factor`, in proportion**: the tracks
    /// and the automation rows, each kept as a reader's zoom. The factor is
    /// held to what keeps every row between its floor and its ceiling, so the
    /// rows keep their proportions rather than piling up at a bound.
    pub(super) fn scale_rows(&mut self, factor: f32) {
        let bounds = self
            .tracks
            .iter()
            .map(|t| (t.height, MIN_LANE_H))
            .chain(self.curves.iter().map(|c| (c.height, MIN_CURVE_H)))
            .filter(|(h, _)| *h > 0.0);
        let (mut lo, mut hi) = (0.0f32, f32::INFINITY);
        for (h, floor) in bounds {
            lo = lo.max(floor / h);
            hi = hi.min(MAX_LANE_H / h);
        }
        if lo > hi {
            return;
        }
        let factor = factor.clamp(lo.min(1.0), hi.max(1.0));
        for track in &mut self.tracks {
            track.height *= factor;
            self.zoom.insert(track.name.clone(), track.height);
        }
        for curve in &mut self.curves {
            curve.height *= factor;
            self.curve_zoom.insert(curve.name.clone(), curve.height);
        }
    }

    /// **Whether a folded folder holds this track**, at any depth: such a
    /// track takes no row. A folder that holds itself, however far round,
    /// folds nothing it is not already inside.
    pub(super) fn folded_away(&self, track: &str) -> bool {
        let Some(folded) = &self.folded else {
            return false;
        };
        let mut at = track;
        for _ in 0..self.folders.len() {
            let Some(folder) = self.folders.get(at) else {
                return false;
            };
            if folded.iter().any(|f| f == folder) {
                return true;
            }
            at = folder;
        }
        false
    }

    /// Whether this track is a folder: one the owner names one, or one that
    /// holds some other.
    pub(super) fn is_folder(&self, track: &str) -> bool {
        self.folder_sums.contains_key(track) || self.folders.values().any(|f| f == track)
    }

    /// **Whether this track has a strip**: every track but a folder that
    /// does not sum.
    pub(super) fn has_strip(&self, track: &str) -> bool {
        self.folder_sums.get(track) != Some(&false)
    }

    /// **The tracks `folder` holds**, at any depth, by name in the stack's
    /// order. A folder that holds itself, however far round, holds nothing
    /// twice.
    pub(super) fn held_by(&self, folder: &str) -> Vec<String> {
        let mut found: Vec<String> = Vec::new();
        let mut left = vec![folder.to_string()];
        while let Some(at) = left.pop() {
            for (child, holder) in &self.folders {
                if *holder == at && child != folder && !found.contains(child) {
                    found.push(child.clone());
                    left.push(child.clone());
                }
            }
        }
        self.tracks
            .iter()
            .filter(|t| found.contains(&t.name))
            .map(|t| t.name.clone())
            .collect()
    }

    /// **Whether a row is on screen**: inside the element's rect and taking
    /// room at all, since a track a folder folds is placed with none.
    pub(super) fn on_screen(row: Rect, rect: Rect) -> bool {
        row.h > 0.0 && row.y + row.h >= rect.y && row.y <= rect.y + rect.h
    }

    /// The vertical scroll in device pixels, as the stack at `m` reads it.
    pub(super) fn scrolled(&self, m: &Metrics) -> f32 {
        self.scroll * m.ui_scale
    }

    /// Where each **track** lands, by track index.
    pub(super) fn track_rects(&self, rect: Rect, m: &Metrics) -> Vec<Rect> {
        self.stack(m)
            .track_rects(rect, self.scrolled(m), self.tracks.len())
    }

    /// The tracks a rectangle swept from `y0` to `y1` crosses, first and last
    /// -- the *sweep*'s question ([`stack::Stack::tracks_crossed`]).
    pub(super) fn tracks_crossed(
        &self,
        rect: Rect,
        m: &Metrics,
        y0: f64,
        y1: f64,
    ) -> Option<(usize, usize)> {
        self.stack(m).tracks_crossed(rect, self.scrolled(m), y0, y1)
    }

    /// The track a hand **is heading for**, always -- the *drag*'s question.
    /// It answers for the gaps between tracks and clamps past
    /// either end, which is the whole of why a dragged clip neither jumps nor
    /// oscillates.
    pub(super) fn track_toward(&self, rect: Rect, m: &Metrics, y: f64) -> usize {
        self.stack(m).track_toward(rect, self.scrolled(m), y)
    }

    /// The time a pointer x names on the shared axis.
    ///
    /// **Never on an axis this drag is moving.** A widget on no navigation
    /// group rules itself by its own extent, which a drag changes, so during
    /// one the axis is the press'; on a group it is read live, which is what an
    /// edge-scrolled pan needs.
    pub(super) fn time_at(&self, input: &Input, x: f64) -> f64 {
        let nav = match (input.time, self.grab) {
            (None, Some(grab)) => grab.axis,
            (time, _) => self.view(time),
        };
        let body = track::track_body(input.rect, false, input.indent, input.metrics);
        if body.w <= 0.0 {
            return nav.start;
        }
        nav.start + (x - f64::from(body.x)) / f64::from(body.w) * nav.len
    }

    /// What bounds a clip's drag here: the track's grid, and a floor no shorter
    /// than a box a hand can still find.
    pub(super) fn bounds(&self) -> Bounds {
        Bounds {
            grid: self.grid(),
            ..Bounds::default()
        }
    }

    /// **The grid a box lands on**: the axis' `grid` in beats through the
    /// multitrack's tempo map, else the track's own `snap` in units.
    pub(super) fn grid(&self) -> crate::host::structures::boxes::Grid {
        self.editor
            .placement_grid(self.editor.sample_rate, self.snap)
    }

    /// The track header band `y` falls in, and the part of it `(x, y)` hit.
    pub(super) fn header_at(
        &self,
        input: &Input,
        at: (f64, f64),
    ) -> Option<(usize, track::HeaderPart)> {
        // **the nesting band first**: a column is its track's, down every
        // row it holds
        if let Some((i, fold)) = self.column_at(input, at) {
            // a track's own column at the bottom of its row resizes it, as
            // the rest of the band's bottom edge does
            let own = self.track_rects(input.rect, input.metrics)[i];
            let edge = f64::from(own.y + own.h);
            let part = if fold {
                track::HeaderPart::Fold
            } else if at.1 <= edge && at.1 >= edge - f64::from(track::EDGE_PX) {
                track::HeaderPart::Edge
            } else {
                track::HeaderPart::Body
            };
            return Some((i, part));
        }
        let i = self.track_at(input.rect, input.metrics, at.1)?;
        let rect = self.track_rects(input.rect, input.metrics)[i];
        let band = crate::host::timeline::gutter_band(rect, input.indent);
        let header = self.header(&self.tracks[i], input.indent);
        let part = track::header_hit(band, &header, input.metrics, at.0, at.1)?;
        Some((i, part))
    }

    /// **Lays the hand's own row heights back over what a payload says.**
    ///
    /// How tall a track is drawn is this window's and the wire carries none of
    /// it -- but a `tracks` payload states a height on every row, because the
    /// prop has always had one -- so a fader moved or a track added would
    /// otherwise take a reader's vertical zoom away with it. The same rule the
    /// scroll and the box selection follow, applied where the payload lands.
    pub(super) fn zoom_rows(&mut self) {
        for track in &mut self.tracks {
            if let Some(h) = self.zoom.get(&track.name) {
                track.height = *h;
            }
        }
        for curve in &mut self.curves {
            if let Some(h) = self.curve_zoom.get(&curve.name) {
                curve.height = *h;
            }
        }
        // A row that is gone takes its height with it, the way every other
        // table here is pruned by what the multitrack now holds.
        self.zoom
            .retain(|name, _| self.tracks.iter().any(|l| &l.name == name));
        self.curve_zoom
            .retain(|name, _| self.curves.iter().any(|c| &c.name == name));
    }

    /// **A scroll that cannot lose the stack**: clamped to what there is below
    /// the window, and pinned at the top when the whole thing fits.
    ///
    /// The floor is zero and the ceiling is how much of the stack is off the
    /// bottom, so the last row can always be brought into view and never past
    /// it. A stack shorter than its window has a ceiling of zero, which is the
    /// same statement: there is nothing to scroll to.
    /// Logical, as the scroll is kept.
    pub(super) fn clamped_scroll(&self, rect: Rect, m: &Metrics, want: f32) -> f32 {
        let over = (self.stack(m).content_height() - rect.h).max(0.0) / m.ui_scale;
        want.clamp(0.0, over)
    }

    /// **What kind of row a y is on** -- a track, an automation row, or nothing
    /// at all past either end of the stack.
    pub(super) fn row_kind(&self, input: &Input, y: f64) -> Option<stack::Row> {
        let stack = self.stack(input.metrics);
        stack.row(stack.row_at(input.rect, self.scrolled(input.metrics), y)?)
    }

    /// **How far a snap reaches**, in the axis' own units: a few device pixels
    /// crossed to time, so it feels the same at every zoom.
    ///
    /// A **screen** distance and not a musical one, because what it does is
    /// screen work: it is the allowance a hand gets for meaning *this edge*,
    /// the same kind of number as the hit slop, and a tolerance in samples
    /// would be unreachable zoomed out and enormous zoomed in.
    pub(super) fn snap_reach(&self, input: &Input) -> f64 {
        (self.time_at(input, f64::from(SNAP_PX)) - self.time_at(input, 0.0)).abs()
    }

    /// **The correction that lands a moving edge on a neighbour's**, on the
    /// position cursor or on a marker, or zero when nothing is near enough.
    ///
    /// A snap to **content**, which is what makes two boxes meetable at the
    /// sample: with no quantization a hand never lands one box exactly where
    /// another ends, so `j` never had two boxes to join. It stands beside
    /// `snap` rather than replacing it -- a grid says where a beat is, this says
    /// where the music already is -- and a hand that keeps pulling past the
    /// tolerance goes on through and overlaps them, which is a crossfade and
    /// legal.
    ///
    /// `moving` are the edges the hand is carrying, `held` what it is carrying
    /// them on (a box does not snap to itself), and `row` the track whose boxes
    /// are the neighbours: an edge on another track is another track's business.
    pub(super) fn pull_to_edge(
        &self,
        input: &Input,
        row: f32,
        held: &[usize],
        moving: &[f64],
    ) -> f64 {
        let reach = self.snap_reach(input);
        if reach <= 0.0 {
            return 0.0;
        }
        // the neighbours' edges on this row, the position cursor and the
        // markers: where the music already is, and where the reader put a mark
        let edges = self
            .clips
            .iter()
            .enumerate()
            .filter(|(i, _)| !held.contains(i) && (self.row(*i) - row).abs() <= f32::EPSILON)
            .flat_map(|(_, clip)| [clip.place.offset, clip.place.offset + clip.place.dur])
            .chain(input.time.and_then(|t| t.cursor))
            .chain(self.editor.marks().iter().map(|m| m.time));
        let mut best = 0.0;
        let mut nearest = f64::INFINITY;
        for edge in edges {
            for m in moving {
                let d = edge - m;
                if d.abs() <= reach && d.abs() < nearest {
                    nearest = d.abs();
                    best = d;
                }
            }
        }
        best
    }

    /// The space a curve is drawn against, with the one fact a container
    /// decides for its layers: **whether this is the active one**.
    pub(super) fn space(&self, view: View, span: f64, name: &str) -> TimeSpace {
        let mut space = TimeSpace::of(view, span);
        space.active = self.layer.as_deref() == Some(name);
        space
    }

    /// Whether a layer is one of the ones that are not drawn.
    pub(super) fn is_hidden(&self, name: &str) -> bool {
        self.hidden.iter().any(|h| h == name)
    }

    /// Whether a curve is turned off: it drives nothing.
    pub(super) fn is_off(&self, name: &str) -> bool {
        self.off.iter().any(|o| o == name)
    }

    /// Whether a curve has no points yet: it is drawn as its parameter's
    /// resting line and drives nothing.
    pub(super) fn is_resting(&self, name: &str) -> bool {
        self.resting.iter().any(|o| o == name)
    }

    /// **Every curve over a port that only steps edits as steps** (a mute's):
    /// the body of each curve the `targets` prop names a toggle or a stepped
    /// port of, by the strip's table.
    pub(super) fn mark_steps(&mut self) {
        for (name, body) in &mut self.bodies {
            let steps = self
                .targets
                .get(name)
                .and_then(|port| clausters_core::graphs::mixer::ports::strip_port(port))
                .is_some_and(|port| {
                    port.domain != clausters_core::graphs::mixer::ports::Domain::Continuous
                });
            body.set("steps", &Value::from(steps));
        }
    }

    /// **The color a box is drawn in**: its own, else its track's, else the
    /// theme's (`None`).
    pub(super) fn box_color(&self, clip: &Clip) -> Option<clausters_gui_draw::theme::Color> {
        self.colors
            .get(&clip.name)
            .or_else(|| self.colors.get(&clip.track))
            .copied()
    }

    /// The track header a track's own props ask for. Presence-driven, like every
    /// header here: a track that carries no mixer state offers no controls.
    ///
    /// **A folder that does not sum has no strip**: its header is its mute,
    /// its solo and its fold, which reach the tracks it holds, and nothing a
    /// strip would answer (no dial, no meter, no automation).
    pub(super) fn header(&self, track: &TrackRow, indent: f32) -> track::Header {
        let strip = self.has_strip(&track.name);
        track::Header {
            w: (indent > 0.0).then_some(indent),
            mute: Some(track.mute),
            solo: Some(track.solo),
            // **its number, and a column for each group that holds it**
            nest: self.depth(&track.name) + 1,
            lanes: self
                .lanes_shown
                .as_ref()
                .filter(|_| self.has_lanes(&track.name))
                .map(|shown| shown.contains(&track.name)),
            // **A dial per port of the strip a hand turns**: its volume, its
            // pan and its width, each over the range the strip's table gives
            // it, and each drawn live where a curve drives it.
            dials: DIAL_PORTS
                .iter()
                .filter(|_| strip)
                .map(|&port| track::Dial {
                    port,
                    fraction: dial_fraction(port, port_value(track, port)),
                    live: self.automation_of(track, port).is_some(),
                })
                .collect(),
            color: self.colors.get(&track.name).copied(),
            // **Offered on every track, including the ones with nothing to
            // show** *(asked for by the user 2026-09-12)*. The first press on a
            // bare track is what **adds** its gain automation, the way a double
            // click on a header adds a track: the owner reads "show me this
            // track's automation" and makes one where there is none. So the
            // button is not a view of something that exists, it is the verb
            // that brings it into being and then hides and shows it.
            //
            // **A facility, and it says so**: what a track may automate is its
            // own question, and this is the smallest thing that makes a multitrack
            // with automation editable while that is worked out. See
            // `crates/clausters-gui/PLAN.md`, "The whole interaction vocabulary is
            // provisional".
            curves: strip.then_some(track.curves),
            // **Silent, and the right length**: the strip's width follows the
            // channel count and nothing else, so a hit test lays the header out
            // exactly where the drawing did without reading a bus.
            meters: self
                .meters
                .get(&track.name)
                .filter(|_| strip)
                .map_or_else(Vec::new, |m| vec![(0.0, 0.0); m.channels]),
        }
    }

    /// **The curve that moves parameter `port` of this track's graph**: a row
    /// under it the `automated` prop says that of, with its break-points.
    pub(super) fn automation_of(
        &self,
        track: &TrackRow,
        port: &str,
    ) -> Option<&crate::host::elements::curve::Curve> {
        self.curves
            .iter()
            .filter(|curve| curve.owner == track.name)
            .find(|curve| {
                self.automated
                    .iter()
                    .any(|(name, driven)| *name == curve.name && driven == port)
            })
            .and_then(|curve| self.bodies.get(&curve.name))
            .filter(|body| !body.points().is_empty())
    }

    /// **The parameters the headers are the controls of**: each track's
    /// dials and its mute, at the track's own value, with the bus of the
    /// curve over it (`reads`), or a bus nobody reads for a curve that does
    /// not sound.
    pub(super) fn port_controls(&self) -> Vec<Control> {
        let mut out = Vec::with_capacity(self.tracks.len() * (DIAL_PORTS.len() + 1));
        for track in &self.tracks {
            for port in DIAL_PORTS.into_iter().chain([MUTE]) {
                let part = (track.name.clone(), port.to_string());
                let bus = match self.reads.get(&part) {
                    Some(&bus) => Some(bus),
                    None => self.automation_of(track, port).map(|_| -1),
                };
                out.push(Control {
                    value: Value::from(port_value(track, port)),
                    part: Some(part),
                    bus,
                    continuous: port != MUTE,
                });
            }
        }
        out
    }

    /// **What the control of a parameter shows, told by the host.** Over a
    /// curve it is drawn and written nowhere; the track's own otherwise.
    pub(super) fn show_port(&mut self, part: &ControlPart, value: &Value) {
        let Some(value) = value.as_f64().map(|v| v as f32) else {
            return;
        };
        let Some(i) = self.tracks.iter().position(|t| t.name == part.0) else {
            return;
        };
        let driven =
            self.reads.contains_key(part) || self.automation_of(&self.tracks[i], &part.1).is_some();
        if driven {
            self.shown.insert(part.clone(), value);
        } else {
            self.shown.remove(part);
            set_port(&mut self.tracks[i], &part.1, value);
        }
    }

    /// **What the control of `port` stands at**: what it was told to show
    /// over a curve, or the track's own value.
    pub(super) fn control_value(&self, track: &TrackRow, port: &str) -> f32 {
        // nothing is looked up for a window with no curve over a control
        if self.shown.is_empty() {
            return port_value(track, port);
        }
        self.shown
            .get(&(track.name.clone(), port.to_string()))
            .copied()
            .unwrap_or_else(|| port_value(track, port))
    }

    /// The same header with the **levels read**, which only a draw can do: the
    /// values are in the shared segment and are one atomic load each, so a
    /// meter costs a frame's read rather than a message.
    pub(super) fn live_header(&self, track: &TrackRow, ctx: &Ctx) -> track::Header {
        let mut header = self.header(track, ctx.indent);
        for dial in &mut header.dials {
            dial.fraction = dial_fraction(dial.port, self.control_value(track, dial.port));
        }
        // the mute is one more view of its parameter: over a curve, its bus
        if let Some(mute) = &mut header.mute {
            *mute = self.control_value(track, MUTE) >= 0.5;
        }
        let Some(meter) = self.meters.get(&track.name) else {
            return header;
        };
        for (channel, slot) in header.meters.iter_mut().enumerate() {
            let channel = channel as i32;
            *slot = (
                ctx.world.level(meter.level + channel, Rate::Control),
                if meter.mark < 0 {
                    0.0
                } else {
                    ctx.world.level(meter.mark + channel, Rate::Control)
                },
            );
        }
        header
    }
}

/// The port a header's mute is the control of.
pub(super) const MUTE: &str = clausters_core::graphs::mixer::MUTE;

/// **The ports a header's dials control**, in the order they are drawn.
pub(super) const DIAL_PORTS: [&str; track::MAX_DIALS] = [
    clausters_core::graphs::mixer::GAIN,
    clausters_core::graphs::mixer::PAN,
    clausters_core::graphs::mixer::WIDTH,
];

/// What a track's own field says of `port`, where no curve drives it.
/// **`port` of `track` set to `value`**: the one write a dial's drag and its
/// double click share.
pub(super) fn set_port(track: &mut TrackRow, port: &str, value: f32) {
    match port {
        clausters_core::graphs::mixer::PAN => track.pan = value,
        clausters_core::graphs::mixer::WIDTH => track.width = value,
        MUTE => track.mute = value >= 0.5,
        _ => track.gain = value,
    }
}

/// **The value a dial of `port` goes back to**: the strip's table's initial,
/// unity for the volume and the width, the centre for the pan.
pub(super) fn port_default(port: &str) -> f32 {
    clausters_core::graphs::mixer::ports::strip_port(port).map_or(0.0, |spec| spec.initial as f32)
}

pub(super) fn port_value(track: &TrackRow, port: &str) -> f32 {
    match port {
        clausters_core::graphs::mixer::PAN => track.pan,
        clausters_core::graphs::mixer::WIDTH => track.width,
        MUTE => f32::from(u8::from(track.mute)),
        _ => track.gain,
    }
}

/// **The range a dial of `port` turns through**: the strip's table's.
pub(super) fn port_range(port: &str) -> (f32, f32) {
    clausters_core::graphs::mixer::ports::strip_port(port)
        .map_or((0.0, 1.0), |spec| (spec.min as f32, spec.max as f32))
}

/// **A dial of `port` as a control's range**: the strip's table's ends,
/// read by the rule a knob and a slider read theirs by
/// ([`crate::host::values::Range`]), so one value stands at one place on a
/// header's dial and on a strip's fader.
fn dial_range(port: &str) -> crate::host::values::Range {
    let (min, max) = port_range(port);
    crate::host::values::Range {
        value: min,
        min,
        max,
        curve: 0.0,
        exponential: false,
        step: 0.0,
        default: None,
        reads: None,
        label: None,
        text_size: 1.0,
    }
}

/// Where `value` stands on a dial of `port`, as a fraction of its range.
pub(super) fn dial_fraction(port: &str, value: f32) -> f32 {
    let mut range = dial_range(port);
    range.value = value;
    range.fraction()
}

/// The value a dial of `port` at `fraction` stands for.
pub(super) fn dial_value(port: &str, fraction: f32) -> f32 {
    let mut range = dial_range(port);
    range.set_fraction(fraction.clamp(0.0, 1.0));
    range.value
}
