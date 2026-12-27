//! Reusable MIDI file I/O for clausters clients (and, later, the server).
//!
//! Same contract as `clausters-ffi` and the server's embed ABI: **only flat
//! data crosses** -- integers and pointer+length arrays in, a malloc'd byte
//! buffer out (the same shape as `clausters_render`/`clausters_free_samples`),
//! never a library type. A per-language wrapper (Python `ctypes` now) sits on
//! top; check [`clausters_midi_abi_version`] first.
//!
//! Scope (client output): write a **Standard MIDI File** (`.mid`, SMF type
//! 0, via `midly`) -- the interop format every DAW reads -- and a **MIDI 2.0
//! Clip File** (SMF2CLIP, assembled from `midi2`'s typed UMP messages) that
//! carries note velocities at 16-bit resolution instead of SMF's 7 bits. With
//! the `live` feature, also a virtual MIDI **output port** (midir/ALSA) for
//! real-time playback, and -- for the client's responder layer -- a virtual MIDI
//! **input port** that other apps/devices route into, drained by polling (no
//! callback crosses the boundary, keeping the flat-data contract). (The planned
//! `midi2-clip` crate is a v0.1.0 stub -- `write_clip_file` is `todo!()` -- so
//! the clip container is built here.)

use clausters_core::wire::midi::{Message, data_len};
use midi2::channel_voice2::{NoteOff, NoteOn};
use midi2::prelude::*;
use midi2::ump_stream::{EndOfClip, StartOfClip};
use midi2::utility::{DeltaClockstamp, DeltaClockstampTpq};
use midly::live::LiveEvent;
use midly::{Format, Header, MetaMessage, Smf, Timing, Track, TrackEvent, TrackEventKind};

/// The C ABI version of this surface: a binding checks it first and refuses a
/// library of another. What each version changed is in `docs/ipc.md`.
pub const MIDI_ABI_VERSION: u32 = 7;

/// One timed MIDI event: an absolute `tick` (in the file's PPQ time base) and
/// up to three raw channel-voice bytes (`status`, `data1`, `data2`). The byte
/// count is derived from the status nibble, so two-byte messages (program
/// change, channel pressure) ignore the third byte.
#[derive(Clone, Copy)]
pub struct TimedMessage {
    pub tick: u32,
    pub bytes: [u8; 3],
}

/// A parsed channel-voice **note** event -- the subset a live note consumer
/// (the GUI host's note painting) reads off the wire with [`parse_note`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteEvent {
    On {
        channel: u8,
        pitch: u8,
        velocity: u8,
    },
    Off {
        channel: u8,
        pitch: u8,
    },
}

/// The note event carried by a raw MIDI message, if any: a note-on (a
/// zero-velocity note-on reads as a note-off, the wire convention) or a
/// note-off. Anything else -- other channel-voice types, system messages,
/// truncated data -- is `None`.
pub fn parse_note(bytes: &[u8]) -> Option<NoteEvent> {
    match Message::parse(bytes)?.played() {
        Message::NoteOn {
            channel,
            key,
            velocity,
        } => Some(NoteEvent::On {
            channel,
            pitch: key,
            velocity,
        }),
        Message::NoteOff { channel, key, .. } => Some(NoteEvent::Off {
            channel,
            pitch: key,
        }),
        _ => None,
    }
}

/// A tempo change in a file: from `tick` on, `micros` microseconds per quarter
/// note (the Set Tempo meta event's own unit).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TempoMark {
    pub tick: u32,
    pub micros: u32,
}

/// A meter change in a file: from `tick` on, `count` notes of value `unit`
/// (`4` for a quarter) to a bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MeterMark {
    pub tick: u32,
    pub count: u8,
    pub unit: u8,
}

impl MeterMark {
    /// The Time Signature event that says it, or `None` for a unit no power of
    /// two says. A metronome clicks on each note of the unit.
    fn event(self) -> Option<TrackEventKind<'static>> {
        self.unit.is_power_of_two().then(|| {
            let power = self.unit.trailing_zeros() as u8;
            let click = (96 / u32::from(self.unit)).max(1) as u8;
            TrackEventKind::Meta(MetaMessage::TimeSignature(self.count, power, click, 8))
        })
    }

    /// The meter a Time Signature event says at `tick`, or `None` for one that
    /// names no bar.
    fn of(tick: u32, count: u8, power: u8) -> Option<Self> {
        let unit = 1u8.checked_shl(u32::from(power))?;
        (count > 0).then_some(MeterMark { tick, count, unit })
    }
}

/// **What a file marks along its time** besides its tempo: its markers, each a
/// tick and its text, its meters, and the key signature it states first, as
/// its count of sharps, flats negative.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub markers: Vec<(u32, String)>,
    pub meters: Vec<MeterMark>,
    pub key: Option<i8>,
}

/// The Key Signature event of `fifths` sharps, flats negative.
fn key_event(fifths: i8) -> TrackEventKind<'static> {
    TrackEventKind::Meta(MetaMessage::KeySignature(fifths.clamp(-7, 7), false))
}

/// Builds a type-0 Standard MIDI File from `events` at `ppq` ticks per quarter
/// note. Events are sorted by tick (a stable sort keeps same-tick order, e.g. a
/// note-off before a re-triggered note-on); malformed status bytes are skipped.
pub fn write_smf(events: &[TimedMessage], ppq: u16) -> Vec<u8> {
    write_smf_with_tempo(events, ppq, &[], &Marks::default())
}

