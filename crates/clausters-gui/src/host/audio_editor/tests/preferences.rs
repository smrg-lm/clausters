//! The preferences, over an application's window: shown, chosen, kept, and
//! the windows open moved by it, and what a new window starts as.

use super::*;
use std::sync::Mutex as StdMutex;

use clausters_core::wire::osc::OscType;

/// A record in memory, shared with the test.
#[derive(Clone, Default)]
struct Kept(Arc<StdMutex<Option<Vec<u8>>>>);

impl crate::host::remember::Record for Kept {
    fn read(&self) -> Option<Vec<u8>> {
        self.0.lock().unwrap().clone()
    }
    fn write(&self, bytes: Vec<u8>) -> Result<(), String> {
        *self.0.lock().unwrap() = Some(bytes);
        Ok(())
    }
}

impl Kept {
    fn json(&self) -> Value {
        serde_json::from_slice(self.0.lock().unwrap().as_deref().unwrap_or(b"{}")).unwrap()
    }
}

/// The verb `verb` performed on window `def_id`, as a menu entry performs it.
fn command(host: &mut Host, def_id: i32, verb: &str) {
    use crate::host::gestures::{GestureCtx, Gestures};
    let ctx = GestureCtx::new(def_id, 1000, 600);
    let _ = Gestures::default().command(host, &ctx, verb);
}

/// The preferences' dialog up over window `def_id`, as it was drawn.
fn dialog_over(host: &Host, def_id: i32) -> Option<Value> {
    host.dialog(def_id)?;
    let (_, shown) = host.preferences.up.iter().find(|(w, _)| *w == def_id)?;
    Some(shown.dialog())
}

/// Every text the dialog `node` says, its options' included.
fn texts(node: &Value, out: &mut Vec<String>) {
    for key in ["text", "label"] {
        if let Some(text) = node[key].as_str() {
            out.push(text.into());
        }
    }
    for option in node["options"].as_array().into_iter().flatten() {
        out.extend(option.as_str().map(str::to_string));
    }
    for child in node["children"].as_array().into_iter().flatten() {
        texts(child, out);
    }
}

/// **An application's window shows its own preferences**: what is chosen
/// is kept at once, laid over what the file holds, and a new window starts
/// as it says.
#[test]
fn a_window_shows_its_application_s_preferences_and_a_choice_is_kept() {
    let path = take("preferences", 4_800);
    let kept = Kept::default();
    *kept.0.lock().unwrap() = Some(br#"{"later": {"x": 1}}"#.to_vec());
    let mut host = host();
    host.keep_preferences(Box::new(kept.clone()));
    let def_id = opened(&mut host, &path);
    command(&mut host, def_id, "preferences");
    let dialog = dialog_over(&host, def_id).expect("the preferences are up");
    let mut labels = Vec::new();
    texts(&dialog, &mut labels);
    // the audio editor's sections, and no other application's
    for said in ["Playback", "Display", "Spectrogram", "RMS level"] {
        assert!(labels.iter().any(|l| l == said), "{said}: {labels:?}");
    }
    assert!(!labels.iter().any(|l| l == "Exclusive solo"));
    // a second ask while it is up opens no second
    command(&mut host, def_id, "preferences");
    assert_eq!(host.preferences.up.len(), 1);
    host.set_preferences(&json!({"audio": {"rms": false, "view": "both"}}))
        .unwrap();
    assert_eq!(
        kept.json(),
        json!({"later": {"x": 1}, "audio": {"rms": false, "view": "both"}})
    );
    assert!(
        host.set_preferences(&json!({"audio": {"rms": 2.5, "view": "x"}}))
            .is_err()
    );
    // the window open is moved at once, as its View menu would move it,
    // and a window opened now starts so
    let layers = |host: &mut Host, def_id| {
        ask(host, def_id, json!({"member": {"verb": "binding"}}))["layers"].clone()
    };
    until(&mut host, "the open window never dropped its level", |h| {
        layers(h, def_id) == json!(["peak"])
    });
    // another file: one open already comes forward instead
    let other = take("preferences-next", 4_800);
    let next = opened(&mut host, &other);
    assert_eq!(layers(&mut host, next), json!(["peak"]));
    // the follow too, which its menu then ticks
    host.set_preferences(&json!({"audio": {"follow": "page"}}))
        .unwrap();
    until(&mut host, "the open window never followed by pages", |h| {
        h.action_state(def_id, "follow_page", &h.clipboard)
            .is_some_and(|state| state.checked == Some(true))
    });
    // its close takes it down, and the host forgets it
    let id = dialog["id"].as_i64().unwrap() as i32;
    let cancel = host.event_message(id, 0, vec![OscType::String("cancel".into())]);
    assert!(host.deliver(def_id, &cancel));
    assert!(host.dialog(def_id).is_none() && host.preferences.up.is_empty());
    host.close_audio(def_id);
    host.close_audio(next);
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&other);
}

