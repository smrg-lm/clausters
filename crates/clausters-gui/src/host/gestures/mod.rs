//! The shared pointer-gesture state machine -- one press -> drag -> release
//! interpreter over the widget tree for **both fronts**.
//!
//! The machine owns the in-progress [`Drag`] and turns pointer/wheel/keyboard
//! input into tree mutations (through the `interact` doors and the widget
//! model modules) plus a list of [`GestureEffect`]s for whatever only the front
//! can do: emitting `/gui_event` over its transport and requesting repaints.
//! The front supplies the per-call [`GestureCtx`] (framebuffer size, modifier
//! keys, the heavy views' lane counts -- the one datum that lives in front-side
//! GPU slots) and nothing else: every gesture is made of cursor positions, on
//! either front, so neither has anything to capture.
//!
//! The module is platform-agnostic (no winit, no web-sys): the native windowed
//! front ([`super::gui`]) and the browser front (`super::web`) both drive it,
//! so a selection, a clip drag or a BPF edit behaves identically on either
//! platform by construction.
//!
//! **Module layout.** This file is the machine's *state*: the [`Drag`] enum
//! (every gesture in flight), the [`Gestures`] struct and the small readers the
//! fronts ask it for between calls (what is being dragged, whether a menu is
//! open, whether the pointer sits in a lane's edge-scroll band).
//!
//! The **phases are one child module each**, because that is how a gesture is
//! read and changed -- a variant's press, its drag and its release are three
//! places in three matches, and having them in three files instead of one
//! thousand-line one is what keeps the three in view of each other:
//! [`press`] (the containers' plans, then the element under the cursor -- where
//! every `Drag` is opened), [`drag`] (what a held drag moves, what its release
//! delivers, and the edge-scroll frame step that continues one), and
//! [`wheel`] (the phase that opens no drag at all).
//!
//! Three more children are what the phases lean on, so the machine reads as
//! press -> drag -> release without the plumbing in between: [`effects`] is what
//! a gesture *delivers* (the one place the bound-vs-event decision is made),
//! [`nav`] is what it *reads and moves* (hit-testing, a scroll plane, a
//! timeline group's pan/zoom/selection), and [`keys`] is the keyboard half --
//! text editing and the block operations, which share nothing with the pointer
//! but the `Gestures` state they hang off.

use std::collections::HashMap;

use clausters_core::wire::osc::OscType;

use super::widget::element::ValueAxis;
use super::widget::{DrawnLine, WidgetKind};
use clausters_gui_draw::rect::Rect;

/// What a gesture asks of the front: everything the machine cannot do itself
/// because it owns no transport, no window and no GPU.
#[derive(Debug, PartialEq)]
pub enum GestureEffect {
    /// Emit `/gui_event widget_id <args...>` to the script behind window `def_id`.
    Emit {
        def_id: i32,
        widget_id: i32,
        /// The stamp this edit went out with, so the owner's acknowledgement
        /// can name it (see [`crate::host::ack`]). Rides as the **second**
        /// argument of `/gui_event`, before the tag, so one rule reads every
        /// event whatever its payload.
        seq: i32,
        args: Vec<OscType>,
    },
    /// Repaint the window rooted at this def id (a gesture on one window may
    /// touch linked views in others, so this is not always the pressed window).
    Redraw(i32),
    /// **Move the picture of the window rooted at this def id** where a view
    /// the host moved lies (the follow of the playing cursor), and draw what
    /// moves: a whole frame where the picture cannot be moved so.
    Scroll(i32),
    /// **Draw again the parts of the picture of the window rooted at this
    /// def id that the host's doors marked** ([`crate::host::damage`]), and
    /// what moves: a whole frame where they cannot be drawn so.
    Parts(i32),
    /// The keyboard focus **left this window's tree** -- Tab stepped past the
    /// last stop on the ring, or there was no ring at all.
    ///
    /// A desktop front has nothing to do about it (nothing is focused, and the
    /// next Tab enters the ring again); a page **blurs its canvas**, so the
    /// browser's own tab order carries on past the mounted GuiDef instead of
    /// trapping the reader inside it.
    FocusOut(i32),
    /// **Perform verb `verb` on window `window`**, as its own tool or key
    /// would: a pick in the dock's bar from the menu of an application
    /// whose window is another ([`crate::host::menubar::MenuShown`]).
    Perform { window: i32, verb: String },
    /// **Mark the gap among the tabs of the panel showing window `.0`**
    /// where something carried would open a tab, or take the mark away
    /// (`None`): the dock's chrome, which only a front holds.
    TabGap(Option<(i32, usize)>),
}