/// [`write_smf`], with the file's tempo, its key, its meters and its markers: a
/// Set Tempo event at each tempo mark, a Key Signature event at the start, a
/// Time Signature event at each meter and a Marker event at each marker, ahead
/// of the events at the same tick. With no tempo marks a reader assumes the
/// format's 120 quarter notes a minute.
pub fn write_smf_with_tempo(
    events: &[TimedMessage],
    ppq: u16,
    tempo: &[TempoMark],
    marks: &Marks,
) -> Vec<u8> {
    enum Item<'a> {
        Meta(TrackEventKind<'a>),
        Message(&'a TimedMessage),
    }
    let mut items: Vec<(u32, Item)> = tempo
        .iter()
        .map(|m| {
            let micros = m.micros.clamp(1, 0x00FF_FFFF);
            (m.tick, MetaMessage::Tempo(micros.into()))
        })
        .map(|(tick, meta)| (tick, Item::Meta(TrackEventKind::Meta(meta))))
        .chain((marks.key.iter()).map(|fifths| (0, Item::Meta(key_event(*fifths)))))
        .chain((marks.meters.iter()).filter_map(|m| Some((m.tick, Item::Meta(m.event()?)))))
        .chain(marks.markers.iter().map(|(tick, text)| {
            let marker = MetaMessage::Marker(text.as_bytes());
            (*tick, Item::Meta(TrackEventKind::Meta(marker)))
        }))
        .chain(events.iter().map(|e| (e.tick, Item::Message(e))))
        .collect();
    // Stable, so a tempo mark stays ahead of the events at its tick and the
    // events keep their order among themselves.
    items.sort_by_key(|(tick, _)| *tick);

    let mut track: Track = Vec::with_capacity(items.len() + 1);
    let mut last_tick = 0u32;
    for (tick, item) in &items {
        let ev = match item {
            Item::Meta(kind) => {
                track.push(TrackEvent {
                    delta: tick.saturating_sub(last_tick).into(),
                    kind: *kind,
                });
                last_tick = *tick;
                continue;
            }
            Item::Message(ev) => *ev,
        };
        let Some(n) = data_len(ev.bytes[0]) else {
            continue;
        };
        let Ok(LiveEvent::Midi { channel, message }) = LiveEvent::parse(&ev.bytes[..1 + n]) else {
            continue;
        };
        let delta = ev.tick.saturating_sub(last_tick);
        last_tick = ev.tick;
        track.push(TrackEvent {
            delta: delta.into(),
            kind: TrackEventKind::Midi { channel, message },
        });
    }
    track.push(TrackEvent {
        delta: 0.into(),
        kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
    });

    let smf = Smf {
        header: Header::new(Format::SingleTrack, Timing::Metrical(ppq.into())),
        tracks: vec![track],
    };
    let mut out = Vec::new();
    smf.write(&mut out)
        .expect("writing SMF to a Vec cannot fail");
    out
}

/// What a Standard MIDI File holds, as plain data: its resolution, every
/// channel-voice message at its absolute tick (all tracks merged, in order),
/// its tempo changes, and its markers, its meters and its key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadSmf {
    pub ppq: u16,
    pub events: Vec<(u32, Vec<u8>)>,
    pub tempo: Vec<TempoMark>,
    pub marks: Marks,
}

/// Reads a Standard MIDI File: the channel-voice messages of every track at
/// their absolute ticks, merged in tick order (a track's own order kept among
/// equal ticks), the Set Tempo, Time Signature and Marker events, and the first
/// Key Signature. System, SysEx and the other meta events are left out.
///
/// # Errors
/// A file that does not parse, or one timed in SMPTE frames rather than ticks
/// per quarter note -- a beat has no meaning in it.
pub fn read_smf(bytes: &[u8]) -> Result<ReadSmf, String> {
    let (ppq, tracks, tempo, marks) = smf_tracks(bytes)?;
    let mut events: Vec<(u32, usize, Vec<u8>)> = tracks
        .into_iter()
        .flat_map(|track| track.events)
        .enumerate()
        .map(|(order, (tick, bytes))| (tick, order, bytes))
        .collect();
    events.sort_by_key(|(tick, order, _)| (*tick, *order));
    Ok(ReadSmf {
        ppq,
        events: events
            .into_iter()
            .map(|(tick, _, bytes)| (tick, bytes))
            .collect(),
        tempo,
        marks,
    })
}

/// **One track of a Standard MIDI File**: its name, when a Track Name meta
/// event says one, and its channel-voice messages at their absolute ticks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SmfTrack {
    pub name: Option<String>,
    pub events: Vec<(u32, Vec<u8>)>,
}

/// **A Standard MIDI File read track by track**: each track that plays a
/// note, as a file of its own -- its messages, the whole file's tempo map
/// and its resolution -- with its name. What an import that gives each MIDI
/// track a track of its own reads; a file of one track (format 0) is one.
///
/// # Errors
/// As [`read_smf`].
pub fn read_smf_tracks(bytes: &[u8]) -> Result<Vec<(Option<String>, ReadSmf)>, String> {
    let (ppq, tracks, tempo, marks) = smf_tracks(bytes)?;
    Ok(tracks
        .into_iter()
        .filter(|track| {
            track.events.iter().any(|(_, bytes)| {
                matches!(bytes.as_slice(), [status, _, velocity] if status & 0xF0 == 0x90 && *velocity > 0)
            })
        })
        .map(|track| {
            (
                track.name,
                ReadSmf {
                    ppq,
                    events: track.events,
                    tempo: tempo.clone(),
                    marks: marks.clone(),
                },
            )
        })
        .collect())
}

/// A file read track by track: its resolution, its tracks, and what they
/// share, its tempo map and its marks.
type Tracks = (u16, Vec<SmfTrack>, Vec<TempoMark>, Marks);

/// A file's resolution, its tracks in order, its tempo map and its marks,
/// sorted by tick: what [`read_smf`] merges and [`read_smf_tracks`] keeps
/// apart.
fn smf_tracks(bytes: &[u8]) -> Result<Tracks, String> {
    let smf = Smf::parse(bytes).map_err(|e| format!("not a MIDI file: {e}"))?;
    let Timing::Metrical(ppq) = smf.header.timing else {
        return Err("a MIDI file timed in SMPTE frames has no beats to read".into());
    };
    let mut tracks = Vec::with_capacity(smf.tracks.len());
    let (mut tempo, mut marks) = (Vec::new(), Marks::default());
    let mut key_at = u32::MAX;
    for track in &smf.tracks {
        let mut tick = 0u32;
        let mut read = SmfTrack {
            name: None,
            events: Vec::new(),
        };
        for event in track {
            tick = tick.saturating_add(event.delta.as_int());
            match event.kind {
                TrackEventKind::Midi { channel, message } => {
                    let mut out = Vec::with_capacity(3);
                    if (LiveEvent::Midi { channel, message })
                        .write(&mut out)
                        .is_ok()
                    {
                        read.events.push((tick, out));
                    }
                }
                TrackEventKind::Meta(MetaMessage::Tempo(micros)) => tempo.push(TempoMark {
                    tick,
                    micros: micros.as_int(),
                }),
                TrackEventKind::Meta(MetaMessage::Marker(text)) => {
                    let text = String::from_utf8_lossy(text).trim().to_string();
                    marks.markers.push((tick, text));
                }
                TrackEventKind::Meta(MetaMessage::TimeSignature(count, power, ..)) => {
                    marks.meters.extend(MeterMark::of(tick, count, power));
                }
                TrackEventKind::Meta(MetaMessage::KeySignature(fifths, _))
                    if tick < key_at && fifths.abs() <= 7 =>
                {
                    (key_at, marks.key) = (tick, Some(fifths));
                }
                TrackEventKind::Meta(MetaMessage::TrackName(name)) if read.name.is_none() => {
                    let name = String::from_utf8_lossy(name).trim().to_string();
                    read.name = (!name.is_empty()).then_some(name);
                }
                _ => {}
            }
        }
        // a track's own order kept among equal ticks
        read.events.sort_by_key(|(tick, _)| *tick);
        tracks.push(read);
    }
    tempo.sort_by_key(|m| m.tick);
    marks.markers.sort_by_key(|(tick, _)| *tick);
    marks.meters.sort_by_key(|m| m.tick);
    Ok((ppq.as_int(), tracks, tempo, marks))
}

