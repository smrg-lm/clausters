//! Shared timeline navigation groups: the linked-views state model.
//!
//! Different views of the same sound must navigate as one -- the classic editor
//! layout is a waveform lane and a spectrogram lane under one time axis with
//! one selection. This module extracts the per-widget navigation/selection/
//! playhead state (formerly a per-slot [`View`] in each front) into one
//! **group** model owned by the host core: a horizontal [`View`] window, the
//! selection and the playhead anchor, shared by every member widget. Both
//! widget kinds and both fronts drive the same component, so the navigation
//! logic lands once; per-widget state keeps only the vertical axis
//! (`y_start`/`y_len` on `EditorProps`).
//!
//! Grouping is **explicit**: a timeline widget with a `link` (int) prop joins
//! the group of that id; without one it gets a private group keyed by its own
//! widget id ([`GroupKey::Solo`]). Explicit rather than by shared source,
//! because an editor item may also want *unlinked* views of one file, and a
//! link may span sources (aligned takes). Membership is live: a `/gui_set
//! link` moves a widget between groups (a negative link unlinks it, keeping
//! its current view).
//!
//! The group state navigates in **timeline sample units**, not in any one
//! member's buffer: the group's length is the maximum of its members'
//! registered data extents (a shorter member simply ends earlier), and a group
//! may span windows. That shape is what the multitrack (DAW-style) view is
//! built on: a clip there is a member with a *placement* -- a start offset on
//! the same shared timeline, set through [`Host::set_timeline_offset`](super::Host::set_timeline_offset) -- so a
//! lane of clips and a pair of linked lanes are one model, not two.
//!
//! A **selection is a count of samples**, always: `sel_len` is how many of them
//! it holds, and `sel_start` is the first ([`snap_selection`] is the one door).
//! A sweep is a pixel gesture and a pixel is worth a fraction of a sample once
//! the view is zoomed in far enough -- so an unsnapped selection covers the
//! space *between* two samples, a region containing no data at all: it cannot
//! be played, it cannot be cut, and the band drawn for it answers for nothing.
//! The snap takes the samples the sweep **passed over** (`ceil`/`floor`), not
//! the ones it came nearest, so a sample joins the selection when the cursor
//! reaches it and not half a sample-width early. This is not the waveform's
//! rule but the group's, which is what makes it hold for a spectrogram too: the
//! two are views of one timeline, laid over each other by an editor, reading
//! one selection.
//!
//! A selection may also be **restricted on a second axis** -- the value range a
//! marquee swept over a view that measures one ([`value_span`]). That half is
//! *not* here, and the split is the point: the time span is the group's because
//! every linked view shows the same time, while the views sharing it measure
//! different things vertically -- amplitude, hertz, pitch -- so a range held in
//! the group would restrict a spectrogram in hertz by a waveform's amplitudes.
//! It lives on the widget that swept it (`EditorProps::sel_min`/`sel_max`),
//! beside the y window, which is the same line already drawn there: only the y
//! axis stays per-widget.
//!
//! Selection and playhead live in the group and **only** there: every reader
//! -- the frame renderer, the animation demand, the readouts -- resolves the
//! member's key and reads the shared state, so there is nothing to keep in
//! step. A member's own `sel_*`/`playhead*` props are the *seed* a fresh
//! group takes its def-time values from, and are inert from then on.

use std::collections::{HashMap, HashSet};

use clausters_core::timing::time::Time;

use crate::viewport::{TimeWindow, View};

use clausters_gui_draw::rect::Rect;

/// The navigation group a timeline widget belongs to.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum GroupKey {
    /// An explicit `link` group id, shared by every member declaring it.
    Link(i32),
    /// The private group of an unlinked widget, keyed by its own widget id.
    Solo(i32),
}

/// The group key of a timeline widget: its explicit `link`, or itself.
pub fn group_key(widget_id: i32, link: Option<i32>) -> GroupKey {
    match link {
        Some(group) => GroupKey::Link(group),
        None => GroupKey::Solo(widget_id),
    }
}

/// The value range a sweep from `a` to `b` (any order) covers on an axis whose
/// domain is `(min, max)` -- the second axis' door, beside [`snap_selection`].
///
/// **The same treatment on its own domain, which on a continuous axis means
/// ordering and clamping and nothing else.** The time axis snaps because its
/// data is discrete: a sweep takes the samples it *passed over*, and one it has
/// not reached yet is not in. An amplitude has nothing to pass over -- every
/// value between two samples' worth of height is a value the signal can take --
/// so the range is the two values under the sweep's edges, and the only thing
/// that can be wrong about it is naming a value the axis does not have. Where a
/// value axis *is* discrete (a roll's pitch), the passed-over rule holds in its
/// own unit, which is what the roll's own marquee already does with it.
pub fn value_span(a: f64, b: f64, domain: (f64, f64)) -> (f64, f64) {
    let (lo, hi) = (domain.0.min(domain.1), domain.0.max(domain.1));
    (a.min(b).clamp(lo, hi), a.max(b).clamp(lo, hi))
}

