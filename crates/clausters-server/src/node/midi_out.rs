//! The `midi_out` node: what it reads is sent out of a MIDI port.
//!
//! In the tree it is an instrument like any other -- notes reach it from its
//! event bus, from a lane and from `/node_event`, and a stop, a locate or a
//! lane's new data release them -- and it makes no sound: each event is
//! written as the MIDI 1.0 message it is and leaves the audio thread as a
//! reply of its block, with the sample it falls on
//! ([`crate::midi::outs::Outs`] takes it from there).
//!
//! A port hears bytes and no identities, so the node remembers which note each
//! key is: a note that ends is ended once, whichever way it was named, and a
//! key struck again while it sounds is let go first. It remembers what each
//! channel was last told as well: a controller, a bend, a pressure or a
//! program that says the same again is not sent, until a stop. What of a
//! channel falls on a note's own sample goes out before the note.

use crate::dsp::event_bus::{lane_of, transport_of};
use crate::dsp::events::{BusEvent, Kind};
use crate::dsp::{ProcessCtx, ReplyKind, ReplyMsg};
use crate::midi::midi1_of;
use crate::node::{ControlMap, SynthNode};

/// Messages one block sends, past which the rest are dropped.
const MESSAGES: usize = 256;

/// The sustain pedal's controller.
const PEDAL: u8 = 64;

/// What was last told of a channel nobody told.
const UNTOLD: u16 = u16::MAX;

/// What a channel holds besides its controllers, after them.
const BEND: usize = 128;
const PRESSURE: usize = 129;
const PROGRAM: usize = 130;
/// How many values a channel holds.
const VALUES: usize = 131;

/// **A message of a block**, in the order it goes out: by its sample, what a
/// channel is told before the notes there, and then as it was said.
#[derive(Clone, Copy, Default)]
struct Said {
    offset: u32,
    /// Whether it is a note's, after what its channel is told.
    after: bool,
    order: u16,
    bytes: [u8; 3],
}

/// The node: a key of a channel is one note at most.
pub struct MidiOutNode {
    /// The event bus it reads, or below 0 none: its one control.
    notes: f32,
    /// The note sounding on each key of each channel, 128 to a channel.
    held: Box<[Option<BusEvent>]>,
    /// The channels whose pedal is down.
    pedals: u16,
    /// What each channel was last told, [`VALUES`] to a channel.
    told: Box<[u16]>,
    /// The block's messages.
    out: Box<[Said]>,
    filled: usize,
}

impl Default for MidiOutNode {
    fn default() -> Self {
        Self {
            notes: -1.0,
            held: vec![None; 16 * 128].into_boxed_slice(),
            pedals: 0,
            told: vec![UNTOLD; 16 * VALUES].into_boxed_slice(),
            out: vec![Said::default(); MESSAGES].into_boxed_slice(),
            filled: 0,
        }
    }
}

impl MidiOutNode {
    fn say(&mut self, offset: u32, bytes: [u8; 3]) {
        if let Some(slot) = self.out.get_mut(self.filled) {
            let after = !matches!(bytes[0] >> 4, 0xB..=0xE);
            *slot = Said {
                offset,
                after,
                order: self.filled as u16,
                bytes,
            };
            self.filled += 1;
        }
    }

    /// Whether channel message `bytes` says what its channel was told already.
    /// What addresses a parameter and sets it is never that: its value is an
    /// act on whichever was named before it.
    fn known(&mut self, [status, d1, d2]: [u8; 3]) -> bool {
        let (value, now) = match (status >> 4, d1) {
            (0xB, 6 | 38 | 96..=101 | 120..) => return false,
            (0xB, cc) => (usize::from(cc), u16::from(d2)),
            (0xC, program) => (PROGRAM, u16::from(program)),
            (0xD, pressure) => (PRESSURE, u16::from(pressure)),
            (0xE, _) => (BEND, u16::from(d2) << 7 | u16::from(d1)),
            _ => return false,
        };
        let held = &mut self.told[usize::from(status & 15) * VALUES + value];
        std::mem::replace(held, now) == now
    }

    /// The note on key `at` ends, with release velocity `velocity`.
    fn end(&mut self, at: usize, offset: u32, velocity: f64) {
        if self.held[at].take().is_some() {
            let velocity = (velocity.clamp(0.0, 1.0) * 127.0).round() as u8;
            self.say(offset, [0x80 | (at >> 7) as u8, (at & 127) as u8, velocity]);
        }
    }

    fn end_where(&mut self, offset: u32, velocity: f64, which: impl Fn(&BusEvent) -> bool) {
        for at in 0..self.held.len() {
            if self.held[at].as_ref().is_some_and(&which) {
                self.end(at, offset, velocity);
            }
        }
    }

