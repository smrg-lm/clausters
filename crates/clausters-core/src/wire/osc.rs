//! OSC timetag math and bundle assembly.
//!
//! The client side of timing: turn a wall-clock instant into an NTP timetag,
//! wrap messages in a timestamped bundle, and convert an instant to the
//! server's sample counter given an anchor (the `/clock_query` reply or the shm
//! data-plane sample clock). Unlike the rest of the crate this allocates and
//! depends on `rosc`, so it is for the network/client side, not the audio
//! thread.

pub use rosc::{OscBundle, OscMessage, OscPacket, OscTime, OscType};

pub mod score;

/// Default ceiling for one OSC frame on the stream transports (TCP and
/// WebSocket), in bytes -- shared by the audio server and the GUI host so both
/// ends of the wire agree. With length-prefixed framing the ceiling is a DoS
/// guard -- an untrusted prefix must not drive an allocation -- not a protocol
/// limit, so it is boot-time configuration (`--max-frame`), sized generously
/// for the target deployments (loopback and controlled networks): whole
/// SynthDef/GuiDef payloads and megabyte buffer chunks fit in one frame. UDP
/// keeps the ~64 KB datagram cap the OS imposes.
pub const DEFAULT_MAX_FRAME: usize = 16 * 1024 * 1024;

/// Default ceiling on the bus indices one `/bus_stream` subscription may list
/// -- shared by the audio server and the GUI host so both ends of the wire
/// agree, the same reason [`DEFAULT_MAX_FRAME`] lives here.
///
/// It is boot-time configuration (`--max-stream-buses`, `[server]
/// max_stream_buses`, and the in-page engine's own setter) rather than a
/// protocol limit, and it is sized like the rest of the server's pools: a
/// subscription is one client's whole live picture, and a page of many
/// canvases asks for a bus per meter, so the ceiling scales with a document
/// and not with a widget. The **effective** limit is this clamped by what the
/// asking client's carrier can deliver in one packet -- a snapshot is not split
/// across replies -- and a client reads that number back from
/// `/server_query.reply` instead of assuming either.
pub const DEFAULT_MAX_STREAM_BUSES: usize = 4096;

/// Seconds between the NTP epoch (1900-01-01) and the Unix epoch (1970-01-01).
const NTP_UNIX_OFFSET: f64 = 2_208_988_800.0;

/// Seconds in one NTP era: the 32-bit seconds field wraps every 2^32 s, about
/// 136 years. Era 0 began in 1900 and ends on 2036-02-07 06:28:16 UTC.
const NTP_ERA_SECS: f64 = 4_294_967_296.0;

/// The "now / as soon as possible" timetag (`{0, 1}`), which scsynth and
/// Clausters treat as immediate. [`is_immediate`] is the test every reader
/// applies, and it takes `{0, 0}` as well.
pub const IMMEDIATE: OscTime = OscTime {
    seconds: 0,
    fractional: 1,
};

/// Packs a raw NTP-scale seconds value (whatever its epoch -- Unix + offset for
/// a wire timetag, seconds-from-start for an NRT score) into an [`OscTime`].
/// The fractional part **rounds** to the nearest 1/2^32 -- the one packing rule
/// every client shares, so identical instants produce identical timetag bits.
///
/// Seconds of 2^32 or more are taken **modulo 2^32**: a timetag names an
/// instant within its era and carries no era, so an instant past 2036-02-07
/// 06:28:16 UTC starts again from 0, as RFC 4330 has it, rather than sticking
/// at the largest value; [`ntp_to_unix`] reads the era back. Below that
/// nothing changes: a negative time (before 1900, or before a score's start)
/// still packs to seconds 0, and a time that is not finite saturates as it
/// always has.
pub fn pack_timetag(ntp_secs: f64) -> OscTime {
    let seconds = ntp_secs.floor();
    let fractional = ((ntp_secs - seconds) * 4_294_967_296.0).round(); // * 2^32
    let in_era = if seconds.is_finite() && seconds >= NTP_ERA_SECS {
        seconds % NTP_ERA_SECS
    } else {
        seconds
    };
    OscTime {
        seconds: in_era as u32,
        fractional: fractional.min(4_294_967_295.0) as u32,
    }
}