/// The samples a sweep from `a` to `b` (any order) covers, as `(start, len)` --
/// the one rounding every write goes through.
///
/// **The samples the sweep has passed over, not the ones it is nearest.** The
/// edges are `ceil` and `floor` rather than a rounding, so a sample joins the
/// selection when the cursor actually reaches it: rounding to the nearest would
/// take in a sample half a sample-width before the cursor gets there and drop
/// one it has already passed, which reads as the selection disagreeing with the
/// hand. `len` is a **count**: `start .. start + len` are the selected indices,
/// and a sweep that has not reached a sample yet selects nothing at all -- it is
/// still the click it started as, and so is one with no length, on a sample or
/// between two.
pub fn snap_selection(a: f64, b: f64) -> (f64, f64) {
    let (lo, hi) = (a.min(b).ceil(), a.max(b).floor());
    if hi < lo || a == b {
        return (lo, 0.0);
    }
    (lo, hi - lo + 1.0)
}

/// The shared state of one navigation group: the visible window, the
/// selection and the playhead anchor, all in timeline sample units.
///
/// Every member reads this one value -- it is what a linked view *is* -- so it
/// is `Copy`: a reader takes the state it draws with by value and the group
/// stays the only place it is written.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroupState {
    /// The visible horizontal window.
    pub nav: View,
    /// Selection start (samples).
    pub sel_start: f64,
    /// Selection length (samples; `<= 0` = no selection).
    pub sel_len: f64,
    /// The engine sample-clock value mapping to timeline sample 0 (negative =
    /// no playhead) -- the same convention as `EditorProps::playhead_at`.
    pub playhead_at: f64,
    /// The static cursor of a located, stopped transport (`< 0` = none).
    pub playhead: f64,
    /// **The position cursor** (`< 0` = none): where a playback starts and
    /// where a paste lands -- the same convention as `EditorProps::cursor`.
    ///
    /// The second line, and the only one a hand places. The playhead pair
    /// above says where the *music* is, swept from the clock or parked where
    /// the transport stopped; this says where the *reader* is, and nothing but
    /// a click on the ruler moves it. Group-wide because a paste anchor that
    /// differed between two lanes of one multitrack would not be an anchor.
    pub cursor: f64,
    /// The sweep's loop region (samples; `len <= 0` = the straight pass) -- the
    /// same convention as `EditorProps::playhead_loop_start`/`_len`. Group-wide
    /// like the anchor: linked views must wrap the line at the same place, or
    /// one file's waveform and spectrogram would disagree about where it is.
    pub playhead_loop_start: f64,
    pub playhead_loop_len: f64,
    /// **The extent this window was last clamped against.** Not a fact about
    /// the content -- that is `timeline_total`, read from the members -- but
    /// about *this window*: it is what says whether the view was showing
    /// everything or was zoomed into part of it, which is a question only
    /// answerable against the total that was in force when the hand left it.
    ///
    /// It is kept because a redefine cannot ask afterwards: the widget ids are
    /// allocated afresh and the new members carry no extent yet, so the total by
    /// key reads zero exactly when the answer is needed.
    pub total: usize,
}

impl GroupState {
    /// The selection as `(start, len)` in timeline samples, if one is active.
    pub fn selection(&self) -> Option<(f64, f64)> {
        (self.sel_len > 0.0).then_some((self.sel_start, self.sel_len))
    }

    /// Where the playhead stands, in timeline sample units, for an engine
    /// `sample_clock` -- the one place the sweep is defined, so every member of
    /// the group agrees.
    ///
    /// A transport that is *playing* anchors `playhead_at` and the line is
    /// swept from Rust every frame with no message per frame; a *located,
    /// stopped* one parks on the static `playhead`. `playhead_loop_len > 0`
    /// wraps the sweep inside `[playhead_loop_start, +len)` -- what a looping
    /// region (an editor's "play selection", a looping clip) actually does --
    /// and leaves the straight pass untouched otherwise.
    pub fn head_at(&self, sample_clock: f64) -> Option<f64> {
        self.swept_at(sample_clock)
            .or_else(|| (self.playhead >= 0.0).then_some(self.playhead))
    }

