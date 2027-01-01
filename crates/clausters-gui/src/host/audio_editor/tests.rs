//! The host's editing applications, tested over a host with no window.

use super::*;

mod panels;
mod preferences;
mod recovery;

/// **`--roll` reads a score as the sequence it plays as**, through the
/// engraver the application holds: four quarter notes of ABC are four
/// notes, on a roll in notation mode. Saved, it is a sequence's own file; a
/// copy of it is an MEI file, and `--roll` opens either as the same page.
#[cfg(feature = "score")]
#[test]
fn a_roll_opens_a_score_as_a_page_and_saves_it_as_a_sequence() {
    let folder = std::env::temp_dir().join(format!("host-roll-mei-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("in.abc");
    let out = folder.join("out.clseq");
    let copy = folder.join("out.mei");
    std::fs::write(&path, "X:1\nT:t\nM:4/4\nL:1/4\nK:C\nc d e f|\n").unwrap();
    let mut host = host();
    let opened = |host: &mut Host, path: &std::path::Path, save_to: Option<&str>| {
        let roll = host
            .open_roll_file(path.to_str(), save_to, "roll")
            .expect("opened");
        until(host, "the roll was never drawn", |h| {
            h.window_def(roll).is_some()
        });
        roll
    };
    let call = |host: &mut Host, roll: i32, verb: &str| {
        ask(
            host,
            roll,
            json!({"do": {"verb": "handle", "call": {"verb": verb}}}),
        )
    };
    let roll = opened(&mut host, &path, out.to_str());
    assert_eq!(call(&mut host, roll, "len")["len"], 4);
    assert_eq!(call(&mut host, roll, "format")["format"], "notation");
    let save = host.event_message(roll, 1, vec![OscType::String("save".into())]);
    assert!(host.deliver(roll, &save));
    until(&mut host, "the page was never saved", |_| out.exists());
    // asked again while the save has not landed, which is after the file is
    // there: until then the roll has work pending
    let as_mei = json!({"do": {"verb": "save", "path": copy}});
    until(&mut host, "the copy was never written", |h| {
        ask(h, roll, as_mei.clone())["destination"] == json!(copy)
    });
    assert!(std::fs::read_to_string(&copy).unwrap().contains("<mei"));
    assert!(
        host.window_title(roll).unwrap().contains("out.clseq"),
        "the copy is not the window's file"
    );
    // the file of its own is open in the first window: read from a copy
    let own = folder.join("again.clseq");
    std::fs::copy(&out, &own).unwrap();
    for path in [&own, &copy] {
        let again = opened(&mut host, path, None);
        assert_eq!(call(&mut host, again, "len")["len"], 4);
        assert_eq!(call(&mut host, again, "format")["format"], "notation");
    }
    let _ = std::fs::remove_dir_all(&folder);
}

/// **`--roll` opens a MIDI file, and its Save writes the file of its
/// format to `--save-to`**: the Standard MIDI File it read is written
/// again, and reads back with the same notes.
#[cfg(feature = "midi")]
#[test]
fn a_roll_opens_a_midi_file_and_saves_it_where_the_host_said() {
    let message = |tick, bytes| clausters_midi::TimedMessage { tick, bytes };
    let smf = clausters_midi::write_smf(
        &[
            message(0, [0x90, 60, 100]),
            message(480, [0x80, 60, 0]),
            message(480, [0x90, 64, 90]),
            message(960, [0x80, 64, 0]),
        ],
        480,
    );
    let folder = std::env::temp_dir().join(format!("host-roll-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("in.mid");
    let out = folder.join("out.mid");
    std::fs::write(&path, smf).unwrap();
    let mut host = host();
    let roll = host
        .open_roll_file(path.to_str(), out.to_str(), "roll")
        .expect("opened");
    until(&mut host, "the roll was never drawn", |h| {
        h.window_def(roll).is_some()
    });
    let len = ask(
        &mut host,
        roll,
        json!({"do": {"verb": "handle", "call": {"verb": "len"}}}),
    );
    assert_eq!(len["len"], 2, "{len}");
    let save = host.event_message(roll, 1, vec![OscType::String("save".into())]);
    assert!(host.deliver(roll, &save));
    until(&mut host, "the roll was never saved", |_| out.exists());
    let written = clausters_midi::read_smf(&std::fs::read(&out).unwrap()).unwrap();
    assert_eq!(
        written.events.len(),
        4,
        "two notes on and off: {:?}",
        written.events
    );
    let _ = std::fs::remove_dir_all(&folder);
}

/// **A roll opened over nothing is an empty sequence a hand fills**: what
/// the editor's New notes asks, with no file and no sequence handed over,
/// opens a roll over no notes, written for MIDI 1.0.
#[test]
fn a_roll_opened_over_nothing_is_an_empty_sequence() {
    let mut host = host();
    let roll = host
        .open_app_notes_for(None, None, json!({}), "roll", None)
        .expect("opened");
    until(&mut host, "the roll was never drawn", |h| {
        h.window_def(roll).is_some()
    });
    let call = |host: &mut Host, verb: &str| {
        ask(
            host,
            roll,
            json!({"do": {"verb": "handle", "call": {"verb": verb}}}),
        )
    };
    assert_eq!(call(&mut host, "len")["len"], 0);
    // **the roll asks before its close loses work**, as every application
    // the host opens with nobody keeping its work: drawn without
    // `ask_close`, the cross of its page closed it unasked
    let asks = |host: &mut Host| {
        matches!(
            host.window_def(roll).map(|w| &w.kind),
            Some(crate::host::widget::WidgetKind::Window {
                ask_close: true,
                ..
            })
        )
    };
    until(&mut host, "the roll never said it asks", asks);
}

/// **The transport's buttons, in a roll**: the play tool plays, pauses where
/// it stands and goes on from there, the stop tool stops, and the play tool
/// shows pause while the transport rolls -- as in every application.
#[test]
fn a_roll_s_play_tool_pauses_and_its_stop_tool_stops() {
    let mut host = host();
    let roll = host
        .open_app_notes_for(None, None, json!({}), "roll", None)
        .expect("opened");
    until(&mut host, "the roll was never drawn", |h| {
        h.window_def(roll).is_some()
    });
    let rows = json!({"do": {"verb": "handle", "call": {"verb": "loadrows",
        "keys": ["beat", "midinote", "sustain"],
        "rows": [[0, 60, 4], [4, 62, 4], [8, 64, 4]]}}});
    assert_eq!(ask(&mut host, roll, rows)["len"], 3);
    let rolling =
        |host: &mut Host| ask(host, roll, json!({"query": "transport"}))["rolling"].clone();
    let icon = |host: &Host| {
        host.action_state(roll, "pause", &host.clipboard)
            .and_then(|state| state.icon)
    };
    let mut seq = 1;
    let mut press = |host: &mut Host, verb: &str| {
        seq += 1;
        let message = host.event_message(
            roll,
            seq,
            vec![OscType::String("menu".into()), OscType::String(verb.into())],
        );
        assert!(host.deliver(roll, &message), "{verb} is the roll's");
    };
    until(&mut host, "the play tool never read play", |h| {
        icon(h).as_deref() == Some("play")
    });
    press(&mut host, "pause");
    until(&mut host, "the play tool never played", |h| {
        rolling(h) == true
    });
    until(&mut host, "the play tool never showed pause", |h| {
        icon(h).as_deref() == Some("pause")
    });
    press(&mut host, "pause");
    until(&mut host, "the play tool never paused", |h| {
        rolling(h) == false
    });
    until(&mut host, "the play tool never showed play again", |h| {
        icon(h).as_deref() == Some("play")
    });
    press(&mut host, "pause");
    until(&mut host, "the play tool never went on", |h| {
        rolling(h) == true
    });
    press(&mut host, "stop");
    until(&mut host, "the stop tool never stopped", |h| {
        rolling(h) == false
    });
}

/// **The transport's buttons, in the audio editor**: the same play tool and
/// stop tool as every application's, carried out on its take.
#[test]
fn an_audio_window_s_play_tool_pauses_and_its_stop_tool_stops() {
    let path = take("buttons", 480_000);
    let mut host = host();
    let def_id = opened(&mut host, &path);
    let icon = |host: &Host| {
        host.action_state(def_id, "pause", &host.clipboard)
            .and_then(|state| state.icon)
    };
    let paused =
        |host: &mut Host| ask(host, def_id, json!({"query": "transport"}))["paused"].clone();
    let mut seq = 1;
    let mut press = |host: &mut Host, verb: &str| {
        seq += 1;
        let message = host.event_message(
            def_id,
            seq,
            vec![OscType::String("menu".into()), OscType::String(verb.into())],
        );
        assert!(host.deliver(def_id, &message), "{verb} is the window's");
    };
    until(&mut host, "the play tool never read play", |h| {
        icon(h).as_deref() == Some("play")
    });
    press(&mut host, "pause");
    until(&mut host, "the play tool never showed pause", |h| {
        icon(h).as_deref() == Some("pause")
    });
    press(&mut host, "pause");
    until(&mut host, "the play tool never paused", |h| {
        paused(h) == true
    });
    until(&mut host, "the play tool never showed play again", |h| {
        icon(h).as_deref() == Some("play")
    });
    press(&mut host, "stop");
    until(&mut host, "the stop tool never let the pause go", |h| {
        paused(h) == false
    });
    host.close_audio(def_id);
    let _ = std::fs::remove_file(&path);
}

/// A mono float file of `frames` frames, each told apart.
fn take(name: &str, frames: usize) -> String {
    let path = std::env::temp_dir().join(format!("host-audio-{name}-{}.wav", std::process::id()));
    let path = path.to_string_lossy().into_owned();
    let mut w = clausters_core::formats::pcm::Writer::create(&path, 1, 48_000.0, "float").unwrap();
    let values: Vec<f32> = (0..frames)
        .map(|n| 0.25 + n as f32 / (1 << 20) as f32)
        .collect();
    w.write(&values).unwrap();
    w.finalize().unwrap();
    path
}

/// The host's ticks turned until `done`, or a failure past 20 s. Answers
/// what they asked of the front meanwhile.
fn until(host: &mut Host, what: &str, mut done: impl FnMut(&mut Host) -> bool) -> Vec<HostEffect> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut seen = Vec::new();
    loop {
        seen.extend(host.take_effects());
        if done(host) {
            return seen;
        }
        assert!(std::time::Instant::now() < deadline, "{what}");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// **Window `def_id`'s editor asked `call`**, its answer waited for.
fn ask(host: &mut Host, def_id: i32, call: Value) -> Value {
    let rx = host.ask_audio(def_id, call);
    let mut answer = None;
    until(host, "the editor never answered", |_| {
        answer = rx.try_recv().ok();
        answer.is_some()
    });
    answer
        .unwrap()
        .unwrap_or_else(|(kind, why)| json!({"raised": kind, "why": why}))
}

/// **A window opened over `path` and settled**: drawn, and the peaks
/// render the open hands off landed.
fn opened(host: &mut Host, path: &str) -> i32 {
    let def_id = host.open_audio(Some(path), "take").expect("opened");
    until(host, "the window was never drawn", |h| {
        h.window_def(def_id).is_some()
    });
    settled(host, def_id);
    def_id
}

/// **The open's work landed**: nothing is pending on the file.
fn settled(host: &mut Host, def_id: i32) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while ask(host, def_id, json!({"query": "actions"}))["save"]["pending"] == true {
        assert!(
            std::time::Instant::now() < deadline,
            "the open never settled"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// The parts the take of window `def_id` is made of.
fn parts(host: &mut Host, def_id: i32) -> Vec<Value> {
    ask(host, def_id, json!({"member": {"verb": "segments"}}))["parts"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// A host over a detached engine of its own.
fn host() -> Host {
    let (engine, _processed) = AppEngine::detached(48_000.0, 2);
    let mut host = Host::new();
    host.hold_audio_engine(Arc::new(Mutex::new(engine)));
    host
}

/// **The host's file dialog `element`, up, answered by a hand**: its folders
/// listed from the disk as a front lists them, the name typed and its
/// accepting button pressed.
fn choose_in(host: &mut Host, def_id: i32, element: i32, name: &str) {
    until(host, "the file dialog never came up", |h| {
        h.file_dialog_up(element)
    });
    let list = |host: &mut Host| {
        for (def, widget, ask) in host.pending_listings() {
            let listing = crate::host::files::list_dir(&ask.path);
            host.deliver_listing(def, widget, ask.ticket, listing);
        }
    };
    list(host);
    host.file_dialog_answer(def_id, element, name);
    list(host);
}

/// The `widget` id of window `def_id`, as its tree names it.
fn widget_of(host: &Host, def_id: i32) -> i32 {
    let audio = host.audio.as_ref().unwrap();
    audio.windows[&def_id].takes[0]
}

/// **The host opens a multitrack from its folder**: the window is drawn, its
/// take from its file's peaks (measured into that folder), it plays on the
/// application's engine, and it closes.
#[test]
fn the_host_owns_a_multitrack_opened_from_a_file() {
    use clausters_apps::multitrack::file::MultitrackFile;
    use clausters_document::file::Source;
    use clausters_document::multitrack::{
        Content, Multitrack, Region, TakeLane, Track, Window as RegionWindow,
    };
    use clausters_document::{Document, Lifetime, NodeId, Opaque, SourceId, SourceRef};

    let folder = std::env::temp_dir().join(format!("host-mt-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::rename(take("mt", 24_000), folder.join("take.wav")).unwrap();
    let content = Content::Window {
        window: RegionWindow {
            source: SourceRef {
                source: SourceId(1),
                lifetime: Lifetime::Session,
                generation: 0,
                range: None,
            },
            start: 0.0,
            duration: 0.5,
        },
        playrate: 1.0,
        args: Opaque::none(),
        looping: false,
    };
    let mut track = Track::new(NodeId(2), NodeId(3));
    track.take_lanes[0] = TakeLane {
        regions: vec![Region::new(
            NodeId(4),
            clausters_document::Second(0.0),
            clausters_document::Second(0.5),
            content,
        )],
        ..TakeLane::new(NodeId(3))
    };
    let doc = MultitrackFile::new(Document::empty())
        .with_multitrack(Multitrack {
            tracks: vec![track],
            ..Multitrack::default()
        })
        .with_source(SourceId(1), Source::file("take.wav", Lifetime::Session));
    let path = folder.join("song.clmt");
    std::fs::write(&path, serde_json::to_string(&doc).unwrap()).unwrap();

    let mut host = host();
    let def_id = host
        .open_multitrack(Some(path.to_str().unwrap()), "song")
        .expect("opened");
    until(&mut host, "the window was never drawn", |h| {
        h.window_def(def_id).is_some()
    });
    let structure = host.audio.as_ref().unwrap().windows[&def_id].structure;
    let widget = host.own_widget_id(structure, AUDIO, "widget").unwrap();
    // the take is drawn from its file, its peaks in the multitrack's folder
    until(&mut host, "the peaks never landed", |h| {
        let props = ask(
            h,
            def_id,
            json!({"member": {"verb": "props", "widget": widget}}),
        );
        props["lists"]["1"]["parts"][0]["peaks"].is_string()
    });
    assert!(folder.join("peaks").is_dir());
    // **peaks are a cache**: the folder deleted under the open window, the
    // window coming back measures them again, the folder made again
    let peaks = ask(
        &mut host,
        def_id,
        json!({"member": {"verb": "props", "widget": widget}}),
    )["lists"]["1"]["parts"][0]["peaks"]
        .as_str()
        .unwrap()
        .to_string();
    until(&mut host, "the first measure never finished", |_| {
        std::path::Path::new(&peaks).is_file()
    });
    std::fs::remove_dir_all(folder.join("peaks")).unwrap();
    let back = host.event_message(
        def_id,
        3,
        vec![
            OscType::String(clausters_apps::on_disk::BACK.into()),
            OscType::Int(1),
        ],
    );
    assert!(host.deliver(def_id, &back));
    until(&mut host, "the peaks were never measured again", |_| {
        std::path::Path::new(&peaks).is_file()
    });
    // **what the hand holds is the window's**, read and set by a client
    let mut fx = Vec::new();
    let mut marks = |h: &mut Host, call: Value| h.multitrack_marks(def_id, &call, &mut fx);
    assert_eq!(
        marks(&mut host, json!({"query": "selected"})),
        Some(json!({"selected": []}))
    );
    marks(&mut host, json!({"do": {"verb": "select", "regions": [4]}}));
    assert_eq!(
        marks(&mut host, json!({"query": "selected"})),
        Some(json!({"selected": [4]}))
    );
    marks(&mut host, json!({"do": {"verb": "select", "regions": []}}));
    assert_eq!(
        marks(&mut host, json!({"query": "selected"})),
        Some(json!({"selected": []}))
    );
    assert_eq!(marks(&mut host, json!({"query": "transport"})), None);
    let played = ask(&mut host, def_id, json!({"do": {"verb": "play"}}));
    assert!(played.get("raised").is_none(), "{played}");
    let transport = ask(&mut host, def_id, json!({"query": "transport"}));
    assert_eq!(transport["rolling"], true, "{transport}");
    host.close_audio(def_id);
    assert!(!host.owns_audio(def_id));
    let _ = std::fs::remove_dir_all(&folder);
}

/// **A multitrack handed over whole opens untitled**, and
/// a script's handle reads and edits the multitrack the window holds:
/// an edit is an entry of the window's history, undone there, and the
/// first save names the file.
#[test]
fn a_handed_multitrack_opens_untitled_and_its_handle_edits_it() {
    let folder = std::env::temp_dir().join(format!("host-untitled-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let mut host = host();
    let multitrack = json!({"tracks": [{"id": 1, "name": "a", "takeLanes": [{"id": 2}]}]});
    let def_id = host
        .open_multitrack_over(multitrack, "untitled", None)
        .expect("opened");
    until(&mut host, "the window was never drawn", |h| {
        h.window_def(def_id).is_some()
    });
    let handle = |host: &mut Host, call: Value| {
        ask(
            host,
            def_id,
            json!({"do": {"verb": "handle", "call": call}}),
        )
    };
    assert_eq!(
        handle(&mut host, json!({"verb": "ids", "of": "tracks"}))["ids"],
        json!([1])
    );
    let state = handle(&mut host, json!({"verb": "state"}));
    let mut tracks = state["tracks"].clone();
    tracks[0]["name"] = json!("b");
    let applied = handle(
        &mut host,
        json!({"verb": "apply", "intent": {"intent": "settracks", "tracks": tracks}}),
    );
    assert_eq!(applied["applied"], true, "{applied}");
    let name = |host: &mut Host| handle(host, json!({"verb": "track", "id": 1}))["name"].clone();
    assert_eq!(name(&mut host), "b");
    let history = ask(&mut host, def_id, json!({"query": "history"}));
    assert_eq!(history["canUndo"], true, "{history}");
    assert_eq!(
        ask(&mut host, def_id, json!({"do": {"verb": "undo"}})),
        true
    );
    assert_eq!(
        name(&mut host),
        "a",
        "the window's undo takes the script's edit back"
    );
    let history = ask(&mut host, def_id, json!({"query": "history"}));
    assert_eq!(history["canUndo"], false, "{history}");
    assert_eq!(history["canRedo"], true, "{history}");
    assert_eq!(
        ask(&mut host, def_id, json!({"do": {"verb": "redo"}})),
        true
    );
    assert_eq!(name(&mut host), "b", "a confirmed redo reapplies the edit");
    let history = ask(&mut host, def_id, json!({"query": "history"}));
    assert_eq!(history["canUndo"], true, "{history}");
    assert_eq!(history["canRedo"], false, "{history}");
    assert_eq!(
        ask(&mut host, def_id, json!({"do": {"verb": "undo"}})),
        true
    );
    assert_eq!(name(&mut host), "a");
    let path = folder.join("untitled.clmt");
    let saved = ask(
        &mut host,
        def_id,
        json!({"do": {"verb": "save", "path": path.to_str().unwrap()}}),
    );
    assert!(saved.get("raised").is_none(), "{saved}");
    let written: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(written["multitrack"]["tracks"][0]["name"], "a", "{written}");
    host.close_audio(def_id);
    let _ = std::fs::remove_dir_all(&folder);
}

/// **The list of the history shows what its window walks**: its entries as
/// they are made, by a script or a hand, the state it is in selected; a row
/// chosen goes there in one step, and a panel hidden and shown again has the
/// rows of now.
#[test]
fn the_list_of_the_history_follows_it_and_goes_to_the_row_chosen() {
    let mut host = host();
    let multitrack = json!({"tracks": [{"id": 1, "name": "a", "takeLanes": [{"id": 2}]}]});
    let def_id = host
        .open_multitrack_over(multitrack, "untitled", None)
        .expect("opened");
    until(&mut host, "the window was never drawn", |h| {
        h.window_def(def_id).is_some()
    });
    let handle = |host: &mut Host, call: Value| {
        ask(
            host,
            def_id,
            json!({"do": {"verb": "handle", "call": call}}),
        )
    };
    let state = handle(&mut host, json!({"verb": "state"}));
    let rename = |host: &mut Host, name: &str| {
        let mut tracks = state["tracks"].clone();
        tracks[0]["name"] = json!(name);
        let call = json!({"verb": "apply", "intent": {"intent": "settracks", "tracks": tracks}});
        assert_eq!(handle(host, call)["applied"], true);
    };
    let name = |host: &mut Host| handle(host, json!({"verb": "track", "id": 1}))["name"].clone();
    // the list under the panel, and how many rows it has and which is chosen
    let list = |host: &Host| -> Option<(i32, usize, Value)> {
        host.registry.kinds().iter().find_map(|(id, _)| {
            let props = &host.registry.get(*id)?.props;
            (props.get("name") == Some(&json!("history"))).then(|| {
                let rows = props["rows"].as_array().map_or(0, Vec::len);
                (*id, rows, props["selected"].clone())
            })
        })
    };
    let shows = |host: &mut Host, rows: usize, at: usize| {
        until(host, "the list never read so", |h| {
            list(h).is_some_and(|(_, n, selected)| n == rows && selected == json!([at]))
        });
    };
    let verb = |host: &mut Host, verb: &str| {
        let message = host.event_message(def_id, 0, vec![OscType::String(verb.into())]);
        assert!(host.deliver(def_id, &message));
    };
    rename(&mut host, "b");
    assert!(list(&host).is_none(), "hidden until it is asked for");
    verb(&mut host, "toggle_panel:history");
    shows(&mut host, 2, 1);
    rename(&mut host, "c");
    rename(&mut host, "d");
    shows(&mut host, 4, 3);

    let (id, ..) = list(&host).unwrap();
    let choose = |host: &mut Host, row: i32| {
        let said = vec![OscType::String("select".into()), OscType::Int(row)];
        host.say_report(def_id, None, &said);
        let message = host.event_message(id, 5, said);
        assert!(host.deliver(def_id, &message));
    };
    choose(&mut host, 0);
    shows(&mut host, 4, 0);
    assert_eq!(name(&mut host), "a", "three entries back, at once");
    // a list's report says nothing, so its owner says what it did, over
    // whatever was said before; what a script does is no hand's
    let last = |host: &Host| host.statuses().get(&def_id)?.last().map(|l| l.text.clone());
    assert_eq!(last(&host).as_deref(), Some("History: Start"));
    let refused = crate::host::status::Line::of_reason(None, "no");
    host.say(def_id, refused);
    choose(&mut host, 2);
    shows(&mut host, 4, 2);
    assert_eq!(name(&mut host), "c");
    assert_eq!(last(&host).as_deref(), Some("History: Edit"));
    assert_eq!(
        ask(
            &mut host,
            def_id,
            json!({"do": {"verb": "go_to_state", "state": 1}})
        ),
        true
    );
    shows(&mut host, 4, 1);
    let read = ask(&mut host, def_id, json!({"query": "history"}));
    assert_eq!(read["state"], 1, "{read}");
    assert_eq!(read["entries"].as_array().unwrap().len(), 3, "{read}");

    verb(&mut host, "hide_panel:history");
    until(&mut host, "the list never went", |h| list(h).is_none());
    rename(&mut host, "e");
    verb(&mut host, "show_panel:history");
    shows(&mut host, 3, 2);
    host.close_audio(def_id);
}

/// **A multitrack's window says whether it is unsaved**, as
/// every application's does: an edit marks its title, a save takes the
/// mark away, and an undo past the save puts it back.
#[test]
fn a_multitrack_with_unsaved_work_marks_its_title() {
    let folder = std::env::temp_dir().join(format!("host-mt-marked-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let mut host = host();
    let multitrack = json!({"tracks": [{"id": 1, "name": "a", "takeLanes": [{"id": 2}]}]});
    let def_id = host
        .open_multitrack_over(multitrack, "song", None)
        .expect("opened");
    until(&mut host, "the window was never drawn", |h| {
        h.window_def(def_id).is_some()
    });
    let title = |host: &mut Host| host.window_title(def_id).unwrap();
    let handle = |host: &mut Host, call: Value| {
        ask(
            host,
            def_id,
            json!({"do": {"verb": "handle", "call": call}}),
        )
    };
    let mut tracks = handle(&mut host, json!({"verb": "state"}))["tracks"].clone();
    tracks[0]["name"] = json!("b");
    handle(
        &mut host,
        json!({"verb": "apply", "intent": {"intent": "settracks", "tracks": tracks}}),
    );
    until(&mut host, "the edit never marked the title", |host| {
        title(host) == "*song"
    });
    let path = folder.join("song.clmt");
    let saved = ask(
        &mut host,
        def_id,
        json!({"do": {"verb": "save", "path": path.to_str().unwrap()}}),
    );
    assert!(saved.get("raised").is_none(), "{saved}");
    // saved, it names its file
    until(&mut host, "the save never took the mark away", |host| {
        title(host) == "song.clmt - song"
    });
    ask(&mut host, def_id, json!({"do": {"verb": "undo"}}));
    until(&mut host, "the undo never marked the title", |host| {
        title(host) == "*song.clmt - song"
    });
    host.close_audio(def_id);
    let _ = std::fs::remove_dir_all(&folder);
}

/// **A multitrack opens no file of another's**: a project's marker is
/// JSON in the envelope's shape and names no application, and Open on it
/// is refused, the window keeping its multitrack and its name.
#[test]
fn a_multitrack_refuses_a_file_that_names_no_application() {
    let folder = std::env::temp_dir().join(format!("host-mt-refuses-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let mut host = host();
    let multitrack = json!({"tracks": [{"id": 1, "name": "a", "takeLanes": [{"id": 2}]}]});
    let def_id = host
        .open_multitrack_over(multitrack, "song", None)
        .expect("opened");
    until(&mut host, "the window was never drawn", |h| {
        h.window_def(def_id).is_some()
    });
    let marker = folder.join("clausters-project.json");
    std::fs::write(&marker, r#"{"format": 1}"#).unwrap();
    let opened = ask(
        &mut host,
        def_id,
        json!({"do": {"verb": "open", "path": marker.to_str().unwrap()}}),
    );
    assert!(opened.get("raised").is_some(), "{opened}");
    let state = ask(
        &mut host,
        def_id,
        json!({"do": {"verb": "handle", "call": {"verb": "state"}}}),
    );
    assert_eq!(state["tracks"][0]["name"], "a", "{state}");
    assert_eq!(host.window_title(def_id).unwrap(), "song");
    host.close_audio(def_id);
    let _ = std::fs::remove_dir_all(&folder);
}

/// **An untitled multitrack's Save asks where**: the window's Save opens
/// the host's file dialog, whose Save writes the multitrack at the path
/// typed, and a later Save writes there again without asking.
#[test]
fn an_untitled_multitrack_is_saved_through_the_save_as_form() {
    let folder = std::env::temp_dir().join(format!("host-save-as-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let mut host = host();
    let multitrack = json!({"tracks": [{"id": 1, "name": "a", "takeLanes": [{"id": 2}]}]});
    let def_id = host
        .open_multitrack_over(multitrack, "untitled", None)
        .expect("opened");
    until(&mut host, "the window was never drawn", |h| {
        h.window_def(def_id).is_some()
    });
    let structure = host.audio.as_ref().unwrap().windows[&def_id].structure;
    let widget = |host: &Host, name: &str| host.own_widget_id(structure, AUDIO, name).unwrap();
    let dialog = widget(&host, "dialog:file");
    let up = |host: &Host| host.file_dialog_up(dialog);
    assert!(!up(&host), "no dialog is up");
    let save = host.event_message(def_id, 1, vec![OscType::String("save".into())]);
    assert!(host.deliver(def_id, &save));
    let path = folder.join("named.clmt");
    choose_in(&mut host, def_id, dialog, &path.display().to_string());
    until(&mut host, "the dialog never went", |h| !up(h));
    // the file is on the disk before the save lands, and the multitrack is
    // named by where it was written only once it has: a Save sent in
    // between would still ask where
    until(&mut host, "the save never landed", |h| {
        ask(h, def_id, json!({"query": "file"}))["path"] == json!(path)
    });
    let written: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(written["multitrack"]["tracks"][0]["name"], "a", "{written}");
    // the next Save writes there, asking nothing
    std::fs::remove_file(&path).unwrap();
    let save = host.event_message(def_id, 4, vec![OscType::String("save".into())]);
    assert!(host.deliver(def_id, &save));
    until(&mut host, "the second save never wrote", |h| {
        assert!(!up(h), "the second save asked where");
        path.exists()
    });
    host.close_audio(def_id);
    let _ = std::fs::remove_dir_all(&folder);
}

/// **A multitrack's window opened over nothing opens one from its File
/// menu**: Open puts the host's file dialog up, the multitrack chosen in it
/// opens in the window, and File > New over unsaved work asks first,
/// Don't save letting it go.
#[test]
fn an_empty_window_opens_a_multitrack_from_its_file_menu() {
    use clausters_apps::multitrack::file::MultitrackFile;
    use clausters_document::Document;

    let folder = std::env::temp_dir().join(format!("host-file-menu-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("chosen.clmt");
    std::fs::write(
        &path,
        serde_json::to_string(&MultitrackFile::new(Document::empty())).unwrap(),
    )
    .unwrap();
    let mut host = host();
    let def_id = host.open_multitrack_saving_to(None, None, "empty").unwrap();
    until(&mut host, "the window was never drawn", |h| {
        h.window_def(def_id).is_some()
    });
    let structure = host.audio.as_ref().unwrap().windows[&def_id].structure;
    let widget = |host: &Host, name: &str| host.own_widget_id(structure, AUDIO, name).unwrap();
    let dialog = widget(&host, "dialog:open");
    let verb = |host: &mut Host, seq, verb: &str| {
        let message = host.event_message(def_id, seq, vec![OscType::String(verb.into())]);
        assert!(host.deliver(def_id, &message));
    };
    verb(&mut host, 1, "open_file");
    choose_in(&mut host, def_id, dialog, &path.display().to_string());
    until(&mut host, "the multitrack was never opened", |h| {
        !h.file_dialog_up(dialog) && ask(h, def_id, json!({"query": "file"}))["path"] == json!(path)
    });
    // unsaved work: File > New asks, and Don't save lets it go
    let edited = ask(
        &mut host,
        def_id,
        json!({"do": {"verb": "handle", "call": {"verb": "apply",
                "intent": {"intent": "setmarker", "marker": 7, "at": 1.0}}}}),
    );
    assert_eq!(edited["applied"], true, "{edited}");
    verb(&mut host, 3, "new_file");
    let close = widget(&host, "close_dialog");
    until(&mut host, "the close form never came up", |h| {
        dialog_up(h, def_id, close)
    });
    assert_eq!(
        ask(&mut host, def_id, json!({"query": "file"}))["path"],
        json!(path)
    );
    let discard = widget(&host, "close_discard");
    let click = host.event_message(discard, 4, vec![OscType::String("click".into())]);
    assert!(host.deliver(def_id, &click));
    until(&mut host, "the new multitrack never came", |h| {
        !dialog_up(h, def_id, close) && ask(h, def_id, json!({"query": "file"}))["path"].is_null()
    });
    host.close_audio(def_id);
    let _ = std::fs::remove_dir_all(&folder);
}

/// Whether dialog `id` of window `def_id` is up: its `open` set.
fn dialog_up(host: &Host, def_id: i32, id: i32) -> bool {
    match host.window_defs[&def_id].find(id).map(|w| &w.kind) {
        Some(crate::host::widget::WidgetKind::Panel { group, .. }) => group.modal && !group.closed,
        other => panic!("a dialog: {other:?}"),
    }
}

/// **A multitrack in `folder` holding one box of notes**: region 3 over
/// sequence 5, one note long; the path of its file.
fn a_multitrack_with_a_box_of_notes(folder: &std::path::Path) -> std::path::PathBuf {
    use clausters_apps::multitrack::file::MultitrackFile;
    use clausters_document::events::{Event, EventSequence};
    use clausters_document::file::{Location, Source};
    use clausters_document::multitrack::{
        Content, Multitrack, Region, TakeLane, Track, Window as RegionWindow,
    };
    use clausters_document::{Document, Lifetime, NodeId, Opaque, SourceId, SourceRef};

    let _ = std::fs::remove_dir_all(folder);
    std::fs::create_dir_all(folder).unwrap();
    let mut source = Source::file("", Lifetime::Session);
    source.location = Location::Events {
        sequence: Box::new(EventSequence::new(vec![Event::new(
            0.0,
            json!({"midinote": 72, "dur": 0.5}),
        )])),
    };
    let content = Content::Window {
        window: RegionWindow {
            source: SourceRef {
                source: SourceId(5),
                lifetime: Lifetime::Session,
                generation: 0,
                range: None,
            },
            start: 0.0,
            duration: 1.0,
        },
        playrate: 1.0,
        args: Opaque::none(),
        looping: false,
    };
    let mut track = Track::new(NodeId(1), NodeId(2));
    track.take_lanes[0] = TakeLane {
        regions: vec![Region::new(
            NodeId(3),
            clausters_document::Second(0.0),
            clausters_document::Second(1.0),
            content,
        )],
        ..TakeLane::new(NodeId(2))
    };
    let doc = MultitrackFile::new(Document::empty())
        .with_multitrack(Multitrack {
            tracks: vec![track],
            ..Multitrack::default()
        })
        .with_source(SourceId(5), source);
    let path = folder.join("notes.clmt");
    std::fs::write(&path, serde_json::to_string(&doc).unwrap()).unwrap();
    path
}

/// **A double click on a box of notes opens its roll in the
/// application**: a window of its own over the box's sequence, played
/// on a transport of its own by the space bar, which goes when the
/// multitrack's does.
#[test]
fn a_box_of_notes_opens_its_roll_in_the_application() {
    let folder = std::env::temp_dir().join(format!("host-box-roll-{}", std::process::id()));
    let path = a_multitrack_with_a_box_of_notes(&folder);
    let mut host = host();
    let def_id = host
        .open_multitrack(Some(path.to_str().unwrap()), "notes")
        .expect("opened");
    until(&mut host, "the window was never drawn", |h| {
        h.window_def(def_id).is_some()
    });
    let structure = host.audio.as_ref().unwrap().windows[&def_id].structure;
    let widget = host.own_widget_id(structure, AUDIO, "widget").unwrap();
    // of the picture as it is each time, since an edit moves it on
    let open = |host: &mut Host| {
        let of_box = vec![OscType::String("open".into()), OscType::String("3".into())];
        let open = host.event_message(widget, 1, of_box);
        host.deliver(def_id, &open)
    };
    assert!(open(&mut host), "the gesture is the multitrack's");
    let mut roll = None;
    until(&mut host, "the roll never opened", |h| {
        roll = h.audio.as_ref().and_then(|audio| {
            audio
                .windows
                .iter()
                .find(|(_, w)| matches!(w.kind, AppKind::Roll { source: 5, .. }))
                .map(|(id, _)| *id)
        });
        roll.is_some_and(|roll| h.window_def(roll).is_some())
    });
    let roll = roll.unwrap();
    // **It keeps to the box it was opened from**, and a double click on the
    // box again takes it back there
    let keeps = |host: &mut Host| {
        ask(host, roll, json!({"member": {"verb": "editing"}}))["keep_to_box"].clone()
    };
    until(&mut host, "the roll never knew its box", |h| {
        keeps(h) == true
    });
    let whole = json!({"member": {"verb": "sync", "keep_to_box": false}});
    ask(&mut host, roll, whole);
    assert_eq!(keeps(&mut host), false);
    assert!(open(&mut host));
    until(&mut host, "the open roll never went to the box", |h| {
        keeps(h) == true
    });
    // **An edit in the roll is unsaved work of the multitrack**, whose title
    // has its mark, until it is undone
    let marked = |h: &Host| h.window_title(def_id).unwrap().starts_with('*');
    assert!(!marked(&host));
    let of_roll = host.audio.as_ref().unwrap().windows[&roll].structure;
    let notes = host.own_widget_id(of_roll, AUDIO, "widget").unwrap();
    let moved = vec![
        OscType::String("notes".into()),
        OscType::Float(0.0),
        OscType::Float(0.5),
        OscType::Float(65.0),
        OscType::Float(100.0),
        OscType::Int(0),
    ];
    let moved = host.event_message(notes, 90, moved);
    assert!(host.deliver(roll, &moved));
    until(&mut host, "the multitrack never took its mark", |h| {
        marked(h)
    });
    let undo = host.event_message(roll, 91, vec![OscType::String("undo".into())]);
    assert!(host.deliver(roll, &undo));
    until(&mut host, "the multitrack kept its mark", |h| !marked(h));
    // **Its play cursor is a transport of its own**, not the multitrack's
    let world::HeadClock::Transport(transport) = host.head_clock_of(roll, None) else {
        panic!("the roll's play cursor reads no transport");
    };
    assert_ne!(transport, 0, "the multitrack's transport is not the roll's");
    // and the space bar plays the roll there, and stops it
    let rolling =
        |host: &mut Host| ask(host, roll, json!({"query": "transport"}))["rolling"].clone();
    assert_eq!(rolling(&mut host), false);
    let play = host.event_message(roll, 2, host.play_verb(roll));
    assert!(host.deliver(roll, &play), "the space bar is the roll's");
    until(&mut host, "the roll never played", |h| rolling(h) == true);
    let play = host.event_message(roll, 3, host.play_verb(roll));
    assert!(host.deliver(roll, &play));
    until(&mut host, "the roll never stopped", |h| rolling(h) == false);
    // **Closed by the person** (Escape, its close mark), it is let go,
    // and the box opens it again
    host.closed_by_user(roll);
    until(&mut host, "the closed roll stayed", |h| {
        !h.owns_audio(roll) && h.window_def(roll).is_none()
    });
    assert!(open(&mut host), "opened again");
    let mut again = None;
    until(&mut host, "the roll never opened again", |h| {
        again = h.audio.as_ref().and_then(|audio| {
            audio
                .windows
                .iter()
                .find(|(_, w)| matches!(w.kind, AppKind::Roll { source: 5, .. }))
                .map(|(id, _)| *id)
        });
        again.is_some_and(|again| h.window_def(again).is_some())
    });
    let roll = again.unwrap();
    // **The File menu's Close closes it** too
    let close = host.event_message(
        roll,
        4,
        vec![
            OscType::String("menu".into()),
            OscType::String("close".into()),
        ],
    );
    assert!(host.deliver(roll, &close), "the entry is the roll's");
    until(&mut host, "File > Close left the roll", |h| {
        !h.owns_audio(roll) && h.window_def(roll).is_none()
    });
    let find = |h: &Host| {
        h.audio.as_ref().and_then(|audio| {
            audio
                .windows
                .iter()
                .find(|(_, w)| matches!(w.kind, AppKind::Roll { source: 5, .. }))
                .map(|(id, _)| *id)
        })
    };
    assert!(open(&mut host), "opened again");
    until(&mut host, "the roll never opened a third time", |h| {
        find(h).is_some_and(|roll| h.window_def(roll).is_some())
    });
    let roll = find(&host).unwrap();
    // **A multitrack let go takes its rolls along**: what they draw is no
    // longer the window's, and the multitrack goes on
    let new = host.event_message(def_id, 5, vec![OscType::String("new_file".into())]);
    assert!(host.deliver(def_id, &new));
    until(&mut host, "a roll outlived its multitrack", |h| {
        !h.owns_audio(roll) && h.window_def(roll).is_none()
    });
    assert!(host.owns_audio(def_id), "the multitrack stays");
    host.close_audio(def_id);
    let _ = std::fs::remove_dir_all(&folder);
}

/// **A roll closes with its box**: with the box taken away, by an edit or by
/// a step of the history, no box reads the sequence, and an edit of it would
/// go into the history unseen and drop the redo. The box brought back by an
/// undo opens its roll again.
#[test]
fn a_roll_closes_with_its_box() {
    let folder = std::env::temp_dir().join(format!("host-roll-box-{}", std::process::id()));
    let path = a_multitrack_with_a_box_of_notes(&folder);
    let mut host = host();
    let def_id = host
        .open_multitrack(Some(path.to_str().unwrap()), "notes")
        .expect("opened");
    until(&mut host, "the window was never drawn", |h| {
        h.window_def(def_id).is_some()
    });
    let roll_of = |host: &mut Host| {
        let opened = ask(host, def_id, json!({"roll": 3}));
        let roll = opened["window"].as_i64().expect("a window") as i32;
        until(host, "the roll was never drawn", |h| {
            h.window_def(roll).is_some()
        });
        roll
    };
    let closed = |host: &mut Host, roll: i32, why: &str| {
        until(host, why, |h| {
            !h.owns_audio(roll) && h.window_def(roll).is_none()
        });
    };
    let step = |host: &mut Host, seq: i32, verb: &str| {
        let step = host.event_message(def_id, seq, vec![OscType::String(verb.into())]);
        assert!(host.deliver(def_id, &step));
    };
    let structure = host.audio.as_ref().unwrap().windows[&def_id].structure;
    let widget = host.own_widget_id(structure, AUDIO, "widget").unwrap();

    let roll = roll_of(&mut host);
    let none = host.event_message(widget, 1, vec![OscType::String("clips".into())]);
    assert!(host.deliver(def_id, &none));
    closed(&mut host, roll, "a roll outlived the box deleted");
    let refused = ask(&mut host, def_id, json!({"roll": 3}));
    assert_eq!(refused["raised"], "value", "no box, no roll: {refused}");

    // the box back, and its roll; a redo takes both
    step(&mut host, 2, "undo");
    until(&mut host, "the box never came back", |h| {
        ask(h, def_id, json!({"query": "actions"}))["redo"]["enabled"] == true
    });
    let roll = roll_of(&mut host);
    step(&mut host, 3, "redo");
    closed(&mut host, roll, "a roll outlived the box a step took away");
    assert!(host.owns_audio(def_id), "the multitrack stays");
    host.close_audio(def_id);
    let _ = std::fs::remove_dir_all(&folder);
}

/// **A client asks the multitrack for a box's roll**, as a double click
/// opens it: the window answered, the same one while it is open, a box
/// of no notes refused with why; the roll marks what a client marks, and
/// it goes when the multitrack does, its application told.
#[test]
fn a_client_asks_a_box_for_its_roll() {
    let folder = std::env::temp_dir().join(format!("host-roll-ask-{}", std::process::id()));
    let path = a_multitrack_with_a_box_of_notes(&folder);
    let mut host = host();
    let def_id = host
        .open_multitrack(Some(path.to_str().unwrap()), "notes")
        .expect("opened");
    until(&mut host, "the window was never drawn", |h| {
        h.window_def(def_id).is_some()
    });
    let refused = ask(&mut host, def_id, json!({"roll": "9"}));
    assert_eq!(refused["raised"], "value", "{refused}");
    let opened = ask(&mut host, def_id, json!({"roll": 3}));
    let roll = opened["window"].as_i64().expect("a window") as i32;
    until(&mut host, "the roll was never drawn", |h| {
        h.window_def(roll).is_some()
    });
    assert!(
        matches!(
            host.audio.as_ref().unwrap().windows[&roll].kind,
            AppKind::Roll { source: 5, .. }
        ),
        "the roll is over the box's sequence"
    );
    let again = ask(&mut host, def_id, json!({"roll": "3"}));
    assert_eq!(again["window"], json!(roll), "the one open is answered");
    // what a client marks on it, by the notes' ids
    let mut fx = Vec::new();
    let marked = host.multitrack_marks(
        roll,
        &json!({"do": {"verb": "select", "regions": [1]}}),
        &mut fx,
    );
    assert!(marked.is_some(), "a box's roll keeps its marks");
    let held = host.multitrack_marks(roll, &json!({"query": "selected"}), &mut fx);
    assert_eq!(held, Some(json!({"selected": [1]})));
    // **it goes with the multitrack**, as its application closes it
    host.close_audio(def_id);
    until(&mut host, "the roll outlived its multitrack", |h| {
        !h.owns_audio(roll) && h.window_def(roll).is_none()
    });
    let _ = std::fs::remove_dir_all(&folder);
}

/// **The host opens the audio editor over a file and answers its
/// window**: the window is drawn, its meters and play cursor read the
/// application's engine, and a delete made on its picture is the
/// editor's edit -- the take is the part after it.
#[test]
fn the_host_owns_an_audio_editor_and_answers_its_window() {
    let path = take("owns", 24_000);
    let mut host = host();
    let def_id = opened(&mut host, &path);
    assert!(host.window_def(def_id).is_some(), "the window is drawn");
    assert!(host.source_of(def_id).is_some(), "it reads the engine");
    assert!(
        matches!(
            host.head_clock_of(def_id, None),
            world::HeadClock::Transport(_)
        ),
        "its play cursor is drawn from the editor's transport"
    );
    let before = parts(&mut host, def_id);
    assert_eq!(before.len(), 1, "{before:?}");
    let widget = widget_of(&host, def_id);
    let delete = host.event_message(
        widget,
        1,
        vec![
            OscType::String("delete".into()),
            OscType::Float(0.0),
            OscType::Float(12_000.0),
        ],
    );
    assert!(
        host.deliver(def_id, &delete),
        "the window's gesture is the editor's"
    );
    let after = parts(&mut host, def_id);
    assert_eq!(after.len(), 1, "{after:?}");
    assert_eq!(after[0]["start"], 12_000, "{after:?}");
    assert_eq!(after[0]["frames"], 12_000, "{after:?}");
    let _ = std::fs::remove_file(&path);
}

/// **A window that closes gives back the names of its widgets**: what is held
/// after any number of them is what was held before.
#[test]
fn a_closed_window_gives_its_widget_ids_back() {
    let path = take("names", 2_400);
    let mut host = host();
    let held = host.widget_ids.named();
    for _ in 0..2 {
        let def_id = opened(&mut host, &path);
        assert!(host.widget_ids.named() > held);
        host.closed_by_user(def_id);
        until(&mut host, "the window to close", |host| {
            host.window_def(def_id).is_none() && host.widget_ids.named() == held
        });
    }
    let _ = std::fs::remove_file(&path);
}

/// **An editor opened before the front runs wakes it**: `--audio` opens
/// its window before the loop sets its wake, and the window is drawn on
/// the turn the application wakes, so a wake set later must still reach
/// the editor's thread -- else the window never appears.
#[test]
fn an_editor_opened_before_the_wake_is_set_still_wakes_the_loop() {
    let mut host = host();
    host.open_audio(None, "Audio").expect("opened");
    let (tx, rx) = channel();
    let tx = Mutex::new(tx);
    host.set_app_wake(Arc::new(move || {
        let _ = tx.lock().unwrap().send(());
    }));
    let woken = |what: &str| {
        rx.recv_timeout(std::time::Duration::from_secs(20))
            .expect(what)
    };
    woken("what it said before the wake was set is read");
    // what was said before may wake it once more: the thread has the wake when
    // a window opened now is told of too
    while rx.recv_timeout(std::time::Duration::from_secs(1)).is_ok() {}
    host.open_audio(None, "Another").expect("opened");
    woken("the application woke the loop");
}

/// **A host opened over an editor is that application** before its window
/// is drawn: the front reads it as it starts, and ends the process when
/// that window is closed.
#[test]
fn a_host_owns_its_application_before_the_window_is_drawn() {
    let mut host = host();
    assert!(!host.owns_an_application());
    let def_id = host.open_audio(None, "Audio").expect("opened");
    assert!(host.window_def(def_id).is_none(), "not drawn yet");
    assert!(host.owns_an_application());
}

/// **An applied gain curve leaves the window editing the take**: the
/// apply lands after its render, and what the window is told then is
/// the pane as the editor has it, with the hand back on the samples and
/// the curve hidden, not only its label.
#[test]
fn an_applied_envelope_leaves_the_window_editing_the_take() {
    let path = take("envelope", 24_000);
    let mut host = host();
    let def_id = opened(&mut host, &path);
    let pane = *host
        .registry
        .kinds()
        .iter()
        .find(|(_, kind)| *kind == "pane")
        .expect("a pane")
        .0;
    let act = |host: &mut Host, call: Value| {
        ask(host, def_id, json!({"do": {"verb": "act", "call": call}}));
    };
    let prop = |host: &Host, key: &str| host.registry.get(pane).unwrap().props[key].clone();
    // the panel's Apply, the one button of the window that says so
    let button = |host: &Host| {
        host.registry.kinds().iter().find_map(|(id, kind)| {
            (*kind == "button"
                && host.registry.get(*id).unwrap().props.get("label") == Some(&json!("Apply")))
            .then_some(*id)
        })
    };
    let apply = |host: &Host| button(host).is_some();
    assert!(!apply(&host), "no panel while the curve is away");
    act(&mut host, json!({"verb": "show_envelope"}));
    until(&mut host, "the curve was never shown", |h| {
        prop(h, "layer") == "points"
    });
    assert_eq!(prop(&host, "hidden"), "");
    until(&mut host, "the envelope's panel never stood", |h| apply(h));
    act(
        &mut host,
        json!({"verb": "setautomation", "points": [0, 0, 1, 0, 0.5, 1, 1, 0]}),
    );
    // the panel's Apply, the verb of the menu's: the curve rendered into a
    // file the take then reads
    let tool = button(&host).unwrap();
    assert_eq!(host.registry.get(tool).unwrap().props["verb"], "apply");
    let click = host.event_message(
        def_id,
        7,
        vec![
            OscType::String("menu".into()),
            OscType::String("apply".into()),
        ],
    );
    assert!(host.deliver(def_id, &click));
    until(&mut host, "the window never went back to the take", |h| {
        prop(h, "layer") == "take"
    });
    assert_eq!(prop(&host, "hidden"), "points", "the curve is put away");
    until(&mut host, "the envelope's panel never went", |h| !apply(h));
    let rendered = parts(&mut host, def_id)[0]["path"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(rendered.ends_with("gain.w64"), "{rendered}");
    assert!(
        std::path::Path::new(&rendered).exists(),
        "the render was written"
    );
    // and one undo takes it back
    let history = ask(&mut host, def_id, json!({"query": "history"}));
    assert_eq!(history["canUndo"], true, "{history}");
    let undo = host.event_message(def_id, 8, vec![OscType::String("undo".into())]);
    assert!(host.deliver(def_id, &undo));
    until(&mut host, "the undo never took the render back", |h| {
        parts(h, def_id)[0]["path"].as_str() != Some(rendered.as_str())
    });
    // **the picture reads the take as the undo left it**, and only the
    // pictures are told a list: a list told to any other widget is named
    // by it after the host let go of it
    let held = |h: &Host| -> Vec<(String, Result<Vec<String>, String>)> {
        h.registry
            .kinds()
            .into_iter()
            .filter_map(|(id, kind)| {
                let said = h.registry.get(id)?.props.get("segments")?;
                let read = crate::host::disk::List::parse(said).map(|list| {
                    list.tree
                        .to_vec()
                        .iter()
                        .map(|p| list.files[&p.source.source].path.to_string())
                        .collect()
                });
                Some((kind, read))
            })
            .collect()
    };
    let original = path.clone();
    until(&mut host, "the picture never read the take again", |h| {
        held(h).iter().any(|(_, read)| {
            read.as_ref()
                .is_ok_and(|paths| paths == std::slice::from_ref(&original))
        })
    });
    for (kind, read) in held(&host) {
        assert_eq!(kind, "signal", "only a picture holds a list");
        assert!(read.is_ok(), "{read:?}");
    }
    let _ = std::fs::remove_file(&path);
}

/// **Every view of the take answers the same verbs**: the spectrogram
/// alone is the take's picture as the waveform is, so Select all sweeps
/// the whole take in each of the three views.
#[test]
fn select_all_sweeps_the_take_in_every_view() {
    let path = take("views", 24_000);
    for view in ["view_wave", "view_spectrogram", "view_both"] {
        let mut host = host();
        let def_id = opened(&mut host, &path);
        let widget = widget_of(&host, def_id);
        let message = host.event_message(widget, 1, vec![OscType::String(view.into())]);
        assert!(host.deliver(def_id, &message));
        until(&mut host, "the view never came", |h| {
            let layers = h.registry.get(widget).unwrap().props.get("layers").cloned();
            layers.is_some_and(|l| (l == json!("spectrogram")) == (view == "view_spectrogram"))
        });
        let widget = widget_of(&host, def_id);
        let key = host.timeline_key(widget).expect("on an axis");
        let ctx = crate::host::gestures::GestureCtx::new(def_id, 1000, 520);
        crate::host::gestures::Gestures::default().command(&mut host, &ctx, "select_all");
        let mut swept = (0.0, 0.0);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while std::time::Instant::now() < deadline && swept.1 == 0.0 {
            host.take_effects();
            let state = host.timelines().state(key).unwrap();
            swept = (state.sel_start, state.sel_len);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(swept, (0.0, 24_000.0), "{view}");
    }
    let _ = std::fs::remove_file(&path);
}

/// **A copy with the pointer over the spectrogram under the waveform is the
/// take's**, as it is over the waveform: the lane is a picture beside it.
#[test]
fn a_copy_over_the_spectrogram_s_lane_is_asked_of_the_take() {
    use crate::host::clipboard::Clip;
    use crate::host::gestures::{GestureCtx, GestureEffect, Gestures};
    let path = take("lane-copy", 24_000);
    let mut host = host();
    let def_id = opened(&mut host, &path);
    let widget = widget_of(&host, def_id);
    let message = host.event_message(widget, 1, vec![OscType::String("view_both".into())]);
    assert!(host.deliver(def_id, &message));
    let is_lane = |h: &Host, id: i32| {
        let widget = h.registry.get(id);
        widget.is_some_and(|w| {
            w.props.contains_key("link") && w.props.get("measure") == Some(&json!("spectrogram"))
        })
    };
    until(&mut host, "the view never came", |h| {
        h.registry.kinds().iter().any(|(id, _)| is_lane(h, *id))
    });
    let widget = widget_of(&host, def_id);
    let ctx = GestureCtx::new(def_id, 1000, 520);
    let placed = host.layout_window(def_id, 1000, 520).expect("laid out");
    let lane = placed
        .iter()
        .find(|p| p.widget.id.is_some_and(|id| is_lane(&host, id)))
        .expect("the lane")
        .rect;
    let at = (
        f64::from(lane.x + lane.w * 0.6),
        f64::from(lane.y + lane.h / 2.0),
    );
    host.select_timeline(widget, 1_000.0, 4_000.0);
    let effects = Gestures::default()
        .clipboard_key(
            &mut host,
            &ctx,
            crate::host::gestures::ClipVerb::Copy,
            at.0,
            at.1,
            &mut Clip::default(),
        )
        .expect("answered");
    let said: Vec<_> = effects
        .iter()
        .filter_map(|e| match e {
            GestureEffect::Emit {
                widget_id, args, ..
            } => Some((*widget_id, args[0].clone())),
            _ => None,
        })
        .collect();
    assert_eq!(said, [(widget, OscType::String("copy".into()))]);
    let _ = std::fs::remove_file(&path);
}

/// **The letters are the window's shortcuts after a click in the list of
/// files**: S shows the spectrogram with the list holding the keyboard.
#[test]
fn a_letter_over_the_list_of_files_is_the_window_s_shortcut() {
    let path = take("letters", 24_000);
    let mut host = host();
    let def_id = opened(&mut host, &path);
    let kinds = host.registry.kinds();
    let list = kinds
        .iter()
        .filter(|(_, kind)| *kind == "table")
        .map(|(id, _)| *id)
        .find(|id| host.registry.get(*id).unwrap().props.get("name") == Some(&json!("files")))
        .expect("the list of files");
    host.focus(def_id, list);
    let mut ctx = crate::host::gestures::GestureCtx::new(def_id, 1000, 520);
    ctx.now_ms = 1000.0;
    let key = crate::element::Key::Char('s');
    let said = crate::host::gestures::Gestures::default()
        .press_key(&mut host, &ctx, key, None)
        .expect("the window's shortcut");
    delivered(&mut host, said);
    until(&mut host, "the spectrogram never came", |h| {
        let widget = widget_of(h, def_id);
        h.registry.get(widget).unwrap().props.get("layers") == Some(&json!("spectrogram"))
    });
    let _ = std::fs::remove_file(&path);
}

/// **A correction that comes alone redraws the window**: folding a
/// channel changes one prop of the take's picture and nothing else, and
/// the window must be drawn again when it lands rather than at the next
/// frame something else asks for.
#[test]
fn a_folded_channel_redraws_the_window() {
    let path = std::env::temp_dir()
        .join(format!("host-audio-fold-{}.wav", std::process::id()))
        .to_string_lossy()
        .into_owned();
    let mut w = clausters_core::formats::pcm::Writer::create(&path, 2, 48_000.0, "float").unwrap();
    w.write(&[0.25; 2 * 4800]).unwrap();
    w.finalize().unwrap();
    let mut host = host();
    let def_id = opened(&mut host, &path);
    let widget = widget_of(&host, def_id);
    let _ = host.take_effects();
    let fold = host.event_message(
        widget,
        1,
        vec![OscType::String("fold_channel".into()), OscType::Int(1)],
    );
    assert!(host.deliver(def_id, &fold));
    let mut redrawn = false;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !redrawn {
        assert!(std::time::Instant::now() < deadline, "never redrawn");
        redrawn = host.take_effects().iter().any(
            |e| matches!(e, HostEffect::Redraw(id) | HostEffect::RedrawLive(id) | HostEffect::RedrawParts(id) if *id == def_id),
        ) && host.registry.get(widget).unwrap().props.get("folded") == Some(&json!([1]));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let _ = std::fs::remove_file(&path);
}

/// **The window has its meter from the start**: the first window drawn
/// holds it, before the file's work is done and before the playback says
/// where it writes, and the window keeps that meter once the open has
/// settled, so nothing in its layout moves.
#[test]
fn an_opened_window_draws_its_meter() {
    let path = take("meter", 24_000);
    let mut host = host();
    let def_id = host.open_audio(Some(&path), "take").expect("opened");
    until(&mut host, "the window was never drawn", |h| {
        h.window_def(def_id).is_some()
    });
    let meter = |h: &Host| {
        h.registry
            .kinds()
            .into_iter()
            .find_map(|(id, kind)| (kind == "meter").then_some(id))
    };
    let first = meter(&host);
    assert!(first.is_some(), "the first window draws its meter");
    settled(&mut host, def_id);
    host.take_effects();
    assert_eq!(meter(&host), first, "the same meter, once the open settled");
    let _ = std::fs::remove_file(&path);
}

/// **A copy is held by the application, and a paste reads it there**: the
/// window's copy puts on the host's clipboard a document that names the
/// copy the application keeps, and a paste carrying that document puts
/// the copied span in, read from where the copy is kept.
#[test]
fn a_copy_is_pasted_from_where_the_application_keeps_it() {
    let path = take("copy", 24_000);
    let mut host = host();
    let def_id = opened(&mut host, &path);
    let widget = widget_of(&host, def_id);
    let copy = host.event_message(
        widget,
        1,
        vec![
            OscType::String("copy".into()),
            OscType::Float(0.0),
            OscType::Float(6_000.0),
        ],
    );
    assert!(host.deliver(def_id, &copy));
    until(&mut host, "the copy reached the clipboard", |host| {
        host.clipboard
            .doc()
            .is_some_and(|doc| doc.kind() == "segments")
    });
    let doc = host.clipboard.doc().unwrap().clone();
    let clausters_document::clipboard::Content::Segments {
        held, parts: named, ..
    } = &doc.content
    else {
        unreachable!("a copy of segments");
    };
    assert!(named.is_empty(), "the parts stay with the application");
    assert_eq!(held.as_ref().unwrap().files, std::slice::from_ref(&path));
    let paste = host.event_message(
        widget,
        2,
        vec![
            OscType::String("paste".into()),
            OscType::Float(24_000.0),
            OscType::String("segments".into()),
            OscType::String(doc.to_json()),
        ],
    );
    assert!(host.deliver(def_id, &paste));
    until(&mut host, "the paste landed", |host| {
        parts(host, def_id).len() == 2
    });
    let after = parts(&mut host, def_id);
    assert_eq!(after[1]["start"], 0, "{after:?}");
    assert_eq!(after[1]["frames"], 6_000, "{after:?}");
    let _ = std::fs::remove_file(&path);
}

/// **A stroke over the samples is written**: the run it drew and the one it
/// replaced travel as blobs, as the gesture sends them, and the application
/// reads their numbers.
#[test]
fn a_freehand_stroke_writes_the_samples_it_drew() {
    use clausters_core::wire::osc::sample_blob;

    let path = take("stroke", 24_000);
    let mut host = host();
    let def_id = opened(&mut host, &path);
    let widget = widget_of(&host, def_id);
    let stroke = host.event_message(
        widget,
        1,
        vec![
            OscType::String("draw".into()),
            OscType::Int(0),
            OscType::Long(1_000),
            OscType::Blob(sample_blob(&[0.5; 64])),
            OscType::Blob(sample_blob(&[0.0; 64])),
        ],
    );
    assert!(host.deliver(def_id, &stroke));
    until(&mut host, "the stroke was never written", |host| {
        parts(host, def_id).len() == 3
    });
    let after = parts(&mut host, def_id);
    assert_eq!(after[1]["frames"], 64, "{after:?}");
    let drawn = after[1]["path"].as_str().unwrap().to_string();
    let mut samples = Vec::new();
    let layout = clausters_core::formats::pcm::Layout::open(&drawn).unwrap();
    let mut file = clausters_core::formats::pcm::Reader::open(&layout).unwrap();
    file.read(0, 64, &mut samples).unwrap();
    assert_eq!(samples, [0.5; 64]);
    host.close_audio(def_id);
    let _ = std::fs::remove_file(&path);
}

/// **A script's cursor and span are the window's**: `locate` puts the
/// window's position cursor where it puts the editor's, so a paste from
/// the keyboard lands there, and `span` draws its band, as a hand's would.
#[test]
fn a_script_s_locate_and_span_move_the_window_s_cursor_and_band() {
    let path = take("script-cursor", 24_000);
    let mut host = host();
    let def_id = opened(&mut host, &path);
    let widget = widget_of(&host, def_id);
    let group = |host: &Host| {
        let key = host
            .timeline_key(widget)
            .expect("the take is on a timeline");
        host.timelines.state(key).expect("its group")
    };
    ask(
        &mut host,
        def_id,
        json!({"do": {"verb": "locate", "at": 12_000.0 / 48_000.0}}),
    );
    host.take_effects();
    let state = group(&host);
    assert_eq!(
        state.cursor, 12_000.0,
        "the window's cursor is the editor's"
    );
    assert_eq!(
        host.paste_addressee(def_id),
        Some(widget),
        "a paste goes there"
    );
    ask(
        &mut host,
        def_id,
        json!({"do": {"verb": "span", "span": [0.0625, 0.125]}}),
    );
    host.take_effects();
    let state = group(&host);
    assert_eq!((state.sel_start, state.sel_len), (3_000.0, 3_000.0));
    assert_eq!(state.cursor, 12_000.0, "the cursor stays where it was put");
    let _ = std::fs::remove_file(&path);
}

/// **An undo and a redo leave the cursor on the frame it is on**: the end of
/// a paste is the paste's position once it is undone, and a paste after the
/// cursor, or put in at it, moves it nowhere. The music goes with it: the
/// transport stands where the cursor does.
#[test]
fn a_step_leaves_the_cursor_on_its_frame() {
    let path = take("undo-cursor", 24_000);
    let (engine, mut processed) = AppEngine::detached(48_000.0, 2);
    let mut host = Host::new();
    host.hold_audio_engine(Arc::new(Mutex::new(engine)));
    // the device a detached engine has not got
    let running = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let device = {
        let running = Arc::clone(&running);
        std::thread::spawn(move || {
            let mut out = vec![0.0f32; clausters_app_engine::BLOCK_SIZE * 2];
            while running.load(std::sync::atomic::Ordering::Relaxed) {
                processed.process_block(&mut out);
                std::thread::sleep(std::time::Duration::from_micros(200));
            }
        })
    };
    let def_id = opened(&mut host, &path);
    let widget = widget_of(&host, def_id);
    let copy = host.event_message(
        widget,
        1,
        vec![
            OscType::String("copy".into()),
            OscType::Float(0.0),
            OscType::Float(6_000.0),
        ],
    );
    assert!(host.deliver(def_id, &copy));
    until(&mut host, "the copy reached the clipboard", |host| {
        host.clipboard
            .doc()
            .is_some_and(|doc| doc.kind() == "segments")
    });
    let doc = host.clipboard.doc().unwrap().to_json();
    let cursor = |host: &mut Host| {
        ask(host, def_id, json!({"member": {"verb": "binding"}}))["cursor"]
            .as_u64()
            .unwrap()
    };
    // where the window's play cursor is drawn from: its transport's position
    let music = |host: &Host| {
        let source = host.source_of(def_id)?;
        let transport = *host.transports_drawn(def_id).first()?;
        source.transport_reading(transport).map(|r| r.position)
    };
    let together = |host: &mut Host, at: u64, what: &str| {
        assert_eq!(cursor(host), at, "{what}");
        until(host, what, |h| music(h) == Some(at));
    };
    let mut seq = 2;
    for at in [12_000.0, 6_000.0] {
        // the position cursor placed where the paste goes in
        ask(
            &mut host,
            def_id,
            json!({"do": {"verb": "locate", "at": at / 48_000.0}}),
        );
        let frames = parts(&mut host, def_id).len();
        let paste = host.event_message(
            widget,
            seq,
            vec![
                OscType::String("paste".into()),
                OscType::Float(at),
                OscType::String("segments".into()),
                OscType::String(doc.clone()),
            ],
        );
        seq += 1;
        assert!(host.deliver(def_id, &paste));
        until(&mut host, "the paste landed", |host| {
            parts(host, def_id).len() > frames
        });
        assert_eq!(
            cursor(&mut host),
            at as u64 + 6_000,
            "a paste lands at its end"
        );
    }
    let mut step = |host: &mut Host, verb: &str| {
        let message = host.event_message(def_id, seq, vec![OscType::String(verb.into())]);
        seq += 1;
        let before = parts(host, def_id).len();
        assert!(host.deliver(def_id, &message));
        until(host, "the step landed", |host| {
            parts(host, def_id).len() != before
        });
    };
    step(&mut host, "undo");
    together(&mut host, 6_000, "the end of the second paste, undone");
    step(&mut host, "undo");
    together(&mut host, 6_000, "the first went in after it");
    step(&mut host, "redo");
    together(&mut host, 6_000, "and does again");
    step(&mut host, "redo");
    together(&mut host, 6_000, "the second goes in at it");
    running.store(false, std::sync::atomic::Ordering::Relaxed);
    device.join().unwrap();
    let _ = std::fs::remove_file(&path);
}

/// **An undo takes the marker off the ruler, and the next one put down is
/// alone**: the ruler reports its whole list, so one left drawn after its
/// undo came back into the take with the marker after it. A redo draws it.
#[test]
fn a_marker_undone_leaves_the_ruler_and_the_next_one_is_alone() {
    use crate::host::markers;
    use crate::host::widget::Marker;

    let path = take("undo-marker", 24_000);
    let mut host = host();
    let def_id = opened(&mut host, &path);
    let ruler = |host: &Host| -> Option<(i32, Vec<Marker>)> {
        host.window_def(def_id)?
            .descendants()
            .find_map(|w| Some((w.id?, w.kind.editor()?.markers.clone()?)))
    };
    let (widget, none) = ruler(&host).expect("a strip of markers");
    assert!(none.is_empty());
    let shown = |host: &Host| ruler(host).map_or(0, |(_, marks)| marks.len());
    // the strip's own report: what it draws, and one more
    let put = |host: &mut Host, seq: i32, at: f64| {
        let mut marks = ruler(host).unwrap().1;
        marks.push(Marker {
            time: at,
            label: "m".into(),
            color: None,
        });
        let message = host.event_message(widget, seq, markers::report(&marks));
        assert!(host.deliver(def_id, &message));
    };
    let step = |host: &mut Host, seq: i32, verb: &str| {
        let message = host.event_message(def_id, seq, vec![OscType::String(verb.into())]);
        assert!(host.deliver(def_id, &message));
    };
    put(&mut host, 1, 4_800.0);
    until(&mut host, "the marker was never drawn", |h| shown(h) == 1);
    step(&mut host, 2, "undo");
    until(&mut host, "the marker undone stayed", |h| shown(h) == 0);
    step(&mut host, 3, "redo");
    until(&mut host, "the marker redone is not drawn", |h| {
        shown(h) == 1
    });
    step(&mut host, 4, "undo");
    until(&mut host, "the marker undone stayed", |h| shown(h) == 0);
    put(&mut host, 5, 9_600.0);
    until(&mut host, "the second marker was never drawn", |h| {
        shown(h) == 1
    });
    let held = ask(&mut host, def_id, json!({"member": {"verb": "markers"}}));
    assert_eq!(held["markers"], json!([[0.2, "m", null]]));
    let _ = std::fs::remove_file(&path);
}

/// **The working folder is on disk, and goes with its window**: under the
/// user's cache rather than the temporary directory, which is memory on
/// many machines, and removed when the window closes or the host ends.
#[test]
fn a_working_folder_is_on_disk_and_goes_with_its_window() {
    let path = take("folder", 4_800);
    let mut host = host();
    // the folder the open's peaks were written into
    let folder = |host: &mut Host, def_id: i32| {
        let peaks = parts(host, def_id)[0]["peaks"]
            .as_str()
            .unwrap()
            .to_string();
        std::path::Path::new(&peaks).parent().unwrap().to_path_buf()
    };
    let def_id = opened(&mut host, &path);
    let closed = folder(&mut host, def_id);
    assert!(
        closed.starts_with(crate::host::workspace::root()),
        "{}",
        closed.display()
    );
    assert!(closed.is_dir());
    host.close_audio(def_id);
    until(&mut host, "closing the window removed it", |_| {
        !closed.exists()
    });
    let def_id = opened(&mut host, &path);
    let ended = folder(&mut host, def_id);
    drop(host);
    assert!(!ended.exists(), "the host ending removed it");
    let _ = std::fs::remove_file(&path);
}

/// **A call the application refuses says why**: a gain curve applied
/// while the take plays is refused, and the door's answer carries the
/// reason a script raises, not a bare "nothing changed".
#[test]
fn a_refused_call_says_why() {
    let path = take("refused", 48_000);
    let mut host = host();
    let def_id = opened(&mut host, &path);
    let act = |verb: &str, points: Option<Value>| {
        let mut call = json!({"verb": verb});
        if let Some(points) = points {
            call["points"] = points;
        }
        json!({"do": {"verb": "act", "call": call}})
    };
    let set = ask(
        &mut host,
        def_id,
        act("setautomation", Some(json!([0, 0, 3, 0, 1.0, 0.25, 1, 0]))),
    );
    assert_eq!(set["changed"], true, "{set}");
    ask(
        &mut host,
        def_id,
        json!({"do": {"verb": "play", "at": 0.0}}),
    );
    let applied = ask(&mut host, def_id, act("apply_envelope", None));
    assert_eq!(applied["changed"], false, "{applied}");
    assert_eq!(
        applied["reason"], "the file is playing: stop it to edit",
        "{applied}"
    );
    assert_eq!(parts(&mut host, def_id)[0]["path"], json!(path));
    let _ = std::fs::remove_file(&path);
}

/// **A file opened by its path is among the files used recently**, and so is
/// the one it is saved as: no dialog of the host's chose either.
#[test]
fn a_file_opened_by_its_path_is_among_the_recent() {
    let path = take("recent", 24_000);
    let out =
        std::env::temp_dir().join(format!("host-audio-recent-out-{}.wav", std::process::id()));
    let mut host = host();
    let def_id = opened(&mut host, &path);
    let first = |host: &Host| {
        let files = host.recent.lock().unwrap().files(&[]);
        files.first().map(|f| f.to_string())
    };
    assert_eq!(first(&host).as_deref(), Some(path.as_str()));
    let to = out.to_string_lossy().into_owned();
    let request = json!({"do": {"verb": "save", "request": {"path": to}}});
    ask(&mut host, def_id, request);
    until(&mut host, "the saved file is not listed", |h| {
        first(h).as_deref() == Some(to.as_str())
    });
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&out);
}

/// **A window that holds unsaved work says so in its title**: an edit
/// leads the title with the unsaved mark, the front told of it, a save
/// takes the mark away, and an undo past the save puts it back.
#[test]
fn a_window_with_unsaved_work_marks_its_title() {
    let path = take("marked", 24_000);
    let out =
        std::env::temp_dir().join(format!("host-audio-marked-out-{}.wav", std::process::id()));
    let mut host = host();
    let def_id = opened(&mut host, &path);
    let plain = host.window_title(def_id).unwrap();
    assert!(!plain.starts_with('*'), "{plain}");
    // the title turns; answers whether the front heard of it meanwhile
    // (an `ask` between takes the effects it waited through)
    let turned = |host: &mut Host, marked: bool| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut told = false;
        loop {
            told |= host
                .take_effects()
                .iter()
                .any(|e| matches!(e, HostEffect::Retitle(id) if *id == def_id));
            let title = host.window_title(def_id).unwrap();
            if title.starts_with('*') == marked {
                return (title, told);
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the title stayed {title:?}"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    let widget = widget_of(&host, def_id);
    let delete = host.event_message(
        widget,
        1,
        vec![
            OscType::String("delete".into()),
            OscType::Float(0.0),
            OscType::Float(12_000.0),
        ],
    );
    assert!(host.deliver(def_id, &delete));
    assert_eq!(turned(&mut host, true), (format!("*{plain}"), true));
    ask(
        &mut host,
        def_id,
        json!({"do": {"verb": "save", "request": {"path": out.to_string_lossy()}}}),
    );
    // saved as another file, the title names it
    let name = out.file_name().unwrap().to_string_lossy().into_owned();
    let base = plain.rsplit(" - ").next().unwrap().to_string();
    assert_eq!(turned(&mut host, false).0, format!("{name} - {base}"));
    let undo = host.event_message(def_id, 2, vec![OscType::String("undo".into())]);
    assert!(host.deliver(def_id, &undo));
    turned(&mut host, true);
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&out);
}

/// **A take may be cut down to nothing**: a delete of all of it leaves
/// an empty take, which the window draws on an axis of its own, a save
/// writes as a file that is a header, and an undo puts back.
#[test]
fn a_take_cut_down_to_nothing_saves_as_a_header() {
    let path = take("empty", 24_000);
    let out = std::env::temp_dir().join(format!("host-audio-empty-out-{}.wav", std::process::id()));
    let mut host = host();
    let def_id = opened(&mut host, &path);
    let widget = widget_of(&host, def_id);
    let delete = host.event_message(
        widget,
        1,
        vec![
            OscType::String("delete".into()),
            OscType::Float(0.0),
            OscType::Float(24_000.0),
        ],
    );
    assert!(host.deliver(def_id, &delete));
    assert!(parts(&mut host, def_id).is_empty(), "nothing is left");
    assert!(host.window_def(def_id).is_some(), "the window still draws");
    // saved, it is a header and no frames
    let saved = ask(
        &mut host,
        def_id,
        json!({"do": {"verb": "save",
                "request": {"path": out.to_string_lossy(), "format": "int16"}}}),
    );
    assert_eq!(
        saved["destination"]["path"],
        json!(out.to_string_lossy()),
        "{saved}"
    );
    let layout =
        clausters_core::formats::pcm::Layout::open(&out.to_string_lossy()).expect("a sound file");
    assert_eq!(layout.frames, 0);
    let header = clausters_core::formats::pcm::header(
        clausters_core::formats::pcm::Container::Wav,
        1,
        48_000.0,
        clausters_core::formats::pcm::Encoding::I16,
        0,
    )
    .unwrap();
    assert_eq!(
        std::fs::metadata(&out).unwrap().len(),
        header.len() as u64,
        "a WAV header and nothing else"
    );
    // and an undo puts the take back
    let undo = host.event_message(def_id, 2, vec![OscType::String("undo".into())]);
    assert!(host.deliver(def_id, &undo));
    assert_eq!(parts(&mut host, def_id).len(), 1, "undone");
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&out);
}

/// The [`GUI_APP_REPLY`] for `seq` among `effects`, read as its JSON.
fn reply_of(effects: &[HostEffect], seq: i32) -> Option<Value> {
    effects.iter().find_map(|effect| {
        let (HostEffect::Reply(msg) | HostEffect::Send { msg, .. }) = effect else {
            return None;
        };
        match (msg.addr.as_str(), msg.args.first(), msg.args.get(1)) {
            (GUI_APP_REPLY, Some(OscType::Int(s)), Some(OscType::String(doc))) if *s == seq => {
                serde_json::from_str(doc).ok()
            }
            _ => None,
        }
    })
}

fn door(host: &mut Host, addr: &str, args: Vec<OscType>, from: ClientId) -> Vec<HostEffect> {
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: addr.into(),
            args,
        }),
        from,
    )
}

/// The door's answer for `seq`, the host's ticks turned until it came.
fn answered(host: &mut Host, first: Vec<HostEffect>, seq: i32) -> Value {
    if let Some(answer) = reply_of(&first, seq) {
        return answer;
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        if let Some(answer) = reply_of(&host.take_effects(), seq) {
            return answer;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the door never answered"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// **A client is answered once the file is open**, not when the window
/// appears: the open reads the take into the engine, and a script's next
/// step acts on the file, which pending work would refuse.
#[test]
fn a_client_s_open_is_answered_once_the_file_is_open() {
    use std::net::{Ipv4Addr, SocketAddr};

    // a minute of samples, whose open outlasts the window appearing
    let path = take("opening", 48_000 * 60);
    let mut host = host();
    let client = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_998)));
    let options = json!({"path": path, "title": "take"}).to_string();
    let first = door(
        &mut host,
        GUI_APP_OPEN,
        vec![
            OscType::Int(1),
            OscType::String("audio".into()),
            OscType::String(options),
        ],
        client,
    );
    let opened = answered(&mut host, first, 1);
    let window = opened["ok"]["window"].as_i64().expect("a window") as i32;
    // no settling: the answer came after the open's work
    let actions = ask(&mut host, window, json!({"query": "actions"}));
    assert_eq!(actions["save"]["pending"], false, "{actions}");
    // a save that writes a copy, which work pending on the take would refuse
    let out =
        std::env::temp_dir().join(format!("host-audio-opening-out-{}.wav", std::process::id()));
    let save = json!({"do": {"verb": "save",
            "request": {"path": out.to_string_lossy(), "format": "int16"}}});
    let first = door(
        &mut host,
        GUI_APP_CALL,
        vec![
            OscType::Int(2),
            OscType::Int(window),
            OscType::String(save.to_string()),
        ],
        client,
    );
    let saved = answered(&mut host, first, 2);
    assert_eq!(
        saved["ok"]["destination"]["path"],
        json!(out.to_string_lossy()),
        "{saved}"
    );
    host.close_audio(window);
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&out);
}

/// **A client opens the audio editor through the door and is its
/// handler**: the open answers the window once it opened, a member's
/// verb and a query are answered, a save that renders is answered when
/// it lands, to the client that asked, and the client is told when the
/// window goes.
#[test]
fn a_client_opens_and_calls_the_audio_editor_through_the_door() {
    use std::net::{Ipv4Addr, SocketAddr};

    let path = take("door", 24_000);
    let out = std::env::temp_dir().join(format!("host-audio-door-out-{}.wav", std::process::id()));
    let mut host = host();
    let client = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_999)));
    let options = json!({"path": path, "title": "take"}).to_string();
    let first = door(
        &mut host,
        GUI_APP_OPEN,
        vec![
            OscType::Int(1),
            OscType::String("audio".into()),
            OscType::String(options),
        ],
        client,
    );
    let opened = answered(&mut host, first, 1);
    let window = opened["ok"]["window"].as_i64().expect("a window") as i32;
    assert!(host.owns_audio(window));
    until(&mut host, "the window was never drawn", |h| {
        h.window_def(window).is_some()
    });
    settled(&mut host, window);
    let call = |host: &mut Host, seq: i32, call: Value| {
        let first = door(
            host,
            GUI_APP_CALL,
            vec![
                OscType::Int(seq),
                OscType::Int(window),
                OscType::String(call.to_string()),
            ],
            client,
        );
        answered(host, first, seq)
    };
    // a member's verb
    let file = call(&mut host, 2, json!({"member": {"verb": "file"}}));
    assert_eq!(file["ok"]["path"], json!(path), "{file}");
    assert_eq!(file["ok"]["frames"], 24_000, "{file}");
    // a query of its state
    let state = call(&mut host, 3, json!({"query": "transport"}));
    assert!(state["ok"]["transport"].is_u64(), "{state}");
    let history = call(&mut host, 30, json!({"query": "history"}));
    assert_eq!(history["ok"]["canUndo"], false, "{history}");
    let actions = call(&mut host, 31, json!({"query": "actions"}));
    assert!(actions["ok"].is_object(), "{actions}");
    // an action that renders, answered when it lands, to the client
    let save = json!({"do": {"verb": "save",
            "request": {"path": out.to_string_lossy(), "format": "int16"}}});
    let answer = call(&mut host, 4, save);
    assert_eq!(
        answer["ok"]["destination"]["path"],
        json!(out.to_string_lossy()),
        "{answer}"
    );
    // an edit undone through the door, as the handler's undo does
    let widget = widget_of(&host, window);
    let delete = host.event_message(
        widget,
        7,
        vec![
            OscType::String("delete".into()),
            OscType::Float(0.0),
            OscType::Float(12_000.0),
        ],
    );
    assert!(host.deliver(window, &delete));
    assert_eq!(parts(&mut host, window)[0]["frames"], 12_000);
    let history = call(&mut host, 40, json!({"query": "history"}));
    assert_eq!(history["ok"]["canUndo"], true, "{history}");
    let version = history["ok"]["version"].clone();
    let undo = json!({"do": {"verb": "event", "addr": "/gui_event",
            "args": [window, 0, version, "undo"]}});
    let undone = call(&mut host, 41, undo);
    assert!(undone["error"].is_null(), "{undone}");
    assert_eq!(parts(&mut host, window)[0]["frames"], 24_000, "undone");
    // what it cannot take is an error of its kind
    let wrong = call(&mut host, 5, json!({"nothing": 1}));
    assert_eq!(wrong["error"]["type"], "value", "{wrong}");
    // and the client is told when the window goes
    host.close_audio(window);
    let closed = host.take_effects().into_iter().any(|e| {
        matches!(&e, HostEffect::Send { to, msg }
                if *to == client && msg.addr == GUI_CLOSED
                    && msg.args.first() == Some(&OscType::Int(window)))
    });
    assert!(closed, "the opener heard the window close");
    let gone = call(&mut host, 6, json!({"query": "transport"}));
    assert_eq!(gone["error"]["type"], "runtime", "{gone}");
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&out);
}

/// **A hand in a multitrack window is told its opener**
/// (`/gui_app_changed`), and the opener's own call is not.
#[test]
fn a_hand_in_a_multitrack_is_told_its_opener() {
    use std::net::{Ipv4Addr, SocketAddr};

    let mut host = host();
    let client = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_996)));
    let multitrack = json!({"tracks": [{"id": 1, "name": "a", "takeLanes": [{"id": 2}]}]});
    let options = json!({"multitrack": multitrack, "title": "untitled"}).to_string();
    let first = door(
        &mut host,
        GUI_APP_OPEN,
        vec![
            OscType::Int(1),
            OscType::String("multitrack".into()),
            OscType::String(options),
        ],
        client,
    );
    let opened = answered(&mut host, first, 1);
    let window = opened["ok"]["window"].as_i64().expect("a window") as i32;
    until(&mut host, "the window was never drawn", |h| {
        h.window_def(window).is_some()
    });
    let told = |effects: Vec<HostEffect>| {
        effects.into_iter().find_map(|e| match e {
            HostEffect::Send { to, msg } if to == client && msg.addr == GUI_APP_CHANGED => {
                Some(msg.args)
            }
            _ => None,
        })
    };
    // the client's own edit is not told back: it knows it
    let state = ask(
        &mut host,
        window,
        json!({"do": {"verb": "handle", "call": {"verb": "state"}}}),
    );
    let mut tracks = state["tracks"].clone();
    tracks[0]["name"] = json!("b");
    let _rx = host.ask_audio(
        window,
        json!({"do": {"verb": "handle", "call": {"verb": "apply",
            "intent": {"intent": "settracks", "tracks": tracks}}}}),
    );
    let mut heard = None;
    let t = std::time::Instant::now();
    while t.elapsed() < std::time::Duration::from_millis(300) {
        heard = heard.or(told(host.take_effects()));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(heard.is_none(), "its own edit was told: {heard:?}");
    // an undo in the window is a hand's, and is told
    let undo = host.event_message(window, 1, vec![OscType::String("undo".into())]);
    assert!(host.deliver(window, &undo));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let args = loop {
        if let Some(args) = told(host.take_effects()) {
            break args;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the opener never heard the hand"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert_eq!(args[0], OscType::Int(window));
    assert!(matches!(args[1], OscType::Long(_)), "{args:?}");
    host.close_audio(window);
}

/// **A multitrack a client hands over is told back when its window
/// goes**: the `/gui_closed` its opener hears carries the multitrack as
/// the window left it, which the script holds on with.
#[test]
fn a_closed_multitrack_is_told_back_to_its_opener() {
    use std::net::{Ipv4Addr, SocketAddr};

    let mut host = host();
    let client = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_997)));
    let multitrack = json!({"tracks": [{"id": 1, "name": "a", "takeLanes": [{"id": 2}]}]});
    let options = json!({"multitrack": multitrack, "title": "untitled"}).to_string();
    let first = door(
        &mut host,
        GUI_APP_OPEN,
        vec![
            OscType::Int(1),
            OscType::String("multitrack".into()),
            OscType::String(options),
        ],
        client,
    );
    let opened = answered(&mut host, first, 1);
    let window = opened["ok"]["window"].as_i64().expect("a window") as i32;
    until(&mut host, "the window was never drawn", |h| {
        h.window_def(window).is_some()
    });
    let state = ask(
        &mut host,
        window,
        json!({"do": {"verb": "handle",
            "call": {"verb": "state"}}}),
    );
    let mut tracks = state["tracks"].clone();
    tracks[0]["name"] = json!("b");
    ask(
        &mut host,
        window,
        json!({"do": {"verb": "handle", "call": {"verb": "apply",
            "intent": {"intent": "settracks", "tracks": tracks}}}}),
    );
    // the effects are read here, not by `ask`, which drops what it ticks
    let _rx = host.ask_audio(window, json!({"do": {"verb": "close"}}));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let told = loop {
        let told = host.take_effects().into_iter().find_map(|e| match e {
            HostEffect::Send { to, msg } if to == client && msg.addr == GUI_CLOSED => {
                Some(msg.args)
            }
            _ => None,
        });
        if let Some(told) = told {
            break told;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the opener never heard the close"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert_eq!(told[0], OscType::Int(window));
    let Some(OscType::String(last)) = told.get(1) else {
        panic!("the close carries no multitrack: {told:?}");
    };
    let last: Value = serde_json::from_str(last).unwrap();
    assert_eq!(last["tracks"][0]["name"], "b", "{last}");
    let Some(OscType::String(snapshot)) = told.get(2) else {
        panic!("the close carries no snapshot: {told:?}");
    };
    let snapshot: Value = serde_json::from_str(snapshot).unwrap();
    assert_eq!(snapshot["file"]["multitrack"], last);
}

/// **A roll a client holds hands its sequence back, as a multitrack
/// does**: File > New in its window puts another sequence in its place and
/// tells the opener what the window left the first as.
#[test]
fn a_client_s_roll_hands_its_sequence_back_on_new() {
    use std::net::{Ipv4Addr, SocketAddr};

    let mut host = host();
    let client = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_997)));
    let sequence = serde_json::to_value(clausters_document::EventSequence::new(vec![
        clausters_document::events::Event::new(0.0, json!({"midinote": 72, "sustain": 1.0})),
    ]))
    .unwrap();
    let options = json!({"sequence": sequence, "title": "held", "keeps": true}).to_string();
    let first = door(
        &mut host,
        GUI_APP_OPEN,
        vec![
            OscType::Int(1),
            OscType::String("notes".into()),
            OscType::String(options),
        ],
        client,
    );
    let window = answered(&mut host, first, 1)["ok"]["window"]
        .as_i64()
        .expect("a window") as i32;
    until(&mut host, "the window was never drawn", |h| {
        h.window_def(window).is_some()
    });
    let _rx = host.ask_audio(window, json!({"do": {"verb": "new_file"}}));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let released = loop {
        let told = host.take_effects().into_iter().find_map(|e| match e {
            HostEffect::Send { to, msg } if to == client && msg.addr == GUI_APP_RELEASED => {
                Some(msg.args)
            }
            _ => None,
        });
        if let Some(told) = told {
            break told;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the opener was never handed its sequence"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert_eq!(released[0], OscType::Int(window));
    let Some(OscType::String(snapshot)) = released.get(1) else {
        panic!("the release carries no snapshot: {released:?}");
    };
    assert!(snapshot.contains("72"), "{snapshot}");
}

/// **A window that lets go of the multitrack a client handed it hands it
/// back**: another multitrack in its place tells the opener what the
/// window left the first as, and the window is the host's own from
/// then on, so its close hands the opener nothing.
#[test]
fn a_released_multitrack_is_handed_back_and_its_close_carries_nothing() {
    use std::net::{Ipv4Addr, SocketAddr};

    let mut host = host();
    let client = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_996)));
    let multitrack = json!({"tracks": [{"id": 1, "name": "a", "takeLanes": [{"id": 2}]}]});
    let options = json!({"multitrack": multitrack, "title": "untitled"}).to_string();
    let first = door(
        &mut host,
        GUI_APP_OPEN,
        vec![
            OscType::Int(1),
            OscType::String("multitrack".into()),
            OscType::String(options),
        ],
        client,
    );
    let window = answered(&mut host, first, 1)["ok"]["window"]
        .as_i64()
        .expect("a window") as i32;
    until(&mut host, "the window was never drawn", |h| {
        h.window_def(window).is_some()
    });
    let _rx = host.ask_audio(window, json!({"do": {"verb": "new_file"}}));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let released = loop {
        let told = host.take_effects().into_iter().find_map(|e| match e {
            HostEffect::Send { to, msg } if to == client && msg.addr == GUI_APP_RELEASED => {
                Some(msg.args)
            }
            _ => None,
        });
        if let Some(told) = told {
            break told;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the opener was never handed its multitrack"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert_eq!(released[0], OscType::Int(window));
    let Some(OscType::String(snapshot)) = released.get(1) else {
        panic!("the release carries no snapshot: {released:?}");
    };
    let snapshot: Value = serde_json::from_str(snapshot).unwrap();
    assert_eq!(
        snapshot["file"]["multitrack"]["tracks"][0]["name"], "a",
        "{snapshot}"
    );
    assert_eq!(
        ask(&mut host, window, json!({"query":"file"}))["empty"],
        false
    );
    let _rx = host.ask_audio(window, json!({"do": {"verb": "close"}}));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let closed = loop {
        let told = host.take_effects().into_iter().find_map(|e| match e {
            HostEffect::Send { to, msg } if to == client && msg.addr == GUI_CLOSED => {
                Some(msg.args)
            }
            _ => None,
        });
        if let Some(told) = told {
            break told;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the opener never heard the close"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert_eq!(
        closed,
        vec![OscType::Int(window)],
        "the multitrack was the host's own"
    );
}

/// **The audio editor's switches are checks in its menus**, and its
/// choices one of a group, each kept in step with the state it reads:
/// the file list and the loop a check, the views and the body the hand
/// edits a radio, and a switch turned from a script reads turned.
#[test]
fn the_audio_editors_switches_read_as_checks_in_its_menus() {
    use crate::host::menu::{self, Entry, EntryKind};

    fn find<'a>(entries: &'a [Entry], verb: &str) -> Option<&'a Entry> {
        entries.iter().find_map(|entry| match &entry.kind {
            EntryKind::Submenu(children) => find(children, verb),
            _ => (entry.verb.as_deref() == Some(verb)).then_some(entry),
        })
    }
    let path = take("checks", 4_800);
    let mut host = host();
    let window = opened(&mut host, &path);
    let marked = |host: &Host| {
        let info = host.window_def(window).unwrap().info();
        let menu = info.iter().find(|(k, _)| k == "menu").unwrap().1.clone();
        let menu: Value = serde_json::from_str(menu.as_str().unwrap()).unwrap();
        let mut entries = menu::parse(&menu);
        host.action_entries(window, &mut entries);
        entries
    };
    let kind = |entries: &[Entry], verb: &str| {
        find(entries, verb)
            .unwrap_or_else(|| panic!("no {verb} in the menus"))
            .kind
            .clone()
    };
    let entries = marked(&host);
    assert_eq!(kind(&entries, "toggle_panel:files"), EntryKind::Check(true));
    assert_eq!(
        kind(&entries, "toggle_panel:spectrogram_settings"),
        EntryKind::Check(false)
    );
    assert_eq!(kind(&entries, "loop"), EntryKind::Check(false));
    let radio = |group: &str, on: bool| EntryKind::Radio {
        group: group.into(),
        on,
    };
    assert_eq!(kind(&entries, "view_wave"), radio("views", true));
    assert_eq!(kind(&entries, "view_both"), radio("views", false));
    assert_eq!(kind(&entries, "envelope"), EntryKind::Check(false));
    for verb in ["hide_panel:files", "view_both"] {
        ask(
            &mut host,
            window,
            json!({"do": {"verb": "verb", "call": {"verb": verb}}}),
        );
    }
    let entries = marked(&host);
    assert_eq!(
        kind(&entries, "toggle_panel:files"),
        EntryKind::Check(false)
    );
    assert_eq!(kind(&entries, "view_wave"), radio("views", false));
    assert_eq!(kind(&entries, "view_both"), radio("views", true));
    let _ = std::fs::remove_file(&path);
}

/// **A sound file open in a window is not opened twice**: a client's
/// open of it is answered that window, which comes forward with the file
/// in focus, and the window's own open of it focuses it in its list.
#[test]
fn a_sound_file_already_open_is_focused_in_its_window() {
    use std::net::{Ipv4Addr, SocketAddr};

    let a = take("held-a", 4_800);
    let b = take("held-b", 4_800);
    let mut host = host();
    let window = opened(&mut host, &a);
    let focused = |host: &mut Host| ask(host, window, json!({"member": {"verb": "file"}}));
    // a second file read into the window, which takes the focus
    ask(
        &mut host,
        window,
        json!({"do": {"verb": "openFile", "paths": [b.clone()]}}),
    );
    settled(&mut host, window);
    assert_eq!(focused(&mut host)["path"], json!(b));
    // the first opened again from the window: focused, not read twice
    ask(
        &mut host,
        window,
        json!({"do": {"verb": "openFile", "paths": [a.clone()]}}),
    );
    assert_eq!(focused(&mut host)["path"], json!(a));
    let files = ask(&mut host, window, json!({"member": {"verb": "files"}}));
    assert_eq!(files["files"].as_array().map(Vec::len), Some(2), "{files}");
    ask(
        &mut host,
        window,
        json!({"do": {"verb": "openFile", "paths": [b.clone()]}}),
    );
    // a client's open of the first: that window, forward, the file in focus
    let client = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_992)));
    let options = json!({"path": a}).to_string();
    let mut seen = door(
        &mut host,
        GUI_APP_OPEN,
        vec![
            OscType::Int(1),
            OscType::String("audio".into()),
            OscType::String(options),
        ],
        client,
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while reply_of(&seen, 1).is_none() {
        assert!(std::time::Instant::now() < deadline, "never answered");
        std::thread::sleep(std::time::Duration::from_millis(5));
        seen.extend(host.take_effects());
    }
    assert_eq!(reply_of(&seen, 1).unwrap()["ok"]["window"], window);
    assert!(
        seen.iter()
            .any(|e| matches!(e, HostEffect::Raise(id) if *id == window)),
        "the window was not brought forward"
    );
    until(&mut host, "the file was never focused", |host| {
        focused(host)["path"] == json!(a)
    });
    assert_eq!(host.audio.as_ref().unwrap().windows.len(), 1);
    // another window's File > Open of the second: it opens nothing, says
    // where the file is open, and no window comes forward
    let other = host.open_audio(None, "empty").expect("opened");
    until(&mut host, "the second window was never drawn", |h| {
        h.window_def(other).is_some()
    });
    let rx = host.ask_audio(
        other,
        json!({"do": {"verb": "openFile", "paths": [b.clone()]}}),
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut raised = false;
    let ended = loop {
        assert!(std::time::Instant::now() < deadline, "never answered");
        std::thread::sleep(std::time::Duration::from_millis(5));
        raised |= host
            .take_effects()
            .iter()
            .any(|e| matches!(e, HostEffect::Raise(_)));
        if let Ok(ended) = rx.try_recv() {
            break ended;
        }
    };
    let (_, why) = ended.expect_err("a file open elsewhere is refused");
    assert!(
        why.ends_with("in another window, in the audio editor"),
        "{why}"
    );
    assert!(!raised, "a window came forward");
    assert_eq!(focused(&mut host)["path"], json!(a), "left as it was");
    assert_eq!(
        ask(&mut host, other, json!({"member": {"verb": "file"}}))["empty"],
        true,
        "the second window opened nothing"
    );
    let _ = std::fs::remove_file(&a);
    let _ = std::fs::remove_file(&b);
}

/// **A multitrack open in a window is not opened twice**: a client that
/// asks for it again is answered that window, which comes forward and
/// is its from then on when no client held it; another client is told
/// where it is open, and the host's own open brings it forward alone.
#[test]
fn a_multitrack_already_open_brings_its_window_forward() {
    use clausters_apps::multitrack::file::MultitrackFile;
    use clausters_document::Document;
    use std::net::{Ipv4Addr, SocketAddr};

    let folder = std::env::temp_dir().join(format!("host-mt-held-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("song.clmt");
    std::fs::write(
        &path,
        serde_json::to_string(&MultitrackFile::new(Document::empty())).unwrap(),
    )
    .unwrap();
    let path = path.to_str().unwrap().to_string();
    let mut host = host();
    let window = host.open_multitrack(Some(&path), "song").unwrap();
    until(
        &mut host,
        "the window never opened its multitrack",
        |host| host.window_def(window).is_some(),
    );
    until(&mut host, "the multitrack was never opened", |host| {
        ask(host, window, json!({"query": "file"}))["path"] == json!(path)
    });
    // **every effect until the door answers `seq`**
    let effects = |host: &mut Host, first: Vec<HostEffect>, seq: i32| {
        let mut seen = first;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while reply_of(&seen, seq).is_none() {
            assert!(
                std::time::Instant::now() < deadline,
                "the door never answered"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
            seen.extend(host.take_effects());
        }
        let answer = reply_of(&seen, seq).unwrap();
        let raised = seen
            .iter()
            .any(|e| matches!(e, HostEffect::Raise(id) if *id == window));
        (answer, raised)
    };
    let options = json!({"path": format!("{}/./song.clmt", folder.display())}).to_string();
    let open = |host: &mut Host, seq: i32, client: ClientId| {
        door(
            host,
            GUI_APP_OPEN,
            vec![
                OscType::Int(seq),
                OscType::String("multitrack".into()),
                OscType::String(options.clone()),
            ],
            client,
        )
    };
    let first = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_994)));
    let sent = open(&mut host, 1, first);
    let (answer, raised) = effects(&mut host, sent, 1);
    assert_eq!(answer["ok"]["window"], window, "{answer}");
    assert!(raised, "the window was not brought forward");
    let second = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_993)));
    let sent = open(&mut host, 2, second);
    let (answer, raised) = effects(&mut host, sent, 2);
    assert!(
        answer["error"]["message"]
            .as_str()
            .is_some_and(|why| why.contains(&format!("window {window}"))),
        "{answer}"
    );
    assert!(!raised, "a refusal brings no window forward");
    // the host's own open: nothing opens, the window comes forward
    let again = host.open_multitrack(Some(&path), "song").unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !host
        .take_effects()
        .iter()
        .any(|e| matches!(e, HostEffect::Raise(id) if *id == window))
    {
        assert!(
            std::time::Instant::now() < deadline,
            "never brought forward"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!host.owns_audio(again));
    // the client took it over: it is told the window's close
    host.closed_by_user(window);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !host.take_effects().iter().any(
        |e| matches!(e, HostEffect::Send { to, msg } if *to == first && msg.addr == GUI_CLOSED),
    ) {
        assert!(
            std::time::Instant::now() < deadline,
            "the client never heard the close"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let _ = std::fs::remove_dir_all(&folder);
}

/// **With no engraver a score is refused, and says why**, and no window
/// is left behind.
#[cfg(all(feature = "notation", not(feature = "score")))]
#[test]
fn a_host_with_no_engraver_refuses_a_score_and_says_why() {
    use std::net::{Ipv4Addr, SocketAddr};

    let mut host = host();
    let client = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_992)));
    let first = door(
        &mut host,
        GUI_APP_OPEN,
        vec![
            OscType::Int(1),
            OscType::String("score".into()),
            OscType::String(json!({"title": "s"}).to_string()),
        ],
        client,
    );
    let answer = answered(&mut host, first, 1);
    assert!(
        answer["error"]["message"]
            .as_str()
            .is_some_and(|why| why.contains("engraver")),
        "{answer}"
    );
    assert!(!host.owns_an_application());
}

/// A window a client opened through the door, drawn.
fn opened_app(host: &mut Host, client: ClientId, seq: i32, app: &str, options: Value) -> i32 {
    let first = door(
        host,
        GUI_APP_OPEN,
        vec![
            OscType::Int(seq),
            OscType::String(app.into()),
            OscType::String(options.to_string()),
        ],
        client,
    );
    let answer = answered(host, first, seq);
    let window = answer["ok"]["window"].as_i64().expect("a window") as i32;
    until(host, "the window was never drawn", |h| {
        h.window_def(window).is_some()
    });
    window
}

/// A sequence of two notes, as a client hands one over.
fn two_notes() -> Value {
    json!({"events": [
        {"at": 0.0, "id": 1, "data": {"midinote": 60, "dur": 1.0}},
        {"at": 1.0, "id": 2, "data": {"midinote": 64, "dur": 1.0}},
    ]})
}

/// **A roll's dialog is numbered by the host**, as a score's is: the
/// notation mode asks what its page needs and the take does not say, and OK
/// turns it on in the same window, no note changed and what was said one
/// entry of its history.
#[cfg(feature = "notation")]
#[test]
fn a_roll_asks_what_its_page_needs_before_the_notation_mode() {
    use std::net::{Ipv4Addr, SocketAddr};

    let mut host = host();
    let client = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_991)));
    let def_id = opened_app(
        &mut host,
        client,
        1,
        "notes",
        json!({"sequence": two_notes()}),
    );
    let structure = host.audio.as_ref().unwrap().windows[&def_id].structure;
    let widget = |host: &Host, name: &str| host.own_widget_id(structure, AUDIO, name).unwrap();
    let notation = widget(&host, "dialog:notation");
    assert!(!dialog_up(&host, def_id, notation));
    let message = host.event_message(def_id, 1, vec![OscType::String("notation_mode".into())]);
    assert!(host.deliver(def_id, &message));
    until(&mut host, "the dialog never came up", |h| {
        dialog_up(h, def_id, notation)
    });
    let ok = widget(&host, "dialog:notation:ok");
    let click = host.event_message(ok, 2, vec![OscType::String("click".into())]);
    assert!(host.deliver(def_id, &click));
    let mode =
        |host: &mut Host| ask(host, def_id, json!({"member": {"verb": "editing"}}))["mode"].clone();
    until(&mut host, "the notation mode never came on", |h| {
        mode(h) == "notation"
    });
    let held = ask(
        &mut host,
        def_id,
        json!({"do": {"verb": "handle", "call": {"verb": "state"}}}),
    );
    let starts: Vec<Option<f64>> = held["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event["at"].as_f64())
        .collect();
    assert_eq!(starts, [Some(0.0), Some(1.0)], "no note moved: {held}");
    assert_eq!(held["format"], "events", "nor is it a page: {held}");
    let history = ask(&mut host, def_id, json!({"query": "history"}));
    assert_eq!(history["canUndo"], true, "what was said is kept: {history}");
}

/// **The MIDI input is the applications' while a roll is armed**, which the
/// front holds the device open for: a key played then sounds on their engine,
/// and nothing is handed over once the roll is let go.
#[test]
fn an_armed_roll_takes_the_midi_input() {
    use std::net::{Ipv4Addr, SocketAddr};

    let (engine, mut processed) = AppEngine::detached(48_000.0, 2);
    let mut host = Host::new();
    host.hold_audio_engine(Arc::new(Mutex::new(engine)));
    let client = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_994)));
    let args = json!({"sequence": two_notes()});
    let def_id = opened_app(&mut host, client, 1, "notes", args);
    let arm = |host: &mut Host, on: bool| {
        let call = json!({"verb": "sync", "armed": on});
        ask(host, def_id, json!({"do": {"verb": "set", "call": call}}));
        until(host, "the host was never told", |host| {
            host.tick_audio();
            host.applications_take_midi() == on
        });
    };
    let mut loudest = |host: &mut Host| {
        let mut out = vec![0.0f32; clausters_app_engine::BLOCK_SIZE * 2];
        let mut loudest = 0.0f32;
        for _ in 0..200 {
            host.tick_audio();
            processed.process_block(&mut out);
            loudest = out.iter().fold(loudest, |m, s| m.max(s.abs()));
            std::thread::sleep(std::time::Duration::from_micros(500));
        }
        loudest
    };
    assert!(!host.applications_take_midi());
    host.midi_to_applications("Keys", &[0x90, 60, 100], 0.0);
    assert_eq!(loudest(&mut host), 0.0);
    arm(&mut host, true);
    loudest(&mut host);
    host.midi_to_applications("Keys", &[0x90, 60, 100], 0.0);
    assert!(loudest(&mut host) > 0.01);
    arm(&mut host, false);
}

/// **A roll is an application of this host's**: a client hands its
/// sequence over, a script's change through the handle is an entry of the
/// window's history, two rolls over it walk one order on a transport each,
/// and the close hands the sequence back as it was left.
#[test]
fn a_client_opens_a_roll_in_the_hosts_application() {
    use std::net::{Ipv4Addr, SocketAddr};

    let mut host = host();
    let client = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_990)));
    let keys = opened_app(
        &mut host,
        client,
        1,
        "notes",
        json!({"sequence": two_notes(), "title": "keys"}),
    );
    let hertz = opened_app(
        &mut host,
        client,
        2,
        "notes",
        json!({"over": keys, "domain": "hz", "title": "hertz"}),
    );
    let one = ask(&mut host, keys, json!({"query": "transport"}));
    let other = ask(&mut host, hertz, json!({"query": "transport"}));
    assert_ne!(one["transport"], other["transport"], "a transport each");
    // a script's change: applied, then recorded under its label
    let applied = ask(
        &mut host,
        keys,
        json!({"do": {"verb": "handle", "call": {"verb": "apply", "inverse": true,
                "intent": {"intent": "remove", "id": 2}}}}),
    );
    assert_eq!(applied["applied"], true, "{applied}");
    let recorded = ask(
        &mut host,
        keys,
        json!({"do": {"verb": "handle", "label": "take it out", "call": {"verb": "record",
                "legs": [{"forward": {"intent": "remove", "id": 2},
                    "backward": applied["current"]}]}}}),
    );
    assert_eq!(recorded, true);
    // and the window was told, so a gesture after it is not overtaken
    host.take_effects();
    let at = ask(&mut host, keys, json!({"query": "history"}))["version"].clone();
    assert_eq!(json!(host.outbox.borrow().version(ack::Owner::Apps)), at);
    // the other roll reads it, and its history is the same one
    let len = ask(
        &mut host,
        hertz,
        json!({"do": {"verb": "handle", "call": {"verb": "len"}}}),
    );
    assert_eq!(len["len"], 1, "{len}");
    let history = ask(&mut host, hertz, json!({"query": "history"}));
    assert_eq!(history["undoLabel"], "take it out", "{history}");
    assert_eq!(ask(&mut host, hertz, json!({"do": {"verb": "undo"}})), true);
    let len = ask(
        &mut host,
        keys,
        json!({"do": {"verb": "handle", "call": {"verb": "len"}}}),
    );
    assert_eq!(len["len"], 2, "{len}");
    // **another sequence is another order**: its window walks nothing of
    // these two's
    let other = opened_app(
        &mut host,
        client,
        3,
        "notes",
        json!({"sequence": two_notes(), "title": "another"}),
    );
    assert_eq!(
        ask(&mut host, other, json!({"query": "history"}))["canUndo"],
        false
    );
    assert_eq!(
        ask(&mut host, other, json!({"do": {"verb": "undo"}})),
        false
    );
    // the transport, as a script plays it
    ask(
        &mut host,
        keys,
        json!({"do": {"verb": "play", "beat": 0.5}}),
    );
    assert_eq!(
        ask(&mut host, keys, json!({"do": {"verb": "playing"}})),
        true
    );
    assert_eq!(
        ask(&mut host, hertz, json!({"do": {"verb": "playing"}})),
        false
    );
    ask(&mut host, keys, json!({"do": {"verb": "stop"}}));
    // what the hand holds is each window's own
    let called = |host: &mut Host, seq: i32, window: i32, call: Value| {
        let first = door(
            host,
            GUI_APP_CALL,
            vec![
                OscType::Int(seq),
                OscType::Int(window),
                OscType::String(call.to_string()),
            ],
            client,
        );
        answered(host, first, seq)
    };
    called(
        &mut host,
        10,
        keys,
        json!({"do": {"verb": "select", "regions": [1]}}),
    );
    let held = called(&mut host, 11, keys, json!({"query": "selected"}));
    assert_eq!(held["ok"]["selected"], json!([1]), "{held}");
    let held = called(&mut host, 12, hertz, json!({"query": "selected"}));
    assert_eq!(held["ok"]["selected"], json!([]), "{held}");
    // the close hands the sequence back
    let closed = loop_closed(&mut host, client, keys);
    let left: Value = serde_json::from_str(&closed).unwrap();
    assert_eq!(
        left["sequence"]["events"].as_array().map(Vec::len),
        Some(2),
        "{left}"
    );
    assert!(host.owns_audio(hertz), "the other window goes on");
}