/// **The space bar plays or pauses as the reader chose**, in an
/// application's window, and a menu says the key where the press goes; a
/// `play` bound by the user stands.
#[test]
fn the_space_bar_pauses_where_the_reader_chose_it() {
    use crate::host::widget::element::{Key, Mods};
    let path = take("space", 4_800);
    let mut host = host();
    let def_id = opened(&mut host, &path);
    let space = |host: &Host| host.key_verb(def_id, &Key::Char(' '), Mods::default());
    assert_eq!(space(&host).as_deref(), Some("play"));
    assert_eq!(host.key_label(def_id, "play").as_deref(), Some("Space"));
    host.set_preferences(&json!({"audio": {"space_bar": "play_pause"}}))
        .unwrap();
    assert_eq!(space(&host).as_deref(), Some("pause"));
    assert_eq!(host.key_label(def_id, "pause").as_deref(), Some("Space"));
    assert_eq!(host.key_label(def_id, "play"), None);
    let sheet = host
        .window_keymap(def_id)
        .sheet_offered(&[], &|_| true)
        .into_iter()
        .flat_map(|s| s.rows)
        .find(|(_, keys)| keys == "Space")
        .map(|(what, _)| what);
    assert_eq!(sheet.as_deref(), Some("Play/Pause"));
    // in a window of no application it is the host's play still
    assert!(host.preferring(def_id + 10_000).is_none());
    host.keys.bind("play", &["Space"]);
    assert_eq!(space(&host).as_deref(), Some("play"), "the user's binding");
    host.close_audio(def_id);
    let _ = std::fs::remove_file(&path);
}

/// **A file with a mistake in it is not written over**: the host goes by
/// the applications' own values and keeps a choice for as long as it runs.
#[test]
fn a_damaged_file_is_left_as_it_is() {
    let kept = Kept::default();
    let damaged = br#"{"audio": {"rms": false,}"#.to_vec();
    *kept.0.lock().unwrap() = Some(damaged.clone());
    let mut host = Host::new();
    host.keep_preferences(Box::new(kept.clone()));
    assert!(host.preferences().on("audio", "rms"));
    host.set_preferences(&json!({"audio": {"rms": false}}))
        .unwrap();
    assert!(!host.preferences().on("audio", "rms"));
    assert_eq!(kept.0.lock().unwrap().as_deref(), Some(&damaged[..]));
}

/// **A script reads and chooses them** (`/gui_preferences`), whole or not at
/// all.
#[test]
fn a_script_reads_and_chooses_the_preferences() {
    let mut host = Host::new();
    let client = ClientId::own();
    let read = door(&mut host, GUI_PREFERENCES, vec![OscType::Int(3)], client);
    let all = reply_of(&read, 3).expect("answered");
    assert_eq!(all["ok"]["multitrack"]["snap"], true);
    let set = json!({"multitrack": {"snap": false}}).to_string();
    let read = door(
        &mut host,
        GUI_PREFERENCES,
        vec![OscType::Int(4), OscType::String(set)],
        client,
    );
    assert_eq!(
        reply_of(&read, 4).unwrap()["ok"]["multitrack"]["snap"],
        false
    );
    let bad = json!({"multitrack": {"snap": "maybe"}}).to_string();
    let read = door(
        &mut host,
        GUI_PREFERENCES,
        vec![OscType::Int(5), OscType::String(bad)],
        client,
    );
    assert!(reply_of(&read, 5).unwrap()["error"]["message"].is_string());
    assert!(!host.preferences().on("multitrack", "snap"));
}

/// A device that takes the rates of its list and no other, and processes
/// nothing.
struct Card(Vec<u32>);

impl clausters_app_engine::device::EngineDevice for Card {
    fn open(
        &mut self,
        opening: clausters_app_engine::device::Opening<'_>,
    ) -> Result<clausters_app_engine::EngineHandle, String> {
        let rate = opening.config.sample_rate.unwrap_or(48_000);
        if !self.0.contains(&rate) {
            return Err(format!("the device does not run at {rate} Hz"));
        }
        let channels = opening.config.channels.unwrap_or(2);
        Ok(opening.engine(rate as f32, channels, 0).1)
    }
    fn close(&mut self) {}
    fn open_input(&mut self) -> Result<usize, String> {
        Err("no input".into())
    }
    fn inputs(&self) -> usize {
        0
    }
}

