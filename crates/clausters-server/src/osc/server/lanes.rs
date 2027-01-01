//! **Event lanes**: sequences of notes, messages and MIDI the transport plays, the
//! way a reader plays a take.
//!
//! A take follows the transport because its reader reads the position: a
//! locate, a loop and a stop are the transport's and nothing is sent per
//! pass. A lane is the same thing for events. It holds its notes and messages
//! as data, in samples of one transport's position, and this side keeps the
//! stretch of it just ahead of the position **built** on the engine's lane
//! queue (`Cmd::EventLaneEntry`), where an entry fires when the position reaches
//! it. Keyed by position, an entry needs nothing re-stamped when the transport
//! jumps: one the position left behind waits for it to come back.
//!
//! The feed is here and not on the audio thread because a note is a node, and
//! a node is built on this one: what reaches the engine is what a timed bundle
//! carries, built by the same translator. Each turn of the loop tops the lane
//! queue up to [`LOOKAHEAD_SECS`] ahead of where the transport stands, in
//! playback order -- through a loop's wrap -- and a locate, a loop set or
//! cleared, a pass that ended on its mark, and new data clear what the lane
//! had queued and feed it again.
//!
//! **Node ids are the server's**, minted per pass from the auto range as a
//! `/synth_new -1` would be, because a lane plays again and again and a note's
//! start and its release must name one node. An entry that leaves unrun comes
//! back through the garbage FIFO with its commands, and the nodes it would have
//! made are forgotten there (`OscServer::forget_unrun`).
//!
//! **A lane's MIDI plays as the live input does.** Its messages go through
//! the channel's `/midi_bind` binding and the translator's own MIDI builders,
//! as though they had reached the port at their position. What the live path
//! decides as a message arrives -- which voice a note-off ends, which voices a
//! controller moves, which instrument a program change picks -- the lane
//! decides from its data when it is set (`midi_events`), since it builds its
//! entries ahead of the position: a note-on and its note-off are one entry
//! with a release, like a note, and its voice id is the MIDI range's.

use std::collections::{HashMap, HashSet};

use crate::dsp::event_bus::{BusEvent, Kind, lane_source};
use clausters_core::events::event_lane::{
    EventLaneAmend, EventLaneData, EventLaneDestination, EventLaneMidi, EventLaneNote,
    EventLaneUmp, Release,
};
use clausters_midi::mpe::{Decoder, MpeEvent, Side};

use super::*;
use crate::midi::ump::{PerNote, UmpMessage, parse_ump};
use crate::midi::{ChannelVoiceMessage, Played, ZoneStart, convert, parse_midi1, to_bus_event};
use crate::osc::translate::midi::{MidiRoute, message_channel, per_note_event, zone_events};
use crate::server::engine::{Chain, EventLaneTag};

/// How far ahead of the position a lane is kept built, in seconds. Far more
/// than a turn of the loop (10 ms while a lane exists), so a turn spent on
/// something slow -- a def compiled, a file read -- does not let the position
/// overtake the feed.
pub const LOOKAHEAD_SECS: f64 = 0.5;

/// One event of a lane, at a position of its transport.
#[derive(Clone, Debug, PartialEq)]
enum EventLaneEvent {
    /// A note: a synth of a def, one more of a graph's slot, or a note of a
    /// node, with `controls`, released `length` samples after it starts --
    /// unless a later note joins it, which makes it `held`. `id` is the note's
    /// in the lane and `after` the one it continues, `joins` that note's event
    /// by its index, and `line` how long from its start until the line it
    /// belongs to ends: what a node a line made is released at, so a line cut
    /// short (a locate into it) still ends. The last three are read off the
    /// others ([`link`]).
    Note {
        id: u32,
        after: Option<u32>,
        destination: EventLaneDestination,
        controls: Vec<OscType>,
        length: u64,
        release: Release,
        joins: Option<u32>,
        held: bool,
        line: u64,
    },
    /// A command the server takes in a timed bundle, run as it is written.
    Message(OscMessage),
    /// A MIDI note-on and its note-off, paired on the lane's data: a voice
    /// through the channel's binding, released `length` samples after it
    /// starts. `voice` names it to the expressive messages that reach it, and
    /// `program` is the lane's last program change on the channel before it.
    MidiNote {
        channel: u8,
        note: u8,
        velocity: u16,
        length: Length,
        program: Option<u8>,
        voice: u32,
    },
    /// An expressive MIDI message (a controller, bend, pressure), on the
    /// lane's `voices` sounding on its channel -- one for poly pressure.
    MidiSet {
        message: ChannelVoiceMessage,
        voices: Vec<u32>,
    },
    /// A note in an MPE zone (by its `master`), decoded from the lane's data:
    /// a voice at `key` plus `bend` semitones, with the pressure and timbre it
    /// starts with, released `length` samples after it starts.
    ZoneNote {
        master: u8,
        key: u8,
        velocity: u16,
        bend: f32,
        pressure: u32,
        timbre: u32,
        length: Length,
        voice: u32,
    },
    /// A zone note's expression, on that note's `voice`.
    ZoneSet {
        master: u8,
        key: u8,
        voice: u32,
        event: MpeEvent,
    },
    /// A MIDI 2.0 per-note message, on the `voice` of the note `note` of
    /// `channel` sounding at its position.
    PerNote {
        channel: u8,
        note: u8,
        message: PerNote,
        voice: u32,
    },
}

/// **How long a MIDI note of a lane sounds**, in samples: as it is written,
/// for what reads the note and the pedal both, and as the sustain pedal has
/// it, for a voice of a graph, which the lane ends.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Length {
    written: u64,
    pedalled: u64,
}

/// A lane's MIDI as its data holds it: MIDI 1.0 bytes, or a MIDI 2.0 packet.
enum Raw {
    Bytes(Vec<u8>),
    Packet(Vec<u32>),
}

/// What a lane's MIDI reads as, in position order: what the zones' decoder
/// makes of MIDI 1.0 bytes, a MIDI 2.0 channel voice message at its own
/// resolution, or a MIDI 2.0 per-note message.
enum Heard {
    Mpe(MpeEvent),
    /// The sustain pedal of the zone of a master, its value.
    ZonePedal(u8, u32),
    Voice(ChannelVoiceMessage),
    PerNote {
        channel: u8,
        note: u8,
        message: PerNote,
    },
}

/// One lane, as this side holds it.
struct EventLane {
    transport: usize,
    target: i32,
    /// `(position, event)`, sorted by position.
    events: Vec<(u64, EventLaneEvent)>,
    /// The generation of `events`, bumped by every new data and every clear,
    /// so an entry spent from an older one does not unmark a newer one.
    generation: u32,
    /// The events of this generation that are on the engine's lane queue.
    queued: HashSet<u32>,
    /// The node of each MIDI voice built in this generation, by its `voice`,
    /// for the expressive messages after it.
    voices: HashMap<u32, i32>,
    /// The node each note of this generation made, by its event's index, for
    /// a note that joins it.
    note_nodes: HashMap<u32, i32>,
}

