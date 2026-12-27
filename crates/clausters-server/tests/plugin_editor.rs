//! Native editors use the node's administrative lease while its DSP continues.
#![cfg(all(
    target_os = "linux",
    any(feature = "plugin-clap", feature = "plugin-vst3")
))]
use clausters::rosc::OscType;
#[allow(dead_code)] // This fixture also provides state capture for the state suite.
#[path = "common/plugin_live.rs"]
mod plugin_live;
#[cfg(feature = "plugin-vst3")]
#[path = "common/vst3_fixture.rs"]
mod vst3_fixture;
use plugin_live::Live;
/// Ctrl+Z, then Ctrl+Shift+Z, pressed in the editor's window, which is found
/// by its title and given the keyboard.
fn press_the_history_s_keys(title: &str) {
    use x11_dl::{keysym, xlib, xtest};
    /// The window of `title` at or under `window`, the lowest there is: a
    /// window manager's frame has the title too.
    unsafe fn named(
        x: &xlib::Xlib,
        display: *mut xlib::Display,
        window: xlib::Window,
        title: &str,
    ) -> Option<xlib::Window> {
        let (mut root, mut parent, mut children, mut n) = (0, 0, std::ptr::null_mut(), 0);
        let mut below = Vec::new();
        // SAFETY: queries on a live display; what they answer is freed here.
        unsafe {
            (x.XQueryTree)(
                display,
                window,
                &mut root,
                &mut parent,
                &mut children,
                &mut n,
            );
            if !children.is_null() {
                below.extend_from_slice(std::slice::from_raw_parts(children, n as usize));
                (x.XFree)(children.cast());
            }
            let mut below = below.into_iter();
            if let Some(found) = below.find_map(|child| named(x, display, child, title)) {
                return Some(found);
            }
            let mut name = std::ptr::null_mut();
            if (x.XFetchName)(display, window, &mut name) == 0 || name.is_null() {
                return None;
            }
            let same = std::ffi::CStr::from_ptr(name).to_bytes() == title.as_bytes();
            (x.XFree)(name.cast());
            same.then_some(window)
        }
    }
    let x = xlib::Xlib::open().unwrap();
    let test = xtest::Xf86vmode::open().unwrap();
    // SAFETY: a connection of this test's own, on one thread.
    unsafe {
        let display = (x.XOpenDisplay)(std::ptr::null());
        let root = (x.XDefaultRootWindow)(display);
        let window = named(&x, display, root, title).expect("the editor's window");
        (x.XSetInputFocus)(display, window, xlib::RevertToParent, xlib::CurrentTime);
        (x.XSync)(display, 0);
        let code = |sym: u32| u32::from((x.XKeysymToKeycode)(display, u64::from(sym)));
        let (ctrl, shift, z) = (
            code(keysym::XK_Control_L),
            code(keysym::XK_Shift_L),
            code(keysym::XK_z),
        );
        for keys in [&[ctrl, z][..], &[ctrl, shift, z]] {
            for &key in keys {
                (test.XTestFakeKeyEvent)(display, key, 1, 0);
            }
            for &key in keys.iter().rev() {
                (test.XTestFakeKeyEvent)(display, key, 0, 0);
            }
        }
        (x.XCloseDisplay)(display);
    }
}
/// Without `window`, only what needs no window: the def, the node, the
/// closed editor's query and argument checks. With it, the editor is opened.
fn exercise(
    format: &str,
    path: &std::path::Path,
    identity: &str,
    channels: u32,
    window: Option<&str>,
) {
    let live = Live::new();
    let reference = serde_json::json!({"format":format,"path":path,"id":identity,
        "inputs":[{"id":0,"channels":channels,"bus":4}],"outputs":[{"id":0,"channels":channels,"bus":0}]});
    live.send(
        "/def_send",
        vec![
            OscType::String("editor".into()),
            OscType::String("plugin".into()),
        ],
    );
    // Above invalid ordering must not claim a name or start a helper.
    assert_eq!(live.recv().addr, "/fail");
    live.send(
        "/def_send",
        vec![
            OscType::String("plugin".into()),
            OscType::String("editor".into()),
            OscType::String(reference.to_string()),
        ],
    );
    live.done("/def_send");
    live.send(
        "/synth_new",
        vec![
            OscType::String("editor".into()),
            OscType::Int(42),
            OscType::Int(1),
            OscType::Int(0),
        ],
    );
    live.sync();
    let query = |live: &Live| {
        live.send("/plugin_queryEditor", vec![OscType::Int(42)]);
        let reply = live.recv();
        assert_eq!(reply.addr, "/done", "{reply:?}");
        assert_eq!(reply.args[0], OscType::String("/plugin_queryEditor".into()));
        assert_eq!(reply.args[1], OscType::Int(42));
        let OscType::String(state) = &reply.args[2] else {
            panic!("editor JSON")
        };
        serde_json::from_str::<serde_json::Value>(state).unwrap()
    };
    assert_eq!(query(&live)["open"], false);
    live.send(
        "/plugin_resizeEditor",
        vec![OscType::Int(42), OscType::Int(0), OscType::Int(200)],
    );
    assert_eq!(live.recv().addr, "/fail");
    let Some(title) = window else {
        return;
    };
    assert!(
        std::env::var_os("DISPLAY").is_some(),
        "this test opens a window: run it on a display"
    );
    live.send("/node_run", vec![OscType::Int(42), OscType::Int(0)]);
    live.sync();
    live.send("/server_notify", vec![OscType::Int(1)]);
    live.done("/server_notify");
    live.send("/plugin_openEditor", vec![OscType::Int(42)]);
    // Native callback notifications can arrive before the administrative reply.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut changed = false;
    let mut opened = false;
    while !changed || !opened {
        assert!(std::time::Instant::now() < until);
        let message = live.recv();
        if message.addr == "/done" {
            assert_eq!(
                message.args[0],
                OscType::String("/plugin_openEditor".into())
            );
            opened = true;
        }
        if message.addr == "/plugin_edit" && message.args.contains(&OscType::Float(0.75)) {
            changed = true;
        }
    }
    // The history's keys are the owner's, and are told as no parameter's.
    std::thread::sleep(std::time::Duration::from_millis(400));
    press_the_history_s_keys(title);
    let mut steps = Vec::new();
    while steps.len() < 2 {
        assert!(std::time::Instant::now() < until, "told {steps:?}");
        let message = live.recv();
        if message.addr == "/plugin_edit"
            && let OscType::String(action) = &message.args[2]
            && matches!(action.as_str(), "undo" | "redo")
        {
            assert_eq!(message.args[..2], [OscType::Int(42), OscType::Int(0)]);
            steps.push(action.clone());
        }
    }
    assert_eq!(steps, ["undo", "redo"]);
    // Unsubscribe after consuming any already queued gesture notifications.
    live.send("/server_notify", vec![OscType::Int(0)]);
    loop {
        if live.recv().addr == "/done" {
            break;
        }
    }
    live.send(
        "/synth_get",
        vec![OscType::Int(42), OscType::String("param:0".into())],
    );
    let values = live.recv();
    assert_eq!(values.addr, "/node_set");
    assert!(values.args.contains(&OscType::Float(0.75)), "{values:?}");
    live.output(0.0, 0.0);
    live.send("/node_run", vec![OscType::Int(42), OscType::Int(1)]);
    live.sync();
    live.output(0.75, if channels == 2 { 0.75 } else { 0.0 });
    live.send(
        "/plugin_resizeEditor",
        vec![OscType::Int(42), OscType::Int(480), OscType::Int(280)],
    );
    live.done("/plugin_resizeEditor");
    assert_eq!(query(&live)["width"], 480);
    live.send("/plugin_closeEditor", vec![OscType::Int(42)]);
    live.done("/plugin_closeEditor");
    assert_eq!(query(&live)["open"], false);
    live.send("/plugin_openEditor", vec![OscType::Int(42)]);
    live.done("/plugin_openEditor");
    live.send("/node_free", vec![OscType::Int(42)]);
    live.sync();
    live.send("/plugin_queryEditor", vec![OscType::Int(42)]);
    assert_eq!(live.recv().addr, "/fail");
}
#[cfg(feature = "plugin-clap")]
fn clap_fixture() -> &'static std::path::Path {
    static FIXTURE: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    FIXTURE.get_or_init(|| {
        let path =
            std::env::temp_dir().join(format!("clausters-osc-editor-{}.clap", std::process::id()));
        let result = std::process::Command::new("cc")
            .args([
                "-std=c11",
                "-O2",
                "-fPIC",
                "-shared",
                "-I../../third_party/clap/include",
                "../clausters-plugin-host/tests/fixtures/editor.c",
                "-o",
            ])
            .arg(&path)
            .arg("-lX11")
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        path
    })
}
#[cfg(feature = "plugin-clap")]
#[test]
fn clap_editor_is_addressed_through_the_existing_node() {
    exercise(
        "clap",
        clap_fixture(),
        "org.clausters.fixture.gain",
        1,
        None,
    );
}
#[cfg(feature = "plugin-clap")]
#[test]
#[ignore = "opens a native window; run by hand with --ignored"]
fn clap_editor_controls_and_notifications_share_the_existing_node() {
    exercise(
        "clap",
        clap_fixture(),
        "org.clausters.fixture.gain",
        1,
        Some("gain"),
    );
}
#[cfg(feature = "plugin-vst3")]
const VST3_ID: &str = "6E33225254224A00AA69301AF318797D";
#[cfg(feature = "plugin-vst3")]
#[test]
fn vst3_editor_is_addressed_through_the_existing_node() {
    exercise("vst3", vst3_fixture::fixture(), VST3_ID, 2, None);
}
#[cfg(feature = "plugin-vst3")]
#[test]
#[ignore = "opens a native window; run by hand with --ignored"]
fn vst3_editor_controls_and_notifications_share_the_existing_node() {
    exercise(
        "vst3",
        vst3_fixture::fixture(),
        VST3_ID,
        2,
        Some("Clausters VST3 fixture"),
    );
}