/// **Whether a timetag means "now"** rather than an instant: the OSC 1.0
/// immediate tag `{0, 1}`, and `{0, 0}`, which NTP reserves for a time that
/// is not known and which packing `0.0` gives. The one rule every reader of a
/// timetag applies -- a live server, a client's responders, an OSC score --
/// before it reads one as an instant.
///
/// The cost is the first 2^-32 s of NTP era 1 (2036-02-07 06:28:16 UTC),
/// whose tags are these two; no wall clock ever lands on it on purpose.
pub fn is_immediate(t: OscTime) -> bool {
    t.seconds == 0 && t.fractional <= 1
}

/// A timetag as Unix seconds ([`ntp_to_unix`]), or `None` for one that means
/// "now" ([`is_immediate`]).
pub fn timetag_unix(t: OscTime) -> Option<f64> {
    if is_immediate(t) {
        None
    } else {
        Some(ntp_to_unix(t))
    }
}

/// The 64 raw big-endian timetag bits of an [`OscTime`] (`seconds << 32 |
/// fractional`) -- the flat form that crosses the C ABI.
pub fn timetag_bits(t: OscTime) -> u64 {
    ((t.seconds as u64) << 32) | t.fractional as u64
}

/// A Unix timestamp (seconds since 1970, fractional allowed) -> NTP [`OscTime`].
pub fn unix_to_ntp(unix_secs: f64) -> OscTime {
    pack_timetag(unix_secs + NTP_UNIX_OFFSET)
}

/// NTP [`OscTime`] -> Unix timestamp (seconds since 1970).
///
/// **The era is read from the seconds' top bit**, as RFC 4330 (section 3)
/// says: set, the instant is in era 0 (1968-01-20 03:14:08 to 2036-02-07
/// 06:28:16 UTC); clear, it is in era 1 (2036 to 2104-02-26 09:42:24 UTC).
/// The wire carries no era, and this window reads every timetag of those 136
/// years right with no local clock to compare against, which a page's engine
/// and an offline render do not have.
///
/// The epoch comes off the whole seconds first, which is exact (both are
/// integers below 2^53), so the one rounding is the fraction's: the result is
/// the `f64` nearest the instant the timetag names.
pub fn ntp_to_unix(t: OscTime) -> f64 {
    let era = if t.seconds & 0x8000_0000 == 0 {
        NTP_ERA_SECS
    } else {
        0.0
    };
    (t.seconds as f64 + era - NTP_UNIX_OFFSET) + t.fractional as f64 / 4_294_967_296.0
}

/// The server's sample counter at Unix instant `unix_secs`, given an anchor
/// (`anchor_sample` was the counter at `anchor_unix`) and the sample rate.
/// This is the conversion a client uses to schedule by absolute sample with
/// `/sched_at`, removing wall-clock/crystal drift once the anchor is modelled.
pub fn unix_to_sample(
    unix_secs: f64,
    anchor_unix: f64,
    anchor_sample: i64,
    sample_rate: f64,
) -> i64 {
    anchor_sample + ((unix_secs - anchor_unix) * sample_rate).round() as i64
}

/// Wraps messages in a bundle stamped at `time`.
pub fn bundle(time: OscTime, messages: Vec<OscMessage>) -> OscBundle {
    OscBundle {
        timetag: time,
        content: messages.into_iter().map(OscPacket::Message).collect(),
    }
}

/// Encodes a packet to bytes (the single door, mirroring the server's use of
/// `rosc`).
pub fn encode(packet: &OscPacket) -> Result<Vec<u8>, rosc::OscError> {
    rosc::encoder::encode(packet)
}

