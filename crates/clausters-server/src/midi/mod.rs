//! MIDI: standard channel-voice messages as a node/control actuation path
//!.
//!
//! Standard MIDI -- note on/off, velocity, aftertouch, pitch-bend, control
//! change, program change -- is the **primary** way to drive synthesis nodes
//! and their named `f32` input controls from a sequencer, the interoperable
//! path any DAW or controller speaks. (SysEx, when it lands, is reserved for
//! the non-musical control plane -- SynthDef/FaustDef load, buffers, topology --
//! never a tunnel for every OSC command.)
//!
//! This module is **transport-independent**: it parses/represents a decoded
//! [`ChannelVoiceMessage`] and holds the binding state ([`MidiBindings`]); the
//! mapping to engine commands lives in [`crate::osc::translate::CmdTranslator`]
//! (`translate_midi`), which synthesizes the equivalent `/synth_new` / `/node_set` /
//! `/node_free` and reuses the OSC path, so a MIDI-driven voice is byte-identical
//! to the OSC one. The wire transport (how UMP/MIDI bytes arrive -- UDP MIDI
//! 2.0, ALSA seq, or a virtual port) is the remaining open decision; see
//! `PLAN.md`. All of this runs on the network thread, never the audio
//! thread.
//!
//! **Backward compatibility**: messages are normalized to MIDI 2.0 / UMP
//! resolution (16-bit velocity, 32-bit controllers/pressure/bend); classic
//! MIDI 1.0 7/14-bit input is accepted and widened up to those (see
//! [`parse_midi1`]), so the same `f32` zones are driven either way.

use std::collections::{HashMap, HashSet};

use clausters_core::wire::registry::Registry;
use serde::{Deserialize, Serialize};

pub mod convert;
#[cfg(feature = "midi")]
pub mod live;
pub mod outs;
pub mod recording;
pub mod ump;

// MIDI-spawned voices get node IDs from a reserved range of the node-id
// partition (`clausters_core::wire::registry::NodeIdPartition`), disjoint from the
// client ID space and the `/synth_new -1` auto range, every range scaled from
// `--max-nodes`. The range is a registry: ids return on `/node_end`.

/// A decoded standard channel-voice message, normalized to MIDI 2.0 / UMP
/// resolution. One variant per message type the actuation path handles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ChannelVoiceMessage {
    NoteOn {
        channel: u8,
        note: u8,
        velocity: u16,
    },
    NoteOff {
        channel: u8,
        note: u8,
        velocity: u16,
    },
    /// Per-note (polyphonic) aftertouch.
    PolyAftertouch {
        channel: u8,
        note: u8,
        pressure: u32,
    },
    /// Channel pressure (mono aftertouch).
    ChannelAftertouch {
        channel: u8,
        pressure: u32,
    },
    ControlChange {
        channel: u8,
        controller: u8,
        value: u32,
    },
    ProgramChange {
        channel: u8,
        program: u8,
    },
    PitchBend {
        channel: u8,
        value: u32,
    },
}

impl ChannelVoiceMessage {
    /// It, on its channel of the group `group`: 16 channels for each group
    /// before it.
    #[must_use]
    pub fn of_group(mut self, group: u8) -> Self {
        match &mut self {
            Self::NoteOn { channel, .. }
            | Self::NoteOff { channel, .. }
            | Self::PolyAftertouch { channel, .. }
            | Self::ChannelAftertouch { channel, .. }
            | Self::ControlChange { channel, .. }
            | Self::ProgramChange { channel, .. }
            | Self::PitchBend { channel, .. } => *channel = (group << 4) | (*channel & 15),
        }
        self
    }
}

pub use clausters_core::wire::midi::{Message, widen_7_to_16, widen_7_to_32, widen_14_to_32};

impl From<Message> for ChannelVoiceMessage {
    /// A MIDI 1.0 message widened to MIDI 2.0 resolution, as it is played: a
    /// note-on of velocity 0 is a note-off of velocity 0, since MIDI 2.0 has
    /// no such convention ([`Message::played`]).
    fn from(message: Message) -> Self {
        match message.played() {
            Message::NoteOff {
                channel,
                key,
                velocity,
            } => Self::NoteOff {
                channel,
                note: key,
                velocity: widen_7_to_16(velocity),
            },
            Message::NoteOn {
                channel,
                key,
                velocity,
            } => Self::NoteOn {
                channel,
                note: key,
                velocity: widen_7_to_16(velocity),
            },
            Message::PolyPressure {
                channel,
                key,
                pressure,
            } => Self::PolyAftertouch {
                channel,
                note: key,
                pressure: widen_7_to_32(pressure),
            },
            Message::Control {
                channel,
                controller,
                value,
            } => Self::ControlChange {
                channel,
                controller,
                value: widen_7_to_32(value),
            },
            Message::Program { channel, program } => Self::ProgramChange { channel, program },
            Message::Pressure { channel, pressure } => Self::ChannelAftertouch {
                channel,
                pressure: widen_7_to_32(pressure),
            },
            Message::Bend { channel, value } => Self::PitchBend {
                channel,
                value: widen_14_to_32(value),
            },
        }
    }
}

