//! What a program that ended without its end left unsaved, opened again.

use super::*;
use crate::host::kept::KEPT;
use crate::host::recovery::{DiskRecovery, KEEP_AFTER};
use crate::host::{GUI_DOCK, GUI_DOCK_LEFT, workspace};
use std::net::{Ipv4Addr, SocketAddr};

/// The client that quits the application, as every host here has it.
fn owner() -> ClientId {
    ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 57_977)))
}

fn dock(host: &mut Host, call: Value) -> Vec<HostEffect> {
    let args = vec![OscType::Int(1), OscType::String(call.to_string())];
    door(host, GUI_DOCK, args, owner())
}

/// A host that keeps what is unsaved among the working folders of `root`,
/// quit by [`owner`].
fn keeping(root: &std::path::Path) -> Host {
    let mut host = host();
    host.dock = true;
    host.keep_unsaved(Box::new(DiskRecovery::under(root.into())));
    dock(&mut host, json!({"verb": "own_quit"}));
    host
}

/// How many working folders hold something unsaved.
fn kept() -> usize {
    (std::fs::read_dir(workspace::root())
        .into_iter()
        .flatten()
        .flatten())
    .filter(|entry| entry.path().join(KEPT).exists())
    .count()
}

/// The parts of the take in window `id`, without the stamps of their files: a
/// file read back has one, and a render of this run may have none.
fn drawn(host: &mut Host, id: i32) -> Vec<Value> {
    let mut parts = parts(host, id);
    for part in &mut parts {
        part.as_object_mut().unwrap().remove("version");
    }
    parts
}

/// The windows of `host` that hold unsaved work.
fn unsaved(host: &Host) -> Vec<i32> {
    let mut windows: Vec<i32> = (host.audio_windows().into_iter())
        .filter(|id| host.window_title(*id).is_some_and(|t| t.starts_with('*')))
        .collect();
    windows.sort_unstable();
    windows
}

/// **A program that goes with work unsaved leaves it, and the next one opens
/// it**: a take reversed, whose samples are in the folder of a window that
/// is gone, and a sequence, each unsaved and with its file, nothing asked;
/// what is saved is not kept any longer; and a quit that was asked about
/// leaves nothing.
#[test]
fn what_was_unsaved_opens_again() {
    let root = workspace::root();
    let path = take("recovered", 24_000);
    let mut host = keeping(&root);
    let audio = host.open_app_at("audio", &path).unwrap();
    until(&mut host, "never drawn", |h| h.window_def(audio).is_some());
    settled(&mut host, audio);
    let reverse = host.event_message(
        widget_of(&host, audio),
        1,
        vec![
            OscType::String("reverse".into()),
            OscType::Double(0.0),
            OscType::Double(12_000.0),
        ],
    );
    assert!(host.deliver(audio, &reverse));
    until(&mut host, "never reversed", |h| unsaved(h) == [audio]);
    settled(&mut host, audio);
    let before = drawn(&mut host, audio);
    assert!(before.len() > 1, "{before:?}");
    // a sequence in no file yet, which nobody else holds
    let request = json!({"sequence": two_notes(), "unsaved": true});
    let notes = host
        .open_app_notes_for(None, None, request, "keys", None)
        .unwrap();
    until(&mut host, "never drawn", |h| h.window_def(notes).is_some());
    let len = |host: &mut Host, notes: i32| {
        let call = json!({"do": {"verb": "handle", "call": {"verb": "len"}}});
        ask(host, notes, call)["len"].clone()
    };
    assert_eq!(len(&mut host, notes), 2);
    until(&mut host, "both never unsaved", |h| unsaved(h).len() == 2);
    // nothing is written before its time, nor again at rest
    assert_eq!(kept(), 0);
    let later = web_time::Instant::now() + KEEP_AFTER * 2;
    assert_eq!(host.keep_due(later), None);
    until(&mut host, "never written down", |_| kept() == 2);
    // the program goes with nobody asked
    drop(host);
    assert_eq!(kept(), 2);

    let mut host = keeping(&root);
    until(&mut host, "never opened again", |h| unsaved(h).len() == 2);
    let of = |host: &Host, app: &str| {
        (unsaved(host).into_iter())
            .find(|id| host.app_of(*id) == Some(app))
            .unwrap()
    };
    let (audio, notes) = (of(&host, "audio"), of(&host, "notes"));
    assert_eq!(drawn(&mut host, audio), before);
    assert_eq!(len(&mut host, notes), 2);
    // saved where it was read from, it is not kept
    ask(&mut host, audio, json!({"do": {"verb": "save"}}));
    until(&mut host, "never saved", |h| unsaved(h) == [notes]);
    assert!(
        host.keep_due(web_time::Instant::now() + KEEP_AFTER * 2)
            .is_none()
    );
    until(&mut host, "the take is still kept", |_| kept() == 1);
    // a quit that goes on with it let go leaves nothing
    host.end_keeping();
    drop(host);
    assert_eq!(kept(), 0);
    let _ = std::fs::remove_file(&path);
}

/// **What the client that quits the application keeps is handed back to it**
/// by the next host, once, and is its own to say again.
#[test]
fn what_the_client_kept_is_handed_back() {
    let root = std::env::temp_dir().join(format!("clausters-left-{}", std::process::id()));
    let mut host = keeping(&root);
    let mine = json!([{"path": "/a.py", "text": "x = 1"}]);
    dock(&mut host, json!({"verb": "own_kept", "kept": mine}));
    drop(host);
    let handed = |host: &mut Host| {
        host.take_effects().iter().find_map(|effect| match effect {
            HostEffect::Send { msg, .. } if msg.addr == GUI_DOCK_LEFT => match &msg.args[0] {
                OscType::String(said) => serde_json::from_str::<Value>(said).ok(),
                _ => None,
            },
            _ => None,
        })
    };
    let mut host = keeping(&root);
    assert_eq!(handed(&mut host), Some(json!({"kept": [mine]})));
    dock(&mut host, json!({"verb": "own_kept", "kept": null}));
    drop(host);
    assert_eq!(handed(&mut keeping(&root)), None);
    let _ = std::fs::remove_dir_all(&root);
}
