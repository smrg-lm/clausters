//! **The clip lamps of every meter, over the windows**: put out where a hand
//! put one out ([`Take::lamps_out`]) and where a pass begins
//! ([`Element::pass_began`]).
//!
//! A lamp is an element's own state, and what clears it is known here: which
//! windows read the same engine, and when a transport starts to roll.
//!
//! [`Take::lamps_out`]: crate::host::widget::element::Take::lamps_out
//! [`Element::pass_began`]: crate::host::widget::element::Element::pass_began

use std::sync::Arc;

use crate::host::Host;
use crate::host::seams::BusSource;
use crate::host::widget::element::Metered;
use crate::host::widget::{Widget, WidgetKind};
use crate::host::world::HeadClock;

impl Host {
    /// **A hand put out the lamps over `metered` in window `def_id`**: every
    /// other element over those buses, in every window that reads the same
    /// engine, puts its own out. Answers the windows that changed.
    pub(crate) fn lamps_out(&mut self, def_id: i32, metered: Metered) -> Vec<i32> {
        let engine = |host: &Host, def: i32| {
            host.source_of(def)
                .map(|source| Arc::as_ptr(&source).cast::<()>())
        };
        let of = engine(self, def_id);
        let windows: Vec<i32> = self
            .window_defs
            .keys()
            .copied()
            .filter(|def| engine(self, *def) == of)
            .collect();
        let mut changed = Vec::new();
        for def in windows {
            let Some(tree) = self.window_defs.unmarked(def) else {
                continue;
            };
            let mut out = false;
            tree.walk_mut(&mut |widget| {
                if let WidgetKind::Custom(el) = &mut widget.kind {
                    out |= el.lamps_out(metered);
                }
            });
            if out {
                changed.push(def);
            }
        }
        changed
    }

    /// **The transports window `def_id` reads that started to roll since its
    /// last tick**, told to the elements that read them. Asked before the
    /// tick, so what the new pass is first read as is not cleared with what
    /// the one before left. A window is ticked until it has read its
    /// transport stopped, so a stop is seen here even though nothing ticks
    /// after it.
    pub(crate) fn passes_begun(&mut self, def_id: i32, source: Option<&dyn BusSource>) {
        let mut began = Vec::new();
        for transport in self.transports_drawn(def_id) {
            let rolls = source
                .and_then(|source| source.transport_reading(transport))
                .map(|reading| reading.pass.rolling)
                .or_else(|| {
                    let seen = self.activity.transports.get(&transport)?;
                    Some(seen.rolling)
                })
                .unwrap_or(false);
            let rolled = self.rolled.insert((def_id, transport), rolls);
            if rolls && rolled == Some(false) {
                began.push(transport);
            }
        }
        if began.is_empty() {
            return;
        }
        let clocks = &self.head_clocks;
        let window = clocks.get(&def_id).copied().unwrap_or(self.head_clock);
        if let Some(tree) = self.window_defs.unmarked(def_id) {
            tell(tree, window, &|id| clocks.get(&id).copied(), &began);
        }
    }
}

