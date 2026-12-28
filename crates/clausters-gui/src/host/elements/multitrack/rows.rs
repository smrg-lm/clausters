//! **The stack**: which row is where, how tall it is, and the header beside it.
//!
//! The vertical model, apart from what is drawn on it and from what a hand does
//! to it. A row is a track or one of its automation rows, and everything here
//! answers one of three questions -- where a row is on screen, which row a `y`
//! is in, and how tall each is once a reader has zoomed one. The time axis'
//! half is here too, since a box's rectangle needs both: where a sample lands,
//! and what a box's edges may reach.

use super::*;
use crate::host::values::{Range, Warp};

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
        self.stack(m).track_at(rect, self.scrolled(rect, m), y)
    }

    /// **The vertical axis**: the tracks and the automation rows under them, in
    /// the order they are drawn. Built per ask rather than kept, because it is
    /// derived from two lists a `/gui_set` replaces whole.
    ///
    /// **Resolved at the window's scale** (`m`): the heights, the gap and the
    /// scroll are kept logical, as the wire states them, and only the stack a
    /// picture or a hit test reads is in device pixels.
    ///
    /// The tracks of a [`fixed`](super::Multitrack::fixed) view share the
    /// height it was last drawn in.
    pub(super) fn stack(&self, m: &Metrics) -> stack::Stack {
        self.stack_in(self.drawn_h.get() * m.ui_scale, m)
    }

    /// [`Self::stack`] in a view `seen` device pixels tall.
    pub(super) fn stack_in(&self, seen: f32, m: &Metrics) -> stack::Stack {
        if self.fixed
            && let Some(height) = self.shared_height(seen, m)
        {
            let mut tracks = self.tracks.clone();
            for track in &mut tracks {
                track.height = height;
            }
            return self.stack_of(&tracks, m);
        }
        self.stack_of(&self.tracks, m)
    }

    /// **How tall each track is where they share out `seen`**, in logical
    /// pixels, between their floor and their ceiling, what is not a track
    /// keeping its height; `None` before the view was drawn, or with no track.
    pub(super) fn shared_height(&self, seen: f32, m: &Metrics) -> Option<f32> {
        let shown = || self.tracks.iter().filter(|t| !self.takes_no_row(&t.name));
        let count = shown().count();
        if seen <= 0.0 || count == 0 {
            return None;
        }
        let tracks: f32 = shown().map(|t| t.height * m.ui_scale).sum();
        let other = self.stack_of(&self.tracks, m).content_height() - tracks;
        let height = (seen - other) / (count as f32 * m.ui_scale);
        Some(height.clamp(MIN_LANE_H, MAX_LANE_H))
    }

    /// The stack of these `tracks`, as tall as each says.
    fn stack_of(&self, tracks: &[TrackRow], m: &Metrics) -> stack::Stack {
        stack::Stack::with_lanes(
            tracks,
            &self.lanes,
            &self.curves,
            self.gap,
            m.ui_scale,
            |t| !self.takes_no_row(&t.name),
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
            .lane_rects(rect, self.scrolled(rect, m), self.lanes.len())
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

    /// **Automation row `n` as tall as `height`**, held to its bounds and kept
    /// as a reader's zoom.
    pub(super) fn size_curve(&mut self, n: usize, height: f32) {
        if let Some(curve) = self.curves.get_mut(n) {
            curve.height = height.clamp(MIN_CURVE_H, MAX_LANE_H);
            self.curve_zoom.insert(curve.name.clone(), curve.height);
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

    /// **Whether this track takes no row**: it is out of sight, or a folded
    /// folder holds it, at any depth. A folder that holds itself, however
    /// far round, folds nothing it is not already inside.
    pub(super) fn takes_no_row(&self, track: &str) -> bool {
        if self.tracks_hidden.iter().any(|t| t == track) {
            return true;
        }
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

    /// **Whether this folder's row is the sum of what it holds**, and not its
    /// minimap (the `summed` prop).
    pub(super) fn shows_sum(&self, track: &str) -> bool {
        self.is_folder(track)
            && match &self.summed {
                Some(summed) => summed.iter().any(|name| name == track),
                None => self.has_strip(track),
            }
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

    /// **The vertical scroll in device pixels**, as the stack seen in `rect` at
    /// `m` reads it: never past its last row, whatever a track folded, hidden
    /// or taken away left it at.
    pub(super) fn scrolled(&self, rect: Rect, m: &Metrics) -> f32 {
        self.clamped_scroll(rect, m, self.scroll) * m.ui_scale
    }

    /// How much of `height` device pixels of the view no panel covers.
    pub(super) fn uncovered(&self, height: f32, m: &Metrics) -> f32 {
        (height - self.covered.get() * m.ui_scale).max(0.0)
    }

    /// **The track in hand**: the first one held, else the first held box's.
    pub(super) fn held_track(&self) -> Option<usize> {
        let of_box = || {
            let clip = self.selected.first().and_then(|&i| self.clips.get(i))?;
            Some(clip.track.as_str())
        };
        let name = self
            .held_tracks
            .first()
            .map(String::as_str)
            .or_else(of_box)?;
        self.tracks.iter().position(|t| t.name == name)
    }

    /// The rows of the whole stack, from its top.
    fn whole_rows(&self, m: &Metrics) -> Vec<Rect> {
        let stack = self.stack(m);
        stack.rects(Rect::new(0.0, 0.0, 1.0, stack.content_height()), 0.0)
    }

    /// **How far down the stack the middle of track `i`'s row is**, logical,
    /// or `None` where it takes no row.
    pub(super) fn track_middle(&self, i: usize, m: &Metrics) -> Option<f32> {
        let whole = Rect::new(0.0, 0.0, 1.0, self.stack(m).content_height());
        let row = *self
            .stack(m)
            .track_rects(whole, 0.0, self.tracks.len())
            .get(i)?;
        (row.h > 0.0).then_some((row.y + row.h * 0.5) / m.ui_scale)
    }

    /// **Every row scaled by `factor` about `anchor`**, a height down the
    /// stack (logical): what stood there, the same part of the same row, stays
    /// where it is seen, as far as the stack's ends allow.
    pub(super) fn scale_rows_about(&mut self, factor: f32, anchor: f32, rect: Rect, m: &Metrics) {
        let at = anchor * m.ui_scale;
        let rows = self.whole_rows(m);
        let under = rows
            .iter()
            .position(|row| row.h > 0.0 && (row.y..row.y + row.h).contains(&at));
        self.scale_rows(factor);
        let to = under.and_then(|i| {
            let (was, now) = (rows[i], *self.whole_rows(m).get(i)?);
            Some((now.y + (at - was.y) / was.h * now.h) / m.ui_scale)
        });
        let want = self.scroll + to.unwrap_or(anchor) - anchor;
        self.scroll = self.clamped_scroll(rect, m, want);
    }

    /// Where each **track** lands, by track index.
    pub(super) fn track_rects(&self, rect: Rect, m: &Metrics) -> Vec<Rect> {
        self.stack(m)
            .track_rects(rect, self.scrolled(rect, m), self.tracks.len())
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
        self.stack(m)
            .tracks_crossed(rect, self.scrolled(rect, m), y0, y1)
    }

    /// The track a hand **is heading for**, always -- the *drag*'s question.
    /// It answers for the gaps between tracks and clamps past
    /// either end, which is the whole of why a dragged clip neither jumps nor
    /// oscillates.
    pub(super) fn track_toward(&self, rect: Rect, m: &Metrics, y: f64) -> usize {
        self.stack(m).track_toward(rect, self.scrolled(rect, m), y)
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
        self.header_under(at, input.rect, input.indent, input.metrics)
    }

    /// [`Self::header_at`], over the placement `rect` and its header column
    /// of `indent`.
    fn header_under(
        &self,
        at: (f64, f64),
        rect: Rect,
        indent: f32,
        m: &Metrics,
    ) -> Option<(usize, track::HeaderPart)> {
        // **the nesting band first**: a column is its track's, down every
        // row it holds
        if let Some((i, fold)) = self.column_at(rect, m, at) {
            let part = if fold {
                track::HeaderPart::Fold
            } else {
                track::HeaderPart::Body
            };
            return Some((i, part));
        }
        let i = self.track_at(rect, m, at.1)?;
        let row = self.track_rects(rect, m)[i];
        let band = crate::host::timeline::gutter_band(row, indent);
        let header = self.header(&self.tracks[i], indent);
        let part = track::header_hit(band, &header, m, at.0, at.1)?;
        Some((i, part))
    }

    /// The part of the header of `curve`'s row under `at`.
    pub(super) fn curve_part(
        &self,
        curve: usize,
        at: (f64, f64),
        rect: Rect,
        indent: f32,
        m: &Metrics,
    ) -> Option<track::HeaderPart> {
        let stack = self.stack(m);
        let rows = stack.rects(rect, self.scrolled(rect, m));
        let row = (0..rows.len()).find(|&i| stack.row(i) == Some(stack::Row::Curve(curve)))?;
        let band = crate::host::timeline::gutter_band(rows[row], indent);
        let header = self.curve_header(self.curves.get(curve)?, indent);
        track::header_hit(band, &header, m, at.0, at.1)
    }

    /// What the switch of a curve's row under `at` says.
    fn curve_switch_readout(
        &self,
        at: (f64, f64),
        rect: Rect,
        indent: f32,
        m: &Metrics,
    ) -> Option<String> {
        use crate::host::widget::element::Held;
        let stack = self.stack(m);
        let row = stack.row_at(rect, self.scrolled(rect, m), at.1)?;
        let Some(stack::Row::Curve(n)) = stack.row(row) else {
            return None;
        };
        let header = self.curve_header(self.curves.get(n)?, indent);
        let (name, held) = match self.curve_part(n, at, rect, indent, m)? {
            track::HeaderPart::Active => ("Automation active", header.active?),
            track::HeaderPart::Writes => ("Armed to write", header.writes?),
            _ => return None,
        };
        crate::host::status::control_said(Some(name), Held::Switch(held))
    }

    /// **The control of `port` on row `track`, said**: its name and what it
    /// holds, under the pointer and once a hand has moved it.
    pub(super) fn port_said(&self, track: usize, port: &str) -> Option<String> {
        use crate::host::widget::element::Held;
        let value = self.tracks.get(track)?.port(port)?.shown();
        let held = match port {
            MUTE | model::SOLO => Held::Switch(value >= 0.5),
            _ if is_level(port) => Held::Level(value),
            _ => Held::Number(f64::from(value)),
        };
        crate::host::status::control_said(Some(context::port_label(port)), held)
    }

    /// **What the row of `curve` is called**: a curve named after the
    /// parameter it moves is called what the header calls that parameter, and
    /// any other by its own name.
    pub(super) fn row_name<'a>(&self, curve: &'a model::Curve) -> &'a str {
        let own = curve.shown();
        let of_the_strip = self.curves.iter().any(|c| c.name == curve.name)
            && self
                .targets
                .get(&curve.name)
                .is_some_and(|port| port == own);
        if of_the_strip {
            context::port_label(own)
        } else {
            own
        }
    }

    /// **The control of a header at `at`, said**: its name and what it holds,
    /// as a control of a window is ([`crate::host::status::control_said`]).
    /// `None` off every one of them.
    pub(super) fn header_readout(
        &self,
        at: (f64, f64),
        rect: Rect,
        indent: f32,
        m: &Metrics,
    ) -> Option<String> {
        use crate::host::widget::element::Held;
        // **a dial in hand is what is read**, wherever the pointer went
        if let Some(f) = &self.fading {
            return self.port_said(self.track_named(&f.track)?, f.port);
        }
        if let Some(said) = self.curve_switch_readout(at, rect, indent, m) {
            return Some(said);
        }
        let (i, part) = self.header_under(at, rect, indent, m)?;
        let track = &self.tracks[i];
        let header = self.header(track, indent);
        let (name, held) = match part {
            track::HeaderPart::Mute => return self.port_said(i, MUTE),
            track::HeaderPart::Solo => return self.port_said(i, model::SOLO),
            track::HeaderPart::Dial(dial) => {
                return self.port_said(i, header.dials.get(dial)?.port);
            }
            // the curves drawn, and not the mode they are played by,
            // whose `off` is that none does
            track::HeaderPart::Curves => {
                let said = match (header.curves?, header.automated) {
                    (true, true) => "Curves shown, automation active",
                    (true, false) => "Curves shown",
                    (false, true) => "Curves hidden, automation active",
                    (false, false) => "Curves hidden",
                };
                (said, Held::Nothing)
            }
            track::HeaderPart::Effects => (header.effects?.said(), Held::Nothing),
            track::HeaderPart::Active | track::HeaderPart::Writes => return None,
            track::HeaderPart::Lanes => ("Take lanes", Held::Switch(header.lanes?)),
            track::HeaderPart::Arm => ("Armed for recording", Held::Switch(header.arm?)),
            track::HeaderPart::Monitor => {
                let said = match header.monitor? {
                    Monitor::Off => "Input not heard",
                    Monitor::Auto => "Input heard while armed and not playing",
                    Monitor::On if header.input_waits => {
                        "Input heard once it is open: press to open it"
                    }
                    Monitor::On => "Input heard always",
                };
                (said, Held::Nothing)
            }
            track::HeaderPart::Fold => {
                let folded = self.folded.as_ref()?.contains(&track.name);
                (if folded { "Unfold" } else { "Fold" }, Held::Nothing)
            }
            // what clipped and by how much, once something has
            track::HeaderPart::Meters => {
                let overs: Vec<String> = self
                    .lamps
                    .get(&track.name)?
                    .iter()
                    .filter(|lamp| lamp.lit())
                    .filter_map(|lamp| meters::lamp_text(lamp.max(), 2))
                    .collect();
                return meters::overs_said(&overs);
            }
            track::HeaderPart::Body => return None,
        };
        crate::host::status::control_said(Some(name), held)
    }

    /// **Whether the track at `i` is the one `was` had there under another name**:
    /// neither list has the other's, so it is one a hand made, now called as its
    /// owner calls it.
    pub(super) fn is_made(&self, was: &[TrackRow], i: usize) -> bool {
        let (Some(before), Some(now)) = (was.get(i), self.tracks.get(i)) else {
            return false;
        };
        self.track_named(&before.name).is_none() && !was.iter().any(|t| t.name == now.name)
    }

    /// **A track a hand made keeps what the hand gave it** under the name its
    /// owner calls it by: it is held, and as tall as it was made.
    pub(super) fn rename_made(&mut self, was: &[TrackRow]) {
        for (i, before) in was.iter().enumerate() {
            if !self.is_made(was, i) {
                continue;
            }
            let name = self.tracks[i].name.clone();
            for held in &mut self.held_tracks {
                if *held == before.name {
                    held.clone_from(&name);
                }
            }
            if let Some(height) = self.zoom.remove(&before.name) {
                self.zoom.insert(name, height);
            }
        }
    }

    /// **Lays the hand's own row heights back over what a payload says.**
    ///
    /// How tall a track is drawn is this window's and the wire carries none of
    /// it -- but a `tracks` payload states a height on every row, because the
    /// prop has always had one -- so a fader moved or a track added would
    /// otherwise take a reader's vertical zoom away with it. The same rule the
    /// scroll and the box selection follow, applied where the payload lands.
    ///
    /// **A row that is gone keeps its height here**: an undo brings it back
    /// under its name, as tall as it was left.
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
    }

    /// **A scroll that cannot lose the stack**: clamped to what there is below
    /// the window, and pinned at the top when the whole thing fits.
    ///
    /// The floor is zero and the ceiling is how much of the stack is off the
    /// bottom, or under a panel shown over it, so the last row can always be
    /// brought into view and never past it. A stack shorter than its window has a ceiling of zero, which is the
    /// same statement: there is nothing to scroll to.
    /// Logical, as the scroll is kept.
    pub(super) fn clamped_scroll(&self, rect: Rect, m: &Metrics, want: f32) -> f32 {
        let foot = self.stack_in(rect.h, m).content_height();
        let over = (foot - self.uncovered(rect.h, m)).max(0.0) / m.ui_scale;
        want.clamp(0.0, over)
    }

    /// **Brings one of the tracks `names` into view**, unless one is seen
    /// whole already: the one that moves the stack the least. What a verb
    /// made is not left past an edge.
    /// A stack never drawn stays at its top.
    pub(super) fn reveal_tracks(&mut self, names: &[String]) {
        let seen = self.drawn_h.get() - self.covered.get();
        if seen <= 0.0 {
            return;
        }
        // logical, as the scroll is kept
        let stack = self.stack(&Metrics::default());
        let span = crate::host::scroll::Span::new(stack.content_height(), seen);
        let top = Rect::new(0.0, 0.0, 1.0, seen);
        let to = self
            .tracks
            .iter()
            .zip(stack.track_rects(top, 0.0, self.tracks.len()))
            .filter(|(track, rect)| rect.h > 0.0 && names.contains(&track.name))
            .map(|(_, rect)| span.reveal(span.clamp(self.scroll), rect.y, rect.h, 0.0))
            .min_by(|a, b| (a - self.scroll).abs().total_cmp(&(b - self.scroll).abs()));
        if let Some(to) = to {
            self.scroll = to;
        }
    }

    /// **What kind of row a y is on** -- a track, an automation row, or nothing
    /// at all past either end of the stack.
    pub(super) fn row_kind(&self, input: &Input, y: f64) -> Option<stack::Row> {
        let stack = self.stack(input.metrics);
        stack.row(stack.row_at(input.rect, self.scrolled(input.rect, input.metrics), y)?)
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

    /// **Every curve is edited and drawn as the port it drives is**, by the
    /// strip's table: a toggle's or a stepped port's (a mute's) as steps, and
    /// a level's by the fader's law, so its point stands where the dial and
    /// the fader of the same value do; an effect's control as its curve says
    /// (`warps` and `stepped`), so an octave of a frequency is as tall
    /// wherever it is and a list's is steps. A
    /// segment goes straight in the control's own unit, as it sounds, and is
    /// drawn bent where the lane is.
    pub(super) fn mark_ports(&mut self) {
        for (name, body) in &mut self.bodies {
            let port = self
                .targets
                .get(name)
                .and_then(|port| clausters_core::graphs::mixer::ports::strip_port(port));
            let steps = match self.stepped.get(name) {
                Some(count) => *count as u32,
                None => u32::from(port.is_some_and(|port| {
                    port.domain != clausters_core::graphs::mixer::ports::Domain::Continuous
                })),
            };
            let level = port.is_some_and(|port| port.is_level());
            body.set("steps", &Value::from(steps));
            let warp = self.warps.get(name).map_or("linear", String::as_str);
            body.set("warp", &Value::from(if level { "fader" } else { warp }));
        }
    }

    /// **The color a box is drawn in**: its own, else its track's, else the
    /// theme's (`None`).
    pub(super) fn box_color(&self, clip: &Clip) -> Option<clausters_gui_draw::theme::Tint> {
        self.colors
            .get(&clip.name)
            .or_else(|| self.colors.get(&clip.track))
            .copied()
    }

    /// Whether the headers show `control`, by its name.
    pub(super) fn offers(&self, control: &str) -> bool {
        self.controls
            .as_ref()
            .is_none_or(|shown| shown.iter().any(|name| name == control))
    }

    /// **What of a row's size the pointer is over**: the right edge of the
    /// headers, all of them at once, or the bottom edge of a track's row or
    /// an automation row's, the gap under it included: the line the eye
    /// takes for the edge is between the two rows.
    pub(super) fn edge_at(&self, input: &Input, at: (f64, f64)) -> Option<Sizes> {
        let rect = input.rect;
        let right = f64::from(rect.x + input.indent);
        let reach = f64::from(track::EDGE_PX);
        if input.indent <= 0.0
            || at.0 >= right
            || at.0 < f64::from(rect.x)
            || at.1 < f64::from(rect.y)
            || at.1 > f64::from(rect.y + rect.h)
        {
            return None;
        }
        if at.0 >= right - reach {
            return Some(Sizes::Headers);
        }
        let stack = self.stack(input.metrics);
        let scroll = self.scrolled(input.rect, input.metrics);
        let gap = f64::from(self.gap * input.metrics.ui_scale);
        let j = stack.rects(rect, scroll).iter().position(|row| {
            let edge = f64::from(row.y + row.h);
            at.1 >= edge - reach && at.1 < edge + gap
        })?;
        match stack.row(j)? {
            stack::Row::TrackRow(i) => Some(Sizes::Track(self.tracks.get(i)?.name.clone())),
            stack::Row::Curve(n) => Some(Sizes::Curve(self.curves.get(n)?.name.clone())),
            stack::Row::Lane(_) => None,
        }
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
            mute: track
                .port(MUTE)
                .filter(|_| self.offers(MUTE))
                .map(|p| p.shown() >= 0.5),
            solo: track
                .port(model::SOLO)
                .filter(|_| self.offers(model::SOLO))
                .map(|p| p.shown() >= 0.5),
            // **its number, and a column for each group that holds it**
            nest: self.depth(&track.name) + 1,
            lanes: self
                .lanes_shown
                .as_ref()
                .filter(|_| self.offers(headers::LANES) && self.has_lanes(&track.name))
                .map(|shown| shown.contains(&track.name)),
            arm: self
                .armed
                .as_ref()
                .filter(|_| self.offers(headers::ARM) && self.takes_sound(track))
                .map(|armed| armed.contains(&track.name)),
            monitor: self
                .monitors
                .as_ref()
                .filter(|_| self.offers(headers::MONITOR) && self.takes_sound(track))
                .map(|ways| ways.get(&track.name).copied().unwrap_or_default()),
            input_waits: self.inputs_wait.contains(&track.name),
            // **A dial per port of the strip a hand turns**: its volume, its
            // pan and its width, each over the range the strip's table gives
            // it, and each drawn live where a bus drives it.
            dials: DIAL_PORTS
                .iter()
                .filter(|port| strip && self.offers(port))
                .filter_map(|&port| {
                    let shown = track.port(port)?;
                    Some(track::Dial {
                        port,
                        fraction: dial_fraction(port, shown.shown()),
                        live: shown.bus.is_some(),
                    })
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
            curves: (strip && self.offers(headers::AUTOMATION)).then_some(track.curves),
            automated: self.automating.contains(&track.name),
            effects: (strip && self.offers(headers::EFFECTS) && self.effects.is_some())
                .then(|| self.chain_of(&track.name)),
            active: None,
            writes: None,
            // **Silent, and the right length**: the strip's width follows the
            // channel count and nothing else, so a hit test lays the header out
            // exactly where the drawing did without reading a bus.
            meters: self
                .meters
                .get(&track.name)
                .filter(|_| strip && self.offers(headers::METER))
                .map_or_else(Vec::new, |m| vec![Default::default(); m.channels]),
        }
    }

    /// **What the header of a curve's own row offers**: whether it drives what
    /// it targets, and whether a hand on its control writes into it.
    pub(super) fn curve_header(
        &self,
        curve: &crate::host::structures::clips::Curve,
        indent: f32,
    ) -> track::Header {
        track::Header {
            w: (indent > 0.0).then_some(indent),
            nest: self.depth(&curve.owner) + 1,
            active: Some(!self.is_off(&curve.name)),
            writes: (self.curves_armed.as_ref()).map(|armed| armed.contains(&curve.name)),
            ..track::Header::default()
        }
    }

    /// The chain of effects of the track or the box called `name`.
    pub(super) fn chain_of(&self, name: &str) -> track::Chain {
        match self.effects.as_ref().and_then(|chains| chains.get(name)) {
            None => track::Chain::Empty,
            Some(false) => track::Chain::Bypassed,
            Some(true) => track::Chain::On,
        }
    }

    /// Whether a recording lands on `track`: one that plays regions, and no
    /// folder.
    fn takes_sound(&self, track: &TrackRow) -> bool {
        !self.is_folder(&track.name) && !self.boxless.contains(&track.name)
    }

    /// **What a track's header calls it**: its name, after the marks of one
    /// that is played from a render of itself ([`Multitrack::frozen`]) and of
    /// one never recorded onto ([`Multitrack::record_safe`]).
    pub(super) fn header_label(&self, track: &TrackRow) -> String {
        let frozen = self
            .frozen
            .as_ref()
            .is_some_and(|names| names.contains(&track.name));
        let safe = self.record_safe.contains(&track.name);
        let mut label = String::new();
        for (icon, _) in [("snowflake", frozen), ("lock", safe)]
            .iter()
            .filter(|(_, on)| *on)
        {
            label.push(crate::host::graphics::controls::icon(icon, '*'));
            label.push(' ');
        }
        label.push_str(track.shown());
        label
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

    /// **The parameter each control of the headers shows.**
    pub(super) fn port_parts(&self) -> Vec<(ControlPart, i32)> {
        let mut out = Vec::new();
        for track in &self.tracks {
            for (name, port) in model::PORTS.iter().zip(&track.ports) {
                if let Some(port) = port {
                    out.push(((track.name.clone(), (*name).to_string()), port.param));
                }
            }
        }
        out
    }

    /// The control of a part, to be told what it shows.
    pub(super) fn port_at(&mut self, part: &ControlPart) -> Option<&mut model::Port> {
        self.tracks
            .iter_mut()
            .find(|track| track.name == part.0)?
            .port_mut(&part.1)
    }

    /// **The headers' controls, as `params` names them**: a row keeps what its
    /// controls showed in `was`, while they show the same parameters.
    pub(super) fn name_ports(&mut self, was: &[TrackRow]) {
        let was: HashMap<&str, &TrackRow> = was.iter().map(|t| (t.name.as_str(), t)).collect();
        for track in &mut self.tracks {
            for (name, port) in model::PORTS.iter().zip(&mut track.ports) {
                let part = (track.name.clone(), (*name).to_string());
                *port = self.params.get(&part).map(|&param| {
                    was.get(track.name.as_str())
                        .and_then(|row| row.port(name))
                        .filter(|port| port.param == param)
                        .copied()
                        .unwrap_or_else(|| model::Port::new(param, port_default(name)))
                });
            }
        }
    }

    /// **Each track's clip lamps advanced by what its meter reads now**.
    /// Answers whether one lit or went further over.
    pub(super) fn tick_lamps(&mut self, live: &Live) -> bool {
        let mut moved = false;
        self.lamps
            .retain(|track, _| self.meters.contains_key(track));
        for (track, meter) in &self.meters {
            if meter.level < 0 || live.bus.is_none() {
                continue;
            }
            let levels = (0..meter.channels as i32).map(|c| live.control(meter.level + c));
            // a track that never clipped keeps no lamp
            let over = levels.clone().any(|level| level.abs() >= CLIP_CEILING);
            if !over && !self.lamps.contains_key(track) {
                continue;
            }
            let lamps = self.lamps.entry(track.clone()).or_default();
            lamps.resize(meter.channels, ClipLatch::new());
            for (lamp, level) in lamps.iter_mut().zip(levels) {
                let was = (lamp.lit(), lamp.max());
                lamp.tick(level, None, CLIP_CEILING);
                moved |= was != (lamp.lit(), lamp.max());
            }
        }
        moved
    }

    /// The same header with the **levels read**, which only a draw can do: the
    /// values are in the shared segment and are one atomic load each, so a
    /// meter costs a frame's read rather than a message.
    pub(super) fn live_header(&self, track: &TrackRow, ctx: &Ctx) -> track::Header {
        let mut header = self.header(track, ctx.indent);
        let Some(meter) = self.meters.get(&track.name) else {
            return header;
        };
        for (channel, slot) in header.meters.iter_mut().enumerate() {
            let channel = channel as i32;
            *slot = ChannelRead {
                level: ctx.world.level(meter.level + channel, Rate::Control),
                mark: if meter.mark < 0 {
                    0.0
                } else {
                    ctx.world.level(meter.mark + channel, Rate::Control)
                },
                clipped: self
                    .lamps
                    .get(&track.name)
                    .and_then(|lamps| lamps.get(channel as usize))
                    .and_then(|lamp| lamp.lit().then(|| lamp.max())),
            };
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

/// **The value a dial of `port` goes back to**: the strip's table's initial,
/// unity for the volume and the width, the centre for the pan.
pub(super) fn port_default(port: &str) -> f32 {
    clausters_core::graphs::mixer::ports::strip_port(port).map_or(0.0, |spec| spec.initial as f32)
}

/// **The range a dial of `port` turns through**: the strip's table's.
pub(super) fn port_range(port: &str) -> (f32, f32) {
    clausters_core::graphs::mixer::ports::strip_port(port)
        .map_or((0.0, 1.0), |spec| (spec.min as f32, spec.max as f32))
}

/// **Whether `port` is a level**, which every control turns by a fader's law
/// and reads in decibels: one whose unit in the strip's table is a gain.
fn is_level(port: &str) -> bool {
    clausters_core::graphs::mixer::ports::strip_port(port).is_some_and(|spec| spec.is_level())
}

/// **A dial of `port` as a control's range**: the strip's table's ends,
/// read by the rule a knob and a slider read theirs by
/// ([`Range`]), so one value stands at one place on a
/// header's dial and on a strip's fader.
fn dial_range(port: &str) -> Range {
    let (min, max) = port_range(port);
    Range {
        value: min,
        min,
        max,
        curve: 0.0,
        warp: if is_level(port) {
            Warp::Fader
        } else {
            Warp::Curve
        },
        step: 0.0,
        default: None,
        reads: None,
        suffix: String::new(),
        label: None,
        text_size: crate::host::widget::TextSize::Scale(1.0),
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
