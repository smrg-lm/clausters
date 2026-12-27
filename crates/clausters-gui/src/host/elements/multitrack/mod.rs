//! The `multitrack` widget: one element that owns a stack of tracks and the
//! clips on them.
//!
//! It is the `pianoroll`'s shape applied to a multitrack. A roll is one widget
//! holding its notes; this is one widget holding its tracks and clips, drawing
//! its own headers, its own stack and its own boxes on the shared time axis.
//! What that replaces is a *tree* of `Track` widgets under whatever generic
//! container a script picked -- a shape with nobody in it that owned the multitrack,
//! so a gesture had nowhere to report *the multitrack* and reported what the hand
//! did to whichever widget it touched. `crates/clausters-gui/PLAN.md`, "The multitrack
//! editor reuses the widget set that grew past it", carries the whole argument.
//!
//! **The tracks and the clips are props**, flat like a roll's `notes`: a client
//! describes the multitrack and never composes a tree of it, never registers a
//! handler per box, and never learns a widget id. Identity is the client's own
//! name, so what comes back names what the script already knows.
//!
//! **It places, and never edits what a clip holds.** A clip's contents draw
//! read-only here -- this widget owns *where* things are, not what is inside
//! them. The multitrack edits non-destructively, so nothing a hand does here
//! reaches the samples or the notes a box reads; editing those is another
//! application's, opened on its own.

use clausters_core::wire::osc::OscType;
use clausters_document::multitrack::recording::Monitor;
use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value};

use clausters_apps::track_headers as headers;
use clausters_core::analysis::measure::{CLIP_CEILING, ClipLatch};

use crate::host::elements::notes::Notes;
use crate::host::elements::signal::{Presentation, SignalElement};
use crate::host::graphics::meters::{self, ChannelRead};
use crate::host::graphics::multitrack as stack;
use crate::host::graphics::track;
use crate::host::held::{self, Hold};
use crate::host::pointer::Pointer;
use crate::host::structures::boxes::{self, Bounds, Contents, Part, Placement, Placements};
use crate::host::structures::clips::{self as model, Clip, LaneRow, TrackRow};
use crate::host::widget::element::{
    Carry, Claim, ControlPart, Ctx, Element, Events, Input, KeyInput, Live, Loaded, Metered, Needs,
    OnAxis, Read, Samples, Scrolls, SlotFill, SlotFrame, SlotKey, SlotKind, Slotted, StackSeen,
    Swept, Take, TimeSpace, Verb,
};
use crate::host::widget::in_place::InPlaceField;
use crate::host::widget::parse::{self, label, number, number_f64, truthy};
use crate::host::widget::size::Natural;
use crate::host::widget::{EditorProps, GestureMap, Rate, RulerY, SourceWindow};
use crate::viewport::View;
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::font;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;

// **One application, five questions.** The file was 4650 lines holding a model,
// its props, its picture, its hit-testing, its gestures, its verbs and its
// tests -- every one of them there for a reason, and none of them findable.
// Split the way `interact` and `gestures` were split: by the question a reader
// arrives with, since that is what a reader has one of at a time. `mod.rs` is
// the type, what it holds and the table of what it answers; the bodies live
// with their question.
mod context;
mod draw;
#[cfg(test)]
pub(crate) use draw::box_walks;
mod drop;
mod growing;
mod hand;
mod naming;
mod nest;
mod props;
mod rows;
mod summary;
mod verbs;
mod views;

// The children share one type and see each other's helpers: what one question
// needs of another's answer is named rather than re-derived.
use hand::{Carrying, Comping, Fading, Grab, Sizes, Sizing};
use views::{BoxView, take_frames};

/// **One way a track reaches a folder's sum**, by name: its output, or a send
/// at its level, read before the track's fader or after it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Reaching {
    pub(super) track: String,
    pub(super) folder: String,
    pub(super) level: f32,
    pub(super) after_fader: bool,
}

/// **What a box's notes are drawn from**: where it is, in what ink, theme and
/// sizes, whether it is muted, the axis they are read on, the fades that grey
/// them, the contents and the text's generation. A box whose key is the one
/// it was drawn under is copied, cut to the clip it is asked under
/// (`KeptParts`).
#[derive(PartialEq)]
pub(super) struct BoxKey {
    pub(super) rect: Rect,
    pub(super) area: Rect,
    pub(super) indent: f32,
    pub(super) ink: clausters_gui_draw::paint::Ink,
    pub(super) theme: clausters_gui_draw::theme::Theme,
    pub(super) metrics: clausters_gui_draw::metrics::Metrics,
    /// Muted, which draws it greyed.
    pub(super) muted: bool,
    pub(super) fades: Option<(track::FadeEdge, track::FadeEdge)>,
    pub(super) space: TimeSpace,
    pub(super) contents: u64,
    pub(super) text: u64,
}

pub(crate) use props::build;
use props::{TrackMeter, curve_bodies, json_arg, take_body};

#[cfg(test)]
mod tests;

/// The gap between tracks, in logical pixels, when the props name none.
const GAP: f32 = 4.0;

/// A track's thickness when nothing says otherwise.
const LANE_H: f32 = 96.0;

/// **How far a drag reaches for a neighbour's edge**, in device pixels.
///
/// The same order as the grab margin a box's own edges have
/// ([`boxes::EDGE_PX`]) and for the same reason: it is what a hand's aim is
/// worth on screen. Wider and a box could not be placed near another without
/// being pulled onto it; narrower and two boxes could not be made to meet
/// without zooming to the sample.
const SNAP_PX: f32 = 8.0;

/// **How short and how tall a row may be pulled**, in logical pixels. The floor
/// is a band that still holds a header's two rows; the ceiling is there so a
/// slip of the hand cannot leave a stack nobody can scroll back out of.
const MIN_LANE_H: f32 = 40.0;
const MAX_LANE_H: f32 = 8.0 * LANE_H;

/// A take lane's row's thickness when nothing says otherwise -- half a
/// track's, since what it is read for is which take is where.
const TAKE_H: f32 = 48.0;

/// An automation row's thickness when nothing says otherwise -- shorter than a
/// track, because what it draws is one line and not a stack of boxes.
const CURVE_H: f32 = 40.0;

/// **How short an automation row may be pulled.** Lower than a track's floor,
/// which has to hold a header's two rows: a curve row draws one line and a
/// label, and what it must not become is a row nobody can put a point on.
const MIN_CURVE_H: f32 = 16.0;
/// The narrowest a hand makes the headers: a track's number and a few letters
/// of its name.
const MIN_HEADER_W: f32 = 48.0;
/// And the widest.
const MAX_HEADER_W: f32 = 600.0;

/// How far one wheel notch moves the stack, in logical pixels. A fraction of a
/// row rather than a row: a stack scrolls under the hand, and a wheel that
/// jumped a whole track would make a tall one unreachable in the middle.
const WHEEL_ROWS: f32 = 48.0;

/// The narrowest a clip's box is drawn at, so one nobody can see never becomes
/// one nobody can grab.
const MIN_CLIP_W: f32 = 3.0;

