//! **A window's drawing under the one front**: what a window draws with,
//! and one frame of it, written once over where each platform keeps them.
//!
//! What a window draws with is the same on every platform -- a device and
//! its surface (or a pane's texture), the heavy views' pipelines, the
//! batches the frame keeps, the slots its waveforms and spectrograms are
//! uploaded into and the views a `canvas` element compiled -- and it is a
//! [`WindowRender`]: a desktop's window holds one from the moment it opens,
//! a page's canvas once its device resolved.
//!
//! One frame of a window ([`Framed::draw_frame`]) is the same steps on both:
//! what the elements hold for their slots uploaded, the window kept at its
//! floor, a picture of a take before an edit held back, what the frame reads
//! gathered ([`frame::FrameInputs`]), the frame drawn or captured, and what
//! it came to counted. A shell says what is its platform's: where the
//! window's drawing and hand are, which clocks it reads, what the bus is,
//! and what it does around the frame (a page reads again what it was told
//! to before every frame, and asks for what a frame could not draw after
//! it).

use std::collections::HashMap;

use crate::canvas::CanvasView;
use crate::gpu::Gpu;
use crate::host::BusSource;
use crate::host::Host;
use crate::host::activity::{Count, Reason};
use crate::host::frame::{
    self, Batches, Drawn, Extent, FrameInputs, Readback, SlotAt, SpectrogramSlot, WaveformSlot,
};
use crate::host::gestures::GestureEffect;
use crate::host::graphics::signal::sum::{self, OwedChunk};
use crate::host::graphics::signal::trace::Trace;
use crate::host::live::{self, BusHistory};
use crate::host::parameters::Parameters;
use crate::host::replies::PictureHold;
use crate::host::widget::Widget;
use crate::host::widget::element::{Live, Loaded, SlotKey, SlotKind};
use crate::host::world::World;
use crate::view::Renderers;

use super::{Hand, Slots, SlotsMut};

/// **What a window draws with**: its device, the pipelines and batches of
/// its frame, and what its heavy views are uploaded into.
pub(crate) struct WindowRender {
    pub(crate) gpu: Gpu,
    /// The heavy views' shared pipelines, one set per window.
    pub(crate) renderers: Renderers,
    /// The flat geometry, in the three batches the heavy views go between.
    pub(crate) batches: Batches,
    pub(crate) waveforms: HashMap<SlotAt, WaveformSlot>,
    pub(crate) spectrograms: HashMap<SlotAt, SpectrogramSlot>,
    /// One compiled view per `canvas` widget -- the script's own shader, and
    /// the pipeline it became. Kept for the reason the slots are: it is a GPU
    /// resource of this surface, and rebuilding it per frame would recompile
    /// a shader thirty times a second.
    pub(crate) canvases: HashMap<i32, CanvasView>,
    /// **The chunks of groups' sums its frames did not find kept**, summed
    /// after them while the loop waits ([`Self::fill_sums`]).
    sums_owed: Vec<OwedChunk>,
}

impl WindowRender {
    /// What `gpu` draws a window with, nothing uploaded yet. The pipelines
    /// come first: a spectrogram slot binds its textures against their
    /// layout.
    pub(crate) fn new(gpu: Gpu) -> Self {
        Self {
            renderers: Renderers::new(&gpu.device, gpu.target()),
            batches: Batches::new(&gpu.device, gpu.target()),
            gpu,
            waveforms: HashMap::new(),
            spectrograms: HashMap::new(),
            canvases: HashMap::new(),
            sums_owed: Vec::new(),
        }
    }

    /// **Sums a slice of what its frames left owed** of the groups' sums,
    /// against the slots they read ([`sum::fill_owed`]): the picture drawn
    /// is already right, and what this keeps makes the next draws of it
    /// cheap. Answers whether any is left, for the loop to come back.
    pub(crate) fn fill_sums(&mut self) -> bool {
        if self.sums_owed.is_empty() {
            return false;
        }
        let waveforms = &self.waveforms;
        let take = |owner: i32, key: i64| {
            waveforms
                .get(&(owner, SlotKey(key)))
                .filter(|s| s.view.num_channels() > 0)
                .map(|s| Trace::Data(s.view.data()))
        };
        sum::fill_owed(&mut self.sums_owed, &take, sum::FILL_BUDGET)
    }