    /// Lets go what `which` names, and every pedal with it: a player that
    /// stopped holds nothing.
    fn release(&mut self, offset: usize, which: impl Fn(u128) -> bool) {
        let offset = offset as u32;
        self.end_where(offset, 0.5, |note| which(note.source));
        for channel in 0..16u8 {
            if self.pedals & (1 << channel) != 0 {
                self.say(offset, [0xB0 | channel, PEDAL, 0]);
            }
        }
        self.pedals = 0;
        self.told.fill(UNTOLD);
    }

    fn event(&mut self, e: &BusEvent) {
        let channel = e.channel.clamp(0, 15) as usize;
        match e.kind {
            Kind::NoteOn => {
                let at = (channel << 7) | (e.key.clamp(0, 127) as usize);
                let joined = (self.held.iter().flatten())
                    .find(|held| e.joins >= 0 && held.source == e.source && held.note_id == e.joins)
                    .map(|held| ((held.channel as usize & 15) << 7) | (held.key as usize & 127));
                // a tie: the note goes on, under its new name
                if joined == Some(at) {
                    self.held[at] = Some(*e);
                    return;
                }
                self.end(at, e.offset, 0.5);
                let velocity = (e.value.clamp(0.0, 1.0) * 127.0).round().max(1.0) as u8;
                self.held[at] = Some(BusEvent {
                    channel: channel as i16,
                    ..*e
                });
                self.say(e.offset, [0x90 | channel as u8, (at & 127) as u8, velocity]);
                // one it goes on from ends once it sounds
                if let Some(from) = joined {
                    self.end(from, e.offset, 0.5);
                }
            }
            Kind::NoteOff | Kind::Choke => {
                self.end_where(e.offset, e.value, |held| held.named_by(e));
            }
            Kind::Expression if e.key < 0 && e.note_id >= 0 => {
                // the key of the note it names
                let named = self.held.iter().flatten().find(|held| held.named_by(e));
                let named = named.map(|held| BusEvent {
                    channel: held.channel,
                    key: held.key,
                    ..*e
                });
                if let Some(bytes) = named.as_ref().and_then(midi1_of) {
                    self.say(e.offset, bytes);
                }
            }
            _ => {
                let Some(bytes) = midi1_of(e) else { return };
                if bytes[0] >> 4 == 0xB && bytes[1] == PEDAL {
                    let pedal = 1 << channel;
                    match bytes[2] >= 64 {
                        true => self.pedals |= pedal,
                        false => self.pedals &= !pedal,
                    }
                }
                if !self.known(bytes) {
                    self.say(e.offset, bytes);
                }
            }
        }
    }
}

impl SynthNode for MidiOutNode {
    fn process(&mut self, ctx: &mut ProcessCtx) {
        if self.notes >= 0.0 {
            let buses = ctx.buses;
            let events = buses.events();
            for e in events.read(self.notes as u32, ctx.offset, ctx.frames) {
                self.event(e);
            }
        }
    }

    fn reads_notes(&self) -> bool {
        true
    }

    fn note_event(&mut self, event: &BusEvent) {
        self.event(event);
    }

    fn release_notes(&mut self, lane: Option<i32>, offset: usize) {
        self.release(offset, |source| {
            lane.is_none_or(|n| lane_of(source) == Some(n))
        });
    }

    fn release_transport_notes(&mut self, transport: usize, offset: usize) {
        self.release(offset, |source| transport_of(source) == Some(transport));
    }

    fn control_state(&self, index: usize) -> Option<(f32, ControlMap)> {
        (index == 0).then_some((self.notes, ControlMap::UNMAPPED))
    }

    fn set_control(&mut self, index: u32, value: f32) {
        if index == 0 {
            self.notes = value;
        }
    }

    fn map_control(&mut self, _index: u32, _bus: i32, _audio: bool) {}

    fn ugen_count(&self) -> usize {
        0
    }

    fn has_replies(&self) -> bool {
        self.filled > 0
    }

