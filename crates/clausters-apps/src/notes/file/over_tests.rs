//! A sequence written over the MIDI file of another program it was read from.

use super::*;
use clausters_document::events::{Event, EventsIntent};
use serde_json::json;

/// A file's track, its things at absolute ticks: a status and its data, a meta
/// event or a system exclusive, as the bytes after its delta.
type Things = Vec<(u32, Vec<u8>)>;

fn quantity(mut n: u32) -> Vec<u8> {
    let mut out = vec![(n & 0x7F) as u8];
    while n > 0x7F {
        n >>= 7;
        out.insert(0, 0x80 | (n & 0x7F) as u8);
    }
    out
}

fn meta(kind: u8, data: &[u8]) -> Vec<u8> {
    let mut out = vec![0xFF, kind];
    out.extend(quantity(data.len() as u32));
    out.extend_from_slice(data);
    out
}

/// A format 1 file of `ppq`, with a chunk of some maker's between its tracks.
fn smf(ppq: u16, tracks: &[Things]) -> Vec<u8> {
    let mut out = b"MThd\0\0\0\x06\0\x01".to_vec();
    out.extend((tracks.len() as u16).to_be_bytes());
    out.extend(ppq.to_be_bytes());
    for (n, track) in tracks.iter().enumerate() {
        let mut body = Vec::new();
        let mut last = 0;
        for (tick, thing) in track {
            body.extend(quantity(tick - last));
            body.extend_from_slice(thing);
            last = *tick;
        }
        body.extend([0x60, 0xFF, 0x2F, 0x00]);
        out.extend_from_slice(b"MTrk");
        out.extend((body.len() as u32).to_be_bytes());
        out.extend(body);
        if n == 0 {
            out.extend_from_slice(b"XFIH\0\0\0\x03abc");
        }
    }
    out
}

/// What a file holds, track by track, at absolute ticks: read apart from the
/// writer and the merge.
fn things(bytes: &[u8]) -> Vec<Things> {
    let mut tracks = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let size = u32::from_be_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        let body = &bytes[at + 8..at + 8 + size];
        if &bytes[at..at + 4] == b"MTrk" {
            tracks.push(track(body));
        }
        at += 8 + size;
    }
    tracks
}

fn track(body: &[u8]) -> Things {
    let mut i = 0;
    let take = |i: &mut usize| {
        let mut n = 0u32;
        loop {
            let byte = body[*i];
            *i += 1;
            n = (n << 7) | u32::from(byte & 0x7F);
            if byte < 0x80 {
                return n;
            }
        }
    };
    let (mut out, mut tick, mut status) = (Vec::new(), 0, 0u8);
    while i < body.len() {
        tick += take(&mut i);
        let from = i;
        match body[i] {
            0xFF => {
                i += 2;
                let n = take(&mut i) as usize;
                i += n;
                if body[from + 1] != 0x2F {
                    out.push((tick, body[from..i].to_vec()));
                }
            }
            0xF0 | 0xF7 => {
                i += 1;
                let n = take(&mut i) as usize;
                i += n;
                out.push((tick, body[from..i].to_vec()));
            }
            byte => {
                if byte >= 0x80 {
                    status = byte;
                    i += 1;
                }
                let n = if matches!(status & 0xF0, 0xC0 | 0xD0) {
                    1
                } else {
                    2
                };
                let mut thing = vec![status];
                thing.extend_from_slice(&body[i..i + n]);
                i += n;
                out.push((tick, thing));
            }
        }
    }
    out
}