/// A host whose engine is opened on [`Card`], the first time there being no
/// device where `late`.
fn host_on_a_card(kept: &Kept, mut late: bool) -> Host {
    let mut host = Host::new();
    host.keep_preferences(Box::new(kept.clone()));
    let make = Box::new(move |config: &EngineConfig| {
        if std::mem::take(&mut late) {
            return Err("there is no device".to_string());
        }
        AppEngine::on(Box::new(Card(vec![48_000, 96_000])), config, None)
            .map(|engine| Arc::new(Mutex::new(engine)))
    });
    let mut audio = AudioHost::new(make, host.app_front.clone());
    audio.preferences = host.preferences.chosen();
    audio.workers = Some(0);
    host.audio = Some(audio);
    host
}

/// The rate of the engine `host` reads.
fn rate_of(host: &Host) -> Option<f32> {
    let engine = host.audio.as_ref()?.engine.as_ref()?;
    Some(engine.lock().unwrap().sample_rate())
}

/// `set` asked by a script as its request `seq`, answered or not yet.
fn chosen(host: &mut Host, seq: i32, set: Value) -> Vec<HostEffect> {
    let args = vec![OscType::Int(seq), OscType::String(set.to_string())];
    door(host, GUI_PREFERENCES, args, ClientId::own())
}

/// Window `def_id`'s status bar asked for as a front asks, until it says the
/// applications' engine runs at `rate`: no server is attached here.
fn bar_says(host: &mut Host, def_id: i32, rate: &str) {
    assert!(host.says_server(&[def_id]), "the bar speaks of the engine");
    host.ask_servers(&[def_id]);
    until(host, "the bar never said the engine's rate", |h| {
        (h.status_sections(def_id).iter())
            .any(|(_, s)| s.key == crate::host::status::SERVER && s.text.starts_with(rate))
    });
}

/// **What is chosen of the engine boots it again**, with the window open over
/// its file: it is answered, in force and kept once the engine runs so, and
/// what is asked meanwhile waits its turn. What the device refuses changes
/// nothing, and the script and the window are told why.
#[test]
fn a_choice_of_the_engine_s_is_in_force_once_it_runs_so() {
    let path = take("engine-again", 4_800);
    let kept = Kept::default();
    let mut host = host_on_a_card(&kept, false);
    let def_id = opened(&mut host, &path);
    assert_eq!(rate_of(&host), Some(48_000.0));
    bar_says(&mut host, def_id, "48 kHz");
    command(&mut host, def_id, "preferences");
    let mut labels = Vec::new();
    texts(&dialog_over(&host, def_id).unwrap(), &mut labels);
    for said in ["Audio engine", "Buffers", "Sample rate", "System default"] {
        assert!(labels.iter().any(|l| l == said), "{said}: {labels:?}");
    }
    // two at once: neither is answered yet, and both are taken in order
    let first = chosen(&mut host, 1, json!({"engine": {"rate": 96_000}}));
    assert!(reply_of(&first, 1).is_none());
    let set = json!({"engine": {"channels": 4}, "audio": {"rms": false}});
    let second = chosen(&mut host, 2, set);
    assert!(reply_of(&second, 2).is_none());
    assert_eq!(kept.json(), json!({}), "nothing is kept before it runs");
    let all = answered(&mut host, Vec::new(), 2);
    assert_eq!(all["ok"]["engine"]["rate"], json!(96_000));
    assert_eq!(all["ok"]["engine"]["channels"], json!(4.0));
    assert_eq!(rate_of(&host), Some(96_000.0));
    let read = host.source_of(def_id).map(|source| source.sample_rate());
    assert_eq!(read, Some(96_000.0), "the window's cursor reads that one");
    bar_says(&mut host, def_id, "96 kHz");
    let now = json!({
        "engine": {"rate": 96_000, "channels": 4.0}, "audio": {"rms": false}
    });
    assert_eq!(kept.json(), now);
    // refused: whole, what it asked of the window's own among it
    let set = json!({"engine": {"rate": 44_100}, "audio": {"rms": true}});
    let refused = chosen(&mut host, 3, set);
    let refused = answered(&mut host, refused, 3);
    let why = "the device does not run at 44100 Hz";
    assert_eq!(refused["error"]["message"], why);
    assert_eq!((kept.json(), rate_of(&host)), (now, Some(96_000.0)));
    let mut labels = Vec::new();
    texts(&dialog_over(&host, def_id).unwrap(), &mut labels);
    assert!(labels.iter().any(|l| l == why), "{labels:?}");
    // the window's file is where it was, on the engine there is now
    assert_eq!(parts(&mut host, def_id).len(), 1);
    // what it runs with already boots nothing
    let same = chosen(&mut host, 4, json!({"engine": {"rate": 96_000}}));
    assert!(reply_of(&same, 4).unwrap()["ok"].is_object());
    host.close_audio(def_id);
    let _ = std::fs::remove_file(&path);
}

