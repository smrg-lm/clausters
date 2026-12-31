//! `/midi_query`, what the MIDI bindings are, read back; and the live input:
//! played, and recorded (`/midi_record`, `/midi_recordStop`).
//!
//! The bindings themselves are the translator's (`/midi_bind`,
//! `/midi_bindZone`, `/midi_unbind`, `/midi_map` go through
//! [`OscServer::handle_via_translate`]).

use clausters_midi::inputs::hears;
use clausters_midi::mpe::Side;

use super::super::*;
use crate::dsp::event_bus::midi_source;
use crate::midi::recording::{Recording, Turn, narrowed};
use crate::midi::ump::{UmpMessage, parse_ump};
use crate::midi::{MidiBinding, to_bus_event};
use clausters_core::timing::tempomap::TempoMap;
use clausters_core::wire::midi::Message;

impl OscServer {
    /// `/midi_query [channel...]` -- one `/midi_query.reply` per binding, then
    /// `/done "/midi_query"`. A reply is `kind channel members instrument
    /// target addAction gate` and then the control map as `selector name`
    /// pairs, then `bus` and the event bus the channel writes, and `node` and
    /// the node an instrument binding made (an empty instrument is a channel
    /// routed to a bus): `kind` is `"channel"` for a per-channel binding and `"zone"` for
    /// an MPE zone (`channel` its master, `members` as the device last set
    /// them). With no argument every binding is listed; a channel asked for
    /// and bound to nothing comes back as `"none" channel`.
    pub(in crate::osc::server) fn handle_midi_query(
        &mut self,
        args: Args,
        from: ClientId,
    ) -> Answer {
        let midi = &self.translator.midi;
        let asked: Vec<u8> = args
            .rest()
            .iter()
            .filter_map(|a| match a {
                OscType::Int(c) => u8::try_from(*c).ok(),
                _ => None,
            })
            .collect();
        let channels: Vec<u8> = if asked.is_empty() {
            let mut all: Vec<u8> = midi
                .channels
                .keys()
                .chain(midi.zones.keys())
                .copied()
                .collect();
            all.sort_unstable();
            all
        } else {
            asked
        };
        let mut replies = Vec::new();
        for channel in channels {
            let reply = if let Some(zone) = midi.zones.get(&channel) {
                let members = Side::of_master(channel)
                    .and_then(|side| midi.decoder.zone(side))
                    .map_or(zone.config.members, |z| z.members);
                let mut reply = vec![
                    OscType::String("zone".into()),
                    OscType::Int(i32::from(channel)),
                    OscType::Int(i32::from(members)),
                ];
                reply.extend(binding_args(&zone.binding, Some(zone.config.timbre_cc)));
                reply
            } else if let Some(binding) = midi.channels.get(&channel) {
                let mut reply = vec![
                    OscType::String("channel".into()),
                    OscType::Int(i32::from(channel)),
                    OscType::Int(0),
                ];
                reply.extend(binding_args(binding, None));
                reply
            } else {
                vec![
                    OscType::String("none".into()),
                    OscType::Int(i32::from(channel)),
                ]
            };
            replies.push(reply);
        }
        for reply in replies {
            self.reply(from, "/midi_query.reply", reply);
        }
        self.done(from, "/midi_query");
        Ok(())
    }

    /// **One message of the live input**, which came in at the device's sample
    /// `sample` ([`Self::sample_of`]): kept by what is being recorded, and
    /// played as the bindings say. The server's own ports call it, each with
    /// its number, whose 16 channels a binding names after those of the ones
    /// before it; and an application that holds the server and the ports,
    /// which says the `from` it came in at.
    pub fn midi_in(&mut self, bytes: &[u8], sample: u64, port: u8, from: Option<&str>) {
        let mut cmds = Vec::new();
        if let Some(message) = Message::parse(bytes) {
            self.record(sample, message, from);
            let channel = midi_source(u16::from(message.bytes()[0] & 15));
            for (only, bus) in &self.midi_buses {
                if hears(only.as_deref(), from) {
                    let event = to_bus_event(message.into(), channel);
                    cmds.push(Cmd::BusEvent { bus: *bus, event });
                }
            }
        }
        let played = (self.translator).translate_midi_port(port, bytes, &mut cmds);
        if let Err(e) = played.and_then(|()| self.send_all(cmds)) {
            warn!("midi: {e}");
        }
    }

    /// **What comes in at the input `only` names, or at every one, written on
    /// event bus `bus` too**, on its own channel and whatever is bound: what an
    /// application that holds the server lets a player hear themselves through.
    pub fn hear_midi(&mut self, only: Option<String>, bus: u32) {
        self.midi_buses.retain(|(held, _)| *held != only);
        self.midi_buses.push((only, bus));
    }