/// Reads a lane's data (`clausters_core::events::event_lane::EventLaneData`, the JSON
/// `/lane_set` carries) into its events, sorted by position.
fn parse_events(json: &[u8], zones: Decoder) -> Result<Vec<(u64, EventLaneEvent)>, String> {
    let data = EventLaneData::from_json(json)?;
    let mut events: Vec<(u64, EventLaneEvent)> = data.notes.into_iter().map(note_event).collect();
    for message in data.messages {
        let args = message.args.into_iter().map(OscType::from).collect();
        events.push((
            message.position,
            EventLaneEvent::Message(OscMessage {
                addr: message.addr,
                args,
            }),
        ));
    }
    events.extend(midi_events(data.midi, data.ump, zones));
    link(&mut events);
    Ok(events)
}

/// A note of a lane's data as its event, not yet linked to the others
/// ([`link`]).
fn note_event(note: EventLaneNote) -> (u64, EventLaneEvent) {
    let controls = note
        .controls
        .into_iter()
        .flat_map(|(name, value)| [OscType::String(name), OscType::Float(value as f32)])
        .collect();
    let length = note.end.saturating_sub(note.start);
    (
        note.start,
        EventLaneEvent::Note {
            id: note.id,
            after: note.joins,
            destination: note.destination,
            controls,
            length,
            release: note.release,
            joins: None,
            held: false,
            line: length,
        },
    )
}

/// **Puts a lane's events in the order they are played** -- by position, the
/// notes at one position first and by their ids -- and says of each note which
/// event it continues, whether another continues it and where its line ends.
fn link(events: &mut [(u64, EventLaneEvent)]) {
    events.sort_by_key(|(position, event)| match event {
        EventLaneEvent::Note { id, .. } => (*position, false, *id),
        _ => (*position, true, 0),
    });
    let joined = |event: &EventLaneEvent| matches!(event, EventLaneEvent::Note { after, .. } if after.is_some());
    let at: HashMap<u32, usize> = if events.iter().any(|(_, event)| joined(event)) {
        events
            .iter()
            .enumerate()
            .filter_map(|(i, (_, event))| match event {
                EventLaneEvent::Note { id, .. } => Some((*id, i)),
                _ => None,
            })
            .collect()
    } else {
        HashMap::new()
    };
    // Where the line of each note another continues ends: the notes are read
    // from the last, so a note's own line is known when it is reached.
    let mut ends: HashMap<usize, u64> = HashMap::new();
    for i in (0..events.len()).rev() {
        let (
            position,
            EventLaneEvent::Note {
                after,
                length,
                joins,
                held,
                line,
                ..
            },
        ) = &mut events[i]
        else {
            continue;
        };
        let end = ends.get(&i).copied();
        *held = end.is_some();
        let end = end.unwrap_or(*position + *length);
        *line = end.saturating_sub(*position);
        let to = after.and_then(|id| at.get(&id).copied());
        *joins = to.map(|to| to as u32);
        if let Some(to) = to {
            let known = ends.entry(to).or_insert(end);
            *known = end.max(*known);
        }
    }
}

/// **A lane's MIDI messages as its events**, read in position order as the
/// live input would have read them, through a decoder with the MPE zones'
/// layout: in a zone, a note-on and its note-off are one zone note and its
/// bend, pressure and timbre reach it alone. Outside every zone, a note-on
/// and the note-off after it on its channel and key are one note (a note-on over one already sounding ends
/// it there, as a live retrigger does); an expressive message reaches the
/// notes sounding on its channel at its position, or the one on its key; a
/// program change picks the instrument of the notes after it. A note-on the
/// lane never turns off is not played, and a message that is not a channel
/// voice message is dropped. MIDI 2.0's packets read among the bytes, in
/// position order: a channel voice message as its MIDI 1.0 twin reads, at its
/// own resolution, and a per-note message reaches the note sounding on its
/// channel and key.
///
/// **A note has two lengths**: the one written, and the one the sustain pedal
/// of its channel or its zone gives it, for a note the lane itself ends.
fn midi_events(
    midi: Vec<EventLaneMidi>,
    ump: Vec<EventLaneUmp>,
    mut zones: Decoder,
) -> Vec<(u64, EventLaneEvent)> {
    // Both lists in one order, bytes before packets at a position.
    let mut raw: Vec<(u64, Raw)> = midi
        .into_iter()
        .map(|m| (m.position, Raw::Bytes(m.bytes)))
        .chain(ump.into_iter().map(|p| (p.position, Raw::Packet(p.words))))
        .collect();
    raw.sort_by_key(|(position, _)| *position);
    let last = raw.last().map_or(0, |(position, _)| *position);
    let mut decoded: Vec<(u64, Heard)> = Vec::new();
    let feed = |zones: &mut Decoder, decoded: &mut Vec<(u64, Heard)>, at: u64, bytes: &[u8]| {
        // a zone's pedal is the zone's whether or not a note sounds, as live
        for chunk in bytes.as_chunks::<3>().0 {
            if let Some(ChannelVoiceMessage::ControlChange {
                channel,
                controller: 64,
                value,
            }) = parse_midi1(chunk[0], chunk[1], chunk[2])
                && let Some(side) = zones.zone_of(channel)
            {
                decoded.push((at, Heard::ZonePedal(side.master(), value)));
            }
        }
        zones.feed(bytes);
        while let Some(event) = zones.poll() {
            decoded.push((at, Heard::Mpe(event)));
        }
    };
    for (at, item) in raw {
        match item {
            Raw::Bytes(bytes) => feed(&mut zones, &mut decoded, at, &bytes),
            Raw::Packet(words) => {
                for message in parse_ump(&words) {
                    match message {
                        UmpMessage::Voice(voice) => decoded.push((at, Heard::Voice(voice))),
                        UmpMessage::PerNote {
                            channel,
                            note,
                            message,
                        } => decoded.push((
                            at,
                            Heard::PerNote {
                                channel,
                                note,
                                message,
                            },
                        )),
                        UmpMessage::Midi1(bytes) => feed(&mut zones, &mut decoded, at, &bytes),
                    }
                }
            }
        }
    }
    let mut reading = Reading::default();
    for (at, heard) in decoded {
        match heard {
            Heard::Mpe(MpeEvent::Plain([status, d1, d2])) => {
                if let Some(message) = parse_midi1(status, d1, d2) {
                    reading.voice(at, message);
                }
            }
            Heard::Mpe(event) => reading.zone(at, event),
            Heard::Voice(message) => reading.voice(at, message),
            Heard::ZonePedal(master, value) => reading.pedal(Played::Zone(master), at, value),
            Heard::PerNote {
                channel,
                note,
                message,
            } => reading.per_note(at, channel, note, message),
        }
    }
    reading.ended(last)
}

/// A note of a lane while it is read: its slot in the events, and its start.
#[derive(Debug, Clone, Copy)]
struct Sounding {
    slot: usize,
    from: u64,
}

/// **A lane's MIDI as it is read**, in position order.
#[derive(Default)]
struct Reading {
    /// The events so far, as `Option`s so an unended note can be dropped.
    out: Vec<Option<(u64, EventLaneEvent)>>,
    /// Each note of a channel, by the channel and the key, while it sounds.
    sounding: HashMap<(u8, u8), Sounding>,
    /// Each zone note while it sounds, with its key and its zone's master.
    zone_notes: HashMap<u32, (Sounding, u8, u8)>,
    /// The sustain pedals down.
    pedals: HashSet<Played>,
    /// The notes a pedal holds, with their keys.
    pedalled: Vec<(Played, u8, Sounding)>,
    programs: HashMap<u8, u8>,
    voices: u32,
}