/// Decode one classic MIDI 1.0 channel-voice message from a status byte and up
/// to two data bytes, widening to MIDI 2.0 resolution. Returns `None` for
/// non-channel-voice or malformed input. (A provisional helper for testing and
/// for a future MIDI-1.0-capable transport; the canonical wire form is UMP.)
pub fn parse_midi1(status: u8, data1: u8, data2: u8) -> Option<ChannelVoiceMessage> {
    Message::parse(&[status, data1, data2]).map(ChannelVoiceMessage::from)
}

/// How one MIDI channel actuates nodes: which instrument def to instantiate
/// per note, where, and which control each expressive message drives. Defaults
/// match the client `Event` convention (`freq`/`amp`); `/midi_map` overrides
/// or adds entries.
#[derive(Clone, Serialize, Deserialize)]
pub struct MidiBinding {
    /// Instrument def name (SynthDef *or* FaustDef -- actuated identically).
    pub instrument: String,
    pub target: i32,
    pub action: i32,
    /// Note off sets `gate_control` to 0 (gate-aware defs) instead of `/node_free`.
    pub gate: bool,
    /// Control names per message type (overridable via `/midi_map`).
    pub freq_control: String,
    pub amp_control: String,
    pub gate_control: String,
    pub bend_control: Option<String>,
    /// Channel pressure (mono aftertouch).
    pub pressure_control: Option<String>,
    /// Poly (per-note) aftertouch.
    pub poly_control: Option<String>,
    /// A zone's third dimension (its timbre controller). A zone defaults it to
    /// `slide`; a per-channel binding has none.
    #[serde(default)]
    pub timbre_control: Option<String>,
    /// Note-off velocity, set on the voice as it is released.
    #[serde(default)]
    pub lift_control: Option<String>,
    /// CC number -> control name.
    pub cc: HashMap<u8, String>,
    /// Program number -> instrument def name (program change re-selects it).
    pub programs: HashMap<u8, String>,
    /// When the instrument is a **GraphDef**, the shared instance group
    /// spawned at bind time. A note then spawns a per-voice sub-graph
    /// (`/graph_newVoice`) inside it instead of a plain `/synth_new`. Runtime only --
    /// not persisted (it is re-instantiated on restore).
    #[serde(skip)]
    pub graph_instance: Option<i32>,
    /// The event bus a routed binding writes (`/midi_bind channel bus`): the
    /// channel's messages go there, and whatever reads it plays them. `None`
    /// for an instrument binding.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<u32>,
    /// The node an instrument binding made -- a `Voices` node of a SynthDef
    /// or a FaustDef, or a plugin's -- reading [`Self::bus`]. Runtime only:
    /// made again on restore.
    #[serde(skip)]
    pub node: Option<i32>,
    /// The event bus the channel writes: the route, or the bus an instrument
    /// binding's node reads. Runtime only.
    #[serde(skip)]
    pub bus: Option<u32>,
}

/// A persisted binding: a channel plus its config, written to `midi.json` and
/// re-issued at startup so a MIDI-driven setup survives a restart. The
/// runtime `graph_instance` is excluded (re-instantiated on restore). A zone's
/// entry is its master channel with `zone` set; a file written before zones
/// has none and loads as it did.
#[derive(Clone, Serialize, Deserialize)]
pub struct PersistedBinding {
    pub channel: u8,
    pub binding: MidiBinding,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<ZoneConfig>,
}

/// What an MPE zone adds to a binding: how many members it was bound with (0
/// waits for the device's RPN 6, which wins when it comes) and the controller
/// its third dimension is read from.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ZoneConfig {
    pub members: u8,
    #[serde(default = "timbre_cc")]
    pub timbre_cc: u8,
}

fn timbre_cc() -> u8 {
    clausters_midi::mpe::TIMBRE_CC
}

/// An MPE zone bound to an instrument: its binding (the instrument, where its
/// voices go, whether they gate, and the controls each dimension moves) and
/// its configuration.
#[derive(Clone)]
pub struct ZoneBinding {
    pub binding: MidiBinding,
    pub config: ZoneConfig,
}