    /// Whether its frames left any of the groups' sums owed: what keeps a
    /// page's tick going, where the desktop's loop asks [`Self::fill_sums`].
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn owes_sums(&self) -> bool {
        !self.sums_owed.is_empty()
    }

    /// **A pane went out of sight**: what is of its size on the card goes
    /// until it is drawn again, so a tab behind another costs its data and
    /// no picture.
    pub(crate) fn rest(&mut self) {
        self.gpu.rest();
        self.batches.rest();
    }

    /// The window's framebuffer, never empty.
    pub(crate) fn fb(&self) -> (u32, u32) {
        (self.gpu.config.width.max(1), self.gpu.config.height.max(1))
    }

    pub(crate) fn slots(&self) -> Slots<'_> {
        (&self.waveforms, &self.spectrograms)
    }

    pub(crate) fn slots_mut(&mut self) -> SlotsMut<'_> {
        (&mut self.waveforms, &mut self.spectrograms)
    }

    /// **Uploads whatever `tree` has for its slots** -- the columns a
    /// waterfall just analyzed, the picture an element that got its data
    /// rebuilt -- and only what moved, answering the extents that loaded.
    pub(crate) fn fill_slots(&mut self, tree: &mut Widget) -> Vec<(i32, Extent)> {
        let mut extents = Vec::new();
        frame::fill_slots(
            tree,
            None,
            &self.gpu,
            &self.renderers,
            &mut self.waveforms,
            &mut self.spectrograms,
            &mut extents,
        );
        extents
    }

    /// Puts `data` into slot `at`, answering the extent it loaded
    /// ([`frame::place_in_slot`]).
    pub(crate) fn place(&mut self, at: (i32, SlotKey), data: Loaded) -> Option<usize> {
        frame::place_in_slot(
            data,
            at,
            &self.gpu,
            &self.renderers,
            &mut self.waveforms,
            &mut self.spectrograms,
        )
    }

    /// **A view for every `canvas` element of `tree` that has none**: the
    /// frame only looks one up. A page builds them here, since its device
    /// arrives after the tree and a def can be replaced under a live canvas;
    /// it costs a walk and compiles only what is missing.
    pub(crate) fn top_up_canvases(&mut self, tree: &Widget) {
        for widget in tree.descendants() {
            if let Some(SlotKind::Shader { source }) = widget.kind.needs().slot
                && let Some(id) = widget.id
                && !self.canvases.contains_key(&id)
            {
                self.canvases.insert(
                    id,
                    CanvasView::new(&self.gpu.device, self.gpu.target(), &source),
                );
            }
        }
    }

    /// One frame of `tree` onto the surface ([`frame::render`]).
    fn draw(
        &mut self,
        tree: &Widget,
        inputs: &FrameInputs,
        theme: &clausters_gui_draw::theme::Theme,
        whole: bool,
    ) -> Drawn {
        let drawn = frame::render(
            &mut self.gpu,
            &mut self.renderers,
            &mut self.batches,
            &mut self.waveforms,
            &mut self.spectrograms,
            &mut self.canvases,
            tree,
            inputs,
            theme,
            whole,
        );
        // what the groups' sums did not find kept, this window's to sum
        sum::owe(&mut self.sums_owed, sum::take_owed());
        drawn
    }

    /// One whole frame of `tree` into a texture read back
    /// ([`frame::capture`]).
    fn capture(
        &mut self,
        tree: &Widget,
        inputs: &FrameInputs,
        theme: &clausters_gui_draw::theme::Theme,
    ) -> Result<Readback, String> {
        let read = frame::capture(
            &mut self.gpu,
            &mut self.renderers,
            &mut self.batches,
            &mut self.waveforms,
            &mut self.spectrograms,
            &mut self.canvases,
            tree,
            inputs,
            theme,
        );
        sum::owe(&mut self.sums_owed, sum::take_owed());
        read
    }
}

