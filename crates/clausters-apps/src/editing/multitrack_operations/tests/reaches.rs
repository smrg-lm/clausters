//! **What an edit says it reaches, checked against making everything**
//! (`clausters_document::multitrack::reach::Reach`): a window and an engine
//! told only what each edit reaches hold what they would hold made whole.

use super::*;
use clausters_document::multitrack::edit::{MultitrackIntent, payload};
use clausters_document::multitrack::parameters::Parameter;
use clausters_document::multitrack::{ChainOwner, Multitrack};
use clausters_editing::conversation::{Answer, Correction};
use clausters_editing::instance::Op;

/// A window onto source 1, `at` and `length` in seconds.
fn box_of(id: u64, at: f64, length: f64, start: f64) -> Value {
    json!({"id": id, "position": at, "length": length,
        "content": {"fill": "window", "window": {"start": start, "duration": length,
            "source": {"source": 1, "lifetime": "session", "generation": 0}}}})
}

/// `value` with the fields of `more` over its own.
fn with(mut value: Value, more: Value) -> Value {
    let fields = more.as_object().expect("fields").clone();
    value.as_object_mut().expect("an object").extend(fields);
    value
}

/// A curve over `port` through `points`, drawn.
fn curve(id: u64, port: &str, points: Value) -> Value {
    let points: Vec<Value> = points
        .as_array()
        .expect("points")
        .iter()
        .map(|p| json!({"at": p[0], "value": p[1], "data": {"shape": 1}}))
        .collect();
    let target = match port.rsplit_once('/') {
        Some((owner, port)) => json!({"owner": owner, "port": port}),
        None => json!({"port": port}),
    };
    json!({"id": id, "target": target, "points": points, "visible": true})
}

/// **A multitrack that has one of each thing an edit names**, and the curves,
/// the routing and the silences by which an edit of one reaches another.
fn every_thing() -> Value {
    let verb = |id: u64| json!({"id": id, "def": "verb", "values": {"room": 0.3}});
    let faded = json!({"length": 0.05, "shape": 1, "curve": 0.0});
    // a box that each list of boxes names, so two that pass say it in all
    let marked = |id: u64, at: f64, curve_id: u64| {
        let mut held = box_of(id, at, 0.5, 0.0);
        held["content"]["loop"] = json!(true);
        let hidden = json!({"visible": false, "enabled": false});
        with(
            held,
            json!({"color": "#112233", "lock": {"length": true}, "snap": 0.1,
            "matrix": [1, 0],
            "automation": [with(curve(curve_id, "gain", json!([])), hidden)]}),
        )
    };
    json!({
        "tracks": [
            {"id": 10, "name": "one", "level": 0.8, "channels": 1,
             "take_lanes": [
                {"id": 11, "regions": [
                    with(box_of(12, 0.0, 0.5, 0.0), json!({"fade_in": faded, "level": 0.7,
                        "automation": [curve(70, "gain", json!([[0.0, 0.2], [0.5, 0.9]]))],
                        "effects": [verb(1)]})),
                    with(box_of(13, 1.0, 0.5, 0.0), json!({"fade_out": faded,
                        "automation": [curve(71, "gain", json!([])), curve(72, "pan", json!([]))]})),
                    box_of(16, 2.0, 0.5, 0.0), box_of(17, 2.5, 0.5, 0.5),
                    marked(18, 4.0, 74), marked(19, 4.6, 75),
                ]},
                {"id": 14, "regions": [box_of(15, 0.0, 0.5, 1.0)]}],
             "automation": [curve(20, "pan", json!([[0.0, -0.5], [4.0, 0.5]])),
                            curve(21, "gain", json!([])), curve(22, "mute", json!([])),
                            curve(23, "fx/1/room", json!([])),
                            curve(24, "send/1/gain", json!([]))],
             "effects": [verb(1), {"id": 2, "def": "verb", "bypass": true}],
             "sends": [{"id": 1, "to": 40, "level": 0.5}]},
            {"id": 30, "name": "notes", "take_lanes": [{"id": 31, "regions": [
                {"id": 32, "position": 0.0, "length": 1.0,
                 "automation": [curve(33, "gain", json!([]))], "content": {"fill": "window",
                    "window": {"start": 0.0, "duration": 1.0,
                        "source": {"source": 2, "lifetime": "session", "generation": 0}}}}]}]},
            {"id": 35, "name": "folder", "children": [36], "folder": true},
            {"id": 36, "name": "inside", "take_lanes": [{"id": 37, "regions": [
                box_of(38, 0.5, 0.5, 0.0)]}]},
            {"id": 41, "name": "return", "feed": {"bus": 40}},
        ],
        "buses": [{"id": 40, "name": "verb", "channels": 2}],
        "links": [{"id": 50, "members": [10, 30], "mix": ["gain", "mute", "solo"],
                   "edit": ["selection"], "relative": true, "active": true}],
        "master": {"level": 0.9, "effects": [verb(1)],
                   "automation": [curve(60, "gain", json!([[0.0, 1.0], [4.0, 0.5]])),
                                  curve(61, "pan", json!([]))]},
        "markers": [{"id": 80, "at": 1.0, "name": "a"}],
        "sections": [{"id": 81, "name": "verse", "span": {"start": 0.0, "end": 1.0}}],
        "snapshots": [],
        "channels": 2,
    })
}

/// **Every parameter of `mt`**, each holder's ports, and a value that is not
/// the one it has.
fn every_parameter(mt: &Multitrack) -> Vec<(Parameter, f64)> {
    let mut holders = vec![ChainOwner::Master];
    holders.extend(mt.tracks.iter().map(|t| ChainOwner::Track(t.id)));
    holders.extend(mt.regions().map(|r| ChainOwner::Region(r.id)));
    let mut out = Vec::new();
    for holder in holders {
        for port in ["gain", "pan", "width", "mute"] {
            out.push(Parameter::strip(holder, port));
        }
        for effect in mt.chain(holder).into_iter().flatten() {
            out.push(Parameter::effect(holder, effect.id, "room"));
        }
        if let ChainOwner::Track(id) = holder {
            for send in &mt.track(id).expect("a track").sends {
                for port in ["gain", "pan", "mute"] {
                    out.push(Parameter::send(id, send.id, port));
                }
            }
        }
    }
    out.into_iter()
        .filter(|parameter| mt.holds(parameter))
        .map(|parameter| {
            let value = match parameter.target.port.as_str() {
                "mute" => 1.0 - mt.value_of(&parameter).unwrap_or(0.0),
                _ => 0.25,
            };
            (parameter, value)
        })
        .collect()
}

