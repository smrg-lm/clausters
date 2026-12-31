//! **The one front**: what the host does with a window, written once over
//! what the platform under it has.
//!
//! The host has two windowed shells, both over winit: a window on a desktop
//! (`host::gui`) and a canvas in a page (`host::web`). What differs between
//! them is the platform's -- the surface and how it comes up, the clock, who
//! owns the event loop, where a message to a client goes, how a key becomes
//! text -- and what does not differ is the front: what each effect the host
//! asks for means, and how the platform's input reaches the gesture machine.
//! The [`Front`] trait holds the two apart: its required methods are the
//! platform's, each shell implementing them, and its provided ones are the
//! front, which neither shell writes again.
//!
//! - **A window's hand** ([`Hand`]) is what the input of one window keeps
//!   between events: the gesture machine, where the pointer is, the
//!   modifiers held and the pointer's shape last set.
//! - **The host's effects** ([`Front::apply`]): every [`HostEffect`] read in
//!   one place, so a new one is added once and each shell is made to say
//!   what it means on its platform.
//! - **The input** ([`Front::on_input`] and the adapters it calls): a
//!   window's pointer, buttons, wheel and modifiers handed to the machine,
//!   its effects carried out, the pointer's shape set. How a key press
//!   becomes text is the platform's (a desktop reads its key event, a page
//!   the field the browser composes into), and both hand the keys to
//!   [`Front::key_typed`].
//! - **The server leg** ([`leg`]): what a front sends the audio server,
//!   and the replies' questions answered once over where a window's slots
//!   are.
//! - **A window's drawing** ([`window`]): what a window draws with, and
//!   one frame of it, from the uploads before it to what it came to.
//! - **The dock** ([`dock`]): a shell's routing of an event to the pane it
//!   reaches or to its chrome, what a pane is told as the layout moves, and
//!   the answers to `/gui_dock`, over what each platform's shell is.
//!
//! - **A device lost** ([`device`]): whose surface it drew, and whether
//!   another is worth asking for.
//!
//! Where a shell needs to do something after the front has -- a page aims
//! its composition field after a press, and starts its tick when a gesture
//! leaves work for it -- the front calls a hook with a default that does
//! nothing ([`Front::settled`], [`Front::gesture_effects_end`]).

pub(crate) mod device;
pub(crate) mod dock;
pub(crate) mod leg;
pub(crate) mod outside;
pub(crate) mod window;

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use clausters_core::wire::osc::OscMessage;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};

use crate::host::dock::call::Call;
use crate::host::frame::{SlotAt, SpectrogramSlot, WaveformSlot};
use crate::host::gestures::{GestureCtx, GestureEffect, Gestures, Wheel, WheelDelta};
use crate::host::pointer::Pointer;
use crate::host::widget::Widget;
use crate::host::widget::element::{Key, SlotKey};
use crate::host::{BusSource, ClientId, DockClose, Host, HostEffect, PointerKind, PointerMods};

/// **The modifiers held over a window**, as bits: Shift, the host's Ctrl,
/// Alt, and the modifier the host has no name for (Control on a Mac, the
/// logo key elsewhere), in that order.
///
/// Shared rather than owned, because in a page more than one reader writes
/// it: the browser reports the modifiers on every pointer event whatever
/// has the focus, and a listener of the page's keeps them here (`web`).
#[derive(Clone, Default)]
pub(crate) struct Mods(Rc<Cell<u8>>);

impl Mods {
    /// The bits for keys held as a platform reports them, with Ctrl read as
    /// the platform's command key: Command on a Mac
    /// ([`crate::host::winit_keys::command`]).
    pub(crate) fn bits(shift: bool, control: bool, alt: bool, logo: bool, mac: bool) -> u8 {
        let (ctrl, unnamed) = crate::host::winit_keys::command(control, logo, mac);
        u8::from(shift) | u8::from(ctrl) << 1 | u8::from(alt) << 2 | u8::from(unnamed) << 3
    }

    /// The bits for the modifiers winit reports.
    pub(crate) fn of(mods: &winit::event::Modifiers, mac: bool) -> u8 {
        let state = mods.state();
        Self::bits(
            state.shift_key(),
            state.control_key(),
            state.alt_key(),
            state.meta_key(),
            mac,
        )
    }

    /// The bits a script's hand holds ([`PointerMods`]): it has no name for
    /// the fourth modifier either.
    pub(crate) fn scripted(mods: PointerMods) -> u8 {
        u8::from(mods.shift) | u8::from(mods.ctrl) << 1 | u8::from(mods.alt) << 2
    }

    pub(crate) fn get(&self) -> u8 {
        self.0.get()
    }

    pub(crate) fn set(&self, bits: u8) {
        self.0.set(bits);
    }

    pub(crate) fn replace(&self, bits: u8) -> u8 {
        self.0.replace(bits)
    }

    /// The cell itself, for a page's listener that writes it.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn cell(&self) -> &Rc<Cell<u8>> {
        &self.0
    }

    /// Shift, Ctrl and Alt.
    pub(crate) fn held(&self) -> (bool, bool, bool) {
        let m = self.get();
        (m & 1 != 0, m & 2 != 0, m & 4 != 0)
    }

    /// Whether the modifier the host has no name for is held: a key pressed
    /// with it reaches nothing.
    pub(crate) fn unnamed(&self) -> bool {
        self.get() & 8 != 0
    }
}

