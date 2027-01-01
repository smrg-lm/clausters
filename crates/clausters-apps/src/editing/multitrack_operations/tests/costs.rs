//! **What each kind of edit takes**, from the host's message to its answer: the
//! measures an optimization of them is read against. Each prints a line per
//! case, its median and what 95 of 100 stay under, in milliseconds.
//!
//! Run in release, alone on a quiet machine:
//! `cargo test --release -p clausters-apps --lib costs -- --ignored
//! --nocapture --test-threads 1`.
//!
//! **What it leaves out** is what is not the editing's: the engine takes the
//! orders and plays nothing, no take is read from a disk, and no window draws.

use super::*;

/// **A session to edit**: `tracks` tracks of ten minutes with `boxes` boxes
/// each and four curves on every one but the first, and over it, when there are
/// `notes`, a track with one box of that many.
fn session(tracks: u64, boxes: u64, notes: u64) -> Fixture {
    let mut f = Fixture::at_rate(48_000.0);
    let mut held = Source::file("", Lifetime::Session);
    let messages: Vec<(u32, Vec<u8>)> = (0..notes as u32)
        .flat_map(|k| {
            let key = 40 + (k % 40) as u8;
            [
                (k * 120, vec![0x90, key, 100]),
                (k * 120 + 100, vec![0x80, key, 0]),
            ]
        })
        .collect();
    let mut sequence = clausters_document::EventSequence::from_midi(480, &messages, &[]).unwrap();
    sequence.midi = None;
    held.location = clausters_document::file::Location::Events {
        sequence: Box::new(sequence),
    };
    let wave = Source::file("wave.wav", Lifetime::Session);
    f.open_with("measured", vec![(1, wave), (2, held)]);
    f.windowed(true);
    let mut fresh = 1000;
    let mut id = || {
        fresh += 1;
        fresh
    };
    let region = |id: u64, at: f64, length: f64, source: u64| {
        json!({"id": id, "position": at, "length": length,
            "content": {"fill": "window", "window": {"start": 0.0, "duration": length,
                "source": {"source": source, "lifetime": "session", "generation": 0}}}})
    };
    let mut stated: Vec<Value> = (0..tracks)
        .map(|track| {
            let regions: Vec<Value> = (0..boxes)
                .map(|k| region(id(), 1.0 + k as f64, 0.1, 1))
                .collect();
            let ports: &[&str] = match track {
                0 => &[],
                _ => &["pan", "width", "gain", "mute"],
            };
            let curves: Vec<Value> = ports
                .iter()
                .map(|port| {
                    let points: Vec<Value> = (0..10)
                        .map(|k| {
                            // a switch's curve only steps
                            let shape = i32::from(*port != "mute");
                            json!({"at": 60.0 * f64::from(k), "value": 0.0,
                                "data": {"shape": shape}})
                        })
                        .collect();
                    json!({"id": id(), "target": {"port": port}, "points": points})
                })
                .collect();
            json!({"id": id(), "automation": curves,
                "take_lanes": [{"id": id(), "regions": regions}]})
        })
        .collect();
    if notes > 0 {
        let length = notes as f64 * 0.125;
        stated.push(
            json!({"id": id(), "take_lanes": [{"id": id(), "regions": [region(id(), 0.0, length, 2)]}]}),
        );
    }
    let made = edit(&mut f, json!({"intent": "settracks", "tracks": stated}));
    let Some(Ok(made)) = made.end else {
        panic!("{made:?}")
    };
    assert_eq!(made["applied"], true, "{made}");
    f.gesture(39, 1, "toggle_panel:mixer", json!([]));
    f
}