/// **The edits checked**, one at least of each kind there is, over
/// [`every_thing`].
fn every_edit(mt: &Multitrack) -> Vec<Value> {
    let mut tracks = serde_json::to_value(&mt.tracks).unwrap();
    tracks[0]["soloed"] = json!(true);
    let solo = json!({"intent": "settracks", "tracks": tracks});
    tracks[0]["soloed"] = json!(false);
    tracks[0]["name"] = json!("renamed");
    tracks.as_array_mut().unwrap().swap(0, 1);
    let mut edits = vec![
        json!({"intent": "seteffects", "owner": {"track": 36}, "effects": [{"id": 1, "def": "echo"}]}),
        solo,
        json!({"intent": "settracks", "tracks": tracks}),
        json!({"intent": "setactivetakelane", "track": 10, "take_lane": 14}),
        json!({"intent": "settakelane", "take_lane": 14, "regions": [box_of(15, 0.5, 0.2, 0.0)]}),
        json!({"intent": "placeregion", "region": 12, "track": 36, "take_lane": 37, "position": 1.5}),
        json!({"intent": "placeregion", "region": 32, "track": 30, "take_lane": 31, "position": 0.5}),
        // past the boxes beside it, past the end of every other, and onto the
        // take lane its track does not play
        json!({"intent": "placeregion", "region": 17, "track": 10, "take_lane": 11, "position": 0.2}),
        json!({"intent": "placeregion", "region": 19, "track": 10, "take_lane": 11, "position": 3.3}),
        json!({"intent": "placeregion", "region": 16, "track": 10, "take_lane": 11, "position": 9.0}),
        json!({"intent": "placeregion", "region": 16, "track": 10, "take_lane": 14, "position": 2.0}),
        json!({"intent": "placeregion", "region": 15, "track": 10, "take_lane": 14, "position": 0.7}),
        json!({"intent": "trimregion", "region": 13, "position": 1.1, "length": 0.3}),
        json!({"intent": "trimregion", "region": 12, "position": 0.1, "length": 0.2}),
        // read at another speed, around, from elsewhere and from another source
        json!({"intent": "trimregion", "region": 17, "position": 2.5, "length": 0.5, "content":
               with(box_of(17, 0.0, 0.5, 0.3)["content"].clone(),
                    json!({"playrate": 0.5, "loop": true}))}),
        json!({"intent": "trimregion", "region": 38, "position": 0.0, "length": 0.5, "content":
               {"fill": "window", "window": {"start": 0.0, "duration": 0.5,
                "source": {"source": 2, "lifetime": "session", "generation": 0}}}}),
        json!({"intent": "splitregion", "region": 12, "at": 0.25, "left": 12, "right": 90}),
        json!({"intent": "joinregions", "regions": [16, 17], "into": 16}),
        json!({"intent": "faderegion", "region": 12,
               "fade_out": {"length": 0.1, "shape": 1, "curve": 0.0}}),
        json!({"intent": "setmarker", "marker": 82, "at": 2.0, "name": "b"}),
        json!({"intent": "setmarker", "marker": 80, "at": 0.5, "name": "a", "color": "#ff0000"}),
        json!({"intent": "removemarker", "marker": 80}),
        json!({"intent": "setrange", "range": "loop", "span": {"start": 0.0, "end": 1.0}}),
        json!({"intent": "setrange", "range": "punch", "span": {"start": 0.0, "end": 1.0}}),
        json!({"intent": "settempomap", "tempo": [{"at": 0.0, "tempo": 1.5}]}),
        json!({"intent": "setmetermap", "meter": [{"at": 0.0, "beats": 3, "unit": 4}]}),
        json!({"intent": "setdefaults", "defaults":
               {"fade": {"length": 0.02, "shape": 1, "curve": 0.0}, "crossfade": true}}),
        json!({"intent": "seteffects", "owner": {"track": 30},
               "effects": [{"id": 1, "def": "verb", "values": {"room": 0.6}}]}),
        json!({"intent": "seteffects", "owner": "master", "effects": []}),
        json!({"intent": "setbuses", "buses": [{"id": 40, "name": "verb", "channels": 1}]}),
        json!({"intent": "setchannels", "channels": 1}),
        json!({"intent": "setcomment", "track": mt.tracks[0].id, "comment": "one\ntwo"}),
        json!({"intent": "setmaster", "master": {"level": 0.4, "pan": 0.2}}),
        json!({"intent": "setlinks", "links": []}),
        json!({"intent": "setsections", "sections":
               [{"id": 83, "name": "end", "span": {"start": 1.0, "end": 2.0}}]}),
        json!({"intent": "setsnapshots", "snapshots": [
            {"id": 84, "name": "mix", "strips": [], "master": {"level": 1.0, "pan": 0.0}}]}),
    ];
    for (parameter, value) in every_parameter(mt) {
        edits.push(json!({"intent": "setparameters",
                          "values": {parameter.to_string(): value}}));
    }
    // the master's are stated with it, whole
    let of_tracks = mt.tracks.iter().flat_map(|t| &t.automation);
    let of_regions = mt.regions().flat_map(|r| &r.automation);
    for curve in of_tracks.chain(of_regions) {
        // a switch's curve only steps
        let shape = i32::from(curve.target.0["port"] != "mute");
        let points = json!([{"at": 0.0, "value": 1.0, "data": {"shape": shape}},
                            {"at": 0.4, "value": 0.0, "data": {"shape": shape}}]);
        edits.push(json!({"intent": "setautomation", "automation": curve.id, "points": points}));
        if !curve.points.is_empty() {
            edits.push(json!({"intent": "setautomation", "automation": curve.id, "points": []}));
        }
        edits.push(
            json!({"intent": "showautomation", "automation": curve.id, "visible": !curve.visible}),
        );
    }
    edits
}

