//! A carry let go on a widget that declares what it takes.

use super::*;
use crate::host::front::outside;

/// **A widget that declares sound files takes a WAV anywhere over it**, the
/// label inside it included, and is marked by the host while it is there;
/// it refuses a `.py`, and a button beside it takes nothing. Let go, the
/// drop is reported from the widget that declared it, with no place.
#[test]
fn a_declared_target_takes_its_kind_and_reports_the_drop() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"layout":"col","children":[
            {"id":32,"type":"button","label":"Play","h":30},
            {"id":30,"type":"layout","weight":1,
             "takes":{"kind":"files","filter":["wav","flac"]},
             "children":[{"id":31,"type":"label","text":"Drop a take"}]}]}"#,
    );
    no_status_bar(&mut host, 1);
    let (mut g, ctx) = (Gestures::default(), GestureCtx::new(1, 600, 400));
    let centre = |host: &Host, id: i32| {
        let r = placed_rect(host, &ctx, id);
        (f64::from(r.x + r.w * 0.5), f64::from(r.y + r.h * 0.5))
    };
    let (on_label, on_button) = (centre(&host, 31), centre(&host, 32));
    let taking = |host: &Host| host.popups(1).and_then(|p| p.taking);

    let take = || outside::files(vec!["/home/me/take.wav".into()]);
    g.carry_in(&mut host, &ctx, take(), on_button);
    assert!(!g.carry_taken(), "a button takes no files");
    g.carry_in_to(&mut host, &ctx, on_label, false);
    assert!(g.carry_taken(), "the panel takes them over its label");
    assert_eq!(taking(&host), Some(30), "and is marked");
    g.carry_in_to(&mut host, &ctx, on_button, false);
    assert!(!g.carry_taken() && taking(&host).is_none(), "the mark goes");
    g.carry_in_to(&mut host, &ctx, on_label, false);
    let effects = g.carry_in_to(&mut host, &ctx, on_label, true);
    assert!(!g.carrying() && taking(&host).is_none());
    let args = emitted_args(&effects, 30).expect("the drop is reported");
    let said: Vec<String> = args
        .iter()
        .map(|a| match a {
            OscType::String(s) => s.clone(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        said,
        ["dropped", "files", r#"["/home/me/take.wav"]"#, "null"]
    );

    let code = outside::files(vec!["/home/me/main.py".into()]);
    g.carry_in(&mut host, &ctx, code, on_label);
    assert!(!g.carry_taken(), "a .py is no sound file");
    let effects = g.carry_off(&mut host, &ctx);
    assert!(emitted_args(&effects, 30).is_none());
}

/// **A window that declares it takes files takes them over its empty
/// space**, where no widget is: a pane with nothing open.
#[test]
fn an_empty_window_that_declares_it_takes_files() {
    let mut host =
        host_from(r#"{"type":"window","margin":0,"takes":{"kind":"files"},"children":[]}"#);
    no_status_bar(&mut host, 1);
    let (mut g, ctx) = (Gestures::default(), GestureCtx::new(1, 600, 400));
    let any = outside::files(vec!["/home/me/notes.txt".into()]);
    g.carry_in(&mut host, &ctx, any, (300.0, 200.0));
    assert!(g.carry_taken());
    let effects = g.carry_in_to(&mut host, &ctx, (300.0, 200.0), true);
    assert!(has_emit_tag(&effects, 1, "dropped"), "{effects:?}");
}