    /// **The position cursor**, or `None` where none has been placed -- the
    /// line a click on the ruler puts down, which nothing else moves.
    pub fn cursor(&self) -> Option<f64> {
        (self.cursor >= 0.0).then_some(self.cursor)
    }

    /// Where the *swept* playhead stands -- `Some` only while a transport is
    /// running (`playhead_at` anchored, the clock started), so a caller that
    /// must tell playing from stopped keeps that distinction; [`head_at`] adds
    /// the parked cursor on top.
    ///
    /// [`head_at`]: GroupState::head_at
    pub fn swept_at(&self, sample_clock: f64) -> Option<f64> {
        if self.playhead_at < 0.0 || sample_clock < 0.0 {
            return None;
        }
        // Clamped at the start rather than refused there. A clock of exactly 0
        // used to mean "the engine has not run yet", which is true of a device
        // clock and **false of a transport position**: 0 is where a multitrack
        // sits before anyone has moved it, and a session that opens there
        // would draw no line at all until something played. A sweep is never
        // left of the contents either way, so the clamp costs the device case
        // nothing but the block before its clock first ticks.
        let swept = (sample_clock - self.playhead_at).max(0.0);
        Some(match self.playhead_loop() {
            // `rem_euclid`, not `%`: a loop whose start sits past the anchor
            // makes the first pass negative, and a negative remainder would
            // park the line left of the region.
            Some((start, len)) => start + (swept - start).rem_euclid(len),
            None => swept,
        })
    }

    /// The playhead's loop region as `(start, len)` in samples, if one is set.
    pub fn playhead_loop(&self) -> Option<(f64, f64)> {
        (self.playhead_loop_len > 0.0)
            .then_some((self.playhead_loop_start.max(0.0), self.playhead_loop_len))
    }
}

/// **A group's state as it is held**: times on the axis ([`Time`]), the
/// group's rate beside them.
///
/// What every member reads is [`GroupState`], the same state in the frames of
/// the group's rate ([`GroupTime::frames`]), since a member draws samples and
/// samples are frames. The wire still speaks in those frames too, and the
/// group converts at its door with the same rate, so a frame crosses in and
/// out unchanged.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GroupTime {
    pub(crate) nav: TimeWindow,
    pub(crate) sel_start: Time,
    pub(crate) sel_len: Time,
    pub(crate) playhead_at: Option<Time>,
    pub(crate) playhead: Option<Time>,
    pub(crate) cursor: Option<Time>,
    pub(crate) loop_start: Time,
    pub(crate) loop_len: Time,
    pub(crate) total: Time,
    /// The frames a second the group's members speak.
    pub(crate) rate: f64,
}

impl GroupTime {
    /// `state`, in frames at `rate`, as times.
    pub(crate) fn of(state: &GroupState, rate: f64) -> Self {
        let time = |frames: f64| Time::from_frames(frames, rate);
        let placed = |frames: f64| (frames >= 0.0).then(|| time(frames));
        Self {
            nav: TimeWindow::of_frames(state.nav, rate),
            sel_start: time(state.sel_start),
            sel_len: time(state.sel_start + state.sel_len) - time(state.sel_start),
            playhead_at: placed(state.playhead_at),
            playhead: placed(state.playhead),
            cursor: placed(state.cursor),
            loop_start: time(state.playhead_loop_start),
            loop_len: time(state.playhead_loop_start + state.playhead_loop_len)
                - time(state.playhead_loop_start),
            total: Time::of_frame(state.total as i64, rate),
            rate,
        }
    }

    /// **It in the frames of its rate**: what a member reads and draws with.
    pub(crate) fn frames(&self) -> GroupState {
        let rate = self.rate;
        let frames = |t: Time| t.frames(rate);
        let placed = |t: Option<Time>| t.map_or(-1.0, frames);
        let span = |start: Time, len: Time| (frames(start), frames(start + len) - frames(start));
        let (sel_start, sel_len) = span(self.sel_start, self.sel_len);
        let (loop_start, loop_len) = span(self.loop_start, self.loop_len);
        GroupState {
            nav: self.nav.frames(rate),
            sel_start,
            sel_len,
            playhead_at: placed(self.playhead_at),
            playhead: placed(self.playhead),
            cursor: placed(self.cursor),
            playhead_loop_start: loop_start,
            playhead_loop_len: loop_len,
            total: self.total.frame(rate).max(0) as usize,
        }
    }