/// **A window as it stands from what it was told**: each widget's props, and
/// what each parameter is worth under its own id, as the host holds them.
#[derive(Debug, Default, Clone, PartialEq)]
struct Window(std::collections::BTreeMap<i64, serde_json::Map<String, Value>>);

impl Window {
    fn told(&mut self, corrections: &[Correction]) {
        for Correction { widget, props } in corrections {
            for (key, value) in props.as_object().expect("props") {
                if key != "params" || !value[0].is_object() {
                    let shown = self.0.entry(*widget).or_default();
                    shown.insert(key.clone(), value.clone());
                    continue;
                }
                // the window's parameters: which there are, and each its own
                let ids: Vec<&Value> = value.as_array().unwrap().iter().map(|p| &p["id"]).collect();
                let shown = self.0.entry(*widget).or_default();
                shown.insert("params".into(), json!(ids));
                for parameter in value.as_array().unwrap() {
                    let id = parameter["id"].as_i64().expect("an id");
                    let mut worth = parameter.as_object().unwrap().clone();
                    worth.retain(|key, _| key != "id" && key != "answers");
                    self.0.entry(id).or_default().extend(worth);
                }
            }
        }
    }

    /// The window as everything made again leaves it.
    fn whole(f: &Fixture) -> Self {
        let mut window = Self::default();
        if let Answer::Push { corrections, .. } = f.editor().clone().resync_all(0) {
            window.told(&corrections);
        }
        window
    }

    /// What it shows that `whole` does not, a line for each.
    fn behind(&self, whole: &Self) -> Vec<String> {
        let mut out = Vec::new();
        for (widget, props) in &whole.0 {
            for (key, value) in props {
                let shown = self.0.get(widget).and_then(|props| props.get(key));
                if shown != Some(value) {
                    out.push(format!("{widget} {key}: {} for {value}", json!(shown)));
                }
            }
        }
        out
    }
}

/// A window and an engine that hear what each edit of `f` reaches.
struct Told {
    window: Window,
    /// What the lane of notes was last given.
    lane: Option<String>,
}

/// The last data of a lane among `ops`.
fn lane(ops: &[Op]) -> Option<String> {
    ops.iter().rev().find_map(|op| match op {
        Op::LaneSet { data, .. } => Some(data.clone()),
        _ => None,
    })
}

impl Told {
    fn new(f: &mut Fixture) -> Self {
        OPS.take();
        f.editing.sound_again(&[f.member], &mut f.ids);
        Self {
            window: Window::whole(f),
            lane: lane(&OPS.take()),
        }
    }

    /// **`intent` by a script**: the intent that puts it back.
    fn lands(&mut self, f: &mut Fixture, intent: &Value) -> Value {
        OPS.take();
        let ran = edit(f, intent.clone());
        let Some(Ok(answer)) = &ran.end else {
            unreachable!("checked by `edit`")
        };
        assert_eq!(answer["applied"], true, "{intent}: {answer}");
        self.hears(f, &ran);
        answer["current"].clone()
    }

    /// **A step of the history**, asked for by the window's key.
    fn steps(&mut self, f: &mut Fixture, verb: &str) {
        OPS.take();
        let before = f.editing.version;
        let ran = f.gesture(39, 90, verb, json!([]));
        assert_ne!(f.editing.version, before, "a step: {:?}", ran.effects);
        self.hears(f, &ran);
    }

    /// What the window is told of `ran`.
    fn hears(&mut self, f: &Fixture, ran: &Ran) {
        for effect in &ran.effects {
            if effect["kind"] == "resync" {
                self.window = Window::whole(f);
            }
            let said = effect["answer"]["corrections"].clone();
            if let Ok(corrections) = serde_json::from_value::<Vec<Correction>>(said) {
                self.window.told(&corrections);
            }
        }
    }

    /// **Nothing is left to say and nothing left to make**, `after` an edit:
    /// what is behind, a line for each.
    fn behind(&mut self, f: &mut Fixture, after: &str) -> Vec<String> {
        let mut out = self.window.behind(&Window::whole(f));
        self.lane = lane(&OPS.take()).or(self.lane.take());
        TAKES.set(0);
        f.editing.sound_again(&[f.member], &mut f.ids);
        let ops = OPS.take();
        let whole = lane(&ops);
        if whole.is_some() && whole != self.lane {
            out.push("the notes: another lane".into());
        }
        self.lane = whole.or(self.lane.take());
        if TAKES.get() != 0 {
            out.push(format!("the takes: {} read late", TAKES.get()));
        }
        for op in ops {
            if !matches!(op, Op::LaneSet { .. }) {
                out.push(format!("the engine: {op:?}"));
            }
        }
        out.into_iter()
            .map(|line| format!("{after}: {}", line.chars().take(300).collect::<String>()))
            .collect()
    }
}

/// [`every_thing`] open in a window whose panels are shown, and heard.
fn opened() -> Fixture {
    let mut f = Fixture::at_rate(48_000.0);
    let mut notes = Source::file("", Lifetime::Session);
    let mut sequence = clausters_document::EventSequence::from_midi(
        480,
        &[
            (0, vec![0xC0, 5]),
            (0, vec![0x90, 64, 100]),
            (240, vec![0x80, 64, 0]),
        ],
        &[],
    )
    .unwrap();
    sequence.midi = None;
    notes.location = clausters_document::file::Location::Events {
        sequence: Box::new(sequence),
    };
    let wave = Source::file("wave.wav", Lifetime::Session);
    f.open_with("every", vec![(1, wave), (2, notes)]);
    f.windowed(true);
    *f.editor().multitrack() = serde_json::from_value(every_thing()).expect("a multitrack");
    for (seq, panel) in [
        "mixer",
        "effects",
        "inspector",
        "routing",
        "links",
        "sources",
    ]
    .into_iter()
    .enumerate()
    {
        f.gesture(
            39,
            seq as i64 + 1,
            &format!("toggle_panel:{panel}"),
            json!([]),
        );
    }
    // a track's take lanes are rows of the window
    f.gesture(40, 19, "show_lanes", json!(["10"]));
    assert_eq!(f.editor().lanes_shown().len(), 1);
    // two boxes held: what the inspector says of them is where they agree
    f.gesture(40, 20, "marked", json!(["12", "13"]));
    let editor = f.editor();
    let inspector = editor.inspector_corrections();
    assert!(
        inspector.iter().any(|c| c.props["enabled"] == true),
        "boxes held"
    );
    assert!(!editor.effects_corrections().is_empty());
    assert!(!editor.mixer_corrections().is_empty());
    f
}