/// Decodes one OSC packet through rosc -- the single **decode** entry point every
/// transport funnels through, on the server and on every client alike (UDP
/// datagrams, the IPC ring, WebSocket frames, the GUI host's fronts), so
/// decoding and any future hardening live in one place. A thin wrapper over
/// `rosc::decoder::decode_udp`; the error is stringified so callers need not
/// depend on `rosc`'s error type.
pub fn decode_packet(bytes: &[u8]) -> Result<OscPacket, String> {
    let (_, packet) = rosc::decoder::decode_udp(bytes).map_err(|e| e.to_string())?;
    Ok(packet)
}

/// **Every message of a packet, in order, with the time of the bundle that
/// held it**: bundles are flattened recursively, a stamped bundle's time is
/// Unix seconds ([`ntp_to_unix`]), and the immediate tag and a bare message
/// carry `None`; a nested bundle's messages carry the innermost time. What a
/// client's responders are handed, so a handler sees one `time` in both.
pub fn timed_messages(bytes: &[u8]) -> Result<Vec<(OscMessage, Option<f64>)>, String> {
    fn walk(packet: OscPacket, time: Option<f64>, out: &mut Vec<(OscMessage, Option<f64>)>) {
        match packet {
            OscPacket::Message(m) => out.push((m, time)),
            OscPacket::Bundle(b) => {
                // The immediate timetag is "now", not an instant.
                let inner = timetag_unix(b.timetag);
                for packet in b.content {
                    walk(packet, inner, out);
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(decode_packet(bytes)?, None, &mut out);
    Ok(out)
}

/// **A bundle stamped at `time` of packets already encoded**: the bundle
/// tag, the timetag and each packet after its big-endian byte count, the
/// packets as they are. For packets [`encode`] wrote it is the bundle
/// [`encode`] writes of what they hold, byte for byte; what a client hands it
/// is framed and not read, so a bundle goes out as its contents came.
pub fn bundle_of(time: OscTime, packets: &[&[u8]]) -> Vec<u8> {
    let size = 16 + packets.iter().map(|p| 4 + p.len()).sum::<usize>();
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(b"#bundle\0");
    out.extend_from_slice(&timetag_bits(time).to_be_bytes());
    for packet in packets {
        out.extend_from_slice(&(packet.len() as u32).to_be_bytes());
        out.extend_from_slice(packet);
    }
    out
}

/// Convenience: build a message from an address and arguments.
pub fn message(addr: impl Into<String>, args: Vec<OscType>) -> OscMessage {
    OscMessage {
        addr: addr.into(),
        args,
    }
}

/// Appends one sample to a **sample blob**, the shape every command that
/// carries samples uses on the wire (`/buffer_setRange` and its reply, the
/// streams, an export): raw little-endian `f32`s, the count being the blob's
/// length over four. Little-endian whatever the machine, unlike the analysis
/// caches of [`crate::formats::bytes`], which never leave it.
pub fn push_sample(blob: &mut Vec<u8>, value: f32) {
    blob.extend_from_slice(&value.to_le_bytes());
}

/// `samples` as a sample blob ([`push_sample`]).
pub fn sample_blob(samples: &[f32]) -> Vec<u8> {
    let mut blob = Vec::with_capacity(samples.len() * 4);
    for &value in samples {
        push_sample(&mut blob, value);
    }
    blob
}

/// The samples of a sample blob ([`push_sample`]), in order. A trailing
/// partial word is not a sample and is not read; a caller that must refuse
/// one checks the length first.
pub fn blob_samples(blob: &[u8]) -> impl Iterator<Item = f32> + '_ {
    blob.as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sample_blob_is_little_endian_and_round_trips() {
        let samples = [0.5f32, -1.0, 0.0, f32::MIN_POSITIVE];
        let blob = sample_blob(&samples);
        assert_eq!(&blob[..4], &0.5f32.to_le_bytes());
        assert_eq!(blob_samples(&blob).collect::<Vec<_>>(), samples);
        assert_eq!(
            blob_samples(&blob[..6]).count(),
            1,
            "a partial word is not read"
        );
    }

    #[test]
    fn ntp_round_trip() {
        let unix = 1_700_000_000.5;
        let back = ntp_to_unix(unix_to_ntp(unix));
        assert!((unix - back).abs() < 1e-3, "{unix} vs {back}");
    }

    /// A timetag reads as the `f64` nearest the instant it names, the value
    /// a reader that takes the epoch off the whole seconds first gets: a sum
    /// taken at the NTP scale has one bit less to round in.
    #[test]
    fn a_timetag_reads_as_the_nearest_unix_seconds() {
        let fractional = 199_983;
        let t = OscTime {
            seconds: 2_208_988_800 + 1_700_000_000,
            fractional,
        };
        assert_eq!(
            ntp_to_unix(t),
            1_700_000_000.0 + fractional as f64 / 4_294_967_296.0
        );
    }

    /// The first second of NTP era 1, 2036-02-07 06:28:16 UTC, as Unix seconds.
    const ERA_1: f64 = 4_294_967_296.0 - 2_208_988_800.0;

    /// **A timetag crosses 2036**: the seconds wrap to 0 rather than sticking
    /// at the top, and read back as the instant they name on both sides.
    #[test]
    fn a_timetag_crosses_the_end_of_the_ntp_era() {
        let before = unix_to_ntp(ERA_1 - 1.0);
        let after = unix_to_ntp(ERA_1 + 1.0);
        assert_eq!(before.seconds, u32::MAX);
        assert_eq!(after.seconds, 1);
        assert_eq!(ntp_to_unix(before), ERA_1 - 1.0);
        assert_eq!(ntp_to_unix(after), ERA_1 + 1.0);
        let start = unix_to_ntp(ERA_1 + 0.5);
        assert_eq!((start.seconds, start.fractional), (0, 1 << 31));
        assert_eq!(ntp_to_unix(start), ERA_1 + 0.5);
    }

    /// **"Now" is not an instant**, whichever of the two tags says it, for a
    /// live reader and a score alike; the tag next to them is one.
    #[test]
    fn the_immediate_tags_read_as_now() {
        for t in [IMMEDIATE, pack_timetag(0.0)] {
            assert!(is_immediate(t), "{t:?}");
            assert_eq!(timetag_unix(t), None);
        }
        let next = OscTime {
            seconds: 0,
            fractional: 2,
        };
        assert!(!is_immediate(next));
        assert_eq!(timetag_unix(next), Some(ERA_1 + 2.0 / 4_294_967_296.0));
        let packet = encode(&OscPacket::Bundle(bundle(
            pack_timetag(0.0),
            vec![OscMessage {
                addr: "/a".into(),
                args: vec![],
            }],
        )))
        .unwrap();
        assert_eq!(timed_messages(&packet).unwrap()[0].1, None);
    }

    /// **What packs below an era is packed as it was**: a negative time is
    /// seconds 0 and a time that is not finite saturates. At the end of an
    /// era an `f64` resolves 2^-21 s, so the last instant before it keeps its
    /// era and the era's own first instant is `{0, 0}`, which reads as "now"
    /// ([`is_immediate`]).
    #[test]
    fn packing_keeps_its_edges() {
        let early = pack_timetag(-0.5);
        assert_eq!((early.seconds, early.fractional), (0, 1 << 31));
        assert_eq!(pack_timetag(f64::INFINITY).seconds, u32::MAX);
        assert_eq!(pack_timetag(f64::NEG_INFINITY).seconds, 0);
        assert_eq!(pack_timetag(f64::NAN).seconds, 0);
        let last = pack_timetag(4_294_967_296.0 - 1.0 / 2_097_152.0);
        assert_eq!((last.seconds, last.fractional), (u32::MAX, u32::MAX - 2047));
        assert_eq!(
            unix_to_ntp(ERA_1),
            OscTime {
                seconds: 0,
                fractional: 0
            }
        );
        let wrapped = pack_timetag(2.0 * 4_294_967_296.0 + 7.25);
        assert_eq!((wrapped.seconds, wrapped.fractional), (7, 1 << 30));
    }

    /// The top bit is the era, at both of its edges: `0x80000000` is the
    /// first second of the window (1968), `0x7FFFFFFF` its last (2104).
    #[test]
    fn the_top_bit_is_the_era() {
        let at = |seconds| {
            ntp_to_unix(OscTime {
                seconds,
                fractional: 0,
            })
        };
        assert_eq!(at(0x8000_0000), 2_147_483_648.0 - 2_208_988_800.0);
        assert_eq!(at(0xFFFF_FFFF), ERA_1 - 1.0);
        assert_eq!(at(0x7FFF_FFFF), ERA_1 + 2_147_483_647.0);
        // 1970-01-01, the Unix epoch, is in era 0.
        assert_eq!(at(2_208_988_800), 0.0);
    }

    /// The window the top bit gives: from 1968-01-20 03:14:08 UTC, where era
    /// 0's top bit is first set, to the last second of era 1's lower half.
    #[test]
    fn a_timetag_reads_inside_the_rfc_4330_window() {
        let first = 2_147_483_648.0 - 2_208_988_800.0;
        let last = ERA_1 + 2_147_483_647.0;
        for unix in [first, 0.0, 1_700_000_000.25, ERA_1, last] {
            assert_eq!(ntp_to_unix(unix_to_ntp(unix)), unix, "{unix}");
        }
    }

    #[test]
    fn timetag_packing_rounds_the_fraction() {
        // 0.75 s is exactly representable: fractional = 3 * 2^30.
        let t = pack_timetag(10.75);
        assert_eq!((t.seconds, t.fractional), (10, 3 << 30));
        assert_eq!(timetag_bits(t), (10u64 << 32) | (3 << 30));
        // The fraction rounds (a truncating packer would be one ulp short).
        let almost = pack_timetag(1.0 - 1.0 / 4_294_967_296.0 / 4.0);
        assert_eq!(almost.fractional, u32::MAX);
    }

    #[test]
    fn sample_anchor_conversion() {
        // 1 second past the anchor at 48 kHz is 48000 samples later.
        let s = unix_to_sample(101.0, 100.0, 1_000, 48_000.0);
        assert_eq!(s, 1_000 + 48_000);
    }

    /// A bundle of encoded packets is the encoder's bundle of what they hold,
    /// byte for byte, a nested bundle included.
    #[test]
    fn a_bundle_of_packets_is_the_encoders_bundle() {
        let a = message("/a", vec![OscType::Int(1)]);
        let b = message("/b", vec![OscType::String("x".into())]);
        let time = unix_to_ntp(1_700_000_000.25);
        let packets: Vec<Vec<u8>> = [&a, &b]
            .iter()
            .map(|m| encode(&OscPacket::Message((*m).clone())).unwrap())
            .collect();
        let slices: Vec<&[u8]> = packets.iter().map(Vec::as_slice).collect();
        let framed = bundle_of(time, &slices);
        assert_eq!(
            framed,
            encode(&OscPacket::Bundle(bundle(time, vec![a.clone(), b.clone()]))).unwrap()
        );
        let outer = bundle_of(IMMEDIATE, &[&framed]);
        let nested = OscPacket::Bundle(OscBundle {
            timetag: IMMEDIATE,
            content: vec![OscPacket::Bundle(bundle(time, vec![a, b]))],
        });
        assert_eq!(outer, encode(&nested).unwrap());
    }

    #[test]
    fn bundle_encodes_and_decodes() {
        let msg = message("/node_set", vec![OscType::Int(1000), OscType::Float(440.0)]);
        let b = bundle(unix_to_ntp(1_700_000_000.0), vec![msg]);
        let bytes = encode(&OscPacket::Bundle(b)).unwrap();
        // Decodes back through the single shared door.
        match decode_packet(&bytes).unwrap() {
            OscPacket::Bundle(b) => assert_eq!(b.content.len(), 1),
            _ => panic!("expected a bundle"),
        }
    }
}