impl Reading {
    /// The voice of the note at `slot`.
    fn voice_of(&self, slot: usize) -> Option<u32> {
        match self.out[slot] {
            Some((
                _,
                EventLaneEvent::MidiNote { voice, .. } | EventLaneEvent::ZoneNote { voice, .. },
            )) => Some(voice),
            _ => None,
        }
    }

    fn next_voice(&mut self) -> u32 {
        let voice = self.voices;
        self.voices = voice.wrapping_add(1);
        voice
    }

    /// The note `note` ends at `at`, as it is written.
    fn end(&mut self, note: Sounding, at: u64) {
        if let Some((
            _,
            EventLaneEvent::MidiNote { length, .. } | EventLaneEvent::ZoneNote { length, .. },
        )) = &mut self.out[note.slot]
        {
            length.written = at - note.from;
        }
        self.let_go(note, at);
    }

    /// The note `note` sounds up to `at` where the lane holds the pedal.
    fn let_go(&mut self, note: Sounding, at: u64) {
        if let Some((
            _,
            EventLaneEvent::MidiNote { length, .. } | EventLaneEvent::ZoneNote { length, .. },
        )) = &mut self.out[note.slot]
        {
            length.pedalled = at - note.from;
        }
    }

    /// The note `note` of `of` on `key` is turned off at `at`: ended, and held
    /// on by the pedal where it is down.
    fn off(&mut self, of: Played, key: u8, note: Sounding, at: u64) {
        self.end(note, at);
        if self.pedals.contains(&of) {
            self.pedalled.push((of, key, note));
        }
    }

    /// The notes the pedal holds that `which` names, let go at `at`.
    fn lift(&mut self, at: u64, which: impl Fn(Played, u8) -> bool) {
        let (lifted, held): (Vec<_>, Vec<_>) = self
            .pedalled
            .drain(..)
            .partition(|(of, key, _)| which(*of, *key));
        self.pedalled = held;
        for (.., note) in lifted {
            self.let_go(note, at);
        }
    }

    /// The sustain pedal of `of` at `at`, pressed or let go.
    fn pedal(&mut self, of: Played, at: u64, value: u32) {
        if convert::cc2control(value) >= 0.5 {
            self.pedals.insert(of);
        } else if self.pedals.remove(&of) {
            self.lift(at, |held, _| held == of);
        }
    }

    /// A zone's per-note message.
    fn zone(&mut self, at: u64, event: MpeEvent) {
        let note = match event {
            MpeEvent::NoteOn { note, .. } => {
                let Some(start) = ZoneStart::of(&event) else {
                    return;
                };
                let (master, key) = (start.master, start.key);
                self.lift(at, |of, held| of == Played::Zone(master) && held == key);
                let slot = self.out.len();
                self.zone_notes
                    .insert(note, (Sounding { slot, from: at }, key, master));
                let voice = self.next_voice();
                self.out.push(Some((
                    at,
                    EventLaneEvent::ZoneNote {
                        master,
                        key,
                        velocity: start.velocity,
                        bend: start.bend,
                        pressure: start.pressure,
                        timbre: start.timbre,
                        length: Length::default(),
                        voice,
                    },
                )));
                return;
            }
            MpeEvent::NoteOff { note, .. } => {
                if let Some((sounding, key, master)) = self.zone_notes.remove(&note) {
                    self.off(Played::Zone(master), key, sounding, at);
                }
                return;
            }
            MpeEvent::Bend { note, .. }
            | MpeEvent::Pressure { note, .. }
            | MpeEvent::Timbre { note, .. }
            | MpeEvent::Controller { note, .. } => note,
            MpeEvent::Plain(_) => return,
        };
        if let Some(&(sounding, key, master)) = self.zone_notes.get(&note)
            && let Some(voice) = self.voice_of(sounding.slot)
        {
            self.out.push(Some((
                at,
                EventLaneEvent::ZoneSet {
                    master,
                    key,
                    voice,
                    event,
                },
            )));
        }
    }

    /// A MIDI 2.0 per-note message, for the note sounding on its key.
    fn per_note(&mut self, at: u64, channel: u8, note: u8, message: PerNote) {
        if let Some(voice) = self
            .sounding
            .get(&(channel, note))
            .and_then(|n| self.voice_of(n.slot))
        {
            self.out.push(Some((
                at,
                EventLaneEvent::PerNote {
                    channel,
                    note,
                    message,
                    voice,
                },
            )));
        }
    }

    /// **One channel voice message**: a note-on starts a note (ending one
    /// already sounding on its key), a note-off ends it, a program change is
    /// remembered for the notes after it, and an expressive message reaches
    /// the notes it is for, the ones the pedal holds too.
    fn voice(&mut self, at: u64, message: ChannelVoiceMessage) {
        match message {
            ChannelVoiceMessage::NoteOn {
                channel,
                note,
                velocity,
            } => {
                if let Some(before) = self.sounding.remove(&(channel, note)) {
                    self.end(before, at);
                }
                self.lift(at, |of, key| of == Played::Channel(channel) && key == note);
                let slot = self.out.len();
                self.sounding
                    .insert((channel, note), Sounding { slot, from: at });
                let voice = self.next_voice();
                self.out.push(Some((
                    at,
                    EventLaneEvent::MidiNote {
                        channel,
                        note,
                        velocity,
                        length: Length::default(),
                        program: self.programs.get(&channel).copied(),
                        voice,
                    },
                )));
            }
            ChannelVoiceMessage::NoteOff { channel, note, .. } => {
                if let Some(sounding) = self.sounding.remove(&(channel, note)) {
                    self.off(Played::Channel(channel), note, sounding, at);
                }
            }
            ChannelVoiceMessage::ProgramChange { channel, program } => {
                self.programs.insert(channel, program);
            }
            ChannelVoiceMessage::PolyAftertouch { channel, note, .. } => {
                let voices = self
                    .sounding
                    .get(&(channel, note))
                    .and_then(|n| self.voice_of(n.slot))
                    .into_iter()
                    .collect();
                self.out
                    .push(Some((at, EventLaneEvent::MidiSet { message, voices })));
            }
            ChannelVoiceMessage::ChannelAftertouch { channel, .. }
            | ChannelVoiceMessage::ControlChange { channel, .. }
            | ChannelVoiceMessage::PitchBend { channel, .. } => {
                if let ChannelVoiceMessage::ControlChange {
                    controller: 64,
                    value,
                    ..
                } = message
                {
                    self.pedal(Played::Channel(channel), at, value);
                }
                let held = self
                    .pedalled
                    .iter()
                    .filter(|(of, ..)| *of == Played::Channel(channel))
                    .map(|(.., note)| note.slot);
                let mut voices: Vec<u32> = self
                    .sounding
                    .iter()
                    .filter(|((c, _), _)| *c == channel)
                    .map(|(_, note)| note.slot)
                    .chain(held)
                    .filter_map(|slot| self.voice_of(slot))
                    .collect();
                voices.sort_unstable();
                self.out
                    .push(Some((at, EventLaneEvent::MidiSet { message, voices })));
            }
        }
    }