/// **What one frame of a window reads of its platform**, borrowed at once:
/// the host, the window's drawing (none while a page's device comes up) and
/// hand, the bus it reads and the one its playheads are clocked by, and the
/// rate of what it reads.
pub(crate) struct FrameParts<'a> {
    pub(crate) host: &'a Host,
    pub(crate) render: Option<&'a mut WindowRender>,
    pub(crate) hand: &'a Hand,
    /// The front's bus, which the window reads where it has no source of
    /// its own ([`Host::source_of`]).
    pub(crate) bus: Option<&'a dyn BusSource>,
    /// The bus the playheads are clocked by.
    pub(crate) clock: Option<&'a dyn BusSource>,
    /// The rate of the front's bus, `None` for the bus's own; a window over
    /// a source of its own reads that source's.
    pub(crate) rate: Option<f64>,
}

/// What a front holds for a window that it ticks for, beside its tree.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Held {
    /// Its fed elements have a source to be filled from.
    pub fed: bool,
    /// A gesture timer runs: a tip waiting for the pointer to rest, a held
    /// press.
    pub timer: bool,
    /// A clip is held against an edge.
    pub edge: bool,
    /// A download for it is in flight.
    pub fetching: bool,
    /// A server is attached, which bound widgets are read back from and
    /// node trees asked of.
    pub served: bool,
}

/// **What window `def` ticks for**, the one list every front reads alike:
/// what its tree asks for while it is seen ([`Host::tree_demand`]), a
/// gesture timer, a clip held against an edge, a download in flight, and,
/// while it is seen and a server is attached, a bound widget read back and
/// a node tree queried.
pub(crate) fn ticks_for(host: &Host, def: i32, visible: bool, held: Held) -> Vec<Reason> {
    let mut out = if visible {
        host.tree_demand(def, held.fed)
    } else {
        Vec::new()
    };
    if held.timer {
        out.push(Reason::Timer);
    }
    if held.edge {
        out.push(Reason::EdgeScroll);
    }
    if held.fetching {
        out.push(Reason::Fetching);
    }
    if visible && held.served {
        if host.reads_back(&[def]) {
            out.push(Reason::ReadBack);
        }
        if !host.tree_groups(&[def]).is_empty() {
            out.push(Reason::NodeTree);
        }
    }
    out
}

/// **The frame of a window, over a platform**: where its drawing is, and
/// what the platform does around a frame.
pub(crate) trait Framed: super::leg::ServerLeg + Sized {
    /// Why a capture is refused while the window's device is not up.
    const NO_DEVICE: &'static str;

    /// Window `def`'s drawing, once it has one.
    fn window_render(&self, def: i32) -> Option<&WindowRender>;

    /// What one frame of window `def` reads, or `None` with no window.
    fn frame_parts(&mut self, def: i32) -> Option<FrameParts<'_>>;

    /// The picture each window holds back while a take is edited.
    fn picture_hold(&mut self) -> &mut PictureHold;

    /// The clock a held picture is timed by, in milliseconds.
    fn hold_ms(&self) -> f64;

    /// The clock a frame is timed by, in milliseconds (`/gui_activity`):
    /// read with the window's drawing borrowed, so it reads no front.
    fn frame_ms() -> f64;

    /// Whether frames are drawn at rest, as a capture draws them.
    fn still(&self) -> bool;

    /// **Whatever an element of window `def` has for its slots, uploaded**
    /// before a whole frame draws it.
    fn refresh_window(&mut self, def: i32);

    /// Keeps window `def` from being made smaller than its root's floor,
    /// where the window is the platform's to size.
    fn keep_min_size(&mut self, def: i32, min: Option<(u32, u32)>);

    /// Before any frame of window `def`.
    fn frame_begins(&mut self, _def: i32) {}

    /// Window `def` kept its last frame, its picture held back.
    fn frame_held(&mut self, _def: i32) {}

    /// Window `def` drew a frame that came to `drawn`, in `took`.
    fn frame_counted(&mut self, _def: i32, _drawn: Drawn, _took: std::time::Duration) {}

