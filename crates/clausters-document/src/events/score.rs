//! **A score rendered into a sequence**, one way.
//!
//! A score's structure is its sheet (`clausters_notation::Sheet`):
//! exact values, voices over a grid of its own, spanners over item ids. A
//! sequence is what plays -- events in beats, with their curves -- and what a
//! roll edits. [`render`] makes the second from the first, as a timeline and a
//! pattern are rendered: nothing travels back, and what a roll then does to
//! the sequence stays in the sequence.
//!
//! What a render keeps:
//!
//! - **Every sounding note is an event**, a chord one event per note. Its
//!   sounding keys are the interpreter's (`perform`): `midinote`, the written
//!   length as `dur`, the held one as `sustain`, the level as `amp`. Beside
//!   them it carries what it is on the page, in the notation keys
//!   (`clausters_core::events::event::notation`): `pitches`, `value`, `staff`,
//!   `voice` and its marks -- so an event still says the F flat it was.
//! - **A voice is a channel.** Each voice of each staff renders on a channel
//!   of its own, counted from the top, and an event names its `channel`: what
//!   governs a line is then a lane of that channel.
//! - **A dynamic is a lane too** ([`levels`]), unless the reading hears it in
//!   the attack alone: the staff's level over time, on the controller the
//!   reading names. On a staff with one voice it is that channel's. On a
//!   staff with several it governs them all, and that is a **channel group**:
//!   the same lane on each channel of the group, each naming the `group` in
//!   its target -- so everything that plays a lane by its channel plays it
//!   with nothing new to learn, and what edits them as one finds them by that
//!   name.
//! - **What is no note's** goes whole into the sequence's `notation` section:
//!   the grid, the key, the staves as they are written, the header, the page,
//!   the spanners, whose two ends are named by event id, and what is written
//!   at a point (`controls`), named the same way. The silences are there as
//!   they are written (`rests`, see `super::rests`), and an end on one names
//!   it by where it stands. `ties` says the values a
//!   tied chain is written in, `[event, [value...]]`. `items` says which
//!   item of the sheet each event came from, since a chord's events share
//!   one, and `marks` what a note carries that no notation key says. It is
//!   what makes the way back exact (`super::transcription`).
//!
//! - **What the page does to the time** is the sequence's tempo map: the
//!   repeats, endings and jumps played out, a tempo mark the tempo from
//!   where it is heard. The bars are the ones that play
//!   ([`written_out`](clausters_notation::written_out)): a second pass is
//!   measures of its own, with the meter, the key and the marks of the ones
//!   it plays again.
//!   A note held under a hairpin carries the hairpin as its own curve too,
//!   over `amp`, where the reading hears a dynamic in both places: a synth
//!   listens to no controller, and a sustained sound grows inside the note.
//! - **The pedal is a lane**, controller 64 on each channel of its staff, and
//!   **a glissando is a note's own curve** over its pitch, in semitones, to
//!   the note it is written to -- played as a pitch bend of that note alone,
//!   which a MIDI 1.0 channel cannot carry: a sequence with one is MPE where
//!   the score is one line and MIDI 2.0 where it is several
//!   (`EventSequence::midi_fit`).
//!
//! - **A slur that joins its notes** (`join` true) is heard as one line: each
//!   note of it after the first `joins` the one before, which is what the
//!   playback continues without a new attack. One that does not is phrased
//!   legato and every note of it is attacked.
//!
//! A tie is one sound, as the interpreter reads it: the chain is one event,
//! whose `value` is the chain's whole written length -- two tied quarters
//! render as a half, which is what they sound. How the chain is written is the
//! section's (`ties`), so a page read back from the event ties the two again;
//! an event given another length is written as that one. A tie holds the pitches two items share, so in a
//! chord the chain is each pitch's own: a note held under a moving one is one
//! event however many items it is tied across.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use clausters_core::math::envshape::SHAPE_HOLD;
use clausters_core::math::ratio::Ratio;
use clausters_core::timing::tempomap::TempoMap;
use clausters_notation::{
    DynamicsAs, Interpretation, Item, Pitch, Sheet, heard_beats, levels, performance,
};

use super::{Event, EventSequence};
use crate::multitrack::Automation;
use crate::timebase::Beat;