    /// The events read: a note never turned off is dropped, and one under a
    /// pedal never let go sounds up to `last`, where what is written ends.
    fn ended(mut self, last: u64) -> Vec<(u64, EventLaneEvent)> {
        self.lift(last, |_, _| true);
        let zone = self.zone_notes.into_values().map(|(note, ..)| note);
        for note in self.sounding.into_values().chain(zone) {
            self.out[note.slot] = None;
        }
        self.out.into_iter().flatten().collect()
    }
}

/// **The spans of position a transport plays next**, in playback order,
/// `window` samples long in all: straight on from `position`, or up to a
/// loop's end and on from its start, or through the steps of a chain -- never
/// over what is ahead already, so an event is fed once per pass -- and never
/// past an end mark, which the transport stops on.
fn ahead(standing: &Standing) -> Vec<(u64, u64)> {
    let mut step = (standing.chain).map_or(0, |(chain, step)| {
        chain.step_of(step, standing.position, true)
    });
    let (mut position, mut left) = (standing.position, standing.window);
    let mut out: Vec<(u64, u64)> = Vec::new();
    while left > 0 {
        let jump = match standing.chain {
            Some((chain, _)) => chain.jump(step).map(|j| (j.start, j.end)),
            None => standing.looping,
        };
        let jump = jump.filter(|(_, at)| position < *at);
        let stop = match (jump, standing.end) {
            (Some((_, at)), _) => at,
            (None, Some(end)) => end,
            (None, None) => u64::MAX,
        };
        let to = stop.min(position.saturating_add(left));
        // up to where one of the spans before it begins
        let held = out.iter().any(|(a, b)| (*a..*b).contains(&position));
        let to = out
            .iter()
            .filter(|(a, _)| *a >= position)
            .fold(to, |to, (a, _)| to.min(*a));
        if held || position >= to {
            break;
        }
        out.push((position, to));
        left -= to - position;
        let Some((on, at)) = jump.filter(|(_, at)| to == *at) else {
            break;
        };
        debug_assert_eq!(at, to);
        position = on;
        step = (standing.chain)
            .and_then(|(chain, _)| chain.after(step))
            .unwrap_or(0);
    }
    out
}

/// **What a lane's `/node_event` says of a channel is the lane's**: a
/// controller, a bend, a pressure or a program reaches the notes the lane
/// plays on that node, and is let go with them, and so does a note that is
/// named by its key alone. An event that names a note by its id keeps the
/// source it was written with, whose notes those are.
fn of_the_lane(cmds: &mut [Cmd], source: u128) {
    for cmd in cmds {
        let Cmd::NodeEvent { event, .. } = cmd else {
            continue;
        };
        let whole = match event.kind {
            Kind::Controller | Kind::Bend | Kind::Pressure | Kind::Program => true,
            Kind::NoteOn | Kind::NoteOff => event.note_id < 0,
            _ => false,
        };
        if whole {
            event.source = source;
        }
    }
}

/// A node note's events and the controls it names.
type NodeNote = (Vec<BusEvent>, Vec<(String, f64)>);

/// **A lane's note on a node that reads notes**: its note-on, and its
/// tuning when it has one, from the lane's `source`, its identity the
/// event's index; and the controls it sets on its voice by name, for the
/// node to resolve. `key`, `velocity`, `channel` and `tuning` are the note's.
fn node_note(controls: &[OscType], source: u128, note_id: i32) -> Result<NodeNote, String> {
    let mut on = BusEvent {
        channel: 0,
        key: 60,
        note_id,
        value: 1.0,
        ..BusEvent::new(Kind::NoteOn, source)
    };
    let mut tuning = 0.0;
    let mut others = Vec::new();
    for pair in controls.as_chunks::<2>().0 {
        let (OscType::String(name), Some(value)) = (
            &pair[0],
            crate::osc::args::float_value(&pair[1]).map(f64::from),
        ) else {
            return Err("a note's controls are names and numbers".into());
        };
        match name.as_str() {
            "key" if value.fract() == 0.0 && (0.0..=127.0).contains(&value) => {
                on.key = value as i16
            }
            "channel" if value.fract() == 0.0 && (0.0..=15.0).contains(&value) => {
                on.channel = value as i16
            }
            "velocity" if (0.0..=1.0).contains(&value) => on.value = value,
            "tuning" => tuning = value,
            "key" | "channel" | "velocity" => return Err(format!("invalid note {name}")),
            other => others.push((other.to_string(), value)),
        }
    }
    let mut events = vec![on];
    if tuning != 0.0 {
        events.push(BusEvent {
            note_id,
            index: crate::dsp::event_bus::Expression::Tuning as u32,
            value: tuning,
            ..BusEvent::new(Kind::Expression, source)
        });
    }
    Ok((events, others))
}

/// **Every event lane of one engine**, and how each is fed ahead of its
/// transport: what a server's network loop holds, and what an engine an
/// application holds holds too, each building the entries with its own
/// translator and sending them its own way.
#[derive(Default)]
pub struct EventLanes {
    lanes: HashMap<i32, EventLane>,
}

/// **Where a transport stands**, as a lane is fed from it: its position, how
/// far ahead the lane is kept built, its loop or its chain, and its end mark.
#[derive(Clone, Copy, Debug, Default)]
pub struct Standing<'a> {
    /// Where it stands, a locate sent counting as done.
    pub position: u64,
    /// How many samples ahead the lane is kept built.
    pub window: u64,
    /// Its loop, `[start, end)`.
    pub looping: Option<(u64, u64)>,
    /// The spans it plays in an order, and which of them it was last in.
    pub chain: Option<(&'a Chain, usize)>,
    /// Its end mark.
    pub end: Option<u64>,
}

impl EventLanes {
    /// Whether it holds no lane.
    pub fn is_empty(&self) -> bool {
        self.lanes.is_empty()
    }

    /// **Lane `lane` on transport `transport`**, its notes made at the tail
    /// of group `target`; one of that id already there is freed first, its
    /// clear answered.
    pub fn make(
        &mut self,
        lane: i32,
        transport: usize,
        target: i32,
        t: &mut CmdTranslator,
    ) -> Option<Cmd> {
        let freed = self.free(lane, t);
        self.lanes.insert(
            lane,
            EventLane {
                transport,
                target,
                events: Vec::new(),
                generation: 0,
                queued: HashSet::new(),
                voices: HashMap::new(),
                note_nodes: HashMap::new(),
            },
        );
        freed
    }

    /// **Lane `id`'s data, replaced whole**: what it had queued cleared (the
    /// clear answered), the notes it sounds keeping their releases. The
    /// caller feeds it again.
    pub fn set(
        &mut self,
        id: i32,
        json: &[u8],
        t: &mut CmdTranslator,
    ) -> Result<Option<Cmd>, String> {
        let zones = t.midi.decoder.with_layout();
        let events = parse_events(json, zones)?;
        if !self.lanes.contains_key(&id) {
            return Err(format!("no lane {id}"));
        }
        let cleared = self.clear(id, false, t);
        if let Some(lane) = self.lanes.get_mut(&id) {
            lane.events = events;
        }
        Ok(cleared)
    }