/// Closes window `window` by its door and answers what its opener is
/// handed on `/gui_closed`.
fn loop_closed(host: &mut Host, client: ClientId, window: i32) -> String {
    let first = door(
        host,
        GUI_APP_CALL,
        vec![
            OscType::Int(99),
            OscType::Int(window),
            OscType::String(json!({"do": {"verb": "close"}}).to_string()),
        ],
        client,
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut effects = first;
    loop {
        for effect in std::mem::take(&mut effects) {
            if let HostEffect::Send { msg, .. } = effect
                && msg.addr == GUI_CLOSED
                && msg.args.first() == Some(&OscType::Int(window))
                && let Some(OscType::String(left)) = msg.args.get(1)
            {
                return left.clone();
            }
        }
        assert!(std::time::Instant::now() < deadline, "never told it closed");
        std::thread::sleep(std::time::Duration::from_millis(5));
        effects = host.take_effects();
    }
}

/// **`--score`'s window saves where the host said**, and the file it read
/// is not written over: without a destination a Save asks where.
#[cfg(feature = "score")]
#[test]
fn a_score_the_host_opens_saves_where_it_was_told() {
    let folder = std::env::temp_dir().join(format!("host-own-score-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let (read, out) = (folder.join("read.abc"), folder.join("out.mei"));
    std::fs::write(&read, "X:1\nM:4/4\nL:1/4\nK:C\nC D E F|\n").unwrap();
    let mut host = host();
    let told = host
        .open_score_saving_to(read.to_str(), out.to_str(), "told")
        .unwrap();
    until(&mut host, "the window was never drawn", |h| {
        h.window_def(told).is_some()
    });
    let saved = ask(&mut host, told, json!({"do": {"verb": "save"}}));
    assert_eq!(saved["destination"], out.to_str().unwrap(), "{saved}");
    assert!(std::fs::read_to_string(&out).unwrap().contains("<mei"));
    let before = std::fs::read_to_string(&read).unwrap();
    ask(&mut host, told, json!({"do": {"verb": "close"}}));
    let alone = host
        .open_score_saving_to(read.to_str(), None, "alone")
        .unwrap();
    until(&mut host, "the window was never drawn", |h| {
        h.window_def(alone).is_some()
    });
    let refused = ask(&mut host, alone, json!({"do": {"verb": "save"}}));
    assert!(refused["raised"].is_string(), "{refused}");
    assert_eq!(std::fs::read_to_string(&read).unwrap(), before);
}

/// **What the engraver leaves out of a score of another format is said**,
/// as the window opens over it, as another is opened in it, and in a roll;
/// a score read whole says nothing.
#[cfg(feature = "score")]
#[test]
fn what_a_score_of_another_format_loses_is_said() {
    let folder = std::env::temp_dir().join(format!("host-unread-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let write = |name: &str, music: &str| {
        let path = folder.join(name);
        std::fs::write(&path, format!("X:1\nM:4/4\nL:1/4\nK:C\n{music}\n")).unwrap();
        path.to_str().unwrap().to_string()
    };
    let lossy = write("ends.abc", "|:C D E F|1 G A B c:|2 c4|]");
    let whole = write("whole.abc", "C D E F|");
    let mut host = host();
    let page = host
        .open_score_saving_to(Some(&lossy), None, "score")
        .unwrap();
    let again = write("again.abc", "|:C D E F|1 G A B c:|2 c4|]");
    // the files a window said it of, in the order it opened them
    let said = |h: &Host, id: i32| -> Vec<String> {
        let statuses = h.statuses();
        let lines = statuses.get(&id).into_iter().flat_map(|s| s.lines());
        lines
            .filter_map(|l| {
                l.text
                    .strip_suffix(": its first and second endings were not read")
            })
            .map(str::to_string)
            .collect()
    };
    until(&mut host, "the page never said it", |h| {
        said(h, page) == ["ends.abc"]
    });
    for (path, files) in [
        (&whole, vec!["ends.abc"]),
        (&again, vec!["ends.abc", "again.abc"]),
    ] {
        ask(
            &mut host,
            page,
            json!({"do": {"verb": "open_file", "path": path}}),
        );
        assert_eq!(said(&host, page), files, "{path}");
    }
    let roll = host.open_roll_file(Some(&lossy), None, "roll").unwrap();
    until(&mut host, "the roll never said it", |h| {
        said(h, roll) == ["ends.abc"]
    });
}

/// **A page over a sequence and a roll over it are one order**, through
/// the door: the page is opened beside the roll, an edit in either walks
/// back from the other, each with its own conversation and transport, and
/// a script reads the page's document where the window has it.
#[cfg(feature = "score")]
#[test]
fn a_roll_and_a_page_a_client_opens_are_one_order() {
    use std::net::{Ipv4Addr, SocketAddr};

    let mut host = host();
    let client = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_989)));
    let roll = opened_app(
        &mut host,
        client,
        1,
        "notes",
        json!({"sequence": two_notes(), "title": "roll"}),
    );
    let page = opened_app(
        &mut host,
        client,
        2,
        "score",
        json!({"over": roll, "title": "page", "how": {"division": 8}}),
    );
    let mei = ask(
        &mut host,
        page,
        json!({"do": {"verb": "page", "call": {"verb": "mei"}}}),
    );
    assert!(
        mei["mei"].as_str().is_some_and(|m| m.contains("<mei")),
        "{mei}"
    );
    assert_ne!(
        ask(&mut host, roll, json!({"query": "transport"}))["transport"],
        ask(&mut host, page, json!({"query": "transport"}))["transport"],
    );
    let applied = ask(
        &mut host,
        page,
        json!({"do": {"verb": "handle", "call": {"verb": "apply", "inverse": true,
                "intent": {"intent": "remove", "id": 2}}}}),
    );
    ask(
        &mut host,
        page,
        json!({"do": {"verb": "handle", "label": "out", "call": {"verb": "record",
                "legs": [{"forward": {"intent": "remove", "id": 2},
                    "backward": applied["current"]}]}}}),
    );
    assert_eq!(
        ask(&mut host, roll, json!({"query": "history"}))["undoLabel"],
        "out"
    );
    assert_eq!(ask(&mut host, roll, json!({"do": {"verb": "undo"}})), true);
    let len = ask(
        &mut host,
        page,
        json!({"do": {"verb": "handle", "call": {"verb": "len"}}}),
    );
    assert_eq!(len["len"], 2, "{len}");
    let closed = loop_closed(&mut host, client, page);
    let left: Value = serde_json::from_str(&closed).unwrap();
    assert!(left["mei"].is_string(), "{left}");
    assert_eq!(left["sequence"]["events"].as_array().map(Vec::len), Some(2));
}

/// **Close file lets the document go, and the window stays**: the client
/// is handed what the window left, the file it had is nobody's to bring
/// forward, a verb is refused with why, and a later document is the
/// host's own.
#[cfg(feature = "score")]
#[test]
fn a_score_window_lets_its_document_go_and_stays() {
    use std::net::{Ipv4Addr, SocketAddr};

    let folder = std::env::temp_dir().join(format!("host-score-file-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("kept.mei");
    let mut host = host();
    let client = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_992)));
    let first = door(
        &mut host,
        GUI_APP_OPEN,
        vec![
            OscType::Int(1),
            OscType::String("score".into()),
            OscType::String(json!({"title": "score"}).to_string()),
        ],
        client,
    );
    let window = answered(&mut host, first, 1)["ok"]["window"]
        .as_i64()
        .expect("a window") as i32;
    until(&mut host, "the window was never drawn", |h| {
        h.window_def(window).is_some()
    });
    ask(&mut host, window, json!({"do": {"verb": "new_file"}}));
    let saved = ask(
        &mut host,
        window,
        json!({"do": {"verb": "save", "path": path.to_str().unwrap()}}),
    );
    assert_eq!(saved["destination"], path.to_str().unwrap(), "{saved}");
    let written = std::fs::read_to_string(&path).unwrap();
    assert!(written.contains("<mei"), "{written}");
    let page = json!({"do": {"verb": "page", "call": {"verb": "mei"}}});
    assert_eq!(ask(&mut host, window, page.clone())["mei"], json!(written));
    let sheet = json!({"do": {"verb": "page", "call": {"verb": "sheet"}}});
    let contents = ask(&mut host, window, sheet.clone());
    assert!(contents["sheet"]["staves"].is_array(), "{contents}");
    ask(&mut host, window, json!({"do": {"verb": "close_file"}}));
    assert_eq!(
        ask(&mut host, window, json!({"query": "file"}))["empty"],
        true
    );
    assert!(host.window_def(window).is_some(), "the window stays");
    let refused = ask(
        &mut host,
        window,
        json!({"do": {"verb": "page", "call": {"verb": "mei"}}}),
    );
    assert_eq!(refused["why"], "no file is open", "{refused}");
    // nobody holds the file now: a read takes it, and it is the same
    ask(
        &mut host,
        window,
        json!({"do": {"verb": "open_file", "path": path.to_str().unwrap()}}),
    );
    let file = ask(&mut host, window, json!({"query": "file"}));
    assert_eq!(file["path"], path.to_str().unwrap(), "{file}");
    assert_eq!(file["dirty"], false, "{file}");
    // what the engraver mints for itself aside, it is what was written
    assert_eq!(ask(&mut host, window, sheet), contents);
    assert_eq!(
        ask(&mut host, window, json!({"query": "history"}))["canUndo"],
        false
    );
}