    /// After a frame of window `def`, its playheads read at `head`.
    fn frame_ends(&mut self, _def: i32, _head: f64) {}

    /// Whether window `def`'s fed elements have a source to be filled
    /// from: the shared segment or the window's own instance natively, the
    /// streams in a page.
    fn reads_fed(&self, def: i32) -> bool;

    /// Whether a download for window `def` is in flight.
    fn fetching(&self, def: i32) -> bool;

    /// What only this platform's loop ticks for, for window `def`: natively
    /// a recording followed and a MIDI port drained, which a page has no
    /// tick for (nothing is mapped, and the browser hands it MIDI).
    fn loop_reasons(&self, _def: i32, _visible: bool) -> Vec<Reason> {
        Vec::new()
    }

    /// **What window `def` ticks for**, as `/gui_activity` reports it:
    /// [`ticks_for`] over what this front holds for it, and what only the
    /// platform's loop holds ([`Framed::loop_reasons`]).
    fn ticks_for(&self, def: i32, visible: bool) -> Vec<Reason> {
        let held = Held {
            fed: self.reads_fed(def),
            timer: self.hand(def).is_some_and(|hand| hand.gestures.pending()),
            edge: self.edge_scrolling(def),
            fetching: self.fetching(def),
            served: self.host().server().is_some(),
        };
        let mut out = ticks_for(self.host(), def, visible, held);
        out.extend(self.loop_reasons(def, visible));
        out
    }