/// A song as another program writes one: the names, the signatures, the
/// markers and the lyrics; two tracks of one channel; a bank with its
/// program; a bend range of twelve semitones and a parameter nobody reads;
/// and a note's end said as a start with no velocity.
fn song() -> Vec<u8> {
    smf(
        960,
        &[
            vec![
                (0, meta(0x03, b"Song")),
                (0, meta(0x58, &[3, 2, 24, 8])),
                (0, meta(0x51, &[0x07, 0xA1, 0x20])),
                (0, meta(0x06, b"Verse")),
                (3840, meta(0x51, &[0x06, 0x1A, 0x80])),
                (3840, meta(0x06, b"Chorus")),
            ],
            vec![
                (0, meta(0x03, b"Voice")),
                (0, vec![0xF0, 5, 0x7E, 0x7F, 9, 1, 0xF7]),
                (0, vec![0xB0, 0, 1]),
                (0, vec![0xB0, 32, 2]),
                (0, vec![0xC0, 12]),
                (0, vec![0xB0, 101, 0]),
                (0, vec![0xB0, 100, 0]),
                (0, vec![0xB0, 6, 12]),
                (0, vec![0xB0, 99, 1]),
                (0, vec![0xB0, 98, 8]),
                (0, vec![0xB0, 6, 64]),
                (0, vec![0xE0, 0, 64]),
                (0, meta(0x05, b"la")),
                (0, vec![0x90, 60, 100]),
                (480, vec![0xE0, 0, 96]),
                (960, vec![0x90, 60, 0]),
                (960, meta(0x05, b"li")),
                (960, vec![0x90, 62, 90]),
                (1920, vec![0x80, 62, 77]),
                (1921, vec![0xB0, 7, 100]),
                (1930, vec![0xB0, 7, 100]),
            ],
            vec![
                (0, meta(0x03, b"Bass")),
                (0, vec![0x90, 36, 80]),
                (1920, vec![0x80, 36, 0]),
                (1920, vec![0x90, 38, 80]),
                (3840, vec![0x80, 38, 0]),
            ],
            vec![
                (0, meta(0x03, b"Kit")),
                (0, vec![0x99, 35, 127]),
                (10, vec![0x89, 35, 0]),
            ],
        ],
    )
}

fn note_at(sequence: &EventSequence, key: i64) -> Event {
    sequence
        .events
        .iter()
        .find(|e| e.data.0["midinote"].as_f64() == Some(key as f64))
        .cloned()
        .unwrap()
}

fn edited(sequence: &mut EventSequence, intent: serde_json::Value) {
    let intent: EventsIntent = serde_json::from_value(intent).unwrap();
    assert!(sequence.edit(intent).unwrap().applied);
}

/// The things of `now` that `was` has not, and the other way.
fn moved(was: &Things, now: &Things) -> (Things, Things) {
    let mut goes = was.clone();
    let comes = now
        .iter()
        .filter(|thing| match goes.iter().position(|g| g == *thing) {
            Some(at) => {
                goes.remove(at);
                false
            }
            None => true,
        })
        .cloned()
        .collect();
    (goes, comes)
}

#[test]
fn a_file_nobody_edited_is_written_byte_for_byte() {
    let file = song();
    let sequence = read(&file, None).unwrap().sequence;
    let over = write_over(&file, &sequence).unwrap();
    assert_eq!(over.lost, None);
    assert!(over.contents == file);
}

/// **What a new roll writes loses nothing as it is written over**, and a meter
/// changed in it is changed in the file.
#[test]
fn a_new_rolls_own_file_is_written_over_whole() {
    let mut sequence = crate::notes::blank();
    let file = write(&sequence).unwrap();
    let over = write_over(&file, &sequence).unwrap();
    assert_eq!((over.lost, over.contents == file), (None, true));
    sequence.read_midi_meters(4, &[(0, 3, 4)]);
    let over = write_over(&file, &sequence).unwrap();
    assert_eq!(over.lost, None);
    let read = read(&over.contents, None).unwrap().sequence;
    assert_eq!(read.meters(), sequence.meters());
}

/// **A note transposed is the one thing that changes in its track**, and every
/// other track and chunk is the same bytes.
#[test]
fn an_edited_note_changes_its_own_messages_alone() {
    let file = song();
    let mut sequence = read(&file, None).unwrap().sequence;
    let mut note = note_at(&sequence, 62);
    note.data.0["midinote"] = json!(65);
    edited(
        &mut sequence,
        json!({"intent": "keys", "id": note.id, "data": note.data}),
    );
    let over = write_over(&file, &sequence).unwrap();
    assert_eq!(over.lost, None);
    let (was, now) = (things(&file), things(&over.contents));
    assert_eq!(was.len(), now.len());
    for n in [0, 2, 3] {
        assert_eq!(was[n], now[n]);
    }
    let (goes, comes) = moved(&was[1], &now[1]);
    assert_eq!(
        goes,
        [(960, vec![0x90, 62, 90]), (1920, vec![0x80, 62, 77])]
    );
    assert_eq!(
        comes,
        [(960, vec![0x90, 65, 90]), (1920, vec![0x80, 65, 0])]
    );
    assert!(over.contents.windows(11).any(|w| w == b"XFIH\0\0\0\x03abc"));
    // saved over again, it goes on from there
    let mut again = read(&over.contents, None).unwrap().sequence;
    let id = note_at(&again, 35).id;
    edited(&mut again, json!({"intent": "remove", "id": id}));
    let twice = write_over(&over.contents, &again).unwrap();
    assert_eq!(things(&twice.contents)[3], [(0, meta(0x03, b"Kit"))]);
    assert_eq!(things(&twice.contents)[1], now[1]);
}

