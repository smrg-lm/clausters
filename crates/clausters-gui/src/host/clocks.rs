//! **Which counter a playhead is drawn from**, and its reading for a frame.
//!
//! A view draws its play cursor from the device clock or from a transport's
//! position, named on it, on an ancestor, on its window or on the host
//! (`/gui_headClock`, the launch-time `--clock`); [`Host::head_clocks`] reads
//! them once a frame for both fronts. A view of a take reads a transport in
//! its own frames.

use super::protocol::int_arg;
use super::timeline::group_key;
use super::*;

/// The rate of the take `w` shows: a pane's axis', or a view's samples'.
fn take_rate(w: &Widget) -> Option<f64> {
    match &w.kind {
        WidgetKind::Pane { editor, .. } => (editor.sample_rate > 0.0).then_some(editor.sample_rate),
        kind => kind.as_samples().and_then(|samples| samples.samples_rate()),
    }
}

impl Host {
    /// The counter a playhead is drawn from where no window or widget names
    /// one.
    pub fn head_clock(&self) -> HeadClock {
        self.head_clock
    }

    /// Draws every playhead nothing names a counter for from `head` -- the
    /// launch-time `--clock`.
    pub fn set_head_clock(&mut self, head: HeadClock) {
        self.head_clock = head;
    }

    /// Draws the playheads of `id` -- a window, or a widget and everything
    /// under it -- from `head` from now on.
    ///
    /// It takes effect on the next frame and touches nothing else: a view's
    /// `playhead_at` anchor keeps its meaning, and under
    /// [`Transport`](HeadClock::Transport) an anchor of `0` is what a script
    /// wants, because the counter is already the transport's own time.
    pub fn set_head_clock_of(&mut self, id: i32, head: HeadClock) {
        self.head_clocks.insert(id, head);
    }

    /// The counter widget `id` of window `def_id` draws from: its own, its
    /// nearest ancestor's, the window's, or the host's default. `None` for
    /// the window itself.
    pub fn head_clock_of(&self, def_id: i32, id: Option<i32>) -> HeadClock {
        let window = self.window_head_clock(def_id);
        let (Some(id), Some(tree)) = (id, self.window_defs.get(&def_id)) else {
            return window;
        };
        fn find(
            w: &Widget,
            id: i32,
            above: HeadClock,
            named: &HashMap<i32, HeadClock>,
        ) -> Option<HeadClock> {
            let here = w.id.and_then(|i| named.get(&i).copied()).unwrap_or(above);
            if w.id == Some(id) {
                return Some(here);
            }
            w.children.iter().find_map(|c| find(c, id, here, named))
        }
        find(tree, id, window, &self.head_clocks).unwrap_or(window)
    }

    pub(super) fn window_head_clock(&self, def_id: i32) -> HeadClock {
        self.head_clocks
            .get(&def_id)
            .copied()
            .unwrap_or(self.head_clock)
    }

    /// Every transport window `def_id` draws a playhead from -- what a front
    /// with no segment polls the position of.
    pub fn transports_drawn(&self, def_id: i32) -> Vec<usize> {
        let mut out = Vec::new();
        if let HeadClock::Transport(t) = self.window_head_clock(def_id) {
            out.push(t);
        }
        if let Some(tree) = self.window_defs.get(&def_id) {
            for w in tree.descendants() {
                if let Some(HeadClock::Transport(t)) = w.id.and_then(|i| self.head_clocks.get(&i))
                    && !out.contains(t)
                {
                    out.push(*t);
                }
            }
        }
        out
    }

    /// Whether window `def_id` draws anything from the device clock -- the one
    /// counter a front with no segment polls apart from the transports.
    pub fn device_drawn(&self, def_id: i32) -> bool {
        self.window_head_clock(def_id) == HeadClock::Device
            || self.window_defs.get(&def_id).is_some_and(|tree| {
                tree.descendants().any(|w| {
                    w.id.and_then(|i| self.head_clocks.get(&i)) == Some(&HeadClock::Device)
                })
            })
    }