/// **The window event that calls the owner's work off**: the button of the
/// work-in-progress panel, or Escape while the panel is up.
pub(crate) const CALL_OFF: &str = "call_off";

/// The per-call context the front supplies: which window, its framebuffer size
/// in device pixels, the modifier keys, and what the heavy views actually have
/// on the card (which only the front's GPU slots know, so it is snapshotted
/// here).
pub struct GestureCtx {
    pub def_id: i32,
    pub fb_w: u32,
    pub fb_h: u32,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// The channel count the front found in each widget's GPU slot, by widget
    /// id -- a waveform's channels, a spectrogram's analysis lanes: what is
    /// actually on the card, which is the only half of the answer the front
    /// has. How a widget *arranges* them is the widget's
    /// ([`WidgetKind::rows`]), and a widget missing here counts as one row.
    pub slot_channels: HashMap<i32, usize>,
    /// The server's sample rate (`0.0` when this front does not know it) -- the
    /// same one the frame draws with. A gesture over a *measured* axis needs
    /// it: a frequency axis has a resolution, and the zoom is not allowed past
    /// it.
    pub sample_rate: f64,
    /// The clocks the window's playheads sweep from (all `0.0` when this front
    /// does not know them) -- the same ones the frame draws with. **One
    /// cursor** needs them: a click that lands while the transport is running
    /// re-anchors the sweep, and the anchor is a clock value.
    pub clocks: crate::host::world::HeadClocks,
    /// **The front's wall clock, in milliseconds** (`0.0` when this front has
    /// none), monotonic within a run.
    ///
    /// The one fact a double click needs and the machine cannot have: two
    /// presses are one gesture when they are close in *time* as well as in
    /// space, and there is no clock in the agnostic core -- `std::time::Instant`
    /// does not exist on wasm, which is the same seam that made the browser's
    /// frame tick a `setInterval`. So the front reads its own (`Instant` here,
    /// `Date.now` in a page) and the **rule** -- how close is close -- stays
    /// here, where there is one of it.
    pub now_ms: f64,
    /// Whether this call comes from a **finger** rather than a pointer. A
    /// press held still is then the request for a context menu -- the touch
    /// spelling of the secondary button, which a finger does not have.
    pub touch: bool,
}

impl GestureCtx {
    /// A bare context (no modifiers, no lane info) -- enough for the control
    /// widgets and for tests.
    pub fn new(def_id: i32, fb_w: u32, fb_h: u32) -> Self {
        Self {
            def_id,
            fb_w,
            fb_h,
            shift: false,
            ctrl: false,
            alt: false,
            slot_channels: HashMap::new(),
            sample_rate: 0.0,
            clocks: crate::host::world::HeadClocks::default(),
            now_ms: 0.0,
            touch: false,
        }
    }

    /// The lane count a widget stacks on screen -- the divisor for
    /// lane-relative y gestures. The two halves of one answer: what the front
    /// uploaded, and what the widget makes of it.
    fn rows(&self, id: i32, kind: &WidgetKind) -> usize {
        kind.rows(self.slot_channels.get(&id).copied().unwrap_or(1))
    }
}

