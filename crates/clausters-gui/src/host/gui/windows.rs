//! Window lifecycle: opening a window for a window-rooted GuiDef (GPU bring-up,
//! building the heavy-view slots, mapping bulk resources), and the three ways a
//! window goes away (protocol close, user close, standalone quit).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use clausters_core::wire::osc::{OscMessage, OscType};
use tracing::{info, warn};
use winit::dpi::{LogicalSize, PhysicalSize};
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowAttributes};

use crate::canvas::CanvasView;
use crate::gpu::Gpu;
use crate::host::elements::signal;
use crate::host::frame::{self, SlotAt, SpectrogramSlot, WaveformSlot};
use crate::host::native::bulk::MmapLoader;
use crate::host::widget::Widget;
use crate::host::widget::element::SlotKey;
use crate::host::widget::element::{Bulk, Loaded, SlotKind};
use crate::host::{BulkLoader, ClientId, GUI_CLOSED};
use crate::spectrogram::Stft;
use crate::view::Renderers;

use super::app::{App, WindowState};
use super::{Loop, NODETREE_POLL, PLACEHOLDER_ORIGIN};
use crate::host::front::device::SurfaceOf;
use crate::host::front::dock::Docked;
use crate::host::front::window::WindowRender;
use crate::host::front::{Front, Hand};

/// What a `/gui_def` builds for a window that already exists: the bulk slots,
/// the canvases, and the buffer references its fetches will fill. Named because
/// the four travel together out of one call and a bare tuple of maps says
/// nothing about which is which.
type DefResources = (
    HashMap<SlotAt, WaveformSlot>,
    HashMap<SlotAt, SpectrogramSlot>,
    HashMap<i32, CanvasView>,
    Vec<(i32, i32, bool)>,
);

/// What a window carries when it opens again elsewhere (into or out of the
/// dock): its owner, its hand and its bus histories.
pub(super) type Carried = (ClientId, Hand, HashMap<i32, crate::host::live::BusHistory>);

impl App {
    /// Opens the window a window-rooted GuiDef asks for -- **or brings the one
    /// it already has up to the new tree**.
    ///
    /// Every `/gui_def` over a window root ends here, and most of them are
    /// *re*-defines: a structural edit, an aggregate expanded, a second view
    /// answering an edit made in the first. Destroying the OS window and
    /// creating another one for those is not a redraw, it is a window that
    /// closes and reopens -- it loses its place on the desktop, its size, its
    /// focus and a frame's worth of GPU bring-up, and it does it under a hand
    /// that may be in another window entirely.
    ///
    /// So a redefine **keeps the shell**: the window, its surface, its
    /// renderers and painters, where the pointer is and which modifiers are
    /// down. What is rebuilt is what belongs to the *def* -- the bulk slots, the
    /// canvases, the pending fetches -- which is exactly what the browser front
    /// has always done with its canvas (`clear_def_state`, then build the
    /// resources again). The two are one host compiled twice, so they do this
    /// the same way.
    ///
    /// The title follows the new tree; the **size does not**. A declared size is
    /// what a window opens at, and re-imposing it on every redefine would take
    /// back a size the person had chosen with the mouse.
    ///
    /// One waiting for a device ([`super::device`]) is left waiting: it opens
    /// with the tree it finds then.
    pub(super) fn open_window(&mut self, lp: Loop, id: i32, origin: ClientId) {
        if !self.dark.holds(id) {
            self.open_on(lp, id, origin, None);
        }
    }