    /// **One frame of window `def`**: onto its surface, or -- `capture` --
    /// into a texture read back, which is always a whole one. Answers the
    /// capture's picture, or `None` for a frame drawn (or held back, or
    /// with no window to draw).
    fn draw_frame(&mut self, def: i32, capture: bool) -> Option<Result<Readback, String>> {
        self.frame_begins(def);
        // **A view that follows the cursor is moved by the frame**, with the
        // clocks it draws the cursor by, so the cursor stands where the
        // follow puts it ([`Host::follow_frame`])
        let clocks = {
            let parts = self.frame_parts(def)?;
            parts.host.head_clocks(def, parts.clock)
        };
        if !capture {
            let moved = self.host_mut().follow_frame(def, &clocks);
            if let Some(render) = self.window_render(def) {
                for effect in &moved {
                    match effect {
                        GestureEffect::Redraw(id) if *id == def => render.batches.want_whole(),
                        GestureEffect::Scroll(id) if *id == def => render.batches.want_scroll(),
                        _ => {}
                    }
                }
            }
        }
        // **the times that are an axis' own stand where its marks do**, by
        // the clocks this frame draws the cursor by
        if self.host_mut().stand_times(def, &clocks)
            && let Some(render) = self.window_render(def)
        {
            render.batches.want_parts();
        }
        // What this frame was asked for: the window's picture, or only what
        // moves over the one it kept. A window with nothing to draw with has
        // kept nothing.
        let whole = capture
            || self
                .window_render(def)
                .is_none_or(|render| render.batches.whole_wanted());
        // Whatever an element has for its slot reaches the card before the
        // frame that draws it -- a window with nothing live in it never
        // ticks, and a set that drew a widget's parts may have changed it.
        if whole
            || self
                .window_render(def)
                .is_some_and(|render| render.batches.parts_wanted())
        {
            self.refresh_window(def);
        }
        if whole {
            // the window is never made smaller than its root's floor
            let min = self.host().window_min_px(def);
            self.keep_min_size(def, min);
        }
        // a picture of the take before an edit is not drawn on its axis
        if whole && !capture {
            let stale = crate::host::replies::Front::draws_stale_picture(self, def);
            let now = self.hold_ms();
            if self.picture_hold().keeps(def, stale, now) {
                self.frame_held(def);
                return None;
            }
            if stale {
                crate::host::replies::Front::let_go_of_other_takes(self, def);
            }
        }
        // what opens over the window comes in on the front's clock; a
        // capture draws it standing and leaves its coming in alone
        let still = capture || self.still();
        let now = self.now_ms();
        if !still {
            self.host_mut().entrance_begin(def, now, false);
        }
        let fb = self.fb(def);
        let parts = self.frame_parts(def)?;
        let host = parts.host;
        let tree = host.window_def(def)?;
        let own = host.source_of(def);
        let front = parts
            .bus
            .map(|bus| (bus, parts.rate.unwrap_or_else(|| bus.sample_rate())));
        let read = window_source(own.as_deref(), front);
        let bus = read.map(|(bus, _)| bus);
        let clocks = host.head_clocks(def, parts.clock);
        let head = clocks.window;
        // Held for the length of the frame it feeds: the log is the host's,
        // and a front that copied it would be a second log.
        let statuses = host.statuses();
        let inputs = FrameInputs {
            clipboard: Some(&host.clipboard),
            selected: host.window_selected(def),
            metrics: host.metrics_for(def),
            world: World {
                bus,
                node_trees: host.node_trees(),
                server_attached: host.server().is_some(),
                sample_rate: read.map_or(parts.rate.unwrap_or(0.0), |(_, rate)| rate),
                clocks,
                cursor: parts.hand.cursor,
                timelines: host.timelines(),
            },
            focused: host.focused().filter(|(d, _)| *d == def).map(|(_, id)| id),
            ring: host.focus_ring(def),
            header: host.header_place(def, fb.0, fb.1),
            // What this window's drag is holding: while one is in flight the
            // grips are its own and nothing else lights up.
            grab: parts.hand.gestures.grab(),
            // a dock's footer says what the pane with the keyboard would
            status: statuses.get(&host.status_voice(def)),
            status_hidden: Some(host.status_hidden()),
            status_sections: host.status_sections(def),
            status_progress: host.status_progress(def),
            status_reading: host.status_reading(def),
            status_away: host.status_away(def),
            popups: host.popups(def),
            float: host.floating_area(def),
            caret: host.caret_shown(def, now),
            entrance: if still { None } else { host.entrance(def) },
            damage: host.damage(def),
        };
        let Some(render) = parts.render else {
            return capture.then(|| Err(Self::NO_DEVICE.into()));
        };
        // A frame of what moves alone draws no view it did not already have.
        if whole {
            render.top_up_canvases(tree);
        }
        if capture {
            return Some(render.capture(tree, &inputs, &host.theme));
        }
        let started = Self::frame_ms();
        let drawn = render.draw(tree, &inputs, &host.theme, whole);
        let cost = matches!(
            drawn,
            Drawn::Whole | Drawn::Live | Drawn::Scroll | Drawn::Parts
        )
        .then(|| render.batches.cost());
        let reading = matches!(drawn, Drawn::Whole).then(|| render.batches.reading.clone());
        drop(statuses);
        // **a dock's footer follows the pane whose bar it is**: what this
        // frame said there, the footer draws when it moved
        if let Some(reading) = reading {
            self.host().set_reading(def, reading);
        }
        self.host().status_drawn(def);
        // what was marked changed is in the picture now
        if matches!(drawn, Drawn::Whole | Drawn::Parts | Drawn::Scroll) {
            self.host_mut().damage_drawn(def);
        }
        if self.host().status_away(def) {
            for footer in self.host().status_footers() {
                if self.host().status_moved(footer) && self.window_open(footer) {
                    self.redraw(footer);
                }
            }
        }
        let took =
            std::time::Duration::from_secs_f64((Self::frame_ms() - started).max(0.0) / 1000.0);
        if !still {
            self.host_mut()
                .entrance_end(def, matches!(drawn, Drawn::Whole));
        }
        self.frame_counted(def, drawn, took);
        let counted = match drawn {
            Drawn::Whole => Some(Count::Whole(took)),
            Drawn::Live => Some(Count::Live(took)),
            Drawn::Scroll => Some(Count::Scroll(took)),
            Drawn::Parts => Some(Count::Parts(took)),
            Drawn::Still => Some(Count::Still),
            Drawn::Owed => None,
        };
        if let Some(what) = counted {
            self.host_mut().count(def, what);
        }
        if let Some(cost) = cost {
            self.host_mut().count(def, Count::Cost(cost));
        }
        if self.host().asks_next_frame(def, drawn) && self.window_open(def) {
            self.redraw_live(def);
        }
        // a part still coming in asks for the next frame at the display's
        // pace, and one standing asks for none
        let now = self.now_ms();
        if self.host().entering(now).contains(&def) {
            self.redraw(def);
        }
        self.frame_ends(def, head);
        None
    }
}