/// **`sheet` with the tempo `map` says**, in tempo marks at the items it changes
/// on: a mark there has its speed changed, and one that is not there is written
/// with no text, which is heard and not seen. A mark whose speed `map` does not
/// have keeps its text alone. A change that falls on no item is written at the
/// nearest, and a ramp as the step at its start, which is what a mark says.
///
/// # Errors
/// As [`performance`].
pub fn tempo_written(
    sheet: &mut Sheet,
    interp: &Interpretation,
    map: &TempoMap,
) -> Result<(), String> {
    sheet.assign_ids();
    let played = performance(sheet.clone(), interp)?;
    let speed = |per_second: f64| {
        let quarters = per_second * 60.0 * 4.0 / interp.beat_unit.max(1) as f64;
        (quarters * 1e6).round() / 1e6
    };
    let said: Vec<(f64, f64)> = (map.breakpoints().iter())
        .map(|point| (point.beats, speed(point.tempo)))
        .collect();
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
    let same = |(a, b): (&(f64, f64), &(f64, f64))| near(a.0, b.0) && near(a.1, b.1);
    if said.len() == played.tempo.len() && said.iter().zip(&played.tempo).all(same) {
        return Ok(());
    }
    for mark in &mut sheet.controls {
        mark.bpm = mark.bpm.filter(|_| mark.kind != "tempo");
    }
    for (beat, bpm) in said {
        let away = |heard: &(u64, f64)| (heard.1 - beat).abs();
        let on = (played.heard.iter()).min_by(|a, b| away(a).total_cmp(&away(b)));
        let Some(on) = on else { continue };
        let mut marks = sheet.controls.iter_mut();
        match marks.find(|c| c.kind == "tempo" && c.on == on.0) {
            Some(mark) => mark.bpm = Some(bpm),
            None => sheet.controls.push(clausters_notation::Control {
                kind: "tempo".into(),
                on: on.0,
                text: String::new(),
                bpm: Some(bpm),
            }),
        }
    }
    (sheet.controls).retain(|c| c.kind != "tempo" || c.bpm.is_some() || !c.text.is_empty());
    Ok(())
}

/// The channel each voice renders on: `(staff, voice)` to its channel, counted
/// from the top staff's first voice.
fn channels(sheet: &Sheet) -> BTreeMap<(usize, usize), usize> {
    sheet
        .staves
        .iter()
        .enumerate()
        .flat_map(|(staff, s)| (0..s.voices.len().max(1)).map(move |voice| (staff, voice)))
        .enumerate()
        .map(|(channel, place)| (place, channel))
        .collect()
}

/// The item `id` of `sheet`, and the voice it is in with its index there.
fn item_of(sheet: &Sheet, id: u64) -> Option<(&[Item], usize)> {
    sheet
        .staves
        .iter()
        .flat_map(|s| s.voices.iter())
        .find_map(|voice| {
            let at = voice.items.iter().position(|item| item.id() == id)?;
            Some((voice.items.as_slice(), at))
        })
}

/// The written values of the sound `pitch` starts at `items[at]`: its own, and
/// that of every item a tie holds it into -- the chain the interpreter reads
/// as one, pitch by pitch. `held` is every `(item, pitch)` a chain already
/// took, so of two notes of one pitch in a chord only one goes on, as the
/// interpreter plays them.
fn tied_values(
    items: &[Item],
    at: usize,
    pitch: &Pitch,
    held: &mut std::collections::BTreeSet<(u64, usize)>,
) -> Vec<Ratio> {
    let mut values = vec![items[at].dur()];
    let mut last = at;
    while let Some(next) = items.get(last + 1) {
        if !items[last].holds(next, pitch) {
            break;
        }
        let Some(j) = next
            .pitches()
            .iter()
            .enumerate()
            .position(|(j, q)| q.same_note(pitch) && !held.contains(&(next.id(), j)))
        else {
            break;
        };
        held.insert((next.id(), j));
        values.push(next.dur());
        last += 1;
    }
    values
}

/// **The sequence `sheet` plays as**: [`render`] under the default
/// interpretation, the reading the score editor plays and draws its cursor
/// over, and the one a score opened in a roll is read with.
///
/// # Errors
/// As [`render`]'s.
pub fn played(sheet: &Sheet) -> Result<EventSequence, String> {
    render(sheet, &clausters_notation::default_interpretation())
}