/// The stack of tracks and the clips on them.
#[derive(Debug, Clone)]
pub struct Multitrack {
    /// The tracks, top to bottom.
    pub(crate) tracks: Vec<TrackRow>,
    /// The widest any clip's picture was last drawn, in physical pixels: the
    /// width the takes' summaries are asked for
    /// ([`Element::drawn_width`]).
    pub(crate) drawn_px: std::cell::Cell<f32>,
    /// How tall the stack was last drawn, in logical pixels: what of it is
    /// seen, which a track brought into view is measured against.
    pub(super) drawn_h: std::cell::Cell<f32>,
    /// How much of that a panel shown over the tracks covers at its foot.
    pub(super) covered: std::cell::Cell<f32>,
    /// The tracks the owner last asked to be brought into view (`reveal`).
    pub(super) revealed: Vec<String>,
    /// **The height it was last drawn in, and the scale**: what fitting its
    /// rows to the window reads ([`Element::fit_rows`]).
    pub(super) seen: std::cell::Cell<(f32, f32)>,
    /// The clips, each naming the track it is on.
    pub(crate) clips: Vec<Clip>,
    /// **The track automations**: each a row of its own under the track it
    /// names, as long as the timeline is. A track's gain does not begin and
    /// end with a box, so it is not drawn inside one.
    pub(crate) curves: Vec<model::Curve>,
    /// **The clip envelopes**: each a layer drawn inside the box it names, over
    /// whatever that box draws and lasting exactly as long as it does.
    ///
    /// The same type as a track's automation and the same element draws it --
    /// what differs is where it hangs, which is the whole of the distinction.
    pub(crate) layers: Vec<model::Curve>,
    /// **The break-point element per curve, by name** -- rows and layers alike,
    /// each the `curve` element in its body form.
    ///
    /// A curve is the one content here a hand may *edit*, so unlike a take or a
    /// roll its element is asked for presses as well as for pixels: the light
    /// views are editable layers over a read-only base, which is what a box
    /// being a window onto a picture leaves room for.
    bodies: HashMap<String, crate::host::elements::curve::Curve>,
    /// **Which layer the hand is on**, by curve name; `None` is the placement --
    /// the boxes themselves.
    ///
    /// One layer is active at a time and it is the only one that acts or offers
    /// an affordance. Here a layer has a name, so it is named: the `points:1`
    /// ordinal is what a container whose layers are anonymous falls back to.
    layer: Option<String>,
    /// **How tall each track is drawn**, by track name -- the vertical zoom a
    /// hand set by pulling a header's bottom edge.
    ///
    /// Screen state, like the scroll and the box selection: nothing on the wire
    /// sets or reports it, so it is kept here and laid over whatever a `tracks`
    /// payload says. A client that redraws its multitrack says `height` on every row
    /// because the wire has always carried one, and a reader who zoomed a track
    /// in must not lose it to the next fader move.
    zoom: HashMap<String, f32>,
    /// **How tall each automation row is drawn**, by curve name -- the same
    /// screen state [`Multitrack::zoom`] is, for the other kind of row.
    ///
    /// A table of its own rather than one keyed by "whatever the row is called"
    /// because the two names come out of one id space: a track is named by its
    /// track's id and a curve by its automation's, and nothing stops a multitrack
    /// from having both. One table would make zooming a row silently resize an
    /// unrelated one, which is the kind of defect nobody finds by reading.
    curve_zoom: HashMap<String, f32>,
    /// **How wide the headers are**, in logical pixels, where a hand dragged
    /// their edge or a window opened as it was left (the `header_w` prop); `None` is as wide as what they carry.
    header_px: Option<f32>,
    /// **The controls the headers show** (the `header_controls` prop), by
    /// their names ([`headers::CONTROLS`]); `None` is all.
    controls: Option<Vec<String>>,
    /// **The heights the last payload stated**, by track name -- read before
    /// a zoom is laid over them, and what a reset of the heights goes back to.
    stated: HashMap<String, f32>,
    /// The same for the automation rows, by curve name.
    curve_stated: HashMap<String, f32>,
    /// **Where each metered track's level is read from**, by track name.
    ///
    /// A meter is a *bus*, not a value: the host reads it every frame, straight
    /// out of the shared segment, so a level that moves every block costs no
    /// message at all. What the client says is where to look -- which is the
    /// only half of it a client could know, since it is the client that
    /// allocated the buses and put the meters on the track.
    ///
    /// Empty is the ordinary state: a multitrack nobody is playing has no meters,
    /// and a header with nothing to read draws no strip.
    meters: HashMap<String, TrackMeter>,
    /// **The clip lamps of the tracks' meters**, by track, one per channel:
    /// advanced by the tick, and lit until a hand puts them out or a pass
    /// begins, as a `meter`'s are.
    lamps: HashMap<String, Vec<ClipLatch>>,
    /// The height each meter's columns and marks stood at, at the last tick.
    metered: Vec<[u16; 2]>,
    /// **Which boxes wrap**, by name -- the `loops` prop, a name set exactly as
    /// `hidden` is.
    ///
    /// Not a field of the `clips` septuple, because nothing here changes it: a
    /// box loops because the *multitrack* says so, and a report that carried the
    /// flag would be reporting a fact this widget cannot edit. What it decides
    /// here is what an edge drag may do and how the samples are drawn under a
    /// box longer than they are.
    loops: Vec<String>,
    /// **What does not sound**, tracks and boxes by name -- the `silent`
    /// prop, the owner's rule (a mute, a solo elsewhere, a muted folder or
    /// VCA over a track, a box muted). A group's sum leaves it out and a
    /// folder's minimap greys it ([`summary`]).
    pub(super) silent: HashSet<String>,
    /// **The boxes a lock holds**, by name -- the `locked` prop: each is
    /// marked with a padlock where its name is.
    pub(super) locked: HashSet<String>,
    /// **Which tracks are frozen**, by name -- the `frozen` prop, a name set
    /// as `loops` is. Given at all, a track's menu offers **Freeze** where
    /// it or a track its group holds is not frozen and plays something, and
    /// **Unfreeze** where one is frozen; not given, neither. A pick reports
    /// `"freeze" <track>` or `"unfreeze" <track>`, and a frozen one has its
    /// mark before its name in its header, since freezing is the
    /// owner's render and not a fact this widget can state.
    pub(super) frozen: Option<Vec<String>>,
    /// **The tracks never recorded onto**, by name -- the `record_safe` prop, a
    /// name set as `loops` is: each is marked with a padlock before its name.
    pub(super) record_safe: Vec<String>,
    /// **The curves armed**, by name -- the `curves_armed` prop: a hand on what
    /// one moves writes into it. Not given, no curve's row offers the switch.
    pub(super) curves_armed: Option<Vec<String>>,
    /// **The tracks some automation of which is heard**, by name -- the
    /// `automating` prop: the border of their `A`, shown or not.
    pub(super) automating: Vec<String>,
    /// **The chains of effects** of the tracks and the boxes that have any, by
    /// name, and whether some effect of each is heard -- the `effects` prop.
    /// Not given, no header offers their switch.
    pub(super) effects: Option<HashMap<String, bool>>,
    /// **A track's name being typed over its header** ([`naming`]): the
    /// window's, until it is given or given up.
    naming: Option<naming::Naming>,
    /// **Which tracks play no regions**, by name -- the `boxless` prop, a
    /// name set as `loops` is: a bus track, a folder, a VCA. A box does not
    /// land on their rows: a drag stops short of them and a carry over one
    /// marks nothing, as the document refuses a box placed there.
    pub(super) boxless: Vec<String>,
    /// **Which folder holds each track**, both by name -- the `folders` prop,
    /// the document's containment. A folder is a track some other names here.
    pub(super) folders: HashMap<String, String>,
    /// **Every folder, with whether it sums**, by name -- the `folder_sums`
    /// prop, flat `folder 1|0` pairs, an empty folder among them. A folder
    /// that does not sum has no strip: its header draws no dials, no meter
    /// and no automation toggle, only its mute, its solo and its fold.
    pub(super) folder_sums: HashMap<String, bool>,
    /// **What reaches each folder's sum**, the `reaching` prop; what the folder
    /// holds where the owner states none.
    pub(super) reaching: Option<Vec<Reaching>>,
    /// **The folders whose row is the sum of what they hold**, by name -- the
    /// `summed` prop, the window's state as `folded` is: any other folder's
    /// row is its minimap. Not given, a folder shows its sum where it sums.
    pub(super) summed: Option<Vec<String>>,
    /// **The sums that are measured** -- the `sums` prop, flat `folder source
    /// frames` triples: each a box over its row, from the start, drawing the
    /// source `lists` names, in place of the peaks added from the boxes. No
    /// hand holds one.
    pub(super) sums: Vec<Clip>,
    /// **Which folders are folded**, by name -- the `folded` prop, a name set
    /// as `frozen` is, and the window's state rather than the document's.
    /// Given at all, every folder's header offers the fold toggle, lit on the
    /// folders it names; not given, none does. A track inside a folded folder,
    /// at any depth, takes no row and draws nowhere, and is still reported
    /// with the rest, as it is. A press reports `"fold" <folder>`, for the
    /// owner to answer with `folded`.
    pub(super) folded: Option<Vec<String>>,
    /// **The tracks out of sight**, by name -- the `tracks_hidden` prop, a
    /// name set as `folded` is, each named by the owner: they take no row
    /// and draw nowhere, as those a folded folder holds, and are reported
    /// with the rest.
    pub(super) tracks_hidden: Vec<String>,
    /// **Which tracks share their height**, by name, with the group they
    /// share it in -- the `heights` prop, flat `track link` pairs: a row
    /// resized, by its edge or a wheel, resizes every track of its link.
    pub(super) heights: HashMap<String, String>,
    /// **The take lanes each track holds and does not play** -- the `lanes`
    /// prop, flat `lane track label height` quadruples: drawn as rows under
    /// their track when its lanes are shown.
    pub(super) lanes: Vec<LaneRow>,
    /// **The boxes on those lanes**, as `clips` names them, each naming its
    /// lane as its track -- the `lane_clips` prop, stated for the tracks
    /// whose lanes are shown. Drawn as the boxes of a track are, veiled,
    /// and never held, moved or reported: a hand comps from them.
    pub(super) lane_clips: Vec<Clip>,
    /// **Whose take lanes are shown**, by track name -- the `lanes_shown`
    /// prop, a name set as `folded` is, and the window's state. Given at
    /// all, every track that holds a lane it does not play offers the lanes'
    /// toggle, lit on the tracks it names; a press reports `"lanes"
    /// <track>`, for the owner to answer.
    pub(super) lanes_shown: Option<Vec<String>>,
    /// **The tracks armed for recording**, by name -- the `armed` prop, a name
    /// set as `folded` is, and the window's state. Given at all, every track
    /// that plays regions offers the arm toggle; a press reports `"arm"
    /// <track>`, for the owner to answer.
    pub(super) armed: Option<Vec<String>>,
    /// **How each track's input is monitored** -- the `monitors` prop, flat
    /// `track way` pairs (`auto`, `on`), a track not named being off. Given at
    /// all, every track that plays regions offers the switch; a press reports
    /// `"monitor" <track>`, for the owner to answer.
    pub(super) monitors: Option<HashMap<String, Monitor>>,
    /// **The tracks whose input is closed** and who are to hear it always, by
    /// name -- the `inputs_wait` prop, a name set: each's switch is lit as one
    /// that hears it at times, and says so.
    pub(super) inputs_wait: Vec<String>,
    /// **What is being recorded** -- the `recording` prop, flat `track from
    /// to` triples in timeline samples: a block over the track that grows
    /// with the play cursor from `from`, no further than `to` where that is
    /// not negative.
    pub(super) recording: Vec<(String, f64, f64)>,
    /// **The spans of each track curve that are objects** -- the
    /// `curve_regions` prop, by the curve's name: each drawn as a named band
    /// along the top of the curve's row, over the span it covers.
    pub(super) curve_regions: HashMap<String, Vec<crate::host::widget::Span>>,
    /// **Which parameter of its track's graph each track automation moves**, as
    /// `(curve, port)` -- the `automated` prop, which only the owner can say,
    /// since what a curve drives is written in the document.
    pub(super) automated: Vec<(String, String)>,
    /// **The parameter each control of a header shows**, by track and port --
    /// the `params` prop, laid over the rows ([`model::TrackRow::ports`]).
    pub(super) params: HashMap<ControlPart, i32>,
    /// **How many frames of its source one sample of a box is**, by box name --
    /// the `rates` prop.
    ///
    /// A box not named here reads one frame per sample. It is what puts a
    /// source recorded at another rate, or a box asked to play faster than its
    /// source, on this multitrack's axis: the picture, the edge a hand pulls
    /// and the reader that sounds all cross by this one number.
    pub(super) rates: HashMap<String, f64>,
    /// **The level each box plays its samples at**, by box name -- the
    /// `levels` prop, a linear gain. A box not named plays at one. Its
    /// samples are drawn at it ([`views`]).
    pub(super) levels: HashMap<String, f64>,
    /// **The boxes panned**, by name: the `pans` prop, `-1` to `1`, which a
    /// group's sum adds them with.
    pub(super) pans: HashMap<String, f64>,
    /// **How a box's channels read its take's**, by box name -- the
    /// `routes` prop: the take's channel each of the box's rows draws (`-1`
    /// for a row silent), or `None` for a matrix that mixes, which is drawn
    /// as recorded and named on the box. A box not named draws its take's
    /// channels as they are.
    pub(super) routes: HashMap<String, Option<Vec<i32>>>,
    /// **Where each box's snap point is**, in samples from its start, by box
    /// name: the `snaps` prop. A box not named snaps by its start.
    pub(super) snaps: HashMap<String, f64>,
    /// **The color a box is drawn in**, by box name: the `colors` prop. A
    /// box not named is drawn in the theme's.
    pub(super) colors: HashMap<String, clausters_gui_draw::theme::Tint>,
    /// **Which port of its owner's strip each curve drives**, by curve name:
    /// the `targets` prop. What a curve's lane is edited as (a toggle's only
    /// steps) and which ports of an owner the context menu still offers a
    /// curve for.
    pub(super) targets: HashMap<String, String>,
    /// **How the range of a curve is drawn**, by the curve's name, where it is
    /// not straight: the `warps` prop, by the names a control's `warp` has.
    pub(super) warps: HashMap<String, String>,
    /// The curves of an effect's control that takes its steps and nothing
    /// between, each with how many its range has (the `stepped` prop).
    pub(super) stepped: HashMap<String, f64>,
    /// **The controls of each owner's effects a curve may drive** (the
    /// `fx_ports` prop): offered by the context menu beside the strip's
    /// ports, each with the value its curve starts at.
    pub(super) fx_ports: Vec<FxPort>,
    /// **The menus of the items' kinds**, by prop ([`context::ITEM_MENUS`]): the
    /// owner's verbs over what is held, which the context menu over an item
    /// offers after its own entries, with the item held -- over a box, over
    /// a track, a group or a folder, over a take lane, over an automation
    /// row, and over the time range.
    pub(super) item_menus: HashMap<String, Vec<crate::host::menu::Entry>>,
    /// **Whether its owner follows what the hand holds** (`tell_marks`): the
    /// boxes held are told as a roll tells its notes ([`Element::take_marks`]).
    pub(super) tell_marks: bool,
    /// **Whether its boxes and tracks stay where they are** (`fixed`): a view
    /// of boxes that another one places, where a hand edits the curves drawn
    /// over them and nothing else. No box is held, moved or trimmed, no
    /// header answers and it opens no menu. Its tracks share the height it
    /// has.
    pub(super) fixed: bool,
    /// The boxes it last told, by name.
    pub(super) told: Option<Vec<String>>,
    /// **The tracks a hand holds by their headers**, by name: a plain press
    /// on a header holds its track alone, Ctrl adds or lets go of one and
    /// Shift the tracks between. Told to an owner that follows the hand as
    /// `"tracks_marked"`, beside the boxes.
    pub(super) held_tracks: Vec<String>,
    /// **The curves held by the headers of their rows**, by name: what a
    /// Delete takes away and the owner's verbs over curves act on.
    pub(super) held_curves: Vec<String>,
    /// The curves held as they were last told, `"curves_marked"`.
    pub(super) told_curves: Option<Vec<String>>,
    /// The tracks it last told, by name.
    pub(super) told_tracks: Option<Vec<String>>,
    /// Which layers are **not drawn**, by curve name. What is hidden is not
    /// edited either, so hiding the layer in hand hands it back to the
    /// placement.
    hidden: Vec<String>,
    /// **Which curves are turned off**, by name: drawn in quieter roles and
    /// edited as any other, driving nothing (the `off` prop).
    off: Vec<String>,
    /// **Which curves have no points yet**, by name: drawn as their
    /// parameter's resting line in quieter roles, driving nothing until a
    /// point is put on them (the `resting` prop).
    resting: Vec<String>,
    /// The curve a press handed the drag to, and its break-points as they stood
    /// when the press landed -- what says on release whether anything changed.
    holding: Option<String>,
    /// Which clips the hand is holding, by index. **The hand's, not the
    /// multitrack's**: no report announces it, and a script reads it with a
    /// `/gui_query` and writes it with `/gui_set selected` -- by the clips'
    /// names, which are the regions' ids -- as it does a roll's notes.
    pub(crate) selected: Vec<usize>,
    /// Which **track** the hand is on, by row index -- the second coordinate a
    /// paste needs (the position cursor says *when*, this says *where*), and
    /// what Delete acts on when there is one.
    ///
    /// The hand's, like the box selection and for the same reason: nothing on
    /// the wire sets or reports it, because it is not a fact about the multitrack.
    /// One at a time -- a paste has one anchor, and a mixer strip wanting
    /// several is a different question than this one.
    pub(crate) track: Option<usize>,
    /// How far the stack is scrolled, in logical pixels. Screen state, so it
    /// survives a redefine rather than being restated by every def.
    pub(crate) scroll: f32,
    /// The space between tracks.
    pub(crate) gap: f32,
    /// The grid a placement lands on, in timeline samples; `0` is no grid.
    pub(crate) snap: f64,
    /// The shared axis, the selection and the playhead -- the same props every
    /// timeline view carries.
    pub(crate) editor: EditorProps,
    /// A caption drawn in the corner.
    pub(crate) label: Option<String>,
    /// **How a box of samples is drawn** -- the presentation its body element
    /// takes: `"trace"` (the default) or `"spectrogram"`, the same signal seen
    /// the other way.
    ///
    /// The widget's and not the box's: every box drawn the same way is the
    /// normal case, and a box that wanted its own would be a prop nobody has
    /// asked for. It reaches the bodies through the element they are.
    pub(crate) view: Presentation,
    /// **Whether the analysis its spectral view draws is kept** beside each
    /// take's peaks (the `keep_analysis` prop, as a `signal`'s): made once a
    /// take, off the frames, and read from the disk from then on. Its owner
    /// deletes it with the peaks.
    pub(super) keep_analysis: bool,
    /// **The take bodies, by server buffer number** -- what a box's picture is
    /// drawn from, one entry however many boxes read it.
    ///
    /// It is the element's because the samples are: a buffer arrives once
    /// (`Element::bulk_of`) and every box over it draws the same pyramid,
    /// which is what makes six views of one recording cost one download.
    ///
    /// Each is a **signal element in its body form** -- the very element that
    /// stands on its own elsewhere, drawn through
    /// [`Element::draw_body`] against
    /// the box's own axis and with no chrome of its own. A box is a window onto
    /// a picture, not a second implementation of one: what changes between the
    /// standalone view and this is the axis it is handed, and nothing else.
    takes: HashMap<i32, SignalElement>,
    /// **Each box's view of its take**, by box name: the audio editor's
    /// view, drawn at the box's window onto the take through a slot of its
    /// own ([`views`]). Made from the take's body, so the summary is read once
    /// however many boxes show it.
    views: HashMap<String, BoxView>,
    /// **What is written while the transport rolls**, drawn as it comes
    /// ([`growing`]).
    growing: growing::Growing,
    /// The last slot key a view was given; a view keeps its key for as long
    /// as its box is there.
    next_view: i64,
    /// **The takes drawn from their files' peaks**, by the number a box
    /// names its source by: each one's list, as the `lists` prop said it.
    /// Its body names the list ([`props::take_list_body`]) and asks for no buffer:
    /// what it draws is read by the host's disk answerer, from the peaks the
    /// application measured.
    listed: HashMap<i32, Value>,
    /// **The takes already asked for**, by server buffer number.
    ///
    /// A front's per-repaint walk asks for what is new in here and nothing
    /// else ([`Samples::ask_takes`]): asking for every take on every frame
    /// re-mapped and re-summarized each one per repaint, and on a leg that
    /// downloads, started the download again the moment it finished. A take
    /// leaves this set when its samples are known to have changed under it
    /// ([`Samples::forget_take`]), which is how it is asked for again.
    asked: HashSet<i32>,
    /// **The takes drawn from their files, in the picture not shown**: the
    /// body each had when the view was turned, which turning it back puts in
    /// its place with the summary it had read ([`Self::set_view`]).
    unshown: HashMap<i32, SignalElement>,
    /// **The roll bodies, by box name** -- a box whose contents are notes rather
    /// than samples.
    ///
    /// Per box and not per source, because notes are the box's: two boxes over
    /// one phrase are two windows onto it, and the wire states each whole. The
    /// element is the roll that stands on its own elsewhere, drawn through its
    /// body door with no keyboard, no strips and no chrome.
    rolls: HashMap<String, Notes>,
    /// **What the boxes hold, as a count**: moved on every `notes` set,
    /// which replaces every box's contents, so a kept box's key
    /// says which contents it was drawn from.
    contents: u64,
    /// **Each box as it was last drawn** -- its frame and its body -- by its
    /// place in `clips`: a drag of one box draws that box
    /// again and copies the rest.
    kept: clausters_gui_draw::paint::KeptParts<BoxKey>,
    /// The drag in flight. **The state lives in the element**; the machine
    /// keeps only the sequence.
    grab: Option<Grab>,
    /// **The boxes the gesture holds** ([`Hold`]), the one grabbed first, and
    /// the ones the last one left until it is answered.
    hold: Hold<Clip>,
    /// **The rate a stretch gives its box**, by the box's name, and whether the
    /// hand is on it yet: what its picture is drawn at until it is answered.
    stretched: HashMap<String, (bool, f64)>,
    /// The fader a drag is on, when it is on one.
    fading: Option<Fading>,
    /// The row a drag is resizing, when it is on one.
    sizing: Option<Sizing>,
    /// **The track a drag carries by its header**, to another place in the
    /// stack, when it is carrying one.
    carrying: Option<Carrying>,
    /// **A span a hand sweeps over a take lane**, to promote it, while one
    /// is swept.
    comping: Option<Comping>,
    /// **Where a carry over the tracks would land** ([`mod@drop`]), while one
    /// is over them.
    landing: Option<drop::Landing>,
}