/// An in-progress pointer drag, by what it is driving.
///
/// A drag is either a **container's navigation plan** -- panning, selecting,
/// scrolling a coordinate system, which is a property of that system and not of
/// anything drawn in it -- or [`Drag::Element`], which carries no geometry at
/// all: what the drag *means* lives in the element, where its state belongs,
/// and what the machine keeps is the sequence.
// A window's machine holds one drag at a time (`Gestures::drag`), never a
// collection of them, so the size of its largest variant costs one window a
// few hundred bytes; boxing it would add an allocation to every drag.
#[allow(clippy::large_enum_variant)]
#[derive(Clone)]
enum Drag {
    /// An element is holding the press. The machine remembers only what it
    /// alone can answer for: **where** it is ([`element::At`] -- which widget or
    /// which body of which container, the placement the press was measured
    /// against, the axis it was placed on) -- plus whether it asked for the axis
    /// under it to keep scrolling while the cursor is held past an edge, which
    /// is the group's to pan and not the element's
    /// ([`Take::edge_scroll`](super::widget::element::Take::edge_scroll)):
    /// `edge` is then where the press is still a click ([`Edge`]).
    Element { at: element::At, edge: Option<Edge> },
    /// **A press on a name typed in place** ([`in_place`]): a drag selects
    /// in it.
    InPlace,
    /// **A marker, a change or a span's edge carried along its ruler**
    /// ([`nav::Grip`]): the ruler widget, the strip its lanes are drawn in, the
    /// window on the axis at the press, where the press was, how far along the
    /// axis from what it holds, which it keeps, and whether the hand has gone
    /// past the hit slop yet (short of it, the press is a click).
    Grip {
        id: i32,
        grip: nav::Grip,
        strip: Rect,
        nav: (f64, f64),
        origin_x: f64,
        off: f64,
        moved: bool,
    },
    /// **Something carried from one element to another** ([`carry`]): what
    /// it is, and the element that takes it where the pointer is now.
    Carry {
        carry: super::widget::element::Carry,
        over: Option<carry::Over>,
        /// Brought in from outside the host's windows ([`Gestures::carry_in`]):
        /// the platform draws what follows the pointer, and no button is
        /// held.
        outside: bool,
    },
    /// **Selecting the text of a hover card**: the card is `owner`'s note,
    /// and the selection is the host's ([`card`]).
    Card {
        owner: i32,
        /// Its scroll bar's thumb, when the press took that.
        thumb: Option<crate::host::graphics::controls::ThumbGrip>,
        /// The code block of its documentation whose bar the press took,
        /// with `thumb` that bar's.
        pan: Option<usize>,
    },
    /// **The marquee**: the objects a rectangle covers -- a patcher's boxes, a
    /// multitrack's clips -- and nothing else.
    ///
    /// It writes no span and leaves no picture: the rectangle is the gesture's
    /// own, drawn while the hand holds it and gone when it lets go, and what
    /// stays is what is selected. [`Drag::Select`] is the **other** selection,
    /// a stretch of the axis that outlives the gesture because the span is the
    /// thing selected; the two are not one gesture with two pictures.
    ///
    /// One drag for all of them, because sweeping a rectangle is one gesture:
    /// `at` is the element to ask what fell inside -- a patcher, which claimed
    /// the press because only it knows where its paper ends; a multitrack,
    /// whose clips are its own; a roll, whose notes are.
    Marquee {
        at: Option<element::At>,
        origin: (f64, f64),
        cursor: (f64, f64),
    },
    /// Panning a timeline view's (waveform/spectrogram) window from a snapshot
    /// (Shift+drag).
    Pan {
        id: i32,
        origin_x: f64,
        start: f64,
        /// The axis' body, kept whole rather than as its width alone: the pan
        /// maps the cursor through it, and it is the same box the press was
        /// measured against.
        body: Rect,
    },
    /// Sweeping a selection on a timeline container: `anchor` is the sample
    /// under the press, and the selection spans from it to the cursor's sample.
    /// An element that sweeps a *rectangle* over that span -- a roll picking the
    /// notes inside it -- takes the press itself and asks for the selection, so
    /// this stays the container's own sweep.
    ///
    /// `value` is that sweep's **second axis**, present where the view under
    /// the press measures one: the axis as it stood at the press, and the value
    /// the press was at. Snapshotted rather than re-read -- unlike the time
    /// window, which a linked view can scroll under a held drag -- because the
    /// vertical window only moves by a gesture of its own, and a sweep measured
    /// against two different windows would report a range the hand never drew.
    Select {
        id: i32,
        body: Rect,
        nav_start: f64,
        nav_len: f64,
        anchor: f64,
        /// Where the press landed, in window pixels -- what tells a sweep from a
        /// **click that trembled**. A hand releasing a button moves it a pixel
        /// or two, and without this that reads as a selection two samples wide:
        /// harmless for a copy and audible the moment it is also a loop.
        origin_x: f64,
        /// Where the press landed vertically, for the **other** axis of the
        /// rectangle: the lanes a sweep down a multitrack stack crosses. Kept
        /// beside `origin_x` rather than inside `value`, because a stack of
        /// lanes is not a measured value -- it is the second axis a lane has,
        /// and the one a roll spells in semitones.
        origin_y: f64,
        value: Option<(ValueAxis, f64)>,
        /// The **element** under the sweep, when the view holds one: a roll's
        /// notes are asked what the rectangle caught, exactly as a plane's
        /// boxes are. `None` for a view with nothing of its own inside it (a
        /// lane, whose contents are the clips the machine places).
        element: Option<element::At>,
        /// The element under a **range**, which selects nothing in it and is
        /// asked only which band of its own second axis the range covers
        /// ([`element::range_band`]): a multitrack's rows.
        banded: Option<element::At>,
    },
    /// Dragging one **sample** of a navigable trace vertically -- the smallest
    /// destructive edit, and the one that proves the whole route.
    ///
    /// The axis is snapshotted at the press, unlike a selection's: a sample is
    /// a fixed position in the contents, so a view scrolling under the drag
    /// must not move which sample the hand is holding. Only the *value*
    /// follows the pointer.
    Sample {
        id: i32,
        axis: ValueAxis,
        channel: usize,
        frame: usize,
        previous: f32,
    },
    /// Drawing a shape over the two axes of view `id`, a lasso's or a brush's.
    /// The line itself is the view's, where the drawing finds it.
    Shape {
        id: i32,
        axis: ValueAxis,
        body: Rect,
        nav_start: f64,
        nav_len: f64,
        row: usize,
        /// Where the press landed, in window pixels.
        from: (f64, f64),
        trail: DrawnLine,
    },
    /// Drawing over the contents: a stroke that writes every sample it passes.
    ///
    /// The run itself lives in the element's pending, where the drawing can
    /// find it; what is held here is where the last motion event left the
    /// pointer, so the samples *between* two events are filled rather than
    /// skipped -- a fast stroke leaves no holes.
    Draw {
        id: i32,
        axis: ValueAxis,
        body: Rect,
        nav_start: f64,
        nav_len: f64,
        channel: usize,
        last_frame: usize,
        last_value: f32,
    },
    /// Panning a timeline view's **vertical** display window from a drag on
    /// its y-ruler strip: `y_start` is the window snapshot at the press,
    /// `row_h` the channel row's height in device pixels (absolute panning, so a
    /// clamped edge never drifts). Let go where it was pressed it is a click
    /// on `channel`'s ruler, which chooses the channel an edit acts on.
    PanY {
        id: i32,
        origin_y: f64,
        y_start: f64,
        row_h: f64,
        channel: Option<usize>,
    },
    /// Panning a spectrum's **frequency** window from a drag anywhere on its
    /// axis: `x_start` is the window snapshot at the press, `body_w` the pixels
    /// one window's worth spans. Absolute from the snapshot, exactly like
    /// [`Drag::PanY`], and per-element for the same reason -- a frequency axis
    /// is in no navigation group.
    PanX {
        id: i32,
        origin_x: f64,
        x_start: f64,
        body_w: f64,
    },
    /// Panning a `scroll` workspace from a press on its empty area: the view
    /// follows the cursor absolutely from the press snapshot (`x0`/`y0`), so a
    /// clamped edge never drifts. `area` is the container's laid-out rect at
    /// press time (the clamp geometry).
    ScrollPan {
        id: i32,
        area: Rect,
        origin_x: f64,
        origin_y: f64,
        x0: f64,
        y0: f64,
    },
    /// Moving a divider of a split strip: the two children beside it trade
    /// room, absolutely from the press ([`chrome`]).
    Split(chrome::Split),
    /// Dragging a plane's scroll bar: the view follows the thumb, absolutely
    /// from the press ([`chrome`]).
    Bar(chrome::BarDrag),
    /// **An overview's window held**, by its middle or by an edge.
    Overview(chrome::OverviewDrag),
    /// **A press on a dock's chrome** inside the window (a divider, a
    /// panel's grip or tab), which that dock's own hand holds until the
    /// release ([`dock`]).
    Dock(i32),
    /// **Dragging a list's scroll bar**: list `level` of the open stack, or
    /// the list element `own` shows of its own accord (a code editor's
    /// completions), with its thumb in hand.
    ListBar {
        level: usize,
        own: Option<i32>,
        grip: crate::host::graphics::controls::ThumbGrip,
    },
}

