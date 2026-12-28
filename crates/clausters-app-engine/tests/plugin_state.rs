//! **A plugin's state, read from and given back to the node that plays it**
//! through the engine an application holds: what a save of a multitrack
//! keeps of a plugin and what opening it gives back.
#![cfg(all(target_os = "linux", feature = "plugin-clap"))]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use clausters_app_engine::AppEngine;
use clausters_core::wire::osc::OscType;

/// The state fixture of the plugin host, built into a folder of this test's.
fn fixture() -> std::path::PathBuf {
    let dir =
        std::env::temp_dir().join(format!("clausters-app-plugin-state-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("extended.clap");
    assert!(
        std::process::Command::new("cc")
            .args([
                "-std=c11",
                "-O2",
                "-fPIC",
                "-shared",
                "-I../../third_party/clap/include",
                "../clausters-plugin-host/tests/fixtures/extended.c",
                "-o",
            ])
            .arg(&path)
            .status()
            .unwrap()
            .success()
    );
    path
}

/// Serves the engine until `done` says so, at most a few seconds.
fn serve_until(app: &mut AppEngine, done: impl Fn(&mut AppEngine) -> bool) {
    let since = Instant::now();
    while !done(app) {
        assert!(since.elapsed() < Duration::from_secs(10), "timed out");
        if !app.serve() {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

#[test]
fn a_plugin_s_state_is_read_and_given_back() {
    let path = fixture();
    let (mut app, mut engine) = AppEngine::detached(48_000.0, 2);
    let stop = Arc::new(AtomicBool::new(false));
    let audio = {
        let stop = Arc::clone(&stop);
        std::thread::spawn(move || {
            let mut out = [0.0f32; 128];
            while !stop.load(Ordering::Acquire) {
                engine.process_block(&mut out);
                std::thread::sleep(Duration::from_millis(2));
            }
        })
    };
    let reference = serde_json::json!({"format": "clap", "path": path,
        "id": "org.clausters.fixture.state", "inputs": [{"id": 0, "channels": 1, "bus": 4}],
        "outputs": [{"id": 0, "channels": 1, "bus": 0}]});
    let stamp = app.def_stamp();
    app.serve_own(
        "/def_send",
        vec![
            OscType::String("plugin".into()),
            OscType::String("fx".into()),
            OscType::String(reference.to_string()),
        ],
    );
    serve_until(&mut app, |app| app.def_stamp() != stamp);
    app.serve_own(
        "/synth_new",
        vec![
            OscType::String("fx".into()),
            OscType::Int(42),
            OscType::Int(1),
            OscType::Int(0),
        ],
    );
    serve_until(&mut app, |app| app.has_node(42));

    // its state at its default, read whole
    let read = app.plugin_state(42).expect("its state");
    assert_eq!(read, 0.5f64.to_ne_bytes());
    // given another one, it is in that one
    let none = std::collections::BTreeMap::new();
    assert!(app.load_plugin_state(42, &0.75f64.to_ne_bytes(), &none));
    let since = Instant::now();
    // a capture asked while the load is still pending is refused, and the
    // document keeps what it had
    loop {
        match app.plugin_state(42) {
            Ok(read) if read == 0.75f64.to_ne_bytes() => break,
            Ok(_) => {}
            Err(why) => assert!(why.contains("pending"), "{why}"),
        }
        assert!(since.elapsed() < Duration::from_secs(10), "never loaded");
        app.serve();
        std::thread::sleep(Duration::from_millis(5));
    }
    // the document's values stand over the state it kept: the state is what
    // they do not say
    let values = [("param:0".to_string(), 0.25)].into();
    assert!(app.load_plugin_state(42, &0.5f64.to_ne_bytes(), &values));
    let since = Instant::now();
    while app.plugin_state(42) != Ok(0.25f64.to_ne_bytes().to_vec()) {
        assert!(since.elapsed() < Duration::from_secs(10), "never set");
        app.serve();
        std::thread::sleep(Duration::from_millis(5));
    }
    // a node no plugin plays has none
    assert!(app.plugin_state(7).is_err());
    assert!(!app.load_plugin_state(7, &[1], &none));

    stop.store(true, Ordering::Release);
    audio.join().unwrap();
    let _ = std::fs::remove_file(&path);
}