impl ZoneBinding {
    /// A zone of `members` playing `instrument`: a binding whose pressure and
    /// timbre default to the controls `press` and `slide` -- the built-in
    /// `default`'s -- so a def that declares them plays the three dimensions
    /// with nothing mapped.
    pub fn new(members: u8, instrument: String, target: i32, action: i32, gate: bool) -> Self {
        let mut binding = MidiBinding::new(instrument, target, action, gate);
        binding.pressure_control = Some("press".into());
        binding.timbre_control = Some("slide".into());
        Self {
            binding,
            config: ZoneConfig {
                members,
                timbre_cc: timbre_cc(),
            },
        }
    }

    /// A zone of `members` routed to event bus `bus`: its notes and their
    /// expression go there, each note by its own identity.
    pub fn routed(members: u8, bus: u32) -> Self {
        Self {
            binding: MidiBinding::routed(bus),
            config: ZoneConfig {
                members,
                timbre_cc: timbre_cc(),
            },
        }
    }
}

/// A zone's sounding note, by the decoder's note id: its voice, its key and
/// the zone (by master channel) it plays in.
#[derive(Clone, Copy, Debug)]
pub struct ZoneVoice {
    pub id: i32,
    pub key: u8,
    pub master: u8,
}

/// A zone's note as it starts, the state its channel was in included.
#[derive(Clone, Copy, Debug)]
pub struct ZoneStart {
    pub master: u8,
    pub key: u8,
    pub velocity: u16,
    pub bend: f32,
    pub pressure: u32,
    pub timbre: u32,
}

impl ZoneStart {
    /// The note `event` starts, where it starts one.
    pub fn of(event: &clausters_midi::mpe::MpeEvent) -> Option<Self> {
        let clausters_midi::mpe::MpeEvent::NoteOn {
            side,
            key,
            velocity,
            bend,
            pressure,
            timbre,
            ..
        } = *event
        else {
            return None;
        };
        Some(Self {
            master: side.master(),
            key,
            velocity,
            bend,
            pressure,
            timbre,
        })
    }
}

impl MidiBinding {
    pub fn new(instrument: String, target: i32, action: i32, gate: bool) -> Self {
        Self {
            instrument,
            target,
            action,
            gate,
            freq_control: "freq".into(),
            amp_control: "amp".into(),
            gate_control: "gate".into(),
            bend_control: None,
            pressure_control: None,
            poly_control: None,
            timbre_control: None,
            lift_control: None,
            cc: HashMap::new(),
            programs: HashMap::new(),
            graph_instance: None,
            route: None,
            node: None,
            bus: None,
        }
    }

    /// A binding that routes its channel to event bus `bus`, and plays
    /// nothing of its own.
    pub fn routed(bus: u32) -> Self {
        Self {
            route: Some(bus),
            bus: Some(bus),
            ..Self::new(String::new(), 0, 0, false)
        }
    }
}

/// **A channel voice message as an event on a bus**, from `source`, at
/// MIDI 2.0 resolution: a note named by its channel and key, a polyphonic
/// pressure as that key's pressure expression, and the channel's controller,
/// pressure, bend and program.
pub fn to_bus_event(msg: ChannelVoiceMessage, source: u128) -> crate::dsp::event_bus::BusEvent {
    use crate::dsp::event_bus::{BusEvent, Expression, Kind};
    use ChannelVoiceMessage::*;
    let event = |kind, channel: u8| BusEvent {
        channel: i16::from(channel),
        ..BusEvent::new(kind, source)
    };
    match msg {
        NoteOn {
            channel,
            note,
            velocity,
        } => BusEvent {
            key: i16::from(note),
            value: f64::from(velocity) / f64::from(u16::MAX),
            ..event(
                if velocity == 0 {
                    Kind::NoteOff
                } else {
                    Kind::NoteOn
                },
                channel,
            )
        },
        NoteOff {
            channel,
            note,
            velocity,
        } => BusEvent {
            key: i16::from(note),
            value: f64::from(velocity) / f64::from(u16::MAX),
            ..event(Kind::NoteOff, channel)
        },
        PolyAftertouch {
            channel,
            note,
            pressure,
        } => BusEvent {
            key: i16::from(note),
            index: Expression::Pressure as u32,
            value: f64::from(pressure) / f64::from(u32::MAX),
            ..event(Kind::Expression, channel)
        },
        ChannelAftertouch { channel, pressure } => BusEvent {
            value: f64::from(pressure) / f64::from(u32::MAX),
            ..event(Kind::Pressure, channel)
        },
        ControlChange {
            channel,
            controller,
            value,
        } => BusEvent {
            index: u32::from(controller),
            value: f64::from(value) / f64::from(u32::MAX),
            ..event(Kind::Controller, channel)
        },
        ProgramChange { channel, program } => BusEvent {
            index: u32::from(program),
            ..event(Kind::Program, channel)
        },
        PitchBend { channel, value } => BusEvent {
            value: f64::from(convert::bend2control(value)),
            ..event(Kind::Bend, channel)
        },
    }
}

