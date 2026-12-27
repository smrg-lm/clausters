//! **An OSC score file**: the timed bundles an offline render runs, read and
//! written once for the server, the applications and both clients.
//!
//! The format is scsynth's binary score -- `[i32 big-endian byte count][OSC
//! packet]` repeated -- where each bundle's NTP timetag counts **seconds from
//! the start of the render** rather than a wall clock, and the immediate tag is
//! time 0. An OSC score, not a symbolic one: the notation's `Score` shares the
//! word and nothing else.

use std::cmp::Ordering;

use super::{
    OscMessage, OscPacket, OscTime, bundle, decode_packet, encode, is_immediate, pack_timetag,
};

/// One entry of a score: the messages of a bundle, run together at `time`
/// seconds from the start of the render.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub time: f64,
    pub messages: Vec<OscMessage>,
}

/// **The order of a score's entries**: by time, two entries at one instant
/// keeping the order they were written in (every sort here is stable), so a
/// def and the synth that names it land in sequence. `-0.0` is the instant
/// `0.0`, and a time that is not a number goes after every other.
pub fn by_time(a: f64, b: f64) -> Ordering {
    a.partial_cmp(&b)
        .unwrap_or_else(|| a.is_nan().cmp(&b.is_nan()))
}

/// The time a score's timetag stands for: seconds from the start of the
/// render, the immediate tag (seconds 0, fractional at most 1) being 0.
pub fn time(t: OscTime) -> f64 {
    if is_immediate(t) {
        0.0
    } else {
        t.seconds as f64 + t.fractional as f64 / 4_294_967_296.0
    }
}

/// **Reads a score file** into its entries, in order. A bundle is one entry;
/// a bundle inside one is an entry of its own, at its own time, as a live
/// server runs it; a bare message is an entry at time 0.
///
/// Every packet decodes through [`decode_packet`], the one door. A length that
/// is not positive, not a multiple of four or past the end, and bytes left
/// after the last packet, are refused, with the packet they were found at.
pub fn read(bytes: &[u8]) -> Result<Vec<Event>, String> {
    let mut events = Vec::new();
    let mut pos = 0usize;
    let mut n = 0usize;
    while pos < bytes.len() {
        if bytes.len() - pos < 4 {
            return Err(format!(
                "truncated score: {} stray bytes after packet {n}",
                bytes.len() - pos
            ));
        }
        let len = i32::from_be_bytes(bytes[pos..pos + 4].try_into().unwrap());
        pos += 4;
        if len <= 0 || !(len as usize).is_multiple_of(4) || pos + len as usize > bytes.len() {
            return Err(format!("packet {n}: bad length {len}"));
        }
        let packet = decode_packet(&bytes[pos..pos + len as usize])
            .map_err(|e| format!("packet {n}: {e}"))?;
        pos += len as usize;
        flatten(packet, &mut events);
        n += 1;
    }
    sort(&mut events);
    Ok(events)
}

/// Puts a score's entries in [`by_time`] order.
pub fn sort(events: &mut [Event]) {
    events.sort_by(|a, b| by_time(a.time, b.time));
}

/// A bundle becomes one entry; a nested bundle an entry at its own time,
/// written before the bundle that holds it; a bare message an entry at 0.
fn flatten(packet: OscPacket, out: &mut Vec<Event>) {
    match packet {
        OscPacket::Message(message) => out.push(Event {
            time: 0.0,
            messages: vec![message],
        }),
        OscPacket::Bundle(bundle) => {
            let at = time(bundle.timetag);
            let mut messages = Vec::new();
            for inner in bundle.content {
                match inner {
                    OscPacket::Message(message) => messages.push(message),
                    nested @ OscPacket::Bundle(_) => flatten(nested, out),
                }
            }
            out.push(Event { time: at, messages });
        }
    }
}

/// **Frames encoded bundles into a score file**, each after its byte count,
/// in [`by_time`] order: what a client that encoded its bundles as it went
/// writes at the end.
pub fn frame<'a>(bundles: impl IntoIterator<Item = (f64, &'a [u8])>) -> Vec<u8> {
    let mut ordered: Vec<(f64, &[u8])> = bundles.into_iter().collect();
    ordered.sort_by(|a, b| by_time(a.0, b.0));
    let mut out = Vec::with_capacity(ordered.iter().map(|(_, p)| 4 + p.len()).sum());
    for (_, packet) in ordered {
        out.extend_from_slice(&(packet.len() as i32).to_be_bytes());
        out.extend_from_slice(packet);
    }
    out
}