    /// **Some of lane `id`'s notes changed** (`EventLaneAmend`'s JSON): the
    /// ones it names replaced, added or removed and nothing else read again.
    /// What the lane had queued is cleared (the clear answered) and the notes
    /// it sounds keep their releases, as when it is set whole. An amendment
    /// that names a note the lane does not hold changes nothing.
    pub fn amend(
        &mut self,
        id: i32,
        json: &[u8],
        t: &mut CmdTranslator,
    ) -> Result<Option<Cmd>, String> {
        let amend = EventLaneAmend::from_json(json)?;
        let lane = self.lanes.get(&id).ok_or_else(|| format!("no lane {id}"))?;
        let mut held: HashSet<u32> = HashSet::with_capacity(lane.events.len());
        held.extend(lane.events.iter().filter_map(|(_, event)| match event {
            EventLaneEvent::Note { id, .. } => Some(*id),
            _ => None,
        }));
        if let Some(gone) = amend.removed.iter().find(|n| !held.remove(n)) {
            return Err(format!("lane {id} has no note {gone}"));
        }
        let changed: HashSet<u32> = amend.notes.iter().map(|n| n.id).collect();
        held.extend(&changed);
        let removed: HashSet<u32> = amend.removed.into_iter().collect();
        let kept = lane.events.iter().filter_map(|(_, event)| match event {
            EventLaneEvent::Note { id, after, .. } if !changed.contains(id) => {
                after.filter(|_| !removed.contains(id))
            }
            _ => None,
        });
        let joins = amend.notes.iter().filter_map(|n| n.joins);
        if let Some(bad) = joins.chain(kept).find(|j| !held.contains(j)) {
            return Err(format!(
                "a note joins note {bad}, which the lane does not hold"
            ));
        }
        let cleared = self.clear(id, false, t);
        if let Some(lane) = self.lanes.get_mut(&id) {
            lane.events.retain(|(_, event)| match event {
                EventLaneEvent::Note { id, .. } => !changed.contains(id) && !removed.contains(id),
                _ => true,
            });
            lane.events.extend(amend.notes.into_iter().map(note_event));
            link(&mut lane.events);
        }
        Ok(cleared)
    }

    /// Whether lane `id` is held.
    pub fn has(&self, id: i32) -> bool {
        self.lanes.contains_key(&id)
    }

    /// **Lane `id` freed**: what it queued dropped and the notes it sounds
    /// released now; the clear that does it answered.
    pub fn free(&mut self, id: i32, t: &mut CmdTranslator) -> Option<Cmd> {
        let cleared = self.clear(id, true, t);
        self.lanes.remove(&id);
        cleared
    }

    /// Drops what lane `id` has queued, and with `release` the releases of
    /// the notes it is sounding run now. Its generation moves, so what comes
    /// back spent from before is not taken for what is queued after. Answers
    /// the engine's command that clears it.
    pub fn clear(&mut self, id: i32, release: bool, t: &mut CmdTranslator) -> Option<Cmd> {
        let lane = self.lanes.get_mut(&id)?;
        #[cfg(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        ))]
        t.clear_plugin_lane(id);
        #[cfg(not(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        )))]
        let _ = &t;
        lane.generation = lane.generation.wrapping_add(1);
        lane.queued.clear();
        lane.voices.clear();
        lane.note_nodes.clear();
        Some(Cmd::ClearLane {
            transport: lane.transport,
            lane: id,
            release,
        })
    }

    /// The lanes on transport `k`.
    pub fn on(&self, k: usize) -> Vec<i32> {
        self.lanes
            .iter()
            .filter(|(_, lane)| lane.transport == k)
            .map(|(id, _)| *id)
            .collect()
    }

    /// **The defs lane `id`'s events play**, each once: a note's own, what the
    /// graph a note is a slot of is made of, and the one a message makes a node
    /// of.
    pub fn defs(&self, id: i32, t: &CmdTranslator) -> Vec<String> {
        let Some(lane) = self.lanes.get(&id) else {
            return Vec::new();
        };
        let mut names: HashSet<&str> = HashSet::new();
        let mut graphs: HashSet<i32> = HashSet::new();
        for (_, event) in &lane.events {
            match event {
                EventLaneEvent::Note { destination, .. } => match destination {
                    EventLaneDestination::Def(def) | EventLaneDestination::In { def, .. } => {
                        names.insert(def);
                    }
                    EventLaneDestination::Slot { graph, .. } => {
                        graphs.insert(*graph);
                    }
                    EventLaneDestination::Node(_) => {}
                },
                EventLaneEvent::Message(message)
                    if matches!(message.addr.as_str(), "/synth_new" | "/graph_new") =>
                {
                    if let Some(OscType::String(def)) = message.args.first() {
                        names.insert(def);
                    }
                }
                _ => {}
            }
        }
        for instance in graphs.iter().filter_map(|g| t.graph_instances.get(g)) {
            names.extend(instance.def.members.iter().map(|m| m.def.as_str()));
        }
        names.into_iter().map(str::to_string).collect()
    }

    /// Every lane, with the transport it is on.
    pub fn all(&self) -> Vec<(i32, usize)> {
        self.lanes
            .iter()
            .map(|(id, lane)| (*id, lane.transport))
            .collect()
    }

    /// **Tops lane `id` up**: every event within `standing`'s window, in
    /// playback order, that is not on the lane queue yet is built and handed
    /// to `send`, which answers whether the engine took it.
    pub fn feed(
        &mut self,
        id: i32,
        standing: Standing<'_>,
        t: &mut CmdTranslator,
        send: &mut dyn FnMut(Cmd) -> bool,
    ) {
        let Some(lane) = self.lanes.get(&id) else {
            return;
        };
        let spans = ahead(&standing);
        let mut due: Vec<u32> = Vec::new();
        for (from, to) in spans {
            let first = lane.events.partition_point(|(p, _)| *p < from);
            for (i, (position, _)) in lane.events.iter().enumerate().skip(first) {
                if *position >= to {
                    break;
                }
                if !lane.queued.contains(&(i as u32)) {
                    due.push(i as u32);
                }
            }
        }
        for i in due {
            match self.entry(id, i, t) {
                Ok(Some(cmd)) => {
                    if !send(cmd) {
                        // A full FIFO: the next turn offers it again.
                        break;
                    }
                    if let Some(lane) = self.lanes.get_mut(&id) {
                        lane.queued.insert(i);
                    }
                }
                Ok(None) => {}
                Err(why) => {
                    warn!("lane {id}: event {i} was not built: {why}");
                    // Marked all the same, so a broken event is not rebuilt
                    // and warned about on every turn.
                    if let Some(lane) = self.lanes.get_mut(&id) {
                        lane.queued.insert(i);
                    }
                }
            }
        }
    }

    /// Builds lane `id`'s event `i` as the entry the engine takes: a note's
    /// `/synth_new` with a fresh id and its release, or a message.
    fn entry(&mut self, id: i32, i: u32, t: &mut CmdTranslator) -> Result<Option<Cmd>, String> {
        let mut result = self.entry_command(id, i, t)?;
        if let Some(Cmd::EventLaneEntry { start, .. }) = &mut result {
            t.observe_processors(start);
        }
        Ok(result)
    }