    /// **Changes it through its frames**: `edit` reads and writes the state a
    /// member sees, and the times are what it left. What the group does to
    /// its window, its selection and its lines is written once, in the
    /// frames the wire and the members speak.
    pub(crate) fn edit<R>(&mut self, edit: impl FnOnce(&mut GroupState) -> R) -> R {
        let mut frames = self.frames();
        let out = edit(&mut frames);
        *self = GroupTime::of(&frames, self.rate);
        out
    }
}

/// The chrome band of a member: everything left of the shared body, full
/// height. A lane draws its header here, a roll its keys, a heavy view its
/// value ruler -- each into the whole band, so the band's right edge (which is
/// the axis' left edge) is the one they agree on.
pub(crate) fn gutter_band(rect: Rect, indent: f32) -> Rect {
    Rect::new(rect.x, rect.y, indent.min(rect.w), rect.h)
}

/// The host-owned store of every navigation group, plus the per-widget data
/// extents the group lengths aggregate over.
#[derive(Default)]
pub struct TimelineGroups {
    pub(crate) states: HashMap<GroupKey, GroupTime>,
    /// Per-widget data extent in samples, registered by the fronts when a
    /// view's data loads; a group's timeline length is the max over members.
    pub(crate) totals: HashMap<i32, usize>,
    /// **The view whose selection was written last**, whatever wrote it -- the
    /// addressee a block operation falls back to when the pointer is over
    /// nothing (see [`Host::selection_addressee`](crate::host::Host::selection_addressee)). Last selection wins,
    /// because it is the only ordering a window has over its views.
    pub(crate) last_selected: Option<i32>,
    /// **A window asked for before its group knew its extent**, in frames:
    /// a view laid over a window defined again (what it was left as) or set
    /// by a script before the data landed. A window set against no extent
    /// is clamped to nothing, so it waits here and is the window once the
    /// first extent is registered, in place of the fit a fresh group takes.
    pub(crate) wanted: HashMap<GroupKey, View>,
    /// **What each group's view does while its transport plays**
    /// ([`Following`]), for the groups an application told to follow.
    pub(crate) follows: HashMap<GroupKey, Following>,
    /// **How many device pixels wide each group's axis was last drawn**,
    /// noted by the frame that drew it ([`note_px`](Self::note_px)): what a
    /// view that follows continuously is held to whole pixels of, so that a
    /// scroll moves the picture by whole pixels.
    pub(crate) px: std::sync::Mutex<HashMap<GroupKey, f32>>,
    /// **The groups whose axis ends where what they hold does**, against those
    /// an authoring surface navigates past it: noted wherever the groups are
    /// pruned, since it is what a group's members are that says it.
    pub(crate) ending: HashSet<GroupKey>,
    /// **How far the overview under the hand reaches** ([`Reach`]).
    pub(crate) reach: Option<Reach>,
}

/// **How far an overview reaches while a hand is on it.** The strip of an
/// axis nothing bounds is as long as its view where that goes past the
/// contents, so a hand that moves the view on it would change the strip's
/// scale and what is under the pointer with it. It holds for the window the
/// hand left the view at: a view moved any other way is shown as it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Reach {
    pub(crate) key: GroupKey,
    pub(crate) nav: View,
    pub(crate) whole: f64,
}

/// **How a group's view follows the playing cursor**: the field's three
/// modes, which an application states on a group (the `follow` key).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Follow {
    /// The view stays where it was left; the cursor walks off its edge.
    #[default]
    Off,
    /// The view turns a page when the cursor reaches its edge (or stands
    /// left of it): the cursor at the page's start, the page held still
    /// while it crosses.
    Page,
    /// The cursor stands still at the middle and the view moves under it.
    Continuous,
}

impl Follow {
    /// The mode a `follow` value names: `"off"`, `"page"` or
    /// `"continuous"`; anything else names none.
    pub fn parse(value: &serde_json::Value) -> Option<Self> {
        match value.as_str()? {
            "off" => Some(Self::Off),
            "page" => Some(Self::Page),
            "continuous" => Some(Self::Continuous),
            _ => None,
        }
    }

    /// **Where a view `len` long that starts at `start` goes** for a cursor
    /// at `head`, or `None` where it stays. Continuous holds the cursor at
    /// the middle; a page turns when the cursor reaches the view's end or
    /// stands before its start, and starts where the cursor is.
    ///
    /// `px` is how many device pixels wide the axis is drawn, when it has
    /// been: a continuous follow is held to whole pixels of it, so that two
    /// frames differ by whole pixels and a scroll moves the picture rather
    /// than drawing it again, and the cursor stands within a pixel of the
    /// middle.
    pub fn start_for(self, head: f64, start: f64, len: f64, px: Option<f32>) -> Option<f64> {
        match self {
            Self::Off => None,
            Self::Continuous => {
                let to = head - 0.5 * len;
                Some(match px {
                    Some(px) => {
                        let step = len / f64::from(px);
                        (to / step).round() * step
                    }
                    None => to,
                })
            }
            Self::Page => (head < start || head >= start + len).then_some(head),
        }
    }
}

