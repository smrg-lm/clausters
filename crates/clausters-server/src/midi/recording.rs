//! **MIDI recorded**: what reaches the live input while a transport rolls,
//! each message at the sample it came in, and the Standard MIDI File it is
//! written to (`/midi_record`, `/midi_recordStop`).
//!
//! **It is recorded on the axis a sound file is.** A `DiskOut` in the group a
//! transport governs writes a frame for every sample the transport rolls,
//! through its loops and past its locates; a message here is stamped by the
//! same clock ([`Turn`]), so a file of notes and one of sound begun at
//! one position and recorded in one pass say the same instant by the same
//! second.
//!
//! **The messages are kept as they came and read once, at the end**
//! ([`Recording::file`]): where the file starts is known when the transport has
//! been there, and the tempo its ticks count is whoever stops it to say. The
//! file states that tempo, and each message is at the tick that gives its
//! second back through it, so a tempo that ramps, which a file cannot say,
//! moves the beats and never the times.
//!
//! **What the player holds as the file starts is in it**: a key already down,
//! the last value of each controller, the bend, the pressure and the program
//! are written at its first tick. A key struck a little ahead of the first
//! beat is a note of it, and one still down at the end is let go there.

use std::collections::BTreeSet;

use clausters_core::timing::tempomap::{Breakpoint, TempoMap};
use clausters_core::timing::transport_pass::TransportReading;
use clausters_core::wire::midi::Message;
use clausters_midi::inputs::hears;

use super::ChannelVoiceMessage;

/// The ticks a beat is counted in: half a millisecond at 120 beats a minute.
pub const PPQ: u16 = 960;

/// **One look at a transport**, from the thread that takes the messages.
#[derive(Clone, Copy, Debug, Default)]
pub struct Turn {
    /// How the transport stood at the last block.
    pub at: TransportReading,
    /// The samples it has spent stopped: what a sample of the device is taken
    /// to its clock by.
    pub frozen: u64,
}

/// One message, at its transport's clock.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Taken {
    /// Earlier by the effects than it came, in a recording that counts them.
    clock: i64,
    message: Message,
}

/// **What came in of a recording under way** ([`Recording::since`]), in
/// samples from its file's start: before it, what is held as it starts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Came {
    /// Where the transport is.
    pub now: i64,
    /// The messages, in the order they came.
    pub messages: Vec<(i64, [u8; 3])>,
}

/// **One recording**, of a transport.
#[derive(Clone, Debug)]
pub struct Recording {
    transport: usize,
    /// The position its file starts at; `None` starts it where it was asked
    /// for.
    from: Option<u64>,
    /// The transport's clock as it was asked for.
    opened: i64,
    /// The transport's clock at the file's start, once it has been there.
    began: Option<i64>,
    /// How late the effects that play make what is heard, now, in a recording
    /// that counts them ([`Self::played_over`]).
    effects: Option<u64>,
    /// The one input it keeps ([`Self::kept_to`]).
    only: Option<String>,
    taken: Vec<Taken>,
}

impl Recording {
    /// A recording of transport `transport`, which stands as `turn` says, from
    /// the first time it is at position `from`, or from here.
    #[must_use]
    pub fn new(transport: usize, from: Option<u64>, turn: Turn) -> Recording {
        let opened = turn.at.clock as i64;
        Recording {
            transport,
            from,
            opened,
            began: from.is_none().then_some(opened),
            effects: None,
            only: None,
            taken: Vec::new(),
        }
    }

    /// This recording, keeping what comes in at the input `only` names, or at
    /// every one for none.
    #[must_use]
    pub fn kept_to(mut self, only: Option<String>) -> Recording {
        self.only = only;
        self
    }

    /// Whether it keeps a message that came in at `source`.
    #[must_use]
    pub fn hears(&self, source: Option<&str>) -> bool {
        hears(self.only.as_deref(), source)
    }

