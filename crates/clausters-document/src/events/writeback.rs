//! **An edit on the page, written back to the sequence it was read from.**
//!
//! A sequence read into a score ([`read`](super::transcription::read)) is not
//! changed by the reading, and a score is edited as a score. What an edit on
//! that page means to the sequence is the rule here: **it changes in the
//! sequence only what it changed on the page.**
//!
//! The page is rendered as it was before the edit and as it is after, and the
//! two renders are compared, item by item. An item both render alike is a
//! note the edit did not touch, and its events in the sequence stay as they
//! were -- with the time they were played at, their level, their curves. An
//! item they render differently takes the difference and nothing else: a key
//! the edit changed is written with its family's coherence, a move in time is
//! added to where the event was, a key the edit took away goes. An item only
//! the page after has is new events, and one only the page before had is
//! events removed. So moving one note's pitch on the page of a take leaves
//! every other note of the take where it was played; and what the edit wrote
//! is in the event's notation keys from then on, so the page reads it back.
//!
//! The same holds for what is no note's. A curve the two renders write alike
//! is left as the sequence has it -- drawn by hand or not -- and one they
//! write differently is the render's; what the page says of itself (its
//! meter, its key, its staves, what has two ends) is written into the
//! sequence's `notation` section, part by part, where the edit changed it.
//!
//! **It is written in the sequence's format, which no edit changes.** On a page
//! and in a sequence for the server a note takes both its lengths, `dur` as it
//! is written and `sustain` as it sounds. In MIDI it takes the second alone,
//! and a curve its specification has no spelling for is left out. What the
//! format has no word for -- a spelling, an articulation, a slur -- is kept
//! beside it in the notation keys and the `notation` section, for the page to
//! read back.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};

use clausters_core::events::event::dynamics::Scale;
use clausters_core::events::event::render as keys_of;
use clausters_notation::{Interpretation, Sheet};

use super::score::render;
use super::{CurveKind, Event, EventSequence, Format, MidiSpec};
use crate::Opaque;
use crate::multitrack::Automation;
use crate::timebase::Beat;

/// A sequence with a page's edit written back: the sequence, and which item
/// of the page after each of its events is.
#[derive(Debug, Clone, PartialEq)]
pub struct Written {
    /// The sequence, edited.
    pub sequence: EventSequence,
    /// `[event id, item id]`, as a reading answers it.
    pub items: Vec<(u64, u64)>,
}

/// The events each item of a render sounds, in the order it sounds them.
pub(super) fn by_item(rendered: &EventSequence) -> BTreeMap<u64, Vec<&Event>> {
    let mut out: BTreeMap<u64, Vec<&Event>> = BTreeMap::new();
    let pairs = rendered
        .notation
        .as_ref()
        .and_then(|notation| notation.get("items"))
        .and_then(Value::as_array);
    for pair in pairs.into_iter().flatten() {
        let (Some(event), Some(item)) = (
            pair.get(0).and_then(Value::as_u64),
            pair.get(1).and_then(Value::as_u64),
        ) else {
            continue;
        };
        if let Some(event) = rendered.get(event) {
            out.entry(item).or_default().push(event);
        }
    }
    out
}

/// A render's event id as the item it sounds.
fn item_of(rendered: &EventSequence) -> BTreeMap<u64, u64> {
    by_item(rendered)
        .into_iter()
        .flat_map(|(item, events)| events.into_iter().map(move |event| (event.id, item)))
        .collect()
}

/// A curve without the identity a holder gave it.
pub(super) fn bare(curve: &Automation<Beat>) -> Automation<Beat> {
    Automation {
        id: crate::NodeId(0),
        ..curve.clone()
    }
}

/// Whether two events of a render say the same thing in the same place.
fn alike(a: &Event, b: &Event) -> bool {
    a.at == b.at
        && a.data == b.data
        && a.automation.len() == b.automation.len()
        && a.automation
            .iter()
            .zip(&b.automation)
            .all(|(a, b)| bare(a) == bare(b))
}