    fn entry_command(
        &mut self,
        id: i32,
        i: u32,
        t: &mut CmdTranslator,
    ) -> Result<Option<Cmd>, String> {
        let Some(lane) = self.lanes.get(&id) else {
            return Ok(None);
        };
        let Some((position, event)) = lane.events.get(i as usize).cloned() else {
            return Ok(None);
        };
        let (transport, target) = (lane.transport, lane.target);
        let tag = EventLaneTag {
            lane: id,
            generation: lane.generation,
            event: i,
        };
        let source = lane_source(id, tag.generation, transport);
        let mut start = Vec::new();
        let mut release = Vec::new();
        let mut length = 0;
        // A lane's note on a bus: its id is the lane's voice number, its own
        // within the lane's source.
        let note_id = |voice: u32| (voice & 0x7fff_ffff) as i32;
        match event {
            EventLaneEvent::Note {
                destination,
                controls,
                length: held,
                release: how,
                joins,
                held: kept,
                line,
                ..
            } => {
                if let EventLaneDestination::Node(node) = destination {
                    let Some(def) = t.node_defs.get(&node).filter(|d| d.reads_notes()) else {
                        return Err(format!("node {node} reads no notes"));
                    };
                    let (mut on, controls) = node_note(&controls, source, i as i32)?;
                    on[0].joins = joins.map_or(-1, |j| j as i32);
                    for (name, value) in controls {
                        let index = def
                            .control_index(&name)
                            .filter(|_| def.takes_note_controls())
                            .ok_or_else(|| format!("node {node} takes no note control {name:?}"))?;
                        on.push(BusEvent {
                            note_id: i as i32,
                            index,
                            value,
                            ..BusEvent::new(Kind::Control, source)
                        });
                    }
                    let off = BusEvent {
                        kind: Kind::NoteOff,
                        value: 0.0,
                        joins: -1,
                        ..on[0]
                    };
                    start.extend(
                        on.into_iter()
                            .map(|event| Cmd::NodeEvent { id: node, event }),
                    );
                    if !kept {
                        release.push(Cmd::NodeEvent {
                            id: node,
                            event: off,
                        });
                    }
                    return Ok(Some(Cmd::EventLaneEntry {
                        transport,
                        tag,
                        position,
                        length: held,
                        start,
                        release,
                    }));
                }
                // A note that joins one this generation made sets that node's
                // controls instead of starting another: the line goes on.
                let continued =
                    joins.and_then(|j| self.lanes.get(&id)?.note_nodes.get(&j).copied());
                let (target, destination) = match destination {
                    EventLaneDestination::In { def, group } => {
                        (group, EventLaneDestination::Def(def))
                    }
                    other => (target, other),
                };
                let message = match (continued, destination) {
                    (Some(node), _) => {
                        let mut args = vec![OscType::Int(node)];
                        args.extend(controls);
                        OscMessage {
                            addr: "/node_set".into(),
                            args,
                        }
                    }
                    (None, EventLaneDestination::Node(_) | EventLaneDestination::In { .. }) => {
                        unreachable!("handled above")
                    }
                    (None, EventLaneDestination::Def(def)) => {
                        let mut args = vec![
                            OscType::String(def),
                            OscType::Int(-1),
                            OscType::Int(1),
                            OscType::Int(target),
                        ];
                        args.extend(controls);
                        OscMessage {
                            addr: "/synth_new".into(),
                            args,
                        }
                    }
                    (None, EventLaneDestination::Slot { graph, slot }) => {
                        let mut args =
                            vec![OscType::Int(graph), OscType::String(slot), OscType::Int(-1)];
                        args.extend(controls);
                        OscMessage {
                            addr: "/graph_addSlot".into(),
                            args,
                        }
                    }
                };
                t.translate(&message, &mut start)?;
                let made = start.iter().find_map(|cmd| match cmd {
                    Cmd::AddSynth { id, .. } | Cmd::AddGroup { id, .. } => Some(*id),
                    _ => None,
                });
                let Some(node) = continued.or(made) else {
                    return Ok(None);
                };
                if let Some(lane) = self.lanes.get_mut(&id) {
                    lane.note_nodes.insert(i, node);
                }
                // The note that made the node releases it, at the line's end;
                // one that continued a node leaves it to its maker.
                if continued.is_none() {
                    match how {
                        Release::Gate => {
                            let message = OscMessage {
                                addr: "/node_set".into(),
                                args: vec![
                                    OscType::Int(node),
                                    OscType::String("gate".into()),
                                    OscType::Float(0.0),
                                ],
                            };
                            if let Err(why) = t.translate(&message, &mut release) {
                                t.forget_unrun(&start);
                                return Err(why);
                            }
                        }
                        // The command alone: the tree this side keeps loses the
                        // node when it ends, not when its end is built.
                        Release::Free => release.push(Cmd::FreeNode { id: node }),
                    }
                }
                // A note alone is its own line.
                length = line;
            }
            EventLaneEvent::Message(message) => {
                #[cfg(all(
                    any(feature = "plugin-clap", feature = "plugin-vst3"),
                    target_os = "linux"
                ))]
                if message.addr == "/plugin_event" {
                    t.plugin_event_scoped(&message, Some(source), &mut start)?;
                } else {
                    t.translate(&message, &mut start)?;
                    of_the_lane(&mut start, source);
                }
                #[cfg(not(all(
                    any(feature = "plugin-clap", feature = "plugin-vst3"),
                    target_os = "linux"
                )))]
                {
                    t.translate(&message, &mut start)?;
                    of_the_lane(&mut start, source);
                }
            }
            EventLaneEvent::MidiNote {
                channel,
                note,
                velocity,
                length: held,
                program,
                voice,
            } => match t.midi_route(channel) {
                Some(MidiRoute::Bus(bus)) => {
                    if let Some(program) = program {
                        start.push(Cmd::BusEvent {
                            bus,
                            event: to_bus_event(
                                ChannelVoiceMessage::ProgramChange { channel, program },
                                source,
                            ),
                        });
                    }
                    let mut on = to_bus_event(
                        ChannelVoiceMessage::NoteOn {
                            channel,
                            note,
                            velocity,
                        },
                        source,
                    );
                    on.note_id = note_id(voice);
                    let off = BusEvent {
                        kind: Kind::NoteOff,
                        value: 0.0,
                        ..on
                    };
                    start.push(Cmd::BusEvent { bus, event: on });
                    release.push(Cmd::BusEvent { bus, event: off });
                    length = held.written;
                }
                Some(MidiRoute::Graph) => {
                    let Some(node) =
                        t.lane_midi_note(channel, note, velocity, &mut start, &mut release)?
                    else {
                        return Ok(None);
                    };
                    if let Some(lane) = self.lanes.get_mut(&id) {
                        lane.voices.insert(voice, node);
                    }
                    length = held.pedalled;
                }
                None => return Ok(None),
            },
            EventLaneEvent::ZoneNote {
                master,
                key,
                velocity,
                bend,
                pressure,
                timbre,
                length: held,
                voice,
            } => match t.zone_route(master) {
                Some(MidiRoute::Bus(bus)) => {
                    let events = zone_events(
                        MpeEvent::NoteOn {
                            note: voice,
                            side: Side::of_master(master).unwrap_or(Side::Lower),
                            channel: master,
                            key,
                            velocity,
                            bend,
                            pressure,
                            timbre,
                        },
                        source,
                        i16::from(master),
                    );
                    start.extend(events.into_iter().map(|event| Cmd::BusEvent { bus, event }));
                    for event in zone_events(
                        MpeEvent::NoteOff {
                            note: voice,
                            velocity: 0,
                        },
                        source,
                        i16::from(master),
                    ) {
                        release.push(Cmd::BusEvent { bus, event });
                    }
                    length = held.written;
                }
                Some(MidiRoute::Graph) => {
                    let Some(node) = t.lane_zone_note(
                        ZoneStart {
                            master,
                            key,
                            velocity,
                            bend,
                            pressure,
                            timbre,
                        },
                        &mut start,
                        &mut release,
                    )?
                    else {
                        return Ok(None);
                    };
                    if let Some(lane) = self.lanes.get_mut(&id) {
                        lane.voices.insert(voice, node);
                    }
                    length = held.pedalled;
                }
                None => return Ok(None),
            },
            EventLaneEvent::ZoneSet {
                master,
                key,
                voice,
                event,
            } => match t.zone_route(master) {
                Some(MidiRoute::Bus(bus)) => {
                    let event = match event {
                        MpeEvent::Bend { semitones, .. } => MpeEvent::Bend {
                            note: voice,
                            semitones,
                        },
                        MpeEvent::Pressure { value, .. } => {
                            MpeEvent::Pressure { note: voice, value }
                        }
                        MpeEvent::Timbre { value, .. } => MpeEvent::Timbre { note: voice, value },
                        MpeEvent::Controller {
                            controller: 74,
                            value,
                            ..
                        } => MpeEvent::Timbre { note: voice, value },
                        other => other,
                    };
                    start.extend(
                        zone_events(event, source, i16::from(master))
                            .into_iter()
                            .map(|event| Cmd::BusEvent { bus, event }),
                    );
                    if start.is_empty() {
                        return Ok(None);
                    }
                }
                Some(MidiRoute::Graph) => {
                    let Some(node) = self
                        .lanes
                        .get(&id)
                        .and_then(|l| l.voices.get(&voice).copied())
                    else {
                        return Ok(None);
                    };
                    t.lane_zone_set(master, key, node, event, &mut start);
                    if start.is_empty() {
                        return Ok(None);
                    }
                }
                None => return Ok(None),
            },
            EventLaneEvent::MidiSet { message, voices } => {
                let channel = message_channel(message);
                match t.midi_route(channel) {
                    Some(MidiRoute::Bus(_)) => {
                        // As the live input plays it: an event on the bus,
                        // or a plugin binding's mapped control.
                        let mut cmds = Vec::new();
                        t.translate_midi(message, &mut cmds)?;
                        start.extend(cmds.into_iter().map(|cmd| match cmd {
                            Cmd::BusEvent { bus, mut event } => {
                                event.source = source;
                                Cmd::BusEvent { bus, event }
                            }
                            other => other,
                        }));
                    }
                    Some(MidiRoute::Graph) => {
                        let nodes: Vec<i32> = voices
                            .iter()
                            .filter_map(|v| self.lanes.get(&id)?.voices.get(v).copied())
                            .collect();
                        t.lane_midi_set(message, &nodes, &mut start);
                    }
                    None => {}
                }
                if start.is_empty() {
                    return Ok(None);
                }
            }
            EventLaneEvent::PerNote {
                channel,
                note,
                message,
                voice,
            } => match t.midi_route(channel) {
                Some(MidiRoute::Bus(bus)) => {
                    let Some(event) =
                        per_note_event(message, source, channel, note, note_id(voice))
                    else {
                        return Ok(None);
                    };
                    start.push(Cmd::BusEvent { bus, event });
                }
                Some(MidiRoute::Graph) => {
                    let Some(node) = self
                        .lanes
                        .get(&id)
                        .and_then(|lane| lane.voices.get(&voice).copied())
                    else {
                        return Ok(None);
                    };
                    t.lane_per_note(node, channel, note, message, &mut start);
                    if start.is_empty() {
                        return Ok(None);
                    }
                }
                None => return Ok(None),
            },
        }
        Ok(Some(Cmd::EventLaneEntry {
            transport,
            position,
            tag,
            start,
            release,
            length,
        }))
    }

    /// **A lane entry left the engine**: it is no longer queued, and when it
    /// never ran, the nodes it would have made are forgotten.
    pub fn spent(&mut self, tag: EventLaneTag, start: &[Cmd], fired: bool, t: &mut CmdTranslator) {
        if !fired {
            t.forget_unrun(start);
        }
        if let Some(lane) = self.lanes.get_mut(&tag.lane)
            && lane.generation == tag.generation
        {
            lane.queued.remove(&tag.event);
        }
    }
}