/// **A bus's event as the MIDI 1.0 message it is**, where it is one's: a
/// channel's controller, bend, pressure and program, a key's pressure, and an
/// expression of a whole channel as the controller that carries it. A note is
/// its reader's to write, since one it ends may be named by no key.
#[must_use]
pub fn midi1_of(e: &crate::dsp::event_bus::BusEvent) -> Option<[u8; 3]> {
    use crate::dsp::event_bus::{Expression, Kind};
    let channel = e.channel.clamp(0, 15) as u8;
    let data7 = |v: f64| (v.clamp(0.0, 1.0) * 127.0).round() as u8;
    let bend = |v: f64| {
        let v = (v.clamp(-1.0, 1.0) * 8191.0 + 8192.0).round() as u32;
        [0xE0 | channel, (v & 127) as u8, ((v >> 7) & 127) as u8]
    };
    let controller = |cc: u8, v: f64| [0xB0 | channel, cc, data7(v)];
    Some(match e.kind {
        Kind::Controller => controller((e.index & 127) as u8, e.value),
        Kind::Bend => bend(e.value),
        Kind::Pressure => [0xD0 | channel, data7(e.value), 0],
        Kind::Program => [0xC0 | channel, (e.index & 127) as u8, 0],
        Kind::Expression => match Expression::from_u32(e.index)? {
            Expression::Pressure if e.key >= 0 => [0xA0 | channel, e.key as u8, data7(e.value)],
            // the rest is a note's alone, which a channel's message is not
            _ if e.key >= 0 || e.note_id >= 0 => return None,
            Expression::Pressure => [0xD0 | channel, data7(e.value), 0],
            Expression::Tuning => bend(e.value / 2.0),
            Expression::Brightness => controller(74, e.value),
            Expression::Volume => controller(7, e.value),
            Expression::Pan => controller(10, e.value),
            Expression::Expression => controller(11, e.value),
            Expression::Vibrato => return None,
        },
        Kind::NoteOn | Kind::NoteOff | Kind::Choke | Kind::Control => return None,
    })
}

/// The server's MIDI binding state: per-channel bindings, the live
/// `(channel, note) -> node` voice table, and the registry of the reserved
/// node-id range. Lives on the network thread.
pub struct MidiBindings {
    pub channels: HashMap<u8, MidiBinding>,
    pub voices: HashMap<(u8, u8), i32>,
    /// MPE zones, by master channel (0 or 15).
    pub zones: HashMap<u8, ZoneBinding>,
    /// The zones' decoder: the live input goes through it, and what it passes
    /// through untouched is a plain channel's.
    pub decoder: clausters_midi::mpe::Decoder,
    /// The zones' sounding notes, by the decoder's note id: on a GraphDef's
    /// zone, the voice each note is.
    pub zone_voices: HashMap<u32, ZoneVoice>,
    /// On a routed zone, the master of each sounding note's zone, by the
    /// decoder's note id.
    pub zone_notes: HashMap<u32, u8>,
    /// The sustain pedals down over a GraphDef's channel or zone, whose voices
    /// nothing else would hold: a node that reads notes holds its own.
    pub pedals: HashSet<Played>,
    /// The graph voices a pedal holds, their notes ended.
    pub pedalled: Vec<PedalledVoice>,
    ids: Registry,
}

/// What plays graph voices: a channel, or an MPE zone by its master.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Played {
    Channel(u8),
    Zone(u8),
}

/// A graph voice whose note ended under the pedal: sounding as held until the
/// pedal is let go, and released then with the velocity its note was.
#[derive(Debug, Clone, Copy)]
pub struct PedalledVoice {
    pub of: Played,
    pub key: u8,
    pub id: i32,
    pub velocity: u16,
}

impl MidiBindings {
    /// Bindings whose voice ids come from `[base, base + capacity)` -- the
    /// MIDI range of the node-id partition.
    pub fn new(base: i64, capacity: usize) -> Self {
        Self {
            channels: HashMap::new(),
            voices: HashMap::new(),
            zones: HashMap::new(),
            decoder: clausters_midi::mpe::Decoder::new(),
            zone_voices: HashMap::new(),
            zone_notes: HashMap::new(),
            pedals: HashSet::new(),
            pedalled: Vec::new(),
            ids: Registry::new(base, capacity),
        }
    }