/// What a curve of a sequence drives and on which channel: what makes two of
/// them the same lane, whatever either is called.
pub(super) fn lane_of(curve: &Automation<Beat>) -> String {
    let target = &curve.target.0;
    let kind = match CurveKind::of(target) {
        CurveKind::Cc(number) => format!("cc {number}"),
        CurveKind::Bend => "bend".into(),
        CurveKind::Pressure => "pressure".into(),
        CurveKind::Timbre => "timbre".into(),
        CurveKind::Control => format!("control {}", target.get("control").unwrap_or(&Value::Null)),
    };
    let channel = target
        .get("channel")
        .and_then(Value::as_f64)
        .map(|c| c as i64);
    format!("{kind} {channel:?}")
}

/// The MIDI note an event sounds, rounded.
pub(super) fn midi_of(event: &Event) -> i64 {
    let keys = event.keys();
    keys_of::pitch_of(keys)
        .midinote(&keys_of::scale_of(keys))
        .round() as i64
}

/// How much a specification can say of one note: the order they widen in.
fn rank(spec: Option<MidiSpec>) -> u8 {
    match spec {
        None => 0,
        Some(MidiSpec::Midi1) => 1,
        Some(MidiSpec::Mpe { .. }) => 2,
        Some(MidiSpec::Midi2) => 3,
    }
}

/// **Write the edit that made `before` into `after` back to `sequence`** (see
/// the module). `items` is which item of `before` each event of the sequence
/// is, as the reading answered it, and `interp` the reading both pages are
/// rendered with.
///
/// # Errors
/// When either page cannot be rendered.
pub fn write_back(
    sequence: &EventSequence,
    items: &[(u64, u64)],
    before: &Sheet,
    after: &Sheet,
    interp: &Interpretation,
) -> Result<Written, String> {
    let (was, is) = (render(before, interp)?, render(after, interp)?);
    Ok(carried(sequence, items, &was, &is, interp))
}

/// **Write an edit of the page a sequence reads as back to it**, `was` that
/// page as a sequence ([`EventSequence::notated`]) and `is` the same after the
/// edit: a note of the page is the event of the sequence with its id, so what
/// changes of it is what the edit changed, and a note only `is` has is new. The
/// times, the lengths and the levels as played stay where the edit touched none.
#[must_use]
pub fn page_back(
    sequence: &EventSequence,
    was: &EventSequence,
    is: &EventSequence,
    interp: &Interpretation,
) -> EventSequence {
    // each note is told by itself, whatever item of a score it was
    let alone = |page: &EventSequence| {
        let mut page = page.clone();
        let items: Vec<_> = page.events.iter().map(|e| (e.id, e.id)).collect();
        let mut said = section(&page);
        said.insert("items".into(), json!(items));
        page.notation = Some(Value::Object(said));
        (page, items)
    };
    let ((was, items), (is, _)) = (alone(was), alone(is));
    let mut out = carried(sequence, &items, &was, &is, interp).sequence;
    // and the sequence's notes are of the items it says
    let own = section(sequence).remove("items");
    if let Some(Value::Object(said)) = &mut out.notation {
        said.remove("items");
        if let Some(Value::Array(mut pairs)) = own {
            let there: BTreeSet<u64> = out.events.iter().map(|e| e.id).collect();
            pairs.retain(|pair| {
                (pair.get(0).and_then(Value::as_u64)).is_some_and(|id| there.contains(&id))
            });
            said.insert("items".into(), Value::Array(pairs));
        }
    }
    out
}