/// `(seconds, messages)` entries as the bundles of a score, each stamped at
/// its time from the start ([`pack_timetag`]) and encoded.
pub fn packets(events: impl IntoIterator<Item = (f64, Vec<OscMessage>)>) -> Vec<(f64, Vec<u8>)> {
    events
        .into_iter()
        .map(|(at, messages)| {
            let packet = encode(&OscPacket::Bundle(bundle(pack_timetag(at), messages)))
                .expect("a bundle of messages encodes");
            (at, packet)
        })
        .collect()
}

/// **Writes a score file** from `(seconds, messages)` entries: their
/// [`packets`], [`frame`]d.
pub fn write(events: impl IntoIterator<Item = (f64, Vec<OscMessage>)>) -> Vec<u8> {
    let bundles = packets(events);
    frame(bundles.iter().map(|(at, p)| (*at, p.as_slice())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::osc::{OscType, message};

    fn at(event: &Event) -> (f64, Vec<&str>) {
        (
            event.time,
            event.messages.iter().map(|m| m.addr.as_str()).collect(),
        )
    }

    /// What is written reads back, in time order, two entries at one instant
    /// in the order they were written.
    #[test]
    fn a_written_score_reads_back_in_time_order() {
        let bytes = write([
            (1.5, vec![message("/b", vec![OscType::Int(1)])]),
            (0.0, vec![message("/a", vec![])]),
            (1.5, vec![message("/c", vec![])]),
        ]);
        let events = read(&bytes).unwrap();
        let seen: Vec<_> = events.iter().map(at).collect();
        assert_eq!(
            seen,
            [(0.0, vec!["/a"]), (1.5, vec!["/b"]), (1.5, vec!["/c"])]
        );
        assert_eq!(events[1].messages[0].args, [OscType::Int(1)]);
    }

    /// `-0.0` is the instant `0.0`, so it keeps its place among the entries
    /// at the start; a time that is not a number goes last.
    #[test]
    fn the_order_is_a_total_one() {
        let mut times = [f64::NAN, 1.0, -0.0, 0.0];
        times.sort_by(|a, b| by_time(*a, *b));
        assert_eq!(times[0].to_bits(), (-0.0f64).to_bits());
        assert_eq!(times[1].to_bits(), 0.0f64.to_bits());
        assert_eq!(times[2], 1.0);
        assert!(times[3].is_nan());
    }

    /// A nested bundle is an entry at its own time; a bare message an entry
    /// at 0; the immediate tag is 0.
    #[test]
    fn a_nested_bundle_and_a_bare_message_are_entries() {
        let inner = OscPacket::Bundle(bundle(pack_timetag(2.0), vec![message("/in", vec![])]));
        let outer = OscPacket::Bundle(crate::wire::osc::OscBundle {
            timetag: crate::wire::osc::IMMEDIATE,
            content: vec![OscPacket::Message(message("/out", vec![])), inner],
        });
        let bare = encode(&OscPacket::Message(message("/bare", vec![]))).unwrap();
        let outer = encode(&outer).unwrap();
        let bytes = frame([(0.0, outer.as_slice()), (0.0, bare.as_slice())]);
        let events = read(&bytes).unwrap();
        let seen: Vec<_> = events.iter().map(at).collect();
        assert_eq!(
            seen,
            [
                (0.0, vec!["/out"]),
                (0.0, vec!["/bare"]),
                (2.0, vec!["/in"])
            ]
        );
    }

    /// A length past the end, and stray bytes, are refused where they are.
    #[test]
    fn a_broken_file_is_refused_with_where() {
        let mut bytes = write([(0.0, vec![message("/a", vec![])])]);
        bytes.extend_from_slice(&[0, 0]);
        assert_eq!(
            read(&bytes).unwrap_err(),
            "truncated score: 2 stray bytes after packet 1"
        );
        let short = [0, 0, 0, 8, 0, 0, 0, 0];
        assert_eq!(read(&short).unwrap_err(), "packet 0: bad length 8");
    }
}