    /// **Whether window `def_id`'s playheads moved since the frame tick last
    /// asked**: `clocks` is what they read now ([`Host::head_clocks`]), kept
    /// when it differs from what they read then.
    ///
    /// It is what a window that shows a playhead and nothing fed live
    /// ([`live::LiveNeeds`]) is repainted by. A
    /// playhead is drawn from a counter, and a transport that is stopped
    /// holds its position: the line is where it was, and a frame drawn for it
    /// is the frame already on screen. An editor's window sat at thirty
    /// frames a second for as long as it was open, playing or not, because
    /// its anchor said a line *could* move.
    pub fn playheads_moved(&mut self, def_id: i32, clocks: HeadClocks) -> bool {
        self.settle_frame(def_id);
        if self.drawn_clocks.get(&def_id) == Some(&clocks) {
            return false;
        }
        self.drawn_clocks.insert(def_id, clocks);
        true
    }

    /// The clocks window `def_id`'s playheads sweep from this frame, read
    /// once off `bus`: the window's own counter, and the reading of each
    /// widget that draws from another ([`HeadClocks::at`]).
    ///
    /// **The one place the choice is resolved.** Below here a playhead reads
    /// "its clock" by widget and never asks which counter it is, which is what
    /// keeps the two fronts from each answering it their own way.
    ///
    /// A window with a source of its own ([`Host::source_of`]) reads that one
    /// instead of `bus`: an application's window, whose engine is the
    /// application's.
    pub fn head_clocks(&self, def_id: i32, bus: Option<&dyn BusSource>) -> HeadClocks {
        let own = self.window_sources.get(&def_id);
        let Some(bus) = own.map(|s| s.as_ref()).or(bus) else {
            return HeadClocks::default();
        };
        let now = web_time::Instant::now();
        // the source's rate, which an application's engine says itself
        let engine = match bus.sample_rate() {
            rate if rate > 0.0 => rate,
            _ => self.server_rate,
        };
        // each source's counters glide apart: two engines number their
        // transports each from its own
        let source = (bus as *const dyn BusSource).cast::<()>() as usize;
        // read once: a position and the speed it is counted at are one block's
        let readings = std::cell::RefCell::new(HashMap::new());
        let reading_of = |transport: usize| {
            *readings
                .borrow_mut()
                .entry(transport)
                .or_insert_with(|| bus.transport_reading(transport))
        };
        let read = |head: HeadClock| match head {
            HeadClock::Device => self.glided((source, head), bus.sample_clock(), now, engine),
            // A transport is carried on by its clock, which only advances, and
            // its position placed by it on the pass it is on: a position
            // carried alone ran past a loop's end, and a loop a block long
            // read the same sample every block and was drawn stopped.
            HeadClock::Transport(transport) => match reading_of(transport) {
                Some(reading) => reading.position_at(self.glided(
                    (source, head),
                    reading.clock as f64,
                    now,
                    engine,
                )),
                None => self.glided(
                    (source, head),
                    bus.transport_position(transport),
                    now,
                    engine,
                ),
            },
        };
        let stopped = |head: HeadClock| match head {
            HeadClock::Device => false,
            HeadClock::Transport(transport) => {
                reading_of(transport).is_some_and(|reading| !reading.pass.rolling)
            }
        };
        let window = self.window_head_clock(def_id);
        let mut clocks = HeadClocks::uniform(read(window));
        if stopped(window) {
            clocks.stopped.insert(None);
        }
        // **A view of a take reads a transport in its own frames.** A
        // transport counts the engine's samples, and a take recorded at
        // another rate is read faster or slower to sound at its pitch, so the
        // frame it is at is the position times its rate over the engine's.
        // Without this a 44.1 kHz take in a 48 kHz session draws its line
        // ahead of what is heard, and ever further from where it was located.
        // The reading is rounded to the take's frame, which is what a position
        // cursor stands on.
        // The device clock is left alone: a view anchored on it names its own
        // anchor, in the engine's samples.
        // **And one heard faster than it was recorded is that much further
        // on**: the reading says how many times, with the position it goes
        // with, so the line stands still while the speed changes under it.
        // A pane owns its members' time axis and draws their play cursor, so
        // it reads the transport at its axis' rate, which is its take's.
        let rate_of = |w: &Widget| match &w.kind {
            // a ruler holds no samples and reads its axis, whose frames are
            // those of the take on it: the clock in a toolbar reads its marks
            WidgetKind::TimeRuler { editor } => {
                let key = group_key(w.id?, editor.link);
                self.window_defs.get(&def_id)?.descendants().find_map(|on| {
                    let link = on.kind.editor()?.link;
                    (group_key(on.id?, link) == key)
                        .then(|| take_rate(on))
                        .flatten()
                })
            }
            _ => take_rate(w),
        };
        let scale = |w: &Widget, head: HeadClock| match head {
            HeadClock::Transport(transport) if engine > 0.0 => {
                let speed = reading_of(transport).map_or(1.0, |reading| reading.speed);
                rate_of(w).map_or(1.0, |rate| rate / engine) * speed
            }
            _ => 1.0,
        };
        // Nothing named below the window and no rate to convert: every widget
        // reads its counter, and the tree is not walked.
        if self.head_clocks.keys().all(|id| *id == def_id)
            && (window == HeadClock::Device || engine <= 0.0)
        {
            return clocks;
        }
        fn walk(
            w: &Widget,
            above: HeadClock,
            window: HeadClock,
            named: &HashMap<i32, HeadClock>,
            out: &mut HeadClocks,
            read: &dyn Fn(&Widget, HeadClock) -> (f64, bool),
            scale: &dyn Fn(&Widget, HeadClock) -> f64,
        ) {
            let here = w.id.and_then(|i| named.get(&i).copied()).unwrap_or(above);
            if let Some(id) = w.id
                && (here != window || scale(w, here) != 1.0)
            {
                let (at, stopped) = read(w, here);
                out.widgets.insert(id, at);
                if stopped {
                    out.stopped.insert(Some(id));
                }
            }
            for c in &w.children {
                walk(c, here, window, named, out, read, scale);
            }
        }
        if let Some(tree) = self.window_defs.get(&def_id) {
            walk(
                tree,
                window,
                window,
                &self.head_clocks,
                &mut clocks,
                &|w, head| {
                    let at = match scale(w, head) {
                        1.0 => read(head),
                        // A whole frame: a locate sent the frame as the
                        // nearest engine sample, so scaled back it lands up to
                        // half a frame off, and at a zoom that draws samples
                        // the line stands beside the one it was put on.
                        s => (read(head) * s).round(),
                    };
                    (at, stopped(head))
                },
                &scale,
            );
        }
        clocks
    }