/// **A note made goes to the track whose notes are beside it**, of two on one
/// channel, and a note's start is before its end and after what was there.
#[test]
fn a_note_made_goes_to_the_nearest_track_of_its_channel() {
    let file = song();
    let mut sequence = read(&file, None).unwrap().sequence;
    for (at, key) in [(3.5, 40), (0.25, 64)] {
        edited(
            &mut sequence,
            json!({"intent": "add", "event": {"at": at,
                "data": {"midinote": key, "velocity": 70, "sustain": 0.5, "dur": 0.5}}}),
        );
    }
    let over = write_over(&file, &sequence).unwrap();
    assert_eq!(over.lost, None);
    let now = things(&over.contents);
    assert!(now[2].contains(&(3360, vec![0x90, 40, 70])), "{:?}", now[2]);
    let tick = now[2].iter().position(|t| t.0 == 3840).unwrap();
    assert_eq!(now[2].len() - tick, 2, "the two notes end together");
    assert!(now[1].contains(&(240, vec![0x90, 64, 70])), "{:?}", now[1]);
}

/// **A curve drawn over is replaced whole, in the file's own bend range**; the
/// parameters, the bank and the program beside it stay.
#[test]
fn a_curve_drawn_is_written_in_the_range_the_file_sets() {
    let file = song();
    let mut sequence = read(&file, None).unwrap().sequence;
    let bend = sequence
        .automation
        .iter_mut()
        .find(|a| a.target.0["bend"] == json!(true))
        .unwrap();
    assert!((bend.points[1].value - 6.0).abs() < 1e-9, "{bend:?}");
    bend.points[1].value = -12.0;
    let over = write_over(&file, &sequence).unwrap();
    assert_eq!(over.lost, None);
    let (goes, comes) = moved(&things(&file)[1], &things(&over.contents)[1]);
    assert_eq!(goes, [(480, vec![0xE0, 0, 96])]);
    assert_eq!(comes, [(480, vec![0xE0, 0, 0])]);
    let back = read(&over.contents, None).unwrap().sequence;
    assert_eq!(back.automation, sequence.automation);
}

/// **A bend past the file's range needs another**, which cannot be set beside
/// a parameter nobody reads: it is said as lost, and never done in silence.
#[test]
fn what_cannot_be_kept_is_said() {
    let file = song();
    let mut sequence = read(&file, None).unwrap().sequence;
    for curve in &mut sequence.automation {
        if curve.target.0["bend"] == json!(true) {
            curve.points[1].value = 24.0;
        }
    }
    let over = write_over(&file, &sequence).unwrap();
    assert!(over.lost.unwrap().contains("the parameters it sets"));
    let back = read(&over.contents, None).unwrap().sequence;
    let bend = &back.automation[2].points[1];
    assert!(
        (bend.value - 24.0).abs() < 0.01,
        "the bend is whole: {bend:?}"
    );
}

/// **The tempo and a program changed are changed where they were.**
#[test]
fn the_tempo_is_changed_where_it_was() {
    let file = song();
    let mut sequence = read(&file, None).unwrap().sequence;
    sequence.tempo_map = Some(clausters_core::timing::tempomap::TempoMap::new(1.0));
    let over = write_over(&file, &sequence).unwrap();
    assert_eq!(over.lost, None);
    let (was, now) = (things(&file), things(&over.contents));
    assert_eq!(was[1..], now[1..]);
    let (goes, comes) = moved(&was[0], &now[0]);
    assert_eq!(goes.len(), 2);
    assert_eq!(comes, [(0, meta(0x51, &[0x0F, 0x42, 0x40]))]);
    assert_eq!(now[0][0], (0, meta(0x03, b"Song")), "its name stays first");
}

/// **A file of few ticks a beat is made finer for what needs it**, and not for
/// what does not.
#[test]
fn a_coarse_file_is_made_finer_for_an_edit_between_its_ticks() {
    let file = smf(
        24,
        &[vec![
            (0, meta(0x03, b"Old")),
            (0, vec![0x90, 60, 100]),
            (24, vec![0x80, 60, 0]),
            (30, meta(0x06, b"here")),
        ]],
    );
    let resolution = |bytes: &[u8]| u16::from_be_bytes([bytes[12], bytes[13]]);
    let mut sequence = read(&file, None).unwrap().sequence;
    let add = |sequence: &mut EventSequence, at: f64| {
        edited(
            sequence,
            json!({"intent": "add", "event": {"at": at,
                "data": {"midinote": 70, "velocity": 70, "sustain": 0.5, "dur": 0.5}}}),
        );
    };
    add(&mut sequence, 2.0);
    let same = write_over(&file, &sequence).unwrap();
    assert_eq!((same.lost, resolution(&same.contents)), (None, 24));
    add(&mut sequence, 1.0 + 1.0 / 32.0);
    let finer = write_over(&file, &sequence).unwrap();
    assert_eq!((finer.lost, resolution(&finer.contents)), (None, 480));
    let now = &things(&finer.contents)[0];
    assert!(now.contains(&(600, meta(0x06, b"here"))), "{now:?}");
    assert!(now.contains(&(495, vec![0x90, 70, 70])), "{now:?}");
}