/// **Every kind of edit, and what puts it back, leaves a window and an engine
/// told only what it reaches as everything made again leaves them.**
#[test]
fn what_an_edit_reaches_is_all_it_changes() {
    let mut f = opened();
    let mut told = Told::new(&mut f);
    assert_eq!(told.behind(&mut f, "opened"), Vec::<String>::new());
    // a def sent since, which the first edit's chain names
    let mut echo = Engine.defs().swap_remove(0);
    echo["name"] = json!("echo");
    DEFS_SENT.with_borrow_mut(|sent| sent.push(echo));
    let mut kinds = std::collections::BTreeSet::new();
    let mut behind = Vec::new();
    let edits = every_edit(&f.editor().multitrack());
    for intent in edits {
        kinds.insert(intent["intent"].as_str().unwrap().to_string());
        let before = serde_json::to_value(&*f.editor().multitrack()).unwrap();
        let back = told.lands(&mut f, &intent);
        behind.extend(told.behind(&mut f, &intent.to_string()));
        if back.is_null() {
            *f.editor().multitrack() = serde_json::from_value(before).unwrap();
            told = Told::new(&mut f);
            continue;
        }
        told.lands(&mut f, &back);
        behind.extend(told.behind(&mut f, &format!("back from {intent}")));
    }
    assert!(
        behind.is_empty(),
        "{} behind:\n{}",
        behind.len(),
        behind.join("\n")
    );
    // every kind there is, as its reader names them
    let unknown = serde_json::from_value::<MultitrackIntent>(json!({"intent": "?"}));
    let names = unknown.expect_err("no such edit").to_string();
    for name in names.split('`').skip(3).step_by(2) {
        assert!(kinds.contains(name), "no edit of kind {name} is checked");
    }
}

/// **The same as steps of the history**: each edit undone and done again
/// from the window, which hears what the step reaches and no more.
#[test]
fn a_step_of_the_history_reaches_what_its_edits_do() {
    let mut f = opened();
    let mut told = Told::new(&mut f);
    let mut behind = Vec::new();
    let edits = every_edit(&f.editor().multitrack());
    for intent in edits {
        let before = f.editor().multitrack().clone();
        let back = told.lands(&mut f, &intent);
        let after = f.editor().multitrack().clone();
        behind.extend(told.behind(&mut f, &intent.to_string()));
        if back.is_null() {
            *f.editor().multitrack() = before;
            told = Told::new(&mut f);
            continue;
        }
        let same = |f: &Fixture, as_it: &Multitrack| {
            let of = |mt: &Multitrack| {
                let mut mt = mt.clone();
                mt.version = 0;
                serde_json::to_value(mt).unwrap()
            };
            of(&f.editor().multitrack()) == of(as_it)
        };
        told.steps(&mut f, "undo");
        assert!(same(&f, &before), "undone: {intent}");
        behind.extend(told.behind(&mut f, &format!("undone {intent}")));
        told.steps(&mut f, "redo");
        assert!(same(&f, &after), "done again: {intent}");
        behind.extend(told.behind(&mut f, &format!("redone {intent}")));
        told.steps(&mut f, "undo");
        behind.extend(told.behind(&mut f, &format!("undone again {intent}")));
    }
    assert!(
        behind.is_empty(),
        "{} behind:\n{}",
        behind.len(),
        behind.join("\n")
    );
}

/// A roll over `sequence`, drawn by `widget` in the window before it.
fn roll_over(f: &mut Fixture, key: &str, sequence: crate::notes::Shared, widget: i32) -> MemberId {
    let opened: Value = serde_json::from_str(&f.editing.open_notes_in(
        f.member,
        key,
        sequence,
        r#"{"rate": 48000.0}"#,
    ))
    .unwrap();
    let roll = opened["member"].as_u64().unwrap() as MemberId;
    for call in [
        json!({"verb": "window", "widget": widget}),
        json!({"verb": "sync", "window": widget - 1}),
    ] {
        call_json(
            &mut f.editing,
            &json!({"verb": "member", "member": roll, "call": call}).to_string(),
        );
    }
    roll
}

/// **The sequence of source 2 with one of each thing an edit names**, and the
/// joins, the curves and the notes that start together by which an edit of one
/// reaches another.
fn every_note(f: &Fixture) -> crate::notes::Shared {
    let shared = f.editor().sequence(SourceId(2)).expect("held").clone();
    let curve = |id: u64, target: Value| {
        json!({"id": id, "target": target,
               "points": [{"at": 0.0, "value": 0.0}, {"at": 0.5, "value": 1.0}]})
    };
    let note = |id: u64, at: f64, pitch: f64, more: Value| {
        let keys = json!({"midinote": pitch, "sustain": 0.25, "velocity": 90});
        json!({"id": id, "at": at, "data": with(keys, more)})
    };
    let mut bent = note(1, 0.0, 60.0, json!({}));
    bent["automation"] = json!([curve(20, json!({"bend": true}))]);
    let written = json!({
        "events": [
            bent,
            note(2, 0.25, 62.0, json!({"joins": 1})),
            note(3, 0.5, 64.0, json!({"channel": 1})),
            note(4, 0.5, 67.0, json!({})),
            {"id": 5, "at": 0.5, "data": {"type": "osc", "addr": "/cue", "args": [1]}},
            note(6, 0.75, 72.0, json!({})),
        ],
        "automation": [curve(21, json!({"cc": 74, "control": "amp", "channel": 0}))],
        "markers": [{"id": 1, "at": 0.25, "name": "a"}],
        "next_id": 21,
    });
    *shared.lock().unwrap() = serde_json::from_value(written).unwrap();
    shared
}