// ---- MIDI 2.0 Clip File (SMF2CLIP) ----
//
// The full-resolution format the plan wanted. The planned `midi2-clip` crate
// (v0.1.0) turned out to be a stub -- its `write_clip_file` is `todo!()` -- so
// the file is assembled here from `midi2`'s typed UMP messages (the message
// layer the plan pinned, which *is* functional): the 8-byte `SMF2CLIP` header,
// then a UMP stream of DCTPQ + Start of Clip + (Delta Clockstamp + Channel
// Voice 2) per event + End of Clip, words big-endian. MIDI 1.0 note velocities
// are widened to 16 bits, so a clip carries them at full resolution.

// The same widening the server applies to live MIDI 1.0 input.
use clausters_core::wire::midi::widen_7_to_16;

/// The two UMP words of a MIDI 2.0 Channel Voice note on/off from a MIDI 1.0
/// status byte and data. `None` for non-note status (the client's MIDI
/// destination only emits notes; other message types can be added here).
fn note_cv2_words(status: u8, d1: u8, d2: u8) -> Option<[u32; 2]> {
    let (on, channel, key, velocity) = match Message::parse(&[status, d1, d2])?.played() {
        Message::NoteOn {
            channel,
            key,
            velocity,
        } => (true, channel, key, velocity),
        Message::NoteOff {
            channel,
            key,
            velocity,
        } => (false, channel, key, velocity),
        _ => return None,
    };
    let (channel, note, velocity) = (u4::new(channel), u7::new(key), widen_7_to_16(velocity));
    if on {
        let mut m = NoteOn::<[u32; 2]>::new();
        m.set_channel(channel);
        m.set_note_number(note);
        m.set_velocity(velocity);
        Some([m.data()[0], m.data()[1]])
    } else {
        let mut m = NoteOff::<[u32; 2]>::new();
        m.set_channel(channel);
        m.set_note_number(note);
        m.set_velocity(velocity);
        Some([m.data()[0], m.data()[1]])
    }
}

/// Builds a MIDI 2.0 Clip File (SMF2CLIP) from `events` at `ppq` ticks per
/// quarter note. Note velocities are carried at 16-bit resolution; unsupported
/// status bytes are skipped.
pub fn write_clip(events: &[TimedMessage], ppq: u16) -> Vec<u8> {
    let mut events: Vec<TimedMessage> = events.to_vec();
    events.sort_by_key(|e| e.tick);

    let mut words: Vec<u32> = Vec::new();
    let mut dctpq = DeltaClockstampTpq::<[u32; 1]>::new();
    dctpq.set_time_data(ppq);
    words.push(dctpq.data()[0]);
    words.extend_from_slice(StartOfClip::<[u32; 4]>::new().data());

    let mut last = 0u32;
    for ev in &events {
        let Some(cv2) = note_cv2_words(ev.bytes[0], ev.bytes[1], ev.bytes[2]) else {
            continue;
        };
        let delta = ev.tick.saturating_sub(last);
        last = ev.tick;
        if delta > 0 {
            let mut dc = DeltaClockstamp::<[u32; 1]>::new();
            dc.set_time_data(u20::new(delta & 0x000F_FFFF));
            words.push(dc.data()[0]);
        }
        words.extend_from_slice(&cv2);
    }
    words.extend_from_slice(EndOfClip::<[u32; 4]>::new().data());

    let mut out = Vec::with_capacity(8 + words.len() * 4);
    out.extend_from_slice(b"SMF2CLIP");
    for w in words {
        out.extend_from_slice(&w.to_be_bytes());
    }
    out
}

/// **A MIDI 2.0 Clip File from UMP packets** at `ppq` ticks per quarter note:
/// each event an absolute tick and one packet's words (a Channel Voice 2
/// message is two, a Flex Data message four), written as they are between the
/// clip's DCTPQ, Start of Clip and End of Clip. The packets are whoever
/// built them's -- a sequence's notes, curves and tempo, say -- so every
/// message MIDI 2.0 has fits, not only the notes [`write_clip`] widens.
pub fn write_clip_ump(events: &[(u32, Vec<u32>)], ppq: u16) -> Vec<u8> {
    let mut events: Vec<&(u32, Vec<u32>)> = events.iter().collect();
    events.sort_by_key(|(tick, _)| *tick);
    let mut words: Vec<u32> = Vec::new();
    let mut dctpq = DeltaClockstampTpq::<[u32; 1]>::new();
    dctpq.set_time_data(ppq);
    words.push(dctpq.data()[0]);
    words.extend_from_slice(StartOfClip::<[u32; 4]>::new().data());
    let mut last = 0u32;
    for (tick, packet) in events {
        let delta = tick.saturating_sub(last);
        last = *tick;
        clockstamps(delta, |word| words.push(word));
        words.extend_from_slice(packet);
    }
    words.extend_from_slice(EndOfClip::<[u32; 4]>::new().data());
    let mut out = Vec::with_capacity(8 + words.len() * 4);
    out.extend_from_slice(b"SMF2CLIP");
    for w in words {
        out.extend_from_slice(&w.to_be_bytes());
    }
    out
}

/// `delta` ticks as the Delta Clockstamps that say them: one wider than a
/// clockstamp's 20 bits is several.
fn clockstamps(mut delta: u32, mut word: impl FnMut(u32)) {
    while delta > 0 {
        let step = delta.min(0x000F_FFFF);
        let mut dc = DeltaClockstamp::<[u32; 1]>::new();
        dc.set_time_data(u20::new(step));
        word(dc.data()[0]);
        delta -= step;
    }
}

/// How many words a UMP packet of message type `mt` holds.
fn ump_words(mt: u32) -> usize {
    match mt {
        0x0..=0x2 | 0x6 | 0x7 => 1,
        0x3 | 0x4 | 0x8..=0xA => 2,
        0xB | 0xC => 3,
        _ => 4,
    }
}

/// A MIDI 2.0 Clip File read back: its ticks per quarter note and its packets,
/// each at its absolute tick.
pub struct ReadClip {
    pub ppq: u16,
    pub events: Vec<(u32, Vec<u32>)>,
}

/// **Reads a MIDI 2.0 Clip File** ([`write_clip_ump`]'s, or any): the DCTPQ is
/// the ticks per quarter, each Delta Clockstamp moves the clock, and every
/// packet after the Start of Clip and before the End is an event at the tick
/// the clock stands on. The clip's own framing (the utility and stream
/// messages) is read and not kept.
///
/// # Errors
/// Bytes with no `SMF2CLIP` header, or a stream cut inside a packet.
pub fn read_clip(bytes: &[u8]) -> Result<ReadClip, String> {
    let mut ppq = 96;
    let mut events = Vec::new();
    for (tick, packet) in merge::clip_packets(bytes)? {
        match packet[0] >> 28 {
            0x0 if (packet[0] >> 20) & 0xF == 0x3 => ppq = (packet[0] & 0xFFFF) as u16,
            // The clip's framing: Start and End of Clip, and the clock's.
            0x0 | 0xF => {}
            _ => events.push((tick, packet)),
        }
    }
    Ok(ReadClip { ppq, events })
}