    /// **Counter `head` read as `value` at `now`, carried on between blocks**:
    /// see [`Glide`].
    fn glided(
        &self,
        head: (usize, HeadClock),
        value: f64,
        now: web_time::Instant,
        rate: f64,
    ) -> f64 {
        let mut glides = self.glides.borrow_mut();
        let glide = glides.entry(head).or_insert_with(|| Glide::new(value, now));
        glide.seen(value, now, rate);
        glide.at(now, rate)
    }

    /// `/gui_headClock <id> <which> [<int32 transport>]` -- draw the playheads
    /// of `id` from this counter from now on: a window, or a widget and every
    /// view under it that names none of its own. `"transport"` reads transport
    /// 0 unless it names another.
    ///
    /// The id is not optional, for the reason a transport's is not: the word
    /// after it may be followed by an integer, so an id that could be missing
    /// could not be told from a transport. An id no window holds is reported
    /// and ignored, as is a word this host does not know, so a typo leaves the
    /// line drawing what it was drawing.
    pub(super) fn on_clock(
        &mut self,
        args: &[OscType],
        from: ClientId,
        effects: &mut Vec<HostEffect>,
    ) {
        let Some(id) = int_arg(args, 0) else {
            return diag::warn!("{from}: {GUI_CLOCK} needs the id of a window or a widget");
        };
        let which = match args.get(1) {
            Some(OscType::String(s)) => s.as_str(),
            _ => return diag::warn!("{from}: {GUI_CLOCK} {id} needs \"device\" or \"transport\""),
        };
        let head = match which {
            "device" => HeadClock::Device,
            "transport" => match args.get(2) {
                None => HeadClock::Transport(0),
                Some(OscType::Int(k)) if *k >= 0 => HeadClock::Transport(*k as usize),
                Some(other) => {
                    return diag::warn!(
                        "{from}: {GUI_CLOCK} {id}: {other:?} is not a transport id; still \
                         drawing the one it was"
                    );
                }
            },
            other => {
                return diag::warn!(
                    "{from}: {GUI_CLOCK} {id}: no counter called {other:?}; still drawing the \
                     one it was"
                );
            }
        };
        let Some(window) = self.window_holding(id) else {
            return diag::warn!("{from}: {GUI_CLOCK} {id}: no window holds it");
        };
        self.set_head_clock_of(id, head);
        effects.push(HostEffect::Redraw(window));
        diag::info!("{from}: {GUI_CLOCK} {id}: playheads now read the {which}");
    }