/// What [`write_back`] and [`page_back`] share: the edit between two renders
/// of a page, done to the events that are its items.
fn carried(
    sequence: &EventSequence,
    items: &[(u64, u64)],
    was: &EventSequence,
    is: &EventSequence,
    interp: &Interpretation,
) -> Written {
    let (was_items, is_items) = (by_item(was), by_item(is));
    let mut out = sequence.clone();

    // The sequence's events of each item of the page before.
    let mut held: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
    for (event, item) in items {
        if out.get(*event).is_some() {
            held.entry(*item).or_default().push(*event);
        }
    }
    // What plays a new note: what plays the others of the sequence.
    let instrument = out
        .events
        .iter()
        .find_map(|event| event.keys().get("instrument").cloned());
    let mut now: Vec<(u64, u64)> = Vec::new();
    let mut gone: BTreeSet<u64> = BTreeSet::new();
    let mut added: Vec<(u64, u64, Event)> = Vec::new();
    // each event of the page's render as the sequence's it became: a chord's
    // are told apart by what they sound
    let mut became: BTreeMap<u64, u64> = BTreeMap::new();
    let midi = matches!(sequence.format(), Format::Midi(_));
    // where the others say their level as a velocity, so does a new one
    let scale = interp.velocities();
    let struck = midi
        || out
            .events
            .iter()
            .any(|event| event.keys().contains_key("velocity"));
    let fresh = |event: &Event, instrument: &Option<Value>| {
        let mut keys = event.keys().clone();
        if midi {
            keys.remove("dur");
        }
        if struck {
            super::format::struck(&mut keys, &scale);
            // at that velocity alone, as the others are played
            keys.remove("amp");
        }
        // a render's joins name the render's events: the sequence's are
        // derived from its slurs below
        keys.remove("joins");
        if let Some(instrument) = instrument {
            keys.entry("instrument")
                .or_insert_with(|| instrument.clone());
        }
        Event {
            id: 0,
            at: event.at,
            data: Opaque(Value::Object(keys)),
            automation: event.automation.iter().map(bare).collect(),
        }
    };
    for (item, sounded) in &is_items {
        let mine = held.get(item).cloned().unwrap_or_default();
        let Some(before) = was_items.get(item) else {
            // only the page after has it: new events
            added.extend(
                sounded
                    .iter()
                    .map(|event| (*item, event.id, fresh(event, &instrument))),
            );
            continue;
        };
        let same =
            before.len() == sounded.len() && before.iter().zip(sounded).all(|(a, b)| alike(a, b));
        if same {
            now.extend(mine.iter().map(|event| (*event, *item)));
            let mut free = mine.clone();
            for event in sounded {
                let pick = free
                    .iter()
                    .position(|id| out.get(*id).map(midi_of) == Some(midi_of(event)))
                    .unwrap_or(0);
                if pick < free.len() {
                    became.insert(event.id, free.remove(pick));
                }
            }
            continue;
        }
        if before.len() != sounded.len() || mine.len() != before.len() {
            // it sounds another count of notes: its events are the render's
            gone.extend(mine);
            added.extend(
                sounded
                    .iter()
                    .map(|event| (*item, event.id, fresh(event, &instrument))),
            );
            continue;
        }
        // each event of the sequence with the note of the page it is: by
        // what it sounds, else in order
        let mut free: Vec<usize> = (0..before.len()).collect();
        for id in &mine {
            let Some(at) = out.events.iter().position(|event| event.id == *id) else {
                continue;
            };
            let sounds = midi_of(&out.events[at]);
            let pick = free
                .iter()
                .position(|i| midi_of(before[*i]) == sounds)
                .unwrap_or(0);
            let i = free.remove(pick);
            let had_dur = out.events[at].keys().contains_key("dur");
            change(&mut out.events[at], before[i], sounded[i], &scale);
            if midi
                && !had_dur
                && let Value::Object(keys) = &mut out.events[at].data.0
            {
                keys.remove("dur");
            }
            became.insert(sounded[i].id, *id);
            now.push((*id, *item));
        }
    }
    for (item, mine) in &held {
        if !is_items.contains_key(item) {
            gone.extend(mine.iter().copied());
        }
    }
    out.events.retain(|event| !gone.contains(&event.id));
    for (item, rendered, mut event) in added {
        event.id = out.mint();
        became.insert(rendered, event.id);
        now.push((event.id, item));
        out.events.push(event);
    }

    // **A staff one dynamic is written on states all of its own**: where a
    // staff states none the page read them off its levels, and those would
    // be read no more.
    let staff_of = |event: &Event| event.keys().get("staff").and_then(Value::as_u64);
    let states = |event: &Event| event.keys().contains_key("dynamic");
    let mine = |out: &EventSequence, item: u64| -> Vec<usize> {
        let ids: BTreeSet<u64> = now
            .iter()
            .filter(|(_, i)| *i == item)
            .map(|(event, _)| *event)
            .collect();
        (0..out.events.len())
            .filter(|i| ids.contains(&out.events[*i].id))
            .collect()
    };
    let marked: Vec<(u64, &Event)> = is_items
        .iter()
        .filter_map(|(item, sounded)| Some((*item, *sounded.iter().find(|e| states(e))?)))
        .collect();
    let stated: BTreeSet<Option<u64>> = marked
        .iter()
        .filter(|(item, _)| mine(&out, *item).iter().any(|i| states(&out.events[*i])))
        .map(|(_, event)| staff_of(event))
        .collect();
    for (item, event) in marked {
        if !stated.contains(&staff_of(event)) {
            continue;
        }
        for i in mine(&out, item) {
            if !states(&out.events[i]) {
                let mut keys = out.events[i].keys().clone();
                keys.insert("dynamic".into(), event.keys()["dynamic"].clone());
                out.events[i].data = Opaque(Value::Object(keys));
            }
        }
    }

    // The curves: one the two renders write alike is the sequence's own.
    let lanes = |rendered: &EventSequence| -> BTreeMap<String, Automation<Beat>> {
        rendered
            .automation
            .iter()
            .map(|curve| (lane_of(curve), bare(curve)))
            .collect()
    };
    let (was_lanes, is_lanes) = (lanes(was), lanes(is));
    let touched: BTreeSet<&String> = was_lanes
        .keys()
        .chain(is_lanes.keys())
        .filter(|lane| was_lanes.get(*lane) != is_lanes.get(*lane))
        .collect();
    out.automation
        .retain(|curve| !touched.contains(&lane_of(curve)));
    for lane in touched {
        if let Some(curve) = is_lanes.get(lane) {
            out.automation.push(curve.clone());
        }
    }
    if was.tempo_map != is.tempo_map {
        out.tempo_map = is.tempo_map.clone();
    }

    // What the page says of itself, part by part.
    let first: BTreeMap<u64, u64> = now
        .iter()
        .rev()
        .map(|(event, item)| (*item, *event))
        .collect();
    let (was_said, is_said) = (section(was), section(is));
    let mut said = out
        .notation
        .as_ref()
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for part in [
        "grid", "key", "measures", "rests", "staves", "header", "page", "groups",
    ] {
        if was_said.get(part) != is_said.get(part) {
            match is_said.get(part) {
                Some(value) => said.insert(part.into(), value.clone()),
                None => said.remove(part),
            };
        }
    }
    let (was_item, is_item) = (item_of(was), item_of(is));
    for (part, ends) in [
        ("spanners", &["from", "to"][..]),
        ("controls", &["on"][..]),
        ("marks", &[][..]),
        ("ties", &[][..]),
    ] {
        // by item, which is what the two pages share
        let named = |said: &Map<String, Value>, items: &BTreeMap<u64, u64>| {
            translated(said.get(part), ends, &|event| items.get(&event).copied())
        };
        let (a, b) = (named(&was_said, &was_item), named(&is_said, &is_item));
        if a != b && part == "ties" {
            // a chord's notes are tied each on its own
            let events = translated(is_said.get(part), ends, &|event| {
                became.get(&event).copied()
            });
            said.insert(part.into(), Value::Array(events));
        } else if a != b {
            let events = translated(Some(&Value::Array(b)), ends, &|item| {
                first.get(&item).copied()
            });
            said.insert(part.into(), Value::Array(events));
        }
    }
    if said.contains_key("items") {
        now.sort();
        said.insert("items".into(), json!(now));
    }
    // **What the reading decided for the page, an edit on it states**: its
    // signature and its clefs, where the sequence said none. The note was
    // written under them, and found again from the notes there are now they
    // could be others.
    let had = |part: &str| sequence.notation.as_ref().and_then(|n| n.get(part));
    let edited = out.events != sequence.events
        || out.automation != sequence.automation
        || said.iter().any(|(part, value)| had(part) != Some(value));
    if edited {
        for part in ["key", "staves"] {
            if let Some(value) = is_said.get(part) {
                said.entry(part).or_insert_with(|| value.clone());
            }
        }
    }
    let slurs_before = sequence
        .notation
        .as_ref()
        .and_then(|n| n.get("spanners"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let slurs_after = said
        .get("spanners")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if !said.is_empty() {
        out.notation = Some(Value::Object(said));
    }

    out.hold();
    // **the slurs the edit changed write the joins over their spans**, and a
    // join naming a note the edit took away goes
    super::articulation::joins_from_page(&mut out, &slurs_before, &slurs_after);
    super::articulation::prune(&mut out);
    // a note's curve the page wrote may be more than the sequence's
    // specification says: a page takes the one that says it, and a sequence
    // written for one keeps to it
    if let Format::Midi(spec) = out.format() {
        out.automation
            .retain(|curve| spec.says_channel(&curve.target.0));
        for event in &mut out.events {
            event
                .automation
                .retain(|curve| spec.says_note(&curve.target.0));
        }
    } else if out.midi.is_some() {
        let fit = out.midi_fit();
        if rank(fit) > rank(out.midi) {
            out.midi = fit;
        }
    }
    now.sort();
    Written {
        sequence: out,
        items: now,
    }
}

/// A render's `notation` section.
fn section(rendered: &EventSequence) -> Map<String, Value> {
    rendered
        .notation
        .as_ref()
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

/// A list of the section whose entries name events -- under `ends`, or as the
/// first of a pair where there are none -- with each name put through `name`;
/// an entry one of whose names has no answer is left out. A rest is named by
/// its place, which is the same on every side.
fn translated(
    list: Option<&Value>,
    ends: &[&str],
    name: &dyn Fn(u64) -> Option<u64>,
) -> Vec<Value> {
    list.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let mut entry = entry.clone();
            if ends.is_empty() {
                let named = name(entry.get(0)?.as_u64()?)?;
                *entry.get_mut(0)? = json!(named);
            } else {
                for end in ends {
                    if super::rests::place_named(entry.get(*end)?).is_none() {
                        let named = name(entry.get(*end)?.as_u64()?)?;
                        entry[*end] = json!(named);
                    }
                }
            }
            Some(entry)
        })
        .collect()
}

/// **What an edit did to one note, done to the event that is it**: the keys
/// the two renders differ in, written with their families' coherence -- the
/// written pitch last, so it is the one that stands -- a move in time added
/// to where the event is, and its curves where they differ.
fn change(event: &mut Event, before: &Event, after: &Event, scale: &Scale) {
    let (was, is) = (before.keys(), after.keys());
    let mut keys = event.keys().clone();
    // a render's joins name the render's events, not the sequence's: they are
    // written from the slurs, after
    let ours = |key: &&String| key.as_str() != "joins";
    for key in was.keys().filter(ours) {
        if !is.contains_key(key) {
            keys.remove(key);
        }
    }
    let mut differing: Vec<&String> = is
        .keys()
        .filter(ours)
        .filter(|key| was.get(*key) != is.get(*key))
        .collect();
    // The two lengths are said together: a value and a mark changed at once can
    // leave what the page sounds as it was, and the event, which sounds its own,
    // would go on deriving another from its new `dur`.
    const LENGTHS: [&str; 2] = ["dur", "sustain"];
    if differing.iter().any(|key| LENGTHS.contains(&key.as_str())) {
        differing.retain(|key| !LENGTHS.contains(&key.as_str()));
        differing.extend(is.keys().filter(|key| LENGTHS.contains(&key.as_str())));
    }
    differing.sort_by_key(|key| key.as_str() == "pitches");
    for key in differing {
        // the page's level is an amplitude, and an event struck at a velocity
        // is struck at that level's
        if key == "amp"
            && keys.contains_key("velocity")
            && let Some(amp) = is[key].as_f64()
        {
            let velocity = scale.velocity_of(amp).round().max(1.0);
            keys_of::set_key(&mut keys, "velocity", json!(velocity));
            continue;
        }
        keys_of::set_key(&mut keys, key, is[key].clone());
    }
    event.data = Opaque(Value::Object(keys));
    event.at.0 += after.at.0 - before.at.0;
    let curves = |event: &Event| event.automation.iter().map(bare).collect::<Vec<_>>();
    if curves(before) != curves(after) {
        event.automation = curves(after);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::transcription::{Transcription, read};
    use clausters_core::math::ratio::Ratio;
    use clausters_notation::{Item, Marks, Pitch, Spanner, Step};

    /// **An edit of the page a take reads as is that edit and no more**: the
    /// note moved goes as far from where it was played, the one written louder
    /// keeps its time, the one added is written, and every other is as it was.
    #[test]
    fn an_edit_of_the_page_as_a_sequence_is_written_back() {
        let seq = take();
        let interp = clausters_notation::default_interpretation();
        let was = seq.notated(None, None, None).unwrap();
        assert_eq!(page_back(&seq, &was, &was, &interp), seq);
        let mut is = was.clone();
        let id = is.events[0].id;
        is.events[0].at.0 += 1.0;
        let mut keys = is.events[0].keys().clone();
        keys_of::set_key(&mut keys, "staccato_", json!(1));
        is.events[0].data = Opaque(Value::Object(keys));
        is.next_id += 1;
        is.events.push(Event {
            id: is.next_id,
            ..Event::new(7.0, json!({"midinote": 72, "dur": 1.0}))
        });
        is.sort();
        let out = page_back(&seq, &was, &is, &interp);
        assert_eq!(out.events.len(), seq.events.len() + 1);
        let (before, after) = (seq.get(id).unwrap(), out.get(id).unwrap());
        assert!((after.at.0 - before.at.0 - 1.0).abs() < 1e-9);
        assert_eq!(after.keys()["staccato_"], 1);
        assert_eq!(after.sustain(), before.sustain());
        for event in seq.events.iter().filter(|e| e.id != id) {
            assert_eq!(out.get(event.id), Some(event));
        }
        assert_eq!(out.automation, seq.automation);
        assert_eq!(out.format(), seq.format());
    }

    /// A take played a little off the grid, with a curve drawn over it.
    fn take() -> EventSequence {
        serde_json::from_value(json!({
            "events": [
                {"at": 0.03, "data": {"midinote": 60, "dur": 0.93, "velocity": 71, "instrument": "piano"}},
                {"at": 1.01, "data": {"midinote": 62, "dur": 0.97, "velocity": 64, "instrument": "piano"},
                 "automation": [{"id": 0, "target": {"bend": true},
                                 "points": [{"at": 0.0, "value": 0.0}, {"at": 0.4, "value": 0.3}]}]},
                {"at": 1.98, "data": {"midinote": 64, "dur": 1.02, "velocity": 80, "instrument": "piano"}},
                {"at": 3.02, "data": {"midinote": 65, "dur": 0.9, "velocity": 77, "instrument": "piano"}},
            ],
            "automation": [{"id": 0, "target": {"cc": 1, "channel": 0},
                            "points": [{"at": 0.0, "value": 10.0}, {"at": 2.0, "value": 90.0}]}],
        }))
        .unwrap()
    }

    fn page(seq: &EventSequence) -> (Sheet, Vec<(u64, u64)>) {
        let how = Transcription {
            dynamics: false,
            ..Transcription::default()
        };
        let got = read(seq, &how, &Interpretation::default()).unwrap();
        (got.sheet, got.items)
    }

    fn written(seq: &EventSequence, edit: impl FnOnce(&mut Sheet)) -> Written {
        let (before, items) = page(seq);
        let mut after = before.clone();
        edit(&mut after);
        write_back(seq, &items, &before, &after, &Interpretation::default()).unwrap()
    }

    fn pitch(step: Step, alter: i32) -> Pitch {
        Pitch {
            step,
            alter,
            octave: 4,
            forced: false,
        }
    }

    #[test]
    fn a_note_moved_on_the_page_moves_alone() {
        let seq = take();
        let got = written(&seq, |sheet| {
            if let Item::Note { pitches, .. } = &mut sheet.staves[0].voices[0].items[2] {
                pitches[0] = pitch(Step::F, 1);
            }
        });
        // the third note is an F sharp now, written as one
        let third = &got.sequence.events[2];
        assert_eq!(third.keys()["midinote"], json!(66.0));
        assert_eq!(third.keys()["pitches"][0]["step"], "f");
        // played when it was, as loud as it was, by what played it
        assert_eq!(third.at.0, 1.98);
        assert_eq!(third.keys()["velocity"], json!(80));
        assert_eq!(third.keys()["instrument"], "piano");
        // and nothing else of the take moved: the others, the bend, the curve
        for i in [0, 1, 3] {
            assert_eq!(got.sequence.events[i], seq.events[i]);
        }
        assert_eq!(got.sequence.automation, seq.automation);
        // what the page says of itself is what it was written under
        let said = got.sequence.notation.as_ref().unwrap();
        let parts: Vec<&String> = said.as_object().unwrap().keys().collect();
        assert_eq!(parts, ["key", "staves"]);
        assert_eq!(said["key"], json!(page(&seq).0.key));
        assert_eq!(got.items.len(), 4);
        // read again, the page shows the F sharp
        let (again, _) = page(&got.sequence);
        assert_eq!(
            again.staves[0].voices[0].items[2].pitches()[0],
            pitch(Step::F, 1)
        );
    }

    /// **An edit on the page is written in the sequence's format**, which it
    /// does not change: both lengths in a sequence for the server, what sounds
    /// alone in MIDI; and the page reads back what it wrote.
    #[test]
    fn an_edit_is_written_in_the_format_the_sequence_states() {
        for (midi, lengths) in [(None, 2), (Some(MidiSpec::Midi1), 1)] {
            let mut seq = take();
            seq.events[1].automation.clear();
            for event in &mut seq.events {
                // held whole, so what MIDI keeps reads as the same quarters
                let mut keys = event.keys().clone();
                keys.insert("legato".into(), json!(1.0));
                event.data = Opaque(Value::Object(keys));
            }
            seq.edit(crate::events::EventsIntent::Midi { midi })
                .unwrap();
            let format = seq.format();
            let (before, items) = page(&seq);
            let mut after = before.clone();
            let Item::Note { dur, marks, .. } = &mut after.staves[0].voices[0].items[3] else {
                panic!("a note")
            };
            *dur = Ratio::new(1, 2);
            marks.articulations.push("stacc".into());
            let got =
                write_back(&seq, &items, &before, &after, &Interpretation::default()).unwrap();
            assert_eq!(got.sequence.format(), format);
            let last = got.sequence.events.last().unwrap().keys();
            let held = ["dur", "sustain"].iter().filter(|k| last.contains_key(**k));
            assert_eq!(held.count(), lengths, "{last:?}");
            assert!(keys_of::sustain_of(last) < 2.0, "a staccato sounds short");
            let (again, _) = page(&got.sequence);
            let read = &again.staves[0].voices[0].items[3];
            assert_eq!(read.dur(), Ratio::new(1, 2), "and is written whole");
        }
    }

    #[test]
    fn a_note_written_in_shifts_what_follows_by_its_length() {
        let seq = take();
        let got = written(&seq, |sheet| {
            sheet.staves[0].voices[0].items.insert(
                1,
                Item::Note {
                    id: 99,
                    pitches: vec![pitch(Step::G, 0)],
                    dur: Ratio::new(1, 4),
                    tie: false,
                    marks: Marks::default(),
                },
            );
        });
        assert_eq!(got.sequence.events.len(), 5);
        let new = got
            .sequence
            .events
            .iter()
            .find(|event| event.keys()["midinote"] == json!(67))
            .expect("the new note");
        assert_eq!(new.at.0, 1.0);
        assert_eq!(
            new.keys()["instrument"],
            "piano",
            "played by what plays the take"
        );
        // the notes after it are a beat later, each as far off the beat as
        // it was played
        let at = |midi: i64| {
            got.sequence
                .events
                .iter()
                .find(|event| event.keys()["midinote"] == json!(midi))
                .map(|event| event.at.0)
                .unwrap()
        };
        assert!((at(62) - 2.01).abs() < 1e-9);
        assert!((at(65) - 4.02).abs() < 1e-9);
        assert_eq!(at(60), 0.03);
    }

    #[test]
    fn a_note_taken_out_and_a_slur_written_reach_the_sequence() {
        let seq = take();
        let got = written(&seq, |sheet| {
            let items = &mut sheet.staves[0].voices[0].items;
            let (first, second) = (items[0].id(), items[1].id());
            items[3] = items[3].silenced();
            sheet.spanners.push(Spanner {
                kind: "slur".into(),
                from: first,
                to: second,
                join: None,
                ratio: None,
            });
        });
        assert_eq!(got.sequence.events.len(), 3);
        // what has two ends names the sequence's own events
        let ids: Vec<u64> = got.sequence.events.iter().map(|event| event.id).collect();
        assert_eq!(
            got.sequence.notation.as_ref().unwrap()["spanners"],
            json!([{"kind": "slur", "from": ids[0], "to": ids[1]}])
        );
        // and the page read again has the slur
        let (again, _) = page(&got.sequence);
        assert_eq!(again.spanners.len(), 1);
        // and the rest where the note was
        assert_eq!(again.staves[0].voices[0].items.len(), 4);
    }

    /// What each event of `seq` goes on from.
    fn joins_of(seq: &EventSequence) -> Vec<Option<u64>> {
        seq.events
            .iter()
            .map(|e| e.keys().get("joins").and_then(Value::as_u64))
            .collect()
    }

    #[test]
    fn a_slur_that_joins_writes_the_joins_and_one_that_attacks_takes_them() {
        let seq = take();
        let slur = |join: Option<bool>| {
            move |sheet: &mut Sheet| {
                let items = &sheet.staves[0].voices[0].items;
                let (first, third) = (items[0].id(), items[2].id());
                sheet.spanners.push(Spanner {
                    kind: "slur".into(),
                    from: first,
                    to: third,
                    join,
                    ratio: None,
                });
            }
        };
        let joined = written(&seq, slur(Some(true))).sequence;
        let ids: Vec<u64> = joined.events.iter().map(|e| e.id).collect();
        assert_eq!(
            joins_of(&joined),
            vec![None, Some(ids[0]), Some(ids[1]), None],
            "one line, as the sequence's own events name it"
        );
        assert_eq!(
            joined.notation.as_ref().unwrap()["spanners"][0]["join"],
            json!(true)
        );
        // what played is kept: the times and the levels it was played with
        for (a, b) in joined.events.iter().zip(&seq.events) {
            assert_eq!(a.at, b.at);
        }
        // the same slur said attacked on the page takes the joins away
        let attacked = written(&joined, |sheet| {
            for spanner in &mut sheet.spanners {
                spanner.join = Some(false);
            }
        })
        .sequence;
        assert!(joins_of(&attacked).iter().all(Option::is_none));
        // and one that says nothing, drawn fresh, joins nothing
        let plain = written(&seq, slur(None)).sequence;
        assert!(joins_of(&plain).iter().all(Option::is_none));
    }

    #[test]
    fn a_note_lengthened_on_the_page_is_longer_and_not_joined() {
        let seq = take();
        let got = written(&seq, |sheet| {
            if let Item::Note { dur, .. } = &mut sheet.staves[0].voices[0].items[0] {
                *dur = Ratio::new(1, 2);
            }
        });
        assert!(joins_of(&got.sequence).iter().all(Option::is_none));
    }

    #[test]
    fn a_dynamic_written_changes_the_levels_and_the_lane_and_no_time() {
        let seq = take();
        let got = written(&seq, |sheet| {
            if let Item::Note { marks, .. } = &mut sheet.staves[0].voices[0].items[2] {
                marks.dynamic = Some("ff".into());
            }
        });
        // the levels from the mark on are the mark's; the notes before it
        // keep theirs
        assert_eq!(got.sequence.events[0], seq.events[0]);
        assert_eq!(got.sequence.events[2].keys()["dynamic"], "ff");
        // struck as an `ff` is, stressed by its place in the bar
        let struck = got.sequence.events[2].keys()["velocity"].as_f64().unwrap();
        assert!((108.0..=116.0).contains(&struck), "{struck}");
        assert_eq!(got.sequence.events[2].at.0, 1.98);
        assert_eq!(got.sequence.events[3].at.0, 3.02);
        // the dynamics' lane is the page's, and the curve drawn by hand stays
        assert!(
            got.sequence
                .automation
                .iter()
                .any(|c| c.target.0["cc"] == 11)
        );
        assert!(
            got.sequence
                .automation
                .iter()
                .any(|c| c.target.0["cc"] == 1)
        );
    }
}