/// **A machine with no device is not the end of it**: another configuration
/// opens the engine the first could not, and a window opens over it.
#[test]
fn a_choice_opens_the_engine_that_could_not_be() {
    let path = take("engine-late", 4_800);
    let mut host = host_on_a_card(&Kept::default(), true);
    let _ = host.open_audio(Some(&path), "take");
    until(&mut host, "the refusal was never said", |h| {
        h.audio.as_ref().is_some_and(|a| a.door.failed.is_some())
    });
    let set = chosen(&mut host, 1, json!({"engine": {"rate": 96_000}}));
    assert!(answered(&mut host, set, 1)["ok"].is_object());
    assert_eq!(rate_of(&host), Some(96_000.0));
    let def_id = opened(&mut host, &path);
    host.close_audio(def_id);
    let _ = std::fs::remove_file(&path);
}

/// **The devices found are offered where the engine's are chosen**, beside
/// the machine's default, the one chosen shown though it is not there.
#[test]
fn the_devices_found_are_offered_by_name() {
    let path = take("engine-devices", 4_800);
    let mut host = host_on_a_card(&Kept::default(), false);
    host.set_preferences(&json!({"engine": {"output": "Interface"}}))
        .unwrap();
    let def_id = opened(&mut host, &path);
    command(&mut host, def_id, "preferences");
    host.devices_found(&["Speakers".into()], &["Microphone".into()]);
    let mut labels = Vec::new();
    texts(&dialog_over(&host, def_id).unwrap(), &mut labels);
    for said in ["Speakers", "Microphone", "Interface (not found)"] {
        assert!(labels.iter().any(|l| l == said), "{said}: {labels:?}");
    }
    host.close_audio(def_id);
    let _ = std::fs::remove_file(&path);
}

/// Window `def_id`'s application asked `call`, and what it asks of the front
/// carried out as a front does it over a window 1000 by 600.
fn asked_in_front(host: &mut Host, def_id: i32, call: Value) {
    use crate::host::gestures::{GestureCtx, show_placed};
    let rx = host.ask_audio(def_id, call);
    let effects = until(host, "the application never answered", |_| {
        rx.try_recv().is_ok()
    });
    for effect in effects {
        if let HostEffect::ShowPlaced { window, id, secs } = effect {
            assert_eq!(window, def_id);
            let ctx = GestureCtx::new(window, 1000, 600);
            let _ = show_placed(host, &ctx, id, secs);
        }
    }
}