/// **An audio window asks unless its client keeps the work**: the host's
/// own asks, and so does one a client opened without saying it keeps what
/// the window edits -- an editor's menu, a script over a sound file the
/// window alone writes -- while one whose client says so (`keeps`) goes at
/// once.
#[test]
fn an_audio_window_asks_unless_its_client_keeps_the_work() {
    use std::net::{Ipv4Addr, SocketAddr};

    let mut host = host();
    let own = host.open_audio(None, "alone").expect("opened");
    until(&mut host, "the window was never drawn", |h| {
        h.window_def(own).is_some()
    });
    assert!(!host.close_request(own), "its owner is asked first");
    let client = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_993)));
    let open = |host: &mut Host, seq: i32, options: Value| {
        let asked = door(
            host,
            GUI_APP_OPEN,
            vec![
                OscType::Int(seq),
                OscType::String("audio".into()),
                OscType::String(options.to_string()),
            ],
            client,
        );
        let window = answered(host, asked, seq)["ok"]["window"]
            .as_i64()
            .expect("a window") as i32;
        until(host, "the window was never drawn", |h| {
            h.window_def(window).is_some()
        });
        window
    };
    let told = open(&mut host, 1, json!({"title": "told nothing"}));
    assert!(
        !host.close_request(told),
        "the window is the work's only holder"
    );
    let kept = open(&mut host, 2, json!({"title": "kept", "keeps": true}));
    assert!(host.close_request(kept), "it goes at once");
}