/// **Where a press landed on a time axis**, kept until the button comes up.
///
/// A press is not yet a gesture: the same movement is a click or a sweep
/// depending on what happens next, so what a click *means* is decided at the
/// release. And a click means one thing on every view -- the cursor goes there --
/// which is why this is the machine's and not an arm's: the press may have been
/// taken by a clip, a note, a marquee or nothing at all, and the answer is the
/// same in all four cases. **The content does not move the cursor and does not
/// define it**; the axis under the pointer is what names the time.
#[derive(Debug, Clone, Copy)]
struct Click {
    /// The container whose axis the press was measured against -- the navigation
    /// group's member, which is what a locate addresses.
    id: i32,
    /// That axis' body, so the release reads the same pixels the press did.
    body: Rect,
    /// The **ruler strip the press was on**, or `None` anywhere else -- the
    /// slack of a stack, a grid nothing is drawn on. Both place the mark; only
    /// the strip carries markers, and the release asks it which one was under
    /// the pointer, since a click on a marker is that marker's moment rather
    /// than the pixel's. It is derived at the press because a gesture may have
    /// travelled off the strip it began on.
    ruler: Option<Rect>,
    /// Where the press landed, in window pixels -- what tells a click from a
    /// gesture, against the same hit slop every other sweep uses.
    origin_x: f64,
}