    /// [`open_window`](Self::open_window), on `given` where the window has a
    /// device already.
    pub(super) fn open_on(&mut self, lp: Loop, id: i32, origin: ClientId, given: Option<Gpu>) {
        // Read the window metadata, releasing the host borrow before mutating
        // and before re-borrowing the tree for the waveforms.
        let Some(title) = self.host.window_title(id) else {
            return; // freed between the effect and now, or not a window
        };
        // What it asks for: its declared size, or its content's where it hugs.
        let Some((width, height)) = self.host.window_size(id) else {
            return;
        };

        // Rebuild semantics either way: a fetch in flight would fill a tree
        // that is no longer there.
        self.fetches.drop_def(id);

        let mut held = self.windows.remove(&id);
        let opened = held.is_some();
        // What a redefine may keep of the pictures: the slots, and what each
        // view read.
        let pictures = held.as_mut().map(|ws| {
            (
                std::mem::take(&mut ws.render.waveforms),
                std::mem::take(&mut ws.render.spectrograms),
                std::mem::take(&mut ws.reads),
            )
        });
        let (mut render, mut state) = match held {
            Some(ws) => {
                if let Some(window) = ws.render.gpu.window() {
                    window.set_title(&title);
                }
                ws.repaint();
                let carried = (ws.origin, ws.hand, ws.histories);
                (ws.render, Some(carried))
            }
            None => {
                let gpu = match lp {
                    _ if let Some(gpu) = given => gpu,
                    // a pane of the dock, on its device, or -- taken out of
                    // it -- a floating panel's
                    _ if self.host.dock => {
                        let gpu = if self.shells.undocked.contains(&id) {
                            self.open_float(lp, id, (width, height))
                        } else {
                            self.open_pane(lp, id)
                        };
                        let Some(gpu) = gpu else {
                            return;
                        };
                        gpu
                    }
                    Loop::Shown(event_loop) => {
                        let Some(gpu) = self.show_window(event_loop, id, &title, (width, height))
                        else {
                            return;
                        };
                        gpu
                    }
                    // **A window drawn and never shown**: the size it declared,
                    // at the headless scale (one, unless told otherwise),
                    // since there is no display to measure it by -- and a
                    // capture of it is the window's own pixels.
                    Loop::Headless(_) => {
                        let scale = self.host.headless_scale.max(0.5);
                        self.host.set_ui_scale(id, scale);
                        let px = |v: u32| (v as f32 * scale).round() as u32;
                        let (w, h) = self
                            .host
                            .window_size_px(id)
                            .unwrap_or((px(width), px(height)));
                        match self.device_for(SurfaceOf::Window(id), None, (w, h)) {
                            Ok(gpu) => gpu,
                            Err(e) => return warn!("gui_def {id}: cannot start the GPU: {e}"),
                        }
                    }
                };
                if gpu.is_pane() {
                    info!(
                        "gui_def {id}: opened window \"{title}\" as a pane at {}x{}",
                        gpu.config.width, gpu.config.height
                    );
                } else if gpu.window().is_none() {
                    info!(
                        "gui_def {id}: opened window \"{title}\" offscreen at {}x{} on {}",
                        gpu.config.width, gpu.config.height, gpu.adapter
                    );
                }
                // a window moving into or out of the dock keeps its state
                (WindowRender::new(gpu), self.carried.remove(&id))
            }
        };

        let (mut waveforms, mut spectrograms, canvases, buffer_refs) =
            self.load_def_resources(id, &render.gpu, &render.renderers);
        if opened {
            info!("gui_def {id}: redefined window \"{title}\" in place");
        }
        if let Some((old_waveforms, old_spectrograms, before)) = pictures {
            let _ = frame::carry_slots(&before, &buffer_refs, old_waveforms, &mut waveforms);
            frame::carry_spectrograms(&before, &buffer_refs, old_spectrograms, &mut spectrograms);
            // the new tree's views span what the pictures they kept span
            for (wid, total) in frame::take_totals(&waveforms, &spectrograms) {
                self.host.set_take_total(wid, total);
            }
        }
        let reads = frame::reads_of(&buffer_refs);
        render.waveforms = waveforms;
        render.spectrograms = spectrograms;
        render.canvases = canvases;

        // A window that has just opened has not been pointed at yet, which is
        // *no cursor* rather than a cursor at the origin.
        let (origin, mut hand, histories) =
            state
                .take()
                .unwrap_or((origin, Hand::default(), HashMap::new()));
        // the shape is set anew on the window it opens as
        hand.shown_pointer = crate::host::pointer::Pointer::Default;
        self.windows.insert(
            id,
            WindowState {
                render,
                origin,
                hand,
                histories,
                frames: super::app::FrameTally::default(),
                occluded: false,
                asked: Default::default(),
                reads,
                min_px: None,
            },
        );
        if let Some(ws) = self.windows.get(&id) {
            ws.repaint();
        }
        // Kick off fetches for any waveform that references a server buffer.
        let draws_a_buffer = !buffer_refs.is_empty();
        self.start_buffer_fetches(id, buffer_refs);
        // A window drawing a server buffer registers too: `/buffer_touched` is
        // how it hears that another peer edited the samples under it, and it
        // rides the same `/server_notify` the node tree uses.
        if draws_a_buffer && self.host.server().is_some() {
            self.ensure_notify();
        }
        // A node-tree view drives the client leg: register for notifications and
        // query at once, so it shows the tree without waiting for the first poll.
        if self
            .host
            .window_def(id)
            .is_some_and(crate::host::node_trees::shows_node_tree)
            && self.host.server().is_some()
        {
            self.ensure_notify();
            self.requery_node_trees(&[id]);
            self.next_query = Instant::now() + NODETREE_POLL;
        }
    }