/// [`read_clip`] as the JSON its doors answer: `{"ppq", "events": [[tick,
/// [words]]]}`, or `{"error": ...}`.
pub fn read_clip_json(bytes: &[u8]) -> String {
    match read_clip(bytes) {
        Ok(read) => serde_json::json!({
            "ppq": read.ppq,
            "events": read.events.iter().map(|(t, w)| serde_json::json!([t, w])).collect::<Vec<_>>(),
        }),
        Err(error) => serde_json::json!({ "error": error }),
    }
    .to_string()
}

pub mod merge;
pub mod mpe;

// ---- C ABI ----

/// Returns [`MIDI_ABI_VERSION`]; call before anything else.
#[cfg_attr(feature = "cabi", unsafe(no_mangle))]
pub extern "C" fn clausters_midi_abi_version() -> u32 {
    MIDI_ABI_VERSION
}

/// Collects `n` `(tick, 3-byte message)` events from the C arrays, or `None`
/// on a null/zero input.
///
/// # Safety
/// `ticks` must be readable for `n` `u32`s and `msgs` for `3 * n` bytes.
unsafe fn collect_events(
    ticks: *const u32,
    msgs: *const u8,
    n: usize,
) -> Option<Vec<TimedMessage>> {
    if ticks.is_null() || msgs.is_null() || n == 0 {
        return None;
    }
    // SAFETY: caller guarantees the ranges.
    let ticks = unsafe { std::slice::from_raw_parts(ticks, n) };
    let msgs = unsafe { std::slice::from_raw_parts(msgs, 3 * n) };
    Some(
        (0..n)
            .map(|i| TimedMessage {
                tick: ticks[i],
                bytes: [msgs[3 * i], msgs[3 * i + 1], msgs[3 * i + 2]],
            })
            .collect(),
    )
}

/// Hands `bytes` to the caller as a malloc'd buffer (length in `out_len`),
/// reclaimed by [`clausters_midi_free`].
fn leak_bytes(bytes: Vec<u8>, out_len: *mut usize) -> *mut u8 {
    let boxed = bytes.into_boxed_slice();
    let len = boxed.len();
    // SAFETY: out_len is non-null per each caller's contract.
    unsafe { *out_len = len };
    Box::into_raw(boxed) as *mut u8
}

/// Writes a Standard MIDI File from `n` events and returns a malloc'd byte
/// buffer (its length in `out_len`), or null on a null/zero-size input. Free it
/// with [`clausters_midi_free`].
///
/// `ticks` points to `n` `u32` absolute ticks; `msgs` points to `3 * n` bytes
/// (status, data1, data2 per event). `ppq` is ticks per quarter note.
///
/// # Safety
/// `ticks` must be readable for `n` `u32`s, `msgs` for `3 * n` bytes, and
/// `out_len` must be a valid `*mut usize`.
#[cfg_attr(feature = "cabi", unsafe(no_mangle))]
pub unsafe extern "C" fn clausters_midi_write_smf(
    ticks: *const u32,
    msgs: *const u8,
    n: usize,
    ppq: u16,
    out_len: *mut usize,
) -> *mut u8 {
    if out_len.is_null() {
        return std::ptr::null_mut();
    }
    let Some(events) = (unsafe { collect_events(ticks, msgs, n) }) else {
        return std::ptr::null_mut();
    };
    leak_bytes(write_smf(&events, ppq), out_len)
}

/// Writes a MIDI 2.0 Clip File (SMF2CLIP) from `n` events. Same arguments,
/// return and freeing as [`clausters_midi_write_smf`]; carries note velocities
/// at 16-bit resolution.
///
/// # Safety
/// Same as [`clausters_midi_write_smf`].
#[cfg_attr(feature = "cabi", unsafe(no_mangle))]
pub unsafe extern "C" fn clausters_midi_write_clip(
    ticks: *const u32,
    msgs: *const u8,
    n: usize,
    ppq: u16,
    out_len: *mut usize,
) -> *mut u8 {
    if out_len.is_null() {
        return std::ptr::null_mut();
    }
    let Some(events) = (unsafe { collect_events(ticks, msgs, n) }) else {
        return std::ptr::null_mut();
    };
    leak_bytes(write_clip(&events, ppq), out_len)
}

/// Writes a MIDI 2.0 Clip File from `n` UMP packets ([`write_clip_ump`]):
/// packet `i` sits at tick `ticks[i]` and is `sizes[i]` words of `words`, in
/// order. Same return and freeing as [`clausters_midi_write_smf`].
///
/// # Safety
/// `ticks` and `sizes` readable for `n` values, `words` for the sum of
/// `sizes`, and `out_len` a valid `*mut usize`.
#[cfg_attr(feature = "cabi", unsafe(no_mangle))]
pub unsafe extern "C" fn clausters_midi_write_clip_ump(
    ticks: *const u32,
    sizes: *const u8,
    words: *const u32,
    n: usize,
    ppq: u16,
    out_len: *mut usize,
) -> *mut u8 {
    if out_len.is_null() {
        return std::ptr::null_mut();
    }
    let events = if n == 0 || ticks.is_null() || sizes.is_null() {
        Vec::new()
    } else {
        // SAFETY: caller guarantees the ranges.
        let (ticks, sizes) = unsafe {
            (
                std::slice::from_raw_parts(ticks, n),
                std::slice::from_raw_parts(sizes, n),
            )
        };
        let total: usize = sizes.iter().map(|&s| usize::from(s)).sum();
        if total > 0 && words.is_null() {
            return std::ptr::null_mut();
        }
        // SAFETY: caller guarantees `words` holds the sizes' sum.
        let words = if total == 0 {
            &[][..]
        } else {
            unsafe { std::slice::from_raw_parts(words, total) }
        };
        ump_events(ticks, sizes, words)
    };
    leak_bytes(write_clip_ump(&events, ppq), out_len)
}

/// Packets out of the flat `(ticks, sizes, words)` a door takes them in.
pub fn ump_events(ticks: &[u32], sizes: &[u8], words: &[u32]) -> Vec<(u32, Vec<u32>)> {
    let mut at = 0;
    ticks
        .iter()
        .zip(sizes)
        .map(|(&tick, &size)| {
            let end = (at + usize::from(size)).min(words.len());
            let packet = words[at..end].to_vec();
            at = end;
            (tick, packet)
        })
        .collect()
}

/// Reads a MIDI 2.0 Clip File ([`read_clip`]) and answers it as JSON in a
/// malloc'd buffer, freed with [`clausters_midi_free`]: `{"ppq", "events":
/// [[tick, [words]]]}`, or `{"error": ...}`.
///
/// # Safety
/// As [`clausters_midi_read_smf`].
#[cfg_attr(feature = "cabi", unsafe(no_mangle))]
pub unsafe extern "C" fn clausters_midi_read_clip(
    data: *const u8,
    len: usize,
    out_len: *mut usize,
) -> *mut u8 {
    if out_len.is_null() {
        return std::ptr::null_mut();
    }
    let bytes = if data.is_null() {
        &[][..]
    } else {
        // SAFETY: caller guarantees the range.
        unsafe { std::slice::from_raw_parts(data, len) }
    };
    leak_bytes(read_clip_json(bytes).into_bytes(), out_len)
}

