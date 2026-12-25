//! **The times that are an axis' own**: a clock and a selection's figures
//! over a ruler, shown where its marks stand and moving them when typed.

use super::*;
use crate::host::world::HeadClocks;

/// A ruler over ten seconds of a take at 48 kHz and what shows its marks: 61 the
/// clock, 62 to 64 the selection's start, end and length, 65 and 66 the tempo
/// and the meter.
fn window() -> Host {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"children":[
            {"id":60,"type":"field","link":9,"sample_rate":48000,"ruler":"time",
             "tempo":2.0,"quant":4.0,"meter_map":[8,3,8],"cursor":48000},
            {"id":70,"type":"signal","link":9,"sample_rate":48000,"data":[0,0]},
            {"id":61,"type":"number","ruler":60,"shows":"playhead"},
            {"id":62,"type":"number","ruler":60,"shows":"sel_start"},
            {"id":63,"type":"number","ruler":60,"shows":"sel_end"},
            {"id":64,"type":"number","ruler":60,"shows":"sel_len"},
            {"id":65,"type":"label","ruler":60,"shows":"tempo"},
            {"id":66,"type":"label","ruler":60,"shows":"meter"}]}"#,
    );
    host.set_timeline_total(70, 480_000);
    host.stand_times(1, &HeadClocks::default());
    host
}

fn ctx() -> GestureCtx {
    GestureCtx::new(1, 800, 600)
}

/// What element `id` says it reads, as the status bar and a query do.
fn read(host: &mut Host, id: i32, at: f64) -> String {
    host.stand_times(1, &HeadClocks::uniform(at));
    let kind = host.widget_kind(1, id).expect("a widget");
    let el = kind.as_element().expect("an element");
    if let Some((_, crate::host::widget::Held::Written(text))) = el.held() {
        return text.to_string();
    }
    let info = el.info();
    info[0].1.as_str().expect("a text").to_string()
}

/// `text` typed whole into field `id` and set with Enter.
fn type_in(host: &mut Host, id: i32, text: &str) -> Vec<GestureEffect> {
    let (g, ctx) = (Gestures::default(), ctx());
    host.focus(1, id);
    let mut out = Vec::new();
    for c in text.chars() {
        out.extend(key(&g, host, &ctx, Key::Char(c)).expect("taken"));
    }
    out.extend(key(&g, host, &ctx, Key::Enter).expect("taken"));
    out
}

fn marks(host: &mut Host) -> [String; 4] {
    [61, 62, 63, 64].map(|id| read(host, id, 0.0))
}

/// **They stand where the marks of the axis do**: the edges at the position
/// cursor with nothing selected, the clock with the play cursor as it runs,
/// and the tempo and the meter in force there.
#[test]
fn a_time_shown_stands_where_its_mark_does() {
    let mut host = window();
    assert_eq!(
        marks(&mut host),
        ["0:01.000", "0:01.000", "0:01.000", "0:00.000"]
    );
    host.set_timeline_selection(60, Some(96_000.0), Some(24_000.0));
    assert_eq!(
        marks(&mut host),
        ["0:01.000", "0:02.000", "0:02.500", "0:00.500"]
    );
    assert_eq!(read(&mut host, 65, 0.0), "120 BPM");
    assert_eq!(read(&mut host, 66, 0.0), "4/4");
    host.set_timeline_playhead(60, 0.0);
    assert_eq!(read(&mut host, 61, 144_000.0), "0:03.000");
    assert_eq!(read(&mut host, 66, 192_000.0), "3/8", "from its beat on");
    set_prop(&mut host, 60, "ruler", "samples");
    assert_eq!(read(&mut host, 62, 0.0), "96000", "in the ruler's unit");
}

/// **Only what moved is drawn again**, and the clock is the live layer's.
#[test]
fn a_clock_that_runs_moves_no_picture() {
    let mut host = window();
    host.set_timeline_playhead(60, 0.0);
    host.damage_drawn(1);
    assert!(!host.stand_times(1, &HeadClocks::uniform(4_800.0)));
    assert!(host.damage(1).is_none_or(|d| d.widgets().is_empty()));
    host.set_timeline_selection(60, Some(0.0), Some(24_000.0));
    assert!(host.stand_times(1, &HeadClocks::uniform(4_800.0)));
}

/// **A time typed moves the mark, and the ruler tells it**: nothing leaves as
/// the field's own value.
#[test]
fn a_time_typed_is_told_by_the_ruler() {
    let mut host = window();
    let out = type_in(&mut host, 61, "3");
    assert!(has_emit_tag(&out, 60, "locate"));
    assert!(emitted(&out, 61).is_empty(), "the clock has no value");
    // with nothing selected the edges are the cursor, and a length selects
    let out = type_in(&mut host, 64, "2");
    assert!(has_emit_tag(&out, 60, "selection"));
    assert_eq!(
        emitted(&out, 60).last().and_then(|args| args.last()),
        Some(&OscType::Bool(true)),
        "a range let go, as a sweep's"
    );
    assert_eq!(marks(&mut host)[1..], ["0:03.000", "0:05.000", "0:02.000"]);
    type_in(&mut host, 63, "6");
    assert_eq!(marks(&mut host)[1..], ["0:03.000", "0:06.000", "0:03.000"]);
    type_in(&mut host, 62, "4");
    assert_eq!(marks(&mut host)[1..], ["0:04.000", "0:06.000", "0:02.000"]);
}