    /// **An OS window for def `id`**, and the GPU drawing into it: created at
    /// its declared logical size, told its display's scale, and sized again
    /// once the size table resolved at that scale -- what a window on the
    /// screen is, and an offscreen one is not.
    fn show_window(
        &mut self,
        event_loop: &dyn ActiveEventLoop,
        id: i32,
        title: &str,
        (width, height): (u32, u32),
    ) -> Option<Gpu> {
        let attrs = WindowAttributes::default()
            .with_title(title.to_string())
            .with_surface_size(LogicalSize::new(width as f64, height as f64));
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::<dyn Window>::from(w),
            Err(e) => {
                warn!("gui_def {id}: cannot create window: {e}");
                return None;
            }
        };
        let winit_id = window.id();
        // The window's UI scale, the one platform reading the host
        // cannot make itself: the shell writes it, the core resolves its
        // size table once and the wire's logical lengths land on this
        // display's pixels.
        let ui_scale = window.scale_factor();
        self.host.set_ui_scale(id, ui_scale as f32);
        // A hugging window was sized before it had a scale, and the
        // resolved table snaps its roles to whole pixels -- so on a
        // fractional scale the estimate is a pixel or two under what the
        // layout is about to draw. Ask again now that the table is the
        // one the layout will use.
        if let Some((w, h)) = self.host.window_size_px(id) {
            let _ = window.request_surface_size(PhysicalSize::new(w, h).into());
        }
        let gpu = match self.device_for(SurfaceOf::Window(id), Some(window), (width, height)) {
            Ok(gpu) => gpu,
            Err(e) => {
                warn!("gui_def {id}: cannot start the GPU: {e}");
                return None;
            }
        };
        self.by_winit.insert(winit_id, id);
        // The scale is in the line because it is the one thing about a
        // window nobody can read off a screenshot: a desktop that
        // ignores what was asked of it (an X11-only override under
        // Wayland, say) looks exactly like a host that ignored it.
        info!(
            "gui_def {id}: opened window \"{title}\" at scale {ui_scale} on {}",
            gpu.adapter
        );
        Some(gpu)
    }

    /// The **def's** own resources, built against a window's GPU: the bulk
    /// slots, the canvases and the buffer references a fetch will fill.
    ///
    /// Separate from the shell because a redefine rebuilds exactly this and
    /// keeps everything else -- which is what makes a redefine a redraw rather
    /// than a window closing and opening again.
    fn load_def_resources(&mut self, id: i32, gpu: &Gpu, renderers: &Renderers) -> DefResources {
        let mut waveforms = HashMap::new();
        let mut spectrograms = HashMap::new();
        let mut buffer_refs = Vec::new();
        let mut canvases = HashMap::new();
        if let Some(tree) = self.host.window_def_mut(id) {
            load_bulk(
                tree,
                None,
                false,
                gpu,
                renderers,
                &mut BulkOut {
                    waveforms: &mut waveforms,
                    spectrograms: &mut spectrograms,
                    buffers: &mut buffer_refs,
                },
            );
        }
        if let Some(tree) = self.host.window_def(id) {
            collect_canvases(tree, gpu, &mut canvases);
        }
        // ...and whatever the elements themselves hold goes up through the same
        // door the tick uses: an element with inline samples fills its slot
        // here, on the window's first frame rather than on its second. The
        // device may be new, so the tree is told that whatever it handed a
        // previous one is gone with it.
        let mut extents = Vec::new();
        if let Some(tree) = self.host.window_def_mut(id) {
            frame::slots_dropped(tree);
            frame::fill_slots(
                tree,
                None,
                gpu,
                renderers,
                &mut waveforms,
                &mut spectrograms,
                &mut extents,
            );
        }
        self.host.apply_extents(extents);
        // Register each loaded view's data extent with its navigation group
        // (the group timeline spans the longest member).
        // **The widget's own picture registers its extent**, not a body's: the
        // group's span is what its members show, and a box inside a view spans
        // the view rather than the axis.
        for (wid, total) in frame::take_totals(&waveforms, &spectrograms) {
            self.host.set_take_total(wid, total);
        }
        (waveforms, spectrograms, canvases, buffer_refs)
    }

    /// **Serves whatever this window's elements were told to read again** -- a
    /// take whose owner answered an edit with `reload`, which is what an undo
    /// over a server buffer is.
    ///
    /// The pass the `reload` prop's own comment always promised and never had.
    /// It runs before every repaint, beside the slot refresh, and it costs a
    /// walk and nothing else on a window where nothing asked: `wants_reload`
    /// answers `None` for every element that was told nothing, and answers once
    /// for one that was.
    pub(super) fn reload_bulk_for(&mut self, def_id: i32) {
        let mut waveforms = HashMap::new();
        let mut spectrograms = HashMap::new();
        let mut buffer_refs = Vec::new();
        // Disjoint field borrows: the tree is the host's, the GPU the window's.
        let Some(ws) = self.windows.get(&def_id) else {
            return;
        };
        let (gpu, renderers) = (&ws.render.gpu, &ws.render.renderers);
        // a walk that loads nothing changes nothing drawn
        if let Some(tree) = self.host.tree_unmarked(def_id) {
            load_bulk(
                tree,
                None,
                true,
                gpu,
                renderers,
                &mut BulkOut {
                    waveforms: &mut waveforms,
                    spectrograms: &mut spectrograms,
                    buffers: &mut buffer_refs,
                },
            );
        }
        if waveforms.is_empty() && spectrograms.is_empty() && buffer_refs.is_empty() {
            return;
        }
        self.host.damage_whole(def_id);
        if let Some(ws) = self.windows.get(&def_id) {
            frame::reread_spectrograms(&ws.render.spectrograms, &buffer_refs);
        }
        // A resource that resolved locally lands in the slot it was routed to,
        // replacing the picture the window was still holding -- which is the
        // half of the bug that made the window *look* right while the element
        // behind it held nothing.
        if let Some(ws) = self.windows.get_mut(&def_id) {
            for (at, slot) in waveforms {
                if at.1 == SlotKey::SELF {
                    self.host.set_take_total(at.0, slot.view.total_samples());
                }
                ws.render.waveforms.insert(at, slot);
            }
            for (at, slot) in spectrograms {
                if at.1 == SlotKey::SELF {
                    self.host.set_take_total(at.0, slot.total_samples());
                }
                ws.render.spectrograms.insert(at, slot);
            }
            ws.reads.extend(frame::reads_of(&buffer_refs));
        }
        self.start_buffer_fetches(def_id, buffer_refs);
    }

    /// **Window `id` moves into the dock (`into`) or out of it** into a
    /// window of its own: its GPU state goes with the surface it drew on, and
    /// it opens again where it goes -- the def, the state the host holds of
    /// it (its view, its selection) and what it carries ([`Carried`]) as they
    /// were, its pictures read again.
    pub(super) fn move_window(&mut self, lp: Loop, id: i32, into: bool) -> Result<(), String> {
        if !self.host.dock {
            return Err("this host has no dock".into());
        }
        // a window moves into the dock only from out of it, and out only
        // from in it
        if self.shells.is_pane(id) == into {
            return Err(if into {
                format!("window {id} is a pane already")
            } else {
                format!("window {id} is not a pane")
            });
        }
        let ws = self
            .windows
            .remove(&id)
            .ok_or_else(|| format!("no window {id}"))?;
        if let Some(window) = ws.render.gpu.window() {
            self.by_winit.remove(&window.id());
        }
        let origin = ws.origin;
        self.carried.insert(
            id,
            (
                ws.origin,
                // the pointer is somewhere else in a window that opens
                Hand {
                    cursor: None,
                    ..ws.hand
                },
                ws.histories,
            ),
        );
        self.fetches.drop_def(id);
        if into {
            self.shells.undocked.remove(&id);
        } else {
            self.shells.undocked.insert(id);
        }
        // out of the dock, or out of its floating panel
        self.unplace_pane(id);
        self.open_window(lp, id, origin);
        self.carried.remove(&id);
        if self.windows.contains_key(&id) {
            info!(
                "gui_def {id}: {}",
                if into {
                    "put back in the dock"
                } else {
                    "taken out of the dock"
                }
            );
            Ok(())
        } else {
            Err(format!("window {id} could not open again"))
        }
    }

    pub(super) fn drop_window(&mut self, id: i32) {
        self.shells.undocked.remove(&id);
        self.carried.remove(&id);
        // **Closing lets go of what the window ticked for**: its def may stay
        // with the host until its owner frees it, and nothing is done for it
        // meanwhile.
        self.host.set_demand(id, Vec::new(), false, 0);
        if let Some(ws) = self.windows.remove(&id)
            && let Some(window) = ws.render.gpu.window()
        {
            self.by_winit.remove(&window.id());
        }
        if let Some(window) = self.dark.close(id) {
            self.by_winit.remove(&window);
        }
        self.unplace_pane(id);
        // what it was left as is kept as it closes
        self.host.remember_window(id);
        self.host.remembered.save();
        // Drop any pending buffer wants this window had, so a finished fetch does
        // not try to fill a window that is gone (or being rebuilt).
        self.fetches.drop_def(id);
    }

    /// User-initiated close: tell the script, then drop the window. A standalone
    /// window has the placeholder origin (UDP port 0) -- there is no script to
    /// notify, so the `/gui_closed` is skipped (sending to port 0 fails with
    /// EINVAL).
    /// [`close_by_user`](Self::close_by_user), for a window a quit closes
    /// with every other.
    pub(super) fn close_all_by_user(&mut self, id: i32) {
        if self.windows.contains_key(&id) || self.dark.holds(id) {
            self.close_by_user(id);
        }
    }

    fn close_by_user(&mut self, id: i32) {
        let origin = self.windows.get(&id).map(|ws| ws.origin);
        if let Some(origin) = origin.or_else(|| self.dark.origin(id))
            && origin != PLACEHOLDER_ORIGIN
        {
            self.send(
                origin,
                OscMessage {
                    addr: GUI_CLOSED.into(),
                    args: vec![OscType::Int(id)],
                },
            );
        }
        // an application's window is the application's to let go
        self.host.closed_by_user(id);
        self.drop_window(id);
    }

    /// Closes a window on user request, and quits the app once the last window is
    /// gone in standalone mode -- so the embedded audio server is dropped (and
    /// `/server_quit`ed) rather than left running with no window. A script-driven host
    /// stays alive (the script may open another window); only standalone exits.
    ///
    /// **A window whose owner asks first is not closed here** (`ask_close`):
    /// the owner is told, and frees it once nothing is left to lose.
    ///
    /// **One waiting for a device stays**: what its owner would ask, about
    /// changes not saved, cannot be drawn.
    pub(super) fn user_close(&mut self, id: i32, lp: Loop) {
        if self.dark.holds(id) {
            return;
        }
        if let Some(ctx) = self.window_ctx(id)
            && let Some(ws) = self.windows.get_mut(&id)
            && let Some(effects) = ws.hand.gestures.close(&mut self.host, &ctx)
        {
            self.apply_gesture_effects(effects);
            return;
        }
        // the windows that depend on it close with it
        for dependent in self.host.take_dependents(id) {
            self.close_by_user(dependent);
        }
        self.close_by_user(id);
        if self.standalone && self.none_open() {
            lp.exit();
        }
    }
}