    /// **What is heard is `effects` samples late from here on**, by what the
    /// effects that play take: each message is as much earlier as that was
    /// when it came, whatever it becomes later. Until it is said nothing is
    /// counted, and `late` is all a file is told.
    pub fn played_over(&mut self, effects: u64) {
        self.effects = Some(effects);
    }

    /// Whether it counts how late the effects make what is heard.
    #[must_use]
    pub fn counts_effects(&self) -> bool {
        self.effects.is_some()
    }

    /// The transport it records.
    #[must_use]
    pub fn transport(&self) -> usize {
        self.transport
    }

    /// **The transport, looked at**: where the file starts is noted the first
    /// time the transport has rolled over it since the recording was asked for.
    pub fn follow(&mut self, turn: Turn) {
        let (None, Some(from)) = (self.began, self.from) else {
            return;
        };
        let clock = turn.at.clock as i64;
        let rolled = clock - self.opened;
        let past = turn.at.position as i64 - from as i64;
        // a transport standing on it has not played it yet
        let there = past > 0 || (past == 0 && turn.at.pass.rolling);
        if there && past <= rolled {
            self.began = Some(clock - past);
        }
    }

    /// **`message` came in at the device's sample `sample`.** While the
    /// transport stands still nothing is recorded but the keys let go, which
    /// end the notes it stopped on.
    pub fn take(&mut self, turn: Turn, sample: u64, message: Message) {
        self.follow(turn);
        let message = message.played();
        let stands = turn.at.clock as i64;
        let clock = if turn.at.pass.rolling {
            sample as i64 - turn.frozen as i64
        } else if self.waits(turn) {
            // ahead of the first sample it will roll
            stands - 1
        } else if matches!(message, Message::NoteOff { .. }) {
            stands
        } else {
            return;
        };
        let clock = match self.effects {
            // in the order they came, though what is heard is less late now
            Some(late) => (self.taken.last())
                .map_or(i64::MIN, |last| last.clock)
                .max(clock - late as i64),
            None => clock,
        };
        self.taken.push(Taken { clock, message });
    }

    /// **What it took since its `n`th message**, for a view of what is being
    /// played: each message as its file will have it (`late` as
    /// [`Self::file`] is given it), and nothing until its start is known.
    /// Read, and nothing ended by it.
    #[must_use]
    pub fn since(&self, n: usize, turn: Turn, late: u64) -> Option<Came> {
        let start = self.began? + late as i64;
        let new = self.taken.get(n..).unwrap_or_default();
        Some(Came {
            now: turn.at.clock as i64 - self.effects.unwrap_or(0) as i64 - start,
            messages: (new.iter())
                .map(|t| (t.clock - start, t.message.bytes()))
                .collect(),
        })
    }

    /// Whether the transport has not come to the file's start yet: what is
    /// played meanwhile may still be held as it does.
    fn waits(&self, turn: Turn) -> bool {
        self.began.is_none_or(|began| began == turn.at.clock as i64)
    }