impl OscServer {
    /// `/lane_new <transport:int32> <lane:int32> <target:int32>` -- makes lane
    /// `lane` on transport `transport`, its notes made at the tail of group
    /// `target` (the group that transport governs, for a pause to freeze
    /// them). An existing lane of that id is freed first. Replies `/done`.
    pub(in crate::osc::server) fn handle_lane_new(
        &mut self,
        mut args: Args,
        from: ClientId,
    ) -> Answer {
        let transport = self.transport_arg(&mut args)?;
        let lane = args.int()?;
        let target = args.int()?;
        if let Some(cmd) = self
            .lanes
            .make(lane, transport, target, &mut self.translator)
        {
            self.send_lane(cmd)?;
        }
        self.retune_timeout();
        self.done(from, "/lane_new");
        Ok(())
    }

    /// `/lane_set <lane:int32> <json>` -- replaces lane `lane`'s data whole
    /// (the JSON as a string or a blob, like a def's). What it had queued is
    /// cleared and fed again from the position; the notes it is sounding keep
    /// their releases. Replies `/done`.
    pub(in crate::osc::server) fn handle_lane_set(
        &mut self,
        mut args: Args,
        from: ClientId,
    ) -> Answer {
        let id = args.int()?;
        let json = crate::osc::args::json_payload(args.rest())?;
        if let Some(cmd) = self.lanes.set(id, json, &mut self.translator)? {
            self.send_lane(cmd)?;
        }
        self.feed_lane(id);
        self.done(from, "/lane_set");
        Ok(())
    }

    /// `/lane_amend <lane:int32> <json>` -- changes the notes of lane `lane`
    /// the JSON names and leaves the rest of its data as it is; what follows
    /// is `/lane_set`'s. Replies `/done`.
    pub(in crate::osc::server) fn handle_lane_amend(
        &mut self,
        mut args: Args,
        from: ClientId,
    ) -> Answer {
        let id = args.int()?;
        let json = crate::osc::args::json_payload(args.rest())?;
        if let Some(cmd) = self.lanes.amend(id, json, &mut self.translator)? {
            self.send_lane(cmd)?;
        }
        self.feed_lane(id);
        self.done(from, "/lane_amend");
        Ok(())
    }

    /// `/lane_free <lane:int32>` -- frees lane `lane`: what it queued is
    /// dropped and the notes it is sounding are released now. Replies `/done`.
    pub(in crate::osc::server) fn handle_lane_free(
        &mut self,
        mut args: Args,
        from: ClientId,
    ) -> Answer {
        let id = args.int()?;
        if !self.lanes.has(id) {
            return Err(format!("no lane {id}"));
        }
        if let Some(cmd) = self.lanes.free(id, &mut self.translator) {
            self.send_lane(cmd)?;
        }
        self.retune_timeout();
        self.done(from, "/lane_free");
        Ok(())
    }