    /// **Goes on from `was`, whose voices are gone**: the zones' decoder with
    /// its layout and no note held. The bindings come back one by one
    /// ([`Self::persist`]), since each makes a node.
    pub fn after(&mut self, was: &mut Self) {
        self.decoder = was.decoder.with_layout();
    }

    /// The channels a zone may reach: every one no per-channel binding holds.
    /// Kept on the decoder, so a device's RPN cannot widen a zone over one.
    pub fn refresh_allowed(&mut self) {
        let bound = self
            .channels
            .keys()
            .fold(0u16, |mask, &c| if c < 16 { mask | (1 << c) } else { mask });
        self.decoder.set_allowed(!bound);
    }

    /// Allocate a node ID for a MIDI-spawned voice; `None` when every id in
    /// the range is still tied to a live or in-flight voice (ids return as
    /// their nodes end -- the range recycles, never counts up).
    pub fn alloc_id(&mut self) -> Option<i32> {
        self.ids.alloc(1).map(|id| id as i32)
    }

    /// Returns a dead voice's id to the range; ids outside it are ignored
    /// (they belong to another registry).
    pub fn release_id(&mut self, id: i64) {
        self.pedalled.retain(|v| i64::from(v.id) != id);
        if self.ids.contains(id) {
            let _ = self.ids.release(id, 1);
        }
    }

    /// The current bindings as a stable, persistable list, sorted by
    /// channel for a deterministic file.
    pub fn persist(&self) -> Vec<PersistedBinding> {
        let mut out: Vec<PersistedBinding> = self
            .channels
            .iter()
            .map(|(&channel, binding)| PersistedBinding {
                channel,
                binding: binding.clone(),
                zone: None,
            })
            .chain(self.zones.iter().map(|(&master, zone)| PersistedBinding {
                channel: master,
                binding: zone.binding.clone(),
                zone: Some(zone.config),
            }))
            .collect();
        out.sort_by_key(|b| b.channel);
        out
    }

    /// Drop all voices of a channel (on unbind), returning their node IDs.
    pub fn drain_channel(&mut self, channel: u8) -> Vec<i32> {
        let ids: Vec<((u8, u8), i32)> = self
            .voices
            .iter()
            .filter(|((c, _), _)| *c == channel)
            .map(|(k, v)| (*k, *v))
            .collect();
        for (k, _) in &ids {
            self.voices.remove(k);
        }
        let mut ids: Vec<i32> = ids.into_iter().map(|(_, id)| id).collect();
        ids.extend(self.drain_pedal(Played::Channel(channel)));
        ids
    }

    /// The pedal of `of` forgotten and the voices it held taken out, on an
    /// unbind, returning their node IDs.
    pub fn drain_pedal(&mut self, of: Played) -> Vec<i32> {
        self.pedals.remove(&of);
        self.lift(|v| v.of == of)
            .into_iter()
            .map(|v| v.id)
            .collect()
    }

    /// The voices a pedal holds that `which` names, held no longer.
    pub fn lift(&mut self, which: impl Fn(&PedalledVoice) -> bool) -> Vec<PedalledVoice> {
        let (lifted, held) = self.pedalled.drain(..).partition(|v| which(v));
        self.pedalled = held;
        lifted
    }

    /// Node IDs of every live voice on a channel (for channel-wide messages).
    pub fn voice_ids(&self, channel: u8) -> Vec<i32> {
        self.voices
            .iter()
            .filter(|((c, _), _)| *c == channel)
            .map(|(_, &id)| id)
            .chain(
                self.pedalled
                    .iter()
                    .filter(|v| v.of == Played::Channel(channel))
                    .map(|v| v.id),
            )
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_on_velocity0_is_note_off() {
        assert!(matches!(
            parse_midi1(0x90, 60, 0),
            Some(ChannelVoiceMessage::NoteOff { note: 60, .. })
        ));
        assert!(matches!(
            parse_midi1(0x90, 60, 100),
            Some(ChannelVoiceMessage::NoteOn { note: 60, .. })
        ));
    }

    #[test]
    fn pitch_bend_center() {
        // 14-bit center is 0x2000 -> ~0x8000_0000 widened.
        if let Some(ChannelVoiceMessage::PitchBend { value, .. }) = parse_midi1(0xe0, 0x00, 0x40) {
            assert!(convert::bend2control(value).abs() < 1e-3);
        } else {
            panic!("expected pitch bend");
        }
    }
}