/// [`clausters_midi_write_smf`] with the file's tempo and its marks: `tn`
/// tempo marks, each an absolute tick in `tempo_ticks` and microseconds per
/// quarter note in `tempo_micros` (either null with `tn == 0`), and the
/// marks as `marks_len` bytes of JSON, a marker as `[tick, "text"]`, a meter
/// as `[tick, count, unit]` and the key as `[0, sharps]`, flats negative (null
/// with `marks_len == 0` for none).
///
/// # Safety
/// As [`clausters_midi_write_smf`], `tempo_ticks`/`tempo_micros` readable
/// for `tn` `u32`s each, and `marks` for `marks_len` bytes.
#[cfg_attr(feature = "cabi", unsafe(no_mangle))]
pub unsafe extern "C" fn clausters_midi_write_smf_tempo(
    ticks: *const u32,
    msgs: *const u8,
    n: usize,
    ppq: u16,
    tempo_ticks: *const u32,
    tempo_micros: *const u32,
    tn: usize,
    marks: *const u8,
    marks_len: usize,
    out_len: *mut usize,
) -> *mut u8 {
    if out_len.is_null() {
        return std::ptr::null_mut();
    }
    let events = (unsafe { collect_events(ticks, msgs, n) }).unwrap_or_default();
    let tempo: Vec<TempoMark> = if tempo_ticks.is_null() || tempo_micros.is_null() || tn == 0 {
        Vec::new()
    } else {
        // SAFETY: caller guarantees the ranges.
        let (t, m) = unsafe {
            (
                std::slice::from_raw_parts(tempo_ticks, tn),
                std::slice::from_raw_parts(tempo_micros, tn),
            )
        };
        t.iter()
            .zip(m)
            .map(|(&tick, &micros)| TempoMark { tick, micros })
            .collect()
    };
    let marks = if marks.is_null() || marks_len == 0 {
        Marks::default()
    } else {
        // SAFETY: caller guarantees the range.
        marks_from_json(unsafe { std::slice::from_raw_parts(marks, marks_len) })
    };
    leak_bytes(write_smf_with_tempo(&events, ppq, &tempo, &marks), out_len)
}

/// **A file's marks as a writer takes them**, from the JSON its doors are
/// handed: a list of markers, `[tick, "text"]`, meters, `[tick, count, unit]`,
/// and the key, `[0, sharps]` with flats negative, an entry that is none left
/// out.
pub fn marks_from_json(json: &[u8]) -> Marks {
    let mut marks = Marks::default();
    let Ok(serde_json::Value::Array(entries)) = serde_json::from_slice(json) else {
        return marks;
    };
    for entry in &entries {
        let number = |i: usize| entry.get(i).and_then(serde_json::Value::as_u64);
        let Some(tick) = number(0).map(|t| t as u32) else {
            continue;
        };
        let small = |i: usize| number(i).and_then(|n| u8::try_from(n).ok());
        if let Some(text) = entry.get(1).and_then(serde_json::Value::as_str) {
            marks.markers.push((tick, text.to_string()));
        } else if let (Some(count @ 1..), Some(unit)) = (small(1), small(2)) {
            marks.meters.push(MeterMark { tick, count, unit });
        } else if let (Some(fifths), None) = (
            entry.get(1).and_then(serde_json::Value::as_i64),
            entry.get(2),
        ) {
            marks.key = i8::try_from(fifths).ok().filter(|n| n.abs() <= 7);
        }
    }
    marks
}

/// Reads a Standard MIDI File ([`read_smf`]) and answers it as JSON in a
/// malloc'd buffer (its length in `out_len`, freed with
/// [`clausters_midi_free`]): `{"ppq", "events": [[tick, [bytes]]], "tempo":
/// [[tick, micros]], "markers": [[tick, text]], "meters": [[tick, count,
/// unit]], "key": sharps}`, `key` negative for flats and null for a file that
/// states none, or `{"error": ...}`.
///
/// # Safety
/// `data` must be readable for `len` bytes and `out_len` a valid `*mut usize`.
#[cfg_attr(feature = "cabi", unsafe(no_mangle))]
pub unsafe extern "C" fn clausters_midi_read_smf(
    data: *const u8,
    len: usize,
    out_len: *mut usize,
) -> *mut u8 {
    if out_len.is_null() {
        return std::ptr::null_mut();
    }
    let bytes = if data.is_null() {
        &[][..]
    } else {
        // SAFETY: caller guarantees the range.
        unsafe { std::slice::from_raw_parts(data, len) }
    };
    leak_bytes(read_smf_json(bytes).into_bytes(), out_len)
}

/// [`read_smf`] as the JSON its doors answer.
pub fn read_smf_json(bytes: &[u8]) -> String {
    match read_smf(bytes) {
        Ok(read) => serde_json::json!({
            "ppq": read.ppq,
            "events": read.events.iter().map(|(t, b)| serde_json::json!([t, b])).collect::<Vec<_>>(),
            "tempo": read.tempo.iter().map(|m| [m.tick, m.micros]).collect::<Vec<_>>(),
            "markers": read.marks.markers,
            "meters": (read.marks.meters.iter())
                .map(|m| serde_json::json!([m.tick, m.count, m.unit]))
                .collect::<Vec<_>>(),
            "key": read.marks.key,
        }),
        Err(error) => serde_json::json!({ "error": error }),
    }
    .to_string()
}

/// Frees a buffer returned by [`clausters_midi_write_smf`].
///
/// # Safety
/// `ptr`/`len` must be exactly what a `clausters_midi_*` call returned, freed
/// once.
#[cfg_attr(feature = "cabi", unsafe(no_mangle))]
pub unsafe extern "C" fn clausters_midi_free(ptr: *mut u8, len: usize) {
    if ptr.is_null() {
        return;
    }
    // SAFETY: reconstitute the same boxed slice we leaked, then drop it.
    let slice = unsafe { std::slice::from_raw_parts_mut(ptr, len) };
    drop(unsafe { Box::from_raw(slice as *mut [u8]) });
}

// ---- Live MIDI output (feature `live`, ALSA seq on Linux via midir) ----
//
// The client sub-part 2 surface: a virtual MIDI output port other apps/devices
// subscribe to. An opaque handle (the same pattern as the embed ABI's
// `clausters_open`) crosses the boundary; raw channel-voice bytes go out.
// Public: an in-process Rust consumer (the GUI host) uses `live::Input`
// directly through its safe methods, beside the C ABI.
#[cfg(all(feature = "live", unix))]
pub mod live {
    use midir::os::unix::VirtualOutput;
    use midir::{MidiOutput, MidiOutputConnection};

    /// Opaque live output handle.
    pub struct Output {
        conn: MidiOutputConnection,
    }