/// **The audio window's close form, the whole way through this host**: its
/// Save renders over the opened file, and only the confirmed write lets the
/// window go. A write that fails leaves the window, its work and the file on
/// disk as they were, and Cancel leaves them too.
#[cfg(unix)]
#[test]
fn an_audio_window_s_close_form_waits_for_the_write_in_the_host() {
    use std::os::unix::fs::PermissionsExt;

    let folder = std::env::temp_dir().join(format!("host-audio-close-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("take.wav");
    let source = take("close-form", 24_000);
    std::fs::copy(&source, &file).unwrap();
    let path = file.to_string_lossy().into_owned();
    let frames = |path: &str| {
        clausters_core::formats::pcm::Layout::open(path)
            .unwrap()
            .frames
    };

    let mut host = host();
    let def_id = opened(&mut host, &path);
    let widget = widget_of(&host, def_id);
    let structure = host.audio.as_ref().unwrap().windows[&def_id].structure;
    let id = |host: &Host, name: &str| host.own_widget_id(structure, AUDIO, name).unwrap();
    let form = id(&host, "dialog:close");
    let up = |host: &Host| dialog_up(host, def_id, form);
    let delete = host.event_message(
        widget,
        1,
        vec![
            OscType::String("delete".into()),
            OscType::Float(0.0),
            OscType::Float(12_000.0),
        ],
    );
    assert!(host.deliver(def_id, &delete));
    until(&mut host, "the edit never landed", |h| {
        ask(h, def_id, json!({"member": {"verb": "binding"}}))["dirty"] == true
    });
    let close = |host: &mut Host, seq: i32| {
        let close = host.event_message(def_id, seq, vec![OscType::String("close".into())]);
        assert!(host.deliver(def_id, &close));
    };
    let click = |host: &mut Host, name: &str, seq: i32| {
        let button = id(host, name);
        let click = host.event_message(button, seq, vec![OscType::String("click".into())]);
        assert!(host.deliver(def_id, &click));
    };

    // Cancel keeps it all
    close(&mut host, 2);
    until(&mut host, "the close form never came up", |h| up(h));
    click(&mut host, "dialog:close:cancel", 3);
    until(&mut host, "Cancel never took the form down", |h| !up(h));
    assert!(host.window_def(def_id).is_some());

    // a write that fails: the form went down with the answer
    close(&mut host, 4);
    until(&mut host, "the close form never came up", |h| up(h));
    let read_only = std::fs::Permissions::from_mode(0o444);
    std::fs::set_permissions(&file, read_only).unwrap();
    click(&mut host, "dialog:close:ok", 5);
    until(&mut host, "the form never went down", |h| !up(h));
    settled(&mut host, def_id);
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(host.window_def(def_id).is_some(), "the window stays");
    assert_eq!(frames(&path), 24_000, "the file is as it was");
    assert_eq!(
        ask(&mut host, def_id, json!({"member": {"verb": "binding"}}))["dirty"],
        true
    );

    // a write that lands lets the window go, the work in the file
    close(&mut host, 6);
    until(&mut host, "the close form never came up", |h| up(h));
    click(&mut host, "dialog:close:ok", 7);
    until(&mut host, "the window never went", |h| {
        h.window_def(def_id).is_none()
    });
    assert_eq!(frames(&path), 12_000, "the work is in the file");
    let _ = std::fs::remove_dir_all(&folder);
    let _ = std::fs::remove_file(&source);
}

/// **A play asks for the window's frames before the engine has taken
/// it.** The run that plays ends, and the window is told, before the
/// engine's next block takes the command, so the transport still reads
/// stopped when the front asks what the window needs. A front that found
/// nothing to tick for slept, and the play cursor stood still for seconds
/// while the pass sounded, until another event happened to wake it. The
/// window keeps the tick for a settling after its application answers,
/// as a playhead over the server's transport does after a push, and a
/// play that never lands gives it back.
#[test]
fn a_play_keeps_the_tick_until_the_engine_takes_it() {
    use std::net::{Ipv4Addr, SocketAddr};

    // an engine nothing processes: the play is never taken
    let mut host = host();
    let client = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_989)));
    let roll = opened_app(
        &mut host,
        client,
        1,
        "notes",
        json!({"sequence": two_notes(), "title": "keys"}),
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !host.tree_demand(roll, true).is_empty() {
        assert!(
            std::time::Instant::now() < deadline,
            "the roll never settled"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    ask(&mut host, roll, json!({"do": {"verb": "play"}}));
    assert_eq!(
        host.tree_demand(roll, true),
        vec![crate::host::activity::Reason::Playhead],
        "the play is asked for before the engine reads it rolling"
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !host.tree_demand(roll, true).is_empty() {
        assert!(
            std::time::Instant::now() < deadline,
            "a play that never lands kept the tick"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// **A stopped window of any application costs nothing**: with a client's
/// audio, multitrack, roll and symbolic score windows open and stopped, none
/// asks for a tick and the application has nothing that may land unasked. A
/// pass asks only where it plays, a stop gives that back, and a window closed
/// while it plays lets its transport and its demand go.
#[test]
fn a_stopped_or_closed_window_of_any_application_asks_for_nothing() {
    use std::net::{Ipv4Addr, SocketAddr};

    let path = take("quiet", 24_000);
    let (engine, mut processed) = AppEngine::detached(48_000.0, 2);
    let engine = Arc::new(Mutex::new(engine));
    let mut host = Host::new();
    host.hold_audio_engine(Arc::clone(&engine));
    // the device a detached engine has not got
    let running = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let device = {
        let running = Arc::clone(&running);
        std::thread::spawn(move || {
            let mut out = vec![0.0f32; clausters_app_engine::BLOCK_SIZE * 2];
            while running.load(std::sync::atomic::Ordering::Relaxed) {
                processed.process_block(&mut out);
                std::thread::sleep(std::time::Duration::from_micros(200));
            }
        })
    };
    let client = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_994)));
    let mut windows = vec![
        ("audio", opened(&mut host, &path)),
        (
            "multitrack",
            opened_app(
                &mut host,
                client,
                1,
                "multitrack",
                json!({"multitrack": {}, "title": "session"}),
            ),
        ),
        (
            "roll",
            opened_app(
                &mut host,
                client,
                2,
                "notes",
                json!({"sequence": two_notes(), "title": "keys"}),
            ),
        ),
    ];
    #[cfg(feature = "score")]
    windows.push((
        "score",
        opened_app(&mut host, client, 3, "score", json!({"title": "page"})),
    ));
    #[cfg(feature = "score")]
    {
        let score = windows[3].1;
        ask(&mut host, score, json!({"do": {"verb": "new_file"}}));
    }
    let quiet = |host: &Host, window: i32| host.tree_demand(window, true).is_empty();
    let busy = |_: &Host| {
        let mut engine = engine.lock().unwrap();
        engine.pump();
        engine.busy()
    };
    for &(kind, window) in &windows {
        until(&mut host, kind, |h| quiet(h, window) && !busy(h));
    }
    // one plays: only it asks
    let &(_, roll) = windows.iter().find(|(kind, _)| *kind == "roll").unwrap();
    ask(&mut host, roll, json!({"do": {"verb": "play"}}));
    assert!(busy(&host), "the pass may land unasked");
    for &(kind, window) in &windows {
        if window != roll {
            assert!(quiet(&host, window), "{kind} stands");
        }
    }
    ask(&mut host, roll, json!({"do": {"verb": "stop"}}));
    until(&mut host, "the stop never settled", |h| {
        quiet(h, roll) && !busy(h)
    });
    // and closed while it plays, nothing of it is left
    ask(&mut host, roll, json!({"do": {"verb": "play"}}));
    host.close_audio(roll);
    until(&mut host, "the closed window's transport never went", |h| {
        !busy(h)
    });
    assert!(host.tree_demand(roll, true).is_empty());
    windows.retain(|&(_, window)| window != roll);
    for &(kind, window) in &windows {
        host.close_audio(window);
        until(&mut host, kind, |h| !busy(h));
        assert!(host.tree_demand(window, true).is_empty(), "{kind}");
    }
    running.store(false, std::sync::atomic::Ordering::Relaxed);
    device.join().unwrap();
    let _ = std::fs::remove_file(&path);
}

/// **A score is an application of this host's**: a client opens it over
/// a document through the door, the engraver here draws its window, a
/// verb is its turn, its file is read and written here, a file a window
/// holds is not opened twice, and File > Close frees the window and tells
/// the client.
#[cfg(feature = "score")]
#[test]
fn a_client_opens_a_score_in_the_hosts_application() {
    use std::net::{Ipv4Addr, SocketAddr};

    let folder = std::env::temp_dir().join(format!("host-score-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let mut host = host();
    let client = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_991)));
    let first = door(
        &mut host,
        GUI_APP_OPEN,
        vec![
            OscType::Int(1),
            OscType::String("score".into()),
            OscType::String(json!({"title": "score"}).to_string()),
        ],
        client,
    );
    let window = answered(&mut host, first, 1)["ok"]["window"]
        .as_i64()
        .expect("a window") as i32;
    until(&mut host, "the window was never drawn", |h| {
        h.window_def(window).is_some()
    });
    assert!(
        matches!(
            host.head_clock_of(window, None),
            world::HeadClock::Transport(_)
        ),
        "its play cursor reads a transport of its own"
    );
    // named nothing, it has no document, and is told to make one
    assert_eq!(
        ask(&mut host, window, json!({"query": "file"}))["empty"],
        true
    );
    ask(&mut host, window, json!({"do": {"verb": "new_file"}}));
    assert_eq!(
        ask(&mut host, window, json!({"query": "file"}))["empty"],
        false
    );
    assert_eq!(
        ask(&mut host, window, json!({"query": "transport"}))["rolling"],
        false
    );
    let refused = ask(
        &mut host,
        window,
        json!({"do": {"verb": "act", "call": {"action": "articulation", "name": "stacc"}}}),
    );
    assert!(refused["refused"].is_string(), "{refused}");
    let path = folder.join("score.mei");
    let saved = ask(
        &mut host,
        window,
        json!({"do": {"verb": "save", "path": path.to_str().unwrap()}}),
    );
    assert_eq!(saved["destination"], path.to_str().unwrap(), "{saved}");
    let written = std::fs::read_to_string(&path).unwrap();
    assert!(written.contains("<mei"), "{written}");
    // the file it holds now brings it forward, for the host's own open
    let again = host
        .open_app_score_for(path.to_str(), None, None, json!({}), "again", None)
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !host
        .take_effects()
        .iter()
        .any(|e| matches!(e, HostEffect::Raise(id) if *id == window))
    {
        assert!(
            std::time::Instant::now() < deadline,
            "never brought forward"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!host.owns_audio(again));
    // a roll over the same file would write it as well: it is refused with
    // where the file is, and no window comes forward
    let there = "is open in another window, in the score editor";
    let raised = |seen: &[HostEffect]| seen.iter().any(|e| matches!(e, HostEffect::Raise(_)));
    let mut seen = door(
        &mut host,
        GUI_APP_OPEN,
        vec![
            OscType::Int(9),
            OscType::String("notes".into()),
            OscType::String(json!({"path": path}).to_string()),
        ],
        client,
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while reply_of(&seen, 9).is_none() {
        assert!(std::time::Instant::now() < deadline, "never answered");
        std::thread::sleep(std::time::Duration::from_millis(5));
        seen.extend(host.take_effects());
    }
    let answer = reply_of(&seen, 9).unwrap();
    let why = answer["error"]["message"].as_str().unwrap_or_default();
    assert!(why.ends_with(there), "{answer}");
    assert!(!raised(&seen), "a window came forward");
    // let go over a roll, the roll says it; and so it does of a file that
    // does not read
    let roll = host
        .open_app_notes_for(None, None, json!({}), "roll", None)
        .unwrap();
    until(&mut host, "the roll was never drawn", |h| {
        h.window_def(roll).is_some()
    });
    let grid = host.audio.as_ref().unwrap().windows[&roll].marks.unwrap();
    let broken = folder.join("broken.mid");
    std::fs::write(&broken, "no MIDI").unwrap();
    for (serial, (file, says)) in [(&path, there), (&broken, "broken.mid")]
        .into_iter()
        .enumerate()
    {
        let files = json!([file]).to_string();
        let dropped = ["dropped", "files", &files, "null"].map(|s| OscType::String(s.into()));
        let msg = host.event_message(grid, serial as i32 + 1, dropped.into());
        assert!(host.deliver(roll, &msg));
        until(&mut host, "the roll never said it", |h| {
            let statuses = h.statuses();
            let mut lines = statuses.get(&roll).into_iter().flat_map(|s| s.lines());
            lines.any(|line| line.text.contains(says))
        });
    }
    host.close_audio(roll);
    let close = host.event_message(
        window,
        2,
        vec![
            OscType::String("menu".into()),
            OscType::String("close".into()),
        ],
    );
    assert!(host.deliver(window, &close));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !host.take_effects().iter().any(
        |e| matches!(e, HostEffect::Send { to, msg } if *to == client && msg.addr == GUI_CLOSED),
    ) {
        assert!(
            std::time::Instant::now() < deadline,
            "the client never heard the close"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(host.window_def(window).is_none());
    let _ = std::fs::remove_dir_all(&folder);
}

/// **A multitrack window opened over nothing holds a new multitrack**, made
/// as File > New makes one: untitled, nothing to save, its verbs there; and
/// closing that multitrack leaves the window, holding none.
#[test]
fn a_multitrack_window_opens_over_a_new_one_and_outlives_its_last() {
    let mut host = host();
    let window = host.open_multitrack(None, "empty").unwrap();
    until(&mut host, "the empty window was never drawn", |host| {
        host.window_def(window).is_some()
    });
    let file = ask(&mut host, window, json!({"query":"file"}));
    assert!(file["object"].is_i64(), "a multitrack is open: {file}");
    assert_eq!(file["path"], Value::Null);
    assert_eq!(file["dirty"], false);
    assert_eq!(
        ask(&mut host, window, json!({"query":"history"}))["canUndo"],
        false
    );
    ask(&mut host, window, json!({"do":{"verb":"close_file"}}));
    assert!(
        host.window_def(window).is_some(),
        "the last multitrack is not the window"
    );
    assert_eq!(
        ask(&mut host, window, json!({"query":"file"})),
        json!({"empty":true})
    );
    assert_eq!(
        ask(&mut host, window, json!({"do":{"verb":"undo"}}))["why"],
        "no file is open"
    );
    host.close_audio(window);
}

/// **A file the editor cannot open is said to whoever asked**, and no
/// window is left of it.
#[test]
fn a_file_that_does_not_open_is_answered() {
    use std::net::{Ipv4Addr, SocketAddr};

    let mut host = host();
    let client = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_998)));
    let options = json!({"path": "/nowhere/at/all.wav"}).to_string();
    let first = door(
        &mut host,
        GUI_APP_OPEN,
        vec![
            OscType::Int(1),
            OscType::String("audio".into()),
            OscType::String(options),
        ],
        client,
    );
    let answer = answered(&mut host, first, 1);
    assert_eq!(answer["error"]["type"], "value", "{answer}");
    assert!(host.audio.as_ref().unwrap().windows.is_empty());
}

/// **A paste past what the view shows opens the view out to it**: the
/// view zoomed in by a hand, a paste landing past its right edge, and
/// the window's axis then holds the whole pasted span.
#[test]
fn a_paste_past_the_view_opens_it_out() {
    let path = take("paste-view", 24_000);
    let mut host = host();
    let def_id = opened(&mut host, &path);
    let widget = widget_of(&host, def_id);
    // a hand zooms in to the first quarter, and the window says so
    host.zoom_timeline(widget, 0.25, 0.0);
    let (nav, total) = host.timeline_nav(widget).expect("an axis");
    assert_eq!(total, 24_000);
    assert!(nav.len < 7_000.0, "zoomed in: {nav:?}");
    let view = host.event_message(
        widget,
        1,
        vec![
            OscType::String("view".into()),
            OscType::Double(nav.start),
            OscType::Double(nav.len),
        ],
    );
    assert!(host.deliver(def_id, &view));
    // a copy of the file's second half, pasted after the view's end
    let part = clausters_document::clipboard::SegmentPart {
        path: path.clone(),
        start: 12_000,
        frames: 12_000,
        fade_in: 0,
        fade_out: 0,
        fade_in_shape: Default::default(),
        fade_out_shape: Default::default(),
        channels: None,
        source_channels: 1,
        source_frames: 24_000,
        source_rate: 48_000.0,
    };
    let doc = clausters_document::clipboard::Clipboard::segments(1, 48_000.0, vec![part]).to_json();
    let at = nav.start + nav.len + 1_000.0;
    let paste = host.event_message(
        widget,
        2,
        vec![
            OscType::String("paste".into()),
            OscType::Double(at),
            OscType::String("segments".into()),
            OscType::String(doc),
        ],
    );
    assert!(host.deliver(def_id, &paste));
    assert_eq!(
        parts(&mut host, def_id).len(),
        3,
        "pasted: {:?}",
        parts(&mut host, def_id)
    );
    // the window applies what the paste left on the next tick
    until(&mut host, "the view never opened out", |h| {
        h.timeline_nav(widget).is_some_and(|(nav, total)| {
            total == 36_000 && nav.start <= at && nav.start + nav.len >= at + 12_000.0
        })
    });
    let _ = std::fs::remove_file(&path);
}

/// **A window closing leaves another's action waiting**: a save asked
/// of one window is answered with where it wrote, though a second
/// window closed while its render ran.
#[test]
fn a_window_closing_leaves_another_s_save_to_land() {
    let first = take("saving", 48_000);
    let second = take("closing", 4_800);
    let out =
        std::env::temp_dir().join(format!("host-audio-saving-out-{}.wav", std::process::id()));
    let mut host = host();
    let saving = opened(&mut host, &first);
    let closing = opened(&mut host, &second);
    let rx = host.ask_audio(
        saving,
        json!({"do": {"verb": "save",
                "request": {"path": out.to_string_lossy(), "format": "float"}}}),
    );
    host.close_audio(closing);
    let mut answer = None;
    until(&mut host, "the save was never answered", |_| {
        answer = rx.try_recv().ok();
        answer.is_some()
    });
    let saved = answer.unwrap().expect("the save is answered as it lands");
    assert_eq!(
        saved["destination"]["path"],
        json!(out.to_string_lossy()),
        "{saved}"
    );
    for path in [&first, &second] {
        let _ = std::fs::remove_file(path);
    }
    let _ = std::fs::remove_file(&out);
}

/// **Two new files are two files**: each a file of its own in the
/// working folder, so writing the second leaves the first as it was.
#[test]
fn two_new_files_in_one_window_are_two_files() {
    let mut host = host();
    let def_id = host.open_audio(None, "new").expect("opened");
    until(&mut host, "the window was never drawn", |h| {
        h.window_def(def_id).is_some()
    });
    let path_of = |host: &mut Host| {
        parts(host, def_id)[0]["path"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    let made = |host: &mut Host, channels: u32| {
        let made = ask(
            host,
            def_id,
            json!({"do": {"verb": "newFile",
                    "shape": {"channels": channels, "frames": 4_800, "rate": 48_000.0}}}),
        );
        assert!(made.get("raised").is_none(), "{made}");
        settled(host, def_id);
    };
    made(&mut host, 1);
    let first = path_of(&mut host);
    made(&mut host, 2);
    let second = path_of(&mut host);
    assert!(!first.is_empty() && !second.is_empty(), "{first} {second}");
    assert_ne!(first, second, "each new file is a file of its own");
}

/// A multitrack of one track and one box over a take, in a folder of its own.
fn song_file(tag: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    use clausters_apps::multitrack::file::MultitrackFile;
    use clausters_document::file::Source;
    use clausters_document::multitrack::{
        Automation, Content, Multitrack, Region, TakeLane, Track, Window as RegionWindow,
    };
    use clausters_document::{Document, Lifetime, NodeId, Opaque, SourceId, SourceRef};

    let folder = std::env::temp_dir().join(format!("host-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::rename(take(tag, 24_000), folder.join("take.wav")).unwrap();
    let content = Content::Window {
        window: RegionWindow {
            source: SourceRef {
                source: SourceId(1),
                lifetime: Lifetime::Session,
                generation: 0,
                range: None,
            },
            start: 0.0,
            duration: 0.5,
        },
        playrate: 1.0,
        args: Opaque::none(),
        looping: false,
    };
    let mut track = Track::new(NodeId(2), NodeId(3));
    track.take_lanes[0] = TakeLane {
        regions: vec![Region::new(
            NodeId(4),
            clausters_document::Second(0.0),
            clausters_document::Second(0.5),
            content,
        )],
        ..TakeLane::new(NodeId(3))
    };
    let mut gain = Automation::new(NodeId(5), Opaque(json!({"port": "gain"})));
    gain.points = [(0.0, 0.0), (0.5, 1.0)]
        .map(|(at, value)| clausters_document::Point {
            at: clausters_document::Second(at),
            value,
            data: Opaque::none(),
        })
        .to_vec();
    track.automation.push(gain);
    let doc = MultitrackFile::new(Document::empty())
        .with_multitrack(Multitrack {
            tracks: vec![track],
            ..Multitrack::default()
        })
        .with_source(SourceId(1), Source::file("take.wav", Lifetime::Session));
    let path = folder.join("song.clmt");
    std::fs::write(&path, serde_json::to_string(&doc).unwrap()).unwrap();
    (folder, path)
}

/// What the front does with a gesture's effects: each event reaches the
/// application that holds the window, and the application's turn runs.
fn delivered(host: &mut Host, effects: Vec<crate::host::gestures::GestureEffect>) {
    for effect in effects {
        if let crate::host::gestures::GestureEffect::Emit {
            def_id,
            widget_id,
            seq,
            args,
        } = effect
        {
            let message = host.event_message(widget_id, seq, args);
            host.deliver(def_id, &message);
        }
    }
    host.take_effects();
}

/// **The window knows which parameter a curve moves, and a hand on its
/// control is heard and never written**, through the host's application.
#[test]
fn a_hand_on_an_automated_control_reaches_the_playback_and_no_history() {
    use crate::host::gestures::GestureEffect;

    let (folder, path) = song_file("hold");
    let mut host = host();
    let def_id = host
        .open_multitrack(Some(path.to_str().unwrap()), "song")
        .expect("opened");
    until(&mut host, "the window was never drawn", |h| {
        h.window_def(def_id).is_some()
    });
    let structure = host.audio.as_ref().unwrap().windows[&def_id].structure;
    let widget = host.own_widget_id(structure, AUDIO, "widget").unwrap();
    // the parameter the header's dial shows, as the multitrack names it
    let shown = |h: &mut Host| {
        let props = ask(
            h,
            def_id,
            json!({"member": {"verb": "props", "widget": widget}}),
        );
        (props["automated"] == json!(["5", "gain"])).then(|| {
            let params = props["params"].as_array().expect("params").clone();
            let dial = params.chunks(3).find(|p| p[0] == "2" && p[1] == "gain");
            dial.expect("a dial")[2].as_i64().unwrap() as i32
        })
    };
    let mut param = None;
    until(&mut host, "the automated prop never came", |h| {
        param = shown(h);
        param.is_some()
    });
    let param = param.unwrap();
    let before = host.live_props(param)["value"].clone();
    let arg = |text: &str| OscType::String(text.into());
    for args in [
        vec![arg("begin"), OscType::Int(widget)],
        vec![OscType::Float(0.5)],
        vec![arg("end"), OscType::Int(widget)],
    ] {
        delivered(
            &mut host,
            vec![GestureEffect::Emit {
                def_id,
                widget_id: param,
                seq: 1,
                args,
            }],
        );
    }
    assert!(before.is_number(), "the window declares it: {before}");
    let state = ask(&mut host, def_id, json!({"member": {"verb": "state"}}));
    assert_ne!(state["tracks"][0]["level"], 0.5, "heard and not written");
    let history = ask(&mut host, def_id, json!({"query": "history"}));
    assert_eq!(history["canUndo"], false, "{history}");
    host.close_audio(def_id);
    let _ = std::fs::remove_dir_all(&folder);
}

/// **The space bar is the window's after a press on a tool of its
/// transport row.** Back to start (Rewind) took the focus, so the space bar pressed Rewind
/// again and nothing played.
#[test]
fn the_space_bar_plays_after_a_press_on_the_transport_row() {
    use crate::host::gestures::{GestureCtx, Gestures};
    use crate::host::widget::element::Key;

    let (folder, path) = song_file("space");
    let mut host = host();
    let def_id = host
        .open_multitrack(Some(path.to_str().unwrap()), "song")
        .expect("opened");
    until(&mut host, "the window was never drawn", |h| {
        h.window_def(def_id).is_some()
    });
    let ctx = GestureCtx::new(def_id, 1000, 560);
    let mut hand = Gestures::default();
    let rolling = |h: &mut Host| ask(h, def_id, json!({"query": "transport"}))["rolling"].clone();
    // back to the start, every application's tool by its verb
    let tool = host
        .layout_window(def_id, 1000, 560)
        .unwrap()
        .iter()
        .find(|p| p.widget.kind.as_element().and_then(|e| e.tool_verb()) == Some("to_start"))
        .unwrap()
        .rect;
    let at = (
        f64::from(tool.x + tool.w * 0.5),
        f64::from(tool.y + tool.h * 0.5),
    );
    let pressed = hand.press(&mut host, &ctx, at.0, at.1);
    delivered(&mut host, pressed);
    let released = hand.release(&mut host, &ctx, at.0, at.1);
    delivered(&mut host, released);
    assert_eq!(
        host.focused(),
        None,
        "a tool leaves the keys where they were"
    );
    let space = hand
        .press_key(&mut host, &ctx, Key::Char(' '), Some(at))
        .unwrap();
    delivered(&mut host, space);
    assert_eq!(rolling(&mut host), true);
    host.close_audio(def_id);
    let _ = std::fs::remove_dir_all(&folder);
}

/// **Another file opened in the window is seen as it is**: what a hand made of
/// the first one's view, its rows' heights and the part of its axis shown, is
/// not the second's, whose tracks are numbered alike. A window composed again
/// over the same file keeps both.
#[test]
fn another_multitrack_opened_in_the_window_takes_none_of_the_view() {
    let (folder, path) = song_file("first-view");
    let (other_folder, other) = song_file("second-view");
    let mut host = host();
    let def_id = host
        .open_multitrack(Some(path.to_str().unwrap()), "song")
        .expect("opened");
    let open = json!({"do": {"verb": "open", "path": other.to_str().unwrap()}});
    opens_as_new(&mut host, def_id, "inspector", open, &other);
    host.close_audio(def_id);
    let _ = std::fs::remove_dir_all(&folder);
    let _ = std::fs::remove_dir_all(&other_folder);
}

/// The same on a roll.
#[cfg(feature = "midi")]
#[test]
fn another_sequence_opened_in_the_window_takes_none_of_the_view() {
    let message = |tick, bytes| clausters_midi::TimedMessage { tick, bytes };
    let smf = clausters_midi::write_smf(
        &[message(0, [0x90, 60, 100]), message(1920, [0x80, 60, 0])],
        480,
    );
    let folder = std::env::temp_dir().join(format!("host-roll-view-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let [path, other] = ["one.mid", "two.mid"].map(|name| folder.join(name));
    std::fs::write(&path, &smf).unwrap();
    std::fs::write(&other, &smf).unwrap();
    let mut host = host();
    let def_id = host
        .open_roll_file(path.to_str(), None, "roll")
        .expect("opened");
    let open = json!({"do": {"verb": "open_file", "path": other.to_str().unwrap()}});
    opens_as_new(&mut host, def_id, "inspector", open, &other);
    host.close_audio(def_id);
    let _ = std::fs::remove_dir_all(&folder);
}

/// Zooms the view of window `def_id` by hand, has it composed again by verb
/// `panel`, which keeps it, and asks it to `open` the file `other`, which is
/// then seen as the first one was when it opened.
fn opens_as_new(host: &mut Host, def_id: i32, panel: &str, open: Value, other: &std::path::Path) {
    use crate::host::gestures::{GestureCtx, Gestures};

    until(host, "the window was never drawn", |h| {
        h.window_def(def_id).is_some()
    });
    let structure = host.audio.as_ref().unwrap().windows[&def_id].structure;
    let widget = host.own_widget_id(structure, AUDIO, "widget").unwrap();
    let seen = |h: &Host| {
        let shown = h.window_def(def_id).unwrap().find(widget).unwrap();
        let info = shown.kind.as_element().unwrap().info();
        let rows: Vec<_> = (info.into_iter())
            .filter(|(key, _)| key == "tracks")
            .collect();
        let vertical = shown.kind.editor().map(|e| (e.y_start, e.y_len));
        let axis = h.timeline_nav(widget).map(|(v, _)| (v.start, v.len));
        ((rows, vertical), axis)
    };
    let opened = seen(host);
    let rect = host
        .layout_window(def_id, 1000, 560)
        .unwrap()
        .iter()
        .find(|p| p.widget.id == Some(widget))
        .unwrap()
        .rect;
    let y = f64::from(rect.y) + 20.0;
    let mut hand = Gestures::default();
    let mut ctx = GestureCtx::new(def_id, 1000, 560);
    hand.wheel(host, &ctx, f64::from(rect.x + rect.w) - 60.0, y, 4.0);
    ctx.ctrl = true;
    hand.wheel(host, &ctx, f64::from(rect.x) + 10.0, y, 4.0);
    let left = seen(host);
    assert_ne!(left.0, opened.0, "the rows are taller");
    assert_ne!(left.1, opened.1, "and the axis closer");
    ask(host, def_id, json!({"do": {"verb": panel}}));
    assert_eq!(seen(host), left, "composed again over the same file");
    let answer = ask(host, def_id, open);
    assert!(answer.get("raised").is_none(), "{answer}");
    until(host, "the other file never came", |h| {
        h.registry.get(def_id).unwrap().props["dock_tip"] == other.to_str().unwrap()
    });
    assert_eq!(seen(host), opened, "another file");
}

/// **A script's edit is not a change the hand was overtaken by**: the window
/// draws it at once, so a gesture made after it is applied, whether it is
/// the window's first. Both reach the host's outbox as the version it names.
#[test]
fn a_gesture_after_a_script_s_edit_is_not_refused() {
    let (folder, path) = song_file("after-script");
    let mut host = host();
    let def_id = host
        .open_multitrack(Some(path.to_str().unwrap()), "song")
        .expect("opened");
    until(&mut host, "the window was never drawn", |h| {
        h.window_def(def_id).is_some()
    });
    let handle = |host: &mut Host, call: Value| {
        ask(
            host,
            def_id,
            json!({"do": {"verb": "handle", "call": call}}),
        )
    };
    let state = handle(&mut host, json!({"verb": "state"}));
    let mut tracks = state["tracks"].clone();
    tracks[0]["level"] = json!(0.5);
    let applied = handle(
        &mut host,
        json!({"verb": "apply", "intent": {"intent": "settracks", "tracks": tracks}}),
    );
    assert_eq!(applied["applied"], true, "{applied}");
    host.take_effects();
    let at = ask(&mut host, def_id, json!({"query": "history"}))["version"].clone();
    assert_eq!(
        json!(host.outbox.borrow().version(ack::Owner::Apps)),
        at,
        "the window is told"
    );
    host.close_audio(def_id);
    let _ = std::fs::remove_dir_all(&folder);
}

/// **Quitting is asked once over every application's unsaved work**: two
/// editors in one dock, each with an edit, put one question up at the dock's
/// close, naming both; Cancel keeps everything, a second close then asks
/// again, Save all saves both through their own Save and only then closes
/// everything; and a close that nobody answers is closed at the second.
#[test]
fn a_quit_asks_once_over_every_application() {
    use crate::host::{DockClose, OscType};

    let paths = [take("quit-a", 24_000), take("quit-b", 24_000)];
    let mut host = host();
    host.dock = true;
    let windows: Vec<i32> = paths.iter().map(|p| opened(&mut host, p)).collect();
    for (n, &def_id) in windows.iter().enumerate() {
        let widget = widget_of(&host, def_id);
        let delete = host.event_message(
            widget,
            n as i32 + 1,
            vec![
                OscType::String("delete".into()),
                OscType::Float(0.0),
                OscType::Float(12_000.0),
            ],
        );
        assert!(host.deliver(def_id, &delete));
    }
    until(&mut host, "the edits never marked the titles", |h| {
        windows
            .iter()
            .all(|&w| h.window_title(w).is_some_and(|t| t.starts_with('*')))
    });
    until(
        &mut host,
        "the applications never said what would be lost",
        |h| h.at_risk.len() == 2,
    );
    let mut fx = Vec::new();
    let question = |host: &mut Host| {
        until(host, "the question never came up", |h| h.question.is_some());
        asked(host)
    };
    let click = |host: &mut Host, window: i32, button: i32| {
        let click = host.event_message(button, 9, vec![OscType::String("click".into())]);
        assert!(host.deliver(window, &click));
    };
    // asked, and cancelled
    assert_eq!(host.dock_close(&mut fx), DockClose::Asked);
    let (window, ids) = question(&mut host);
    let says = host.window_defs[&window]
        .find(ids.dialog)
        .map(|w| format!("{:?}", w.kind));
    let says = says.unwrap_or_default();
    assert!(says.contains("Save changes before quitting?"), "{says}");
    click(&mut host, window, ids.cancel);
    assert!(host.question.is_none() && host.quit.is_none());
    // asked again, and not answered: the second close ends it
    assert_eq!(host.dock_close(&mut fx), DockClose::Asked);
    question(&mut host);
    assert_eq!(host.dock_close(&mut fx), DockClose::All);
    assert!(host.question.is_none());
    // asked, and Save all: closes once both are written
    assert_eq!(host.dock_close(&mut fx), DockClose::Asked);
    let (window, ids) = question(&mut host);
    click(&mut host, window, ids.save);
    assert_eq!(saving(&host), Some(windows[0]));
    // each window comes forward as it is saved, one after the other
    let seen = until(&mut host, "the quit never ended", |h| h.quit.is_none());
    let raised: Vec<i32> = seen
        .iter()
        .filter_map(|e| match e {
            HostEffect::Raise(id) => Some(*id),
            _ => None,
        })
        .collect();
    assert_eq!(raised, windows, "each shown in turn");
    for &w in &windows {
        let title = host.window_title(w).unwrap();
        assert!(!title.starts_with('*'), "{title} was not saved");
    }
    for path in &paths {
        let _ = std::fs::remove_file(path);
    }
}

/// The question that is up: its window and its form's widgets.
fn asked(host: &Host) -> (i32, clausters_apps::closing::Ids) {
    let question = host.question.as_ref().expect("the question is up");
    (question.window, question.ids.form)
}

/// The window whose document a quit is saving.
fn saving(host: &Host) -> Option<i32> {
    match &host.quit {
        Some(crate::host::quit::Quitting::Saving(saving)) => saving.at.window,
        _ => None,
    }
}

/// **A document left unticked is not saved, and the quit ends without it**:
/// the list goes from the pane on screen round the dock's tabs, the saving
/// button says how many it saves, and what was let go of holds its work to
/// the end.
#[test]
fn a_quit_saves_the_ticked_and_lets_go_of_the_rest() {
    use crate::host::dock::Dock;
    use crate::host::{DockClose, OscType};

    let paths: Vec<_> = (0..3)
        .map(|n| take(&format!("quit-tick-{n}"), 24_000))
        .collect();
    let mut host = host();
    host.dock = true;
    let windows: Vec<i32> = paths.iter().map(|p| opened(&mut host, p)).collect();
    for &w in &windows {
        let delete = host.event_message(
            widget_of(&host, w),
            1,
            vec![
                OscType::String("delete".into()),
                OscType::Float(0.0),
                OscType::Float(12_000.0),
            ],
        );
        assert!(host.deliver(w, &delete));
    }
    until(&mut host, "never said what would be lost", |h| {
        h.at_risk.len() == 3
    });
    // the second is on screen
    let mut dock = Dock::new((900, 400), host.metrics.resolved(1.0));
    for &w in &windows {
        dock.add(w);
    }
    dock.select(windows[1]).unwrap();
    host.note_dock(&dock, true);
    assert_eq!(host.dock_close(&mut Vec::new()), DockClose::Asked);
    let (window, ids) = asked(&host);
    let ticks = host.question.as_ref().unwrap().ids.ticks.clone();
    assert_eq!(ticks.len(), 3);
    let label = |host: &Host| {
        let button = host.window_defs[&window].find(ids.save).unwrap();
        format!("{:?}", button.kind)
    };
    assert!(label(&host).contains("Save all"));
    // the third of the dock is the second of the list
    let untick = host.event_message(ticks[1], 2, vec![OscType::Int(0)]);
    assert!(host.deliver(window, &untick));
    assert!(label(&host).contains("Save 2 of 3"), "{}", label(&host));
    let click = host.event_message(ids.save, 3, vec![OscType::String("click".into())]);
    assert!(host.deliver(window, &click));
    let mut seen = std::mem::take(&mut host.pending_effects);
    seen.extend(until(&mut host, "the quit never ended", |h| {
        h.quit.is_none()
    }));
    let raised: Vec<i32> = seen
        .iter()
        .filter_map(|e| match e {
            HostEffect::Raise(id) => Some(*id),
            _ => None,
        })
        .collect();
    assert_eq!(raised, [windows[1], windows[0]], "from the one on screen");
    assert!(
        seen.iter()
            .any(|e| matches!(e, HostEffect::DockClose(DockClose::All))),
        "it ended: {seen:?}"
    );
    let left: Vec<Option<i32>> = host.at_risk.iter().map(|doc| doc.window).collect();
    assert_eq!(left, [Some(windows[2])], "held to the end, and not saved");
    for path in &paths {
        let _ = std::fs::remove_file(path);
    }
}

/// **A document with no file yet is asked where over its own window, and the
/// next waits for the answer**: a place not given calls the quit off with the
/// rest untouched, and the next close goes over them again to the end.
#[test]
fn a_save_all_waits_for_each_place_and_stops_at_one_not_given() {
    use crate::host::{DockClose, OscType};

    let folder = std::env::temp_dir().join(format!("host-save-all-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let mut host = host();
    host.dock = true;
    let windows: Vec<i32> = (0..2)
        .map(|n| {
            let multitrack = json!({"tracks": [{"id": 1, "name": "a", "takeLanes": [{"id": 2}]}]});
            host.open_multitrack_over(multitrack, &format!("song {n}"), None)
                .expect("opened")
        })
        .collect();
    for &w in &windows {
        until(&mut host, "the window was never drawn", |h| {
            h.window_def(w).is_some()
        });
        let edited = ask(
            &mut host,
            w,
            json!({"do": {"verb": "handle", "call": {"verb": "apply",
                "intent": {"intent": "setmarker", "marker": 7, "at": 1.0}}}}),
        );
        assert_eq!(edited["applied"], true, "{edited}");
    }
    until(&mut host, "never said what would be lost", |h| {
        h.at_risk.len() == 2
    });
    let dialogs: Vec<i32> = windows
        .iter()
        .map(|w| {
            let structure = host.audio.as_ref().unwrap().windows[w].structure;
            host.own_widget_id(structure, AUDIO, "dialog:file").unwrap()
        })
        .collect();
    let save_all = |host: &mut Host| {
        assert_eq!(host.dock_close(&mut Vec::new()), DockClose::Asked);
        let (window, ids) = asked(host);
        let click = host.event_message(ids.save, 9, vec![OscType::String("click".into())]);
        assert!(host.deliver(window, &click));
    };
    save_all(&mut host);
    until(&mut host, "the first was never asked where", |h| {
        h.file_dialog_up(dialogs[0])
    });
    assert!(!host.file_dialog_up(dialogs[1]), "one at a time");
    // no place given: called off, the second never asked
    let cancel = host.event_message(dialogs[0], 10, vec![OscType::String("cancel".into())]);
    assert!(host.deliver(windows[0], &cancel));
    until(&mut host, "the quit was never called off", |h| {
        h.quit.is_none()
    });
    assert!(!host.file_dialog_up(dialogs[1]));
    assert_eq!(host.at_risk.len(), 2, "nothing was let go");
    // again, a place given to each
    save_all(&mut host);
    for (n, &w) in windows.iter().enumerate() {
        let path = folder.join(format!("{n}.clmt"));
        choose_in(&mut host, w, dialogs[n], &path.display().to_string());
    }
    until(&mut host, "the quit never ended", |h| h.quit.is_none());
    assert!(host.at_risk.is_empty());
    assert!(folder.join("0.clmt").exists() && folder.join("1.clmt").exists());
    let _ = std::fs::remove_dir_all(&folder);
}

/// **A running host goes to another project when it is told**: at once with
/// nothing to lose, its applications' windows closed and their opener told;
/// with work unsaved it asks as a quit does, stays where it is when that is
/// cancelled, and answers the folder it is in either way. A folder that is no
/// project is refused and changes nothing.
#[test]
fn a_running_host_is_told_its_project() {
    use clausters_core::formats::project::Project;
    use std::net::{Ipv4Addr, SocketAddr};

    let dir = std::env::temp_dir().join(format!("host-project-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let one = Project::create(&dir.join("one")).unwrap();
    let two = Project::create(&dir.join("two")).unwrap();
    let said = |p: &Project| json!({"ok": {"root": p.root().to_string_lossy()}});
    let client = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_997)));
    let mut host = host();
    let mut seq = 0;
    let mut tell = |host: &mut Host, folder: Option<&str>| {
        seq += 1;
        let mut args = vec![OscType::Int(seq)];
        args.extend(folder.map(|f| OscType::String(f.into())));
        (seq, door(host, GUI_PROJECT, args, client))
    };
    let root = |p: &Project| p.root().to_string_lossy().into_owned();

    let (n, fx) = tell(&mut host, None);
    assert_eq!(reply_of(&fx, n).unwrap(), json!({"ok": {"root": null}}));
    let (n, fx) = tell(&mut host, Some(&root(&one)));
    assert_eq!(reply_of(&fx, n).unwrap(), said(&one), "nothing to lose");
    let (n, fx) = tell(&mut host, Some(&dir.to_string_lossy()));
    let refused = reply_of(&fx, n).unwrap();
    assert_eq!(refused["error"]["type"], "value", "{refused}");
    assert_eq!(host.project(), Some(&one));

    // work unsaved in a window: the question, and cancelled it stays
    let path = take("project-turn", 24_000);
    let window = opened(&mut host, &path);
    let delete = host.event_message(
        widget_of(&host, window),
        1,
        vec![
            OscType::String("delete".into()),
            OscType::Float(0.0),
            OscType::Float(12_000.0),
        ],
    );
    assert!(host.deliver(window, &delete));
    until(&mut host, "never said what would be lost", |h| {
        h.at_risk.len() == 1
    });
    let (n, fx) = tell(&mut host, Some(&root(&two)));
    assert!(reply_of(&fx, n).is_none(), "it waits for the hand");
    let (m, fx) = tell(&mut host, None);
    assert!(reply_of(&fx, m).is_some(), "and still says where it is");
    let (question, ids) = asked(&host);
    let cancel = host.event_message(ids.cancel, 2, vec![OscType::String("click".into())]);
    assert!(host.deliver(question, &cancel));
    let fx = host.take_effects();
    assert_eq!(reply_of(&fx, n).unwrap(), said(&one), "it stayed");
    assert!(host.owns_audio(window));

    // let go of, it changes and the window goes
    let (n, _) = tell(&mut host, Some(&root(&two)));
    let (question, ids) = asked(&host);
    let discard = host.event_message(ids.discard, 3, vec![OscType::String("click".into())]);
    assert!(host.deliver(question, &discard));
    let fx = host.take_effects();
    assert_eq!(reply_of(&fx, n).unwrap(), said(&two));
    until(&mut host, "the window never closed", |h| {
        !h.owns_audio(window)
    });
    assert_eq!(host.project(), Some(&two));
    let (n, fx) = tell(&mut host, Some(""));
    assert_eq!(reply_of(&fx, n).unwrap(), json!({"ok": {"root": null}}));
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_dir_all(&dir);
}

/// **The applications' engine has the defs of the host's project**, over the
/// user's, and follows the host to another.
#[test]
fn the_engine_has_the_defs_of_the_host_s_project() {
    use clausters_core::formats::project::{Data, Project};
    use std::net::{Ipv4Addr, SocketAddr};

    let dir = std::env::temp_dir().join(format!("host-defs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let song = Project::create(&dir.join("song")).unwrap();
    let user = dir.join("user");
    for (folder, name) in [(song.root(), "theirs"), (user.as_path(), "mine")] {
        let kept = folder.join("defs/synthdefs");
        std::fs::create_dir_all(&kept).unwrap();
        let spec = json!({"name": name, "ugens": [
            {"kind": "Out", "inputs": [{"const": 0.0}, {"const": 0.5}]}]});
        std::fs::write(kept.join(format!("{name}.json")), spec.to_string()).unwrap();
    }
    let (engine, _processed) = AppEngine::detached(48_000.0, 2);
    let engine = Arc::new(Mutex::new(engine));
    let mut host = Host::new();
    let data = Data {
        only: None,
        user: Some(user.to_string_lossy().into_owned()),
    };
    host.keep_defs(data, Box::new(crate::host::native::store::open));
    host.hold_audio_engine(Arc::clone(&engine));
    let client = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_996)));
    let has = |name: &str| engine.lock().unwrap().translator().has_def(name);
    // asked for, so it is open
    door(&mut host, GUI_ENGINE, vec![OscType::Int(1)], client);
    until(&mut host, "the user's def never came", |_| has("mine"));
    assert!(!has("theirs"));
    let mut tell = |folder: &str| {
        let args = vec![OscType::Int(2), OscType::String(folder.into())];
        door(&mut host, GUI_PROJECT, args, client);
    };
    let deadline = || std::time::Instant::now() + std::time::Duration::from_secs(10);
    let wait = |why: &str, done: &dyn Fn() -> bool| {
        let end = deadline();
        while !done() {
            assert!(std::time::Instant::now() < end, "{why}");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    tell(&song.root().to_string_lossy());
    wait("the project's def never came", &|| has("theirs"));
    assert!(has("mine"), "the user's are under it");
    tell("");
    wait("the project's def stayed", &|| !has("theirs"));
    assert!(has("mine"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// **A client asks the host for its applications' engine**: the answer
/// waits until the engine is open, and an engine with no segment (one a
/// test drives by hand) says a client has nothing to reach it through.
#[test]
fn a_client_is_told_where_the_engine_is_served() {
    use std::net::{Ipv4Addr, SocketAddr};
    let mut host = host();
    let client = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_998)));
    let first = door(&mut host, GUI_ENGINE, vec![OscType::Int(7)], client);
    let answer = answered(&mut host, first, 7);
    let message = answer["error"]["message"].as_str().unwrap_or_default();
    assert!(message.contains("no segment"), "{answer}");
    // asked again once open, it is answered at once
    let again = door(&mut host, GUI_ENGINE, vec![OscType::Int(8)], client);
    assert_eq!(again.len(), 1, "answered on the packet that asked");
}

/// **A client in the host's program reaches the applications' engine through
/// the application's thread**: its packet is served there, its reply kept
/// for the program under its tag, and samples it decoded are installed as a
/// buffer the engine's server knows.
#[test]
fn a_programs_client_is_served_on_the_applications_thread() {
    use clausters_core::wire::osc::encode;
    let mut host = host();
    let packet = |addr: &str, args: Vec<OscType>| {
        encode(&OscPacket::Message(OscMessage {
            addr: addr.into(),
            args,
        }))
        .unwrap()
    };
    host.engine_send(packet("/server_status", vec![]), 3)
        .unwrap();
    let mut said = Vec::new();
    until(&mut host, "the engine never answered", |h| {
        said.extend(h.take_engine_said());
        !said.is_empty()
    });
    let EngineSaid::Reply { peer, bytes } = &said[0] else {
        panic!("a reply, not {said:?}");
    };
    assert_eq!(*peer, 3, "under the tag that asked");
    let OscPacket::Message(reply) = clausters_core::wire::osc::decode_packet(bytes).unwrap() else {
        panic!("a message");
    };
    assert_eq!(reply.addr, "/server_status.reply");
    host.engine_samples(9, 4, 2, 48_000.0, vec![0.5; 64])
        .unwrap();
    let mut said = Vec::new();
    until(&mut host, "the samples were never installed", |h| {
        said.extend(h.take_engine_said());
        said.iter().any(|s| matches!(s, EngineSaid::Samples { .. }))
    });
    assert!(said.contains(&EngineSaid::Samples {
        token: 9,
        result: Ok(())
    }));
    assert!(
        host.engine_clock().is_some(),
        "the clock reads once it is open"
    );
}

/// **A client that quits the application is one of the holders the host's
/// question asks about**: it is told what the applications would lose as
/// that changes, its own documents and theirs are named in one question,
/// Save all tells it to save its own and, once it says it did, saves the
/// applications' through their own Save, and then it is told to end.
#[test]
fn a_quit_asks_once_over_the_applications_and_the_client_that_quits() {
    use crate::host::quit::Quitting;
    use crate::host::{GUI_DOCK, GUI_DOCK_QUIT, GUI_DOCK_UNSAVED, OscType};
    use std::net::{Ipv4Addr, SocketAddr};

    let mut host = host();
    host.dock = true;
    let client = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_901)));
    let dock = |host: &mut Host, seq: i32, call: Value| {
        door(
            host,
            GUI_DOCK,
            vec![OscType::Int(seq), OscType::String(call.to_string())],
            client,
        )
    };
    let told = |fx: &[HostEffect], addr: &str| -> Option<Value> {
        fx.iter().find_map(|e| match e {
            HostEffect::Send { msg, .. } if msg.addr == addr => match msg.args.first() {
                Some(OscType::String(json)) => serde_json::from_str(json).ok(),
                _ => None,
            },
            _ => None,
        })
    };
    dock(&mut host, 1, json!({"verb": "own_quit"}));
    let path = take("quit-owner", 24_000);
    let window = opened_app(&mut host, client, 2, "audio", json!({"path": path}));
    settled(&mut host, window);
    let widget = widget_of(&host, window);
    let delete = host.event_message(
        widget,
        1,
        vec![
            OscType::String("delete".into()),
            OscType::Float(0.0),
            OscType::Float(12_000.0),
        ],
    );
    assert!(host.deliver(window, &delete));
    // told, once the edit is in
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let unsaved = loop {
        let said = told(&host.take_effects(), GUI_DOCK_UNSAVED);
        if let Some(said) = said.filter(|u| u["unsaved"].as_array().is_some_and(|l| !l.is_empty()))
        {
            break said;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "never told what would be lost"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert_eq!(unsaved["unsaved"][0]["window"], window);
    dock(
        &mut host,
        3,
        json!({"verb": "own_unsaved", "unsaved": [{"window": 4, "title": "a.py"}]}),
    );
    // one question over both
    let app = window;
    let mut fx = Vec::new();
    assert_eq!(host.dock_close(&mut fx), DockClose::Asked);
    let (window, ids) = asked(&host);
    let listed = format!("{:?}", host.window_defs[&window]);
    let name = std::path::Path::new(&path)
        .file_name()
        .unwrap()
        .to_string_lossy();
    assert!(
        listed.contains("a.py") && listed.contains(&*name),
        "a window's files go by their own names: {listed}"
    );
    // Save all: the client is told to save its own, the application saves
    let click = host.event_message(ids.save, 9, vec![OscType::String("click".into())]);
    assert!(host.deliver(window, &click));
    let fx = std::mem::take(&mut host.pending_effects);
    assert_eq!(
        told(&fx, GUI_DOCK_QUIT),
        Some(json!({"do": "save", "window": 4, "title": "a.py"})),
        "{fx:?}"
    );
    assert_eq!(saving(&host), Some(4));
    // a close meanwhile asks again: what is waited for is the hand
    assert_eq!(host.dock_close(&mut Vec::new()), DockClose::Asked);
    let (again, ids) = asked(&host);
    let click = host.event_message(ids.save, 10, vec![OscType::String("click".into())]);
    assert!(host.deliver(again, &click));
    assert!(
        host.window_title(app).is_some_and(|t| t.starts_with('*')),
        "the application waits for the client"
    );
    assert_eq!(
        told(&host.take_effects(), GUI_DOCK_QUIT),
        Some(json!({"do": "save", "window": 4, "title": "a.py"})),
        "told again"
    );
    // the client saved: the application saves, and the client is told to end
    let mut fx = dock(&mut host, 4, json!({"verb": "saved", "saved": true}));
    assert_eq!(saving(&host), Some(app));
    fx.extend(until(&mut host, "the application never saved", |h| {
        h.quit == Some(Quitting::Ending)
    }));
    assert!(!host.window_title(app).unwrap().starts_with('*'));
    assert!(
        fx.iter()
            .any(|e| matches!(e, HostEffect::Raise(id) if *id == app)),
        "its window comes forward as it is saved"
    );
    assert_eq!(
        told(&fx, GUI_DOCK_QUIT),
        Some(json!({"do": "quit"})),
        "{fx:?}"
    );
    assert_eq!(host.quit, Some(Quitting::Ending));
    let _ = std::fs::remove_file(&path);
}

/// **A hand's edit that renders is told when it lands**: a reverse in an
/// audio window a client opened moves the context once its render is in,
/// a later tick than the gesture, and the opener hears it then
/// (`/gui_app_changed`) as it hears an edit that renders nothing.
#[test]
fn a_hand_s_edit_that_renders_is_told_when_it_lands() {
    use std::net::{Ipv4Addr, SocketAddr};

    let path = take("told", 24_000);
    let mut host = host();
    let client = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_995)));
    let options = json!({"path": path, "title": "take"}).to_string();
    let first = door(
        &mut host,
        GUI_APP_OPEN,
        vec![
            OscType::Int(1),
            OscType::String("audio".into()),
            OscType::String(options),
        ],
        client,
    );
    let opened = answered(&mut host, first, 1);
    let window = opened["ok"]["window"].as_i64().expect("a window") as i32;
    until(&mut host, "the window was never drawn", |h| {
        h.window_def(window).is_some()
    });
    settled(&mut host, window);
    let before = ask(&mut host, window, json!({"query": "version"}))["version"]
        .as_i64()
        .expect("a version");
    let reverse = host.event_message(
        widget_of(&host, window),
        1,
        vec![
            OscType::String("reverse".into()),
            OscType::Double(0.0),
            OscType::Double(12_000.0),
        ],
    );
    assert!(host.deliver(window, &reverse));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let told = loop {
        let heard = host.take_effects().into_iter().find_map(|e| match e {
            HostEffect::Send { to, msg } if to == client && msg.addr == GUI_APP_CHANGED => {
                match msg.args.get(1) {
                    Some(OscType::Long(version)) if *version > before => Some(*version),
                    _ => None,
                }
            }
            _ => None,
        });
        if let Some(version) = heard {
            break version;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the opener never heard the reverse"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    let now = ask(&mut host, window, json!({"query": "version"}))["version"]
        .as_i64()
        .expect("a version");
    assert_eq!(told, now, "told the version the reverse left");
    host.close_audio(window);
    let _ = std::fs::remove_file(&path);
}

/// **The applications' windows are listed, and one no client holds is
/// taken by its id**: the list says each window's application and whether
/// a client holds it; the first client to take a window opened by the
/// host holds it and hears a hand's edit, another is refused, and so is a
/// take that names another application.
#[test]
fn a_window_no_client_holds_is_listed_and_taken_by_its_id() {
    use std::net::{Ipv4Addr, SocketAddr};

    let path = take("listed", 24_000);
    let mut host = host();
    let window = opened(&mut host, &path);
    let first = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_993)));
    let second = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_994)));
    let list = |host: &mut Host, seq: i32| {
        let asked = door(host, GUI_APP_LIST, vec![OscType::Int(seq)], first);
        answered(host, asked, seq)["ok"].clone()
    };
    let listed = list(&mut host, 1);
    assert_eq!(listed[0]["window"], window, "{listed}");
    assert_eq!(listed[0]["app"], "audio");
    assert_eq!(
        listed[0]["held"], false,
        "the host opened it, and no client holds it"
    );
    let take = |host: &mut Host, seq: i32, app: &str, from: ClientId| {
        let options = json!({"window": window}).to_string();
        let asked = door(
            host,
            GUI_APP_OPEN,
            vec![
                OscType::Int(seq),
                OscType::String(app.into()),
                OscType::String(options),
            ],
            from,
        );
        answered(host, asked, seq)
    };
    assert_eq!(take(&mut host, 2, "score", first)["error"]["type"], "value");
    assert_eq!(take(&mut host, 3, "audio", first)["ok"]["window"], window);
    assert_eq!(list(&mut host, 4)[0]["held"], true);
    let refused = take(&mut host, 5, "audio", second);
    assert_eq!(
        refused["error"]["type"], "value",
        "another client holds it: {refused}"
    );
    // a hand's edit is told the client that took it
    let reverse = host.event_message(
        widget_of(&host, window),
        1,
        vec![
            OscType::String("reverse".into()),
            OscType::Double(0.0),
            OscType::Double(12_000.0),
        ],
    );
    assert!(host.deliver(window, &reverse));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        let told = host.take_effects().into_iter().any(|e| {
            matches!(e, HostEffect::Send { to, msg }
                if to == first && msg.addr == GUI_APP_CHANGED)
        });
        if told {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the client that took it never heard the hand"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    host.close_audio(window);
    let _ = std::fs::remove_file(&path);
}

/// **A client lets go of a window it holds, and another takes it**: the
/// release answers what the window would leave, the list says no client
/// holds it, and only then does a second client's take go through; a
/// client that does not hold it cannot let it go.
#[test]
fn a_window_let_go_of_is_taken_by_another_client() {
    use std::net::{Ipv4Addr, SocketAddr};

    let path = take("released", 24_000);
    let mut host = host();
    let window = opened(&mut host, &path);
    let first = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_991)));
    let second = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_992)));
    let take = |host: &mut Host, seq: i32, from: ClientId| {
        let options = json!({"window": window}).to_string();
        let asked = door(
            host,
            GUI_APP_OPEN,
            vec![
                OscType::Int(seq),
                OscType::String("audio".into()),
                OscType::String(options),
            ],
            from,
        );
        answered(host, asked, seq)
    };
    let release = |host: &mut Host, seq: i32, from: ClientId| {
        let asked = door(
            host,
            GUI_APP_RELEASE,
            vec![OscType::Int(seq), OscType::Int(window)],
            from,
        );
        answered(host, asked, seq)
    };
    assert_eq!(take(&mut host, 1, first)["ok"]["window"], window);
    let refused = release(&mut host, 2, second);
    assert_eq!(refused["error"]["type"], "value", "{refused}");
    let let_go = release(&mut host, 3, first);
    assert!(let_go["ok"].get("left").is_some(), "{let_go}");
    let asked = door(&mut host, GUI_APP_LIST, vec![OscType::Int(4)], second);
    let listed = answered(&mut host, asked, 4);
    assert_eq!(listed["ok"][0]["held"], false);
    // **the list says the file each window's document is in**
    assert_eq!(listed["ok"][0]["path"], json!(path), "{listed}");
    assert_eq!(take(&mut host, 5, second)["ok"]["window"], window);
    host.close_audio(window);
    let _ = std::fs::remove_file(&path);
}