/// **Render `sheet` under `interp` into a sequence** (see the module).
///
/// # Errors
/// When a spanner names an item that is not on the sheet, as the interpreter
/// refuses it.
pub fn render(sheet: &Sheet, interp: &Interpretation) -> Result<EventSequence, String> {
    let mut sheet = sheet.clone();
    // the beams the measures' groups give are had again from the notes
    clausters_notation::by_hand(&mut sheet);
    let channel_of = channels(&sheet);
    let played = performance(sheet.clone(), interp)?;
    let notes = &played.notes;
    // what the sequence says of the page is said of the measures it plays:
    // a second pass is measures of its own, its notes items of their own
    let clausters_notation::Written {
        sheet: page,
        items: written_as,
    } = clausters_notation::written_out(&sheet);

    // An item's pitches are handed out one to each of its notes, in the
    // order the interpreter sounds them, so two notes of one number in a
    // chord still take a pitch each.
    let mut taken: BTreeMap<u64, Vec<bool>> = BTreeMap::new();
    let mut held = std::collections::BTreeSet::new();
    let mut first_event: BTreeMap<u64, u64> = BTreeMap::new();
    let mut items: Vec<Value> = Vec::new();
    let mut ties: Vec<Value> = Vec::new();
    let mut events: Vec<Event> = Vec::new();
    for (index, note) in notes.iter().enumerate() {
        let id = index as u64 + 1;
        let channel = channel_of
            .get(&(note.staff, note.voice))
            .copied()
            .unwrap_or(0);
        let mut keys = Map::new();
        keys.insert("midinote".into(), json!(note.pitch));
        keys.insert("dur".into(), json!(note.dur));
        keys.insert("sustain".into(), json!(note.sustain));
        keys.insert("amp".into(), json!(note.amp));
        keys.insert("channel".into(), json!(channel));
        keys.insert("staff".into(), json!(note.staff));
        keys.insert("voice".into(), json!(note.voice));
        let source = written_as.get(&(note.id, note.pass));
        let source = source.copied().unwrap_or(note.id);
        if let Some((voice, at)) = item_of(&page, source) {
            let item = &voice[at];
            let used = taken
                .entry(source)
                .or_insert_with(|| vec![false; item.pitches().len()]);
            let written = item
                .pitches()
                .iter()
                .enumerate()
                .find(|(i, pitch)| !used[*i] && pitch.midi() == note.pitch);
            // the value of what it sounds: its pitch's chain, else the first
            let values = match written {
                Some((i, pitch)) => {
                    used[i] = true;
                    keys.insert("pitches".into(), json!([pitch]));
                    tied_values(voice, at, pitch, &mut held)
                }
                None => item.pitches().first().map_or_else(
                    || vec![item.dur()],
                    |pitch| tied_values(voice, at, pitch, &mut held),
                ),
            };
            let value = values.iter().fold(Ratio::ZERO, |sum, value| sum + *value);
            keys.insert("value".into(), json!(value));
            if values.len() > 1 {
                ties.push(json!([id, values]));
            }
        }
        let marks = &note.marks;
        if !marks.articulations.is_empty() {
            keys.insert("articulations".into(), json!(marks.articulations));
        }
        for (key, mark) in [
            ("dynamic", &marks.dynamic),
            ("ornament", &marks.ornament),
            ("grace", &marks.grace),
            ("stem", &marks.stem),
            ("breath", &marks.breath),
        ] {
            if let Some(mark) = mark {
                keys.insert(key.into(), json!(mark));
            }
        }
        first_event.entry(source).or_insert(id);
        items.push(json!([id, source]));
        // a glissando: the note's pitch moved while it is held, as a pitch
        // bend, to the note it is written to
        let mut automation = Vec::new();
        if let Some(gliss) = note.gliss.filter(|g| *g != 0.0) {
            let curve = json!({
                "id": 0,
                "name": "glissando",
                "target": {"bend": true},
                "points": gliss_points(note.gliss_from, note.sustain, gliss),
                "visible": true,
            });
            automation.push(serde_json::from_value(curve).map_err(|why| why.to_string())?);
        }
        // the hairpin over a held note: its level, moving while it is held
        if !note.hairpin.is_empty() {
            let points: Vec<Value> = note
                .hairpin
                .iter()
                .map(|&(at, factor)| json!({"at": at, "value": note.amp * factor}))
                .collect();
            let curve = json!({
                "id": 0,
                "name": "hairpin",
                "target": {"control": "amp"},
                "points": points,
                "visible": true,
            });
            automation.push(serde_json::from_value(curve).map_err(|why| why.to_string())?);
        }
        events.push(Event {
            id,
            automation,
            ..Event::new(note.t, Value::Object(keys))
        });
    }

    // What is no note's: the sheet, without its items.
    let rests = super::rests::of(&page);
    let rest_at: BTreeMap<u64, super::rests::Place> =
        rests.iter().map(|(id, at, _)| (*id, *at)).collect();
    // an item by the event it became, or a rest by where it stands
    let named = |item: u64| -> Option<Value> {
        let event = first_event.get(&item).map(|event| json!(event));
        event.or_else(|| rest_at.get(&item).map(|at| super::rests::name(*at)))
    };
    let spanners: Vec<Value> = page
        .spanners
        .iter()
        .filter_map(|spanner| {
            let mut said = json!({
                "kind": spanner.kind,
                "from": named(spanner.from)?,
                "to": named(spanner.to)?,
            });
            if let Some(join) = spanner.join {
                said["join"] = json!(join);
            }
            if let Some(ratio) = spanner.ratio {
                said["ratio"] = json!(ratio);
            }
            Some(said)
        })
        .collect();
    let mut notation = Map::new();
    notation.insert("grid".into(), json!(page.grid));
    notation.insert("key".into(), json!(page.key));
    // the measures the page has, since no event says an empty one
    let measures = clausters_notation::measure_count(&page);
    notation.insert("measures".into(), json!(measures));
    notation.insert(
        "staves".into(),
        page.staves
            .iter()
            .map(|staff| {
                // the staff as it is written, its voices counted
                let mut said = serde_json::to_value(staff).unwrap_or_else(|_| json!({}));
                said["clef"] = json!(staff.clef);
                said["voices"] = json!(staff.voices.len());
                said
            })
            .collect(),
    );
    if !page.groups.is_empty() {
        notation.insert("groups".into(), json!(page.groups));
    }
    if !rests.is_empty() {
        notation.insert("rests".into(), super::rests::section(&rests));
    }
    // What is written at a point, by the item it stands on.
    let controls: Vec<Value> = page
        .controls
        .iter()
        .filter_map(|control| {
            let mut said = serde_json::to_value(control).ok()?;
            said["on"] = named(control.on)?;
            Some(said)
        })
        .collect();
    if !controls.is_empty() {
        notation.insert("controls".into(), Value::Array(controls));
    }
    // What a note carries that no notation key says -- a fingering, a
    // syllable, a tremolo -- by its event, so a page read back has it.
    let marks: Vec<Value> = page
        .voices()
        .flat_map(|voice| voice.items.iter())
        .filter_map(|item| {
            let mut more = item.marks()?.clone();
            more.articulations.clear();
            more.dynamic = None;
            more.ornament = None;
            more.grace = None;
            more.stem = None;
            more.sounding = None;
            (!more.is_empty()).then(|| Some(json!([first_event.get(&item.id())?, more])))?
        })
        .collect();
    if !marks.is_empty() {
        notation.insert("marks".into(), Value::Array(marks));
    }
    if !ties.is_empty() {
        notation.insert("ties".into(), Value::Array(ties));
    }
    if !page.header.is_empty() {
        notation.insert("header".into(), json!(page.header));
    }
    if let Some(setup) = &page.page {
        notation.insert("page".into(), json!(setup));
    }
    notation.insert("spanners".into(), Value::Array(spanners));
    notation.insert("items".into(), Value::Array(items));

    let mut lanes = if interp.dynamics_as == DynamicsAs::Attack {
        Vec::new()
    } else {
        dynamics(&sheet, interp, &channel_of)?
    };
    lanes.extend(pedals(&played.pedals, &channel_of)?);
    let mut sequence = EventSequence {
        next_id: events.len() as u64,
        events,
        page: true,
        automation: lanes,
        midi: None,
        notation: Some(Value::Object(notation)),
        tempo_map: Some(played.tempo_map(interp.beat_unit)),
        ..EventSequence::default()
    };
    sequence.hold();
    // A slur that joins its notes is heard as one line: each note of its span
    // goes on from the one before.
    for slur in &page.spanners {
        if slur.kind == "slur"
            && slur.join == Some(true)
            && let (Some(from), Some(to)) = (first_event.get(&slur.from), first_event.get(&slur.to))
        {
            super::articulation::joins_from_slur(&mut sequence, *from, *to, true);
        }
    }
    // What its curves need said: a channel's alone is MIDI 1.0, as long as
    // there are channels for the voices; a note bending on its own is MPE
    // where the score is one line and MIDI 2.0 where it is several.
    sequence.midi = sequence.midi_fit();
    Ok(sequence)
}