/// **The view goes to the position cursor where a button or a script puts
/// it**, in each application on a time axis and as its own reader chose: at
/// the zoom it has, where the place is out of sight, and never where the
/// preference is off or a hand's click is what puts it.
#[test]
fn the_view_goes_to_a_cursor_no_hand_on_the_view_put() {
    use std::net::{Ipv4Addr, SocketAddr};
    let path = take("in-view", 48_000);
    let mut host = host();
    let client = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_971)));
    let sequence = json!({"events": (0..16)
        .map(|i| json!({"at": f64::from(i), "id": i + 1,
            "data": {"midinote": 60, "dur": 1.0}}))
        .collect::<Vec<_>>()});
    let windows = [
        ("audio", opened(&mut host, &path)),
        (
            "notes",
            opened_app(
                &mut host,
                client,
                1,
                "notes",
                json!({ "sequence": sequence }),
            ),
        ),
        (
            "multitrack",
            opened_app(&mut host, client, 2, "multitrack", json!({"title": "song"})),
        ),
    ];
    for (app, def_id) in windows {
        let id = host.draws_cursor(def_id).expect("a view");
        let (_, total) = host.timeline_nav(id).expect("on an axis");
        let total = total as f64;
        let (from, len) = ((total * 0.5).round(), (total * 0.1).round());
        let start = |h: &Host| h.timeline_nav(id).unwrap().0.start;
        let cursor = |h: &Host| {
            h.timelines()
                .state(h.timeline_key(id).unwrap())
                .unwrap()
                .cursor
        };
        for on in [true, false] {
            host.set_preferences(&json!({ app: {"cursor_in_view": on} }))
                .unwrap();
            // a button, or its key
            host.set_timeline_view(id, Some(from), Some(len));
            command(&mut host, def_id, "to_start");
            assert_eq!(cursor(&host), 0.0, "{app}");
            assert_eq!(start(&host), if on { 0.0 } else { from }, "{app} {on}");
            assert_eq!(host.timeline_nav(id).unwrap().0.len, len, "{app}: the zoom");
            // a script: the cursor drawn where it said, and in view
            host.set_timeline_view(id, Some(from), Some(len));
            host.set_timeline_cursor(id, from);
            asked_in_front(
                &mut host,
                def_id,
                json!({"do": {"verb": "locate", "at": 0.0}}),
            );
            assert_eq!(cursor(&host), 0.0, "{app}: a script's");
            assert_eq!(start(&host), if on { 0.0 } else { from }, "{app} {on}");
        }
        // a place in sight moves nothing, and one past the edge is shown with
        // some of what is before it, as a page turned to it
        host.set_preferences(&json!({ app: {"cursor_in_view": null} }))
            .unwrap();
        host.set_timeline_view(id, Some(0.0), Some(len));
        let rate = host
            .timelines()
            .rate(host.timeline_key(id).unwrap())
            .unwrap();
        for (at, begins) in [(len * 0.5, 0.0), (from, from - len * 0.25)] {
            // a roll's place is a beat, one a second with no tempo stated
            let locate = json!({"verb": "locate", "at": at / rate});
            asked_in_front(&mut host, def_id, json!({ "do": locate }));
            assert!(
                (start(&host) - begins).abs() <= 1.0,
                "{app} {}",
                start(&host)
            );
        }
        host.close_audio(def_id);
    }
    let _ = std::fs::remove_file(&path);
}

/// **A page is scrolled to its cursor too**, by the plane it lies in: its way
/// to the end and back, as its reader chose.
#[cfg(feature = "score")]
#[test]
fn a_page_is_scrolled_to_a_cursor_put_out_of_sight() {
    use std::net::{Ipv4Addr, SocketAddr};
    let mut host = host();
    let client = ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_970)));
    let sequence = json!({"events": (0..256)
        .map(|i| json!({"at": f64::from(i), "id": i + 1,
            "data": {"midinote": 60, "dur": 1.0}}))
        .collect::<Vec<_>>()});
    let roll = opened_app(
        &mut host,
        client,
        1,
        "notes",
        json!({ "sequence": sequence }),
    );
    let page = opened_app(
        &mut host,
        client,
        2,
        "score",
        json!({"over": roll, "title": "page", "how": {"division": 4}}),
    );
    let down = |h: &Host| {
        let tree = h.window_def(page).unwrap();
        tree.descendants()
            .find_map(|w| match &w.kind {
                WidgetKind::Scroll { view, .. }
                    if w.children.iter().any(|c| c.id == h.draws_cursor(page)) =>
                {
                    Some(view.view_y)
                }
                _ => None,
            })
            .expect("the page's plane")
    };
    let verb = |host: &mut Host, verb: &str| {
        let msg = host.event_message(page, 0, vec![OscType::String(verb.into())]);
        assert!(host.deliver(page, &msg));
        asked_in_front(host, page, json!({"query": "transport"}));
    };
    verb(&mut host, "to_end");
    let end = down(&host);
    assert!(end > 0.0, "{end}");
    host.set_preferences(&json!({"score": {"cursor_in_view": false}}))
        .unwrap();
    verb(&mut host, "to_start");
    assert_eq!(down(&host), end);
    host.set_preferences(&json!({"score": {"cursor_in_view": true}}))
        .unwrap();
    asked_in_front(
        &mut host,
        page,
        json!({"do": {"verb": "locate", "at": 0.0}}),
    );
    assert!(down(&host) < end * 0.5, "{} of {end}", down(&host));
}