    /// **The recording as a Standard MIDI File**, its ticks counted by
    /// `tempo` from the file's start and the messages `late` samples earlier
    /// than they came: how late what they were played along with was heard.
    /// The recording begins `lead` samples into the file, so one begun inside
    /// a bar may be written from where the bar starts. `turn` is how the
    /// transport stands as it ends.
    ///
    /// # Errors
    /// A tempo no file can state.
    pub fn file(
        mut self,
        turn: Turn,
        rate: f64,
        tempo: &TempoMap,
        late: u64,
        lead: u64,
    ) -> Result<Vec<u8>, String> {
        self.follow(turn);
        let mut events = Vec::new();
        let ends = turn.at.clock as i64 - self.effects.unwrap_or(0) as i64;
        if let Some(began) = self.began {
            let start = began + late as i64;
            let opens = lead as f64 / rate;
            let secs = |clock: i64| opens + (clock - start).max(0) as f64 / rate;
            // what is held as the file starts, in the order it came
            let mut held: Vec<Message> = Vec::new();
            let mut sounding: BTreeSet<(u8, u8)> = BTreeSet::new();
            let mut pedals: BTreeSet<u8> = BTreeSet::new();
            let mut started = false;
            let mut put = |at: f64, message: Message| {
                match message {
                    Message::NoteOn { channel, key, .. } => {
                        sounding.insert((channel, key));
                    }
                    Message::NoteOff { channel, key, .. } => {
                        // a key let go whose stroke is not in the file
                        if !sounding.remove(&(channel, key)) {
                            return;
                        }
                    }
                    Message::Control {
                        channel,
                        controller: 64,
                        value,
                    } => {
                        if value >= 64 {
                            pedals.insert(channel);
                        } else {
                            pedals.remove(&channel);
                        }
                    }
                    _ => {}
                }
                events.push((at, message.bytes()));
            };
            for Taken { clock, message } in self.taken {
                if clock < start {
                    held.retain(|m| about(m) != about(&message));
                    if !matches!(message, Message::NoteOff { .. }) {
                        held.push(message);
                    }
                    continue;
                }
                if !std::mem::replace(&mut started, true) {
                    put_held(&mut held, opens, &mut put);
                }
                put(secs(clock), message);
            }
            if !started {
                put_held(&mut held, opens, &mut put);
            }
            let end = secs(ends).max(opens + 1e-3);
            for (channel, key) in sounding {
                let off = Message::NoteOff {
                    channel,
                    key,
                    velocity: 0,
                };
                events.push((end, off.bytes()));
            }
            // the sustain pedal holds notes as a key does; a wheel or any
            // other controller stays where it was left
            for channel in pedals {
                let up = Message::Control {
                    channel,
                    controller: 64,
                    value: 0,
                };
                events.push((end, up.bytes()));
            }
        }
        written(&events, tempo)
    }
}

/// What a message is about, which the next one about it replaces: a key, a
/// controller, or a channel's program, pressure or bend.
fn about(message: &Message) -> (u8, u8) {
    let [status, first, _] = message.bytes();
    match status & 0xF0 {
        0x80 | 0x90 => (0x90 | (status & 15), first),
        0xA0 | 0xB0 => (status, first),
        _ => (status, 0),
    }
}

/// What was held as the recording starts, at its start (`at`): the controllers
/// ahead of the notes they shape.
fn put_held(held: &mut Vec<Message>, at: f64, put: &mut impl FnMut(f64, Message)) {
    let (notes, streams): (Vec<_>, Vec<_>) =
        (held.drain(..)).partition(|m| matches!(m, Message::NoteOn { .. }));
    for message in streams.into_iter().chain(notes) {
        put(at, message);
    }
}

/// `events`, each at its second, as a file whose tempo is `tempo`'s: its
/// breakpoints as a file states them, a step in whole microseconds a beat at a
/// whole tick, and each event at the tick that reads back as its second.
fn written(events: &[(f64, [u8; 3])], tempo: &TempoMap) -> Result<Vec<u8>, String> {
    let ticks = f64::from(PPQ);
    let tick = |beat: f64| (beat * ticks).round().max(0.0) as u32;
    let marks: Vec<clausters_midi::TempoMark> = tempo
        .breakpoints()
        .iter()
        .map(|point| clausters_midi::TempoMark {
            tick: tick(point.beats),
            micros: (1e6 / point.tempo).round().clamp(1.0, 16_777_215.0) as u32,
        })
        .collect();
    let stated: Vec<Breakpoint> = marks
        .iter()
        .map(|mark| Breakpoint {
            beats: f64::from(mark.tick) / ticks,
            tempo: 1e6 / f64::from(mark.micros),
            curve: clausters_core::timing::tempomap::Curve::Step,
        })
        .collect();
    let stated = TempoMap::from_breakpoints(&stated).map_err(|e| e.to_string())?;
    let events: Vec<clausters_midi::TimedMessage> = events
        .iter()
        .map(|(at, bytes)| clausters_midi::TimedMessage {
            tick: tick(stated.beats_at(*at)),
            bytes: *bytes,
        })
        .collect();
    Ok(clausters_midi::write_smf_with_tempo(
        &events,
        PPQ,
        &marks,
        &clausters_midi::Marks::default(),
    ))
}

