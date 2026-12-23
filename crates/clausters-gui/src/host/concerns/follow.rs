//! **A group's view following the playing cursor**: the mode an application
//! states on a navigation group ([`Follow`], the `follow` key), and the host
//! moving the group's view from the transport on each tick, read as a
//! playhead is read, so no client sends the view on every frame.
//!
//! A pass is the stretch the transport plays, and **outside one the view is
//! the hand's**: a mode chosen, a locate or a scroll while nothing plays moves
//! no view to the cursor. **A hand down on what the
//! group shows holds the follow while it is down, and only then**
//! ([`Following::held`](crate::host::timeline::Following::held)): what it
//! drags does not slide under it, and when it lets go the view follows
//! again. Nothing else holds it -- a wheel, a key, a view an owner states
//! again, a zoom (which keeps the cursor where it stands on screen) -- so the
//! mode the menu ticks is always what the view does once no hand is on it.
//! The view a pass left is told once, when it ends, with the event a pan
//! sends (`"view" start len`), so the owner of the window's state hears where
//! it stands without a message a frame.

use crate::host::gestures::{GestureEffect, emit_view, view_args};
use crate::host::timeline::{Follow, GroupKey};
use crate::host::world::HeadClocks;
use crate::host::{Host, HostEffect};

impl Host {
    /// **Group of widget `id` follows the playing cursor by `mode`** (the
    /// `follow` key): from the next tick on if the transport is playing.
    /// A mode stated again changes nothing, so an owner that restates its
    /// window's props (a cursor moved, a unit chosen) does not take the view
    /// back from a hand that holds it. Answers whether `id` is in a group.
    pub(crate) fn set_follow(&mut self, id: i32, mode: Follow) -> bool {
        let Some(key) = self.timeline_key(id) else {
            return false;
        };
        let following = self.timelines.follows.entry(key).or_default();
        if following.mode != mode {
            following.mode = mode;
            following.held = false;
        }
        true
    }

    /// Group `key`'s follow, `Off` where none was stated.
    pub fn follow_mode(&self, key: GroupKey) -> Follow {
        self.timelines
            .follows
            .get(&key)
            .map_or(Follow::Off, |f| f.mode)
    }

    /// **Where group `key`'s follow holds the cursor while it plays**, `None`
    /// where it does not follow now (no mode, stopped, or held): the point
    /// a zoom keeps in place, so the follow goes on over the new length
    /// with the cursor where it stood on screen
    /// ([`Host::zoom_timeline`]).
    pub(crate) fn following_head(&self, key: GroupKey) -> Option<f64> {
        self.timelines
            .follows
            .get(&key)
            .filter(|f| f.mode != Follow::Off && f.rolling && !f.held)
            .and_then(|f| f.head)
    }

    /// **A hand is down on what group `key` shows**: while the transport
    /// plays, the view is the hand's until it lets go
    /// ([`Host::let_go_follows`]).
    fn hold_follow(&mut self, key: GroupKey) {
        if let Some(following) = self.timelines.follows.get_mut(&key)
            && following.rolling
        {
            following.held = true;
        }
    }

    /// **A hand is down on widget `id`** or on what it holds: the follow of
    /// the group it shows, its own or its nearest timeline ancestor's, is
    /// held until the hand lets go. A press on anything else (a fader of a
    /// mixer) leaves the view following.
    pub(crate) fn hold_follow_under(&mut self, id: i32) {
        if self.timelines.follows.is_empty() {
            return;
        }
        let mut at = Some(id);
        while let Some(id) = at {
            if let Some(key) = self.timeline_key(id) {
                self.hold_follow(key);
                return;
            }
            at = self.registry.get(id).and_then(|w| w.parent);
        }
    }

    /// **The hand let go**: every view it held follows again, from the next
    /// tick, as its mode says.
    pub(crate) fn let_go_follows(&mut self) {
        for following in self.timelines.follows.values_mut() {
            following.held = false;
        }
    }