/// **Resolves every declared bulk resource** in one walk, and routes what came
/// back the way the declaration says: into the element's **GPU slot** when it
/// claimed one, into the element itself when it did not, and onto the deferred
/// `buffer_refs` list when the resource is a server buffer the client leg has to
/// ask for.
///
/// Nothing here knows what a signal is. Two walks used to: this one matched the
/// arm and re-derived from a presentation whether an element's file became a
/// peak pyramid or a set of analyses, while a second one (`load_element_bulk`)
/// already asked the declaration for everything mesh-drawn. They are one now,
/// and the fork is `Needs::slot` -- the same one the page forks on
/// (`host::web::bulk`, which this build does not compile), so a resource that
/// lands in a lane natively
/// lands in the same place in a browser.
///
/// The id a load is keyed by is the **owner's**: a clip's body carries none, so
/// the walk carries the nearest id above it down, which a flat `descendants`
/// pass could not.
/// Where a bulk walk puts what it resolves: the two slot maps, and the server
/// buffers it can only ask another process for.
///
/// One struct because the walk carries them together through every level of
/// the tree and hands them back to one caller -- three out-params threaded
/// through a recursion is the same thing spelled longer.
struct BulkOut<'a> {
    waveforms: &'a mut HashMap<SlotAt, WaveformSlot>,
    spectrograms: &'a mut HashMap<SlotAt, SpectrogramSlot>,
    /// `(widget_id, bufnum, shape_only)` -- the deferred half.
    buffers: &'a mut Vec<(i32, i32, bool)>,
}