/// **What the input of one window keeps between events.**
#[derive(Default)]
pub(crate) struct Hand {
    /// The window's gesture machine.
    pub(crate) gestures: Gestures,
    /// **Where the pointer is in the window, or `None` when it is not over
    /// it** -- an `Option` rather than a pair for exactly that reason.
    ///
    /// It used to be a pair with `(-1.0, -1.0)` standing in for *not here*,
    /// which is a sentinel in the field that means *a position*. Everything
    /// reading it as one got a point a hand cannot be at: the edge auto-scroll
    /// saw a cursor to the left of every lane and pulled the view to the start
    /// of the timeline at full tilt, so a clip dragged across the window
    /// manager's own border jumped to the beginning; and a canvas nobody had
    /// pointed at yet reported a cursor at its own top-left corner, which the
    /// readout drew as a hand that was never there.
    pub(crate) cursor: Option<(f64, f64)>,
    /// The modifiers held.
    pub(crate) mods: Mods,
    /// The pointer's shape set on the window, last ([`Front::show_pointer`]).
    pub(crate) shown_pointer: Pointer,
    /// **The finger driving the window, if one is.** The machine is
    /// single-pointer -- one press, one drag, one release -- so the first
    /// touch owns the gesture and the rest are left alone until it lifts; a
    /// second finger landing mid-drag would otherwise teleport the value
    /// being dragged; the others are not followed at all (`on_input`).
    pub(crate) touch: Option<winit::event::FingerId>,
}

/// **A window's heavy views' slots**: its waveforms' and its spectrograms'.
pub(crate) type Slots<'a> = (
    &'a HashMap<SlotAt, WaveformSlot>,
    &'a HashMap<SlotAt, SpectrogramSlot>,
);

/// [`Slots`], mutably.
pub(crate) type SlotsMut<'a> = (
    &'a mut HashMap<SlotAt, WaveformSlot>,
    &'a mut HashMap<SlotAt, SpectrogramSlot>,
);

/// **What a client asked of a window before the window was open**: a verb,
/// a pointer's event, keys, its picture. Kept by a shell whose window opens
/// later than it is asked for -- one asked for before the event loop started
/// ([`Front::deferred`]) -- and done once it opens, in the order it was asked
/// ([`Front::replay`]).
pub(crate) enum Asked {
    Verb(String),
    ShowPlaced {
        id: i32,
        secs: f64,
    },
    Pointer {
        kind: PointerKind,
        x: f64,
        y: f64,
        mods: PointerMods,
    },
    Keys {
        keys: Vec<Key>,
        mods: PointerMods,
    },
    Capture {
        path: String,
        from: ClientId,
    },
}

/// **What the front has just done for a window's input**, for a shell that
/// does more after it ([`Front::settled`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Settled {
    /// A press was handed to the machine.
    Press,
    /// The pointer moved with no button held.
    Motion,
    /// The middle button pasted.
    Middle,
    /// A drag was released.
    Release,
    /// A key was answered.
    Key,
}

/// **The one front, over a platform.** The required methods are what the
/// platform has; the provided ones are the front, written once.
pub(crate) trait Front {
    /// What a call that opens or ends windows is handed of the event loop.
    type Loop<'a>: Copy;

    /// How many steps a wheel's event is on this platform.
    const WHEEL: Wheel;

    // ---- the platform: the host and the windows ----

    fn host(&self) -> &Host;
    fn host_mut(&mut self) -> &mut Host;

    /// Whether a window is open for `def`.
    fn window_open(&self, def: i32) -> bool;

    /// Every window with a hand.
    fn hand_defs(&self) -> Vec<i32>;

    fn hand(&self, def: i32) -> Option<&Hand>;
    fn hand_mut(&mut self, def: i32) -> Option<&mut Hand>;

    /// The window's hand and the host together, which the machine's calls
    /// take both of.
    fn hand_and_host(&mut self, def: i32) -> Option<(&mut Hand, &mut Host)>;

    /// What is carried in from outside the windows, as far as the platform
    /// has said ([`outside`]).
    fn outside(&mut self) -> &mut outside::Outside;

    /// The window's framebuffer size, in pixels.
    fn fb(&self, def: i32) -> (u32, u32);

    /// The heavy views' slots of the window, which hold how many rows each
    /// view is split into.
    fn slots(&self, def: i32) -> Option<Slots<'_>>;

    /// The rate the frame draws with.
    fn sample_rate(&self) -> f64;

    /// What a playhead's clock is read from.
    fn clock_source(&self) -> Option<&dyn BusSource>;

    /// The platform's wall clock, in milliseconds: what tells one press
    /// from the second of a double click.
    fn now_ms(&self) -> f64;

    /// Whether the platform is a Mac, where Command is the host's Ctrl.
    fn on_mac(&self) -> bool;

    /// Says what went wrong where the platform's log is read.
    fn warn(&self, msg: &str);

    /// Asks for a whole frame of the window.
    fn redraw(&self, def: i32);

    /// Asks for a frame of what moves over the picture the window keeps.
    fn redraw_live(&self, def: i32);