    /// The window `id` is, or the one holding widget `id`.
    pub(super) fn window_holding(&self, id: i32) -> Option<i32> {
        if self.window_defs.contains_key(&id) {
            return Some(id);
        }
        self.window_defs
            .iter()
            .find(|(_, tree)| tree.find(id).is_some())
            .map(|(def, _)| *def)
    }
}

/// **A counter carried on between the blocks that publish it.**
///
/// The engine publishes its clocks once per audio block, which is the
/// device's period and not the display's: at 1024 frames, 47 times a second,
/// so on a 60 Hz display two frames in five found the play cursor where the
/// last one drew it and the line moved in uneven steps. A rolling counter is
/// therefore drawn where it is *now* -- the last block's reading plus the
/// time since it was seen, at the engine's rate -- which is the reading the
/// next block will publish. The rest keeps it honest:
///
/// - **Rolling** means it moved forward within a few periods of its last
///   move, and by no more than that time plus a period at the engine's rate;
///   anything else is a locate, and a counter that only jumps is not carried. A jump back while
///   rolling is a loop wrapping and keeps the roll.
/// - The carry is at most one **period** (the average interval between
///   blocks), and past a period and a half with no block the counter has
///   stopped and the reading is drawn as it is.
/// - While rolling the line never steps back: a block that publishes less
///   than was drawn holds the line until the reading passes it.
/// - **While rolling the line runs at the engine's rate**, from where it was
///   last drawn: a frame read slower than the blocks come finds a new block
///   every time, of an age it cannot know, and drawn where each block said
///   the line stepped by one block more or less from frame to frame (a view
///   that followed it moved unevenly). A reading only raises the line, to
///   where it says the counter is at least, and the line is held within a
///   period of the reading, so it never runs on from what the engine did.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Glide {
    /// The last block's reading, and when it was first seen.
    value: f64,
    seen_at: web_time::Instant,
    /// The average interval between blocks, while rolling.
    period: Option<f64>,
    /// The last reading drawn, and when.
    drawn: f64,
    drawn_at: web_time::Instant,
}

impl Glide {
    fn new(value: f64, now: web_time::Instant) -> Self {
        Self {
            value,
            seen_at: now,
            period: None,
            drawn: value,
            drawn_at: now,
        }
    }