/// One window's gesture state: the in-progress drag, if any, and where the press
/// under it landed on the axis. The front holds one per window (the browser's
/// single canvas holds one).
/// How close in time two presses must be to be one double click, in
/// milliseconds -- the platform-neutral value, since the machine has no system
/// preference to read and both fronts must answer the same way.
const DOUBLE_MS: f64 = 400.0;

/// ...and how close in space, in window pixels. A hand that pressed twice
/// meant one place; a hand that pressed and then pressed somewhere else meant
/// two things, however fast it was.
const DOUBLE_PX: f64 = 6.0;

#[derive(Default)]
pub struct Gestures {
    drag: Option<Drag>,
    click: Option<Click>,
    /// The element under a **range** sweep's press
    /// ([`GestureStep::Range`](crate::host::widget::GestureStep::Range)), to be
    /// handed the press as a click if the hand never moves.
    range_click: Option<element::At>,
    /// Where and when the last press landed, and what number it was -- the whole
    /// of what a double click is made of. See [`GestureCtx::now_ms`] for why
    /// the clock comes from the front.
    repeat: Option<(f64, f64, f64, u32)>,
    /// A tip waiting for the pointer to have rested ([`hover`]).
    rest: Option<hover::Rest>,
    /// When a tip last went for the pointer leaving it: another shows at
    /// once for a while after ([`hover`]).
    tip_gone: Option<f64>,
    /// The element the pointer rests on, for one told where it rests
    /// ([`hover`]).
    rest_on: Option<hover::RestOn>,
    /// A press held still, waiting to become a context request ([`hover`]).
    hold: Option<hover::Hold>,
    /// **The control a wheel or a key is moving**, and when its gesture is
    /// over if it is not moved again ([`hover`]).
    still: Option<(i32, f64)>,
    /// **The arrows walking the position cursor**, or an edge of the
    /// selection ([`walk`]).
    walk: Option<walk::Walk>,
    /// The plane the wheel is scrolling, until it is still ([`wheel`]).
    scrolling: Option<wheel::Scrolling>,
    /// The Ctrl+wheel gathered towards the next step of the text's size
    /// ([`wheel`]), in notches.
    sizing: f64,
    /// Where the pointer last stood over an open list, and since when it
    /// has been on its way to an open submenu across other rows
    /// ([`popup::aiming`](crate::host::popup::aiming)).
    menu_path: (Option<(f64, f64)>, Option<f64>),
    /// The pointer's shape this window asks for ([`Gestures::pointer`]).
    pointer: crate::host::pointer::Pointer,
    /// **Where a carry is aimed** when the pointer is over another window
    /// than the one holding the press -- another pane of the dock: that
    /// window's context and the point in its pixels, told by the front
    /// before the step ([`Gestures::aim`]).
    aim: Option<(GestureCtx, (f64, f64))>,
    /// **The gap among a panel's tabs a carry is over**, told by the front
    /// with each step of it ([`Gestures::aim_tab`]): the window aimed at is
    /// the one that panel shows.
    tab: Option<usize>,
}