/// **A script's verb reaches the view of a window with no chrome**: the
/// roll `edit` opens bare names the view its verbs address, so a
/// transposition performed as the window's verb moves what the client
/// selected, and nothing else.
#[test]
fn a_script_s_verb_reaches_the_view_of_a_bare_window() {
    use std::net::{Ipv4Addr, SocketAddr};

    let mut host = host();
    let client = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_989)));
    let window = opened_app(
        &mut host,
        client,
        1,
        "notes",
        json!({"sequence": two_notes(), "title": "up", "chrome": false}),
    );
    let pitches = |host: &mut Host| {
        let read = ask(host, window, json!({"read": {}}));
        read["sequence"]["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["data"]["midinote"].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(pitches(&mut host), [json!(60), json!(64)]);
    // the client marks the first note, as `select` marks it
    let first = door(
        &mut host,
        GUI_APP_CALL,
        vec![
            OscType::Int(2),
            OscType::Int(window),
            OscType::String(json!({"do": {"verb": "select", "regions": [1]}}).to_string()),
        ],
        client,
    );
    answered(&mut host, first, 2);
    assert!(
        host.window_main(window).is_some(),
        "the roll is the window's main view"
    );
    let ctx = crate::host::gestures::GestureCtx::new(window, 800, 400);
    let effects = crate::host::gestures::Gestures::default().command(&mut host, &ctx, "step_up");
    for effect in effects {
        if let crate::host::gestures::GestureEffect::Emit {
            def_id,
            widget_id,
            seq,
            args,
        } = effect
        {
            let message = host.event_message(widget_id, seq, args);
            assert!(host.deliver(def_id, &message));
        }
    }
    until(&mut host, "the notes never moved", |h| {
        pitches(h) == [json!(61.0), json!(64)]
    });
}

/// **A client whose connection closed lets go of its windows**: the host
/// hears a TCP or WebSocket client go, and every application window it
/// held is the host's own again, taken by the next client that asks.
#[test]
fn a_client_that_went_lets_go_of_its_windows() {
    use std::net::{Ipv4Addr, SocketAddr};

    let mut host = host();
    let gone = ClientId::Tcp(7);
    let next = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_988)));
    let window = opened_app(
        &mut host,
        gone,
        1,
        "notes",
        json!({"sequence": two_notes(), "title": "left"}),
    );
    let listed = |host: &mut Host, seq: i32| {
        let asked = door(host, GUI_APP_LIST, vec![OscType::Int(seq)], next);
        answered(host, asked, seq)["ok"][0]["held"].clone()
    };
    assert_eq!(listed(&mut host, 2), true);
    // a client's sequence is in no file
    let asked = door(&mut host, GUI_APP_LIST, vec![OscType::Int(9)], next);
    assert_eq!(answered(&mut host, asked, 9)["ok"][0]["path"], Value::Null);
    host.client_left(gone);
    until(&mut host, "the window was never let go of", |h| {
        listed(h, 3) == false
    });
    let options = json!({"window": window}).to_string();
    let asked = door(
        &mut host,
        GUI_APP_OPEN,
        vec![
            OscType::Int(4),
            OscType::String("notes".into()),
            OscType::String(options),
        ],
        next,
    );
    assert_eq!(answered(&mut host, asked, 4)["ok"]["window"], window);
}