    fn drain_replies(&mut self, node_id: i32, sink: &mut dyn FnMut(ReplyMsg)) {
        let said = &mut self.out[..self.filled];
        said.sort_unstable_by_key(|said| (said.offset, said.after, said.order));
        for said in said {
            let [status, d1, d2] = said.bytes;
            let bytes = i32::from_le_bytes([status, d1, d2, 0]);
            let mut msg = ReplyMsg::new(ReplyKind::MidiOut, bytes, "");
            msg.node_id = node_id;
            msg.push_value(said.offset as f32);
            sink(msg);
        }
        self.filled = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::event_bus::{client_source, lane_source};

    /// What `node` sent since this was last asked, as bytes.
    fn sent(node: &mut MidiOutNode) -> Vec<[u8; 3]> {
        let mut out = Vec::new();
        node.drain_replies(1, &mut |msg| {
            let [a, b, c, _] = msg.id.to_le_bytes();
            out.push([a, b, c]);
        });
        out
    }

    fn note(kind: Kind, id: i32, key: i16) -> BusEvent {
        BusEvent {
            channel: 2,
            key,
            note_id: id,
            value: 0.5,
            ..BusEvent::new(kind, client_source(0))
        }
    }

    #[test]
    fn a_note_is_ended_once_however_it_is_named() {
        let mut node = MidiOutNode::default();
        node.note_event(&note(Kind::NoteOn, 1, 60));
        node.note_event(&note(Kind::NoteOn, 2, 60));
        assert_eq!(
            sent(&mut node),
            [[0x92, 60, 64], [0x82, 60, 64], [0x92, 60, 64]],
            "the key is let go before it is struck again"
        );
        node.note_event(&note(Kind::NoteOff, 1, -1));
        assert!(sent(&mut node).is_empty(), "the first is over already");
        node.note_event(&note(Kind::NoteOff, 2, -1));
        assert_eq!(sent(&mut node), [[0x82, 60, 64]]);
        // a legato: the new one sounds before the old one ends; a tie is one
        node.note_event(&note(Kind::NoteOn, 3, 60));
        node.note_event(&BusEvent {
            joins: 3,
            ..note(Kind::NoteOn, 4, 62)
        });
        node.note_event(&BusEvent {
            joins: 4,
            ..note(Kind::NoteOn, 5, 62)
        });
        assert_eq!(
            sent(&mut node),
            [[0x92, 60, 64], [0x92, 62, 64], [0x82, 60, 64]]
        );
        node.note_event(&note(Kind::NoteOff, 5, -1));
        assert_eq!(sent(&mut node), [[0x82, 62, 64]]);
    }

    #[test]
    fn a_stop_ends_its_lanes_notes_and_lifts_the_pedal() {
        let mut node = MidiOutNode::default();
        let lane = |source, kind, key| BusEvent {
            channel: 0,
            key,
            value: 1.0,
            ..BusEvent::new(kind, source)
        };
        node.note_event(&lane(lane_source(1, 1, 3), Kind::NoteOn, 60));
        node.note_event(&lane(lane_source(2, 1, 4), Kind::NoteOn, 61));
        node.note_event(&BusEvent {
            index: 64,
            ..lane(client_source(0), Kind::Controller, -1)
        });
        sent(&mut node);
        node.release_transport_notes(3, 0);
        assert_eq!(sent(&mut node), [[0xB0, 64, 0], [0x80, 60, 64]]);
        node.release_notes(Some(2), 0);
        assert_eq!(sent(&mut node), [[0x80, 61, 64]]);
        node.release_notes(None, 0);
        assert!(sent(&mut node).is_empty());
    }

    #[test]
    fn what_is_a_channel_s_goes_out_as_its_message() {
        let mut node = MidiOutNode::default();
        let of = |kind, index, value| BusEvent {
            index,
            value,
            channel: 1,
            ..BusEvent::new(kind, client_source(0))
        };
        node.note_event(&of(Kind::Controller, 7, 1.0));
        node.note_event(&of(Kind::Bend, 0, 0.0));
        node.note_event(&of(Kind::Pressure, 0, 0.5));
        node.note_event(&of(Kind::Program, 5, 0.0));
        assert_eq!(
            sent(&mut node),
            [[0xB1, 7, 127], [0xE1, 0, 64], [0xD1, 64, 0], [0xC1, 5, 0]]
        );
        // told again it is known already, until a stop
        node.note_event(&of(Kind::Controller, 7, 1.0));
        node.note_event(&of(Kind::Program, 5, 0.0));
        assert!(sent(&mut node).is_empty());
        node.release_notes(None, 0);
        node.note_event(&of(Kind::Controller, 7, 1.0));
        assert_eq!(sent(&mut node), [[0xB1, 7, 127]]);
        // what a channel is told on a note's sample is said before it
        node.note_event(&note(Kind::NoteOn, 8, 72));
        node.note_event(&of(Kind::Program, 6, 0.0));
        assert_eq!(sent(&mut node), [[0xC1, 6, 0], [0x92, 72, 64]]);
        // a note's own pressure is its key's
        node.note_event(&note(Kind::NoteOn, 9, 70));
        node.note_event(&BusEvent {
            index: crate::dsp::event_bus::Expression::Pressure as u32,
            key: -1,
            channel: -1,
            value: 1.0,
            ..note(Kind::Expression, 9, -1)
        });
        assert_eq!(sent(&mut node), [[0x92, 70, 64], [0xA2, 70, 127]]);
    }
}