/// A glissando's curve over the pitch: straight in semitones from where it
/// starts -- the onset, or the last note of a tied chain -- to the note's
/// release.
fn gliss_points(from: f64, sustain: f64, gliss: f64) -> Value {
    let from = from.clamp(0.0, sustain);
    if from > 0.0 {
        json!([
            {"at": 0.0, "value": 0.0},
            {"at": from, "value": 0.0},
            {"at": sustain, "value": gliss},
        ])
    } else {
        json!([{"at": 0.0, "value": 0.0}, {"at": sustain, "value": gliss}])
    }
}

/// The staves' levels as lanes: one for each channel of each staff that has a
/// level, the lanes of a staff with several voices named as one group.
fn dynamics(
    sheet: &Sheet,
    interp: &Interpretation,
    channel_of: &BTreeMap<(usize, usize), usize>,
) -> Result<Vec<Automation<Beat>>, String> {
    let mut lanes = Vec::new();
    // the curve of a controller, so on the scale of a velocity
    let scale = interp.velocities();
    for level in levels(sheet.clone(), interp)? {
        // each point where it is heard: a repeated stretch twice
        let mut heard: Vec<(f64, f64, bool)> = level
            .points
            .iter()
            .flat_map(|point| {
                let value = scale.velocity_of(point.amp);
                heard_beats(sheet, interp.beat_unit, point.t)
                    .into_iter()
                    .map(move |at| (at, value, point.ramps))
            })
            .collect();
        heard.sort_by(|a, b| a.0.total_cmp(&b.0));
        let points: Vec<Value> = heard
            .into_iter()
            .map(|(at, value, ramps)| {
                if ramps {
                    json!({"at": at, "value": value})
                } else {
                    json!({"at": at, "value": value, "data": {"shape": SHAPE_HOLD}})
                }
            })
            .collect();
        let voices: Vec<usize> = channel_of
            .iter()
            .filter(|((staff, _), _)| *staff == level.staff)
            .map(|(_, channel)| *channel)
            .collect();
        let group = (voices.len() > 1).then(|| format!("staff {}", level.staff + 1));
        for channel in voices {
            let mut target = json!({"cc": interp.dynamics_cc, "channel": channel});
            if let (Some(group), Some(map)) = (&group, target.as_object_mut()) {
                map.insert("group".into(), json!(group));
            }
            let lane = json!({
                "id": 0,
                "name": "dynamics",
                "target": target,
                "points": points,
                "visible": true,
            });
            lanes.push(serde_json::from_value(lane).map_err(|why| why.to_string())?);
        }
    }
    Ok(lanes)
}