    /// Opens a virtual MIDI output port named `name` (UTF-8, `name_len` bytes).
    /// Returns an opaque handle or null on failure. Close with
    /// [`clausters_midi_output_close`].
    ///
    /// # Safety
    /// `name` must be readable for `name_len` bytes.
    #[cfg_attr(feature = "cabi", unsafe(no_mangle))]
    pub unsafe extern "C" fn clausters_midi_output_open(
        name: *const u8,
        name_len: usize,
    ) -> *mut Output {
        if name.is_null() {
            return std::ptr::null_mut();
        }
        // SAFETY: caller guarantees the range.
        let bytes = unsafe { std::slice::from_raw_parts(name, name_len) };
        let Ok(name) = std::str::from_utf8(bytes) else {
            return std::ptr::null_mut();
        };
        let Ok(out) = MidiOutput::new("clausters") else {
            return std::ptr::null_mut();
        };
        match out.create_virtual(name) {
            Ok(conn) => Box::into_raw(Box::new(Output { conn })),
            Err(_) => std::ptr::null_mut(),
        }
    }

    /// Sends `len` raw MIDI bytes out the port now. Returns 0 on success, <0 on
    /// a null handle/buffer or a send error.
    ///
    /// # Safety
    /// `handle` must come from [`clausters_midi_output_open`] (not yet closed);
    /// `bytes` must be readable for `len`.
    #[cfg_attr(feature = "cabi", unsafe(no_mangle))]
    pub unsafe extern "C" fn clausters_midi_output_send(
        handle: *mut Output,
        bytes: *const u8,
        len: usize,
    ) -> i32 {
        if handle.is_null() || bytes.is_null() || len == 0 {
            return -1;
        }
        // SAFETY: per the contract.
        let out = unsafe { &mut *handle };
        let msg = unsafe { std::slice::from_raw_parts(bytes, len) };
        match out.conn.send(msg) {
            Ok(()) => 0,
            Err(_) => -2,
        }
    }

    /// Closes a port opened with [`clausters_midi_output_open`].
    ///
    /// # Safety
    /// `handle` must come from [`clausters_midi_output_open`], closed once.
    #[cfg_attr(feature = "cabi", unsafe(no_mangle))]
    pub unsafe extern "C" fn clausters_midi_output_close(handle: *mut Output) {
        if handle.is_null() {
            return;
        }
        // SAFETY: reconstitute and drop the box we leaked.
        drop(unsafe { Box::from_raw(handle) });
    }

    use midir::os::unix::VirtualInput;
    use midir::{MidiInput, MidiInputConnection};
    use std::sync::mpsc::{Receiver, channel};
    use std::time::{SystemTime, UNIX_EPOCH};