#[test]
fn a_client_on_udp_that_stops_renewing_lets_go_of_its_windows() {
    use std::net::{Ipv4Addr, SocketAddr};

    use super::LEASE;

    let mut host = host();
    let quiet = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_987)));
    let renewing = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_989)));
    let connected = ClientId::Tcp(3);
    let open = |host: &mut Host, client, seq, title: &str| {
        opened_app(
            host,
            client,
            seq,
            "notes",
            json!({"sequence": two_notes(), "title": title}),
        )
    };
    let lost = open(&mut host, quiet, 1, "quiet");
    let kept = open(&mut host, renewing, 2, "renewing");
    let held = open(&mut host, connected, 3, "connected");
    let holds = |host: &mut Host, seq: i32| -> Vec<(i64, bool)> {
        let asked = door(host, GUI_APP_LIST, vec![OscType::Int(seq)], connected);
        answered(host, asked, seq)["ok"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| (w["window"].as_i64().unwrap(), w["held"].as_bool().unwrap()))
            .collect()
    };
    let t0 = web_time::Instant::now();
    // a hold's time starts when the front first looks at it
    let next = host.lapse_holds(t0).expect("a hold on UDP runs out");
    assert_eq!(next, t0 + LEASE);
    let half = t0 + LEASE / 2;
    door(&mut host, GUI_APP_RENEW, vec![], renewing);
    host.renew_holds(renewing, half);
    assert_eq!(host.lapse_holds(half), Some(t0 + LEASE));
    // the quiet one's time ran out; the renewed one's and the connection's
    // did not
    assert_eq!(host.lapse_holds(t0 + LEASE), Some(half + LEASE));
    until(
        &mut host,
        "the quiet client's window was never let go of",
        |h| holds(h, 4).contains(&(i64::from(lost), false)),
    );
    let listed = holds(&mut host, 5);
    assert!(listed.contains(&(i64::from(kept), true)), "{listed:?}");
    assert!(listed.contains(&(i64::from(held), true)), "{listed:?}");
    // with none of its own held, the client keeps no time
    door(&mut host, GUI_APP_RENEW, vec![], quiet);
    assert_eq!(host.lapse_holds(t0 + LEASE), Some(half + LEASE));
}