impl Default for Multitrack {
    fn default() -> Self {
        Self {
            tracks: Vec::new(),
            drawn_px: std::cell::Cell::new(0.0),
            drawn_h: std::cell::Cell::new(0.0),
            covered: std::cell::Cell::new(0.0),
            revealed: Vec::new(),
            seen: std::cell::Cell::new((0.0, 1.0)),
            clips: Vec::new(),
            curves: Vec::new(),
            layers: Vec::new(),
            bodies: HashMap::new(),
            layer: None,
            hidden: Vec::new(),
            off: Vec::new(),
            resting: Vec::new(),
            holding: None,
            loops: Vec::new(),
            silent: HashSet::new(),
            locked: HashSet::new(),
            frozen: None,
            record_safe: Vec::new(),
            automating: Vec::new(),
            curves_armed: None,
            effects: None,
            naming: None,
            boxless: Vec::new(),
            folders: HashMap::new(),
            folder_sums: HashMap::new(),
            reaching: None,
            summed: None,
            sums: Vec::new(),
            folded: None,
            tracks_hidden: Vec::new(),
            heights: HashMap::new(),
            lanes: Vec::new(),
            lane_clips: Vec::new(),
            lanes_shown: None,
            armed: None,
            inputs_wait: Vec::new(),
            monitors: None,
            recording: Vec::new(),
            curve_regions: HashMap::new(),
            automated: Vec::new(),
            params: HashMap::new(),
            rates: HashMap::new(),
            levels: HashMap::new(),
            pans: HashMap::new(),
            routes: HashMap::new(),
            snaps: HashMap::new(),
            colors: HashMap::new(),
            targets: HashMap::new(),
            warps: HashMap::new(),
            stepped: HashMap::new(),
            fx_ports: Vec::new(),
            item_menus: HashMap::new(),
            fixed: false,
            tell_marks: false,
            told: None,
            held_tracks: Vec::new(),
            held_curves: Vec::new(),
            told_curves: None,
            told_tracks: None,
            meters: HashMap::new(),
            lamps: HashMap::new(),
            metered: Vec::new(),
            zoom: HashMap::new(),
            curve_zoom: HashMap::new(),
            header_px: None,
            controls: None,
            stated: HashMap::new(),
            curve_stated: HashMap::new(),
            selected: Vec::new(),
            track: None,
            scroll: 0.0,
            gap: GAP,
            snap: 0.0,
            editor: EditorProps::body(),
            label: None,
            view: Presentation::Signal,
            keep_analysis: false,
            takes: HashMap::new(),
            views: HashMap::new(),
            growing: Default::default(),
            next_view: 0,
            listed: HashMap::new(),
            asked: HashSet::new(),
            unshown: HashMap::new(),
            rolls: HashMap::new(),
            contents: 0,
            kept: Default::default(),
            grab: None,
            hold: Hold::default(),
            stretched: HashMap::new(),
            fading: None,
            sizing: None,
            carrying: None,
            comping: None,
            landing: None,
        }
    }
}