fn load_bulk(
    widget: &mut Widget,
    owner: Option<i32>,
    again: bool,
    gpu: &Gpu,
    renderers: &Renderers,
    out: &mut BulkOut<'_>,
) {
    let owner = widget.id.or(owner);
    // Two questions, one routing. `again` asks only the widgets that were
    // **told** their resource moved (`Element::wants_reload`, which clears the
    // ask); otherwise it is every widget that wants anything, which is what a
    // window being built or redefined asks.
    let want = if again {
        widget.kind.wants_reload()
    } else {
        widget.kind.needs().bulk
    };
    let needs_slot = widget.kind.needs().slot.is_some();
    // **The plural asker.** An element drawing several server buffers names
    // them all when the window is built, and on a repaint only the ones it has
    // not asked for yet: every take on every frame re-mapped and re-summarized
    // each one per repaint.
    if let Some(id) = owner {
        let takes = widget
            .kind
            .as_samples_mut()
            .map(|el| el.ask_takes(!again))
            .unwrap_or_default();
        for bufnum in takes {
            out.buffers.push((id, bufnum, false));
        }
    }
    if let (Some(id), Some(want)) = (owner, want) {
        match want {
            // A server buffer names no local file: the leg fetches it, and the
            // reply lands through the same routing this walk does.
            Bulk::Buffer(bufnum) => out.buffers.push((id, bufnum, false)),
            // A take being recorded into: the leg asks for its shape and
            // builds an empty summary, and the overview fills it.
            Bulk::Recording { buffer, .. } => out.buffers.push((id, buffer, true)),
            want => {
                if let Some(loaded) = resolve_bulk(&want) {
                    if needs_slot {
                        // The picture goes to the slot, and whatever of it is
                        // *samples* stays with the element that named it.
                        frame::keep_data(widget, &loaded);
                        frame::place_in_slot(
                            loaded,
                            (id, SlotKey::SELF),
                            gpu,
                            renderers,
                            out.waveforms,
                            out.spectrograms,
                        );
                    } else {
                        widget.kind.take_bulk(loaded);
                    }
                }
            }
        }
    }
    for child in &mut widget.children {
        load_bulk(child, owner, again, gpu, renderers, out);
    }
}