/// A record in memory two hosts share, as two runs share a file.
#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Option<Vec<u8>>>>);

impl crate::host::remember::Record for Shared {
    fn read(&self) -> Option<Vec<u8>> {
        self.0.lock().unwrap().clone()
    }
    fn write(&self, bytes: Vec<u8>) -> Result<(), String> {
        *self.0.lock().unwrap() = Some(bytes);
        Ok(())
    }
}

/// **A project is found as it was left**: the applications' windows open
/// over its files are the host's entry of it, kept as they open and close,
/// and a host that goes into the project opens them again; a file that is
/// gone is left out.
#[test]
fn a_project_opens_the_windows_it_was_left_with() {
    use crate::host::remember::{HOST_ENTRY, Projects};
    let folder = std::env::temp_dir().join(format!("host-project-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let project = clausters_core::formats::project::Project::told(folder.clone());
    let root = folder.to_string_lossy().into_owned();
    let record = Shared::default();
    let kept_path = take("kept-in-project", 4_800);
    let gone_path = take("gone-from-project", 4_800);

    let mut first = host();
    first.set_project(Some(project.clone())).unwrap();
    first.keep_projects(Projects::kept_by(Box::new(record.clone())), true);
    let kept = opened(&mut first, &kept_path);
    let gone = opened(&mut first, &gone_path);
    let entry = |host: &mut Host| host.projects.entry(&root, HOST_ENTRY);
    until(&mut first, "the windows were never kept", |h| {
        entry(h).is_some_and(|e| e["windows"].as_array().is_some_and(|w| w.len() == 2))
    });
    assert_eq!(entry(&mut first).unwrap()["windows"][0]["path"], kept_path);
    assert_eq!(entry(&mut first).unwrap()["windows"][0]["app"], "audio");
    assert!(first.window_def(kept).is_some() && first.window_def(gone).is_some());
    let _ = std::fs::remove_file(&gone_path);

    // the next run, in the same project: the window over the file still there
    let mut next = host();
    next.set_project(Some(project)).unwrap();
    next.keep_projects(Projects::kept_by(Box::new(record.clone())), true);
    until(&mut next, "the window was never opened again", |h| {
        h.project_windows().len() == 1
    });
    let again = next.project_windows()[0];
    until(&mut next, "it was never drawn", |h| {
        h.window_def(again).is_some()
    });
    let tip = next
        .registry
        .get(again)
        .and_then(|el| el.props.get("dock_tip"))
        .cloned();
    assert_eq!(tip, Some(json!(kept_path)));
    let _ = std::fs::remove_file(&kept_path);
    let _ = std::fs::remove_dir(&folder);
}

/// **A take is found as it was left in the project**: the audio editor's
/// window over the take keeps with the document, and a sound file has no
/// room for it, so the project keeps it by the file's path; the window
/// opened over the file again finds its zoom.
#[test]
fn an_audio_window_finds_its_zoom_in_the_project() {
    use crate::host::remember::{HOST_ENTRY, Projects};
    let folder = std::env::temp_dir().join(format!("host-zoom-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let root = folder.to_string_lossy().into_owned();
    let path = take("zoom-in-project", 48_000);
    let mut host = host();
    host.set_project(Some(clausters_core::formats::project::Project::told(
        folder.clone(),
    )))
    .unwrap();
    host.keep_projects(Projects::kept_by(Box::new(Shared::default())), false);
    let window = opened(&mut host, &path);
    let take_view = widget_of(&host, window);
    let mut effects = Vec::new();
    host.set_props(
        take_view,
        vec![
            ("view_start".into(), json!(12_000.0)),
            ("view_len".into(), json!(6_000.0)),
        ],
        &mut effects,
    );
    let nav = |host: &Host, id: i32| host.timeline_nav(id).map(|(v, _)| (v.start, v.len));
    assert_eq!(nav(&host, take_view), Some((12_000.0, 6_000.0)));
    // the gesture's end tells it, and the project keeps it by the path
    assert!(host.kept_to_tell(window).is_some(), "the zoom moved");
    host.closed_by_user(window);
    until(&mut host, "the window never closed", |h| {
        !h.owns_audio(window)
    });
    let entry = host.projects.entry(&root, HOST_ENTRY).expect("kept");
    assert_eq!(entry["documents"][&path]["take"]["view_len"], 6_000.0);
    assert!(entry.get("windows").is_none(), "no window is open over it");

    let again = opened(&mut host, &path);
    let view = widget_of(&host, again);
    until(&mut host, "the zoom never came back", |h| {
        nav(h, view) == Some((12_000.0, 6_000.0))
    });
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_dir(&folder);
}

/// **An answer that edits nothing moves no view**: after a cut and its undo,
/// which keep the window's length, a copy leaves it where it was, and a paste
/// past its end opens it to the end of what it put in.
#[test]
fn the_view_after_an_undone_cut_stays() {
    let path = take("view-undone", 48_000);
    let mut host = host();
    let def_id = opened(&mut host, &path);
    let widget = widget_of(&host, def_id);
    let nav = |h: &Host| {
        let (nav, total) = h.timeline_nav(widget).expect("an axis");
        (nav.start, nav.len, total)
    };
    assert_eq!(nav(&host), (0.0, 48_000.0, 48_000));
    let verb = |host: &mut Host, on: i32, args: Vec<OscType>| {
        let event = host.event_message(on, 1, args);
        assert!(host.deliver(def_id, &event));
    };
    let span = |tag: &str| {
        vec![
            OscType::String(tag.into()),
            OscType::Double(12_000.0),
            OscType::Double(12_000.0),
        ]
    };
    verb(&mut host, widget, span("copy_cut"));
    until(&mut host, "the cut never landed", |h| nav(h).2 == 36_000);
    verb(&mut host, def_id, vec![OscType::String("undo".into())]);
    until(&mut host, "the undo never landed", |h| nav(h).2 == 48_000);
    let left = nav(&host);
    assert_eq!(left, (0.0, 36_000.0, 48_000), "an edit does not zoom");
    verb(&mut host, widget, span("copy"));
    ask(&mut host, def_id, json!({"query": "file"}));
    assert_eq!(nav(&host), left);
    host.close_audio(def_id);
    let _ = std::fs::remove_file(&path);
}

/// **A window with no file open names none**: its title is the
/// application's, and so is what a script reads of it.
#[test]
fn a_window_whose_file_was_closed_names_none() {
    let path = take("closed-title", 4_800);
    let mut host = host();
    let def_id = opened(&mut host, &path);
    assert!(host.window_title(def_id).unwrap().contains("closed-title"));
    let close = host.event_message(def_id, 1, vec![OscType::String("close_file".into())]);
    assert!(host.deliver(def_id, &close));
    until(&mut host, "the title still names it", |h| {
        !h.window_title(def_id).unwrap().contains("closed-title")
    });
    host.close_audio(def_id);
    let _ = std::fs::remove_file(&path);
}

/// **The working folder deleted under an open editor**: the peaks of the
/// file it opened are a cache, measured again as the window comes back,
/// the folder made again; the samples an edit wrote there went for good,
/// so a save over them refuses and says why, and an undo past the edit
/// gives back a take that saves.
#[test]
fn a_working_folder_deleted_under_the_window() {
    let path = take("folder-gone", 48_000);
    let out = std::env::temp_dir().join(format!(
        "host-audio-folder-gone-out-{}.wav",
        std::process::id()
    ));
    let mut host = host();
    let def_id = opened(&mut host, &path);
    let reverse = host.event_message(
        widget_of(&host, def_id),
        1,
        vec![
            OscType::String("reverse".into()),
            OscType::Double(0.0),
            OscType::Double(12_000.0),
        ],
    );
    assert!(host.deliver(def_id, &reverse));
    until(&mut host, "the reverse never landed", |h| {
        parts(h, def_id).len() > 1
    });
    settled(&mut host, def_id);
    let edited = parts(&mut host, def_id);
    let render = edited[0]["path"].as_str().unwrap().to_string();
    let peaks = edited[1]["peaks"].as_str().unwrap().to_string();
    assert_eq!(edited[1]["path"], json!(path), "the file opened, after it");
    let folder = std::path::Path::new(&peaks).parent().unwrap().to_path_buf();
    assert!(folder.starts_with(crate::host::workspace::root()));
    // the editor's own folder, which it made
    std::fs::remove_dir_all(&folder).unwrap();
    let back = host.event_message(
        def_id,
        3,
        vec![
            OscType::String(clausters_apps::on_disk::BACK.into()),
            OscType::Int(1),
        ],
    );
    assert!(host.deliver(def_id, &back));
    until(&mut host, "the peaks were never measured again", |_| {
        std::path::Path::new(&peaks).is_file()
    });
    assert!(
        !std::path::Path::new(&render).exists(),
        "a render is no cache"
    );
    let save = |host: &mut Host| {
        ask(
            host,
            def_id,
            json!({"do": {"verb": "save", "request": {"path": out.to_string_lossy()}}}),
        )
    };
    let refused = save(&mut host);
    assert_eq!(
        refused["why"],
        json!(clausters_apps::audio::editor::GONE),
        "{refused}"
    );
    assert!(!out.exists());
    let undo = host.event_message(def_id, 4, vec![OscType::String("undo".into())]);
    assert!(host.deliver(def_id, &undo));
    until(&mut host, "the undo never landed", |h| {
        parts(h, def_id).len() == 1
    });
    let saved = save(&mut host);
    assert_eq!(
        saved["destination"]["path"],
        json!(out.to_string_lossy()),
        "{saved}"
    );
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&out);
}

/// **A host whose engine processes its blocks**, as a device would.
fn host_playing() -> Host {
    let (engine, mut processed) = AppEngine::detached(48_000.0, 2);
    let mut host = Host::new();
    host.hold_audio_engine(Arc::new(Mutex::new(engine)));
    std::thread::spawn(move || {
        let mut out = vec![0.0f32; clausters_app_engine::BLOCK_SIZE * 2];
        // ends with the test's process, as a device's thread would with it
        loop {
            processed.process_block(&mut out);
            std::thread::sleep(std::time::Duration::from_micros(300));
        }
    });
    host
}

/// **A cursor placed in the file shown while another plays is where the
/// play cursor stands once that pass ends on its own.** Back to start was
/// taken while the other file rolled, so the transport was left alone, and
/// the pass then stopped where the other file goes back to: the window
/// drew its play cursor there, at a place in the other file's frames, and
/// nothing moved it.
#[test]
fn a_cursor_placed_while_another_file_plays_is_where_its_pass_leaves_the_transport() {
    use crate::host::gestures::{GestureCtx, GestureEffect, Gestures};

    let a = take("ended-a", 9_600);
    let b = take("ended-b", 48_000);
    let mut host = host_playing();
    let def_id = opened(&mut host, &a);
    ask(
        &mut host,
        def_id,
        json!({"do": {"verb": "openFile", "paths": [b.clone()]}}),
    );
    settled(&mut host, def_id);
    let ctx = GestureCtx::new(def_id, 1000, 560);
    let mut hand = Gestures::default();
    let mut verb = |host: &mut Host, name: &str| {
        for effect in hand.command(host, &ctx, name) {
            if let GestureEffect::Emit {
                def_id,
                widget_id,
                seq,
                args,
            } = effect
            {
                let message = host.event_message(widget_id, seq, args);
                host.deliver(def_id, &message);
            }
        }
        host.take_effects();
    };
    // the play cursor drawn over the file shown, and its position cursor
    let lines = |host: &Host| {
        let id = widget_of(host, def_id);
        let state = host.timelines().state(host.timeline_key(id)?)?;
        let clocks = host.head_clocks(def_id, None);
        Some((state.head_at(clocks.at(Some(id)))?, state.cursor))
    };
    let transport = |host: &mut Host| ask(host, def_id, json!({"query": "transport"}));
    verb(&mut host, "to_end");
    // the first file plays from a cursor of its own, and the second is shown
    ask(
        &mut host,
        def_id,
        json!({"do": {"verb": "openFile", "paths": [a.clone()]}}),
    );
    ask(
        &mut host,
        def_id,
        json!({"do": {"verb": "locate", "at": 0.05}}),
    );
    verb(&mut host, "pause");
    until(&mut host, "the first file never played", |h| {
        transport(h)["state"]["rolling"] == true
    });
    ask(
        &mut host,
        def_id,
        json!({"do": {"verb": "openFile", "paths": [b.clone()]}}),
    );
    verb(&mut host, "to_start");
    until(&mut host, "the pass never ended", |h| {
        transport(h)["state"]["rolling"] == false
    });
    until(
        &mut host,
        "the play cursor never stood on the cursor",
        |h| lines(h) == Some((0.0, 0.0)),
    );
    assert_eq!(
        transport(&mut host)["focused"],
        true,
        "the file shown plays next"
    );
    host.close_audio(def_id);
    let _ = std::fs::remove_file(&a);
    let _ = std::fs::remove_file(&b);
}

/// **A script's step of the history is told to the windows**: an undo a
/// script asks for carries no stamp and has nothing of its own to correct,
/// so it answers nothing, and still the host names the version it left --
/// in the window it stepped and in one opened after it -- so the next
/// gesture of either is applied, not refused as overtaken.
#[test]
fn a_script_s_undo_is_told_to_the_windows() {
    use std::net::{Ipv4Addr, SocketAddr};

    let path = take("script-undo", 24_000);
    let mut host = host();
    let def_id = opened(&mut host, &path);
    let set = ask(
        &mut host,
        def_id,
        json!({"do": {"verb": "act", "call": {"verb": "setmarkers", "markers": [[0.1, "a"]]}}}),
    );
    assert_eq!(set["changed"], true, "{set}");
    let version =
        |host: &mut Host| ask(host, def_id, json!({"query": "history"}))["version"].clone();
    let before = version(&mut host);
    let stamp = host.outbox.borrow().version(ack::Owner::Apps);
    ask(
        &mut host,
        def_id,
        json!({"do": {"verb": "event", "addr": "/gui_event",
            "args": [def_id, 0, stamp, "undo"]}}),
    );
    host.take_effects();
    let at = version(&mut host);
    assert_ne!(at, before, "the undo moved the context");
    assert_eq!(
        json!(host.outbox.borrow().version(ack::Owner::Apps)),
        at,
        "the window is told"
    );
    // a window opened after it names it too
    let client = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_991)));
    opened_app(
        &mut host,
        client,
        1,
        "notes",
        json!({"sequence": two_notes(), "title": "keys"}),
    );
    host.take_effects();
    let now = version(&mut host);
    assert_eq!(json!(host.outbox.borrow().version(ack::Owner::Apps)), now);
    host.close_audio(def_id);
    let _ = std::fs::remove_file(&path);
}