impl Multitrack {}

/// **Draws inside the stack's own rectangle**: a row scrolled half off either
/// end is drawn whole and cut here, so it never paints over the ruler, the
/// toolbar or whatever stands above or below the stack. What the caller had
/// clipped to is kept, and put back.
fn within(d: &mut Draw, rect: Rect, paint: impl FnOnce(&mut Draw)) {
    let outer = d.parts().0.clip();
    let inner = outer.map_or(rect, |clip| clip.intersect(rect));
    d.parts().0.set_clip(Some(inner));
    paint(d);
    d.parts().0.set_clip(outer);
}

/// **The clips are boxes on rows**, which is the one thing the box arithmetic
/// asks of whoever holds some.
///
/// The row is the **track's index**, so `in_rect`, `move_block` and `quantize`
/// -- already written and already tested against a roll's notes and a track's
/// clips -- work here unchanged. Writing the row back is what makes a block
/// dragged across the stack change the tracks its clips name: one field each,
/// with nothing removed and nothing inserted.
impl Placements for Multitrack {
    fn len(&self) -> usize {
        self.clips.len()
    }

    fn placement(&self, i: usize) -> Placement {
        self.clips[i].place
    }

    fn set_placement(&mut self, i: usize, p: Placement) {
        self.clips[i].place = p;
    }