    /// **Records what comes in at the live input** while transport `transport`
    /// rolls, under `id`, from the first time it is at position `at`, or from
    /// here. A client's ids are the `int32`s it sends; an application that
    /// holds the server takes ids past them. With `over_effects` each message
    /// is counted from when what it was played with was heard, as late as the
    /// effects that played made it, and else a client says how late in all.
    /// `only` names the one input it keeps.
    ///
    /// # Errors
    /// An id whose recording is under way.
    pub fn record_midi(
        &mut self,
        id: i64,
        transport: usize,
        at: Option<u64>,
        over_effects: bool,
        only: Option<String>,
    ) -> Result<(), String> {
        if self.recordings.contains_key(&id) {
            return Err(format!("recording {id} is under way"));
        }
        let mut recording = Recording::new(transport, at, self.turn(transport)).kept_to(only);
        if over_effects {
            recording.played_over(0);
            self.note_effects(&mut recording);
        }
        self.recordings.insert(id, recording);
        Ok(())
    }

    /// **Recording `id` ended and thrown away.**
    ///
    /// # Errors
    /// No such recording.
    pub fn drop_midi(&mut self, id: i64) -> Result<(), String> {
        let gone = self.recordings.remove(&id);
        gone.map(drop).ok_or_else(|| format!("no recording {id}"))
    }

    /// **What recording `id` took since its `n`th message**
    /// ([`Recording::since`]); nothing of one that is not there or has not
    /// started.
    pub fn midi_since(&self, id: i64, n: usize, late: u64) -> Option<crate::midi::recording::Came> {
        let recording = self.recordings.get(&id)?;
        recording.since(n, self.turn(recording.transport()), late)
    }

    /// **Recording `id` ended, as a Standard MIDI File** ([`Recording::file`]),
    /// its beats counted by `tempo`, or by its transport's own.
    ///
    /// # Errors
    /// No such recording, or a tempo no file can state.
    pub fn recorded_midi(
        &mut self,
        id: i64,
        tempo: Option<TempoMap>,
        late: u64,
        lead: u64,
    ) -> Result<Vec<u8>, String> {
        let mut recording = self
            .recordings
            .remove(&id)
            .ok_or_else(|| format!("no recording {id}"))?;
        self.note_effects(&mut recording);
        let transport = recording.transport();
        let tempo = tempo.unwrap_or_else(|| self.own_tempo(transport));
        let rate = f64::from(self.handle.sample_rate);
        recording.file(self.turn(transport), rate, &tempo, late, lead)
    }

    /// **The device's sample at the Unix instant `came`**, with `now` the same
    /// clock read beside this call: by the line the device's callbacks state,
    /// or, on an engine with none, counted back from the last block.
    pub fn sample_of(&self, came: f64, now: f64) -> u64 {
        let rate = f64::from(self.handle.sample_rate);
        let sample = match self.handle.device_epoch().get() {
            Some(epoch) => (came - epoch) * rate,
            None => self.handle.current_samples() as f64 - (now - came).max(0.0) * rate,
        };
        sample.max(0.0) as u64
    }

    fn turn(&self, transport: usize) -> Turn {
        Turn {
            at: self
                .handle
                .reading()
                .transport_reading(transport)
                .unwrap_or_default(),
            frozen: self.handle.current_frozen_total(transport),
        }
    }

    fn record(&mut self, sample: u64, message: Message, from: Option<&str>) {
        let mut recordings = std::mem::take(&mut self.recordings);
        for recording in recordings.values_mut().filter(|r| r.hears(from)) {
            self.note_effects(recording);
            recording.take(self.turn(recording.transport()), sample, message);
        }
        self.recordings = recordings;
    }

    /// How late what is heard is now, noted by a recording that counts it.
    fn note_effects(&self, recording: &mut Recording) {
        if recording.counts_effects() {
            recording.played_over(self.translator.late(self.handle.channels) as u64);
        }
    }

    /// What `/midi_ump` brings, recorded as the live input's messages are: as
    /// MIDI 1.0 says them, a message to one note left out.
    pub(in crate::osc::server) fn record_ump(&mut self, msg: &OscMessage) {
        if self.recordings.is_empty() {
            return;
        }
        let words: Vec<u32> = msg
            .args
            .iter()
            .filter_map(|arg| match arg {
                OscType::Int(word) => Some(*word as u32),
                OscType::Long(word) => Some(*word as u32),
                _ => None,
            })
            .collect();
        let sample = match self.clock {
            TimeSource::Wall { .. } => self.sample_of(self.unix_secs(), self.unix_secs()),
            TimeSource::Sample { .. } => self.handle.current_samples(),
        };
        for message in parse_ump(&words) {
            let message = match message {
                UmpMessage::Voice(voice) => Some(narrowed(voice)),
                UmpMessage::Midi1(bytes) => Message::parse(&bytes),
                UmpMessage::PerNote { .. } => None,
            };
            if let Some(message) = message {
                self.record(sample, message, None);
            }
        }
    }