    /// **One message a port took**, as raw bytes, and the Unix second it came
    /// at.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Arrived {
        pub at: f64,
        pub bytes: Vec<u8>,
    }

    /// Opaque live input handle. `midir` runs the input callback on its own
    /// thread; it pushes each raw message into an `mpsc` channel the caller
    /// drains by polling -- so no callback ever crosses the C boundary (the
    /// flat-data contract) and the host language keeps control of its threads.
    /// Dropping the handle closes the virtual port and stops the input thread.
    pub struct Input {
        events: Receiver<Arrived>,
        _conn: MidiInputConnection<()>,
    }

    impl Input {
        /// Opens a virtual MIDI input port named `name` -- the safe Rust face
        /// of [`clausters_midi_input_open`], for in-process consumers (the GUI
        /// host's live note painting). `woken` is called on the port's thread
        /// after each message is queued, for a consumer that sleeps meanwhile.
        /// Dropping the handle closes the port.
        pub fn open(name: &str, woken: impl Fn() + Send + 'static) -> Option<Input> {
            let input = MidiInput::new("clausters").ok()?;
            let (tx, events) = channel();
            let conn = input
                .create_virtual(
                    name,
                    move |_timestamp, msg, _| {
                        // Forward every raw message verbatim; the consumer
                        // decodes/filters.
                        let at = (SystemTime::now().duration_since(UNIX_EPOCH))
                            .map_or(0.0, |since| since.as_secs_f64());
                        let bytes = msg.to_vec();
                        let _ = tx.send(Arrived { at, bytes });
                        woken();
                    },
                    (),
                )
                .ok()?;
            Some(Input {
                events,
                _conn: conn,
            })
        }

        /// The next pending message, if any (non-blocking; drain in a loop
        /// until `None`).
        pub fn poll(&self) -> Option<Arrived> {
            self.events.try_recv().ok()
        }
    }

    /// Opens a virtual MIDI input port named `name` (UTF-8, `name_len` bytes)
    /// that other apps/devices route into. Returns an opaque handle or null on
    /// failure. Drain it with [`clausters_midi_input_poll`]; close with
    /// [`clausters_midi_input_close`].
    ///
    /// # Safety
    /// `name` must be readable for `name_len` bytes.
    #[cfg_attr(feature = "cabi", unsafe(no_mangle))]
    pub unsafe extern "C" fn clausters_midi_input_open(
        name: *const u8,
        name_len: usize,
    ) -> *mut Input {
        if name.is_null() {
            return std::ptr::null_mut();
        }
        // SAFETY: caller guarantees the range.
        let bytes = unsafe { std::slice::from_raw_parts(name, name_len) };
        let Ok(name) = std::str::from_utf8(bytes) else {
            return std::ptr::null_mut();
        };
        match Input::open(name, || {}) {
            Some(input) => Box::into_raw(Box::new(input)),
            None => std::ptr::null_mut(),
        }
    }

    /// Dequeues the next pending input message into `out` (capacity `cap`
    /// bytes), writing its byte length to `out_len`. Returns 1 when a message
    /// was written, 0 when the queue is empty, or <0 on a null argument or a
    /// message longer than `cap`. Poll in a loop until it returns 0.
    ///
    /// # Safety
    /// `handle` must come from [`clausters_midi_input_open`] (not yet closed);
    /// `out` must be writable for `cap` bytes and `out_len` a valid
    /// `*mut usize`.
    #[cfg_attr(feature = "cabi", unsafe(no_mangle))]
    pub unsafe extern "C" fn clausters_midi_input_poll(
        handle: *mut Input,
        out: *mut u8,
        cap: usize,
        out_len: *mut usize,
    ) -> i32 {
        if handle.is_null() || out.is_null() || out_len.is_null() {
            return -1;
        }
        // SAFETY: per the contract.
        let input = unsafe { &*handle };
        let Ok(Arrived { bytes: msg, .. }) = input.events.try_recv() else {
            return 0;
        };
        if msg.len() > cap {
            return -2;
        }
        // SAFETY: msg.len() <= cap, out writable for cap bytes.
        unsafe {
            std::ptr::copy_nonoverlapping(msg.as_ptr(), out, msg.len());
            *out_len = msg.len();
        }
        1
    }

    /// Closes a port opened with [`clausters_midi_input_open`].
    ///
    /// # Safety
    /// `handle` must come from [`clausters_midi_input_open`], closed once.
    #[cfg_attr(feature = "cabi", unsafe(no_mangle))]
    pub unsafe extern "C" fn clausters_midi_input_close(handle: *mut Input) {
        if handle.is_null() {
            return;
        }
        // SAFETY: reconstitute and drop the box we leaked.
        drop(unsafe { Box::from_raw(handle) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note_on(tick: u32, channel: u8, key: u8, vel: u8) -> TimedMessage {
        TimedMessage {
            tick,
            bytes: [0x90 | channel, key, vel],
        }
    }
    fn note_off(tick: u32, channel: u8, key: u8) -> TimedMessage {
        TimedMessage {
            tick,
            bytes: [0x80 | channel, key, 0],
        }
    }

    /// A format 1 file: a conductor track with the tempo, then two named
    /// tracks of notes and one of a controller alone.
    fn three_tracks() -> Vec<u8> {
        use midly::num::{u4, u7, u15, u24, u28};
        let event = |delta: u32, kind| TrackEvent {
            delta: u28::new(delta),
            kind,
        };
        let note = |channel: u8, key: u8, vel: u8| TrackEventKind::Midi {
            channel: u4::new(channel),
            message: midly::MidiMessage::NoteOn {
                key: u7::new(key),
                vel: u7::new(vel),
            },
        };
        let end = || event(0, TrackEventKind::Meta(MetaMessage::EndOfTrack));
        let conductor = vec![
            event(
                0,
                TrackEventKind::Meta(MetaMessage::Tempo(u24::new(500_000))),
            ),
            end(),
        ];
        let lead = vec![
            event(0, TrackEventKind::Meta(MetaMessage::TrackName(b"Lead"))),
            event(0, note(0, 72, 100)),
            event(480, note(0, 72, 0)),
            end(),
        ];
        let bass = vec![
            event(0, TrackEventKind::Meta(MetaMessage::TrackName(b"Bass"))),
            event(960, note(1, 40, 90)),
            event(480, note(1, 40, 0)),
            end(),
        ];
        let sweep = vec![
            event(
                0,
                TrackEventKind::Midi {
                    channel: u4::new(2),
                    message: midly::MidiMessage::Controller {
                        controller: u7::new(1),
                        value: u7::new(64),
                    },
                },
            ),
            end(),
        ];
        let smf = Smf {
            header: Header::new(Format::Parallel, Timing::Metrical(u15::new(480))),
            tracks: vec![conductor, lead, bass, sweep],
        };
        let mut out = Vec::new();
        smf.write_std(&mut out).unwrap();
        out
    }

    /// **Track by track**: each track that plays a note, named, with the
    /// whole file's tempo; a track of no note is left out; and merged, the
    /// same messages as the reader of the whole file.
    #[test]
    fn a_file_is_read_track_by_track() {
        let bytes = three_tracks();
        let tracks = read_smf_tracks(&bytes).unwrap();
        let names: Vec<_> = tracks.iter().map(|(n, _)| n.as_deref()).collect();
        assert_eq!(names, [Some("Lead"), Some("Bass")]);
        let (_, bass) = &tracks[1];
        assert_eq!(bass.ppq, 480);
        assert_eq!(
            bass.events,
            [(960, vec![0x91, 40, 90]), (1440, vec![0x91, 40, 0])]
        );
        assert_eq!(
            bass.tempo,
            [TempoMark {
                tick: 0,
                micros: 500_000
            }]
        );
        let whole = read_smf(&bytes).unwrap();
        assert_eq!(whole.events.len(), 5);
        assert_eq!(whole.events[0], (0, vec![0x90, 72, 100]));
        assert_eq!(whole.events[1], (0, vec![0xB2, 1, 64]));
    }

    #[test]
    fn parse_note_reads_ons_offs_and_ignores_the_rest() {
        assert_eq!(
            parse_note(&[0x91, 60, 100]),
            Some(NoteEvent::On {
                channel: 1,
                pitch: 60,
                velocity: 100
            })
        );
        assert_eq!(
            parse_note(&[0x80, 60, 64]),
            Some(NoteEvent::Off {
                channel: 0,
                pitch: 60
            })
        );
        // A zero-velocity note-on is a note-off (the wire convention).
        assert_eq!(
            parse_note(&[0x95, 72, 0]),
            Some(NoteEvent::Off {
                channel: 5,
                pitch: 72
            })
        );
        // Other channel-voice types, system messages, truncated data: none.
        assert_eq!(parse_note(&[0xB0, 1, 64]), None); // control change
        assert_eq!(parse_note(&[0xF8]), None); // clock
        assert_eq!(parse_note(&[0x90, 60]), None); // truncated
    }

    /// **A data byte is its seven bits**, the velocity as the key: a
    /// note-on whose velocity byte is 0x80 carries a velocity of 0, which is
    /// a note-off, as every other reader of a message has it.
    #[test]
    fn a_velocity_byte_is_read_as_its_seven_bits() {
        assert_eq!(note_cv2_words(0x90, 60, 0x80), note_cv2_words(0x80, 60, 0));
        assert_eq!(
            note_cv2_words(0x90, 0xBC, 100),
            note_cv2_words(0x90, 60, 100)
        );
    }

    /// **A clip of UMP packets reads back as it was written**: a packet of
    /// two words and one of four, each at its tick, a delta wider than a
    /// clockstamp's 20 bits included, and the clip's framing not kept.
    #[test]
    fn a_ump_clip_round_trips() {
        let events = vec![
            (0, vec![0x4090_3C00, 0xC000_0000]),
            (0x0012_3456, vec![0xD010_0003, 0x0003_D090, 0, 0]),
            (0x0012_3460, vec![0x4080_3C00, 0x0000_0000]),
        ];
        let bytes = write_clip_ump(&events, 480);
        let read = read_clip(&bytes).unwrap();
        assert_eq!(read.ppq, 480);
        assert_eq!(read.events, events);
        assert!(read_clip(b"MThd").is_err());
        assert!(read_clip_json(&bytes).contains("\"ppq\":480"));
    }

    /// Write a couple of notes, read the file back, and check the timing and
    /// the messages survive the round trip.
    #[test]
    fn smf_round_trips() {
        let events = [
            note_on(0, 0, 60, 100),
            note_off(96, 0, 60),
            note_on(96, 0, 67, 80),
            note_off(192, 0, 67),
        ];
        let bytes = write_smf(&events, 96);
        let smf = Smf::parse(&bytes).expect("valid SMF");
        assert_eq!(smf.header.timing, Timing::Metrical(96.into()));
        assert_eq!(smf.tracks.len(), 1);

        // Reconstruct (absolute tick, kind) and compare against what we wrote.
        let mut abs = 0u32;
        let mut notes = Vec::new();
        for ev in &smf.tracks[0] {
            abs += u32::from(ev.delta);
            if let TrackEventKind::Midi { message, .. } = ev.kind {
                notes.push((abs, message));
            }
        }
        assert_eq!(notes.len(), 4);
        assert_eq!(notes[0].0, 0); // first note-on at tick 0
        assert_eq!(notes[1].0, 96); // note-off
        assert_eq!(notes[2].0, 96); // re-trigger same tick
        assert_eq!(notes[3].0, 192);
        assert!(matches!(
            notes[0].1,
            midly::MidiMessage::NoteOn { key, vel } if key == 60 && vel == 100
        ));
    }

    /// Two-byte messages (program change) ignore the third byte and still
    /// serialize.
    #[test]
    fn two_byte_message_is_accepted() {
        let events = [TimedMessage {
            tick: 0,
            bytes: [0xC0, 5, 0],
        }];
        let bytes = write_smf(&events, 480);
        let smf = Smf::parse(&bytes).expect("valid SMF");
        let prog = smf.tracks[0].iter().find_map(|ev| match ev.kind {
            TrackEventKind::Midi {
                message: midly::MidiMessage::ProgramChange { program },
                ..
            } => Some(program),
            _ => None,
        });
        assert_eq!(prog.map(u8::from), Some(5));
    }

    /// Walk a SMF2CLIP UMP stream by message-type size, accumulating Delta
    /// Clockstamps, and return `(abs_tick, note, velocity16)` per note-on.
    fn clip_note_ons(bytes: &[u8]) -> Vec<(u32, u32, u32)> {
        assert_eq!(&bytes[..8], b"SMF2CLIP");
        let words: Vec<u32> = bytes[8..]
            .chunks(4)
            .map(|c| u32::from_be_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        let mut ons = Vec::new();
        let mut tick = 0u32;
        let mut i = 0;
        while i < words.len() {
            let w = words[i];
            let mt = (w >> 28) & 0xF;
            let size = match mt {
                0x0 => 1, // utility
                0x4 => 2, // channel voice 2
                0xF => 4, // ump stream (start/end of clip)
                _ => 1,
            };
            if mt == 0x0 && (w >> 20) & 0xF == 0x4 {
                tick += w & 0x000F_FFFF; // delta clockstamp
            } else if mt == 0x4 && (w >> 20) & 0xF == 0x9 {
                let note = (w >> 8) & 0x7F;
                let velocity = (words[i + 1] >> 16) & 0xFFFF;
                ons.push((tick, note, velocity));
            }
            i += size;
        }
        ons
    }

    #[test]
    fn clip_round_trips_with_16bit_velocity() {
        let events = [
            note_on(0, 0, 60, 100),
            note_off(96, 0, 60),
            note_on(96, 0, 67, 80),
            note_off(192, 0, 67),
        ];
        let bytes = write_clip(&events, 96);
        let ons = clip_note_ons(&bytes);
        assert_eq!(ons.len(), 2);
        assert_eq!(ons[0], (0, 60, widen_7_to_16(100) as u32));
        assert_eq!(ons[1], (96, 67, widen_7_to_16(80) as u32));
        // Velocity really is widened past 7 bits (not just `vel << 9`).
        assert!(widen_7_to_16(100) > (100u16 << 8));
    }

    /// The C ABI path produces the same bytes and frees cleanly.
    #[test]
    fn c_abi_matches_and_frees() {
        let events = [note_on(0, 0, 60, 100), note_off(48, 0, 60)];
        let direct = write_smf(&events, 96);

        let ticks: Vec<u32> = events.iter().map(|e| e.tick).collect();
        let msgs: Vec<u8> = events.iter().flat_map(|e| e.bytes).collect();
        let mut len = 0usize;
        let ptr = unsafe {
            clausters_midi_write_smf(ticks.as_ptr(), msgs.as_ptr(), events.len(), 96, &mut len)
        };
        assert!(!ptr.is_null());
        let via_abi = unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec();
        unsafe { clausters_midi_free(ptr, len) };
        assert_eq!(direct, via_abi);
    }

    /// **A file's markers are its Marker events, its meters its Time
    /// Signatures and its key its first Key Signature**: written at their
    /// ticks, read back as they were, and a
    /// merge that changes them puts the new ones in the first track and every
    /// old one away, the notes as they were.
    #[test]
    fn markers_are_written_read_and_merged() {
        let events = [note_on(0, 0, 60, 100), note_off(96, 0, 60)];
        let markers = vec![(0, "intro".to_string()), (48, "verse".to_string())];
        let marks = |markers: &[(u32, String)], meters: &[(u32, u8, u8)]| Marks {
            markers: markers.to_vec(),
            meters: (meters.iter())
                .map(|&(tick, count, unit)| MeterMark { tick, count, unit })
                .collect(),
            key: None,
        };
        let mut marked = marks(&markers, &[(0, 3, 4), (288, 7, 8)]);
        marked.key = Some(-3);
        let file = write_smf_with_tempo(&events, 96, &[], &marked);
        let read = read_smf(&file).unwrap();
        assert_eq!(read.marks, marked);
        let json: serde_json::Value = serde_json::from_str(&read_smf_json(&file)).unwrap();
        assert_eq!(
            json["markers"],
            serde_json::json!([[0, "intro"], [48, "verse"]])
        );
        assert_eq!(json["meters"], serde_json::json!([[0, 3, 4], [288, 7, 8]]));
        assert_eq!(json["key"], -3);
        let mut after = marks(&[(24, "chorus".to_string())], &[(0, 2, 2)]);
        after.key = Some(2);
        fn played<'a>(read: &'a ReadSmf, marks: &'a Marks) -> merge::Played<'a> {
            merge::Played {
                events: &read.events,
                tempo: &read.tempo,
                marks,
            }
        }
        let merged = merge::merge_smf(&file, played(&read, &marked), played(&read, &after));
        let again = read_smf(&merged.unwrap()).unwrap();
        assert_eq!(again.marks, after);
        assert_eq!(again.events, read.events);
        assert_eq!(
            marks_from_json(br#"[[3, "a"], ["x"], [0, 3, 4], [4, "b"]]"#),
            marks(&[(3, "a".into()), (4, "b".into())], &[(0, 3, 4)])
        );
        assert_eq!(marks_from_json(b"[[0, -2]]").key, Some(-2));
    }

    /// A file written with a tempo reads back as it was written: the messages
    /// at their ticks and the tempo marks, ahead of the notes at their tick.
    #[test]
    fn a_written_file_reads_back_with_its_tempo() {
        let events = [
            note_on(0, 1, 60, 100),
            TimedMessage {
                tick: 48,
                bytes: [0xB1, 7, 99],
            },
            note_off(96, 1, 60),
        ];
        let tempo = [
            TempoMark {
                tick: 0,
                micros: 500_000,
            },
            TempoMark {
                tick: 96,
                micros: 250_000,
            },
        ];
        let read = read_smf(&write_smf_with_tempo(
            &events,
            96,
            &tempo,
            &Marks::default(),
        ))
        .unwrap();
        assert_eq!(read.ppq, 96);
        assert_eq!(read.tempo, tempo);
        assert_eq!(
            read.events,
            vec![
                (0, vec![0x91, 60, 100]),
                (48, vec![0xB1, 7, 99]),
                (96, vec![0x81, 60, 0]),
            ]
        );
        let json: serde_json::Value =
            serde_json::from_str(&read_smf_json(&write_smf(&events, 96))).unwrap();
        assert_eq!(json["events"][1], serde_json::json!([48, [0xB1, 7, 99]]));
        assert!(read_smf(b"not a file").is_err());
    }
}