    fn row(&self, i: usize) -> f32 {
        self.track_of(&self.clips[i]).unwrap_or(0) as f32
    }

    fn set_row(&mut self, i: usize, r: f32) {
        let at = r.round().max(0.0) as usize;
        if let Some(track) = self.tracks.get(at) {
            self.clips[i].track = track.name.clone();
        }
    }
}

/// **And the two questions a verb asks of the list itself.**
///
/// A clip's identity is its **name**, which is what a report names it by and
/// what a correction finds it again by, so a second box may not be a copy of
/// the first in the one field that says which box it is. `fresh_name` is that
/// rule and it is the whole of what is specific here -- the cut itself, the
/// halves' spans and the window each keeps onto its source are the arithmetic
/// every box on a time axis shares.
impl boxes::Holder for Multitrack {
    fn duplicate(&mut self, i: usize) -> Option<usize> {
        let mut copy = self.clips.get(i)?.clone();
        copy.name = self.fresh_name(&copy.name);
        self.clips.push(copy);
        Some(self.clips.len() - 1)
    }

    fn discard(&mut self, indices: &[usize]) {
        let mut held: Vec<usize> = indices.to_vec();
        held.sort_unstable();
        held.dedup();
        for i in held.into_iter().rev() {
            if i < self.clips.len() {
                self.clips.remove(i);
            }
        }
    }
}