    /// **The pass of group `key` ended**: answers whether the follow moved
    /// its view in it, so the caller tells where it left it, once.
    fn end_pass(&mut self, key: GroupKey) -> bool {
        let Some(f) = self.timelines.follows.get_mut(&key) else {
            return false;
        };
        let moved = f.rolling && f.moved;
        f.rolling = false;
        f.moved = false;
        f.head = None;
        moved
    }

    /// **The owner set where widget `id`'s group's playhead stands**: a
    /// transport stopped (no anchor left to sweep from) ends the follow's
    /// pass there, and the view it left is told then, without waiting for
    /// a tick a stopped transport may not ask for.
    pub(crate) fn follow_after_set(&mut self, id: i32, effects: &mut Vec<HostEffect>) {
        let Some(key) = self.timeline_key(id) else {
            return;
        };
        let stopped = self
            .timelines
            .state(key)
            .is_some_and(|state| state.playhead_at < 0.0);
        if !stopped || !self.end_pass(key) {
            return;
        }
        let (Some(def_id), Some(args)) = (self.registry.root_of(id), view_args(self, id)) else {
            return;
        };
        let seq = self.stamp(def_id, id);
        let message = self.event_message(id, seq, args);
        if !self.deliver_to_owner(def_id, &message) {
            effects.push(HostEffect::Emit { def_id, message });
        }
    }

    /// **Moves group `key`'s view to start at `start`** (clamped to its
    /// span), holding no follow: the door a view that follows something
    /// moves by. Answers the roots to draw again.
    pub(crate) fn move_timeline_view(&mut self, key: GroupKey, start: f64) -> Vec<i32> {
        let span = self.timeline_span(key);
        let Some(time) = self.timelines.states.get_mut(&key) else {
            return Vec::new();
        };
        time.edit(|state| state.nav.set_start(start, span));
        self.timeline_roots(key)
    }

    /// **The tick's follow, for window `def_id`**: each group shown in it
    /// that follows has its view moved to where its mode puts the cursor
    /// read from `clocks` (the window's playheads' clocks, as the frame
    /// draws them), and a pass that ended tells the view it left. Answers
    /// what to draw again and what to tell, for the front to carry out as
    /// a gesture's effects; nothing at all while no group follows.
    pub fn follow_heads(&mut self, def_id: i32, clocks: &HeadClocks) -> Vec<GestureEffect> {
        self.follow(def_id, clocks, true)
    }

    /// **The follow, as a frame of window `def_id` is about to be drawn**,
    /// with the clocks that frame draws its playheads by: the views moved to
    /// where the cursor is now, so the cursor drawn stands where the follow
    /// puts it. Moved only on the tick, a view stood still between two ticks
    /// while the cursor drawn on every frame walked on, and jumped back with
    /// the next: the cursor lagged and leapt. Tells nothing: the end of a
    /// pass is the tick's to tell. Answers what the frame is to draw.
    pub fn follow_frame(&mut self, def_id: i32, clocks: &HeadClocks) -> Vec<GestureEffect> {
        self.follow(def_id, clocks, false)
    }