    /// A reading of `value` at `now`, at `rate` samples a second.
    fn seen(&mut self, value: f64, now: web_time::Instant, rate: f64) {
        if value == self.value {
            return;
        }
        let dt = now.duration_since(self.seen_at).as_secs_f64();
        let step = value - self.value;
        let longest = self.period.unwrap_or(0.1);
        // a block comes within a few periods of the last; after a longer
        // silence the counter was stopped, and whatever it moved by is a locate
        let rolled = dt <= longest * 3.0 && step <= (dt + longest) * rate;
        self.period = if step > 0.0 && rate > 0.0 && rolled {
            // the average over a few blocks, since a callback may come in bursts
            Some(
                self.period
                    .map_or(dt, |p| p + (dt - p) * 0.25)
                    .clamp(0.001, 0.25),
            )
        } else if step < 0.0 {
            // a wrap while rolling stays rolling, and draws from the new place
            self.drawn = value;
            self.drawn_at = now;
            self.period
        } else {
            self.drawn = value;
            self.drawn_at = now;
            None
        };
        self.value = value;
        self.seen_at = now;
    }

    /// Where the counter is drawn at `now`.
    fn at(&mut self, now: web_time::Instant, rate: f64) -> f64 {
        let Some(period) = self.period.filter(|_| rate > 0.0) else {
            self.drawn = self.value;
            self.drawn_at = now;
            return self.value;
        };
        let since = now.duration_since(self.seen_at).as_secs_f64();
        if since > period * 1.5 {
            // stopped: the reading as it is
            self.drawn = self.value;
            self.drawn_at = now;
            return self.value;
        }
        // where the reading says the counter is at least, and at most
        let ahead = self.value + since.min(period) * rate;
        let most = self.value + (since + period) * rate;
        // the line run on at the rate from where it was drawn
        let run = self.drawn + now.duration_since(self.drawn_at).as_secs_f64() * rate;
        self.drawn = run.min(most).max(ahead).max(self.drawn);
        self.drawn_at = now;
        self.drawn.floor()
    }
}

/// **The caret's blink**, as the host keeps it for every window
/// ([`super::blink`]).
impl super::Host {
    /// **Whether the caret of window `def_id` shows at `now_ms`**: always
    /// with no blinking, else in the first half of each cycle since the hand
    /// last moved it.
    pub fn caret_shown(&self, def_id: i32, now_ms: f64) -> bool {
        let half = self.blink.cycle_ms * 0.5;
        if half <= 0.0 || !self.focus_takes_text(def_id) {
            return true;
        }
        (((now_ms - self.blink.since).max(0.0) / half) as u64).is_multiple_of(2)
    }

    /// **When the caret next changes**, on the front's clock: the window
    /// that holds a caret, and the time; `None` with no caret or no
    /// blinking, when nothing has to wake.
    pub fn caret_due(&self, now_ms: f64) -> Option<(i32, f64)> {
        let half = self.blink.cycle_ms * 0.5;
        let (def_id, _) = self.focused?;
        if half <= 0.0 || !self.focus_takes_text(def_id) {
            return None;
        }
        let gone = (now_ms - self.blink.since).max(0.0);
        let next = ((gone / half).floor() + 1.0) * half;
        Some((def_id, self.blink.since + next))
    }

    /// **The hand moved the caret** at `now_ms` (a key, a press): it shows,
    /// and holds still for half a cycle.
    pub fn caret_moved(&mut self, now_ms: f64) {
        self.blink.since = now_ms;
    }

    /// The caret's whole cycle, in milliseconds; `0` stops it blinking.
    pub fn set_caret_blink(&mut self, cycle_ms: f64) {
        self.blink.cycle_ms = cycle_ms.max(0.0);
    }
}

/// **Motion**, as the host keeps it for every window ([`super::motion`]).
impl super::Host {
    /// Whether what opens over a window comes in rather than appearing.
    pub fn motion(&self) -> bool {
        self.motion
    }

    /// **Turns motion on or off** for every window. Off, every part stands
    /// at once and no frame is drawn for it.
    pub fn set_motion(&mut self, on: bool) {
        self.motion = on;
        if !on {
            self.entrances.clear();
        }
    }

    /// **A frame of window `def_id` starts at `now_ms`**: what it reads its
    /// parts' progress from ([`Self::entrance`]). A capture draws at rest
    /// (`still`), and so does a host with motion off.
    pub fn entrance_begin(&mut self, def_id: i32, now_ms: f64, still: bool) {
        let on = self.motion && !still;
        if !on && !self.entrances.contains_key(&def_id) {
            return;
        }
        self.entrances.entry(def_id).or_default().begin(now_ms, on);
    }