/// **What the widget answers**, and where each answer lives.
///
/// The table rather than the answers: a trait method that is more than a few
/// lines delegates to an inherent one in the module that holds its question --
/// `props` for what a `/gui_set` means, `draw` for the picture, `hand` for
/// every phase of a gesture. What stays here is what is one line long, plus the
/// four facet doors, so a reader can see *what this element is* without reading
/// what it does.
impl Element for Multitrack {
    fn kept(&self) -> &'static [&'static str] {
        &["header_w"]
    }

    /// The rows hold every control's own value.
    fn states(&self, key: &str) -> bool {
        matches!(key, "tracks" | "params")
    }

    /// Each track's dials, its mute and its solo ([`rows`]).
    fn parts(&self) -> Vec<(ControlPart, i32)> {
        self.port_parts()
    }

    fn drive(&mut self, part: Option<&ControlPart>, bus: Option<i32>) {
        if let Some(port) = part.and_then(|part| self.port_at(part)) {
            port.drive(bus);
        }
    }

    fn show(&mut self, part: Option<&ControlPart>, value: &Value) {
        if let (Some(port), Some(value)) =
            (part.and_then(|part| self.port_at(part)), value.as_f64())
        {
            port.show(value as f32);
        }
    }

    fn part_said(&self, part: &ControlPart) -> Option<String> {
        self.port_said(self.track_named(&part.0)?, &part.1)
    }

    /// A dial over a curve stays inside its port's range.
    fn bus_value(&self, part: Option<&ControlPart>, read: f32) -> Value {
        let (lo, hi) = rows::port_range(part.map_or("", |(_, port)| port));
        Value::from(read.clamp(lo, hi))
    }

    /// **The rows as tall as the reader left them and the stack where it was
    /// scrolled**, across a window its owner composed again (a panel shown or
    /// hidden, a strip added): no payload states them.
    fn carry_view(&mut self, from: &dyn Element) {
        let Some(was) = from.as_any().and_then(|a| a.downcast_ref::<Multitrack>()) else {
            return;
        };
        self.zoom.clone_from(&was.zoom);
        self.curve_zoom.clone_from(&was.curve_zoom);
        self.zoom_rows();
        self.scroll = was.scroll;
        self.lamps.clone_from(&was.lamps);
        self.drawn_h.set(was.drawn_h.get());
        self.covered.set(was.covered.get());
        // what the owner asked to be seen since is, and once
        if self.revealed != was.revealed {
            self.reveal_tracks(&self.revealed.clone());
        }
        // a dial the hand is on is the same one, where its track still is
        self.fading = was
            .fading
            .clone()
            .filter(|f| self.tracks.iter().any(|t| t.name == f.track));
    }

    /// The headers as wide as the reader left them.
    fn carry_window(&mut self, from: &dyn Element) {
        if let Some(was) = from.as_any().and_then(|a| a.downcast_ref::<Multitrack>()) {
            self.header_px = was.header_px.or(self.header_px);
        }
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn set(&mut self, key: &str, v: &Value) -> bool {
        self.apply_prop(key, v)
    }

    fn drawn_width(&self) -> f32 {
        self.drawn_px.get()
    }

    // The widest of its clips, so one level answers every box of a take.
    fn note_width(&self, px: f32) {
        self.drawn_px.set(self.drawn_px.get().max(px));
    }

    /// **The lanes right of the headers move with the axis.** A box's frame
    /// and its name are held inside the part of it in sight, so near either
    /// end of the lanes they are pinned there, as far in as the longest name
    /// and a grip reach.
    fn set_lane_scroll(&mut self, px: f32, m: &Metrics) -> bool {
        // kept logical, as the wire states it
        let to = px.max(0.0) / m.ui_scale;
        let moved = (to - self.scroll).abs() > f32::EPSILON;
        self.scroll = to;
        moved
    }

    fn stack_seen(&self, rect: Rect, _indent: f32, m: &Metrics) -> Option<StackSeen> {
        let seen = self.uncovered(rect.h, m);
        Some(StackSeen {
            body: Rect::new(rect.x, rect.y, rect.w, seen),
            span: crate::host::scroll::Span::new(self.stack_in(rect.h, m).content_height(), seen),
            at: self.scrolled(rect, m),
        })
    }

    /// **What is being worked on stays where it is**: the track held, or the
    /// track of the box held, where it is in view, and otherwise the middle
    /// of the view.
    fn zoom_rows(&mut self, factor: f32, m: &Metrics) -> bool {
        let seen = self.drawn_h.get() - self.covered.get();
        let was = self.stack(m).content_height();
        let all = Rect::new(0.0, 0.0, 1.0, self.drawn_h.get() * m.ui_scale);
        self.scroll = self.clamped_scroll(all, m, self.scroll);
        let held = self.held_row(m).filter(|at| {
            let at = at - self.scroll;
            (0.0..=seen).contains(&at)
        });
        let anchor = held.unwrap_or(self.scroll + seen * 0.5);
        self.scale_rows(factor);
        let now = self.stack(m).content_height();
        let to = match held {
            Some(_) => self.held_row(m).unwrap_or(anchor),
            None => anchor * now / was.max(1.0),
        };
        let over = (now / m.ui_scale - seen).max(0.0);
        self.scroll = (self.scroll + to - anchor).clamp(0.0, over);
        true
    }

    fn scrolls(&self, ctx: &Ctx) -> Option<Scrolls> {
        let m = ctx.metrics;
        let body = track::track_body(ctx.rect, false, ctx.indent, m);
        let named = self
            .clips
            .iter()
            .map(|clip| font::width(&format!("{} (mix)", clip.shown()), m.caption_scale))
            .fold(0.0, f32::max);
        Some(Scrolls {
            body,
            margin: named + 2.0 * m.pad + m.grip_w,
        })
    }

    fn draw(&self, d: &mut Draw, ctx: &Ctx) {
        // **How wide its takes are drawn**, which is the level their
        // summaries are asked at: its axis, right of the headers. A front
        // notes it for a picture drawn in a slot; a box drawn into the mesh
        // has none, so it is noted here.
        self.note_width((ctx.rect.w - ctx.indent).max(0.0));
        self.drawn_h.set(ctx.rect.h / ctx.metrics.ui_scale);
        self.covered.set(ctx.covered / ctx.metrics.ui_scale);
        within(d, ctx.rect, |d| self.paint(d, ctx));
    }
    fn draw_over(&self, d: &mut Draw, ctx: &Ctx) {
        within(d, ctx.rect, |d| self.paint_over(d, ctx));
    }
    /// Every box at its place, a thin row a track.
    fn draw_whole(&self, d: &mut Draw, strip: Rect, total: f64) {
        self.paint_whole(d, strip, total);
    }

    fn draw_live(&self, d: &mut Draw, ctx: &Ctx) {
        within(d, ctx.rect, |d| self.paint_live(d, ctx));
    }
    fn in_hand(&self, ctx: &Ctx) -> Vec<Rect> {
        self.held_rects(ctx)
    }
    fn grows(&self, key: &str) -> bool {
        key == "grown"
    }
    fn grown(&self, ctx: &Ctx) -> Option<Vec<Rect>> {
        Some(self.grown_rects(ctx))
    }
    fn grown_drawn(&mut self) {
        self.growth_drawn();
    }
    fn press(&mut self, at: (f64, f64), input: &Input) -> Claim {
        self.press_at(at, input)
    }
    fn pointer(&self, at: (f64, f64), input: &Input) -> Option<Pointer> {
        self.pointer_at(at, input)
    }
    fn held_pointer(&self, _input: &Input) -> Option<Pointer> {
        // a box carried, an edge trimmed or an edge stretching what it shows
        self.grab.as_ref().map(|g| match (g.part, g.stretch) {
            (Part::Body, _) => Pointer::Grabbing,
            (_, Some(_)) => Pointer::Stretch,
            (_, None) => Pointer::EwResize,
        })
    }
    fn select_in(&mut self, from: (f64, f64), to: (f64, f64), input: &Input) -> Swept {
        self.swept(from, to, input)
    }
    fn drag(&mut self, at: (f64, f64), input: &Input) -> Events {
        self.dragged(at, input)
    }
    fn release(&mut self, at: (f64, f64), inside: bool, input: &Input) -> Events {
        self.released(at, inside, input)
    }
    fn answered(&mut self) {
        self.hold.answered();
        self.stretched.retain(|_, (held, _)| *held);
        self.carrying = self.carrying.take().filter(|c| c.held);
        for body in self.bodies.values_mut() {
            body.answered();
        }
    }
    fn carry_over(&mut self, carry: &Carry, at: (f64, f64), input: &Input) -> bool {
        !self.fixed && self.carried_over(carry, at, input)
    }
    fn carry_gone(&mut self) {
        self.carried_away();
    }
    fn carry_dropped(&mut self, carry: &Carry, _at: (f64, f64), _input: &Input) -> Events {
        self.carried_in(carry)
    }
    fn wheel(&mut self, at: (f64, f64), delta: (f64, f64), input: &Input) -> Option<Events> {
        self.wheeled(at, delta, input)
    }

    /// A fixed one has nothing a key acts on.
    fn accepts_focus(&self) -> bool {
        !self.fixed
    }
    /// A track's name typed over its header ([`naming`]).
    fn in_place(&self) -> Option<&dyn InPlaceField> {
        self.naming.as_ref().map(|n| &n.field as &dyn InPlaceField)
    }
    fn in_place_mut(&mut self) -> Option<&mut dyn InPlaceField> {
        self.naming
            .as_mut()
            .map(|n| &mut n.field as &mut dyn InPlaceField)
    }
    fn in_place_given(&mut self, _leaving: bool) -> Events {
        self.finish_naming()
    }
    fn in_place_left(&mut self) -> Events {
        self.naming = None;
        Events::none()
    }
    fn verb(&mut self, verb: Verb, input: &mut KeyInput) -> Option<Events> {
        self.verbed(verb, input)
    }
    fn fit_rows(&mut self) -> bool {
        self.fit_heights()
    }
    fn command(&mut self, name: &str, _input: &mut KeyInput) -> Option<Events> {
        self.commanded(name)
    }
    fn context_menu(
        &mut self,
        at: (f64, f64),
        input: &Input,
    ) -> Option<(Vec<crate::host::menu::Entry>, Events)> {
        (!self.fixed).then(|| (self.context_held(at, input), Events::none()))
    }

    /// What is held: an action over the selection reads it here first. A
    /// copy, a cut and a delete act on the time range too, and a delete on the
    /// tracks held.
    fn holds_selection(&self) -> Option<crate::host::widget::element::Holding> {
        (!self.fixed).then_some(crate::host::widget::element::Holding {
            things: !self.selected.is_empty(),
            area: true,
            track: !self.held_tracks.is_empty() || !self.held_curves.is_empty(),
        })
    }

    fn clone_box(&self) -> Box<dyn Element> {
        Box::new(self.clone())
    }

    /// **Elastic on both axes.** It is a surface whose extent is the caller's,
    /// and its own content must never size it: a track added by a `/gui_set`
    /// would then relayout the window, which is both a visible jump and a cost
    /// per message.
    fn natural(&self, _m: &Metrics, _scale: f32) -> Natural {
        Natural::default()
    }

    /// A hover over a curve reads its label and value, so a mouse move is a
    /// frame.
    fn hover_readout(&self) -> bool {
        !self.curves.is_empty() || !self.layers.is_empty()
    }

    /// **The columns of the stack its axis' marks moved through**, which it
    /// draws down the whole of it (`draw::paint_over`), and nothing for the
    /// pointer, whose reading the status bar says.
    fn reached(&self, ctx: &Ctx, was: &Read) -> Option<Vec<Rect>> {
        let now = Read::marks_of(ctx.time.as_ref());
        if now == was.marks() {
            return Some(Vec::new());
        }
        let over = track::track_body(ctx.rect, false, ctx.indent, ctx.metrics);
        Some(crate::host::graphics::selection::moved_columns(
            over,
            &self.view(ctx.time),
            was.marks(),
            now,
            ctx.metrics.trace_w,
        ))
    }

    /// **What is under the pointer, said**: a control of a header and what it
    /// holds, or a curve, its label and its value.
    fn reading(&self, ctx: &Ctx) -> Option<String> {
        let at = ctx.world.cursor?;
        self.header_readout(at, ctx.rect, ctx.indent, ctx.metrics)
            .or_else(|| self.curve_readout(at, ctx.rect, ctx.indent, ctx.metrics, ctx.time))
    }

    /// **The takes its clips are windows onto**, by server buffer number, and
    /// the buses its meters read.
    ///
    /// The plural of the one source a picture asks for: this element holds
    /// boxes, and every one of them is a window onto samples the server has.
    /// Named once each, because the fetch is keyed by buffer and two clips over
    /// one recording are one download.
    fn needs(&self) -> Needs {
        let mut takes: Vec<i32> = self
            .every_box()
            .map(|c| c.source)
            .filter(|n| *n >= 0 && !self.listed.contains_key(n))
            .collect();
        // **A take drawn from its file asks by its list**, the key the host
        // named the list with: the disk answers it, as it answers a view's
        // own list. A body the host has not named yet asks nothing.
        takes.extend(
            self.takes
                .iter()
                .filter(|(n, _)| self.listed.contains_key(n))
                .filter_map(|(_, body)| body.source_buffer()),
        );
        takes.sort_unstable();
        takes.dedup();
        // **A metered track asks for its buses**, which is what makes the
        // window animate: the declaration is the subscription, the same way a
        // `meter` widget's rate is.
        let mut buses = Vec::new();
        for meter in self.meters.values() {
            for channel in 0..meter.channels as i32 {
                buses.push(meter.level + channel);
                if meter.mark >= 0 {
                    buses.push(meter.mark + channel);
                }
            }
        }
        // **an automated dial reads its curve's bus**, the same way
        buses.extend(
            self.tracks
                .iter()
                .flat_map(|track| track.ports.iter().flatten())
                .filter_map(|port| port.bus),
        );
        buses.sort_unstable();
        buses.dedup();
        Needs {
            takes,
            buses,
            // **A swept line is a picture driven by the clock**, so the window
            // has to be told: an anchored playhead moves with no message and
            // nothing else would ask for the frame it moves on.
            clock: self.editor.playhead_at >= 0.0,
            // The meters and the playhead are the whole of what moves here,
            // and both are on the live layer.
            live: true,
            ..Needs::default()
        }
    }

    /// **Whether a meter's column or its mark stands at another height**: with
    /// nothing playing, an armed track is heard and nothing else asks for the
    /// frame. What a curve drives is the host's to say (`host::parameters`).
    fn tick(&mut self, live: &Live) -> bool {
        use clausters_core::analysis::measure::{METER_FLOOR_DB, meter_fraction};
        let step = |bus: i32| match bus {
            0.. => (meter_fraction(live.control(bus), METER_FLOOR_DB) * 1024.0).round() as u16,
            _ => 0,
        };
        // in the tracks' order, which a map does not keep
        let shown: Vec<[u16; 2]> = (self.tracks.iter())
            .filter_map(|track| self.meters.get(&track.name))
            .flat_map(|meter| (0..meter.channels as i32).map(move |channel| (meter, channel)))
            .map(|(meter, channel)| {
                let mark = if meter.mark < 0 {
                    -1
                } else {
                    meter.mark + channel
                };
                [step(meter.level + channel), step(mark)]
            })
            .collect();
        let moved = shown != self.metered;
        self.metered = shown;
        moved | self.tick_lamps(live)
    }

    fn lamps_out(&mut self, metered: Metered) -> bool {
        let of: Vec<String> = self
            .meters
            .iter()
            .filter(|(_, meter)| meter.metered() == metered)
            .map(|(track, _)| track.clone())
            .collect();
        let mut out = false;
        for lamps in of.iter().filter_map(|track| self.lamps.remove(track)) {
            out |= lamps.iter().any(|lamp| lamp.lit());
        }
        out
    }

    fn pass_began(&mut self) {
        self.lamps.clear();
    }

    /// **The plan a hand on the stack runs.** The element first -- that is a
    /// clip and a header control -- then a marquee over what it declined, which
    /// is the bare stack. Shift pans the shared axis where no box takes it.
    ///
    /// A **click** (a sweep that never left the slop) is a rectangle of no
    /// size: it lets go of everything, and the machine puts the transport's
    /// cursor where it pointed, which is what makes one cursor the window's.
    fn gesture_map(&self) -> Option<GestureMap> {
        use crate::host::widget::GestureStep::{Element as El, Marquee, Pan};
        // **A time range is the ruler's** (Shift and a drag there), never
        // the body's: the body's drags are the contents' and the marquee
        // over them. Shift and Ctrl reach what is under the press first --
        // the range of a selection and a toggle of one -- and Shift pans
        // where nothing takes it.
        Some(GestureMap::of_plans(
            &[El, Marquee],
            &[El, Pan],
            &[El, Marquee],
            &[El, Marquee],
        ))
    }

    /// **The boxes held, and the tracks held by their headers, when they
    /// changed since they were last told**: `"marked"` and the boxes' names,
    /// `"tracks_marked"` and the tracks', for an owner that follows them.
    fn take_marks(&mut self) -> Vec<Vec<OscType>> {
        if !self.tell_marks {
            return Vec::new();
        }
        let mut said = Vec::new();
        let names = self.held_names();
        if self.told.as_ref() != Some(&names) {
            let mut args = vec![OscType::String("marked".into())];
            args.extend(names.iter().cloned().map(OscType::String));
            self.told = Some(names);
            said.push(args);
        }
        said.extend(self.take_header_marks());
        said
    }

    fn names_marks(&self, key: &str) -> bool {
        matches!(key, "clips" | "tracks")
    }

    /// What `/gui_query` overlays: the two structures, each as the string its
    /// own `/gui_set` would take.
    fn info(&self) -> Vec<(String, Value)> {
        let width = self.header_px.map(|w| ("header_w".into(), Value::from(w)));
        let mut said = vec![
            ("tracks".into(), model::tracks_json(&self.tracks)),
            ("clips".into(), model::clips_json(&self.clips)),
            ("curves".into(), model::curves_json(&self.curves)),
            ("layers".into(), model::layers_json(&self.layers)),
            ("points".into(), self.points_json()),
            (
                "selected".into(),
                Value::from(
                    Value::from(
                        self.selected
                            .iter()
                            .filter_map(|&i| self.clips.get(i))
                            .map(|c| c.name.clone())
                            .collect::<Vec<_>>(),
                    )
                    .to_string(),
                ),
            ),
        ];
        said.extend(width);
        said
    }

    fn samples(&self) -> Option<&dyn Samples> {
        Some(self)
    }

    fn samples_mut(&mut self) -> Option<&mut dyn Samples> {
        Some(self)
    }

    /// **A box's view, by the key its slot was drawn under** -- where a read
    /// past its summary lands; [`SlotKey::SELF`] is the multitrack, which
    /// takes its takes.
    fn picture(&self, key: SlotKey) -> Option<&dyn Samples> {
        if key == SlotKey::SELF {
            return Some(self);
        }
        self.view_of(key).map(|v| &v.body as &dyn Samples)
    }

    fn picture_mut(&mut self, key: SlotKey) -> Option<&mut dyn Samples> {
        if key == SlotKey::SELF {
            return Some(self);
        }
        self.view_of_mut(key)
            .map(|v| &mut v.body as &mut dyn Samples)
    }

    fn picture_keys(&self) -> Vec<SlotKey> {
        std::iter::once(SlotKey::SELF)
            .chain(self.views.values().map(|v| v.key))
            .collect()
    }

    fn picture_slot(&self, key: SlotKey) -> Option<SlotKind> {
        if key == SlotKey::SELF {
            return self.needs().slot;
        }
        self.view_of(key).and_then(|v| v.body.slot_kind())
    }

    fn on_axis(&self) -> Option<&dyn OnAxis> {
        Some(self)
    }

    fn on_axis_mut(&mut self) -> Option<&mut dyn OnAxis> {
        Some(self)
    }

    fn slotted(&self) -> Option<&dyn Slotted> {
        Some(self)
    }

    fn slotted_mut(&mut self) -> Option<&mut dyn Slotted> {
        Some(self)
    }
}