/// **What window `def` reads, and at what rate**: its own source where it
/// has one (an application's engine, [`Host::source_of`]), at that
/// source's rate, and the front's bus otherwise, at the front's. The one
/// rule a window's frame and its tick read by, on both fronts.
fn window_source<'a>(
    own: Option<&'a dyn BusSource>,
    front: Option<(&'a dyn BusSource, f64)>,
) -> Option<(&'a dyn BusSource, f64)> {
    match own {
        Some(own) => Some((own, own.sample_rate())),
        None => front,
    }
}

/// **Window `def`'s live tick**, over what it reads ([`window_source`]):
/// `front` is the front's bus and the rate it says. `None` where the host
/// holds no tree for it.
pub(crate) fn tick_window(
    host: &mut Host,
    def: i32,
    histories: &mut HashMap<i32, BusHistory>,
    front: Option<(&dyn BusSource, f64)>,
    dt: f64,
) -> Option<live::Moved> {
    let own = host.source_of(def);
    host.passes_begun(
        def,
        window_source(own.as_deref(), front).map(|(bus, _)| bus),
    );
    let ticked = host.tree_ticked(def)?;
    Some(tick_live(
        ticked,
        histories,
        window_source(own.as_deref(), front),
        dt,
    ))
}

/// **One window's live tick**: what its retained buses keep, read off
/// `source` at `rate`, then what moves in its tree. With no source nothing
/// is read, and what moves on its own -- an indeterminate progress bar --
/// still moves. Answers what moved, by the layer it is drawn on.
fn tick_live(
    (tree, parameters): (&mut Widget, &mut Parameters),
    histories: &mut HashMap<i32, BusHistory>,
    source: Option<(&dyn BusSource, f64)>,
    dt: f64,
) -> live::Moved {
    let Some((source, rate)) = source else {
        return live::tick_tree(
            tree,
            &Live {
                bus: None,
                sample_rate: 0.0,
                dt,
                histories,
            },
        );
    };
    let window = live::retention_window(rate, source.window_limit());
    live::update_retention(
        tree,
        rate,
        window,
        |bus, out| source.read_bus_at(bus, out),
        histories,
    );
    let mut moved = parameters.tick(tree, source);
    moved |= live::tick_tree(
        tree,
        &Live {
            bus: Some(source),
            sample_rate: rate,
            dt,
            histories,
        },
    );
    moved
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::guidef::GuiNode;
    use serde_json::json;

    /// **A window read back and showing a node tree says it ticks for
    /// both**, while it is seen and a server is attached -- on every front,
    /// since they read the one list.
    #[test]
    fn a_bound_widget_and_a_node_tree_are_ticked_for_where_they_are_asked() {
        let mut host = Host::new();
        let tree = json!({"type": "window", "children": [
            {"id": 11, "type": "slider", "bind": ["/node_set", 1000, "freq"]},
            {"id": 12, "type": "nodes", "group": 1},
        ]});
        host.define(1, serde_json::from_value::<GuiNode>(tree).unwrap());
        let served = Held {
            served: true,
            ..Held::default()
        };
        assert_eq!(
            ticks_for(&host, 1, true, served),
            [Reason::ReadBack, Reason::NodeTree]
        );
        assert!(ticks_for(&host, 1, false, served).is_empty(), "unseen");
        assert!(
            ticks_for(&host, 1, true, Held::default()).is_empty(),
            "no server"
        );
        let held = Held {
            timer: true,
            fetching: true,
            ..Held::default()
        };
        assert_eq!(
            ticks_for(&host, 1, false, held),
            [Reason::Timer, Reason::Fetching],
            "what a front holds is ticked for, seen or not"
        );
    }
}