impl Gestures {
    /// **Which press in a run this one is**: `1` for a press on its own, `2`
    /// for the second of a double click, and on up while a hand keeps pressing
    /// in the same place.
    ///
    /// Counted here rather than in either front because it is a rule and not a
    /// platform fact: winit reports no click count at all, a browser reports
    /// one of its own, and two fronts answering differently is exactly the
    /// divergence the shared machine exists to prevent. A front that hands over
    /// no clock (`now_ms` of zero) sees every press as a single one, which is
    /// what a front with no clock can honestly say.
    fn count_press(&mut self, ctx: &GestureCtx, cx: f64, cy: f64) -> u32 {
        let count = match self.repeat {
            Some((x, y, at, n))
                if ctx.now_ms > 0.0
                    && ctx.now_ms - at <= DOUBLE_MS
                    && (cx - x).abs() <= DOUBLE_PX
                    && (cy - y).abs() <= DOUBLE_PX =>
            {
                n + 1
            }
            _ => 1,
        };
        self.repeat = Some((cx, cy, ctx.now_ms, count));
        count
    }

    /// What [`count_press`](Self::count_press) last answered -- how the press
    /// hands the number to whichever element ends up taking it, without
    /// threading it through every step on the way.
    fn clicks(&self) -> u32 {
        self.repeat.map_or(1, |(.., n)| n)
    }
    /// Whether a drag is in progress (the front routes cursor motion here).
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// What this drag is holding, in the terms the frame draws affordances by
    /// ([`crate::host::frame::Grab`]) -- the rectangle a marquee is sweeping, or
    /// that something else has the pointer.
    pub(crate) fn grab(&self) -> crate::host::frame::Grab {
        use crate::host::frame::Grab;
        match &self.drag {
            None => Grab::None,
            // The rectangle a hand is sweeping over a plane, so the frame can
            // draw it: the machine holds it, and the element it belongs to
            // draws no marquee of its own any more.
            Some(Drag::Marquee { at, origin, cursor }) => Grab::Marquee(
                at.map(|at| at.id).unwrap_or(-1),
                Rect::spanning(*origin, *cursor),
            ),
            Some(_) => Grab::Other,
        }
    }

    /// Whether a drag is currently held against an edge of the view it is on,
    /// so the front must keep ticking ([`Self::tick`]) even though the pointer
    /// is standing still -- a held cursor produces no events, and the view has
    /// to keep moving under it.
    pub fn edge_scrolling(&self, cursor: (f64, f64)) -> bool {
        self.edge_direction(cursor) != (0.0, 0.0)
    }