    /// Asks for a frame that moves the picture the window keeps where a view
    /// the host moved lies, and draws what moves over it ([`Batches::want_scroll`]).
    ///
    /// [`Batches::want_scroll`]: crate::host::frame::Batches::want_scroll
    fn redraw_scroll(&self, def: i32);

    /// Asks for a frame that draws again the parts of the picture the
    /// window keeps that the host's doors marked, and what moves over it
    /// ([`Batches::want_parts`]).
    ///
    /// [`Batches::want_parts`]: crate::host::frame::Batches::want_parts
    fn redraw_parts(&self, def: i32);

    /// Sends `msg` to client `to`.
    fn send(&self, to: ClientId, msg: OscMessage);

    /// Sends `msg` to the client the window is for.
    fn emit(&self, def: i32, msg: OscMessage);

    /// Sets the pointer's shape on the window.
    fn set_pointer(&mut self, def: i32, pointer: Pointer);

    /// **The window a carry held by window `def` is over**, and the pointer
    /// in its pixels, `at` being in `def`'s: another pane of the dock than
    /// the one holding the press, or the pane shown by the panel whose tabs
    /// it is over, with the gap among them. `None` for a window in no
    /// shell.
    fn carried_to(&self, def: i32, at: (f64, f64)) -> Option<(i32, (f64, f64), Option<usize>)>;

    /// **Marks the gap among a panel's tabs** where a carry would open a
    /// tab, or takes the mark away ([`GestureEffect::TabGap`]): the dock's
    /// chrome, which a front with no dock has none of.
    fn carry_gap(&mut self, gap: Option<(i32, usize)>);

    /// **The pointer of a window drawn inside a shell** (the dock, a floating
    /// panel) is its shell's to set: sets it, and answers whether the window
    /// is in one.
    fn shell_shows_pointer(&mut self, def: i32) -> bool;

    // ---- the platform: what each effect means on it ----