/// Tells every element of `widget`'s tree that reads one of `began`: its own
/// clock, or its nearest ancestor's.
fn tell(
    widget: &mut Widget,
    clock: HeadClock,
    of: &impl Fn(i32) -> Option<HeadClock>,
    began: &[usize],
) {
    let clock = widget.id.and_then(of).unwrap_or(clock);
    if let (WidgetKind::Custom(el), HeadClock::Transport(transport)) = (&mut widget.kind, clock)
        && began.contains(&transport)
    {
        el.pass_began();
    }
    for child in &mut widget.children {
        tell(child, clock, of, began);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

    use clausters_core::timing::transport_pass::{TransportPass, TransportReading};
    use serde_json::json;

    use super::*;
    use crate::host::guidef::GuiNode;

    /// An engine whose transport 3 rolls when told, over buses past full
    /// scale while it does.
    struct Engine(AtomicBool);

    impl BusSource for Engine {
        fn control(&self, _index: usize) -> f32 {
            if self.0.load(Relaxed) { 1.5 } else { 0.0 }
        }
        fn level(&self, _bus: i32) -> f32 {
            0.0
        }
        fn transport_reading(&self, transport: usize) -> Option<TransportReading> {
            (transport == 3).then(|| TransportReading {
                pass: TransportPass {
                    rolling: self.0.load(Relaxed),
                    ..TransportPass::default()
                },
                ..TransportReading::default()
            })
        }
    }

    fn meter(host: &mut Host, id: i32) -> &mut Box<dyn crate::host::widget::element::Element> {
        let tree = host.window_defs.unmarked(1).expect("the window");
        match &mut tree.find_mut(id).expect("the meter").kind {
            WidgetKind::Custom(el) => el,
            _ => panic!("a meter is an element"),
        }
    }

    /// **A stop leaves the lamps lit and the next play puts them out**, on
    /// the meters that read that transport and no other.
    #[test]
    fn a_play_puts_the_lamps_out_and_a_stop_does_not() {
        let mut host = Host::new();
        let tree = json!({"type": "window", "children": [
            {"id": 11, "type": "meter", "bus": 4, "rate": "control", "scale": "db"},
            {"id": 12, "type": "meter", "bus": 4, "rate": "control", "scale": "db"},
        ]});
        host.define(1, serde_json::from_value::<GuiNode>(tree).unwrap());
        host.head_clocks.insert(1, HeadClock::Transport(3));
        host.head_clocks.insert(12, HeadClock::Device);
        let engine = Engine(AtomicBool::new(false));
        let mut histories = std::collections::HashMap::new();
        let mut tick = |host: &mut Host, rolls: bool| {
            engine.0.store(rolls, Relaxed);
            crate::host::front::window::tick_window(
                host,
                1,
                &mut histories,
                Some((&engine, 48_000.0)),
                0.03,
            );
        };
        // a lamp that was lit is one a press on it puts out
        let lit = |host: &mut Host, id: i32| {
            let metered = Metered {
                rate: crate::host::widget::Rate::Control,
                bus: 4,
                channels: 1,
            };
            let mut again = meter(host, id).clone_box();
            again.lamps_out(metered)
        };
        tick(&mut host, false);
        tick(&mut host, true);
        assert!(lit(&mut host, 11), "the pass went past full scale");
        tick(&mut host, false);
        tick(&mut host, false);
        assert!(lit(&mut host, 11), "stopped, it is still to be read");
        // the play, before anything of it is past full scale
        engine.0.store(true, Relaxed);
        host.passes_begun(1, Some(&engine));
        assert!(!lit(&mut host, 11));
        assert!(lit(&mut host, 12), "it reads another clock");
    }

    /// **A hand puts out one over everywhere it is shown.**
    #[test]
    fn a_press_puts_out_every_lamp_over_the_same_buses() {
        let mut host = Host::new();
        let tree = json!({"type": "window", "children": [
            {"id": 11, "type": "meter", "bus": 4, "rate": "control", "scale": "db"},
            {"id": 12, "type": "meter", "bus": 6, "rate": "control", "scale": "db"},
        ]});
        host.define(1, serde_json::from_value::<GuiNode>(tree).unwrap());
        let engine = Engine(AtomicBool::new(true));
        crate::host::front::window::tick_window(
            &mut host,
            1,
            &mut std::collections::HashMap::new(),
            Some((&engine, 48_000.0)),
            0.03,
        );
        let metered = |bus| Metered {
            rate: crate::host::widget::Rate::Control,
            bus,
            channels: 1,
        };
        assert_eq!(host.lamps_out(1, metered(4)), [1]);
        assert!(host.lamps_out(1, metered(4)).is_empty(), "out already");
        assert_eq!(host.lamps_out(1, metered(6)), [1], "the other's stayed");
    }
}