/// `step` timed `n` times, `before` each, which is not.
fn timed(
    f: &mut Fixture,
    n: usize,
    mut before: impl FnMut(&mut Fixture, usize),
    mut step: impl FnMut(&mut Fixture, usize),
) -> String {
    let mut took: Vec<f64> = (0..n)
        .map(|k| {
            before(f, k);
            let from = std::time::Instant::now();
            step(f, k);
            from.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    took.sort_by(f64::total_cmp);
    format!("{:8.3} {:8.3}", took[n / 2], took[n * 95 / 100])
}

/// Nothing to make ready.
fn ready(_: &mut Fixture, _: usize) {}

/// The boxes as the window holds them, the one named `name` with the field
/// `field` of its row `by` samples on: what the window reports as a hand lets
/// go of it.
fn let_go(f: &Fixture, name: &str, field: usize, by: f64) -> Value {
    let mut rows = f.editor().picture(40)["clips"].clone();
    let list = rows.as_array_mut().expect("boxes");
    let at = list
        .chunks(7)
        .position(|row| row[0] == name)
        .expect("the box");
    let value = list[at * 7 + field].as_f64().expect("a time") + by;
    list[at * 7 + field] = json!(value);
    rows
}

/// A level taken to `value` by a hand, whole.
fn turned(f: &mut Fixture, id: i32, value: f64) {
    f.gesture(id, 30, "begin", json!([7]));
    f.gesture(id, 30, &value.to_string(), json!([value]));
    f.gesture(id, 30, "end", json!([7]));
}

/// **Each edit over a small session, the one the level is measured on, and ten
/// times its tracks**: what grows with what it does not change is what an edit
/// costs beside itself.
#[test]
#[ignore = "a measurement: run in release with --ignored --nocapture"]
fn the_time_each_kind_of_edit_takes() {
    const N: usize = 100;
    for (tracks, boxes) in [(8, 1), (8, 50), (80, 50)] {
        let mut f = session(tracks, boxes, 0);
        let mt = f.editor().multitrack().clone();
        let track = &mt.tracks[3];
        let first = track.take_lanes[0].regions[0].id;
        let name = first.0.to_string();
        let level = f
            .editor()
            .parameter(&format!("track/{}/gain", mt.tracks[0].id.0));
        println!("{tracks} tracks of {boxes}        median      95%");

        f.gesture(level, 30, "begin", json!([7]));
        let line = timed(&mut f, N, ready, |f, k| {
            let value = (k + 1) as f64 / 200.0;
            f.gesture(level, 30, &value.to_string(), json!([value]));
        });
        f.gesture(level, 30, "end", json!([7]));
        println!("a step of a level    {line}");

        for (what, field) in [("a box moved         ", 2), ("a box trimmed       ", 3)] {
            let rows = [
                let_go(&f, &name, field, 480.0),
                let_go(&f, &name, field, 0.0),
            ];
            let line = timed(&mut f, N, ready, |f, k| {
                f.gesture(40, 40, "clips", rows[k % 2].clone());
            });
            println!("{what} {line}");
        }
        let line = timed(&mut f, N, ready, |f, k| {
            let position = if k.is_multiple_of(2) { 1.01 } else { 1.0 };
            let lane = f.editor().multitrack().tracks[3].take_lanes[0].id;
            let track = f.editor().multitrack().tracks[3].id;
            edit(
                f,
                json!({"intent": "placeregion", "region": first, "track": track,
                       "take_lane": lane, "position": position}),
            );
        });
        println!("moved by a script    {line}");
        f.gesture(40, 41, "marked", json!([name]));
        let line = timed(&mut f, N, ready, |f, _| {
            f.gesture(39, 42, "mute_regions", json!([]));
        });
        println!("a verb, muting it    {line}");

        let undo = |f: &mut Fixture, _: usize| {
            f.gesture(39, 43, "undo", json!([]));
        };
        let line = timed(
            &mut f,
            N,
            |f, k| turned(f, level, 0.3 + k as f64 / 500.0),
            undo,
        );
        println!("undo of a level      {line}");
        let there = let_go(&f, &name, 2, 480.0);
        let line = timed(
            &mut f,
            N,
            |f, _| {
                f.gesture(40, 44, "clips", there.clone());
            },
            undo,
        );
        println!("undo of a box moved  {line}");

        // what those are made of
        let still = let_go(&f, &name, 2, 0.0);
        let line = timed(&mut f, N, ready, |f, _| {
            f.gesture(40, 45, "clips", still.clone());
        });
        println!("  a report read      {line}");
        let line = timed(&mut f, N, ready, |f, _| {
            std::hint::black_box(f.editor().picture(40));
        });
        println!("  the picture once   {line}");
        let line = timed(&mut f, N, ready, |f, _| {
            f.editing.sound_again(&[f.member], &mut f.ids);
        });
        println!("  the sound whole    {line}");
        let line = timed(&mut f, N, ready, |f, _| {
            std::hint::black_box(f.editor().multitrack().clone());
        });
        println!("  a copy of it       {line}");
    }
}

/// **A note let go of in the roll over a box**, by how many notes it has, in
/// the session a level is measured on.
#[test]
#[ignore = "a measurement: run in release with --ignored --nocapture"]
fn the_time_a_note_let_go_of_takes() {
    const N: usize = 100;
    for notes in [50, 500, 5000] {
        let mut f = session(8, 50, notes);
        let sequence = f.editor().sequence(SourceId(2)).expect("held").clone();
        let opened: Value = serde_json::from_str(&f.editing.open_notes_in(
            f.member,
            "sequence:2",
            sequence,
            r#"{"rate": 48000.0}"#,
        ))
        .unwrap();
        let roll = opened["member"].as_u64().unwrap() as MemberId;
        let call = |f: &mut Fixture, call: Value| -> Value {
            serde_json::from_str(&call_json(
                &mut f.editing,
                &json!({"verb": "member", "member": roll, "call": call}).to_string(),
            ))
            .unwrap()
        };
        let window = call(&mut f, json!({"verb": "window", "widget": 80}));
        call(&mut f, json!({"verb": "sync", "window": 79}));
        let drawn = find(&window, &|n| n["id"] == 80).expect("the roll").clone();
        let (drawn, ids) = (&drawn["notes"], &drawn["note_ids"]);
        // as a roll whose notes have ids reports them, the id first
        let reported = |pitch: f64| -> Vec<Value> {
            let rows = drawn.as_array().expect("notes").chunks(5);
            let ids = ids.as_array().expect("ids").iter();
            let mut rows: Vec<Value> = ids
                .zip(rows)
                .flat_map(|(id, row)| std::iter::once(id.clone()).chain(row.iter().cloned()))
                .collect();
            rows[3] = json!(pitch);
            assert_eq!(rows.len() as u64, notes * 6);
            rows
        };
        let rows = [reported(90.0), reported(91.0)];
        let line = timed(&mut f, N, ready, |f, k| {
            let mut args = vec![
                json!(80),
                json!(50),
                json!(f.editing.version),
                json!("notes"),
            ];
            args.extend(rows[k % 2].iter().cloned());
            let ran = f.editing.start(
                roll,
                &json!({"verb": "event", "addr": "/gui_event", "args": args}),
                None,
                &mut f.disk,
                &mut f.ids,
            );
            assert!(!matches!(ran.end, Some(Err(_))), "{ran:?}");
        });
        let first = f.editor().sequence(SourceId(2)).expect("held").clone();
        let first = first.lock().unwrap().events[0].data.0["midinote"].clone();
        assert_eq!(first, json!(91.0), "each was an edit");
        println!("a note of {notes:<5}      {line}");
        let line = timed(&mut f, N.min(50), ready, |f, _| {
            f.gesture(39, 51, "undo", json!([]));
        });
        println!("  its undo           {line}");

        // what those are made of
        use clausters_document::events::{EventsIntent, payload};
        use clausters_editing::notes as roll;
        let held = f.editor().sequence(SourceId(2)).expect("held").clone();
        let held = held.lock().unwrap().clone();
        let axis = roll::Axis::of(&held, 48_000.0);
        let (domain, editing) = (roll::YDomain::midi(), roll::Editing::default());
        let read = |rows| roll::intake(&held, "notes", rows, &axis, &domain, &editing);
        // the first note, at a pitch it does not have
        let intents = [80.0, 81.0].map(|pitch| {
            let mut event = held.events[0].clone();
            event.data.0["midinote"] = json!(pitch);
            EventsIntent::WriteEvents {
                events: vec![event],
                without: Vec::new(),
            }
        });
        let drawn = || roll::project(&held, &domain, &axis, &editing);
        let mut edited = held.clone();
        let mut left = String::new();
        let mut k = 0;
        let mut say = |what: &str, step: &mut dyn FnMut()| {
            let line = timed(&mut f, N, ready, |_, _| step());
            println!("  {what:<18} {line}");
        };
        say("a report read", &mut || {
            std::hint::black_box(read(&rows[0]));
        });
        say("the edit", &mut || {
            k += 1;
            let change = edited.edit(intents[k % 2].clone()).unwrap();
            assert!(change.applied);
            left = payload(&change.backward).0.to_string();
        });
        say("the picture once", &mut || {
            std::hint::black_box(drawn());
        });
        let (shown, symbols) = (drawn(), crate::notes::Symbols::default());
        say("its lists, whole", &mut || {
            std::hint::black_box(crate::notes::lists(&shown, &symbols, None));
        });
        use clausters_editing::{note_curves, notes_playback as plays};
        let placement = plays::placed(&held);
        say("placed", &mut || {
            std::hint::black_box(plays::placed(&held));
        });
        say("its curves' plan", &mut || {
            std::hint::black_box(note_curves::plan(&placement, 48_000.0));
        });
        say("its lane's data", &mut || {
            std::hint::black_box(plays::data(&placement, 48_000.0, &[], &|_| None).to_text());
        });
        println!("  put back by {} bytes", left.len());
        let shared = f.editor().sequence(SourceId(2)).expect("held").clone();
        let line = timed(&mut f, N, ready, |f, _| {
            std::hint::black_box(f.editor().placed_notes());
        });
        println!("  placed by the box  {line}");
        let line = timed(&mut f, N, ready, |f, _| {
            std::hint::black_box(f.editor().sequence_moved(&shared, 1));
        });
        println!("  the box told       {line}");
        let line = timed(&mut f, N, ready, |f, _| {
            f.editing.hear_sequence(&shared, &mut f.ids);
        });
        println!("  heard              {line}");
    }
}
