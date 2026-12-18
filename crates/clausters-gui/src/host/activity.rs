//! **What a window costs while it is open, and why** -- the host's record of
//! its recurring work, read by both fronts and answered on the wire
//! ([`GUI_ACTIVITY`]).
//!
//! A window does work for two kinds of reason. Something happened -- a key, a
//! `/gui_set`, a reply -- and a frame answers it once. Or something *may*
//! happen with nothing to say so -- a level on a bus, a transport's position,
//! a bound control -- and the front has to look on a period: the frame tick,
//! a query to the server, a stream it subscribes. The second kind is what a
//! settled window must not keep without a reason, so the front states its
//! reasons here ([`Reason`]), and counts what each tick did.
//!
//! Two rules keep the tick honest, and both live outside this module:
//!
//! - **A tick that found nothing moved draws nothing**: an element's
//!   [`tick`](super::widget::Element::tick) answers whether what it shows
//!   changed, and a playhead whose counter stands is a frame already on
//!   screen ([`Host::playheads_moved`](super::Host::playheads_moved)).
//! - **A transport that is stopped is told, not watched**: its moves are
//!   pushed by the server, so a playhead over it asks for the tick only while
//!   it rolls and briefly after each push ([`Host::transport_ticks`](super::Host::transport_ticks)).
//!
//! What is counted is the front's own work, by window: ticks, frames by what
//! they drew and how long they took, the queries a tick sends and the bytes a
//! download brings. A query answered for the whole page -- one `/clock_query`
//! however many canvases draw from the device clock -- is counted on every
//! window that asked for it.

use std::collections::HashMap;
use std::time::Duration;

use clausters_core::wire::osc::OscType;

/// `/gui_activity <window>` -- what window `window` costs: replies
/// [`GUI_ACTIVITY_REPLY`] with its counters since it opened and the reasons
/// it is ticking now.
pub const GUI_ACTIVITY: &str = "/gui_activity";
/// `/gui_activity.reply <window> <key> <value> ...` -- the answer to a
/// [`GUI_ACTIVITY`]. An empty reply (the window id alone) is a window the host
/// does not have.
pub const GUI_ACTIVITY_REPLY: &str = "/gui_activity.reply";

/// How many ticks a playhead over a stopped transport keeps after the server
/// said the transport moved: the position a push reports is the engine's
/// after the command, and a front reading a shared segment may read the
/// counter a block before it lands. A quarter of a second at the frame rate.
pub const SETTLE_TICKS: u32 = 8;

/// **The longest a window over an application's engine keeps the tick after
/// its application answered** ([`Settling`]), for an engine that processes
/// no block: a page whose audio is suspended. One that runs ends the settling
/// a frame after its next blocks, however late they come.
pub const SETTLE_APP: std::time::Duration = std::time::Duration::from_secs(2);

/// **A window over an application's engine settling after its application
/// answered**: what the run sent the engine -- a play, a stop, a locate -- is
/// taken at a block that starts after it, so the window keeps its playheads'
/// tick until the engine's clock has passed `after` and a frame read after
/// that has been drawn (`seen`). Measured on the wall clock, a page whose
/// thread was busy past the settling read the transport before the engine
/// took a locate and then never again: the play cursor stood where it was.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Settling {
    /// The engine's clock past which a block has taken what was sent.
    pub after: f64,
    /// A frame has read the engine past `after`: the next frame's reading
    /// is one taken after it, and the settling ends with it.
    pub seen: bool,
    /// When it ends whatever the engine did ([`SETTLE_APP`]).
    pub until: web_time::Instant,
}

/// **Why a window is ticking**: each is a source of change that sends no
/// message when it changes, so the front looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Reason {
    /// An element moves on its own -- a `canvas` shader, a progress bar with
    /// no value, a meter whose mark is still falling.
    Animated,
    /// An element reads a bus, a level or a tap: a value the server writes
    /// with nothing to say it did.
    Fed,
    /// A playhead whose counter can move: the device clock, or a transport
    /// that rolls or has just been told to move.
    Playhead,
    /// A take that is being recorded, drawn as it fills.
    Recording,
    /// A download in flight, whose replies are read on the tick.
    Fetching,
    /// A gesture timer: a tip waiting for the pointer to rest, a held press.
    Timer,
    /// A clip held against a lane's edge, scrolling the view under it.
    EdgeScroll,
    /// A control bound to the server, read back on its period.
    ReadBack,
    /// A node tree, queried again on its period.
    NodeTree,
    /// A live MIDI input port, drained on the tick.
    Midi,
}