    /// What window `def_id`'s frame reads its parts' progress from.
    pub fn entrance(&self, def_id: i32) -> Option<&super::motion::Entrance> {
        self.entrances.get(&def_id)
    }

    /// **The frame of window `def_id` ended**, `whole` or of its live layers
    /// alone.
    pub fn entrance_end(&mut self, def_id: i32, whole: bool) {
        if let Some(e) = self.entrances.get_mut(&def_id) {
            e.end(whole);
        }
    }

    /// **The windows something is coming in over at `now_ms`**: the ones a
    /// front draws another frame of. None at rest.
    pub fn entering(&self, now_ms: f64) -> Vec<i32> {
        self.entrances
            .iter()
            .filter(|(_, e)| e.moving(now_ms))
            .map(|(id, _)| *id)
            .collect()
    }
}

#[cfg(test)]
mod glide_tests {
    use super::Glide;
    use clausters_core::timing::transport_pass::{TransportPass, TransportReading};
    use web_time::{Duration, Instant};

    const RATE: f64 = 48_000.0;
    const BLOCK: f64 = 1024.0;

    fn ms(n: f64) -> Duration {
        Duration::from_secs_f64(n / 1000.0)
    }

    /// Blocks every 21.3 ms, read every 16.7 ms: the line moves every frame,
    /// forward, and lands on each block's reading rather than past it.
    #[test]
    fn a_rolling_counter_moves_every_frame_between_blocks() {
        let t0 = Instant::now();
        let mut g = Glide::new(0.0, t0);
        let period = BLOCK / RATE * 1000.0;
        let mut last = -1.0;
        let mut moved = 0;
        for frame in 1..60 {
            let now = t0 + ms(f64::from(frame) * 16.7);
            let blocks = (now.duration_since(t0).as_secs_f64() * 1000.0 / period).floor();
            g.seen(blocks * BLOCK, now, RATE);
            let at = g.at(now, RATE);
            assert!(at >= last, "never back: {at} after {last}");
            assert!(
                at <= (blocks + 1.0) * BLOCK,
                "no further than the next block"
            );
            if at > last {
                moved += 1;
            }
            last = at;
        }
        assert!(moved >= 57, "moved on {moved} of 59 frames");
    }

    /// **Blocks of 512 frames read every 33 ms, a frame late now and then**:
    /// every read finds a new block, of an age it cannot know, and the line
    /// still moves by what the time moved, within a few frames, from frame
    /// to frame; never past what the engine played.
    #[test]
    fn a_counter_read_slower_than_its_blocks_moves_evenly() {
        const SMALL: f64 = 512.0;
        let t0 = Instant::now();
        let mut g = Glide::new(0.0, t0);
        let block = SMALL / RATE * 1000.0;
        let (mut last, mut last_t) = (0.0, 0.0);
        for frame in 1..90 {
            let t = f64::from(frame) * 33.3 + if frame % 7 == 0 { 4.0 } else { 0.0 };
            let now = t0 + ms(t);
            let played = (t / block).floor() * SMALL;
            g.seen(played, now, RATE);
            let at = g.at(now, RATE);
            assert!(
                at <= t / 1000.0 * RATE + 1.0,
                "never past the engine: {at} at {t}"
            );
            if frame > 10 {
                let moved = at - last;
                let elapsed = (t - last_t) / 1000.0 * RATE;
                assert!(
                    (moved - elapsed).abs() < 64.0,
                    "frame {frame}: moved {moved} in {elapsed}"
                );
            }
            (last, last_t) = (at, t);
        }
    }