/// **An MPE file edited keeps what is not played**, its notes written again on
/// the channels given out now.
#[test]
fn an_mpe_file_keeps_its_names_and_its_markers() {
    let file = smf(
        480,
        &[
            vec![(0, meta(0x03, b"Song")), (480, meta(0x06, b"Solo"))],
            vec![
                (0, meta(0x03, b"Lead")),
                (0, vec![0xB0, 101, 0]),
                (0, vec![0xB0, 100, 6]),
                (0, vec![0xB0, 6, 4]),
                (0, vec![0xE3, 0, 70]),
                (0, vec![0x93, 60, 100]),
                (240, vec![0x92, 64, 100]),
                (480, vec![0x83, 60, 0]),
                (480, vec![0x82, 64, 0]),
            ],
        ],
    );
    let mut sequence = read(&file, None).unwrap().sequence;
    assert!(matches!(sequence.midi, Some(MidiSpec::Mpe { .. })));
    let id = note_at(&sequence, 64).id;
    edited(&mut sequence, json!({"intent": "remove", "id": id}));
    let over = write_over(&file, &sequence).unwrap();
    assert_eq!(over.lost, None);
    let now = things(&over.contents);
    assert_eq!(now[0], things(&file)[0]);
    assert_eq!(now[1][0], (0, meta(0x03, b"Lead")));
    let back = read(&over.contents, None).unwrap().sequence;
    assert_eq!(back.events.len(), 1);
    assert_eq!(back.events[0].automation.len(), 1, "the note's own bend");
}

/// **A point of a note's curve moved is written over the file it came
/// from**, wherever between two others and between two ticks a hand leaves it.
#[test]
fn a_curve_point_moved_in_an_mpe_file_keeps_the_file() {
    let bend = |tick: u32, channel: u8, value: u16| {
        let (low, high) = ((value & 0x7F) as u8, (value >> 7) as u8);
        (tick, vec![0xE0 | channel, low, high])
    };
    let mut body = vec![
        (0, meta(0x03, b"slides")),
        (0, vec![0xB0, 101, 0]),
        (0, vec![0xB0, 100, 6]),
        (0, vec![0xB0, 6, 15]),
    ];
    for i in 0..6_u32 {
        let (at, channel) = (i * 480, 1 + (i % 5) as u8);
        body.push(bend(at, channel, 8192));
        body.push((at, vec![0x90 | channel, 60 + i as u8, 90]));
        body.push((at + 720, vec![0x80 | channel, 60 + i as u8, 0]));
        body.extend((1..=8).map(|j| bend(at + 60 * j, channel, 8192 + 43 * j as u16)));
        body.extend((0..8).map(|j| (at + 60 * j, vec![0xD0 | channel, 15 * j as u8])));
        body.extend((0..8).map(|j| (at + 60 * j, vec![0xB0 | channel, 74, 64 + 7 * j as u8])));
    }
    body.sort_by_key(|(tick, _)| *tick);
    let file = smf(480, &[body]);
    // the first note and the sixth are one after another on one channel
    let whole = read(&file, None).unwrap().sequence;
    let mut lost = Vec::new();
    for (note, kind, by) in [0, 1].into_iter().flat_map(|note| {
        [0, 1, 2]
            .into_iter()
            .flat_map(move |kind| [0.0, 0.0417, 0.125].map(|by| (note, kind, by)))
    }) {
        for at in 0..whole.events[note].automation[kind].points.len() {
            let mut sequence = whole.clone();
            let points = &mut sequence.events[note].automation[kind].points;
            let next = points.get(at + 1).map_or(f64::MAX, |p| p.at.0);
            points[at].at.0 = (points[at].at.0 + by).min(next);
            points[at].value += 0.05;
            let over = write_over(&file, &sequence).unwrap();
            lost.extend(over.lost.map(|why| (note, kind, by, at, why)));
            let back = read(&over.contents, None).unwrap().sequence;
            // its curves' points, and no more: their ids are given at reading
            let curves = |s: &EventSequence| {
                let own = s.events[5].automation.iter();
                let mut said: Vec<(String, Vec<(f64, f64)>)> = own
                    .map(|c| {
                        let points = c.points.iter().map(|p| (p.at.0, p.value));
                        (c.target.0.to_string(), points.collect())
                    })
                    .collect();
                said.sort_by(|a, b| a.0.cmp(&b.0));
                said
            };
            assert_eq!(curves(&back), curves(&whole), "{note} {kind} {by} {at}");
        }
    }
    assert!(lost.is_empty(), "{lost:#?}");
}