/// **A script's verb on an application's window, played as a front plays
/// it** (`/gui_verb`): the front performs what the host hands it, and the
/// answer the asker is sent is read back.
fn verb_of_script(host: &mut Host, client: ClientId, window: i32, verb: &str) -> Vec<OscType> {
    use crate::host::gestures::{GestureCtx, GestureEffect, Gestures};
    let msg = OscMessage {
        addr: GUI_VERB.into(),
        args: vec![OscType::Int(window), OscType::String(verb.into())],
    };
    let mut effects = host.handle_packet(OscPacket::Message(msg), client);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        for effect in std::mem::take(&mut effects) {
            match effect {
                HostEffect::Perform { window, verb, from } => {
                    host.hear(window, &verb, from);
                    let ctx = GestureCtx::new(window, 1, 1);
                    for done in Gestures::default().command(host, &ctx, &verb) {
                        if let GestureEffect::Emit {
                            def_id,
                            widget_id,
                            seq,
                            args,
                        } = done
                        {
                            let message = host.event_message(widget_id, seq, args);
                            host.deliver(def_id, &message);
                        }
                    }
                    host.performed(window);
                }
                HostEffect::Send { to, msg } if to == client && msg.addr == GUI_PERFORMED => {
                    return msg.args;
                }
                _ => {}
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{verb} was never answered"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
        effects = host.take_effects();
    }
}

/// **A script's verb is answered once its render has landed, and with the
/// reason when the window refuses it** (`/gui_performed`): a reverse asked
/// right after another finds the first's render done instead of the file's
/// pending work, and a redo with nothing undone says why it did nothing.
#[test]
fn a_script_s_verb_waits_for_its_render_and_says_a_refusal() {
    use std::net::{Ipv4Addr, SocketAddr};

    let path = take("script-verb", 2_000_000);
    let mut host = host();
    let def_id = opened(&mut host, &path);
    let client = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_992)));
    let all = verb_of_script(&mut host, client, def_id, "select_all");
    assert_eq!(all.len(), 2, "{all:?}");
    let first = verb_of_script(&mut host, client, def_id, "reverse");
    assert_eq!(first.len(), 2, "done, with no reason: {first:?}");
    let pending = ask(&mut host, def_id, json!({"query": "actions"}))["save"]["pending"].clone();
    assert_eq!(pending, false, "answered once the render landed");
    let second = verb_of_script(&mut host, client, def_id, "reverse");
    assert_eq!(second.len(), 2, "not refused for pending work: {second:?}");
    assert_eq!(
        ask(&mut host, def_id, json!({"query": "history"}))["canUndo"],
        true
    );
    let redo = verb_of_script(&mut host, client, def_id, "redo");
    assert!(
        matches!(redo.get(2), Some(OscType::String(why)) if why.contains("nothing to redo")),
        "a refusal is said: {redo:?}"
    );
    let unknown = verb_of_script(&mut host, client, def_id, "no_such_verb");
    assert!(
        matches!(unknown.get(2), Some(OscType::String(why)) if why.contains("no such verb")),
        "{unknown:?}"
    );
    host.close_audio(def_id);
    let _ = std::fs::remove_file(&path);
}

/// Each leaf of a dock: its `remember` name, and its id.
type Leaves = Vec<(String, Option<i32>)>;

/// **The panels of a window's dock, by name**: the dock's own widget, and
/// each of its children's `remember` name with its id.
fn dock_of(host: &Host, def_id: i32) -> Option<(i32, Leaves)> {
    fn find(widget: &Widget) -> Option<&Widget> {
        if matches!(widget.kind, WidgetKind::Dock { .. }) {
            return Some(widget);
        }
        widget.children.iter().find_map(find)
    }
    let dock = find(host.window_def(def_id)?)?;
    let leaves = dock
        .children
        .iter()
        .map(|c| {
            (
                c.remember
                    .as_ref()
                    .map(|r| r.name.clone())
                    .unwrap_or_default(),
                c.id,
            )
        })
        .collect();
    Some((dock.id?, leaves))
}

/// **A multitrack's mixer is a band over its tracks**: shown or hidden by
/// its verb, the ruler and the tracks keep their rectangle, the band stands
/// along their foot over them, and what it covers of them is clipped away;
/// the column beside them takes its room as it did.
#[test]
fn a_multitrack_s_mixer_stands_over_the_tracks_and_takes_no_room() {
    use crate::host::gestures::{GestureCtx, GestureEffect, Gestures};

    let mut host = host();
    let client = ClientId::Udp(std::net::SocketAddr::from((
        std::net::Ipv4Addr::LOCALHOST,
        57_997,
    )));
    let multitrack = json!({"tracks": [
        {"id": 1, "name": "a", "takeLanes": [{"id": 2}]},
        {"id": 3, "name": "b", "takeLanes": [{"id": 4}]}]});
    let options = json!({"multitrack": multitrack, "title": "untitled"}).to_string();
    let first = door(
        &mut host,
        GUI_APP_OPEN,
        vec![
            OscType::Int(1),
            OscType::String("multitrack".into()),
            OscType::String(options),
        ],
        client,
    );
    let opened = answered(&mut host, first, 1);
    let window = opened["ok"]["window"].as_i64().expect("a window") as i32;
    until(&mut host, "the window was never drawn", |h| {
        dock_of(h, window).is_some()
    });
    let (_, leaves) = dock_of(&host, window).unwrap();
    let names: Vec<&str> = leaves.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names[1..],
        [
            "tracks",
            "sources",
            "inspector",
            "effects",
            "arrange",
            "markers",
            "tempo",
            "history",
            "mixer",
            "routing",
            "links"
        ]
    );
    let leaf = |name: &str| {
        let found = leaves.iter().find(|(n, _)| n == name);
        found.and_then(|(_, id)| *id).expect("numbered")
    };
    let mixer = leaf("mixer");
    // the tracks, under the ruler in the dock's work
    let tracks = |host: &Host| {
        let (dock, _) = dock_of(host, window).unwrap();
        let dock = host.window_def(window).unwrap().find(dock).unwrap();
        dock.children[0].children[1].id.expect("the tracks")
    };
    let id = tracks(&host);
    let placed = |host: &Host, id: i32| {
        host.layout_window(window, 1000, 1200)
            .unwrap()
            .iter()
            .find(|p| p.widget.id == Some(id))
            .map(|p| (p.rect, p.clip))
    };
    let (alone, _) = placed(&host, id).unwrap();
    let ctx = GestureCtx::new(window, 1000, 1200);
    let verb = |host: &mut Host, name: &str| {
        for effect in Gestures::default().command(host, &ctx, name) {
            if let GestureEffect::Emit {
                def_id,
                widget_id,
                seq,
                args,
            } = effect
            {
                let message = host.event_message(widget_id, seq, args);
                host.deliver(def_id, &message);
            }
        }
        host.take_effects();
    };
    verb(&mut host, "toggle_panel:mixer");
    until(&mut host, "the mixer was never shown", |h| {
        placed(h, mixer).is_some()
    });
    let (band, _) = placed(&host, mixer).unwrap();
    let (under, clip) = placed(&host, tracks(&host)).unwrap();
    assert_eq!(under, alone, "the tracks keep their rectangle");
    assert!(
        band.y + band.h >= alone.y + alone.h - 1.0 && band.y > alone.y,
        "along their foot, as tall as it shows: {band:?} over {alone:?}"
    );
    let clip = clip.expect("what the band covers is clipped away");
    assert!(clip.y + clip.h <= band.y + 1.0, "{clip:?} {band:?}");
    verb(&mut host, "hide_panel:mixer");
    until(&mut host, "the mixer was never hidden", |h| {
        placed(h, mixer).is_none()
    });
    assert_eq!(placed(&host, tracks(&host)).unwrap().0, alone);
    // a panel beside them takes its room
    verb(&mut host, "show_panel:inspector");
    until(&mut host, "the inspector was never shown", |h| {
        placed(h, leaf("inspector")).is_some()
    });
    let (beside, _) = placed(&host, tracks(&host)).unwrap();
    assert!(beside.w < alone.w, "{beside:?} beside the inspector");
}

/// **A track brought back by an undo comes back with its controls**: the
/// parts of its header show the parameters the window declares again, after
/// the undo of its deletion and after a redo of its making.
#[test]
fn a_track_brought_back_has_its_controls() {
    use clausters_apps::multitrack::file::MultitrackFile;
    use clausters_document::multitrack::{Multitrack, Track};
    use clausters_document::{Document, NodeId};

    let folder = std::env::temp_dir().join(format!("host-mt-back-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("song.clmt");
    let doc = MultitrackFile::new(Document::empty()).with_multitrack(Multitrack {
        tracks: vec![Track::new(NodeId(2), NodeId(3))],
        ..Multitrack::default()
    });
    std::fs::write(&path, serde_json::to_string(&doc).unwrap()).unwrap();
    let mut host = host();
    let def_id = host.open_multitrack(path.to_str(), "song").expect("opened");
    until(&mut host, "the window was never drawn", |h| {
        h.window_def(def_id).is_some()
    });
    let structure = host.audio.as_ref().unwrap().windows[&def_id].structure;
    let widget = host.own_widget_id(structure, AUDIO, "widget").unwrap();
    // the parts of every header drawn, and those that show a parameter
    let controls = |host: &Host| {
        let parts = host
            .widget_kind(def_id, widget)
            .and_then(|w| w.as_element())
            .map(|el| el.parts())
            .unwrap_or_default();
        let joined = parts
            .iter()
            .filter(|(part, _)| host.parameters.part_shows(widget, part).is_some())
            .count();
        (parts.len(), joined)
    };
    let (parts, joined) = controls(&host);
    assert!(parts > 0 && joined == parts, "{joined} of {parts}");
    let said = |host: &mut Host, to: i32, seq: i32, args: Vec<OscType>| {
        let message = host.event_message(to, seq, args);
        assert!(host.deliver(def_id, &message));
    };
    let text = |s: &str| OscType::String(s.into());
    said(&mut host, widget, 1, vec![text("tracks")]);
    until(&mut host, "the track never went", |h| controls(h).0 == 0);
    said(&mut host, def_id, 2, vec![text("undo")]);
    until(&mut host, "the track never came back", |h| {
        controls(h).0 == parts
    });
    assert_eq!(controls(&host), (parts, parts), "after the undo");
    // one more row, under a name no track has, as a hand's new track is said
    let rows = host
        .widget_kind(def_id, widget)
        .and_then(|w| w.as_element())
        .and_then(|el| el.info().into_iter().find(|(key, _)| key == "tracks"))
        .and_then(|(_, rows)| rows.as_array().cloned())
        .expect("the rows");
    let arg = |v: Value| match v {
        Value::String(s) => OscType::String(s),
        Value::Number(n) => OscType::Float(n.as_f64().unwrap_or_default() as f32),
        other => panic!("a row holds {other}"),
    };
    let mut args = vec![text("tracks")];
    args.extend(rows.iter().cloned().map(arg));
    args.push(text("new"));
    args.extend(rows[1..].iter().cloned().map(arg));
    said(&mut host, widget, 3, args);
    until(&mut host, "no track was made", |h| controls(h).0 > parts);
    let two = controls(&host).0;
    said(&mut host, def_id, 4, vec![text("undo")]);
    until(&mut host, "the track made never went", |h| {
        controls(h).0 == parts
    });
    said(&mut host, def_id, 5, vec![text("redo")]);
    until(&mut host, "the redo made none", |h| controls(h).0 == two);
    assert_eq!(controls(&host), (two, two), "after the redo");
    host.close_audio(def_id);
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_dir(&folder);
}

/// **A sound file is heard from a file dialog no application declared**: a
/// script's window, its file selected and played on the applications' engine,
/// and everything made for it freed as the dialog closes.
#[test]
fn a_file_dialog_plays_the_file_selected() {
    use std::net::{Ipv4Addr, SocketAddr};
    let path = take("heard", 48_000);
    let (engine, mut processed) = AppEngine::detached(48_000.0, 2);
    let engine = Arc::new(Mutex::new(engine));
    let mut host = Host::new();
    host.hold_audio_engine(Arc::clone(&engine));
    let from = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_993)));
    let send = |host: &mut Host, addr: &str, args: Vec<OscType>| {
        let msg = OscMessage {
            addr: addr.into(),
            args,
        };
        host.handle_packet(OscPacket::Message(msg), from);
    };
    let window = json!({"type": "window", "children": [
        {"id": 20, "type": "file_dialog", "kinds": [["WAV", ["wav"]]], "open": 1}]});
    let window = window.to_string();
    send(
        &mut host,
        super::super::GUI_DEF,
        vec![OscType::Int(1), OscType::String(window)],
    );
    let button = |host: &Host| {
        let id = host.registry.kinds().into_keys().find(|id| {
            let widget = host.registry.get(*id);
            widget.is_some_and(|w| w.props.get("chord") == Some(&json!("Ctrl+Space")))
        });
        let id = id.expect("the row's play");
        (id, host.registry.get(id).unwrap().props.clone())
    };
    host.file_dialog_select(1, 20, &path);
    until(&mut host, "the header is read", |host| {
        host.tick_audio();
        button(host).1["enabled"] == true
    });
    let (play, _) = button(&host);
    let click = host.event_message(play, 0, vec![OscType::String("click".into())]);
    host.deliver(1, &click);
    let mut out = vec![0.0f32; clausters_app_engine::BLOCK_SIZE * 2];
    let mut loudest = 0.0f32;
    until(&mut host, "the file is heard", |host| {
        host.tick_audio();
        for _ in 0..8 {
            processed.process_block(&mut out);
            loudest = out.iter().fold(loudest, |m, s| m.max(s.abs()));
        }
        loudest > 0.2
    });
    assert_eq!(button(&host).1["icon"], "square");
    let synths = || {
        let engine = engine.lock().unwrap();
        engine
            .handle()
            .counters()
            .synths
            .load(std::sync::atomic::Ordering::Relaxed)
    };
    assert!(synths() > 0);
    let args = vec![
        OscType::Int(20),
        OscType::String("open".into()),
        OscType::Int(0),
    ];
    send(&mut host, super::super::GUI_SET, args);
    until(&mut host, "what it made is freed", |host| {
        host.tick_audio();
        for _ in 0..8 {
            processed.process_block(&mut out);
        }
        synths() == 0
    });
    assert!(out.iter().all(|s| *s == 0.0));
    let _ = std::fs::remove_file(&path);
}

/// **The tempo's panel beside another keeps its list in sight and stays in its
/// place**, at the size its window opens with, and a tempo or a meter written
/// there pushes nothing out of the window.
#[test]
fn the_tempos_panel_beside_another_keeps_its_list_and_the_window_its_width() {
    use std::net::{Ipv4Addr, SocketAddr};

    let mut host = host();
    let client = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_989)));
    let multitrack = json!({"tracks": [{"id": 1, "name": "a", "takeLanes": [{"id": 2}]}]});
    for (seq, app, options, beside) in [
        (1, "notes", json!({"sequence": two_notes()}), "history"),
        (
            2,
            "multitrack",
            json!({"multitrack": multitrack}),
            "inspector",
        ),
    ] {
        let window = opened_app(&mut host, client, seq, app, options);
        let (w, h) = host.window_size(window).expect("a size");
        let structure = host.audio.as_ref().unwrap().windows[&window].structure;
        let widget = |host: &Host, name: &str| {
            host.own_widget_id(structure, AUDIO, &format!("dialog:{name}"))
                .unwrap()
        };
        let rect = |host: &Host, id: i32| {
            let placed = host.layout_window(window, w, h).unwrap();
            let found = placed.iter().find(|p| p.widget.id == Some(id));
            found.map(|p| (p.rect, p.clip))
        };
        let say = |host: &mut Host, args: Vec<OscType>| {
            let message = host.event_message(window, 1, args);
            assert!(host.deliver(window, &message));
        };
        until(&mut host, "the window has no dock", |h| {
            dock_of(h, window).is_some()
        });
        let panel = |host: &Host, name: &str| {
            let (_, leaves) = dock_of(host, window).unwrap();
            let leaf = leaves.iter().find(|(leaf, _)| leaf == name);
            leaf.and_then(|(_, id)| *id).expect("numbered")
        };
        for name in ["tempo", beside] {
            say(
                &mut host,
                vec![format!("show_panel:{name}").as_str().into()],
            );
            let panel = panel(&host, name);
            until(&mut host, "the panel was never shown", |h| {
                rect(h, panel).is_some()
            });
        }
        let list = widget(&host, "tempo_list");
        for (verb, asked) in [
            ("set_tempo", json!({"beat": 0.0, "tempo": 130.0 / 60.0})),
            ("set_meter", json!({"beat": 0.0, "beats": 3, "unit": 4})),
        ] {
            let ask = ask(&mut host, window, json!({"query": "history"}));
            let before = ask["entries"].clone();
            say(
                &mut host,
                vec![verb.into(), asked.to_string().as_str().into()],
            );
            until(&mut host, "the change was never written", |h| {
                let now = self::ask(h, window, json!({"query": "history"}));
                now["entries"] != before
            });
            let (panel, _) = rect(&host, panel(&host, "tempo")).unwrap();
            let (rows, clip) = rect(&host, list).expect("the list is placed");
            assert!(rows.h >= 60.0, "{app}: rows in sight, {rows:?}");
            assert!(
                rows.y >= panel.y && rows.y + rows.h <= panel.y + panel.h,
                "{app}: the list {rows:?} in its panel {panel:?}"
            );
            for name in ["tempo_list:at", "tempo_list:unit"] {
                let (field, clip) = rect(&host, widget(&host, name)).expect("placed");
                let clip = clip.expect("clipped to its panel");
                assert!(clip.y + clip.h <= panel.y + panel.h + 0.5, "{app}: {name}");
                assert!(field.x + field.w <= panel.x + panel.w, "{app}: {name}");
            }
            assert!(clip.is_some());
            for placed in host.layout_window(window, w, h).unwrap() {
                let right = placed.clip.map_or(placed.rect.x + placed.rect.w, |clip| {
                    (placed.rect.x + placed.rect.w).min(clip.x + clip.w)
                });
                let kind = &placed.widget.kind;
                assert!(
                    right <= w as f32 + 0.5,
                    "{app}, {verb}: {right} of {w}, {kind:?}"
                );
            }
        }
        host.close_audio(window);
    }
}