    /// The follow of [`follow_heads`](Self::follow_heads), telling the end
    /// of a pass when `tell`.
    fn follow(&mut self, def_id: i32, clocks: &HeadClocks, tell: bool) -> Vec<GestureEffect> {
        let mut out = Vec::new();
        if self
            .timelines
            .follows
            .values()
            .all(|f| f.mode == Follow::Off)
        {
            return out;
        }
        // one member a group, one that bounds its axis where there is one
        let mut members = self.timeline_members();
        members.retain(|m| m.root == def_id);
        members.sort_by_key(|m| !m.bounds);
        let mut seen: Vec<GroupKey> = Vec::new();
        for m in members {
            if seen.contains(&m.key) {
                continue;
            }
            seen.push(m.key);
            let Some(following) = self.timelines.follows.get(&m.key).copied() else {
                continue;
            };
            if following.mode == Follow::Off {
                continue;
            }
            let Some(state) = self.timelines.state(m.key) else {
                continue;
            };
            // a transport stopped keeps its position, so it is asked whether
            // it runs and not only where it stands
            let head = state
                .swept_at(clocks.at(Some(m.id)))
                .filter(|_| clocks.runs(Some(m.id)));
            let Some(head) = head else {
                // stopped: a pass that moved the view tells where it left it
                if tell && self.end_pass(m.key) {
                    emit_view(self, &mut out, def_id, m.id);
                }
                continue;
            };
            let Some(f) = self.timelines.follows.get_mut(&m.key) else {
                continue;
            };
            // a pass that starts follows again, whatever held the last one
            if !f.rolling {
                f.rolling = true;
                f.held = false;
            }
            if f.held {
                continue;
            }
            f.head = Some(head);
            let Some(to) = following.mode.start_for(
                head,
                state.nav.start,
                state.nav.len,
                self.timelines.drawn_px(m.key),
            ) else {
                continue;
            };
            let roots = self.move_timeline_view(m.key, to);
            let moved = self
                .timelines
                .state(m.key)
                .is_some_and(|after| after.nav.start != state.nav.start);
            if moved {
                if let Some(f) = self.timelines.follows.get_mut(&m.key) {
                    f.moved = true;
                }
                // a page turned is a new picture; a continuous follow moves
                // the one each window keeps
                let redraw = match following.mode {
                    Follow::Continuous => GestureEffect::Scroll,
                    _ => GestureEffect::Redraw,
                };
                out.extend(roots.into_iter().map(redraw));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use crate::host::gestures::GestureEffect;
    use crate::host::protocol::{ClientId, GUI_DEF, GUI_SET};
    use crate::host::timeline::{Follow, GroupKey};
    use crate::host::world::HeadClocks;
    use crate::host::{Host, HostEffect};
    use clausters_core::wire::osc::{OscMessage, OscPacket, OscType};

    fn from() -> ClientId {
        ClientId::Udp(std::net::SocketAddr::from((
            std::net::Ipv4Addr::LOCALHOST,
            9000,
        )))
    }

    /// A window with one roll over 48000 frames, its view the first tenth.
    fn host(follow: &str) -> Host {
        let mut host = Host::new();
        let tree = format!(
            r#"{{"type":"window","children":[
                {{"id":10,"type":"notes","sample_rate":48000,"autofit":false,
                  "notes":[0,48000,60,100,0],"view_start":0,"view_len":4800{follow}}}]}}"#
        );
        host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: GUI_DEF.into(),
                args: vec![OscType::Int(1), OscType::String(tree)],
            }),
            from(),
        );
        host.set_timeline_total(10, 48000);
        host.set_timeline_view(10, Some(0.0), Some(4800.0));
        host
    }

    fn set(host: &mut Host, key: &str, value: OscType) -> Vec<HostEffect> {
        host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: GUI_SET.into(),
                args: vec![OscType::Int(10), OscType::String(key.into()), value],
            }),
            from(),
        )
    }

    fn start(host: &Host) -> f64 {
        host.timelines()
            .nav(GroupKey::Solo(10))
            .expect("a group")
            .start
    }

    /// **A view that follows continuously holds the cursor at its middle**,
    /// moved by the host on each tick from the clock alone, and tells where
    /// it left the view once, when the pass ends.
    #[test]
    fn a_continuous_follow_holds_the_cursor_at_the_middle() {
        let mut host = host(r#","follow":"continuous""#);
        assert_eq!(host.follow_mode(GroupKey::Solo(10)), Follow::Continuous);
        set(&mut host, "playhead_at", OscType::Double(0.0));
        let effects = host.follow_heads(1, &HeadClocks::uniform(10_000.0));
        assert!(
            effects
                .iter()
                .any(|e| matches!(e, GestureEffect::Scroll(1))),
            "the window moves its picture: {effects:?}"
        );
        assert_eq!(start(&host), 10_000.0 - 2400.0);
        let effects = host.follow_heads(1, &HeadClocks::uniform(20_000.0));
        assert_eq!(start(&host), 20_000.0 - 2400.0);
        assert!(
            !effects
                .iter()
                .any(|e| matches!(e, GestureEffect::Emit { .. })),
            "nothing is told while it plays"
        );
        // the transport stops: the view it left is told, once, as the stop
        // is set, and no tick tells it again
        let effects = set(&mut host, "playhead_at", OscType::Double(-1.0));
        let told: Vec<_> = effects
            .iter()
            .filter_map(|e| match e {
                HostEffect::Emit { message, .. } => Some(&message.args),
                _ => None,
            })
            .collect();
        assert_eq!(told.len(), 1, "{effects:?}");
        assert!(
            told[0].contains(&OscType::String("view".into()))
                && told[0].contains(&OscType::Double(20_000.0 - 2400.0)),
            "{told:?}"
        );
        assert!(
            host.follow_heads(1, &HeadClocks::uniform(20_000.0))
                .is_empty()
        );
    }

    /// **A frame moves the view with its own clock and tells nothing**: the
    /// cursor it draws stands where the follow puts it, and the end of a
    /// pass is left to the tick, which tells it once.
    #[test]
    fn a_frame_moves_the_view_with_its_clock_and_tells_nothing() {
        let mut host = host(r#","follow":"continuous""#);
        set(&mut host, "playhead_at", OscType::Double(0.0));
        host.follow_heads(1, &HeadClocks::uniform(10_000.0));
        let effects = host.follow_frame(1, &HeadClocks::uniform(10_480.0));
        assert_eq!(
            start(&host),
            10_480.0 - 2400.0,
            "where the frame's cursor is"
        );
        assert!(effects.contains(&GestureEffect::Scroll(1)), "{effects:?}");
        set(&mut host, "playhead_at", OscType::Double(-1.0));
        assert!(
            host.follow_frame(1, &HeadClocks::uniform(10_480.0))
                .iter()
                .all(|e| !matches!(e, GestureEffect::Emit { .. })),
            "a frame tells nothing"
        );
    }

    /// **A view that follows continuously moves by whole pixels** of the
    /// axis as it was last drawn, so that a frame moves the picture rather
    /// than drawing it again, and the cursor stands within a pixel of the
    /// middle.
    #[test]
    fn a_continuous_follow_moves_by_whole_pixels() {
        let mut host = host(r#","follow":"continuous""#);
        set(&mut host, "playhead_at", OscType::Double(0.0));
        // drawn 1000 pixels wide: a pixel is 4.8 frames
        host.timelines().note_px(GroupKey::Solo(10), 1000.0);
        let mut last = None;
        for clock in [10_000.0, 10_001.0, 10_313.7, 13_000.0] {
            host.follow_heads(1, &HeadClocks::uniform(clock));
            let at = start(&host);
            let pixels = at / 4.8;
            // whole within what the group's time keeps of a frame
            assert!((pixels - pixels.round()).abs() < 1e-3, "{at} at {clock}");
            assert!((clock - 2400.0 - at).abs() <= 2.4, "{at} at {clock}");
            if let Some(last) = last {
                let moved: f64 = (at - last) / 4.8;
                assert!((moved - moved.round()).abs() < 1e-3, "{moved} pixels");
            }
            last = Some(at);
        }
    }

    /// **A page turns when the cursor reaches the view's end**, and holds
    /// still while the cursor crosses it.
    #[test]
    fn a_page_turns_at_the_view_s_end() {
        let mut host = host("");
        set(&mut host, "follow", OscType::String("page".into()));
        set(&mut host, "playhead_at", OscType::Double(0.0));
        host.follow_heads(1, &HeadClocks::uniform(3000.0));
        assert_eq!(start(&host), 0.0, "the cursor is on the page");
        let effects = host.follow_heads(1, &HeadClocks::uniform(4800.0));
        assert_eq!(start(&host), 4800.0, "the page turned");
        assert!(
            effects.contains(&GestureEffect::Redraw(1)),
            "a page turned is a new picture: {effects:?}"
        );
        host.follow_heads(1, &HeadClocks::uniform(7000.0));
        assert_eq!(start(&host), 4800.0);
    }

    /// **A zoom while the view follows keeps it following**: the cursor
    /// stands where it stood on screen, at the middle of a continuous
    /// follow and where it was on a page, the follow goes on over the new
    /// length, and the mode it states is the one it keeps.
    #[test]
    fn a_zoom_keeps_the_follow_and_the_cursor_where_it_stands() {
        let mut host = host(r#","follow":"continuous""#);
        set(&mut host, "playhead_at", OscType::Double(0.0));
        host.follow_heads(1, &HeadClocks::uniform(10_000.0));
        assert_eq!(start(&host), 10_000.0 - 2400.0);
        // the pointer's anchor at the view's left edge: the cursor wins
        host.zoom_timeline(10, 2.0, 0.0);
        assert_eq!(start(&host), 10_000.0 - 4800.0, "the cursor at the middle");
        host.follow_heads(1, &HeadClocks::uniform(12_000.0));
        assert_eq!(start(&host), 12_000.0 - 4800.0, "it follows on");
        assert_eq!(host.follow_mode(GroupKey::Solo(10)), Follow::Continuous);

        let mut paged = self::host("");
        let host = &mut paged;
        set(host, "follow", OscType::String("page".into()));
        set(host, "playhead_at", OscType::Double(0.0));
        host.follow_heads(1, &HeadClocks::uniform(3000.0));
        // the cursor at five eighths of the page, a zoom in by two
        host.zoom_timeline(10, 0.5, 0.0);
        assert_eq!(start(host), 3000.0 - 2400.0 * 0.625, "where it stood");
        host.follow_heads(1, &HeadClocks::uniform(3500.0));
        assert_eq!(start(host), 1500.0, "the page holds while it crosses");
        host.follow_heads(1, &HeadClocks::uniform(3900.0));
        assert_eq!(start(host), 3900.0, "and turns at its end");
    }

    /// **A view set to a new length while following keeps following**
    /// (the window zoomed to fit, or to the selection), and so does one moved
    /// at its length.
    #[test]
    fn a_view_set_to_a_new_length_keeps_the_follow() {
        let mut host = host(r#","follow":"continuous""#);
        set(&mut host, "playhead_at", OscType::Double(0.0));
        host.follow_heads(1, &HeadClocks::uniform(10_000.0));
        host.set_timeline_view(10, Some(2000.0), Some(9600.0));
        host.follow_heads(1, &HeadClocks::uniform(12_000.0));
        assert_eq!(start(&host), 12_000.0 - 4800.0, "it follows on");
        host.set_timeline_view(10, Some(30_000.0), Some(9600.0));
        host.follow_heads(1, &HeadClocks::uniform(13_000.0));
        assert_eq!(start(&host), 13_000.0 - 4800.0, "a move at its length too");
    }

    /// **At the ends of the axis a zoom while following stays inside it**,
    /// and the follow goes on: near the start the view starts at zero, and
    /// near the end it ends at the axis' end.
    #[test]
    fn a_zoom_while_following_at_the_ends_stays_on_the_axis() {
        let mut host = host(r#","follow":"continuous""#);
        set(&mut host, "playhead_at", OscType::Double(0.0));
        host.follow_heads(1, &HeadClocks::uniform(1000.0));
        assert_eq!(start(&host), 0.0);
        host.zoom_timeline(10, 4.0, 1.0);
        assert_eq!(start(&host), 0.0, "never before the start");
        host.follow_heads(1, &HeadClocks::uniform(20_000.0));
        assert_eq!(start(&host), 20_000.0 - 9600.0, "it follows on");
        host.follow_heads(1, &HeadClocks::uniform(47_500.0));
        let end = |host: &Host| {
            let nav = host.timelines().nav(GroupKey::Solo(10)).unwrap();
            nav.start + nav.len
        };
        let before = end(&host);
        host.zoom_timeline(10, 0.25, 0.0);
        assert!(end(&host) <= before + 1e-6, "never past the end");
        host.follow_heads(1, &HeadClocks::uniform(47_900.0));
        let nav = host.timelines().nav(GroupKey::Solo(10)).unwrap();
        assert!(
            (nav.start..nav.start + nav.len).contains(&47_900.0),
            "the cursor is in the view: {nav:?}"
        );
    }

    /// **A hand down holds the follow while it is down, and only then**: a
    /// pan under it stays, a mode its owner states again does not take the
    /// view back, and as the hand lets go the view follows again -- the mode
    /// the menu ticks is what the view does.
    #[test]
    fn a_hand_holds_the_follow_while_it_is_down() {
        let mut host = host(r#","follow":"continuous""#);
        set(&mut host, "playhead_at", OscType::Double(0.0));
        host.follow_heads(1, &HeadClocks::uniform(10_000.0));
        host.hold_follow_under(10);
        host.pan_timeline(10, 30_000.0);
        set(&mut host, "follow", OscType::String("continuous".into()));
        host.follow_heads(1, &HeadClocks::uniform(12_000.0));
        assert_eq!(start(&host), 30_000.0, "the view is the hand's");
        host.let_go_follows();
        host.follow_heads(1, &HeadClocks::uniform(12_500.0));
        assert_eq!(
            start(&host),
            12_500.0 - 2400.0,
            "it follows as the hand lets go"
        );
        assert_eq!(host.follow_mode(GroupKey::Solo(10)), Follow::Continuous);
    }

    /// **The hand is the gesture machine's**: a press and a drag on what a
    /// following view shows hold it, the mode stays the one stated, and the
    /// release gives the view back to the follow.
    #[test]
    fn a_press_holds_the_follow_and_its_release_lets_go() {
        use crate::host::gestures::{GestureCtx, Gestures};
        let mut host = host(r#","follow":"continuous""#);
        set(&mut host, "playhead_at", OscType::Double(0.0));
        host.follow_heads(1, &HeadClocks::uniform(10_000.0));
        let rect = host
            .layout_window(1, 400, 200)
            .and_then(|placed| placed.into_iter().find(|p| p.widget.id == Some(10)))
            .expect("the roll is placed")
            .rect;
        let (x, y) = (
            f64::from(rect.x + rect.w * 0.5),
            f64::from(rect.y + rect.h * 0.5),
        );
        let mut hand = Gestures::default();
        let ctx = GestureCtx::new(1, 400, 200);
        hand.press(&mut host, &ctx, x, y);
        hand.drag_to(&mut host, &ctx, x - 60.0, y);
        let held = start(&host);
        host.follow_heads(1, &HeadClocks::uniform(12_000.0));
        assert_eq!(
            start(&host),
            held,
            "the view is the hand's while it is down"
        );
        assert_eq!(host.follow_mode(GroupKey::Solo(10)), Follow::Continuous);
        hand.release(&mut host, &ctx, x - 60.0, y);
        host.follow_heads(1, &HeadClocks::uniform(12_500.0));
        assert_eq!(
            start(&host),
            12_500.0 - 2400.0,
            "and the follow's once it lets go"
        );
    }

    /// **Nothing but a hand down holds it**: a pan of the wheel, a view an
    /// owner states again at its length, are followed over at the next tick.
    #[test]
    fn a_pan_with_no_hand_down_is_followed_over() {
        let mut host = host(r#","follow":"continuous""#);
        set(&mut host, "playhead_at", OscType::Double(0.0));
        host.follow_heads(1, &HeadClocks::uniform(10_000.0));
        host.pan_timeline(10, 30_000.0);
        host.follow_heads(1, &HeadClocks::uniform(11_000.0));
        assert_eq!(start(&host), 11_000.0 - 2400.0, "a wheel's pan");
        host.set_timeline_view(10, Some(30_000.0), Some(4800.0));
        host.follow_heads(1, &HeadClocks::uniform(12_000.0));
        assert_eq!(start(&host), 12_000.0 - 2400.0, "an owner's view");
    }

    /// **The follow is an axis' property**: named in a def as the x axis'
    /// `follow`, it is the group's from the start.
    #[test]
    fn a_def_names_the_follow_on_its_axis() {
        let mut host = host(r#","axes":{"x":{"follow":"page"}}"#);
        assert_eq!(host.follow_mode(GroupKey::Solo(10)), Follow::Page);
        set(&mut host, "playhead_at", OscType::Double(0.0));
        host.follow_heads(1, &HeadClocks::uniform(4800.0));
        assert_eq!(start(&host), 4800.0);
    }

    /// **A window drawn again states its follow afresh**: the def that
    /// redefines it names the new mode on the same member.
    #[test]
    fn a_window_drawn_again_states_its_follow_afresh() {
        let mut host = host(r#","follow":"page""#);
        let tree = r#"{"type":"window","children":[
            {"id":10,"type":"notes","sample_rate":48000,"autofit":false,
             "notes":[0,48000,60,100,0],"follow":"continuous"}]}"#;
        host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: GUI_DEF.into(),
                args: vec![OscType::Int(1), OscType::String(tree.into())],
            }),
            from(),
        );
        assert_eq!(host.follow_mode(GroupKey::Solo(10)), Follow::Continuous);
    }

    /// **A view that does not follow is never moved**, and costs the tick
    /// nothing.
    #[test]
    fn a_view_that_does_not_follow_stays() {
        let mut host = host("");
        set(&mut host, "playhead_at", OscType::Double(0.0));
        assert!(
            host.follow_heads(1, &HeadClocks::uniform(10_000.0))
                .is_empty()
        );
        assert_eq!(start(&host), 0.0);
        set(&mut host, "follow", OscType::String("continuous".into()));
        set(&mut host, "follow", OscType::String("off".into()));
        assert!(
            host.follow_heads(1, &HeadClocks::uniform(10_000.0))
                .is_empty()
        );
        assert_eq!(start(&host), 0.0);
    }

    /// **A stopped transport moves no view**, though its position is still
    /// read: the mode chosen with the cursor out of sight, and a view a hand
    /// set, stay where they are until a pass starts.
    #[test]
    fn a_stopped_transport_leaves_the_view_where_it_is() {
        let mut stopped = HeadClocks::uniform(20_000.0);
        stopped.stopped.insert(None);
        for mode in ["page", "continuous"] {
            let mut host = host("");
            set(&mut host, "playhead_at", OscType::Double(0.0));
            set(&mut host, "follow", OscType::String(mode.into()));
            assert!(host.follow_heads(1, &stopped).is_empty(), "{mode}");
            assert_eq!(start(&host), 0.0, "{mode} chosen moves nothing");
            host.follow_heads(1, &HeadClocks::uniform(20_000.0));
            assert!(start(&host) > 0.0, "{mode} follows a pass");
            assert!(
                !host.follow_heads(1, &stopped).is_empty(),
                "its end is told"
            );
            host.set_timeline_view(10, Some(1000.0), None);
            assert!(host.follow_heads(1, &stopped).is_empty(), "{mode}");
            host.follow_frame(1, &stopped);
            assert_eq!(start(&host), 1000.0, "{mode} leaves the view set");
        }
    }
}