    fn send_lane(&mut self, cmd: Cmd) -> Answer {
        self.handle
            .send(cmd)
            .map_err(|_| "command FIFO full".to_string())
    }

    /// **Transport `k` jumped** -- a locate, a loop set or cleared, a pass
    /// that went back to its mark: every lane on it is cleared and fed again
    /// from where it now stands. The engine releases the sounding notes on a
    /// jump itself, so the clear leaves releases alone.
    pub(in crate::osc::server) fn lanes_jumped(&mut self, k: usize) {
        for id in self.lanes.on(k) {
            if let Some(cmd) = self.lanes.clear(id, false, &mut self.translator)
                && self.send_lane(cmd).is_ok()
            {
                self.feed_lane(id);
            }
        }
    }

    /// **Transport `k` is about to land on `position`**: every lane on it is
    /// cleared and fed again from there, ahead of the locate.
    pub(in crate::osc::server) fn lanes_jumped_to(&mut self, k: usize, position: u64) {
        for id in self.lanes.on(k) {
            if let Some(cmd) = self.lanes.clear(id, false, &mut self.translator)
                && self.send_lane(cmd).is_ok()
            {
                self.feed_lane_from(id, k, position);
            }
        }
    }

    /// Where transport `k` stands, as a reply would say: a locate sent and not
    /// yet applied counts as done.
    pub(in crate::osc::server) fn transport_position(&self, k: usize) -> u64 {
        let now = (self.handle.reading().transport_reading(k)).unwrap_or_default();
        (self.transports[k].pending_locate)
            .and_then(|locate| locate.pending(&now))
            .unwrap_or(now.position)
    }

    /// One turn's feed: every lane topped up ahead of its transport, once the
    /// locates the engine made are dropped.
    pub(in crate::osc::server) fn feed_lanes(&mut self) {
        for k in 0..self.transports.len() {
            if let Some(locate) = self.transports[k].pending_locate {
                let now = self.handle.reading().transport_reading(k);
                let pending = now.and_then(|now| locate.pending(&now));
                self.transports[k].pending_locate = pending.map(|_| locate);
            }
        }
        for (id, _) in self.lanes.all() {
            self.feed_lane(id);
        }
    }

    /// Tops lane `id` up from where its transport stands.
    fn feed_lane(&mut self, id: i32) {
        let Some(k) = self
            .lanes
            .all()
            .into_iter()
            .find(|(lane, _)| *lane == id)
            .map(|(_, k)| k)
        else {
            return;
        };
        self.feed_lane_from(id, k, self.transport_position(k));
    }

    /// Tops lane `id`, on transport `k`, up from `position`.
    fn feed_lane_from(&mut self, id: i32, k: usize, position: u64) {
        let t = self.transports[k];
        let standing = Standing {
            position,
            window: (LOOKAHEAD_SECS * f64::from(self.handle.sample_rate)) as u64,
            looping: t.loop_span.map(|(a, b)| (a.max(0) as u64, b.max(0) as u64)),
            chain: (self.chains.get(&k)).map(|c| {
                let step = self.handle.reading().transport_step(k);
                (c, c.step_of(step, position, t.playing))
            }),
            end: t.end_mark.map(|(e, _)| e.max(0) as u64),
        };
        let handle = &mut self.handle;
        self.lanes
            .feed(id, standing, &mut self.translator, &mut |cmd| {
                handle.send(cmd).is_ok()
            });
    }

    /// **A lane entry left the engine** ([`EventLanes::spent`]).
    pub(in crate::osc::server) fn lane_spent(
        &mut self,
        tag: EventLaneTag,
        start: &[Cmd],
        fired: bool,
    ) {
        self.lanes.spent(tag, start, fired, &mut self.translator);
    }

    /// [`CmdTranslator::forget_unrun`], with this server's translator.
    pub(in crate::osc::server) fn forget_unrun(&mut self, cmds: &[Cmd]) {
        self.translator.forget_unrun(cmds);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_goes_through_the_steps_of_a_chain() {
        let chain = Chain::new(&[(0, 100), (300, 320), (50, 80), (0, 100)], false).unwrap();
        let at = |step, position, end| {
            super::ahead(&Standing {
                position,
                window: 50,
                chain: Some((&chain, step)),
                end,
                ..Standing::default()
            })
        };
        assert_eq!(at(0, 90, None), [(90, 100), (300, 320), (50, 70)]);
        // back over what is ahead already, it waits for its turn
        assert_eq!(at(2, 70, None), [(70, 80), (0, 40)]);
        assert_eq!(at(2, 50, None), [(50, 80), (0, 20)]);
        // out of the last there is no jump, and the mark ends it
        assert_eq!(at(3, 90, Some(100)), [(90, 100)]);
        // located into a step, it is that one's from there
        assert_eq!(at(0, 310, None), [(310, 320), (50, 80), (0, 10)]);
    }

    fn ahead(
        position: u64,
        window: u64,
        looping: Option<(u64, u64)>,
        end: Option<u64>,
    ) -> Vec<(u64, u64)> {
        super::ahead(&Standing {
            position,
            window,
            looping,
            end,
            chain: None,
        })
    }

    #[test]
    fn a_window_runs_straight_on_and_stops_at_the_end_mark() {
        assert_eq!(ahead(100, 50, None, None), vec![(100, 150)]);
        assert_eq!(ahead(100, 50, None, Some(120)), vec![(100, 120)]);
        assert!(ahead(130, 50, None, Some(120)).is_empty());
    }

    #[test]
    fn a_window_wraps_through_a_loop_and_covers_one_pass() {
        // 20 to the loop's end, and 30 more from its start.
        assert_eq!(
            ahead(80, 50, Some((0, 100)), None),
            vec![(80, 100), (0, 30)]
        );
        // A loop shorter than the window: one pass, never an event twice.
        assert_eq!(
            ahead(15, 50, Some((10, 30)), None),
            vec![(15, 30), (10, 15)]
        );
        // On the way into the loop its first pass is ahead, once.
        assert_eq!(ahead(5, 50, Some((10, 30)), None), vec![(5, 30)]);
        assert_eq!(ahead(0, 20, Some((10, 30)), None), vec![(0, 20)]);
        // Past the loop's end the position runs on, as the engine's does.
        assert_eq!(ahead(120, 50, Some((0, 100)), None), vec![(120, 170)]);
    }

    #[test]
    fn a_lanes_data_reads_notes_and_messages_in_position_order() {
        let events = parse_events(
            br#"{"notes": [[480, 960, "sine", {"freq": 440, "amp": 0.1}, "free"]],
                 "messages": [[0, "/mark", 1, 2.5, "cue"]]}"#,
            Decoder::new(),
        )
        .unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].0, 0);
        let EventLaneEvent::Message(m) = &events[0].1 else {
            panic!("the message first");
        };
        assert_eq!(
            m.args,
            vec![
                OscType::Int(1),
                OscType::Float(2.5),
                OscType::String("cue".into())
            ]
        );
        let EventLaneEvent::Note {
            length, release, ..
        } = &events[1].1
        else {
            panic!("then the note");
        };
        assert_eq!((*length, *release), (480, Release::Free));
        assert!(
            parse_events(br#"{"notes": [[0, 1, "x", {}, "slowly"]]}"#, Decoder::new()).is_err()
        );
    }
}