    /// [`HostEffect::OpenWindow`]: `from` defined it.
    fn on_open(&mut self, lp: Self::Loop<'_>, def: i32, from: ClientId);

    /// [`HostEffect::CloseWindow`].
    fn on_close(&mut self, lp: Self::Loop<'_>, def: i32);

    /// [`HostEffect::Raise`].
    fn on_raise(&mut self, def: i32);

    /// [`HostEffect::Retitle`].
    fn on_retitle(&mut self, def: i32);

    /// [`HostEffect::Capture`]: `from` asked for it.
    fn on_capture(&mut self, def: i32, path: String, from: ClientId);

    /// [`HostEffect::Server`].
    fn on_server(&mut self, addr: &str, shm: Option<String>);

    /// [`HostEffect::Dock`]: `from` called it.
    fn on_dock(&mut self, lp: Self::Loop<'_>, from: ClientId, seq: i32, call: Call);

    /// [`HostEffect::DockClose`].
    fn on_dock_close(&mut self, lp: Self::Loop<'_>, close: DockClose);

    // ---- the platform's hooks, each with nothing to do by default ----

    /// Whether what is asked of window `def` waits for it to open.
    fn deferred(&self, _def: i32) -> bool {
        false
    }

    /// Keeps `asked` until window `def` opens.
    fn defer(&mut self, _def: i32, _asked: Asked) {}

    /// The trees changed what they draw, which a shell that derives its
    /// subscriptions and its tick from them derives again.
    fn tree_changed(&mut self) {}

    /// The focus stepped past the window's ring: the keyboard goes back to
    /// whatever holds the window.
    fn focus_out(&mut self, _def: i32) {}

    /// The host acted on its own, and has effects to be taken.
    fn host_acted(&mut self) {}

    /// A gesture's effects are about to be carried out.
    fn gesture_effects_begin(&mut self) {}

    /// A gesture's effects were carried out; `any` says whether there were.
    fn gesture_effects_end(&mut self, _any: bool) {}

    /// The front did `what` for window `def`'s input.
    fn settled(&mut self, _def: i32, _what: Settled) {}

    /// The machine's timers ran.
    fn timers_ran(&mut self) {}

    /// A pointer's place on the window, from the position the platform
    /// reported.
    fn place(&self, _def: i32, x: f64, y: f64) -> (f64, f64) {
        (x, y)
    }

    /// Whether the primary button came up where the platform did not say so,
    /// while a drag holds it.
    fn released_unseen(&self, _def: i32) -> bool {
        false
    }

    // ---- the front ----

    /// **Carries out what the host asks of this front**; `from` is the
    /// client whose packet is being answered, where a reply goes.
    fn apply(&mut self, lp: Self::Loop<'_>, from: ClientId, effects: Vec<HostEffect>) {
        // the windows whose contents changed, each asked once for its pointer
        let mut changed = std::collections::BTreeSet::new();
        for effect in effects {
            match effect {
                HostEffect::Reply(msg) => self.send(from, msg),
                HostEffect::Send { to, msg } => self.send(to, msg),
                HostEffect::Emit { def_id, message } => self.emit(def_id, message),
                HostEffect::OpenWindow(id) => self.on_open(lp, id, from),
                HostEffect::CloseWindow(id) => self.on_close(lp, id),
                HostEffect::Raise(id) => self.on_raise(id),
                HostEffect::Retitle(id) => self.on_retitle(id),
                // a `/gui_set` may have retargeted what the window reads
                HostEffect::Redraw(id) => {
                    if self.window_open(id) {
                        self.tree_changed();
                        self.redraw(id);
                        changed.insert(id);
                    }
                }
                // a live prop is a reading: nothing it writes retargets a
                // source, and the window's picture stands
                HostEffect::RedrawLive(id) => self.redraw_live(id),
                // widgets changed and marked: the parts of the picture they
                // cover, after what the set may have retargeted
                HostEffect::RedrawParts(id) => {
                    if self.window_open(id) {
                        self.tree_changed();
                        self.redraw_parts(id);
                        changed.insert(id);
                    }
                }
                // a script's step, said done once it is performed, so the
                // next waits for what it asked of an application
                HostEffect::Perform {
                    window,
                    verb,
                    from: asker,
                } => {
                    self.host_mut().hear(window, &verb, asker);
                    self.perform_verb(window, &verb);
                    self.host_mut().performed(window);
                }
                HostEffect::ShowPlaced { window, id, secs } => {
                    self.show_placed(window, id, secs);
                }
                HostEffect::Pointer {
                    window,
                    kind,
                    x,
                    y,
                    mods,
                } => {
                    self.pointer(window, kind, x, y, mods);
                    self.host_mut().performed(window);
                }
                HostEffect::Keys { window, keys, mods } => {
                    self.keys(window, keys, mods);
                    self.host_mut().performed(window);
                }
                HostEffect::Capture { window, path } => self.capture_asked(window, path, from),
                HostEffect::Server { addr, shm } => self.on_server(&addr, shm),
                HostEffect::Dock { seq, call } => self.on_dock(lp, from, seq, call),
                HostEffect::DockClose(close) => self.on_dock_close(lp, close),
            }
        }
        for def in changed {
            self.repoint(def);
        }
    }

    /// Does what was asked of window `def` before it opened.
    fn replay(&mut self, def: i32, asked: Asked) {
        match asked {
            Asked::Verb(verb) => self.perform_verb(def, &verb),
            Asked::ShowPlaced { id, secs } => self.show_placed(def, id, secs),
            Asked::Pointer { kind, x, y, mods } => self.pointer(def, kind, x, y, mods),
            Asked::Keys { keys, mods } => self.keys(def, keys, mods),
            Asked::Capture { path, from } => self.capture_asked(def, path, from),
        }
    }

    /// **A client asked for window `def`'s picture at `path`**
    /// (`/gui_capture`), answered to `from` once it is written.
    fn capture_asked(&mut self, def: i32, path: String, from: ClientId) {
        if self.deferred(def) {
            return self.defer(def, Asked::Capture { path, from });
        }
        self.on_capture(def, path, from);
    }

    /// **The gesture context of window `def`**: its framebuffer, the
    /// modifiers held, and the heavy views' row counts (the channel splits
    /// live in this front's GPU slots, so they are copied out here).
    fn window_ctx(&self, def: i32) -> Option<GestureCtx> {
        let hand = self.hand(def)?;
        let (fb_w, fb_h) = self.fb(def);
        let mut ctx = GestureCtx::new(def, fb_w, fb_h);
        // The same rate the frame draws with, so a gesture over a measured
        // axis resolves the same hertz the reader is looking at.
        ctx.sample_rate = self.sample_rate();
        // ...and the clock the frame sweeps the playhead with, for the same
        // reason: a click that locates while the transport runs re-anchors the
        // sweep, and it must land where the line is drawn.
        ctx.clocks = self.host().head_clocks(def, self.clock_source());
        // ...and the platform's wall clock, which is what tells one press
        // from the second of a double click. The rule is the machine's; the
        // clock is the platform's, because there is none in the shared core.
        ctx.now_ms = self.now_ms();
        (ctx.shift, ctx.ctrl, ctx.alt) = hand.mods.held();
        // A finger owns the pointer while it is down: its held press is the
        // context request a finger has no second button for.
        ctx.touch = hand.touch.is_some();
        if let Some((waveforms, spectrograms)) = self.slots(def) {
            // **The widget's own picture, not a body's**: the row count a
            // gesture divides by is the view's, and a box inside a view has
            // rows of its own that mean nothing to the axis around it.
            for ((id, key), slot) in waveforms {
                // one whose samples were let go of has no rows to give
                if *key == SlotKey::SELF && slot.view.num_channels() > 0 {
                    ctx.slot_channels.insert(*id, slot.view.num_channels());
                }
            }
            for ((id, key), slot) in spectrograms {
                if *key == SlotKey::SELF {
                    ctx.slot_channels.insert(*id, slot.view.channels());
                }
            }
        }
        Some(ctx)
    }

    /// The context of window `def` and where its pointer is: what every
    /// call made at the pointer takes.
    fn pointed(&self, def: i32) -> Option<(GestureCtx, (f64, f64))> {
        let at = self.hand(def)?.cursor?;
        Some((self.window_ctx(def)?, at))
    }

    /// **Carries out a gesture's effects**: an event to whoever owns the
    /// window, a repaint of the window an effect names (a linked view's
    /// edit can name another), the focus handed back, a verb performed.
    fn apply_gesture_effects(&mut self, effects: Vec<GestureEffect>) {
        self.gesture_effects_begin();
        let any = !effects.is_empty();
        for effect in effects {
            match effect {
                GestureEffect::Emit {
                    def_id,
                    widget_id,
                    seq,
                    args,
                } => {
                    // **A verb of the window's own goes after what it keeps
                    // with the document**, when that moved: a save writes it
                    if widget_id == def_id {
                        self.tell_kept(def_id);
                    }
                    // **One message, whoever it goes to**: a host that owns
                    // what it draws is delivered it in memory, and every other
                    // one sends it and waits.
                    let message = self.host().event_message(widget_id, seq, args);
                    // what the owner changes comes back through the
                    // host's doors, which mark it
                    if self.host_mut().deliver(def_id, &message) {
                        self.redraw_parts(def_id);
                        self.host_acted();
                    } else {
                        self.emit(def_id, message);
                    }
                }
                GestureEffect::Redraw(def_id) => self.redraw(def_id),
                GestureEffect::Scroll(def_id) => self.redraw_scroll(def_id),
                GestureEffect::Parts(def_id) => self.redraw_parts(def_id),
                GestureEffect::FocusOut(def_id) => self.focus_out(def_id),
                GestureEffect::Perform { window, verb } => self.perform_verb(window, &verb),
                GestureEffect::TabGap(gap) => self.carry_gap(gap),
            }
        }
        self.gesture_effects_end(any);
    }

    /// **Window `def`'s owner is told what it keeps with the document**
    /// (`"kept" json`), when a gesture moved it: at the gesture's end (a
    /// release, a key, a wheel's notch) and before a verb of the window's
    /// own, never per frame of a drag.
    fn tell_kept(&mut self, def: i32) {
        let Some(kept) = self.host_mut().kept_to_tell(def) else {
            return;
        };
        let seq = self.host().stamp(def, def);
        let told = self.host().event_message(def, seq, kept);
        if !self.host_mut().deliver(def, &told) {
            self.emit(def, told);
        }
    }

    /// **A client asked for verb `verb` on window `def`** (`/gui_verb`):
    /// performed through the window's own machine, as its tool would.
    fn perform_verb(&mut self, def: i32, verb: &str) {
        if self.deferred(def) {
            return self.defer(def, Asked::Verb(verb.to_string()));
        }
        let Some(ctx) = self.window_ctx(def) else {
            return self.warn(&format!("/gui_verb {def} {verb}: no window is open for it"));
        };
        let Some((hand, host)) = self.hand_and_host(def) else {
            return;
        };
        let effects = hand.gestures.command(host, &ctx, verb);
        self.apply_gesture_effects(effects);
    }

    /// **What the header of window `def` does, picked in its panel's menu**
    /// ([`crate::host::gestures::header_command`]).
    fn perform_header(&mut self, def: i32, verb: &str) {
        let Some(ctx) = self.window_ctx(def) else {
            return;
        };
        let effects = crate::host::gestures::header_command(self.host_mut(), &ctx, verb);
        self.apply_gesture_effects(effects);
    }

    /// **The position cursor its owner put at `secs`** on widget `id` of
    /// window `def`, brought into view.
    fn show_placed(&mut self, def: i32, id: i32, secs: f64) {
        if self.deferred(def) {
            return self.defer(def, Asked::ShowPlaced { id, secs });
        }
        let Some(ctx) = self.window_ctx(def) else {
            return;
        };
        let effects = crate::host::gestures::show_placed(self.host_mut(), &ctx, id, secs);
        self.apply_gesture_effects(effects);
    }

    /// **A client played a hand to window `def`** (`/gui_pointer`): the
    /// pointer put at `(x, y)` with `mods` held for this one event, and the
    /// event handed to the machine the way the platform's own input hands it
    /// -- a move drags while a drag is held and hovers otherwise. The
    /// keyboard's modifiers come back afterwards: a scripted Shift is not
    /// left held.
    fn pointer(&mut self, def: i32, kind: PointerKind, x: f64, y: f64, mods: PointerMods) {
        if self.deferred(def) {
            return self.defer(def, Asked::Pointer { kind, x, y, mods });
        }
        let Some(hand) = self.hand_mut(def) else {
            return self.warn(&format!("/gui_pointer {def}: no window is open for it"));
        };
        let held = hand.mods.replace(Mods::scripted(mods));
        hand.cursor = Some((x, y));
        let dragging = hand.gestures.dragging();
        match kind {
            PointerKind::Press => self.on_press(def),
            PointerKind::Move if dragging => self.on_drag(def),
            PointerKind::Move => self.on_motion(def),
            PointerKind::Release => self.on_release(def),
            PointerKind::Context => self.on_context(def),
        }
        if let Some(hand) = self.hand(def) {
            hand.mods.set(held);
        }
    }

    /// **A client pressed keys on window `def`** (`/gui_keypress`,
    /// `/gui_text`): `mods` held while each key is handed, in turn, to the
    /// one dispatch the platform's own keyboard reaches, a tip taken down
    /// first as a key takes it. The keyboard's modifiers come back
    /// afterwards. Escape with nothing open is not a desktop window's close
    /// here: a script's keys do the same on every platform.
    fn keys(&mut self, def: i32, keys: Vec<Key>, mods: PointerMods) {
        if self.deferred(def) {
            return self.defer(def, Asked::Keys { keys, mods });
        }
        let Some(hand) = self.hand(def) else {
            return self.warn(&format!("/gui_keypress {def}: no window is open for it"));
        };
        let held = hand.mods.replace(Mods::scripted(mods));
        for key in keys {
            self.key_began(def);
            self.press_key(def, key);
        }
        if let Some(hand) = self.hand(def) {
            hand.mods.set(held);
        }
    }

    /// **Keys the platform's keyboard produced over window `def`**: a tip
    /// taken down, then each key through the one dispatch. A chord with the
    /// modifier the host has no name for is none of the host's (Control+E on
    /// a Mac is not a bare `e`), and answers `None`; otherwise whether a key
    /// was consumed.
    fn key_typed(&mut self, def: i32, keys: Vec<Key>) -> Option<bool> {
        if self.hand(def).is_some_and(|hand| hand.mods.unnamed()) {
            return None;
        }
        // A key takes a tip down, whoever ends up answering it.
        self.key_began(def);
        let mut consumed = false;
        for key in keys {
            consumed |= self.press_key(def, key);
        }
        Some(consumed)
    }

    /// A key pressed over window `def`, through the one dispatch
    /// ([`Gestures::press_key`]): the focus, the key table, and the verb it
    /// names. Answers whether it was consumed.
    fn press_key(&mut self, def: i32, key: Key) -> bool {
        // With no pointer over the window yet the context still holds: the
        // pointer is unknown, and a verb addressed by it means the window.
        let Some(ctx) = self.window_ctx(def) else {
            return false;
        };
        let Some((hand, host)) = self.hand_and_host(def) else {
            return false;
        };
        let pointer = hand.cursor;
        let Some(effects) = hand.gestures.press_key(host, &ctx, key, pointer) else {
            return false;
        };
        self.apply_gesture_effects(effects);
        self.repoint(def);
        self.settled(def, Settled::Key);
        self.tell_kept(def);
        true
    }

    /// A key is about to be routed: a tip goes, the way it goes on a press.
    fn key_began(&mut self, def: i32) {
        let Some(ctx) = self.window_ctx(def) else {
            return;
        };
        let Some((hand, host)) = self.hand_and_host(def) else {
            return;
        };
        let effects = hand.gestures.key_began(host, &ctx);
        self.apply_gesture_effects(effects);
    }

    /// **The pointer's shape the machine asks for**, set on the window when
    /// it changed, or on the shell the window is drawn in.
    fn show_pointer(&mut self, def: i32) {
        if self.shell_shows_pointer(def) {
            return;
        }
        let Some(hand) = self.hand_mut(def) else {
            return;
        };
        let p = hand.gestures.pointer();
        if p != hand.shown_pointer {
            hand.shown_pointer = p;
            self.set_pointer(def, p);
        }
    }

    /// **What a press would do may have changed under a pointer that stands
    /// still**: a modifier went down, a tool was taken, the page took note
    /// entry. The machine is asked again and its answer shown.
    fn repoint(&mut self, def: i32) {
        let Some((ctx, (cx, cy))) = self.pointed(def) else {
            return;
        };
        let Some((hand, host)) = self.hand_and_host(def) else {
            return;
        };
        hand.gestures.repoint(host, &ctx, cx, cy);
        self.show_pointer(def);
    }

    /// A press: the machine acts by kind and possibly starts a drag.
    fn on_press(&mut self, def: i32) {
        let Some((ctx, (cx, cy))) = self.pointed(def) else {
            return;
        };
        let Some((hand, host)) = self.hand_and_host(def) else {
            return;
        };
        let effects = hand.gestures.press(host, &ctx, cx, cy);
        self.apply_gesture_effects(effects);
        self.show_pointer(def);
        self.settled(def, Settled::Press);
    }

    /// The pointer moved with no button held: the popup layer's hover, the
    /// hovered control and a tip's wait.
    fn on_motion(&mut self, def: i32) {
        let Some((ctx, (cx, cy))) = self.pointed(def) else {
            return;
        };
        let Some((hand, host)) = self.hand_and_host(def) else {
            return;
        };
        let effects = hand.gestures.motion(host, &ctx, cx, cy);
        self.apply_gesture_effects(effects);
        self.show_pointer(def);
        self.settled(def, Settled::Motion);
    }

    /// The pointer left the window: the cursor readout hides (nothing
    /// contains it), nothing is hovered and no tip waits.
    fn on_leave(&mut self, def: i32) {
        let Some(ctx) = self.window_ctx(def) else {
            return;
        };
        let Some((hand, host)) = self.hand_and_host(def) else {
            return;
        };
        hand.cursor = None;
        let effects = hand.gestures.hover(host, &ctx, None);
        self.apply_gesture_effects(effects);
        self.show_pointer(def);
        self.redraw(def);
    }

    /// The secondary button: the request for a context menu, where the
    /// pointer is.
    fn on_context(&mut self, def: i32) {
        let Some((ctx, (cx, cy))) = self.pointed(def) else {
            return;
        };
        let Some((hand, host)) = self.hand_and_host(def) else {
            return;
        };
        if let Some(effects) = hand.gestures.context(host, &ctx, cx, cy) {
            self.apply_gesture_effects(effects);
        }
    }

    /// The middle button: the primary selection pasted at the pointer, by
    /// the machine ([`Gestures::middle`]).
    fn on_middle(&mut self, def: i32) {
        let Some((ctx, (cx, cy))) = self.pointed(def) else {
            return;
        };
        let Some((hand, host)) = self.hand_and_host(def) else {
            return;
        };
        let effects = hand.gestures.middle(host, &ctx, cx, cy);
        self.apply_gesture_effects(effects);
        self.settled(def, Settled::Middle);
    }

    /// **Aims what window `def`'s drag carries** at the pane the pointer is
    /// over, when it is another ([`Gestures::aim`]).
    fn aim_carry(&mut self, def: i32, at: (f64, f64)) {
        if !self.hand(def).is_some_and(|hand| hand.gestures.carrying()) {
            return;
        }
        let over = self.carried_to(def, at);
        let tab = over.and_then(|(_, _, tab)| tab);
        let aim = over
            .filter(|(to, _, _)| *to != def)
            .and_then(|(to, point, _)| Some((self.window_ctx(to)?, point)));
        if let Some(hand) = self.hand_mut(def) {
            hand.gestures.aim(aim);
            hand.gestures.aim_tab(tab);
        }
    }

    /// The pointer moved while a drag is held: the machine drives the target.
    fn on_drag(&mut self, def: i32) {
        let Some((ctx, (cx, cy))) = self.pointed(def) else {
            return;
        };
        self.aim_carry(def, (cx, cy));
        let Some((hand, host)) = self.hand_and_host(def) else {
            return;
        };
        let effects = hand.gestures.drag_to(host, &ctx, cx, cy);
        self.apply_gesture_effects(effects);
        self.show_pointer(def);
    }

    /// The release: the machine finishes the drag (button up, wire landing).
    fn on_release(&mut self, def: i32) {
        let Some((ctx, (cx, cy))) = self.pointed(def) else {
            return;
        };
        self.aim_carry(def, (cx, cy));
        let Some((hand, host)) = self.hand_and_host(def) else {
            return;
        };
        let effects = hand.gestures.release(host, &ctx, cx, cy);
        self.apply_gesture_effects(effects);
        self.show_pointer(def);
        self.settled(def, Settled::Release);
        self.tell_kept(def);
    }

    /// The wheel, `steps` notches of it: the machine zooms, scrolls or pans
    /// what is under the pointer.
    fn on_wheel(&mut self, def: i32, steps: f64) {
        let Some((ctx, (cx, cy))) = self.pointed(def) else {
            return;
        };
        let Some((hand, host)) = self.hand_and_host(def) else {
            return;
        };
        let effects = hand.gestures.wheel(host, &ctx, cx, cy, steps);
        self.apply_gesture_effects(effects);
        self.tell_kept(def);
    }

    /// **The window came back, or went**: an owner that asked is told,
    /// which is when an editor checks its files on disk.
    fn activate(&mut self, def: i32, active: bool) {
        let Some(ctx) = self.window_ctx(def) else {
            return;
        };
        let Some((hand, host)) = self.hand_and_host(def) else {
            return;
        };
        if let Some(effects) = hand.gestures.activated(host, &ctx, active) {
            self.apply_gesture_effects(effects);
        }
        // another program may have changed what a window shows of the storage
        if active && let Some((_, host)) = self.hand_and_host(def) {
            host.relist(def);
            host.came_forward(def);
        }
    }

    /// Whether window `def` holds a drag pinned against an edge of its view,
    /// so the frame tick must keep running: the view scrolls under a standing
    /// cursor, which sends no events of its own.
    fn edge_scrolling(&self, def: i32) -> bool {
        self.hand(def).is_some_and(|hand| {
            // No cursor is not a cursor at the far left: a window the
            // pointer is not over edge-scrolls nothing.
            hand.cursor
                .is_some_and(|cursor| hand.gestures.edge_scrolling(cursor))
        })
    }

    /// The frame step of every edge-held clip drag, `dt` seconds of it: pans
    /// the view and carries the clip with it, so a clip travels further than
    /// one window's worth.
    fn advance_edge_scroll(&mut self, dt: f64) {
        let held: Vec<i32> = self
            .hand_defs()
            .into_iter()
            .filter(|def| self.edge_scrolling(*def))
            .collect();
        for def in held {
            let Some((ctx, (cx, cy))) = self.pointed(def) else {
                continue;
            };
            let Some((hand, host)) = self.hand_and_host(def) else {
                continue;
            };
            let effects = hand.gestures.tick(host, &ctx, cx, cy, dt);
            self.apply_gesture_effects(effects);
        }
    }

    /// The step of the machine's timers: a rest that lasted shows its tip, a
    /// press or a finger that was held asks for its context menu.
    fn advance_timers(&mut self) {
        let waiting: Vec<i32> = self
            .hand_defs()
            .into_iter()
            .filter(|def| self.hand(*def).is_some_and(|h| h.gestures.pending()))
            .collect();
        if waiting.is_empty() {
            return;
        }
        for def in waiting {
            let Some(ctx) = self.window_ctx(def) else {
                continue;
            };
            let Some((hand, host)) = self.hand_and_host(def) else {
                continue;
            };
            let effects = hand.gestures.elapsed(host, &ctx);
            self.apply_gesture_effects(effects);
        }
        self.timers_ran();
    }

    /// **The pointer is at `(x, y)`** of window `def`, as the platform
    /// reported it: a step of the drag held, else the hover.
    fn on_pointer_at(&mut self, def: i32, x: f64, y: f64) {
        let dragging = self.hand(def).is_some_and(|h| h.gestures.dragging());
        // **A release the platform never reported** ends the drag where it
        // was last seen, not where the pointer now is.
        if dragging && self.released_unseen(def) {
            self.on_release(def);
            return;
        }
        let at = self.place(def, x, y);
        if let Some(hand) = self.hand_mut(def) {
            hand.cursor = Some(at);
        }
        if dragging {
            self.on_drag(def);
        } else {
            // **Motion with no button held is the machine's too**: it lights
            // the row of an open list, the title of the bar and the control
            // under the pointer, and starts a tip's wait.
            self.on_motion(def);
            if self
                .host()
                .window_def(def)
                .is_some_and(Widget::has_hover_readout)
            {
                // The hover readout follows the pointer, so it needs a frame
                // per move -- a static window (a plot's) has no other frame
                // source.
                self.redraw(def);
            }
        }
    }

    /// **A button of the pointer went down or came up** in window `def`:
    /// the press, the release, a context menu or a paste.
    fn on_button(&mut self, def: i32, state: ElementState, button: Option<MouseButton>) {
        match (state, button) {
            // **The secondary button asks for a context menu.** Only its
            // press: the menu it opens is walked with the primary button,
            // like every other list.
            (ElementState::Pressed, Some(MouseButton::Right)) => self.on_context(def),
            // **The middle button pastes the primary selection** into a
            // field under the pointer. Only its press, as on every desktop.
            (ElementState::Pressed, Some(MouseButton::Middle)) => self.on_middle(def),
            // A press repeated mid-drag is dropped by the machine itself
            // (`Gestures::press`), which is where the single-pointer rule
            // belongs: every platform hands it the same stream.
            (ElementState::Pressed, Some(MouseButton::Left)) => self.on_press(def),
            (ElementState::Released, Some(MouseButton::Left)) => self.on_release(def),
            _ => {}
        }
    }

    /// **What the platform said of window `def`'s input**: the modifiers,
    /// the pointer, its buttons and the wheel, handed to the machine.
    /// Answers whether the event was one of these; the rest -- the keyboard,
    /// the window's own size and life -- are the platform's. A pointer is
    /// the primary one of whatever kind (a mouse, a pen, the first finger);
    /// the others are not followed.
    fn on_input(&mut self, def: i32, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::ModifiersChanged(mods) => {
                let bits = Mods::of(mods, self.on_mac());
                if let Some(hand) = self.hand(def) {
                    hand.mods.set(bits);
                }
                self.repoint(def);
            }
            WindowEvent::PointerMoved { primary: false, .. }
            | WindowEvent::PointerEntered { primary: false, .. }
            | WindowEvent::PointerLeft { primary: false, .. }
            | WindowEvent::PointerButton { primary: false, .. } => {}
            // **Entering is where the pointer is**, as a move is: a press
            // that follows with no motion between lands there.
            WindowEvent::PointerMoved { position, .. }
            | WindowEvent::PointerEntered { position, .. } => {
                self.on_pointer_at(def, position.x, position.y);
            }
            WindowEvent::PointerLeft { .. } => {
                // **A drag owns the pointer until the button comes up.** A
                // press captures it, so crossing onto the window manager's
                // chrome -- a resize border, the title bar -- is the platform
                // saying the pointer left the *content*, not that it stopped
                // belonging to this gesture: motion keeps arriving and the drag
                // keeps following. Forgetting the position there is what made a
                // held clip jump.
                if self.hand(def).is_some_and(|h| !h.gestures.dragging()) {
                    self.on_leave(def);
                }
            }
            WindowEvent::PointerButton {
                state,
                button,
                position,
                ..
            } => {
                // **A press is where it lands**: the platform need not have
                // said the pointer moved there first. A page does not, and
                // reports a drag's step as a press of the button held, with
                // where it is: a press away from the pointer is that move
                // first.
                if *state == ElementState::Pressed {
                    let at = self.place(def, position.x, position.y);
                    if self.hand(def).is_some_and(|h| h.cursor != Some(at)) {
                        self.on_pointer_at(def, position.x, position.y);
                    }
                }
                // A finger owns the pointer while it is down: its held press
                // is the context request a finger has no second button for.
                if let winit::event::ButtonSource::Touch { finger_id, .. } = button
                    && let Some(hand) = self.hand_mut(def)
                {
                    hand.touch = (*state == ElementState::Pressed).then_some(*finger_id);
                }
                self.on_button(def, *state, button.clone().mouse_button());
            }
            WindowEvent::MouseWheel { delta, .. } => {
                // How many steps an event is belongs to the wheel and is
                // written once per platform ([`Front::WHEEL`]).
                let delta = match delta {
                    MouseScrollDelta::LineDelta(_, y) => WheelDelta::Lines(f64::from(*y)),
                    MouseScrollDelta::PixelDelta(p) => WheelDelta::Pixels(p.y),
                    // a kind of scrolling the windowing crate may add later
                    _ => return true,
                };
                let steps = Self::WHEEL.steps(delta, f64::from(self.host().ui_scale(def)));
                self.on_wheel(def, steps);
            }
            _ => return false,
        }
        true
    }
}