    /// A counter that stops is drawn where it stopped once a period and a
    /// half passes with no block.
    #[test]
    fn a_stopped_counter_is_drawn_as_it_reads() {
        let t0 = Instant::now();
        let mut g = Glide::new(0.0, t0);
        for i in 1..=4 {
            g.seen(f64::from(i) * BLOCK, t0 + ms(f64::from(i) * 21.3), RATE);
        }
        let last = t0 + ms(4.0 * 21.3);
        assert!(
            g.at(last + ms(10.0), RATE) > 4.0 * BLOCK,
            "carried while rolling"
        );
        assert_eq!(g.at(last + ms(40.0), RATE), 4.0 * BLOCK, "stopped");
    }

    /// A locate after a stop is not a roll, however near it lands.
    #[test]
    fn a_locate_after_a_stop_is_not_carried() {
        let t0 = Instant::now();
        let mut g = Glide::new(0.0, t0);
        let later = t0 + Duration::from_secs(10);
        g.seen(2.0 * RATE, later, RATE);
        assert_eq!(g.at(later + ms(100.0), RATE), 2.0 * RATE);
    }

    /// A locate is not a roll, and a wrap while rolling draws from where it
    /// wrapped to.
    #[test]
    fn a_locate_is_drawn_where_it_lands_and_a_wrap_keeps_rolling() {
        let t0 = Instant::now();
        let mut g = Glide::new(0.0, t0);
        g.seen(96_000.0, t0 + ms(5.0), RATE);
        assert_eq!(g.at(t0 + ms(10.0), RATE), 96_000.0, "a jump is not carried");
        for i in 1..=4 {
            g.seen(
                96_000.0 + f64::from(i) * BLOCK,
                t0 + ms(5.0 + f64::from(i) * 21.3),
                RATE,
            );
        }
        let wrapped = t0 + ms(5.0 + 5.0 * 21.3);
        g.seen(1_000.0, wrapped, RATE);
        let at = g.at(wrapped + ms(8.0), RATE);
        assert!(
            at > 1_000.0 && at < 1_000.0 + BLOCK,
            "rolls on from the wrap: {at}"
        );
    }

    /// **A loop shorter than a block is drawn inside it**: the clock is
    /// carried and the position placed on the pass, so the line never runs
    /// past the loop's end -- a single cycle, and a loop that divides the
    /// block, which reads the same sample every block and still moves.
    #[test]
    fn a_short_loop_is_carried_inside_it() {
        for (start, len) in [(1_000u64, 109u64), (2_000, 512)] {
            let t0 = Instant::now();
            let mut g = Glide::new(0.0, t0);
            let period = BLOCK / RATE * 1000.0;
            let pass = TransportPass {
                rolling: true,
                looping: Some((start, start + len)),
                end: None,
            };
            let at_clock = |clock: f64| start as f64 + clock.rem_euclid(len as f64);
            let mut moved = 0;
            let mut last = -1.0;
            for frame in 1..60 {
                let now = t0 + ms(f64::from(frame) * 16.7);
                let blocks = (now.duration_since(t0).as_secs_f64() * 1000.0 / period).floor();
                let clock = blocks * BLOCK;
                let reading = TransportReading {
                    clock: clock as u64,
                    position: at_clock(clock) as u64,
                    pass,
                    ..TransportReading::default()
                };
                g.seen(clock, now, RATE);
                let drawn = reading.position_at(g.at(now, RATE));
                assert!(
                    (start as f64..(start + len) as f64).contains(&drawn),
                    "{drawn} outside the loop at {start}+{len}"
                );
                if drawn != last {
                    moved += 1;
                }
                last = drawn;
            }
            // A frame that sees a new block draws it as read, and a loop that
            // divides the block reads the same sample every block: it moves
            // on the frames between, where a position carried alone was drawn
            // stopped.
            assert!(moved >= 20, "moved on {moved} of 59 frames over {len}");
        }
    }

    /// Stopped, the reading is drawn as it is, whatever the clock was
    /// carried to.
    #[test]
    fn a_stopped_pass_is_not_carried() {
        let reading = TransportReading {
            clock: 4096,
            position: 300,
            ..TransportReading::default()
        };
        assert_eq!(reading.position_at(5000.0), 300.0);
    }
}