    /// Notes where each recording's file starts, once its transport gets there.
    pub(in crate::osc::server) fn follow_recordings(&mut self) {
        if self.recordings.is_empty() {
            return;
        }
        let mut recordings = std::mem::take(&mut self.recordings);
        for recording in recordings.values_mut() {
            recording.follow(self.turn(recording.transport()));
        }
        self.recordings = recordings;
    }

    /// `/midi_record <id:int32> [transport:int32 = 0] [position:int64]` --
    /// **records the MIDI that comes in while a transport rolls**, on the
    /// channel and in the order it comes, whoever sends it: the server's port
    /// and `/midi_ump`. `id` is the client's, and names the recording until
    /// `/midi_recordStop`; one that is taken is refused. The file starts the
    /// first time the transport is at `position`, or, with none, here.
    pub(in crate::osc::server) fn handle_midi_record(
        &mut self,
        mut args: Args,
        from: ClientId,
    ) -> Answer {
        let id = args.int()?;
        let transport = if args.is_empty() {
            0
        } else {
            self.transport_arg(&mut args)?
        };
        let at = match args.opt_long()? {
            Some(at) if at < 0 => return Err("a position is >= 0".into()),
            at => at.map(|at| at as u64),
        };
        self.record_midi(i64::from(id), transport, at, false, None)?;
        self.done_with(from, "/midi_record", vec![OscType::Int(id)]);
        Ok(())
    }

    /// `/midi_recordStop <id:int32> <path:string> [tempo:string]
    /// [late:int64 = 0]` -- **ends a recording and writes it** as a Standard
    /// MIDI File at `path`; an empty path throws it away. The file's beats are
    /// counted from its start by `tempo`, a tempo map as JSON
    /// (`[{"beats", "tempo"}, ...]`), or by the transport's own tempo, or at
    /// 120 beats a minute. Every message is written `late` samples earlier
    /// than it came. `/done "/midi_recordStop" id` once the file is there.
    pub(in crate::osc::server) fn handle_midi_record_stop(
        &mut self,
        mut args: Args,
        from: ClientId,
    ) -> Answer {
        const CMD: &str = "/midi_recordStop";
        let id = args.int()?;
        let path = args.str()?.to_string();
        let tempo = args.opt_str()?.filter(|text| !text.is_empty());
        let tempo = tempo
            .map(|text| serde_json::from_str::<TempoMap>(text).map_err(|e| format!("tempo: {e}")))
            .transpose()?;
        let late = args.opt_long()?.unwrap_or(0).max(0) as u64;
        if path.is_empty() {
            self.drop_midi(i64::from(id))?;
            self.done_with(from, CMD, vec![OscType::Int(id)]);
            return Ok(());
        }
        let bytes = self.recorded_midi(i64::from(id), tempo, late, 0)?;
        self.submit_nrt(CMD, id, from, NrtJob::Store { path, bytes });
        Ok(())
    }
}

/// A binding as a reply carries it: instrument, target, addAction, gate, then
/// every selector that names a control, with the zone's timbre controller
/// number after its `timbre` pair's name as `timbreCc`.
fn binding_args(b: &MidiBinding, timbre_cc: Option<u8>) -> Vec<OscType> {
    let mut out = vec![
        OscType::String(b.instrument.clone()),
        OscType::Int(b.target),
        OscType::Int(b.action),
        OscType::Int(i32::from(b.gate)),
    ];
    let mut pair = |selector: String, name: &str| {
        out.push(OscType::String(selector));
        out.push(OscType::String(name.to_string()));
    };
    pair("note".into(), &b.freq_control);
    pair("vel".into(), &b.amp_control);
    pair("gate".into(), &b.gate_control);
    for (selector, name) in [
        ("bend", &b.bend_control),
        ("pressure", &b.pressure_control),
        ("poly", &b.poly_control),
        ("timbre", &b.timbre_control),
        ("lift", &b.lift_control),
    ] {
        if let Some(name) = name {
            pair(selector.into(), name);
        }
    }
    let mut cc: Vec<_> = b.cc.iter().collect();
    cc.sort_unstable();
    for (n, name) in cc {
        pair(format!("cc{n}"), name);
    }
    let mut programs: Vec<_> = b.programs.iter().collect();
    programs.sort_unstable();
    for (n, name) in programs {
        pair(format!("prog{n}"), name);
    }
    if let Some(n) = timbre_cc {
        out.push(OscType::String("timbreCc".into()));
        out.push(OscType::Int(i32::from(n)));
    }
    // Where the channel's messages go, and the node an instrument binding
    // made to read them there.
    if let Some(bus) = b.bus {
        out.push(OscType::String("bus".into()));
        out.push(OscType::Int(bus as i32));
    }
    if let Some(node) = b.node {
        out.push(OscType::String("node".into()));
        out.push(OscType::Int(node));
    }
    out
}