impl OnAxis for Multitrack {
    fn editor(&self) -> Option<&EditorProps> {
        Some(&self.editor)
    }

    fn editor_mut(&mut self) -> Option<&mut EditorProps> {
        Some(&mut self.editor)
    }

    fn navigates_time(&self) -> bool {
        true
    }

    /// **The empty bars after the last clip are ordinary time.** A view of a
    /// signal stops at its last sample; a multitrack is composed into the space
    /// after what it already holds, so the axis is not bounded by the boxes on
    /// it -- which is also where its authoring headroom comes from.
    fn unbounded_axis(&self) -> bool {
        true
    }

    /// **What a track's header asks for, left of the axis.**
    ///
    /// It is the group's answer and not this widget's: the layout stamps the
    /// widest wish any member of the navigation group made, so a ruler stacked
    /// with these tracks starts its ticks over the same sample. Without it there
    /// is no band, and a track draws no name and no controls at all.
    fn gutter(&self, m: &Metrics) -> f32 {
        // The strip is part of the band, so the widest metered track is part of
        // what the group's indent has to hold -- otherwise the meters would be
        // drawn over the names rather than beside them. **Never narrower than
        // a track is unless it says otherwise**: a multitrack with no track,
        // or tracks not metered yet, keeps its axis where the first track
        // will leave it. The take lanes' toggle has its place whether a track
        // holds a take or not, for the same reason.
        let widest = self
            .meters
            .values()
            .map(|m| m.channels)
            .max()
            .unwrap_or(0)
            .max(clausters_document::multitrack::TRACK_CHANNELS);
        let header = track::Header {
            w: self.header_px,
            mute: self.offers(rows::MUTE).then_some(false),
            solo: self.offers(model::SOLO).then_some(false),
            dials: rows::DIAL_PORTS
                .iter()
                .filter(|port| self.offers(port))
                .map(|&port| track::Dial {
                    port,
                    fraction: 0.0,
                    live: false,
                })
                .collect(),
            curves: self.offers(headers::AUTOMATION).then_some(true),
            automated: false,
            effects: self
                .effects
                .as_ref()
                .filter(|_| self.offers(headers::EFFECTS))
                .map(|_| track::Chain::Empty),
            active: None,
            writes: None,
            lanes: self
                .lanes_shown
                .as_ref()
                .filter(|_| self.offers(headers::LANES))
                .map(|_| false),
            arm: self
                .armed
                .as_ref()
                .filter(|_| self.offers(headers::ARM))
                .map(|_| false),
            monitor: self
                .monitors
                .as_ref()
                .filter(|_| self.offers(headers::MONITOR))
                .map(|_| Monitor::Off),
            input_waits: false,
            meters: vec![
                ChannelRead::default();
                if self.offers(headers::METER) {
                    widest
                } else {
                    0
                }
            ],
            color: None,
            // **one column, the track's number**: what a group nests
            // takes from the header, never from the axis, so grouping
            // moves nothing
            nest: 1,
        };
        header.width(m)
    }