/// Builds a [`CanvasView`] (compiling the user shader) for every `canvas` in the
/// tree, keyed by widget id.
fn collect_canvases(tree: &Widget, gpu: &Gpu, out: &mut HashMap<i32, CanvasView>) {
    for widget in tree.descendants() {
        if let Some(SlotKind::Shader { source }) = widget.kind.needs().slot
            && let Some(id) = widget.id
        {
            out.insert(id, CanvasView::new(&gpu.device, gpu.target(), &source));
        }
    }
}

/// Maps one declared resource with the native loader. A `Buffer` resolves to
/// nothing here -- it is the client leg's, and the reply lands the same way.
fn resolve_bulk(want: &Bulk) -> Option<Loaded> {
    match want {
        Bulk::PeakCache(cache) => MmapLoader
            .waveform(Some(cache), None, 1, signal::DEFAULT_BASE_BUCKET)
            .map(|d| Loaded::Peaks(Arc::new(d))),
        Bulk::Peaks {
            path,
            channels,
            base_bucket,
        } => MmapLoader
            .waveform(None, Some(path), *channels, *base_bucket)
            .map(|d| Loaded::Peaks(Arc::new(d))),
        Bulk::Samples { path, channels } => MmapLoader
            .plot_samples(path, *channels)
            .map(Loaded::Samples),
        Bulk::StftCache(cache) => match MmapLoader
            .file_bytes(cache)
            .and_then(|bytes| Stft::from_bytes(&bytes))
        {
            Some(stft) => Some(Loaded::Stfts(vec![stft])),
            None => {
                warn!("spectrogram: cannot parse STFT cache {}", cache.display());
                None
            }
        },
        Bulk::Stft {
            path,
            channels,
            window_size,
            hop,
            wintype,
            sample_rate,
        } => MmapLoader.raw_channels(path, *channels).map(|split| {
            let stfts = frame::stft_channels(split, (*window_size, *hop, *wintype), *sample_rate);
            let frames: usize = stfts.iter().map(|s| s.n_frames()).sum();
            info!(
                "spectrogram: analyzed {} ({} frame(s), no OSC)",
                path.display(),
                frames
            );
            Loaded::Stfts(stfts)
        }),
        // A server buffer is the leg's: it names no local resource, and the
        // walk above never brings one here.
        Bulk::Buffer(_) | Bulk::Recording { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    /// **A redefine must never destroy the window it is redefining**, and this
    /// is the one place that could make it do so again.
    ///
    /// The rule cannot be checked by running the front -- it needs an event loop
    /// and a GPU adapter, so nothing in a test suite ever reaches
    /// [`App::open_window`]. What *can* be checked is that the one call which
    /// makes a window go away is not in it, which is exactly how the bug was
    /// written the first time: `open_window` began with `drop_window(id)` and a
    /// fresh `create_window`, so every structural edit closed the window and
    /// opened another one. The browser front never did this (it keeps its
    /// canvas and rebuilds the def's state), and two fronts of one host
    /// behaving differently is a defect by the standing rule.
    ///
    /// A source check rather than a behavioural one is the same trade
    /// `crates/clausters-checks/tests/bindings.rs` makes for the binding tables: what the compiler
    /// cannot see, and a suite cannot run, is read out of the source and
    /// asserted.
    #[test]
    fn opening_a_window_never_destroys_one() {
        let source = include_str!("windows.rs");
        let from = source
            .find("pub(super) fn open_window")
            .expect("open_window is in this file");
        // Its body ends where the next item begins, at the same indentation.
        let rest = &source[from..];
        let to = rest[1..]
            .find("\n    fn ")
            .or_else(|| rest[1..].find("\n    pub(super) fn "))
            .map(|at| at + 1)
            .unwrap_or(rest.len());
        let body = &rest[..to];
        assert!(
            !body.contains("drop_window("),
            "open_window must bring an existing window up to the new tree, not \
             replace it: a redefine is how a structural edit reaches a window, \
             and a window that closes and reopens loses its place, its size and \
             its focus. Only a close (CloseWindow, the user's own) drops one."
        );
    }
}