/// **The edits of a sequence checked**, one at least of each kind there is,
/// over [`every_note`].
fn every_edit_of_notes(held: &clausters_document::EventSequence) -> Vec<Value> {
    let tempo = clausters_core::timing::tempomap::TempoMap::new(1.5);
    let moved = |id: u64, at: f64| {
        let mut event = serde_json::to_value(held.get(id).unwrap()).unwrap();
        event["at"] = json!(at);
        event
    };
    let mut whole = serde_json::to_value(held).unwrap();
    whole["events"].as_array_mut().unwrap().truncate(3);
    let new = json!({"at": 0.5, "data": {"midinote": 70, "sustain": 0.5}});
    #[allow(unused_mut)]
    let mut edits = vec![
        json!({"intent": "move", "id": 3, "at": 0.8}),
        json!({"intent": "move", "id": 1, "at": 0.3}),
        json!({"intent": "move", "id": 5, "at": 0.1}),
        json!({"intent": "set", "id": 4, "key": "midinote", "value": 67.5}),
        json!({"intent": "set", "id": 1, "key": "midinote", "value": 59}),
        json!({"intent": "set", "id": 4, "key": "sustain", "value": 0.4}),
        json!({"intent": "keys", "id": 6, "data": {"midinote": 50, "velocity": 20, "dur": 0.1}}),
        json!({"intent": "add", "event": new}),
        json!({"intent": "remove", "id": 1}),
        json!({"intent": "remove", "id": 5}),
        json!({"intent": "writeevents", "events": [moved(4, 0.1), new], "without": [3]}),
        json!({"intent": "setevents", "events": [moved(2, 0.6), moved(1, 0.0)]}),
        json!({"intent": "tempo", "tempo_map": tempo}),
        json!({"intent": "markers", "markers": [[0.5, "b"]]}),
        json!({"intent": "automation", "automation": {"id": 0, "target": {"cc": 7},
               "points": [{"at": 0.0, "value": 10.0}]}}),
        json!({"intent": "removeautomation", "curve": 21}),
        json!({"intent": "eventautomation", "id": 4, "automation":
               {"id": 0, "target": {"pressure": true}, "points": [{"at": 0.0, "value": 0.5}]}}),
        json!({"intent": "removeeventautomation", "id": 1, "curve": 20}),
        json!({"intent": "midi", "midi": "2.0"}),
        json!({"intent": "automationtoevents", "curve": 21}),
        json!({"intent": "eventstoautomation", "target": {"bend": true}, "channel": 0}),
        json!({"intent": "setparts", "parts": [{"name": "one", "channels": [0]}]}),
        json!({"intent": "setreading", "reading": {"meter": "3/4"}}),
        json!({"intent": "setmeters", "meters": [{"measure": 1, "count": 3, "unit": 4}]}),
        json!({"intent": "join", "ids": [4, 6]}),
        json!({"intent": "split", "ids": [1], "at": 0.1}),
        json!({"intent": "unjoin", "ids": [2]}),
        json!({"intent": "amend", "events": {"gone": [6]}, "midi": "2.0"}),
        json!({"intent": "restore", "sequence": whole}),
    ];
    #[cfg(feature = "notation")]
    edits.extend([
        json!({"intent": "realize"}),
        json!({"intent": "tonotation", "reading": {"meter": "3/4"}}),
    ]);
    edits
}

/// **A step that changes the crossing the crossfade's panel shows puts its
/// view on it**, though the window is asked for whole after the step and the
/// corrections made with it are dropped: the picture made then states the view.
#[test]
fn a_step_back_to_a_crossing_puts_the_panel_s_view_on_it() {
    let mut f = opened();
    let crossed = json!({"tracks": [{"id": 10, "take_lanes": [{"id": 11, "regions": [
        box_of(12, 0.0, 2.0, 0.0), box_of(13, 1.0, 2.0, 0.0)]}]}]});
    *f.editor().multitrack() = serde_json::from_value(crossed).expect("a multitrack");
    f.gesture(40, 30, "marked", json!(["12"]));
    f.gesture(39, 31, "toggle_panel:crossfade", json!([]));
    f.editor().clone().window(40, 41);
    let boxes = f.windowed(true)["crossfade:boxes"];
    // the window asked for whole, as the host does after such a step
    let whole = |f: &mut Fixture| {
        let Some(Member::Multitrack(editor)) = f.editing.member_mut(f.member) else {
            panic!("a multitrack")
        };
        let Answer::Push { corrections, .. } = editor.resync_all(0) else {
            panic!("a window drawn whole")
        };
        let its = corrections
            .into_iter()
            .find(|c| c.widget == i64::from(boxes));
        let props = its.expect("the two boxes").props;
        [props["view_start"].clone(), props["view_len"].clone()]
    };
    whole(&mut f);
    let split = json!({"intent": "splitregion", "region": 12, "at": 1.5, "left": 12, "right": 90});
    let split = edit(&mut f, split);
    assert!(
        matches!(&split.end, Some(Ok(said)) if said["applied"] == true),
        "{:?}",
        split.end
    );
    whole(&mut f);
    let undone = f.gesture(39, 32, "undo", json!([]));
    assert!(undone.effects.iter().any(|e| e["kind"] == "resync"));
    // a second of crossing with half a second around it
    let wide = [json!(0.5 * 48_000.0), json!(2.0 * 48_000.0)];
    assert_eq!(whole(&mut f), wide);
    assert_eq!(
        whole(&mut f),
        [Value::Null, Value::Null],
        "told, the reader's"
    );
}

/// The multitrack's window and those of `rolls`, each drawn whole.
fn whole_of(f: &Fixture, rolls: &[MemberId]) -> Window {
    let mut window = Window::whole(f);
    for roll in rolls {
        let Some(Member::Notes(editor)) = f.editing.member(*roll) else {
            panic!("a roll")
        };
        // a copy, which leaves what the window was told as it was
        if let Answer::Push { corrections, .. } = editor.clone().resync_all(0) {
            window.told(&corrections);
        }
    }
    window
}