/// **A clip keeps the packets no sequence has a place for**: its name, its
/// signature, a registered controller.
#[test]
fn a_clip_keeps_what_is_no_note_s() {
    let name = vec![0xD010_0101, 0x4C65_6164, 0, 0];
    let packets = vec![
        (0, name.clone()),
        (0, vec![0xD010_0001, 0x0402_0800, 0, 0]),
        (0, vec![0x4020_0000, 0x1800_0000]),
        (0, vec![0x4090_3C00, 0xC000_0000]),
        (480, vec![0x4080_3C00, 0x1234_0000]),
        (480, vec![0x4090_3E00, 0xC000_0000]),
        (960, vec![0x4080_3E00, 0]),
    ];
    let file = clausters_midi::write_clip_ump(&packets, 480);
    let mut sequence = read(&file, None).unwrap().sequence;
    assert_eq!(write_over(&file, &sequence).unwrap().contents, file);
    let id = note_at(&sequence, 62).id;
    edited(&mut sequence, json!({"intent": "remove", "id": id}));
    let over = write_over(&file, &sequence).unwrap();
    assert_eq!(over.lost, None);
    let now = clausters_midi::read_clip(&over.contents).unwrap();
    assert_eq!(now.events, packets[..5]);
    // a note moved keeps its level, finer than MIDI 1.0's
    let id = note_at(&sequence, 60).id;
    edited(
        &mut sequence,
        json!({"intent": "move", "id": id, "at": 1.0}),
    );
    let over = write_over(&file, &sequence).unwrap();
    let now = clausters_midi::read_clip(&over.contents).unwrap();
    assert!(
        now.events.contains(&(480, vec![0x4090_3C00, 0xC000_0000])),
        "{:x?}",
        now.events
    );
}

/// **Any run of edits reads back as the sequence, and loses nothing the
/// sequence does not hold**: names, markers and exclusives are counted.
#[test]
fn many_edits_lose_nothing_of_the_file() {
    let file = song();
    let kept = |bytes: &[u8]| -> Vec<(usize, u32, Vec<u8>)> {
        let held = |(n, track): (usize, Things)| {
            (track.into_iter())
                .filter(|(_, t)| (t[0] == 0xFF && t[1] != 0x51) || t[0] == 0xF0)
                .map(move |(tick, thing)| (n, tick, thing))
        };
        things(bytes)
            .into_iter()
            .enumerate()
            .flat_map(held)
            .collect()
    };
    let mut seed = 7u32;
    let mut roll = |n: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16) % n
    };
    let mut sequence = read(&file, None).unwrap().sequence;
    for _ in 0..300 {
        let at = roll(sequence.events.len().max(1) as u32) as usize;
        let picked = sequence.events.get(at).cloned();
        match (roll(3), picked) {
            (0, _) | (_, None) => {
                let (beat, long) = (f64::from(roll(64)) / 16.0, f64::from(roll(8)) / 16.0);
                let data = json!({"midinote": 58 + roll(6), "velocity": 1 + roll(127),
                    "channel": if roll(2) == 0 { 0 } else { 9 },
                    "sustain": long, "dur": long});
                edited(
                    &mut sequence,
                    json!({"intent": "add", "event": {"at": beat, "data": data}}),
                );
            }
            (1, Some(event)) => edited(&mut sequence, json!({"intent": "remove", "id": event.id})),
            (_, Some(mut event)) => {
                if event.data.0.get("midinote").is_none() {
                    continue;
                }
                let key = event.data.0["midinote"].as_f64().unwrap();
                event.data.0["midinote"] = json!(key + 1.0);
                edited(
                    &mut sequence,
                    json!({"intent": "keys", "id": event.id, "data": event.data}),
                );
            }
        }
        let over = write_over(&file, &sequence).unwrap();
        assert_eq!(over.lost, None);
        assert_eq!(kept(&over.contents), kept(&file));
    }
}