impl Reason {
    /// The word the wire and the clients name it by.
    pub fn name(self) -> &'static str {
        match self {
            Reason::Animated => "animated",
            Reason::Fed => "fed",
            Reason::Playhead => "playhead",
            Reason::Recording => "recording",
            Reason::Fetching => "fetching",
            Reason::Timer => "timer",
            Reason::EdgeScroll => "edge_scroll",
            Reason::ReadBack => "read_back",
            Reason::NodeTree => "node_tree",
            Reason::Midi => "midi",
        }
    }
}

/// What one tick, frame or message a front counts against a window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Count {
    /// The frame tick reached the window.
    Tick,
    /// A frame drew the window's whole picture, in this long.
    Whole(Duration),
    /// A frame drew only the live layers over a kept picture.
    Live(Duration),
    /// A frame moved the kept picture with a view the host moved, and drew
    /// the strips it uncovered and the live layers, in this long.
    Scroll(Duration),
    /// A frame drew the rects of the widgets that changed over the kept
    /// picture, and the live layers, in this long.
    Parts(Duration),
    /// A frame was asked for and found nothing to draw.
    Still,
    /// A `/clock_query` the window's playheads asked for.
    ClockQuery,
    /// A `/transport_query` the window's playheads asked for.
    TransportQuery,
    /// A read-back of the window's bound controls.
    ReadBack,
    /// A node-tree query the window's views asked for.
    TreeQuery,
    /// A download step the window's views asked for, and the bytes it
    /// brought (`0` for the request).
    Fetch(usize),
    /// What a drawn frame cost, phase by phase.
    Cost(FrameCost),
}

/// **One window's counters**, since it opened, with what it ticks for now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Activity {
    pub ticks: u64,
    pub whole: u64,
    pub live: u64,
    pub still: u64,
    pub scroll: u64,
    pub parts: u64,
    pub whole_time: Duration,
    pub live_time: Duration,
    pub scroll_time: Duration,
    pub parts_time: Duration,
    pub clock_queries: u64,
    pub transport_queries: u64,
    pub read_backs: u64,
    pub tree_queries: u64,
    pub fetches: u64,
    pub fetched_bytes: u64,
    /// The drawn frames' cost by phase, summed ([`FrameCost`]).
    pub layout_time: Duration,
    pub build_time: Duration,
    pub upload_time: Duration,
    pub encode_time: Duration,
    pub present_time: Duration,
    pub uploaded_bytes: u64,
    pub placed: u64,
    /// The buses and taps the front streams for the window now (a page's
    /// subscriptions; `0` natively, where a segment is read and nothing is
    /// streamed).
    pub streamed: u64,
    /// Whether the window can be seen: a native window not covered or
    /// minimized, a canvas in the viewport of a visible tab.
    pub visible: bool,
    /// Why the window ticks now, sorted; empty for a settled window.
    pub demand: Vec<Reason>,
}

impl Activity {
    pub(crate) fn count(&mut self, what: Count) {
        match what {
            Count::Tick => self.ticks += 1,
            Count::Whole(took) => {
                self.whole += 1;
                self.whole_time += took;
            }
            Count::Live(took) => {
                self.live += 1;
                self.live_time += took;
            }
            Count::Scroll(took) => {
                self.scroll += 1;
                self.scroll_time += took;
            }
            Count::Parts(took) => {
                self.parts += 1;
                self.parts_time += took;
            }
            Count::Still => self.still += 1,
            Count::ClockQuery => self.clock_queries += 1,
            Count::TransportQuery => self.transport_queries += 1,
            Count::ReadBack => self.read_backs += 1,
            Count::TreeQuery => self.tree_queries += 1,
            Count::Fetch(bytes) => {
                self.fetches += 1;
                self.fetched_bytes += bytes as u64;
            }
            Count::Cost(cost) => {
                self.layout_time += cost.layout;
                self.build_time += cost.build;
                self.upload_time += cost.upload;
                self.encode_time += cost.encode;
                self.present_time += cost.present;
                self.uploaded_bytes += cost.uploaded;
                self.placed += cost.placed;
            }
        }
    }