/// **Every kind of edit of a sequence, by a script and as steps of the history
/// asked for in each window over it, leaves the windows and what plays the
/// notes as everything made again leaves them.** None is drawn whole, the one a
/// script edits through no more than the others, and a roll over another
/// sequence hears the version alone.
#[test]
fn an_edit_of_a_sequence_tells_who_shows_it() {
    let mut f = opened();
    let sequence = every_note(&f);
    let first = roll_over(&mut f, "sequence:2", sequence.clone(), 180);
    let second = roll_over(&mut f, "sequence:2", sequence.clone(), 280);
    let other = roll_over(&mut f, "another", Default::default(), 380);
    // one with what a window may show beside the roll
    for panel in ["events", "display", "tempo"] {
        let asked = json!({"verb": "event", "addr": "/gui_event",
            "args": [179, 1, f.editing.version, format!("toggle_panel:{panel}")]});
        f.editing
            .start(first, &asked, None, &mut f.disk, &mut f.ids);
    }
    let rolls = [first, second, other];
    f.editing.sound_again(&[f.member], &mut f.ids);
    let mut window = whole_of(&f, &rolls);
    let mut behind = Vec::new();
    let mut kinds = std::collections::BTreeSet::new();
    let start = sequence.lock().unwrap().clone();
    let uncounted = |sequence: &crate::notes::Shared| {
        let mut held = sequence.lock().unwrap().clone();
        held.next_id = 0;
        held
    };
    let edits = every_edit_of_notes(&start);
    for intent in edits {
        kinds.insert(intent["intent"].as_str().unwrap().to_string());
        let before = uncounted(&sequence);
        OPS.take();
        let script = json!({"verb": "handle", "versioned": true, "label": "a script's",
            "call": {"verb": "apply", "intent": intent, "inverse": false}});
        // the multitrack's window, then a roll's
        let key = |widget: i32, verb: &str| json!({"verb": "event", "addr": "/gui_event", "args": [widget, 91, null, verb]});
        let turns = [
            (first, script),
            (second, json!({"verb": "undo"})),
            (first, key(179, "redo")),
            (f.member, key(39, "undo")),
            (f.member, key(39, "redo")),
            (second, key(279, "undo")),
        ];
        let mut after = None;
        for (turn, (member, mut asked)) in turns.into_iter().enumerate() {
            let from = f.editing.version;
            if asked["args"].is_array() {
                asked["args"][2] = json!(from);
            }
            let ran = f
                .editing
                .start(member, &asked, None, &mut f.disk, &mut f.ids);
            let at = format!("{intent}, turn {turn}");
            assert!(matches!(ran.end, Some(Ok(_))), "{at}: {:?}", ran.end);
            assert_ne!(f.editing.version, from, "{at}");
            if turn == 0 {
                let answer = ran.end.as_ref().unwrap().as_ref().unwrap();
                assert_eq!(answer["answer"]["applied"], true, "{at}");
                assert!(answer["answer"].get("current").is_none(), "not asked for");
                assert_eq!(answer["from"], from);
                assert_eq!(answer["version"], f.editing.version);
                after = Some(uncounted(&sequence));
            }
            // where each step leaves it
            let stands = if turn % 2 == 0 {
                after.as_ref()
            } else {
                Some(&before)
            };
            assert_eq!(Some(&uncounted(&sequence)), stands, "{at}");
            for effect in &ran.effects {
                assert_ne!(effect["kind"], "resync", "{at}");
                let said = effect["answer"]["corrections"].clone();
                let said = serde_json::from_value::<Vec<Correction>>(said).unwrap_or_default();
                for correction in &said {
                    assert!(correction.widget < 379, "{at}: {correction:?}");
                    // the multitrack's picture is told its notes alone
                    if correction.widget == 40 {
                        let props = correction.props.as_object().unwrap();
                        assert!(props.keys().eq(["notes"]), "{at}: {props:?}");
                    }
                }
                window.told(&said);
            }
            let stale = window.behind(&whole_of(&f, &rolls));
            behind.extend(stale.into_iter().map(|line| format!("{at}: {line}")));
            // what its boxes play, the graphs its curves play through among
            // it, and nothing else of the multitrack
            let ops = OPS.take();
            for op in &ops {
                let said = format!("{op:?}");
                let of_notes = !said.contains("\"mt/") || said.contains("mt/notes/");
                assert!(of_notes, "{at}: {said}");
            }
            f.editing.sound_again(&[f.member], &mut f.ids);
            let again = OPS.take();
            if lane(&ops) != lane(&again) {
                behind.push(format!("{at}: the notes are another lane"));
            }
        }
    }
    assert!(
        behind.is_empty(),
        "{} behind:\n{}",
        behind.len(),
        behind.join("\n")
    );
    // every kind there is, as its reader names them
    let unknown =
        serde_json::from_value::<clausters_document::EventsIntent>(json!({"intent": "?"}));
    let names = unknown.expect_err("no such edit").to_string();
    for name in names.split('`').skip(3).step_by(2) {
        let page = !cfg!(feature = "notation") && matches!(name, "realize" | "tonotation");
        assert!(
            page || kinds.contains(name),
            "no edit of kind {name} is checked"
        );
    }
    // and a call with no ask for it is answered as the handle answers
    let asked = json!({"verb": "handle", "call": {"verb": "len"}});
    let ran = f
        .editing
        .start(first, &asked, None, &mut f.disk, &mut f.ids);
    assert_eq!(
        ran.end.unwrap().unwrap(),
        json!({ "len": start.events.len() })
    );
}