/// **The program's MIDI ports are made and closed from a roll's window**: its
/// `MIDI ports...` opens the preferences there, a name still being typed as the
/// window closes is the port's, and the front takes what it is to keep. The
/// roll's list of outputs then says them, with the one chosen in force.
#[test]
fn the_midi_ports_are_chosen_from_a_roll_s_window() {
    use crate::host::menu::{Entry, EntryKind};
    use crate::host::midi_ports::PortNames;
    let kept = Kept::default();
    let mut host = host();
    host.keep_preferences(Box::new(kept.clone()));
    let names = |inputs: &[&str], outputs: &[&str]| PortNames {
        inputs: inputs.iter().map(|name| (*name).to_string()).collect(),
        outputs: outputs.iter().map(|name| (*name).to_string()).collect(),
    };
    assert_eq!(host.midi_fixed(), names(&["MIDI In 1"], &["MIDI Out 1"]));
    assert_eq!(host.take_midi_fixed(), None, "as they are opened");
    let from = ClientId::Udp(([127, 0, 0, 1], 9000).into());
    let def_id = opened_app(&mut host, from, 1, "notes", two_notes());

    // a list opened before the front has ports says it has none, and a list
    // told as its menu opens is not one looked at
    let listed = |host: &Host| -> Vec<(String, bool)> {
        let entry = json!([{"label": "MIDI output", "verb": "midi_output",
            "midi_outputs": "The Instrument"}]);
        let mut entries = crate::host::menu::parse(&entry);
        host.action_entries(def_id, &mut entries);
        let EntryKind::Submenu(list) = &entries[0].kind else {
            panic!("the list");
        };
        let rows = list.iter().filter(|entry| !entry.is_separator());
        rows.map(|entry: &Entry| (entry.label.clone(), entry.marked()))
            .collect()
    };
    assert!(!host.midi_looked_for());
    let closed = listed(&host);
    assert_eq!(closed[0], ("The Instrument".to_string(), true));
    assert_eq!(closed[1].0, "MIDI is not open");
    host.note_midi_lists();
    assert!(!host.midi_looked_for());

    command(&mut host, def_id, "midi_ports");
    let dialog = dialog_over(&host, def_id).expect("the preferences are up");
    let mut fields = Vec::new();
    fn find(node: &Value, out: &mut Vec<i32>) {
        if node["type"] == "text" && node["value"].is_string() {
            out.push(node["id"].as_i64().unwrap() as i32);
        }
        for child in node["children"].as_array().into_iter().flatten() {
            find(child, out);
        }
    }
    find(&dialog, &mut fields);
    let out = fields[fields.len() / 2];
    let typed = host.event_message(out, 0, vec![OscType::String("Rack".into())]);
    assert!(host.deliver(def_id, &typed));
    assert_eq!(host.take_midi_fixed(), None, "still being typed");
    let id = dialog["id"].as_i64().unwrap() as i32;
    let cancel = host.event_message(id, 0, vec![OscType::String("cancel".into())]);
    assert!(host.deliver(def_id, &cancel));
    let now = names(&["MIDI In 1"], &["Rack"]);
    assert_eq!(host.take_midi_fixed(), Some(now.clone()));
    assert_eq!(host.take_midi_fixed(), None, "once");
    assert_eq!(kept.json(), json!({"midi": {"outputs": ["Rack"]}}));

    let _ = host.midi_ports_are(Ok(now));
    ask(
        &mut host,
        def_id,
        json!({"member": {"verb": "sync", "midi_output": "Rack"}}),
    );
    until(&mut host, "the roll never chose its output", |host| {
        listed(host)
            == [
                ("The Instrument".to_string(), false),
                ("Rack".to_string(), true),
            ]
    });
    host.close_audio(def_id);
}

/// **A device lost is said in the window**, and the engine goes on over what
/// there is.
#[test]
fn a_device_lost_is_said_in_the_window() {
    let path = take("engine-lost", 4_800);
    let mut host = host_on_a_card(&Kept::default(), false);
    let def_id = opened(&mut host, &path);
    {
        let engine = host.audio.as_ref().unwrap().engine.clone().unwrap();
        let engine = engine.lock().unwrap();
        let lost = &engine.handle().counters().output_lost;
        lost.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    until(&mut host, "the window never said it", |h| {
        (h.status.borrow().get(&def_id)).is_some_and(|log| {
            log.lines()
                .any(|line| line.text.contains("device was lost"))
        })
    });
    assert!(!host.audio.as_ref().unwrap().silent, "another plays");
    assert_eq!(rate_of(&host), Some(48_000.0));
    host.close_audio(def_id);
    let _ = std::fs::remove_file(&path);
}