/// The sustain pedal as lanes: controller 64 on each channel of the staff it
/// is written on, pressed and let go.
fn pedals(
    pedals: &[(usize, f64, f64)],
    channel_of: &BTreeMap<(usize, usize), usize>,
) -> Result<Vec<Automation<Beat>>, String> {
    let mut by_staff: BTreeMap<usize, Vec<(f64, f64)>> = BTreeMap::new();
    for &(staff, down, up) in pedals {
        by_staff.entry(staff).or_default().push((down, up));
    }
    let mut lanes = Vec::new();
    for (staff, mut spans) in by_staff {
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let points: Vec<Value> = spans
            .iter()
            .flat_map(|(down, up)| {
                [
                    json!({"at": down, "value": 127.0, "data": {"shape": SHAPE_HOLD}}),
                    json!({"at": up, "value": 0.0, "data": {"shape": SHAPE_HOLD}}),
                ]
            })
            .collect();
        for (_, channel) in channel_of.iter().filter(|((s, _), _)| *s == staff) {
            let lane = json!({
                "id": 0,
                "name": "pedal",
                "target": {"cc": 64, "channel": channel},
                "points": points,
                "visible": true,
            });
            let lane: Automation<Beat> =
                serde_json::from_value(lane).map_err(|why| why.to_string())?;
            lanes.push(lane.from_rest());
        }
    }
    Ok(lanes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::{CurveKind, MidiSpec};
    use clausters_notation::{Marks, Pitch, Spanner, Staff, Step, Voice};

    fn pitch(step: Step, alter: i32) -> Pitch {
        Pitch {
            step,
            alter,
            octave: 4,
            forced: false,
        }
    }

    fn note(id: u64, pitches: Vec<Pitch>, dur: (i64, i64), marks: Marks) -> Item {
        Item::Note {
            id,
            pitches,
            dur: Ratio::new(dur.0, dur.1),
            tie: false,
            marks,
        }
    }

    fn plain(id: u64) -> Item {
        note(id, vec![pitch(Step::C, 0)], (1, 4), Marks::default())
    }

    fn sheet(voices: Vec<Vec<Item>>, spanners: Vec<Spanner>) -> Sheet {
        Sheet {
            staves: vec![Staff {
                clef: "G2".into(),
                voices: voices.into_iter().map(|items| Voice { items }).collect(),
                ..Staff::default()
            }],
            spanners,
            key: "C".into(),
            ..Sheet::default()
        }
    }

    #[test]
    fn the_page_plays_its_repeats_its_tempo_its_pedal_and_its_glissandos() {
        let mut score = sheet(vec![(1..=8).map(plain).collect()], Vec::new());
        score.grid.barlines = vec![(0, "rptend".into())];
        score.spanners = vec![
            Spanner {
                kind: "pedal".into(),
                from: 5,
                to: 6,
                join: None,
                ratio: None,
            },
            Spanner {
                kind: "gliss".into(),
                from: 7,
                to: 8,
                join: None,
                ratio: None,
            },
        ];
        if let Item::Note { pitches, .. } = &mut score.staves[0].voices[0].items[7] {
            pitches[0] = pitch(Step::E, 0);
        }
        score.controls = vec![clausters_notation::Control {
            kind: "tempo".into(),
            on: 5,
            text: "Adagio".into(),
            bpm: Some(60.0),
        }];
        let sequence = render(&score, &Interpretation::default()).unwrap();
        // the first bar twice, then the second
        assert_eq!(sequence.events.len(), 12);
        let tempo = sequence.tempo_map.as_ref().expect("a tempo map");
        // eight beats at two a second, then one a second
        assert!((tempo.secs_at(9.0) - 5.0).abs() < 1e-9);
        let pedal = sequence
            .automation
            .iter()
            .find(|lane| lane.target.0["cc"] == 64)
            .expect("a pedal lane");
        let said: Vec<f64> = pedal.points.iter().map(|p| p.value).collect();
        assert_eq!(
            said,
            [0.0, 127.0, 0.0],
            "nothing before its first press is under it"
        );
        let gliss = sequence
            .events
            .iter()
            .find(|e| !e.automation.is_empty())
            .expect("a note with a glissando");
        assert_eq!(gliss.automation[0].target.0, json!({"bend": true}));
        // straight in semitones, which a pitch bend makes geometric in frequency
        let ends: Vec<f64> = gliss.automation[0].points.iter().map(|p| p.value).collect();
        assert_eq!(ends, vec![0.0, 4.0], "C to E");
        // one line whose note bends on its own: a channel to a note
        assert!(matches!(sequence.midi, Some(MidiSpec::Mpe { .. })));
        // and beside a second voice, a note's curve next to a channel's
        score.staves[0].voices.push(Voice {
            items: (9..=16).map(plain).collect(),
        });
        let two = render(&score, &Interpretation::default()).unwrap();
        assert_eq!(two.midi, Some(MidiSpec::Midi2));
    }

    /// A glissando out of a tied chain holds the chain's pitch and starts at
    /// its last note.
    #[test]
    fn a_glissando_out_of_a_tied_chain_holds_and_then_moves() {
        let mut score = sheet(vec![(1..=3).map(plain).collect()], Vec::new());
        if let Item::Note { tie, .. } = &mut score.staves[0].voices[0].items[0] {
            *tie = true;
        }
        if let Item::Note { pitches, .. } = &mut score.staves[0].voices[0].items[2] {
            pitches[0] = pitch(Step::E, 0);
        }
        score.spanners = vec![Spanner {
            kind: "gliss".into(),
            from: 2,
            to: 3,
            join: None,
            ratio: None,
        }];
        let sequence = render(&score, &Interpretation::default()).unwrap();
        let gliss = &sequence.events[0].automation[0];
        let points: Vec<(f64, f64)> = gliss.points.iter().map(|p| (p.at.0, p.value)).collect();
        let sustain = sequence.events[0].keys()["sustain"].as_f64().unwrap();
        assert_eq!(points, vec![(0.0, 0.0), (1.0, 0.0), (sustain, 4.0)]);
    }

    /// **A note held under a hairpin carries it**: its own curve over `amp`, from
    /// its level at the attack to where the hairpin has taken it when it is
    /// let go -- what a synth hears, since it listens to no controller.
    #[test]
    fn a_held_note_under_a_hairpin_carries_it() {
        let mut score = sheet(vec![(1..=3).map(plain).collect()], Vec::new());
        if let Item::Note { tie, .. } = &mut score.staves[0].voices[0].items[0] {
            *tie = true;
        }
        score.spanners = vec![Spanner {
            kind: "crescendo".into(),
            from: 1,
            to: 3,
            join: None,
            ratio: None,
        }];
        let sequence = render(&score, &Interpretation::default()).unwrap();
        let held = &sequence.events[0];
        let hairpin = held
            .automation
            .iter()
            .find(|c| c.target.0 == json!({"control": "amp"}))
            .expect("the hairpin's curve");
        let amp = held.keys()["amp"].as_f64().unwrap();
        assert_eq!(hairpin.points[0].value, amp, "from the attack's level");
        assert!(hairpin.points.last().unwrap().value > amp, "and growing");
        // and the lane the controller hears is still there for a MIDI port
        assert!(
            sequence
                .automation
                .iter()
                .any(|lane| lane.target.0["cc"] == 11)
        );
    }

    #[test]
    fn a_note_is_an_event_that_still_says_what_it_is_on_the_page() {
        // an F flat with a staccato as a triplet eighth, then a chord
        let staccato = Marks {
            articulations: vec!["stacc".into()],
            ..Marks::default()
        };
        let score = sheet(
            vec![vec![
                note(1, vec![pitch(Step::F, -1)], (1, 12), staccato),
                note(
                    2,
                    vec![pitch(Step::C, 0), pitch(Step::G, 0)],
                    (1, 4),
                    Marks::default(),
                ),
            ]],
            Vec::new(),
        );
        let sequence = render(&score, &Interpretation::default()).unwrap();
        assert_eq!(sequence.events.len(), 3, "a chord is an event per note");
        let first = sequence.events[0].keys();
        assert_eq!(first["midinote"], 64, "it sounds an E");
        assert_eq!(
            first["pitches"],
            json!([{"step": "f", "alter": -1, "octave": 4}])
        );
        assert_eq!(first["value"], json!([1, 12]));
        assert_eq!(first["articulations"], json!(["stacc"]));
        assert!(first["sustain"].as_f64().unwrap() < first["dur"].as_f64().unwrap());
        assert_eq!(
            (first["staff"].as_i64(), first["voice"].as_i64()),
            (Some(0), Some(0))
        );
        // the chord's notes share an item, and each has a pitch of its own
        let spelled: Vec<&str> = sequence.events[1..]
            .iter()
            .map(|e| e.data.0["pitches"][0]["step"].as_str().unwrap())
            .collect();
        assert_eq!(spelled, vec!["c", "g"]);
        let section = sequence.notation.as_ref().unwrap();
        assert_eq!(section["items"], json!([[1, 1], [2, 2], [3, 2]]));
        assert_eq!(section["key"], "C");
        assert_eq!(section["staves"], json!([{"clef": "G2", "voices": 1}]));
        // every id is the sequence's own, and none is handed out twice
        assert_eq!(sequence.next_id, 3);
    }

    #[test]
    fn a_slur_that_joins_is_heard_as_one_line_and_one_that_attacks_is_not() {
        let slurred = |join: Option<bool>| {
            let score = sheet(
                vec![vec![plain(1), plain(2), plain(3)]],
                vec![Spanner {
                    kind: "slur".into(),
                    from: 1,
                    to: 3,
                    join,
                    ratio: None,
                }],
            );
            render(&score, &Interpretation::default()).unwrap()
        };
        let joins = |sequence: &EventSequence| -> Vec<Option<u64>> {
            sequence
                .events
                .iter()
                .map(|e| e.keys().get("joins").and_then(Value::as_u64))
                .collect()
        };
        let joined = slurred(Some(true));
        assert_eq!(joins(&joined), vec![None, Some(1), Some(2)]);
        assert_eq!(
            joined.notation.as_ref().unwrap()["spanners"][0]["join"],
            json!(true)
        );
        for join in [Some(false), None] {
            let attacked = slurred(join);
            assert_eq!(joins(&attacked), vec![None, None, None], "{join:?}");
        }
        // and the page read back says it again
        let read = crate::events::transcription::read(
            &joined,
            &crate::events::transcription::Transcription::default(),
            &Interpretation::default(),
        )
        .unwrap();
        assert_eq!(read.sheet.spanners[0].join, Some(true));
    }

    #[test]
    fn a_tie_is_one_event_of_the_whole_written_length() {
        let tied = Item::Note {
            id: 1,
            pitches: vec![pitch(Step::C, 0)],
            dur: Ratio::new(1, 4),
            tie: true,
            marks: Marks::default(),
        };
        let score = sheet(vec![vec![tied, plain(2), plain(3)]], Vec::new());
        let sequence = render(&score, &Interpretation::default()).unwrap();
        assert_eq!(sequence.events.len(), 2, "the tied pair attacks once");
        let first = sequence.events[0].keys();
        assert_eq!(first["value"], json!([1, 2]), "two quarters, a half");
        assert_eq!(first["dur"], 2.0);
        assert!(first.get("tie").is_none(), "the chain ended inside it");
    }

    #[test]
    fn a_voice_is_a_channel_and_a_staffs_dynamic_is_a_lane_of_each() {
        let forte = Marks {
            dynamic: Some("f".into()),
            ..Marks::default()
        };
        let piano = Marks {
            dynamic: Some("p".into()),
            ..Marks::default()
        };
        // two voices on one staff; a crescendo from p to f over the first
        let score = sheet(
            vec![
                vec![
                    note(1, vec![pitch(Step::C, 0)], (1, 4), piano),
                    plain(2),
                    note(3, vec![pitch(Step::C, 0)], (1, 4), forte),
                ],
                vec![plain(4), plain(5), plain(6)],
            ],
            vec![Spanner {
                kind: "crescendo".into(),
                from: 1,
                to: 3,
                join: None,
                ratio: None,
            }],
        );
        let sequence = render(&score, &Interpretation::default()).unwrap();
        let channel = |id: u64| {
            let event = sequence.events.iter().find(|e| {
                sequence.notation.as_ref().unwrap()["items"]
                    .as_array()
                    .unwrap()
                    .contains(&json!([e.id, id]))
            });
            event.unwrap().data.0["channel"].as_i64().unwrap()
        };
        assert_eq!((channel(1), channel(4)), (0, 1));
        // the level of the staff, on both of its channels, as one group
        assert_eq!(sequence.automation.len(), 2);
        for (lane, channel) in sequence.automation.iter().zip([0, 1]) {
            let target = &lane.target.0;
            assert_eq!(CurveKind::of(target), CurveKind::Cc(11));
            assert_eq!(target["channel"], channel);
            assert_eq!(target["group"], "staff 1");
            // a ramp from p to f, at the velocities of the two
            let said: Vec<(f64, f64)> = lane.points.iter().map(|p| (p.at.0, p.value)).collect();
            assert_eq!(said, vec![(0.0, 49.0), (2.0, 96.0)]);
            assert!(lane.points[0].data.is_empty(), "the first stretch ramps");
            assert_ne!(lane.id.0, 0, "a lane has an identity of the sequence's");
        }
        // the hairpin's two ends are events now
        let spanner = &sequence.notation.as_ref().unwrap()["spanners"][0];
        assert_eq!(spanner["kind"], "crescendo");
        assert_eq!(
            (channel_of_event(&sequence, spanner["from"].as_u64().unwrap())),
            0
        );
        assert_eq!(sequence.midi, Some(MidiSpec::Midi1));
        // heard in the attack alone, a dynamic writes no lane
        let attack = Interpretation {
            dynamics_as: DynamicsAs::Attack,
            ..Interpretation::default()
        };
        assert!(render(&score, &attack).unwrap().automation.is_empty());
    }

    fn channel_of_event(sequence: &EventSequence, id: u64) -> i64 {
        sequence
            .events
            .iter()
            .find(|e| e.id == id)
            .and_then(|e| e.data.0["channel"].as_i64())
            .expect("an event")
    }

    #[test]
    fn a_staff_with_one_voice_has_its_lane_and_no_group() {
        let forte = Marks {
            dynamic: Some("f".into()),
            ..Marks::default()
        };
        let score = sheet(
            vec![vec![
                note(1, vec![pitch(Step::C, 0)], (1, 4), forte),
                plain(2),
            ]],
            Vec::new(),
        );
        let sequence = render(&score, &Interpretation::default()).unwrap();
        assert_eq!(sequence.automation.len(), 1);
        let target = &sequence.automation[0].target.0;
        assert!(target.get("group").is_none());
        // a level that steps holds its value: the point says so
        assert_eq!(
            sequence.automation[0].points[0].data.0["shape"],
            json!(SHAPE_HOLD)
        );
    }
}