/// **A hand's edit on the roll leaves every window as it would be drawn
/// whole**, and is answered with what the hand did not draw: nothing for a note
/// moved where no other is passed, the ids for one it made, and what stands by
/// the notes' places for one it took away or past another.
#[test]
fn a_hand_on_a_roll_is_told_what_it_did_not_draw() {
    let mut f = opened();
    let sequence = every_note(&f);
    let roll = roll_over(&mut f, "sequence:2", sequence.clone(), 180);
    let second = roll_over(&mut f, "sequence:2", sequence, 280);
    f.editing.sound_again(&[f.member], &mut f.ids);
    let mut window = whole_of(&f, &[roll, second]);
    let mut behind = Vec::new();
    // each the rows the hand leaves, with `*` for what it is told of the roll
    type Hand = fn(&mut Vec<[f64; 6]>);
    let hands: [(&str, Hand, &[&str]); 7] = [
        ("a pitch", |rows| rows[3][3] = 66.0, &[]),
        ("a length", |rows| rows[4][2] += 6000.0, &[]),
        ("a velocity", |rows| rows[2][4] = 40.0, &[]),
        ("a bent note's pitch", |rows| rows[0][3] = 61.0, &["lines"]),
        (
            "a note made",
            |rows| rows.push([0.0, 38400.0, 4800.0, 55.0, 80.0, 0.0]),
            &["joins", "note_ids", "notes"],
        ),
        (
            "one passed",
            |rows| rows[3][1] = 1200.0,
            &["joins", "note_ids", "notes"],
        ),
        (
            "one taken away",
            |rows| {
                rows.remove(0);
            },
            &["joins", "layers", "lines", "points"],
        ),
    ];
    for (what, hand, told) in hands {
        let held = window.0[&180].clone();
        let number = |value: &Value| value.as_f64().expect("a number");
        let ids = held["note_ids"].as_array().unwrap().iter().map(number);
        let notes: Vec<f64> = held["notes"]
            .as_array()
            .unwrap()
            .iter()
            .map(number)
            .collect();
        let mut rows: Vec<[f64; 6]> = ids
            .zip(notes.chunks(5))
            .map(|(id, n)| [id, n[0], n[1], n[2], n[3], n[4]])
            .collect();
        hand(&mut rows);
        // the roll draws what the hand left
        let shown = window.0.get_mut(&180).unwrap();
        let ids: Vec<u64> = rows.iter().map(|row| row[0] as u64).collect();
        shown.insert("note_ids".into(), json!(ids));
        let notes: Vec<f64> = rows.iter().flat_map(|row| row[1..].to_vec()).collect();
        shown.insert("notes".into(), json!(notes));
        let mut args = vec![
            json!(180),
            json!(7),
            json!(f.editing.version),
            json!("notes"),
        ];
        args.extend(rows.iter().flatten().map(|v| json!(v)));
        let asked = json!({"verb": "event", "addr": "/gui_event", "args": args});
        let before = f.editing.version;
        let ran = f.editing.start(roll, &asked, None, &mut f.disk, &mut f.ids);
        assert_ne!(f.editing.version, before, "{what}: {ran:?}");
        let mut said_of_it = std::collections::BTreeSet::new();
        for effect in &ran.effects {
            let said = effect["answer"]["corrections"].clone();
            let said = serde_json::from_value::<Vec<Correction>>(said).unwrap_or_default();
            for correction in said.iter().filter(|c| c.widget == 180) {
                said_of_it.extend(correction.props.as_object().unwrap().keys().cloned());
            }
            window.told(&said);
        }
        assert!(said_of_it.iter().eq(told.iter()), "{what}: {said_of_it:?}");
        for line in window.behind(&whole_of(&f, &[roll, second])) {
            behind.push(format!("{what}: {line}"));
        }
    }
    assert!(behind.is_empty(), "behind:\n{}", behind.join("\n"));
}

/// **A script's block over an open window is one entry, told and heard
/// once**: each edit is answered with its two directions and tells nobody, and
/// the `record` that closes the block leaves the windows as drawn whole. One
/// undo walks all of it back, and one redo makes the same notes again.
#[test]
fn a_block_of_a_script_is_told_once() {
    let mut f = opened();
    let sequence = every_note(&f);
    let roll = roll_over(&mut f, "sequence:2", sequence.clone(), 180);
    f.editing.sound_again(&[f.member], &mut f.ids);
    let mut window = whole_of(&f, &[roll]);
    let before = sequence.lock().unwrap().events.clone();
    OPS.take();
    let mut legs = Vec::new();
    let mut start = |f: &mut Fixture, asked: Value| {
        let ran = f.editing.start(roll, &asked, None, &mut f.disk, &mut f.ids);
        for effect in &ran.effects {
            let said = effect["answer"]["corrections"].clone();
            window.told(&serde_json::from_value::<Vec<Correction>>(said).unwrap_or_default());
        }
        (ran.effects.len(), ran.end.unwrap().unwrap())
    };
    for intent in [
        json!({"intent": "set", "id": 4, "key": "midinote", "value": 68}),
        json!({"intent": "add", "event": {"at": 0.1, "data": {"midinote": 50, "sustain": 0.1}}}),
        json!({"intent": "remove", "id": 1}),
    ] {
        let asked = json!({"verb": "handle", "record": false,
            "call": {"verb": "apply", "intent": intent}});
        let (told, answer) = start(&mut f, asked);
        assert_eq!(told, 0, "{intent}");
        legs.push(json!({"forward": answer["forward"], "backward": answer["current"]}));
    }
    assert!(OPS.take().is_empty(), "nothing heard inside the block");
    let recorded = json!({"verb": "handle", "label": "a block",
        "call": {"verb": "record", "legs": legs}});
    start(&mut f, recorded);
    let sets = OPS.take();
    let sets = sets.iter().filter(|op| matches!(op, Op::LaneSet { .. }));
    assert_eq!(sets.count(), 1, "heard once by the multitrack");
    let after = sequence.lock().unwrap().events.clone();
    assert_ne!(after, before);
    start(&mut f, json!({"verb": "undo"}));
    assert_eq!(sequence.lock().unwrap().events, before);
    start(&mut f, json!({"verb": "redo"}));
    assert_eq!(sequence.lock().unwrap().events, after, "the ids it gave");
    assert_eq!(window.behind(&whole_of(&f, &[roll])), Vec::<String>::new());
}