    /// Which way the drag at `(cx, cy)` pulls the view, across and down: `-1`
    /// past the left edge or the top, `+1` past the right or the foot, `0`
    /// clear of both margins (or with no scrolling drag in flight; down, with
    /// one that stays in its row).
    fn edge_direction(&self, (cx, cy): (f64, f64)) -> (f64, f64) {
        let Some(Drag::Element {
            at,
            edge: Some(edge),
        }) = self.drag
        else {
            return (0.0, 0.0);
        };
        let left = f64::from(at.rect.x + at.indent);
        let width = f64::from((at.rect.w - at.indent).max(0.0));
        let (top, height) = (f64::from(at.rect.y), f64::from(at.rect.h));
        let down = edge.rows.map(|still| pulled(cy, (top, height), still));
        (pulled(cx, (left, width), edge.time), down.unwrap_or(0.0))
    }
}

/// **Which way a cursor at `at` pulls a view that starts at `start` and is
/// `len` long.** The margin reaches *outside* the view too, so a cursor pinned
/// at the window's own edge keeps scrolling. **The hand has to have carried
/// the press that way**, out of `still`: what is pressed inside a margin is
/// clicked, held or drawn inward with the view standing still.
fn pulled(at: f64, (start, len): (f64, f64), still: [f64; 2]) -> f64 {
    let [from, to] = still;
    if len <= 2.0 * EDGE_MARGIN {
        0.0
    } else if at < from && at < start + EDGE_MARGIN {
        -1.0
    } else if at > to && at > start + len - EDGE_MARGIN {
        1.0
    } else {
        0.0
    }
}

/// **The stretch of window pixels around a press that is still a click**,
/// `[from, to]`: only a hand that carried the press outward holds it against
/// an edge.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Edge {
    /// Across, for the axis the drag scrolls.
    time: [f64; 2],
    /// Down, for a drag that scrolls the rows too
    /// ([`Take::edge_rows`](super::widget::element::Take::edge_rows)).
    rows: Option<[f64; 2]>,
}

mod card;
mod carry;
mod chrome;
mod dock;
mod drag;
mod effects;
mod element;
mod focus;
mod hover;
mod in_place;
mod keys;
mod nav;
mod pointer;
mod popups;

pub use chrome::{COLLAPSED, SPLIT};
pub use keys::ClipVerb;
pub use popups::{MENU, header_command};
pub use wheel::{Lines, Wheel, WheelDelta};
mod press;
mod ruler_menu;
mod under;
mod walk;
mod wheel;

use nav::*;

pub(crate) use effects::{emit_view, view_args};
pub(crate) use keys::sole_take;
pub(crate) use nav::show_placed;

/// **The props that read a parameter a tick moved, told**: what a front does
/// once its windows have read their buses.
pub(crate) fn told_readers(host: &mut super::Host) -> Vec<GestureEffect> {
    let mut effects = Vec::new();
    host.spread(&mut effects);
    let mut out = Vec::new();
    effects::redraws(&mut out, effects);
    out
}

/// **Delivers what an element reported outside the machine** -- a note a
/// keyboard played into a roll, which no pointer or key produced -- by the one
/// rule the machine itself follows ([`effects`]): a **bound** widget forwards
/// the payload without its tag straight to the audio server, an unbound one
/// emits the whole tagged list to the script, stamped and said in the window
/// like any other edit.
#[cfg(feature = "midi")]
pub(crate) fn report(
    host: &mut super::Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    widget_id: i32,
    args: Vec<OscType>,
) {
    effects::deliver_args(host, out, def_id, widget_id, args);
}

#[cfg(test)]
mod command_tests;
#[cfg(test)]
mod dock_tests;
#[cfg(test)]
mod panel_tests;
#[cfg(test)]
mod popup_tests;
#[cfg(test)]
mod tests;