    /// The reply's arguments after the window id: flat key/value pairs, the
    /// demand as one comma-separated string.
    pub(crate) fn args(&self) -> Vec<OscType> {
        let long = |v: u64| OscType::Long(v.min(i64::MAX as u64) as i64);
        let micros = |d: Duration| long(d.as_micros().min(u128::from(u64::MAX)) as u64);
        let demand = self
            .demand
            .iter()
            .map(|r| r.name())
            .collect::<Vec<_>>()
            .join(",");
        let pairs: [(&str, OscType); 26] = [
            ("ticks", long(self.ticks)),
            ("whole", long(self.whole)),
            ("live", long(self.live)),
            ("still", long(self.still)),
            ("whole_us", micros(self.whole_time)),
            ("live_us", micros(self.live_time)),
            ("scroll", long(self.scroll)),
            ("scroll_us", micros(self.scroll_time)),
            ("parts", long(self.parts)),
            ("parts_us", micros(self.parts_time)),
            ("clock_queries", long(self.clock_queries)),
            ("transport_queries", long(self.transport_queries)),
            ("read_backs", long(self.read_backs)),
            ("tree_queries", long(self.tree_queries)),
            ("fetches", long(self.fetches)),
            ("fetched_bytes", long(self.fetched_bytes)),
            ("layout_us", micros(self.layout_time)),
            ("build_us", micros(self.build_time)),
            ("upload_us", micros(self.upload_time)),
            ("encode_us", micros(self.encode_time)),
            ("present_us", micros(self.present_time)),
            ("uploaded_bytes", long(self.uploaded_bytes)),
            ("placed", long(self.placed)),
            ("streamed", long(self.streamed)),
            ("visible", OscType::Int(i32::from(self.visible))),
            ("demand", OscType::String(demand)),
        ];
        pairs
            .into_iter()
            .flat_map(|(k, v)| [OscType::String(k.into()), v])
            .collect()
    }
}

/// What the host knows of a transport from what the server pushed: whether
/// it rolls, and how many ticks remain of the settling after its last push.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TransportSeen {
    pub rolling: bool,
    pub position: i64,
    pub settling: u32,
}

/// The host's half: the counters by window, and the transports as the server
/// last described them.
#[derive(Debug, Default)]
pub(crate) struct Activities {
    pub(crate) windows: HashMap<i32, Activity>,
    pub(crate) transports: HashMap<usize, TransportSeen>,
    /// The windows over an application's engine that keep their playheads'
    /// tick ([`Host::settle_window`](crate::host::Host::settle_window)).
    pub(crate) settling: HashMap<i32, Settling>,
}

/// **What one frame cost, by phase** -- read by the front after each frame
/// and counted against the window (`/gui_activity`), so a profile says where
/// a slow window's frames go rather than only how long they took.
///
/// Timed with the same clock on both fronts (`web_time`), around work that is
/// the same code on both: the one thing that can differ is the platform under
/// `present`, which is why it is a phase of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameCost {
    /// Placing the tree: the layout pass of a whole frame.
    pub layout: std::time::Duration,
    /// Drawing the picture into meshes, past the layout -- or, for a frame of
    /// what moves, the live layers alone.
    pub build: std::time::Duration,
    /// Writing the meshes and the heavy views' textures and uniforms to the
    /// card, and, in a frame of parts or a scroll, drawing the rects drawn
    /// again into the picture.
    pub upload: std::time::Duration,
    /// Recording the render pass and submitting it.
    pub encode: std::time::Duration,
    /// Taking a drawable from the surface and presenting it.
    pub present: std::time::Duration,
    /// Bytes of vertices written to the card.
    pub uploaded: u64,
    /// Widgets laid out (a whole frame's placements; `0` for one of what
    /// moves).
    pub placed: u64,
}