/// **A step asked for in a roll's window is heard by the multitrack it goes
/// through**, and by nothing else: the level put back is one set, and the roll
/// is told the version alone.
#[test]
fn a_step_from_a_roll_is_heard_by_the_multitrack() {
    let mut f = opened();
    let sequence = f.editor().sequence(SourceId(2)).expect("held").clone();
    let roll = roll_over(&mut f, "sequence:2", sequence, 180);
    f.editing.sound_again(&[f.member], &mut f.ids);
    for by_script in [false, true] {
        edit(
            &mut f,
            json!({"intent": "setparameters", "values": {"track/36/gain": 0.25}}),
        );
        OPS.take();
        TAKES.set(0);
        let asked = if by_script {
            json!({"verb": "undo"})
        } else {
            json!({"verb": "event", "addr": "/gui_event",
                "args": [179, 91, f.editing.version, "undo"]})
        };
        let ran = f.editing.start(roll, &asked, None, &mut f.disk, &mut f.ids);
        let level = f.editor().multitrack().tracks[3].level;
        assert_eq!(level, 1.0, "{ran:?}");
        let ops = OPS.take();
        assert_eq!(TAKES.get(), 0);
        assert!(
            matches!(ops.as_slice(), [Op::Set { ports, .. }] if ports.len() == 1),
            "the one set: {ops:?}"
        );
        let said = json!(ran.effects).to_string();
        assert!(!said.contains(r#""notes""#), "no note moved: {said}");
        assert!(!said.contains("resync"), "the roll as it was: {said}");
        let id = f.editor().parameter("track/36/gain");
        assert!(
            said.contains(&format!(r#""widget":{id}"#)),
            "the multitrack's window is told: {said}"
        );
    }
}

/// **A box moved says what moved and no more**: nothing of a hand's move, which
/// the window drew; the boxes alone of a script's and of an undo; and the fades
/// beside them of a trim. None says what a parameter is worth.
#[test]
fn a_box_moved_says_that_the_boxes_moved() {
    let mut f = opened();
    f.editing.sound_again(&[f.member], &mut f.ids);
    let said = |ran: &Ran| -> std::collections::BTreeSet<String> {
        assert!(ran.effects.iter().all(|e| e["kind"] != "resync"), "{ran:?}");
        ran.effects
            .iter()
            .filter_map(|e| e["answer"]["corrections"].as_array())
            .flatten()
            .filter(|c| c["widget"] == 40 || c["widget"] == 39)
            .flat_map(|c| c["props"].as_object().expect("props").keys().cloned())
            .collect()
    };
    let names = |names: &[&str]| names.iter().map(|n| n.to_string()).collect();
    let mut rows = f.editor().picture(40)["clips"].clone();
    let at = rows.as_array().unwrap().iter().position(|v| v == "38");
    let at = at.expect("the box") + 2;
    rows[at] = json!(rows[at].as_f64().unwrap() + 4800.0);
    let ran = f.gesture(40, 50, "clips", rows);
    assert_eq!(said(&ran), names(&[]));
    let ran = f.gesture(39, 51, "undo", json!([]));
    assert_eq!(said(&ran), names(&["clips"]));
    let ran = edit(
        &mut f,
        json!({"intent": "placeregion", "region": 38, "track": 36, "take_lane": 37, "position": 0.6}),
    );
    assert_eq!(said(&ran), names(&["clips"]));
    let ran = edit(
        &mut f,
        json!({"intent": "trimregion", "region": 38, "position": 0.6, "length": 0.3}),
    );
    assert_eq!(said(&ran), names(&["clips", "points"]));
    assert_eq!(f.editor().multitrack().tracks[3].id.0, 36);
}

/// **The same by a verb**, whose window drew nothing either: each edit landed
/// as a verb's lands, and put back.
#[test]
fn what_a_verb_changes_its_window_is_told() {
    let mut f = opened();
    let mut behind = Vec::new();
    let edits = every_edit(&f.editor().multitrack());
    for intent in edits {
        let before = f.editor().multitrack().clone();
        let mut window = Window::whole(&f);
        let composed = f.editor().panels_layout();
        let read: MultitrackIntent = serde_json::from_value(intent.clone()).unwrap();
        let Some(Member::Multitrack(editor)) = f.editing.member_mut(f.member) else {
            panic!()
        };
        let mut out = crate::multitrack::editor::Outcome::default();
        let (refused, corrections) = editor.edited(vec![payload(&read).0], "edit".into(), &mut out);
        assert_eq!(refused, None, "{intent}");
        window.told(&corrections);
        if let Answer::Push { corrections, .. } = editor.settle(0) {
            window.told(&corrections);
        }
        let mut whole = Window::whole(&f);
        // a widget a panel of other rows adds comes with the window composed
        // again, which the run asks for and this turn does not
        if f.editor().panels_layout() != composed {
            whole.0.retain(|widget, _| window.0.contains_key(widget));
        }
        for line in window.behind(&whole) {
            behind.push(format!(
                "{intent}: {}",
                line.chars().take(300).collect::<String>()
            ));
        }
        *f.editor().multitrack() = before;
    }
    assert!(
        behind.is_empty(),
        "{} behind:\n{}",
        behind.len(),
        behind.join("\n")
    );
}

/// **A curve asked for over an effect's control stands at what the control
/// is worth**: the effect's value, and the def's where it has none, which the
/// owner reads from its catalog and the menu does not say.
#[test]
fn a_curve_over_a_control_stands_at_its_value() {
    let target_of = clausters_document::multitrack::target::CurveTarget::read;
    let mut f = opened();
    let value = |f: &Fixture, effect: u64, control: &str| -> Option<f64> {
        let mt = f.editor().multitrack();
        let chain = &mt.tracks[0].effects;
        let effect = chain.iter().find(|e| e.id == effect).expect("an effect");
        effect.values.get(control).copied()
    };
    for (seq, port) in [(30, "fx/1/room"), (31, "fx/2/room"), (32, "fx/2/mode")] {
        f.gesture(40, seq, "curve", json!(["10", port]));
    }
    assert_eq!(value(&f, 1, "room"), Some(0.3), "its own");
    assert_eq!(value(&f, 2, "room"), Some(0.5), "the def's");
    let mt = f.editor().multitrack().clone();
    let over = |port: &str| {
        let target = clausters_document::multitrack::target::CurveTarget {
            owner: Some("fx/2".into()),
            port: port.into(),
        };
        let mut curves = mt.tracks[0].automation.iter();
        curves.any(|c| target_of(&c.target).as_ref() == Some(&target))
    };
    assert!(over("room") && over("mode"), "each has its curve");
}