    /// How far the multitrack reaches on the axis -- what an autofit and a scroll
    /// size themselves against.
    fn content_span(&self) -> Option<f64> {
        Some(model::extent(&self.clips))
    }
}

impl Slotted for Multitrack {
    /// **What each box's view has for its slot**, under the view's own key:
    /// the take's summary, the window and the grid its zoom read, or the
    /// analysis a spectral view samples -- whatever the audio editor's view
    /// of a take fills its slot with.
    fn fills(&mut self) -> Vec<(SlotKey, SlotFill)> {
        self.view_fills()
    }

    /// **The boxes' views, each in its box** ([`Self::view_slots`]).
    fn slots(&self, ctx: &Ctx) -> Vec<(SlotKey, SlotFrame)> {
        self.view_slots(ctx)
    }

    /// The card let go of every view's picture: each hands it over again.
    fn slot_dropped(&mut self) {
        for view in self.views.values_mut() {
            view.begun = None;
            Slotted::slot_dropped(&mut view.body);
        }
        self.growing_dropped();
    }
}

impl Multitrack {
    /// **The takes its boxes draw from their files**, as `lists` says them:
    /// a body made for each one new or changed, and one no longer named let
    /// go.
    pub(super) fn set_lists(&mut self, lists: HashMap<i32, Value>) {
        let view = self.view;
        for (source, list) in &lists {
            if self.listed.get(source) == Some(list) {
                continue;
            }
            if let Some(body) = props::take_list_body(list, view, self.keep_analysis) {
                self.takes.insert(*source, body);
                self.unshown.remove(source);
            }
        }
        for gone in self.listed.keys().filter(|n| !lists.contains_key(n)) {
            self.takes.remove(gone);
            self.unshown.remove(gone);
        }
        self.listed = lists;
        self.sync_views();
    }
}

impl Samples for Multitrack {
    /// One of them arrived. Every box over it draws the same pyramid.
    ///
    /// The samples are handed to the **body element** for that buffer, built
    /// here on first sight: it is a signal element like any other, so what
    /// resolving a pyramid means is its answer and not a second copy of one.
    fn bulk_of(&mut self, bufnum: i32, data: Loaded) -> bool {
        let view = self.view;
        // **A list's summary goes to the body that named it**: a take drawn
        // from its file is keyed by its source, and asked for by its list.
        let source = self
            .takes
            .iter()
            .find(|(n, body)| self.listed.contains_key(n) && body.source_buffer() == Some(bufnum))
            .map_or(bufnum, |(n, _)| *n);
        // **The unlabelled door**, because a body element asked for one source
        // and not for several: the plural ask is this widget's, and by the time
        // the samples reach the body they are the only ones it wanted.
        let took = self
            .takes
            .entry(source)
            .or_insert_with(|| take_body(bufnum, view))
            .bulk(data);
        // ...and every box of that take views it as it now stands.
        if took {
            self.refresh_views(source);
        }
        took
    }

    fn ask_takes(&mut self, all: bool) -> Vec<i32> {
        let takes = self.needs().takes;
        let fresh = takes
            .iter()
            .copied()
            .filter(|bufnum| all || !self.asked.contains(bufnum))
            .collect();
        self.asked.extend(takes);
        fresh
    }

    fn forget_take(&mut self, bufnum: i32) -> bool {
        self.unshown
            .retain(|_, body| body.source_buffer() != Some(bufnum));
        self.asked.remove(&bufnum)
    }

    /// **What the boxes drew, carried across a redefine**: an owner
    /// composing its window again (a panel's row, a bypass) builds this
    /// element anew, and its takes' pictures would be gone until each was
    /// read again, a frame or more of empty boxes. Each take carries by its
    /// body's own rule ([`SignalElement`]'s), the one a change of view uses:
    /// a list's take by its key and its summary, a take of a server buffer
    /// whole, as it was. A list that changed is read again, drawn as it was
    /// until the new one comes.
    fn carry_resolved(&mut self, from: &dyn Element) -> bool {
        let Some(was) = from.as_any().and_then(|a| a.downcast_ref::<Multitrack>()) else {
            return false;
        };
        let mut carried = false;
        for (source, body) in &mut self.takes {
            let Some(old) = was.takes.get(source) else {
                continue;
            };
            if body.carry_resolved(old) {
                carried = true;
                if was.listed.get(source) == self.listed.get(source)
                    && let Some(bufnum) = body.source_buffer()
                    && was.asked.contains(&bufnum)
                {
                    self.asked.insert(bufnum);
                }
            }
        }
        // a server buffer's take is made when its samples arrive, so the
        // new element has none of its own: the one drawn is the one kept
        let boxed: HashSet<i32> = self.every_box().map(|c| c.source).collect();
        for (source, old) in &was.takes {
            if self.takes.contains_key(source)
                || self.listed.contains_key(source)
                || was.listed.contains_key(source)
                || !boxed.contains(source)
            {
                continue;
            }
            self.takes.insert(*source, old.clone());
            if was.asked.contains(source) {
                self.asked.insert(*source);
            }
            carried = true;
        }
        // **a box keeps the key its picture is under**, so the front finds
        // what the box drew where this element looks for it
        self.carry_views(was);
        self.sync_views();
        self.carry_growing(was);
        carried
    }

    /// **The bodies drawn from their files' peaks**: each names a list,
    /// which the host's disk answerer reads for it.
    fn secondary_samples(&mut self) -> Vec<&mut dyn Samples> {
        let listed = &self.listed;
        self.takes
            .iter_mut()
            .filter(|(n, _)| listed.contains_key(n))
            .map(|(_, body)| body as &mut dyn Samples)
            .collect()
    }
}

/// **A control of an owner's effect a curve may drive**: one row of the
/// `fx_ports` prop.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct FxPort {
    /// The track or the box it is on, by name.
    pub(super) owner: String,
    /// `fx/<id>/<control>`.
    pub(super) port: String,
    /// What the menu calls it.
    pub(super) label: String,
}