/// **A group's follow and where it stands**: the mode, whether a hand
/// suspended it for this pass, and what the pass has done so far.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Following {
    pub(crate) mode: Follow,
    /// A hand moved the view or edited on it while the transport played:
    /// the view is the hand's until the next pass.
    pub(crate) held: bool,
    /// The transport was playing at the last tick, so a tick that finds it
    /// stopped ends the pass and one that finds it playing again starts one.
    pub(crate) rolling: bool,
    /// The follow moved the view in this pass: told once, when it ends.
    pub(crate) moved: bool,
    /// Where the cursor it follows stood at its last move in this pass: the
    /// point a zoom keeps where it is on screen while it follows.
    pub(crate) head: Option<f64>,
}

/// **The end of an axis `total` long that a ruler of `nav` holds its last
/// label against**: `total`, or none (`f64::INFINITY`) where the window reads
/// past it, since what it shows there is axis too.
pub(crate) fn axis_end(total: f64, nav: &View) -> f64 {
    if nav.start + nav.len <= total + 1.0 {
        total
    } else {
        f64::INFINITY
    }
}

impl TimelineGroups {
    /// The state of group `key`, if it exists, in the frames of its rate.
    pub fn state(&self, key: GroupKey) -> Option<GroupState> {
        self.states.get(&key).map(GroupTime::frames)
    }

    /// **Group `key`'s axis was drawn `px` device pixels wide**: the frame
    /// says so as it draws it, reading the groups and writing nothing else.
    pub(crate) fn note_px(&self, key: GroupKey, px: f32) {
        if let Ok(mut drawn) = self.px.lock() {
            drawn.insert(key, px);
        }
    }

    /// How many device pixels wide group `key`'s axis was last drawn.
    pub(crate) fn drawn_px(&self, key: GroupKey) -> Option<f32> {
        let drawn = self.px.lock().ok()?;
        drawn.get(&key).copied().filter(|px| *px >= 1.0)
    }

    /// **Where the axis of group `key` ends** for a ruler of its window
    /// ([`axis_end`]): what it holds, or nowhere on an axis navigated past it.
    pub(crate) fn end_of(&self, key: GroupKey) -> f64 {
        match self.state(key) {
            Some(state) if self.ending.contains(&key) => axis_end(state.total as f64, &state.nav),
            _ => f64::INFINITY,
        }
    }

    /// The frames a second group `key`'s members speak, if it exists.
    pub fn rate(&self, key: GroupKey) -> Option<f64> {
        self.states.get(&key).map(|s| s.rate)
    }

    /// The navigation window of group `key`, if it exists.
    pub fn nav(&self, key: GroupKey) -> Option<View> {
        self.state(key).map(|s| s.nav)
    }

    /// **How long the overview of group `key` is**: what the group holds, as
    /// far as its view reaches where that is further, and no shorter than it
    /// was as the hand on it took it.
    pub(crate) fn whole(&self, key: GroupKey) -> Option<f64> {
        let state = self.state(key)?;
        let held = self
            .reach
            .filter(|r| r.key == key && r.nav == state.nav)
            .map_or(0.0, |r| r.whole);
        Some(
            (state.total as f64)
                .max(state.nav.start + state.nav.len)
                .max(held),
        )
    }

    /// The registered data extent of widget `id` (0 when none loaded yet).
    pub fn total_of(&self, id: i32) -> usize {
        self.totals.get(&id).copied().unwrap_or(0)
    }

    /// The view whose selection was written last, if one still is.
    pub fn last_selected(&self) -> Option<i32> {
        self.last_selected
    }
}

/// One timeline widget in some window: where it lives, which group it is in,
/// and its placement (start offset in timeline samples) on that group.
#[derive(Clone, Copy)]
pub(crate) struct Member {
    pub(crate) root: i32,
    pub(crate) id: i32,
    pub(crate) key: GroupKey,
    pub(crate) offset: f64,
    /// Whether it bounds the group's axis ([`OnAxis::bounds_axis`]).
    ///
    /// [`OnAxis::bounds_axis`]: super::widget::element::OnAxis::bounds_axis
    pub(crate) bounds: bool,
}
