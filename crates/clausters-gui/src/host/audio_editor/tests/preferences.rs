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
    for said in [
        "Playback",
        "Display",
        "Spectrogram",
        "RMS level in the waveform",
    ] {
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
    assert_eq!(sheet.as_deref(), Some("Play or pause"));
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