/// **An edge pushes the one it passes**: a range typed anew past the old one
/// is typed start first, and lands where it says; a length of nothing lets the
/// range go, and a take's end is as far as either goes.
#[test]
fn an_edge_typed_past_the_other_carries_it() {
    let mut host = window();
    host.set_timeline_selection(60, Some(0.0), Some(48_000.0));
    type_in(&mut host, 62, "7");
    assert_eq!(marks(&mut host)[1..], ["0:07.000", "0:07.000", "0:00.000"]);
    type_in(&mut host, 63, "8");
    assert_eq!(marks(&mut host)[1..], ["0:07.000", "0:08.000", "0:01.000"]);
    type_in(&mut host, 63, "90");
    assert_eq!(marks(&mut host)[1..], ["0:07.000", "0:10.000", "0:03.000"]);
    type_in(&mut host, 64, "0");
    assert_eq!(marks(&mut host)[1..], ["0:07.000", "0:07.000", "0:00.000"]);
}

/// **What a hand is writing is the hand's**: the clock does not run over the
/// figure being typed.
#[test]
fn a_clock_waits_while_it_is_typed_into() {
    let mut host = window();
    host.set_timeline_playhead(60, 0.0);
    let g = Gestures::default();
    host.focus(1, 61);
    let _ = key(&g, &mut host, &ctx(), Key::Char('5'));
    assert_eq!(read(&mut host, 61, 96_000.0), "0:01.000");
    let _ = key(&g, &mut host, &ctx(), Key::Escape);
    assert_eq!(read(&mut host, 61, 96_000.0), "0:02.000", "and runs on");
}

/// **A time typed far past everything is brought into view** on an axis no
/// take bounds, and the view stays there when the cursor goes back.
#[test]
fn a_time_typed_far_past_the_end_is_shown() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"children":[
            {"id":60,"type":"field","link":9,"sample_rate":48000,"ruler":"time"},
            {"id":70,"type":"multitrack","link":9,"sample_rate":48000,
             "tracks":[1,"a"],"clips":[1,1,0,48000,"x"]},
            {"id":61,"type":"number","ruler":60,"shows":"playhead"}]}"#,
    );
    let nav = |host: &Host| host.timeline_nav(60).expect("an axis").0;
    let len = nav(&host).len;
    type_in(&mut host, 61, "600");
    let at = 600.0 * 48_000.0;
    let seen = nav(&host);
    assert_eq!(seen.len, len, "at the zoom it had");
    assert!(
        (seen.start..seen.start + seen.len).contains(&at),
        "{seen:?}"
    );
    type_in(&mut host, 61, "599");
    assert_eq!(nav(&host).start, seen.start);
}

/// **A time given leaves the clipboard and the ends of the axis to the
/// window**, and takes them while a part of it is in hand; and what is said of
/// it while another is typed is the time it still has.
#[test]
fn a_time_given_leaves_the_keys_to_the_window() {
    let mut host = window();
    let (g, ctx) = (Gestures::default(), ctx());
    let takes = |host: &Host| {
        let clip = crate::host::clipboard::Clip::default();
        ["copy", "paste", "delete"].map(|name| host.action_state(1, name, &clip).is_some())
    };
    type_in(&mut host, 61, "8");
    assert_eq!(takes(&host), [false; 3]);
    assert_eq!(host.focused(), None, "a figure is a tool's key");
    host.focus(1, 61);
    let left = key(&g, &mut host, &ctx, Key::Left);
    assert!(left.is_some(), "a part in hand");
    assert_eq!(takes(&host), [true; 3]);
    for c in ['5', ':', '1'] {
        key(&g, &mut host, &ctx, Key::Char(c));
    }
    assert_eq!(read(&mut host, 61, 0.0), "0:08.000");
}

/// **A time typed in the clock is a click on the ruler**: the time range is
/// let go of, so a play starts where the cursor was put and a pass over the
/// range goes on from there.
#[test]
fn a_clock_typed_lets_go_of_the_time_range() {
    let mut host = window();
    host.set_timeline_selection(60, Some(96_000.0), Some(24_000.0));
    let out = type_in(&mut host, 61, "0:05");
    let told = emitted(&out, 60);
    let tags: Vec<_> = told.iter().filter_map(|a| a.first()).collect();
    let tag = |t: &str| OscType::String(t.into());
    assert_eq!(tags, [&tag("selection"), &tag("locate")], "{out:?}");
    assert_eq!(read(&mut host, 64, 0.0), "0:00.000", "nothing is selected");
    assert_eq!(read(&mut host, 61, 0.0), "0:05.000");
}

/// **A place before the axis' start is not one of its times**, so it sets
/// nothing: an end typed there would carry the start with it and leave no
/// selection.
#[test]
fn a_time_before_the_start_sets_nothing() {
    let mut host = window();
    host.set_timeline_selection(60, Some(96_000.0), Some(24_000.0));
    let before = marks(&mut host);
    let out = type_in(&mut host, 63, "-5");
    assert!(emitted(&out, 60).is_empty(), "{out:?}");
    assert_eq!(marks(&mut host), before);
}
