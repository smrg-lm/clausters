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

/// **Over the tabs of the panel showing a window, the window's `takes`
/// decides**: one that declares files takes them, the gap is marked by the
/// dock and the drop is reported from the window with the gap's index; one
/// that declares nothing refuses them there.
#[test]
fn a_window_that_takes_files_takes_them_over_its_tabs() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"takes":{"kind":"files","filter":["py"]},
            "children":[{"id":5,"type":"code","weight":1}]}"#,
    );
    no_status_bar(&mut host, 1);
    let (mut g, ctx) = (Gestures::default(), GestureCtx::new(1, 600, 400));
    // above the window's own pixels, where the panel's bar is
    let on_tabs = (40.0, -10.0);
    let file = || outside::files(vec!["/home/me/lead.py".into()]);
    g.aim_tab(Some(1));
    let effects = g.carry_in(&mut host, &ctx, file(), on_tabs);
    assert!(g.carry_taken(), "the window takes a .py over its tabs");
    assert!(effects.contains(&GestureEffect::TabGap(Some((1, 1)))));
    g.aim_tab(Some(1));
    let effects = g.carry_in_to(&mut host, &ctx, on_tabs, true);
    assert!(
        effects.contains(&GestureEffect::TabGap(None)),
        "the mark goes"
    );
    let args = emitted_args(&effects, 1).expect("reported from the window");
    assert_eq!(args[3], OscType::String(r#"{"tab":1}"#.into()));

    // a .wav is refused, and a window that declares nothing takes nothing
    g.aim_tab(Some(0));
    g.carry_in(
        &mut host,
        &ctx,
        outside::files(vec!["/x.wav".into()]),
        on_tabs,
    );
    assert!(!g.carry_taken());
    g.carry_off(&mut host, &ctx);
    set_prop(&mut host, 1, "takes", "null");
    g.aim_tab(Some(0));
    g.carry_in(&mut host, &ctx, file(), on_tabs);
    assert!(!g.carry_taken(), "a window that declares nothing refuses");
}

/// **An application's window takes what its surface declares**: the roll as
/// the notes editor composes it takes a MIDI file anywhere over it and
/// reports it from the roll, and refuses a sound file, which no roll reads.
#[test]
fn the_roll_an_application_composes_takes_the_files_it_reads() {
    let window = clausters_apps::notes::window(serde_json::Map::new(), 40, "Notes", (600, 400));
    let mut host = host_from(&window.to_string());
    no_status_bar(&mut host, 1);
    let (mut g, ctx) = (Gestures::default(), GestureCtx::new(1, 600, 400));
    let r = placed_rect(&host, &ctx, 40);
    let over = (f64::from(r.x + r.w * 0.5), f64::from(r.y + r.h * 0.5));
    g.carry_in(
        &mut host,
        &ctx,
        outside::files(vec!["/x/take.wav".into()]),
        over,
    );
    assert!(!g.carry_taken(), "a roll reads no sound file");
    g.carry_off(&mut host, &ctx);
    g.carry_in(
        &mut host,
        &ctx,
        outside::files(vec!["/x/song.mid".into()]),
        over,
    );
    assert!(g.carry_taken(), "it reads a MIDI file");
    let effects = g.carry_in_to(&mut host, &ctx, over, true);
    assert!(has_emit_tag(&effects, 40, "dropped"), "{effects:?}");
}