/// A message as MIDI 1.0 says it: what a Standard MIDI File holds of what came
/// in at a finer resolution. A stroke stays one, however soft.
#[must_use]
pub fn narrowed(message: ChannelVoiceMessage) -> Message {
    use ChannelVoiceMessage as V;
    let seven = |v: u32| (v >> 25) as u8;
    match message {
        V::NoteOn {
            channel,
            note,
            velocity,
        } => Message::NoteOn {
            channel: channel & 15,
            key: note,
            velocity: ((velocity >> 9) as u8).max(1),
        },
        V::NoteOff {
            channel,
            note,
            velocity,
        } => Message::NoteOff {
            channel: channel & 15,
            key: note,
            velocity: (velocity >> 9) as u8,
        },
        V::PolyAftertouch {
            channel,
            note,
            pressure,
        } => Message::PolyPressure {
            channel: channel & 15,
            key: note,
            pressure: seven(pressure),
        },
        V::ChannelAftertouch { channel, pressure } => Message::Pressure {
            channel: channel & 15,
            pressure: seven(pressure),
        },
        V::ControlChange {
            channel,
            controller,
            value,
        } => Message::Control {
            channel: channel & 15,
            controller,
            value: seven(value),
        },
        V::ProgramChange { channel, program } => Message::Program {
            channel: channel & 15,
            program,
        },
        V::PitchBend { channel, value } => Message::Bend {
            channel: channel & 15,
            value: (value >> 18) as u16,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clausters_core::timing::transport_pass::TransportPass;

    const RATE: f64 = 48_000.0;

    /// A transport at `position` with `clock` elapsed under it, after
    /// `frozen` samples stopped.
    fn turn(clock: u64, position: u64, frozen: u64, rolling: bool) -> Turn {
        let pass = TransportPass {
            rolling,
            ..Default::default()
        };
        Turn {
            at: TransportReading {
                clock,
                position,
                pass,
                ..TransportReading::default()
            },
            frozen,
        }
    }

    fn message(bytes: [u8; 3]) -> Message {
        Message::parse(&bytes).unwrap()
    }

    /// The file's messages, each at its second.
    fn read(bytes: &[u8]) -> Vec<(f64, Vec<u8>)> {
        let file = clausters_midi::read_smf(bytes).unwrap();
        let points: Vec<Breakpoint> = file
            .tempo
            .iter()
            .map(|m| Breakpoint {
                beats: f64::from(m.tick) / f64::from(file.ppq),
                tempo: 1e6 / f64::from(m.micros),
                curve: clausters_core::timing::tempomap::Curve::Step,
            })
            .collect();
        let map = TempoMap::from_breakpoints(&points).unwrap();
        let secs = |tick: u32| map.secs_at(f64::from(tick) / f64::from(file.ppq));
        let round = |s: f64| (s * 1e3).round() / 1e3;
        (file.events.iter())
            .map(|(tick, bytes)| (round(secs(*tick)), bytes.clone()))
            .collect()
    }

    /// **The file starts where the transport was asked to be**, whatever it
    /// had been stopped before, and what came in is as much earlier as what it
    /// was played along with was late.
    #[test]
    fn a_message_is_at_the_time_its_transport_had_rolled() {
        let start = turn(1_000, 48_000, 9_000, false);
        let mut take = Recording::new(0, Some(48_000), start);
        let rolling = turn(1_000 + 4_800, 52_800, 9_000, true);
        take.take(rolling, 10_000 + 24_480, message([0x90, 60, 100]));
        take.take(rolling, 10_000 + 48_480, message([0x90, 60, 0]));
        let end = turn(200_000, 247_000, 9_000, true);
        let tempo = TempoMap::new(1.5);
        let file = take.clone().file(end, RATE, &tempo, 480, 0).unwrap();
        assert_eq!(
            read(&file),
            [(0.5, vec![0x90, 60, 100]), (1.0, vec![0x80, 60, 0])]
        );
        // the same, a second into its file
        let file = take.file(end, RATE, &tempo, 480, 48_000).unwrap();
        assert_eq!(
            read(&file),
            [(1.5, vec![0x90, 60, 100]), (2.0, vec![0x80, 60, 0])]
        );
    }

    /// **A latency that changes as it records is counted from there on**: a
    /// message is as much earlier as what is heard was late when it came, and
    /// none goes before the one it came after.
    #[test]
    fn a_message_is_as_early_as_the_effects_were_late_when_it_came() {
        let mut take = Recording::new(0, Some(0), turn(0, 0, 0, false));
        take.played_over(480);
        let rolling = turn(4_800, 4_800, 0, true);
        take.take(rolling, 24_480, message([0x90, 60, 100]));
        take.played_over(4_800);
        take.take(rolling, 52_800, message([0x80, 60, 0]));
        take.take(rolling, 76_800, message([0x90, 62, 100]));
        take.played_over(48_000);
        take.take(rolling, 96_000, message([0x80, 62, 0]));
        let came = take.since(0, turn(96_000, 96_000, 0, true), 0).unwrap();
        assert_eq!(came.now, 48_000);
        let end = turn(200_000, 200_000, 0, true);
        let file = take.file(end, RATE, &TempoMap::new(2.0), 0, 0).unwrap();
        let on = |at: f64, key: u8| (at, vec![0x90, key, 100]);
        let off = |at: f64, key: u8| (at, vec![0x80, key, 0]);
        assert_eq!(
            read(&file),
            [on(0.5, 60), off(1.0, 60), on(1.5, 62), off(1.5, 62)]
        );
    }

    /// **A key struck ahead of the first beat is a note of it**, with what its
    /// channel had been told, and one never let go ends with the file.
    #[test]
    fn what_is_held_as_the_file_starts_is_in_it() {
        let mut take = Recording::new(0, Some(48_000), turn(0, 0, 0, false));
        let before = turn(24_000, 24_000, 0, true);
        for bytes in [
            [0xB0, 7, 20],
            [0xB0, 7, 90],
            [0x90, 40, 80],
            [0x80, 40, 0],
            [0x90, 60, 100],
        ] {
            take.take(before, 47_000, message(bytes));
        }
        let after = turn(60_000, 60_000, 0, true);
        take.take(after, 72_000, message([0x80, 60, 0]));
        take.take(after, 72_000, message([0x90, 62, 100]));
        let end = turn(96_000, 96_000, 0, true);
        let file = take.file(end, RATE, &TempoMap::new(2.0), 0, 0).unwrap();
        assert_eq!(
            read(&file),
            [
                (0.0, vec![0xB0, 7, 90]),
                (0.0, vec![0x90, 60, 100]),
                (0.5, vec![0x80, 60, 0]),
                (0.5, vec![0x90, 62, 100]),
                (1.0, vec![0x80, 62, 0]),
            ]
        );
    }

    /// **The sustain pedal down at the end is let go there**, after the keys,
    /// and a wheel stays where it was left.
    #[test]
    fn a_pedal_held_to_the_end_is_let_go() {
        let mut take = Recording::new(0, None, turn(0, 0, 0, true));
        let rolling = turn(24_000, 24_000, 0, true);
        for bytes in [
            [0xB0, 1, 90],
            [0xB1, 64, 127],
            [0xB1, 64, 0],
            [0xB0, 64, 127],
            [0x90, 60, 100],
        ] {
            take.take(rolling, 24_000, message(bytes));
        }
        let end = turn(48_000, 48_000, 0, true);
        let file = take.file(end, RATE, &TempoMap::new(2.0), 0, 0).unwrap();
        let last: Vec<_> = read(&file)
            .into_iter()
            .filter(|(at, _)| *at > 0.5)
            .collect();
        assert_eq!(last, [(1.0, vec![0x80, 60, 0]), (1.0, vec![0xB0, 64, 0])]);
    }

    /// **A transport that stands still records nothing**, but the keys let go
    /// on it; one that never comes to the start leaves a file with nothing.
    #[test]
    fn a_stopped_transport_records_only_what_is_let_go() {
        let mut take = Recording::new(0, None, turn(0, 5_000, 0, true));
        take.take(turn(4_800, 9_800, 0, true), 4_800, message([0x90, 60, 100]));
        let stopped = turn(48_000, 53_000, 9_600, false);
        take.take(stopped, 57_600, message([0x90, 61, 100]));
        take.take(stopped, 57_600, message([0x80, 60, 0]));
        let file = take.file(stopped, RATE, &TempoMap::new(2.0), 0, 0).unwrap();
        assert_eq!(
            read(&file),
            [(0.1, vec![0x90, 60, 100]), (1.0, vec![0x80, 60, 0])]
        );

        let mut never = Recording::new(0, Some(480), turn(0, 9_600, 0, true));
        let on = turn(4_800, 14_400, 0, true);
        never.take(on, 4_800, message([0x90, 60, 100]));
        let file = never.file(on, RATE, &TempoMap::new(2.0), 0, 0).unwrap();
        assert!(read(&file).is_empty());
    }

    /// **What is played before the transport rolls is in the file only if it
    /// is still held as it does.**
    #[test]
    fn a_key_let_go_before_the_start_is_not_in_it() {
        let stands = turn(9_600, 0, 4_800, false);
        let mut take = Recording::new(0, None, stands);
        for bytes in [[0x90, 50, 100], [0x90, 52, 100], [0x80, 50, 0]] {
            take.take(stands, 14_400, message(bytes));
        }
        let end = turn(57_600, 48_000, 4_800, true);
        let file = take.file(end, RATE, &TempoMap::new(2.0), 0, 0).unwrap();
        assert_eq!(
            read(&file),
            [(0.0, vec![0x90, 52, 100]), (1.0, vec![0x80, 52, 0])]
        );
    }

    /// **A ramp is a step in a file, and the times stay**: the ticks are
    /// counted by the tempo the file states.
    #[test]
    fn a_tempo_the_file_cannot_say_moves_no_message() {
        let mut tempo = TempoMap::new(1.0);
        tempo.ramp(1.0, 2.0, 3.0, 2.0).unwrap();
        let mut take = Recording::new(0, None, turn(0, 0, 0, true));
        let on = turn(48_000, 48_000, 0, true);
        for n in 0..8 {
            take.take(on, 24_000 * n, message([0xC0, n as u8, 0]));
        }
        let file = take.file(on, RATE, &tempo, 0, 0).unwrap();
        let times: Vec<f64> = read(&file).iter().map(|(at, _)| *at).collect();
        assert_eq!(times, [0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5]);
    }

    /// **What comes in at MIDI 2.0's resolution is written at MIDI 1.0's**,
    /// and the softest stroke is still one.
    #[test]
    fn a_fine_message_is_narrowed() {
        let on = |velocity| ChannelVoiceMessage::NoteOn {
            channel: 1,
            note: 60,
            velocity,
        };
        assert_eq!(narrowed(on(1)).bytes(), [0x91, 60, 1]);
        for bytes in [
            [0x91, 60, 90],
            [0xB1, 7, 127],
            [0xE1, 0x12, 0x40],
            [0xD1, 33, 0],
        ] {
            let message = message(bytes);
            assert_eq!(narrowed(message.into()), message);
        }
    }
}
