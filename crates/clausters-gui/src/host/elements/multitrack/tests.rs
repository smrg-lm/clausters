//! The multitrack widget's tests, beside the widget.

use super::props::from_props;
use super::*;
use crate::host::widget::element::{Key, Mods, TimeSpace};

/// A widget placed on a navigation group whose window is the whole multitrack,
/// with a header gutter wide enough to have a body beside it.
fn input<'a>(m: &'a Metrics, rect: Rect, len: f64) -> Input<'a> {
    Input {
        metrics: m,
        rect,
        indent: 100.0,
        scale: 1.0,
        mods: Mods::default(),
        viewport: (rect.w, rect.h),
        clicks: 1,
        time: Some(TimeSpace::of(View { start: 0.0, len }, len)),
        header: None,
    }
}

/// Two tracks of 100, and a clip on each: `a` over the first half of the
/// multitrack on `noise`, `b` over the second on `tone`.
fn multitrack() -> Multitrack {
    from_props(&props(
        r#"{"tracks": ["noise", "", 100, 1, "tone", "", 100, 1],
            "clips": ["a", "noise", 0, 500, 0, "", 0, "b", "tone", 500, 500, 0, "", 0]}"#,
    ))
}

/// The x a time lands at, and the y the middle of track `i` is at.
fn xy(mt: &Multitrack, m: &Metrics, rect: Rect, t: f64, len: f64, i: usize) -> (f64, f64) {
    let body = track::track_body(rect, false, 100.0, m);
    let x = f64::from(body.x) + t / len * f64::from(body.w);
    let at = mt.track_rects(rect, &Metrics::default());
    (x, f64::from(at[i].y + at[i].h / 2.0))
}

/// The props of a multitrack, every row of which has every control of a
/// header, each showing a parameter of its own ([`param`]), unless they say
/// which do.
fn props(json: &str) -> Map<String, Value> {
    let mut props = match serde_json::from_str(json).expect("valid JSON") {
        Value::Object(m) => m,
        _ => panic!("an object"),
    };
    if let (Some(Value::Array(tracks)), None) = (props.get("tracks"), props.get("params")) {
        let params: Vec<Value> = tracks
            .chunks(4)
            .enumerate()
            .flat_map(|(at, row)| {
                model::PORTS.map(|port| [row[0].clone(), port.into(), param(at, port).into()])
            })
            .flatten()
            .collect();
        props.insert("params".into(), Value::Array(params));
    }
    props
}

/// The parameter the `port` of the row at `at` shows.
fn param(at: usize, port: &str) -> i32 {
    let k = model::PORTS
        .iter()
        .position(|p| *p == port)
        .expect("a port");
    1000 + (at * model::PORTS.len() + k) as i32
}

/// What the row at `at` shows on its control of `port`.
fn shown(mt: &Multitrack, at: usize, port: &str) -> f32 {
    mt.tracks[at].port(port).expect("a control").shown()
}

/// The row at `at` told that its control of `port` is at `value`.
fn stands(mt: &mut Multitrack, at: usize, port: &str, value: f32) {
    let shown = mt.tracks[at].port_mut(port).expect("a control");
    shown.show(value);
}

/// The part of `track`'s header that is its control of `port`.
fn part(track: &str, port: &str) -> ControlPart {
    (track.into(), port.into())
}

const TWO: &str = r#"{
    "tracks": ["noise", "", 100, 1, "tone", "Lead", 60, 1],
    "clips": ["a", "noise", 0, 48000, 0, "", 0,
              "b", "tone", 96000, 48000, 0, "take 2", 0]
}"#;

/// **A metered track asks for its buses and reads them.** The declaration
/// is the subscription -- nothing else would ask the window for the frames
/// a level moves on -- and what a strip shows is the bus, read where it
/// stands rather than sent per block.
/// **The clips a script holds are the ones a query names**, by name -- the
/// regions' ids.
#[test]
fn a_clip_selection_is_set_and_queried_by_name() {
    let mut mt = multitrack();
    let selected = |mt: &Multitrack| -> Value {
        let (_, v) = mt
            .info()
            .into_iter()
            .find(|(k, _)| k == "selected")
            .unwrap();
        serde_json::from_str(v.as_str().unwrap()).unwrap()
    };
    let names: Vec<String> = mt.clips.iter().map(|c| c.name.clone()).collect();
    assert_eq!(selected(&mt), serde_json::json!([]));
    let last = names.last().unwrap().clone();
    assert!(mt.set(
        "selected",
        &Value::from(serde_json::json!([last]).to_string())
    ));
    assert_eq!(selected(&mt), serde_json::json!([last]));
    assert!(mt.set("selected", &Value::from("[]")));
    assert_eq!(selected(&mt), serde_json::json!([]));
}

#[test]
fn a_metered_track_declares_its_buses_and_reads_them() {
    struct Buses;
    impl crate::host::seams::BusSource for Buses {
        fn control(&self, index: usize) -> f32 {
            // Bus 10 is unity, 11 is silence, 12 is the mark above them.
            match index {
                10 => 1.0,
                12 => 1.0,
                _ => 0.0,
            }
        }
        fn level(&self, _bus: i32) -> f32 {
            0.0
        }
    }

    let mt = from_props(&props(
        r#"{"tracks": ["one", "", 100, 1, "two", "", 100, 1],
            "meters": ["one", 10, 12, 2]}"#,
    ));
    assert_eq!(
        mt.needs().buses,
        vec![10, 11, 12, 13],
        "both runs, both channels, and nothing for the track with no meter"
    );

    let buses = Buses;
    let world = crate::host::world::World {
        bus: Some(&buses),
        ..Default::default()
    };
    let metrics = clausters_gui_draw::metrics::Metrics::default();
    let ctx = Ctx {
        world: &world,
        metrics: &metrics,
        rect: Rect::new(0.0, 0.0, 800.0, 200.0),
        indent: 120.0,
        scale: 1.0,
        time: None,
        clip: None,
        focused: false,
        hovered: false,
        clock: 0.0,
        text_fit: 1.0,
        covered: 0.0,
        header: None,
    };
    let live = mt.live_header(&mt.tracks[0], &ctx);
    assert_eq!(live.meters, vec![read(1.0), read(0.0)]);
    assert!(
        mt.live_header(&mt.tracks[1], &ctx).meters.is_empty(),
        "a track with no meter draws no strip"
    );

    // **And the prop is set, not only built with.** A track's buses are
    // allocated when the track reaches the server, so one made after the
    // window opened -- a double click on the header -- names buses this
    // element never saw. Dropped, its strip never appeared and the name
    // spread over the space the strip should have taken.
    let mut mt = mt;
    assert!(mt.set(
        "meters",
        &Value::from(r#"["one", 10, 12, 2, "two", 10, 12, 2]"#)
    ));
    assert_eq!(
        mt.live_header(&mt.tracks[1], &ctx).meters,
        vec![read(1.0), read(0.0)],
        "the track that was told about later has its strip"
    );
}

/// One channel at `level`, its mark with it and its lamp out.
fn read(level: f32) -> crate::host::graphics::meters::ChannelRead {
    crate::host::graphics::meters::ChannelRead {
        level,
        mark: level,
        clipped: None,
    }
}

/// **A track that clipped says so in its header until a hand or a new pass
/// puts it out**: the lamp outlives the level, a press on the strip clears
/// that track's alone, and names its buses for whatever else shows them.
#[test]
fn a_header_s_lamp_stays_until_a_press_or_a_pass() {
    struct Buses(f32);
    impl crate::host::seams::BusSource for Buses {
        fn control(&self, index: usize) -> f32 {
            if index == 10 || index == 21 {
                self.0
            } else {
                0.0
            }
        }
        fn level(&self, _bus: i32) -> f32 {
            0.0
        }
    }
    let mut mt = from_props(&props(
        r#"{"tracks": ["one", "", 100, 1, "two", "", 100, 1],
            "meters": ["one", 10, 12, 2, "two", 20, 22, 2]}"#,
    ));
    let histories = HashMap::new();
    let tick = |mt: &mut Multitrack, level: f32| {
        mt.tick(&Live {
            bus: Some(&Buses(level)),
            sample_rate: 48_000.0,
            dt: 0.03,
            histories: &histories,
        })
    };
    let lit = |mt: &Multitrack, track: &str| {
        mt.lamps
            .get(track)
            .map_or_else(Vec::new, |l| l.iter().map(|l| l.lit()).collect())
    };
    tick(&mut mt, 0.9);
    assert!(lit(&mt, "one").is_empty() && lit(&mt, "two").is_empty());
    assert!(tick(&mut mt, 1.25), "a lamp lit is news");
    tick(&mut mt, 0.0);
    assert_eq!(lit(&mt, "one"), [true, false]);
    assert_eq!(lit(&mt, "two"), [false, true]);

    let metrics = clausters_gui_draw::metrics::Metrics::default();
    let mut input = input(&metrics, Rect::new(0.0, 0.0, 800.0, 300.0), 48_000.0);
    input.indent = mt.gutter(&metrics);
    let band = crate::host::timeline::gutter_band(
        mt.track_rects(input.rect, input.metrics)[0],
        input.indent,
    );
    let strip = track::header_parts(band, &mt.header(&mt.tracks[0], input.indent), &metrics)
        .meters
        .expect("a strip");
    let at = (
        f64::from(strip.x + strip.w * 0.5),
        f64::from(strip.y + strip.h * 0.5),
    );
    assert_eq!(
        mt.header_readout(at, input.rect, input.indent, &metrics)
            .as_deref(),
        Some("Clipped, dB over full scale: +1.94")
    );
    let Claim::Take(take) = mt.press_at(at, &input) else {
        panic!("a press on the strip is its own");
    };
    let metered = take.lamps_out.expect("the buses are named");
    assert_eq!((metered.bus, metered.channels), (10, 2));
    assert!(take.events.is_empty(), "the lamps are the reader's");
    assert!(lit(&mt, "one").is_empty());
    assert_eq!(lit(&mt, "two"), [false, true], "the other track's stays");
    // the mixer's strip of the other one was pressed
    assert!(mt.lamps_out(Metered { bus: 20, ..metered }));
    assert!(lit(&mt, "two").is_empty());

    tick(&mut mt, 1.25);
    mt.pass_began();
    assert!(lit(&mt, "one").is_empty() && lit(&mt, "two").is_empty());
}

/// **The strip is laid out from the channel count alone**, which is what
/// lets a press land on the pixels a control was drawn on: the hit test
/// never reads a bus, so its header must still be the width the drawing's
/// was.
#[test]
fn a_meter_takes_its_width_from_the_channels_and_not_from_the_level() {
    let mt = from_props(&props(
        r#"{"tracks": ["one", "", 100, 1], "meters": ["one", 10, 12, 2]}"#,
    ));
    let m = clausters_gui_draw::metrics::Metrics::default();
    let plain = from_props(&props(r#"{"tracks": ["one", "", 100, 1]}"#));
    let none = from_props(&props(r#"{"tracks": []}"#));
    assert_eq!(
        mt.gutter(&m),
        plain.gutter(&m),
        "a band holds a stereo strip before any meter says so"
    );
    assert_eq!(
        none.gutter(&m),
        plain.gutter(&m),
        "and so the axis of a multitrack with no track is where the first leaves it"
    );
    let wide = from_props(&props(
        r#"{"tracks": ["one", "", 100, 1], "meters": ["one", 10, 22, 6]}"#,
    ));
    assert!(
        wide.gutter(&m) > plain.gutter(&m),
        "the band holds the widest strip beside the name rather than over it"
    );

    let mut quiet = mt.header(&mt.tracks[0], 0.0);
    let loud = {
        let mut h = quiet.clone();
        h.meters = vec![read(1.0); 2];
        h
    };
    assert_eq!(
        quiet.width(&m),
        loud.width(&m),
        "a level is not a size: a moving meter would move the name under it"
    );
    quiet.meters.clear();
    assert!(
        quiet.width(&m) < loud.width(&m),
        "and no meter takes no room"
    );
}

/// **A box's base view is what its contents are**, and it is drawn by the
/// element that draws it anywhere else: samples through the signal
/// element's body door, notes through the roll's. What the widget adds is
/// the axis -- a box is a window onto a picture, never a second
/// implementation of one.
#[test]
fn a_box_of_notes_is_a_roll_and_a_box_of_samples_is_a_take() {
    let mt = from_props(&props(
        r#"{
        "tracks": ["one", "", 100, 1],
        "clips": ["a", "one", 0, 48000, 0, "", 0,
                  "b", "one", 96000, 48000, 0, "", -1],
        "notes": ["b", 0.0, 4800.0, 60.0, 100.0, 0.0,
                  "b", 4800.0, 4800.0, 72.0, 100.0, 0.0]
    }"#,
    ));
    assert!(mt.rolls.contains_key("b"), "the box the notes named");
    assert!(!mt.rolls.contains_key("a"), "and no other");
    assert!(
        mt.takes.is_empty(),
        "a take body is built when its samples arrive, not before"
    );
}

/// **A spectral box is the audio editor's spectral view of its take**: the
/// box's view draws its stack with the texture in it, at the box's window,
/// and fills that texture under the view's own slot -- nothing of the
/// multitrack's own analyzes or draws it.
#[test]
fn a_spectral_box_is_its_views_spectrogram() {
    use crate::host::graphics::signal::layers::Paint;
    use crate::host::widget::element::{SlotFill, SlotFrame};
    let mut mt = from_props(&props(
        r#"{"view": "spectrogram",
            "tracks": ["one", "", 100, 1],
            "clips": ["a", "one", 0, 4096, 0, "", 3]}"#,
    ));
    let world = crate::host::world::World::default();
    let metrics = clausters_gui_draw::metrics::Metrics::default();
    let ctx = Ctx {
        world: &world,
        metrics: &metrics,
        rect: Rect::new(0.0, 0.0, 800.0, 200.0),
        indent: 0.0,
        scale: 1.0,
        time: Some(TimeSpace::of(
            View {
                start: 0.0,
                len: 4096.0,
            },
            4096.0,
        )),
        clip: None,
        focused: false,
        hovered: false,
        clock: 0.0,
        text_fit: 1.0,
        covered: 0.0,
        header: None,
    };
    assert!(
        mt.slots(&ctx).is_empty(),
        "a picture of nothing is the frame around it"
    );
    mt.bulk_of(
        3,
        Loaded::Raw {
            samples: vec![0.0; 4096],
            channels: 1,
        },
    );
    let key = mt.views["a"].key;
    let slots = mt.slots(&ctx);
    assert!(
        matches!(
            slots.as_slice(),
            [(k, SlotFrame::Signal { layers, placed: Some(_), .. })]
                if *k == key && layers.has(Paint::Spectrogram)
        ),
        "the box's view, with its texture: {slots:?}"
    );
    assert!(
        mt.fills()
            .iter()
            .any(|(k, f)| *k == key && matches!(f, SlotFill::Texture(_))),
        "and its texture, under the view's own slot"
    );
}

/// **A box draws its channels as its matrix routes them**: a swapped box's
/// view hands the frame its route, so each row draws the take's channel it
/// reads; a box whose matrix mixes is drawn as recorded and named so.
#[test]
fn a_routed_box_hands_its_view_its_route() {
    use crate::host::widget::element::SlotFrame;
    let mut mt = from_props(&props(
        r#"{"tracks": ["one", "", 100, 1],
            "clips": ["a", "one", 0, 4096, 0, "", 3,
                      "b", "one", 8192, 4096, 0, "", 3],
            "routes": ["a", "1 0", "b", "mix"]}"#,
    ));
    assert_eq!(mt.routes["a"], Some(vec![1, 0]));
    assert_eq!(mt.routes["b"], None, "a mix is named, with no route");
    let world = crate::host::world::World::default();
    let metrics = clausters_gui_draw::metrics::Metrics::default();
    let ctx = Ctx {
        world: &world,
        metrics: &metrics,
        rect: Rect::new(0.0, 0.0, 800.0, 200.0),
        indent: 0.0,
        scale: 1.0,
        time: Some(TimeSpace::of(
            View {
                start: 0.0,
                len: 12288.0,
            },
            12288.0,
        )),
        clip: None,
        focused: false,
        hovered: false,
        clock: 0.0,
        text_fit: 1.0,
        covered: 0.0,
        header: None,
    };
    mt.bulk_of(
        3,
        Loaded::Raw {
            samples: vec![0.0; 8192],
            channels: 2,
        },
    );
    let routes: Vec<Option<Vec<i32>>> = mt
        .slots(&ctx)
        .into_iter()
        .filter_map(|(_, frame)| match frame {
            SlotFrame::Signal { route, .. } => Some(route),
            _ => None,
        })
        .collect();
    assert_eq!(routes, [Some(vec![1, 0]), None], "{routes:?}");
}

/// The pitch window a roll body is fitted to is the crate's rule, so a box
/// and a window over the same notes are the same height.
#[test]
fn a_roll_body_is_fitted_by_the_crates_own_rule() {
    let notes = [0.0, 4800.0, 60.0, 100.0, 0.0];
    let (min, max) = clausters_apps::view::catalogue::pitch_window(&notes);
    let mt = from_props(&props(
        r#"{"clips": ["b", "one", 0, 48000, 0, "", -1],
            "notes": ["b", 0.0, 4800.0, 60.0, 100.0, 0.0]}"#,
    ));
    let roll = mt.rolls.get("b").expect("the roll");
    assert_eq!((roll.range().0, roll.range().1), (min as f32, max as f32));
}

/// **A client describes the multitrack; it does not compose a tree of it.** The
/// two structures arrive as flat arrays, like a roll's notes, and the widget
/// is the one thing that holds them.
#[test]
fn the_lanes_and_the_clips_are_props_of_one_widget() {
    let mt = from_props(&props(TWO));
    assert_eq!(mt.tracks.len(), 2);
    assert_eq!(mt.clips.len(), 2);

    assert_eq!(mt.tracks[1].name, "tone");
    assert_eq!(
        mt.tracks[1].shown(),
        "Lead",
        "the label draws, the name addresses"
    );
    assert_eq!(mt.clips[1].track, "tone");
    assert_eq!(mt.clips[1].place.offset, 96_000.0);
    assert_eq!(mt.clips[1].shown(), "take 2");
}

/// A trailing partial group is dropped rather than half-read, and a track
/// with no name is not a track -- the one field that is the identity.
#[test]
fn a_partial_group_is_dropped_rather_than_half_read() {
    let mt = from_props(&props(
        r#"{"tracks": ["one", "", 100, 1, "two", ""],
            "clips": ["a", "one", 0, 10, 0, ""]}"#,
    ));
    assert_eq!(mt.tracks.len(), 1, "the second group is short");
    assert!(mt.clips.is_empty(), "so is the only clip");

    let unnamed = from_props(&props(r#"{"tracks": [7, "", 100, 1]}"#));
    assert!(unnamed.tracks.is_empty(), "a track with no name is not one");
}

/// **A `/gui_set` of a structure is the same parse**, so what a query
/// reports is what a set would take -- the round trip every non-scalar here
/// keeps.
#[test]
fn a_set_reads_what_a_query_reported() {
    let mut mt = from_props(&props(TWO));
    let reported: Map<String, Value> = mt.info().into_iter().collect();

    let mut empty = Multitrack::default();
    assert!(empty.set("tracks", &reported["tracks"]));
    assert!(empty.set("params", &props(TWO)["params"]));
    assert!(empty.set("clips", &reported["clips"]));
    assert_eq!(empty.tracks, mt.tracks);
    assert_eq!(empty.clips, mt.clips);

    // And the same through the string carrier a `/gui_set` actually uses.
    let as_text = Value::from(serde_json::to_string(&reported["clips"]).unwrap());
    mt.clips.clear();
    assert!(mt.set("clips", &as_text));
    assert_eq!(mt.clips.len(), 2);
}

/// A clip naming a track that is not here is **kept**, not dropped: what
/// cannot be placed can still be reported, so a script that renamed a track
/// gets its clips back to re-home instead of losing them.
#[test]
fn a_clip_on_a_lane_that_is_gone_is_kept_and_not_placed() {
    let mt = from_props(&props(
        r#"{"tracks": ["one", "", 100, 1],
            "clips": ["a", "one", 0, 10, 0, "", 0, "b", "vanished", 0, 10, 0, "", 0]}"#,
    ));
    assert_eq!(mt.clips.len(), 2);
    assert!(mt.track_of(&mt.clips[0]).is_some());
    assert!(mt.track_of(&mt.clips[1]).is_none());
    // It is still in what the widget reports, which is how it comes back.
    let Value::Array(written) = model::clips_json(&mt.clips) else {
        panic!("an array");
    };
    assert_eq!(written.len(), 14);
}

/// **Its size is the caller's, never its content's.** A track added by a
/// `/gui_set` must not relayout the window.
#[test]
fn a_lane_added_never_changes_how_big_the_widget_wants_to_be() {
    let m = Metrics::default();
    let mut mt = Multitrack::default();
    let bare = mt.natural(&m, 1.0);
    mt.set("tracks", &props(TWO)["tracks"]);
    assert_eq!(mt.natural(&m, 1.0), bare);
    // What *does* follow the content is how far the axis reaches.
    assert_eq!(mt.content_span(), Some(0.0));
    mt.set("clips", &props(TWO)["clips"]);
    assert_eq!(mt.content_span(), Some(144_000.0));
}
/// **The three tags are gone.** A move, a trim and a track crossing each
/// leave as one `"clips"` payload carrying the multitrack as it now stands -- so
/// there is nothing for a reader to choose between, and no state a gesture
/// can put it in where the report changes shape.
#[test]
fn every_gesture_reports_the_multitrack_and_never_the_gesture() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let len = 1000.0;

    let tag = |ev: Events| match ev.into_messages().first() {
        Some(args) => match &args[0] {
            OscType::String(s) => s.clone(),
            _ => "?".into(),
        },
        None => "<nothing>".into(),
    };

    // A move inside its track.
    let mut mt = multitrack();
    let from = xy(&mt, &m, rect, 250.0, len, 0);
    let to = xy(&mt, &m, rect, 350.0, len, 0);
    assert!(matches!(
        mt.press(from, &input(&m, rect, len)),
        Claim::Take(_)
    ));
    mt.drag(to, &input(&m, rect, len));
    let moved = mt.release(to, true, &input(&m, rect, len));
    assert_eq!(tag(moved), "clips");
    assert_eq!(mt.clips[0].place.offset, 100.0, "it moved by the travel");

    // A trim, by the right edge.
    let mut mt = multitrack();
    let edge = xy(&mt, &m, rect, 500.0, len, 0);
    let pulled = xy(&mt, &m, rect, 400.0, len, 0);
    assert!(matches!(
        mt.press(edge, &input(&m, rect, len)),
        Claim::Take(_)
    ));
    mt.drag(pulled, &input(&m, rect, len));
    let trimmed = mt.release(pulled, true, &input(&m, rect, len));
    assert_eq!(tag(trimmed), "clips");
    assert!(mt.clips[0].place.dur < 500.0, "it got shorter");
    assert_eq!(mt.clips[0].place.offset, 0.0, "and stayed where it began");

    // A track crossed.
    let mut mt = multitrack();
    let from = xy(&mt, &m, rect, 250.0, len, 0);
    let down = xy(&mt, &m, rect, 250.0, len, 1);
    assert!(matches!(
        mt.press(from, &input(&m, rect, len)),
        Claim::Take(_)
    ));
    mt.drag(down, &input(&m, rect, len));
    let crossed = mt.release(down, true, &input(&m, rect, len));
    assert_eq!(tag(crossed), "clips", "the same one tag, again");
    assert_eq!(
        mt.clips[0].track, "tone",
        "one field, not a remove and an add"
    );
}

/// **A gesture that changed nothing is not an edit.** A press and a release
/// with nothing between them is a click, and a drag that came back is the
/// same thing by another road: looking at four clips must not cost four
/// undos.
#[test]
fn a_drag_that_came_back_reports_nothing() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let len = 1000.0;
    let mut mt = multitrack();
    let from = xy(&mt, &m, rect, 250.0, len, 0);
    let away = xy(&mt, &m, rect, 400.0, len, 0);

    mt.press(from, &input(&m, rect, len));
    assert!(
        mt.release(from, true, &input(&m, rect, len))
            .into_messages()
            .is_empty()
    );

    mt.press(from, &input(&m, rect, len));
    mt.drag(away, &input(&m, rect, len));
    mt.drag(from, &input(&m, rect, len));
    assert!(
        mt.release(from, true, &input(&m, rect, len))
            .into_messages()
            .is_empty(),
        "it is where the press found it"
    );
}

/// **A press that found no clip goes back to the chain.** The slack between
/// clips is the container's: that is where a click places the transport's
/// cursor and a sweep starts a marquee, and swallowing the press would take
/// both away.
#[test]
fn a_press_on_bare_lane_declines_rather_than_swallowing_it() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let len = 1000.0;
    let mut mt = multitrack();
    // Past `a`'s end, on its track -- bare track, and `b` is on the other one.
    let bare = xy(&mt, &m, rect, 800.0, len, 0);
    assert!(matches!(
        mt.press(bare, &input(&m, rect, len)),
        Claim::Decline
    ));
    assert!(mt.grab.is_none());
}

/// A multitrack with both kinds of curve: a track automation under `noise` and
/// an envelope inside the box `a`.
fn curved() -> Multitrack {
    from_props(&props(
        r#"{"tracks": ["noise", "", 100, 1, "tone", "", 100, 1],
            "clips": ["a", "noise", 0, 500, 0, "", 0, "b", "tone", 500, 500, 0, "", 0],
            "curves": ["gain", "noise", "Gain", 0, 1, 40],
            "layers": ["env", "a", "", 0, 1],
            "points": ["gain", 0, 1, 1, 0, "gain", 1000, 0, 1, 0,
                       "env", 0, 0, 1, 0, "env", 500, 1, 1, 0]}"#,
    ))
}

/// **The same element in two places, and the places are the difference.**
/// A track automation takes a row of its own under its track and runs the
/// whole timeline; a clip envelope is a layer inside its box and runs as
/// long as the box does.
#[test]
fn an_automation_is_a_row_and_an_envelope_is_a_layer() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    let mt = curved();
    assert_eq!(mt.bodies.len(), 2, "one element per curve, however placed");

    // The row is under `noise`, and the second track sits below it.
    let stack = mt.stack(&Metrics::default());
    assert_eq!(stack.len(), 3);
    assert_eq!(stack.row(1), Some(stack::Row::Curve(0)));
    assert_eq!(
        mt.track_rects(rect, &Metrics::default())[1].y,
        100.0 + 40.0 + 2.0 * GAP
    );

    let drawn = mt.curves_on_screen(rect, 100.0, &m, mt_time(500.0));
    let row = drawn.iter().find(|(n, ..)| *n == "gain").expect("the row");
    let layer = drawn.iter().find(|(n, ..)| *n == "env").expect("the layer");
    assert_eq!(row.2.span, 1000.0, "a row is as long as the multitrack");
    assert_eq!(layer.2.span, 500.0, "a layer is as long as its box");
    assert!(layer.1.w < row.1.w, "the box is narrower than the timeline");
}

/// **The hover reads a curve's label and value**: a row anywhere over its
/// body, at the time under the pointer; an envelope on its line, not beside
/// it -- the box is the box's there.
#[test]
fn the_hover_reads_a_curve_under_the_pointer() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    let mt = curved();
    assert!(mt.hover_readout());
    let time = mt_time(500.0);
    let drawn = mt.curves_on_screen(rect, 100.0, &m, time);
    let (_, row, _) = drawn.iter().find(|(n, ..)| *n == "gain").unwrap();
    // `gain` falls from 1 to 0 across the timeline: a quarter in, 0.75.
    let quarter = (row.x + row.w * 0.25) as f64;
    let mid = (row.y + row.h * 0.5) as f64;
    assert_eq!(
        mt.curve_readout((quarter, mid), rect, 100.0, &m, time)
            .as_deref(),
        Some("Gain  0.75")
    );
    // `env` rises from the box's floor to its ceiling; at the corner, which
    // is far from the line, the hover reads no curve.
    let (_, layer, _) = drawn.iter().find(|(n, ..)| *n == "env").unwrap();
    let corner = ((layer.x + 2.0) as f64, (layer.y + 3.0) as f64);
    assert_eq!(mt.curve_readout(corner, rect, 100.0, &m, time), None);
    let first = ((layer.x + 1.0) as f64, (layer.y + layer.h - 1.0) as f64);
    assert_eq!(
        mt.curve_readout(first, rect, 100.0, &m, time).as_deref(),
        Some("env  point 0.00"),
        "an envelope with no label reads by its name"
    );
    assert!(!multitrack().hover_readout(), "no curves, no readout");
}

/// The shared axis a curved multitrack is read against.
fn mt_time(len: f64) -> Option<TimeSpace> {
    Some(TimeSpace::of(
        View {
            start: 0.0,
            len: len * 2.0,
        },
        len * 2.0,
    ))
}

/// **A hidden layer is not drawn, and what is not drawn is not edited.**
#[test]
fn hiding_a_layer_takes_it_out_of_the_picture_and_out_of_reach() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    let mut mt = curved();
    assert!(mt.set("hidden", &Value::from("env gain")));
    assert!(
        mt.curves_on_screen(rect, 100.0, &m, mt_time(500.0))
            .is_empty(),
        "neither is drawn"
    );
}

/// **A press lands on a curve's own points, never on the rectangle it
/// shares** -- so an envelope drawn across a box leaves the box draggable,
/// and the press that misses the line moves the box instead.
#[test]
fn a_press_beside_the_line_still_moves_the_box() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    let len = 1000.0;
    let mut mt = curved();
    // The envelope on `a` runs from its floor to its ceiling, so the top
    // left corner of the box is far from the line.
    let at = mt.track_rects(rect, &Metrics::default());
    let body = track::track_body(at[0], false, 100.0, &m);
    let corner = (f64::from(body.x) + 2.0, f64::from(at[0].y) + 3.0);
    assert!(matches!(
        mt.press(corner, &input(&m, rect, len)),
        Claim::Take(_)
    ));
    assert!(mt.grab.is_some(), "the box took it");
    assert!(mt.holding.is_none(), "and no curve did");
    assert_eq!(mt.layer, None, "the placement is still what is in hand");
}

/// **A break-point is grabbed on the pixels it was drawn on**, and moving
/// one reports every curve there is -- the payload is the multitrack's, so a
/// `/gui_set points` of what came back is the identity.
#[test]
fn dragging_a_point_reports_every_curve() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    let len = 1000.0;
    let mut mt = curved();
    let (_, row, space) = *mt
        .curves_on_screen(rect, 100.0, &m, mt_time(500.0))
        .iter()
        .find(|(n, ..)| *n == "gain")
        .expect("the row");
    // The first point of `gain` is at time zero and value one: the top
    // left of its row.
    let start = space.view.start;
    let x = f64::from(row.x) + (0.0 - start) / space.view.len * f64::from(row.w);
    let from = (x, f64::from(row.y) + 1.0);
    let inp = Input {
        time: mt_time(500.0),
        ..input(&m, rect, len)
    };
    assert!(matches!(mt.press(from, &inp), Claim::Take(_)));
    assert_eq!(
        mt.layer.as_deref(),
        Some("gain"),
        "the press took the layer"
    );
    let to = (x, f64::from(row.y + row.h) - 1.0);
    mt.drag(to, &inp);
    let msgs = mt.release(to, true, &inp).into_messages();
    let args = msgs.first().expect("an edit");
    assert_eq!(args[0], OscType::String("points".into()));
    assert_eq!(
        args.len(),
        1 + 5 * 4,
        "the tag, then a quintuple per point of every curve"
    );
    assert_eq!(args[1], OscType::String("gain".into()));
    assert_eq!(args[11], OscType::String("env".into()), "the layer too");
}

/// **A second press on a box is a press like the first**: the multitrack edits
/// non-destructively and opens nothing over what a box holds, so a double click
/// grabs the box and says nothing.
#[test]
fn a_second_press_on_a_box_is_a_press() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let len = 1000.0;
    let mut mt = multitrack();
    let on_a = xy(&mt, &m, rect, 250.0, len, 0);
    let twice = Input {
        clicks: 2,
        ..input(&m, rect, len)
    };
    let Claim::Take(take) = mt.press(on_a, &twice) else {
        panic!("the second press is taken");
    };
    assert!(
        take.events.into_messages().is_empty(),
        "and reports nothing"
    );
    assert!(mt.grab.is_some(), "it grabs the box, as one press does");
}

/// **A track is zoomed vertically by pulling its header's bottom edge**, and
/// the height a hand set survives what the multitrack says next: a `tracks`
/// payload states a height on every row, so a fader moved or a track added
/// would otherwise take the zoom away with it.
#[test]
fn a_track_is_zoomed_by_its_bottom_edge_and_keeps_it() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    let len = 1000.0;
    let mut mt = multitrack();
    let inp = input(&m, rect, len);
    let band =
        crate::host::timeline::gutter_band(mt.track_rects(rect, &Metrics::default())[0], 100.0);
    let edge = (f64::from(band.x) + 4.0, f64::from(band.y + band.h) - 1.0);
    let was = mt.tracks[0].height;

    assert!(matches!(mt.press(edge, &inp), Claim::Take(_)));
    assert_eq!(mt.tracks[0].height, was, "the press resizes nothing");
    mt.drag((edge.0, edge.1 + 60.0), &inp);
    assert_eq!(mt.tracks[0].height, was + 60.0, "the row follows the hand");
    assert_eq!(mt.tracks[1].height, was, "and only that row");
    assert!(
        mt.release((edge.0, edge.1 + 60.0), true, &inp)
            .into_messages()
            .is_empty(),
        "how tall a row is drawn is this window's: the multitrack is not asked"
    );

    // The client redraws its rows -- a fader moved, a track added -- and
    // the height a hand set is still the height.
    assert!(mt.set(
        "tracks",
        &serde_json::json!(["noise", "Noise", 100, 1, "tone", "", 100, 1]),
    ));
    assert_eq!(
        mt.tracks[0].height,
        was + 60.0,
        "the zoom outlived the payload"
    );
    assert_eq!(mt.tracks[0].shown(), "Noise", "and the payload landed");
}

/// **A row's height is logical**, as `h` is: a window at a scale of 2 draws a
/// track of 100 two hundred device pixels tall, and a hand pulling its edge by
/// sixty device pixels has made it thirty taller.
#[test]
fn a_track_s_height_is_resolved_at_the_window_s_scale() {
    let one = Metrics::default();
    let two = Metrics::default().resolved(2.0);
    let rect = Rect::new(0.0, 0.0, 600.0, 800.0);
    let mut mt = multitrack();
    let was = mt.tracks[0].height;
    let at_one = mt.track_rects(rect, &one);
    let at_two = mt.track_rects(rect, &two);
    assert_eq!(at_two[1].y - rect.y, 2.0 * (at_one[1].y - rect.y));
    assert_eq!(at_two[0].h, 2.0 * at_one[0].h);

    let inp = input(&two, rect, 1000.0);
    let band = crate::host::timeline::gutter_band(at_two[0], inp.indent);
    let edge = (f64::from(band.x) + 4.0, f64::from(band.y + band.h) - 1.0);
    assert!(matches!(mt.press(edge, &inp), Claim::Take(_)));
    mt.drag((edge.0, edge.1 + 60.0), &inp);
    assert_eq!(
        mt.tracks[0].height,
        was + 30.0,
        "the hand's pixels, made logical"
    );
    mt.release((edge.0, edge.1 + 60.0), true, &inp);

    // The scroll is kept logical too: as far down as there is to go is the
    // same place in the stack at either scale.
    let short = Rect::new(0.0, 0.0, 600.0, 100.0);
    let deepest = mt.clamped_scroll(short, &two, f32::MAX);
    let content = mt.stack(&two).content_height();
    assert_eq!(deepest, (content - short.h) / 2.0);
}

/// **The stack has vertical gestures of its own** *(asked for by the user
/// 2026-09-12, to make the example a multitrack editor worth trying)*: the
/// wheel scrolls it and, with Ctrl, zooms its rows.
///
/// The plain wheel over the boxes is left to the time axis, which is what it
/// is over every timeline view here -- so this element declines it, and the
/// machine behind it goes on to the axis, Shift and Ctrl too; over the
/// headers it scrolls, with Shift as without, and Ctrl zooms every row.
#[test]
fn the_wheel_scrolls_the_stack_and_zooms_its_rows() {
    let m = Metrics::default();
    // Short on purpose: three rows of a hundred-odd pixels do not fit, so
    // there is something below to scroll to.
    let rect = Rect::new(0.0, 0.0, 600.0, 150.0);
    let len = 1000.0;
    let mut mt = multitrack();
    mt.curves = vec![model::Curve {
        name: "c".into(),
        owner: "noise".into(),
        label: String::new(),
        min: 0.0,
        max: 1.0,
        height: CURVE_H,
    }];
    let inp = input(&m, rect, len);
    let plain = |mods: Mods| Input { mods, ..inp };
    let on_track = (
        10.0,
        f64::from(mt.track_rects(rect, &Metrics::default())[0].y) + 5.0,
    );

    // The plain wheel over the boxes is the axis', so nothing here answers
    // it; **over the headers it scrolls the tracks**, the strip they are.
    let on_box = (f64::from(inp.indent) + 50.0, on_track.1);
    assert!(
        mt.wheel(on_box, (0.0, 1.0), &plain(Mods::default()))
            .is_none()
    );
    assert_eq!(mt.scroll, 0.0);
    assert!(
        mt.wheel(on_track, (0.0, -1.0), &plain(Mods::default()))
            .is_some()
    );
    assert!(mt.scroll > 0.0, "the headers scrolled: {}", mt.scroll);
    mt.scroll = 0.0;

    // The headers scroll only as far as there is stack below.
    let none = Mods::default();
    let over = mt.stack(&Metrics::default()).content_height() - rect.h;
    for _ in 0..50 {
        mt.wheel(on_track, (0.0, -1.0), &plain(none));
    }
    assert_eq!(mt.scroll, over, "and stops at the last row");
    assert!(
        mt.wheel(on_track, (0.0, -1.0), &plain(none)).is_some(),
        "and is still taken there: a stack at its end does nothing, rather \
         than letting the multitrack zoom under the hand"
    );
    assert_eq!(mt.scroll, over, "and nothing moved");
    for _ in 0..60 {
        mt.wheel(on_track, (0.0, 1.0), &plain(none));
    }
    assert_eq!(mt.scroll, 0.0, "and back at the top, never above it");

    // **Over the tracks the wheel is the time axis's**, with a modifier
    // too: Shift scrolls the time and Ctrl is no row's, so both are declined
    let shift = Mods {
        shift: true,
        ..Mods::default()
    };
    let ctrl = Mods {
        ctrl: true,
        ..Mods::default()
    };
    let heights: Vec<f32> = mt.tracks.iter().map(|t| t.height).collect();
    assert!(mt.wheel(on_box, (0.0, -1.0), &plain(shift)).is_none());
    assert!(mt.wheel(on_box, (0.0, 1.0), &plain(ctrl)).is_none());
    assert_eq!(mt.scroll, 0.0);
    assert_eq!(
        mt.tracks.iter().map(|t| t.height).collect::<Vec<_>>(),
        heights
    );

    // **Shift over the headers is the plain wheel**: the stack does not
    // scroll sideways, and no row changes its height.
    assert!(mt.wheel(on_track, (0.0, -1.0), &plain(shift)).is_some());
    assert!(mt.scroll > 0.0, "it scrolled: {}", mt.scroll);
    mt.scroll = 0.0;
    assert_eq!(
        mt.tracks.iter().map(|t| t.height).collect::<Vec<_>>(),
        heights
    );

    // **Ctrl over the headers zooms every row at once**, in proportion,
    // whichever row is under the pointer, and holds where one would pass its
    // floor or its ceiling
    let ratios = |mt: &Multitrack| {
        let base = mt.tracks[0].height;
        (mt.tracks[1].height / base, mt.curves[0].height / base)
    };
    let before = ratios(&mt);
    let was = mt.tracks[0].height;
    let row = mt.stack(&Metrics::default()).rects(rect, mt.scroll)[1];
    let on_curve = (10.0, f64::from(row.y) + 5.0);
    assert!(matches!(
        mt.row_kind(&inp, on_curve.1),
        Some(stack::Row::Curve(0))
    ));
    assert!(mt.wheel(on_track, (0.0, 1.0), &plain(ctrl)).is_some());
    let once = mt.tracks[0].height;
    assert!(once > was, "every row grew");
    assert!(mt.wheel(on_curve, (0.0, 1.0), &plain(ctrl)).is_some());
    assert!(mt.tracks[0].height > once, "from a curve's row as well");

    // And the heights survive the payload that redraws the rows, the way a
    // track's height set by a header drag does.
    let tall = (mt.tracks[0].height, mt.curves[0].height);
    assert!(mt.set(
        "tracks",
        &serde_json::json!(["noise", "", 100, 1, "tone", "", 100, 1]),
    ));
    assert!(mt.set("curves", &Value::from(r#"["c", "noise", "", 0, 1, 40]"#)));
    assert_eq!((mt.tracks[0].height, mt.curves[0].height), tall);
    let after = ratios(&mt);
    assert!((before.0 - after.0).abs() < 1e-4 && (before.1 - after.1).abs() < 1e-4);
    for _ in 0..200 {
        mt.wheel(on_track, (0.0, -1.0), &plain(ctrl));
    }
    let after = ratios(&mt);
    assert!(
        (before.0 - after.0).abs() < 1e-3 && (before.1 - after.1).abs() < 1e-3,
        "held at the floor in proportion"
    );
    assert!(mt.tracks.iter().all(|t| t.height >= MIN_LANE_H - 1e-3));
    assert!(mt.curves[0].height >= MIN_CURVE_H - 1e-3);
}

/// **The user's own sequence**: make a track, press its `A`, and the row
/// has to be there *(found 2026-09-12: "al crear un track y activar A no
/// hace nada, al crear otro track aparece la automatizacion del
/// anterior")*.
///
/// Every step of it passed on its own and the path did not, which is the
/// third time this seam has done that -- so this walks the whole thing: the
/// double click that makes the row, the correction that renames it from the
/// word this minted to the id the multitrack gave it, the press on `A`, and the
/// correction that carries the curve the owner made.
/// **The toggle hides and shows the row it is about** *(found 2026-09-12 by
/// the user: "la A sigue sin ocultar ni mostrar")*.
///
/// The press flipped `curves`, which nothing draws from: the stack is built
/// from `hidden`, and the owner answers with the picture only when a
/// **name** changes. So hiding stated nothing anybody could see, and the
/// first press on a bare track looked like it worked only because it mints a
/// curve.
#[test]
fn the_toggle_hides_the_row_and_shows_it_again() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    let len = 1000.0;
    let mut mt = from_props(&props(
        r#"{"tracks": ["10", "noise", 96, 1],
            "curves": ["100", "10", "gain", 0, 1, 40],
            "hidden": ""}"#,
    ));
    let indent = mt.gutter(&m);
    let inp = Input {
        indent,
        ..input(&m, rect, len)
    };
    let rows = |mt: &Multitrack| {
        let stack = mt.stack(&Metrics::default());
        (0..stack.len())
            .filter_map(|i| stack.row(i))
            .collect::<Vec<_>>()
    };
    let press = |mt: &mut Multitrack| {
        let band = crate::host::timeline::gutter_band(
            mt.track_rects(rect, &Metrics::default())[0],
            indent,
        );
        let cell = track::header_parts(band, &mt.header(&mt.tracks[0], indent), &m)
            .curves
            .expect("the toggle");
        let at = (
            f64::from(cell.x + cell.w / 2.0),
            f64::from(cell.y + cell.h / 2.0),
        );
        let Claim::Take(take) = mt.press(at, &inp) else {
            panic!("the header takes it")
        };
        take.events.into_messages()
    };

    assert_eq!(
        rows(&mt),
        vec![stack::Row::TrackRow(0), stack::Row::Curve(0)]
    );

    let msgs = press(&mut mt);
    assert_eq!(msgs[0][4], OscType::Int(0), "the row says it is hidden");
    assert_eq!(
        rows(&mt),
        vec![stack::Row::TrackRow(0)],
        "and the row is gone from the stack, under the hand"
    );

    // **And the owner says nothing**, because no name changed -- which is
    // exactly why the press has to state it here.
    let msgs = press(&mut mt);
    assert_eq!(msgs[0][4], OscType::Int(1));
    assert_eq!(
        rows(&mt),
        vec![stack::Row::TrackRow(0), stack::Row::Curve(0)]
    );
}

#[test]
fn a_track_made_here_shows_the_automation_its_toggle_asked_for() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    let len = 1000.0;
    let mut mt = from_props(&props(r#"{"tracks": ["10", "noise", 96, 0], "clips": []}"#));
    let indent = mt.gutter(&m);
    let inp = Input {
        indent,
        ..input(&m, rect, len)
    };

    // The double click under the last header: a track, at the end.
    let under = (
        f64::from(rect.x) + 5.0,
        f64::from(mt.track_rects(rect, &Metrics::default())[0].y + mt.tracks[0].height) + 20.0,
    );
    let twice = Input { clicks: 2, ..inp };
    let Claim::Take(_) = mt.press(under, &twice) else {
        panic!("the band under the last header makes one")
    };
    assert_eq!(mt.tracks.len(), 2);
    assert_eq!(mt.tracks[1].name, "track 1", "a word this minted");
    assert!(!mt.tracks[1].curves, "and it asks for no automation");

    // The owner made the track and named it by its id.
    assert!(mt.set(
        "tracks",
        &Value::from(r#"["10", "noise", 96, 0, "101", "track 101", 96, 0]"#)
    ));

    // `A` on the new row.
    let band =
        crate::host::timeline::gutter_band(mt.track_rects(rect, &Metrics::default())[1], indent);
    let cell = track::header_parts(band, &mt.header(&mt.tracks[1], indent), &m)
        .curves
        .expect("the toggle");
    let Claim::Take(take) = mt.press(
        (
            f64::from(cell.x + cell.w / 2.0),
            f64::from(cell.y + cell.h / 2.0),
        ),
        &inp,
    ) else {
        panic!("the header takes it")
    };
    let msgs = take.events.into_messages();
    assert_eq!(msgs[0][8], OscType::Int(1), "the row asks: {:?}", msgs[0]);

    // The owner made the curve and answers with the whole picture.
    assert!(mt.set(
        "tracks",
        &Value::from(r#"["10", "noise", 96, 0, "101", "track 101", 96, 1]"#)
    ));
    assert!(mt.set(
        "curves",
        &Value::from(r#"["103", "101", "gain", 0, 1, 40]"#)
    ));
    assert!(mt.set("hidden", &Value::from("")));

    // And the row is in the stack, under the track it belongs to.
    let stack = mt.stack(&Metrics::default());
    let rows: Vec<stack::Row> = (0..stack.len()).filter_map(|i| stack.row(i)).collect();
    assert_eq!(
        rows,
        vec![
            stack::Row::TrackRow(0),
            stack::Row::TrackRow(1),
            stack::Row::Curve(0)
        ],
        "the curve row is there, under its track"
    );
}

/// **A hidden curve is a row that is not there** *(found 2026-09-12 by the
/// user, pressing the header's toggle: "la A sigue sin ocultar ni
/// mostrar")*.
///
/// The stack reserved a band for every curve and the drawing skipped the
/// hidden ones, which is a hole exactly where the row was: the picture did
/// not change when a hand hid one and did not change when it showed one
/// either -- the same gap, with or without a line in it. The toggle was
/// working the whole way down and there was nothing to see at the end of
/// it, which is the most expensive kind of correct.
#[test]
fn a_hidden_curve_gives_its_row_back() {
    let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    let mut mt = multitrack();
    mt.curves = vec![model::Curve {
        name: "c".into(),
        owner: "noise".into(),
        label: String::new(),
        min: 0.0,
        max: 1.0,
        height: CURVE_H,
    }];
    let with_row = mt.stack(&Metrics::default()).content_height();
    let rows = mt.stack(&Metrics::default()).len();

    assert!(mt.set("hidden", &Value::from("c")));
    assert_eq!(
        mt.stack(&Metrics::default()).len(),
        rows - 1,
        "the row is gone, not blank"
    );
    assert_eq!(
        mt.stack(&Metrics::default()).content_height(),
        with_row - (CURVE_H + mt.gap),
        "and the stack is shorter by exactly that row"
    );
    // The track under it moves up, which is the whole of what a hand sees.
    let after = mt.track_rects(rect, &Metrics::default())[1].y;
    assert!(mt.set("hidden", &Value::from("")));
    assert!(
        mt.track_rects(rect, &Metrics::default())[1].y > after,
        "and showing it puts the row back"
    );
    assert_eq!(mt.stack(&Metrics::default()).len(), rows);
}

/// **`A` in a track's header shows and hides its automation rows** *(asked
/// for by the user 2026-09-12, as a facility for trying the example)*.
///
/// It rides the `tracks` report the mute and the solo beside it ride, and
/// the owner answers by saying which curves are visible -- a row a multitrack
/// shows is the multitrack's, and this is a control over that rather than a
/// second place for it to be recorded.
#[test]
fn the_headers_automation_toggle_reports_the_tracks() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    let len = 1000.0;
    let mut mt = multitrack();
    // **The band the widget asks for**, which is what holds the controls:
    // a fourth cell is part of what the gutter has to be wide enough for,
    // and taking a number out of the air here would test a header nobody
    // lays out.
    let indent = mt.gutter(&m);
    let inp = Input {
        indent,
        ..input(&m, rect, len)
    };

    // **Offered on a bare track too**: the first press is what asks for the
    // automation, so a button only on tracks that have one would be a
    // button nobody could reach to make the first.
    assert!(
        track::header_parts(
            crate::host::timeline::gutter_band(
                mt.track_rects(rect, &Metrics::default())[0],
                indent
            ),
            &mt.header(&mt.tracks[0], indent),
            &m,
        )
        .curves
        .is_some(),
        "a track with nothing to show still offers the verb"
    );
    let band =
        crate::host::timeline::gutter_band(mt.track_rects(rect, &Metrics::default())[0], indent);
    let cell = track::header_parts(band, &mt.header(&mt.tracks[0], indent), &m)
        .curves
        .expect("the track has automation, so it has the toggle");
    let at = (
        f64::from(cell.x + cell.w / 2.0),
        f64::from(cell.y + cell.h / 2.0),
    );
    let Claim::Take(take) = mt.press(at, &inp) else {
        panic!("the header takes it")
    };
    assert!(!mt.tracks[0].curves, "it flipped");
    let msgs = take.events.into_messages();
    assert_eq!(msgs[0][0], OscType::String("tracks".into()));
    assert_eq!(
        msgs[0][4],
        OscType::Int(0),
        "and the row says its automation is hidden"
    );
}

/// A region as the document writes one, a second of source 1.
const REGION: &str = r#"{"id": 9, "position": 0.0, "length": 1.0, "content": {"kind": "window", "window": {"source": {"source": 1}, "start": 0.0, "duration": 1.0}}}"#;

/// A block of regions on the clipboard, `rows` tracks tall, copied from track
/// `from`: what the owner puts there for a copy of boxes.
fn regions_block(rows: &[usize], from: usize) -> crate::host::clipboard::Clip {
    let rows: Vec<String> = rows
        .iter()
        .map(|track| format!(r#"{{"track": {track}, "regions": [{REGION}]}}"#))
        .collect();
    let doc = format!(
        r#"{{"content": {{"kind": "regions", "rows": [{}], "from": {from}, "origin": "here"}}}}"#,
        rows.join(", ")
    );
    let mut clipboard = crate::host::clipboard::Clip::default();
    clipboard.put(
        clausters_document::clipboard::Clipboard::parse(&doc),
        Vec::new(),
    );
    clipboard
}

/// **A copy and a cut name the boxes held, for the owner**: the regions are
/// the owner's, whole, and what a box is drawn with is not all a region is.
/// Neither changes what the window draws: a cut is the owner's edit, drawn
/// when it answers.
#[test]
fn a_copy_and_a_cut_name_the_held_boxes_for_the_owner() {
    let mut clipboard = crate::host::clipboard::Clip::default();
    let mut mt = multitrack();
    let names: Vec<OscType> = mt
        .clips
        .iter()
        .map(|clip| OscType::String(clip.name.clone()))
        .collect();
    for (verb, tag) in [(Verb::Copy, "copy"), (Verb::Cut, "cut")] {
        mt.selected = vec![0, 1];
        let said = mt
            .verb(
                verb,
                &mut KeyInput {
                    mods: Mods::default(),
                    clipboard: &mut clipboard,
                    cursor: None,
                    range: None,
                    now_ms: 0.0,
                },
            )
            .expect("reported")
            .into_messages();
        let mut expected = vec![OscType::String(tag.into())];
        expected.extend(names.clone());
        assert_eq!(said, vec![expected]);
        assert_eq!(mt.clips.len(), 2, "the window draws what the owner answers");
    }
    assert!(mt.selected.is_empty(), "a cut lets go of what it took");
}

/// **A paste names where the block lands, and the block's topmost row lands
/// on the selected track**: the cursor says when, the header says where, and
/// with no track selected the owner lands it on the tracks it came from
/// (`-1`). The defect the anchor pins (found 2026-09-12 by the user): rows
/// anchored at the earliest box *in time* put part of a block above the
/// track the hand pointed at.
#[test]
fn a_paste_names_where_the_block_lands() {
    let tracks: String = (0..7)
        .map(|i| format!(r#""t{i}", "", 100, 1"#))
        .collect::<Vec<_>>()
        .join(", ");
    let mut mt = from_props(&props(&format!(r#"{{"tracks": [{tracks}], "clips": []}}"#)));
    let mut clipboard = regions_block(&[0, 1, 3], 1);
    let mut paste = |mt: &mut Multitrack| {
        mt.verb(
            Verb::Paste,
            &mut KeyInput {
                mods: Mods::default(),
                clipboard: &mut clipboard,
                cursor: Some(0.0),
                range: None,
                now_ms: 0.0,
            },
        )
        .expect("reported")
        .into_messages()
    };
    mt.track = Some(3);
    let said = paste(&mut mt);
    assert_eq!(
        said[0][..3],
        [
            OscType::String("paste".into()),
            OscType::Double(0.0),
            OscType::Int(3)
        ]
    );
    let OscType::String(doc) = &said[0][3] else {
        panic!("the clipboard travels with the paste");
    };
    assert_eq!(
        clausters_document::clipboard::Clipboard::parse(doc).kind(),
        "regions"
    );
    mt.track = None;
    assert_eq!(paste(&mut mt)[0][2], OscType::Int(-1));
    // **the tracks an owner holds are the ones a verb acts on**: a window
    // composed again is told them alone
    assert!(mt.set("held_tracks", &serde_json::json!(["t3", "t2"])));
    assert_eq!(paste(&mut mt)[0][2], OscType::Int(2), "the first of them");
    mt.track = Some(3);
    assert!(mt.set("held_tracks", &serde_json::json!(["t3", "t2"])));
    assert_eq!(paste(&mut mt)[0][2], OscType::Int(3), "the one pointed at");
    assert!(mt.set("held_tracks", &serde_json::json!([])));
    assert_eq!(paste(&mut mt)[0][2], OscType::Int(-1), "let go with them");
    let made = format!(r#"{{"tracks": [{tracks}], "clips": [], "held_tracks": ["t3"]}}"#);
    let mut made = from_props(&props(&made));
    assert_eq!(paste(&mut made)[0][2], OscType::Int(3));
    assert!(made.remove_track().is_some(), "and Delete takes it");
    assert!(made.track_named("t3").is_none());
    assert!(
        mt.clips.is_empty(),
        "the window draws what the owner answers"
    );
}

/// **A block that does not fit is refused, not flattened**, and so is a
/// clipboard that holds no boxes.
///
/// It used to clamp every row past the last track onto that track, which
/// turned a block several tracks tall into a pile on one -- the one thing a
/// paste promises not to do. The multitrack gains no track either: making one is
/// a verb of its own, and a paste is not the place to grow the thing it is
/// pasting into.
#[test]
fn a_paste_that_runs_past_the_last_track_says_so() {
    let mut mt = multitrack();
    let mut clipboard = regions_block(&[0, 1], 0);
    let keys = |mt: &mut Multitrack, clipboard: &mut crate::host::clipboard::Clip| {
        mt.verb(
            Verb::Paste,
            &mut KeyInput {
                mods: Mods::default(),
                clipboard,
                cursor: Some(100.0),
                range: None,
                now_ms: 0.0,
            },
        )
    };
    // Two tracks, a block two tracks tall, pasted onto the second: the
    // second half has nowhere to go.
    mt.track = Some(1);
    let said = refusal(keys(&mut mt, &mut clipboard));
    assert_eq!(
        said,
        Some("this block is 2 track(s) tall and needs 3 here; the multitrack has 2".to_string())
    );
    // Onto the first, the same block fits exactly.
    mt.track = Some(0);
    assert_eq!(refusal(keys(&mut mt, &mut clipboard)), None);
    let mut text = crate::host::clipboard::Clip::default();
    text.set_text("a line of text");
    let said = refusal(keys(&mut mt, &mut text));
    assert_eq!(
        said,
        Some("the clipboard holds text, not boxes of a multitrack".to_string())
    );
}

/// **An automation row's header is that curve's**: a press holds the curve and
/// no track, a Delete is of it, its two switches ask the owner, and its menu
/// is its own.
#[test]
fn an_automation_rows_header_holds_its_curve() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    let mut mt = curved();
    mt.set("tell_marks", &Value::from(true));
    mt.set("curves_armed", &Value::from(""));
    mt.set(
        "curve_menu",
        &serde_json::json!([{"label": "Add a Trim", "verb": "add_trim"}]),
    );
    let indent = mt.gutter(&m);
    let inp = Input {
        indent,
        ..input(&m, rect, 1000.0)
    };
    let name = mt.curves[0].name.clone();
    let row = mt.stack(&m).rects(rect, 0.0)[1];
    let band = crate::host::timeline::gutter_band(row, indent);
    let header = mt.curve_header(&mt.curves[0], indent);
    assert_eq!((header.active, header.writes), (Some(true), Some(false)));
    let parts = track::header_parts(band, &header, &m);
    let middle = |r: Rect| (f64::from(r.x + r.w / 2.0), f64::from(r.y + r.h / 2.0));
    let said = |claim: Claim| -> Vec<Vec<OscType>> {
        let Claim::Take(take) = claim else {
            panic!("the header takes it")
        };
        take.events.into_messages()
    };
    let word = |s: &str| OscType::String(s.into());
    for (cell, asked) in [
        (
            parts.active,
            vec![word("curve_enable"), word(&name), OscType::Int(0)],
        ),
        (parts.writes, vec![word("curve_arm"), word(&name)]),
    ] {
        let at = middle(cell.expect("the switch"));
        assert_eq!(said(mt.press(at, &inp)), [asked]);
        assert!(mt.held_curves.is_empty(), "a switch holds nothing");
    }
    // the band holds the curve, and lets go of the track
    mt.held_tracks = vec!["noise".into()];
    mt.told_tracks = Some(vec!["noise".into()]);
    let on = middle(parts.label);
    assert_eq!(
        said(mt.press(on, &inp)),
        [
            vec![word("tracks_marked")],
            vec![word("curves_marked"), word(&name)]
        ]
    );
    assert!(mt.held_tracks.is_empty() && mt.track.is_none());
    assert_eq!(mt.held_curves, [name.as_str()]);
    // its menu: its own entries and the owner's over curves, no track's
    let menu = mt.context_held(on, &inp);
    let labels: Vec<&str> = menu.iter().map(|e| e.label.as_str()).collect();
    assert_eq!(labels[..3], ["Curve Active", "Hide Curve", "Remove Curve"]);
    assert_eq!(*labels.last().unwrap(), "Add a Trim");
    assert!(!labels.contains(&"Rename"));
    // a track's header lets go of it
    let at = mt.track_rects(rect, &m)[0];
    let label = track::header_parts(
        crate::host::timeline::gutter_band(at, indent),
        &mt.header(&mt.tracks[0], indent),
        &m,
    )
    .label;
    mt.press(middle(label), &inp);
    assert!(mt.held_curves.is_empty());
    assert_eq!(mt.held_tracks, ["noise"]);
}

/// **A track's `E` and a box's ask for its chain to be shown**, each where it is
/// drawn, and its `A` says automation is heard with its curves hidden.
#[test]
fn the_switch_of_the_effects_names_whose_they_are() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    let mut mt = multitrack();
    let indent = mt.gutter(&m);
    assert_eq!(mt.header(&mt.tracks[0], indent).effects, None);
    mt.set("effects", &serde_json::json!(["noise", 1, "a", 0]));
    mt.set("automating", &serde_json::json!(["noise", 0]));
    let indent = mt.gutter(&m);
    let inp = Input {
        indent,
        ..input(&m, rect, 1000.0)
    };
    let header = mt.header(&mt.tracks[0], indent);
    assert_eq!(header.effects, Some(track::Chain::On));
    assert_eq!(header.automated, Some(false), "there, and off");
    let tone = mt.header(&mt.tracks[1], indent);
    assert_eq!(tone.effects, Some(track::Chain::Empty));
    assert_eq!(tone.automated, None);
    let band = crate::host::timeline::gutter_band(mt.track_rects(rect, &m)[0], indent);
    let on_track = track::header_parts(band, &header, &m).effects.expect("E");
    let (n, cr, _) = mt.boxes_on_screen(rect, indent, &m, inp.time)[0];
    assert_eq!(mt.clips[n].name, "a");
    let marks = track::ClipMarks {
        effects: track::Chain::Bypassed,
        ..Default::default()
    };
    let on_box = track::clip_effects_switch(cr, marks, &m).expect("E");
    for (r, name) in [(on_track, "noise"), (on_box, "a")] {
        let at = (f64::from(r.x + r.w / 2.0), f64::from(r.y + r.h / 2.0));
        let Claim::Take(take) = mt.press(at, &inp) else {
            panic!("taken")
        };
        assert_eq!(
            take.events.into_messages(),
            [vec![
                OscType::String("show_effects".into()),
                OscType::String(name.into())
            ]]
        );
        // its menu says the same, and bypasses the whole of it
        let menu = mt.context_at(at, &inp);
        let verbs: Vec<_> = menu.iter().filter_map(|e| e.verb.clone()).collect();
        for verb in ["show_effects", "bypass_effects"] {
            assert!(verbs.contains(&format!("{verb}:{name}")), "{verbs:?}");
        }
        let asked = mt.commanded(&format!("bypass_effects:{name}"));
        let asked = asked.expect("taken").into_messages();
        assert_eq!(asked[0][0], OscType::String("bypass_effects".into()));
    }
    assert!(mt.selected.is_empty(), "the switch holds no box");
}

/// **The button of a box's effects is over the box's curves**: a fade's line
/// and its first point cross it, and a press on it is the button's.
#[test]
fn a_fade_under_the_button_of_a_box_s_effects_does_not_take_its_press() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    let mut mt = faded();
    // full from the box's start: its line runs along the name's
    let points = serde_json::json!(["fade:a", 0, 1, 1, 0, "fade:a", 500, 1, 1, 0]);
    assert!(mt.set("points", &points));
    let inp = input(&m, rect, 1000.0);
    let (_, cr, _) = mt.boxes_on_screen(rect, inp.indent, &m, inp.time)[0];
    let marks = track::ClipMarks {
        effects: track::Chain::On,
        ..Default::default()
    };
    let r = track::clip_effects_switch(cr, marks, &m).expect("E");
    let at = (f64::from(r.x + 1.0), f64::from(r.y + 1.0));
    assert!(mt.curve_at(at, &inp).is_some(), "the line is there");
    mt.set("effects", &serde_json::json!(["a", 1]));
    let Claim::Take(take) = mt.press(at, &inp) else {
        panic!("taken")
    };
    let asked = take.events.into_messages();
    assert_eq!(asked[0][0], OscType::String("show_effects".into()));
}

/// **An automation row's header is the track's picture, not the track.** A
/// curve is drawn in a row of its own under the track it belongs to, so a
/// press on the band beside it addresses no track: it selects none, lets go
/// of none, and asks for none.
#[test]
fn an_automation_rows_header_addresses_no_track() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    let len = 1000.0;
    let mut mt = curved();
    let inp = input(&m, rect, len);
    // The curve row is the second entry of the stack: `noise`, its `gain`
    // row, then `tone`.
    let rows = mt.stack(&Metrics::default()).rects(rect, 0.0);
    let curve_row = rows[1];
    let on = (f64::from(rect.x) + 4.0, f64::from(curve_row.y) + 2.0);

    mt.track = Some(0);
    assert!(matches!(mt.press(on, &inp), Claim::Take(_)));
    assert_eq!(mt.track, Some(0), "the track a hand had is still in hand");
    assert_eq!(mt.tracks.len(), 2, "and nothing was added");

    // Nor does a double click there ask for a track: the band under the
    // *last* header is where there is nothing to point at.
    let twice = Input {
        clicks: 2,
        ..input(&m, rect, len)
    };
    mt.press(on, &twice);
    assert_eq!(mt.tracks.len(), 2, "a curve row is not empty header space");
}

/// **The header's level is a knob, and a knob turns by a drag.** A header
/// is a narrow band and a groove long enough to be read takes the width the
/// name needs; a dial reads and turns in the space there actually is. The
/// press changes nothing -- a dial has no left and right end to put the
/// pointer between -- and the turn is measured from where it landed.
#[test]
fn the_headers_level_is_a_knob_and_turns_by_the_drag() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let len = 1000.0;
    let mut mt = multitrack();
    stands(&mut mt, 0, "gain", 0.5);
    let inp = Input {
        indent: 200.0,
        ..input(&m, rect, len)
    };
    let at = mt.track_rects(rect, &Metrics::default());
    let band = crate::host::timeline::gutter_band(at[0], 200.0);
    let parts = track::header_parts(band, &mt.header(&mt.tracks[0], 200.0), &m);
    let cell = parts.dials[0].expect("the track offers a level");
    assert!(
        (cell.w - cell.h).abs() < 1.0,
        "a square cell, like the toggles beside it"
    );

    let on = (
        f64::from(cell.x + cell.w * 0.5),
        f64::from(cell.y + cell.h * 0.5),
    );
    assert!(matches!(mt.press(on, &inp), Claim::Take(_)));
    assert_eq!(shown(&mt, 0, "gain"), 0.5, "the press turns nothing");

    // Up raises, and by the distance travelled rather than to where the
    // pointer is.
    let gain = |mt: &Multitrack| shown(mt, 0, "gain");
    let turned = mt.drag((on.0, on.1 - f64::from(cell.h)), &inp);
    // It reports as it goes, like every other control.
    assert!(!turned.is_empty());
    let raised = gain(&mt);
    assert!(raised > 0.5, "a turn upward raises it");
    mt.drag((on.0, on.1 + f64::from(cell.h)), &inp);
    assert!(gain(&mt) < raised, "and back down lowers it");
    mt.release(on, true, &inp);

    // **A double click puts it back at its default**, unity, as the mixer's
    // fader does, and reports it.
    let twice = Input { clicks: 2, ..inp };
    match mt.press(on, &twice) {
        Claim::Take(take) => assert!(!take.events.is_empty(), "reported"),
        other => panic!("expected a take, got {other:?}"),
    }
    assert_eq!(gain(&mt), 1.0, "unity");
}

/// **A knob shows its parameter**: what drives it moves it on the live layer,
/// and a hand on it reports the parameter's value from where it stands, the
/// parameter's own left as it was.
#[test]
fn a_knob_shows_what_drives_its_parameter_and_a_hand_goes_on_from_it() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let mut mt = from_props(&props(
        r#"{"tracks": ["noise", "", 100, 1], "clips": ["a", "noise", 0, 500, 0, "", 0]}"#,
    ));
    let gain = part("noise", "gain");
    assert!(mt.parts().contains(&(gain.clone(), param(0, "gain"))));
    mt.show(Some(&gain), &serde_json::json!(0.5));
    assert!(!mt.header(&mt.tracks[0], 200.0).dials[0].live);
    mt.drive(Some(&gain), Some(30));
    mt.show(Some(&gain), &serde_json::json!(0.75));
    assert!(mt.header(&mt.tracks[0], 200.0).dials[0].live, "as it moves");
    let port = |mt: &Multitrack| *mt.tracks[0].port("gain").expect("a knob");
    assert_eq!((port(&mt).shown(), port(&mt).value), (0.75, 0.5));

    let inp = Input {
        indent: 200.0,
        ..input(&m, rect, 1000.0)
    };
    let band =
        crate::host::timeline::gutter_band(mt.track_rects(rect, &Metrics::default())[0], 200.0);
    let cell = track::header_parts(band, &mt.header(&mt.tracks[0], 200.0), &m).dials[0].unwrap();
    let on = (
        f64::from(cell.x + cell.w * 0.5),
        f64::from(cell.y + cell.h * 0.5),
    );
    assert!(matches!(mt.press(on, &inp), Claim::Take(_)));
    let mut turned = mt.drag((on.0, on.1 - 4.0), &inp);
    let wrote = turned.take_wrote().expect("which dial it was");
    assert_eq!(wrote.part, gain);
    assert!(wrote.continuous);
    let held = port(&mt).shown();
    assert!(held > 0.75, "from where it stood, upward: {held}");
    assert_eq!(wrote.value, Value::from(held));
    assert!(turned.into_messages().is_empty(), "the host says it");
    assert_eq!(port(&mt).value, 0.5, "its own value is not written");
    let released = mt.release((on.0, on.1 - 4.0), true, &inp).into_messages();
    assert!(released.is_empty(), "{released:?}");
}

/// **A click on a header's mute is the other state of what it shows**, off
/// the bus that drives it as off its own value.
#[test]
fn a_click_on_a_mute_is_the_other_state_of_what_it_shows() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let mut mt = from_props(&props(
        r#"{"tracks": ["noise", "", 100, 1], "clips": ["a", "noise", 0, 500, 0, "", 0]}"#,
    ));
    let mute = part("noise", "mute");
    mt.drive(Some(&mute), Some(31));
    mt.show(Some(&mute), &serde_json::json!(1.0));
    let band =
        crate::host::timeline::gutter_band(mt.track_rects(rect, &Metrics::default())[0], 100.0);
    let cell = track::header_parts(band, &mt.header(&mt.tracks[0], 100.0), &m)
        .mute
        .expect("a mute");
    let on = (
        f64::from(cell.x + cell.w * 0.5),
        f64::from(cell.y + cell.h * 0.5),
    );
    let Claim::Take(mut take) = mt.press(on, &input(&m, rect, 1000.0)) else {
        panic!("the press is taken");
    };
    let wrote = take.events.take_wrote().expect("the mute");
    assert_eq!((wrote.part, wrote.value), (mute, Value::from(0.0)));
    assert!(!wrote.continuous);
    assert!(!mt.tracks[0].is_on("mute"), "its own value is not set");
}

/// **Each control of a header is said under the pointer**: what it is and
/// what it holds, and nothing off them.
#[test]
fn each_control_of_a_header_has_its_reading() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let mt = from_props(&props(
        r#"{"tracks": ["noise", "", 160, 1], "clips": ["a", "noise", 0, 500, 0, "", 0]}"#,
    ));
    let indent = 320.0;
    let band = crate::host::timeline::gutter_band(mt.track_rects(rect, &m)[0], indent);
    let header = mt.header(&mt.tracks[0], indent);
    let parts = track::header_parts(band, &header, &m);
    let read = |cell: Rect| {
        let at = (
            f64::from(cell.x + cell.w * 0.5),
            f64::from(cell.y + cell.h * 0.5),
        );
        mt.header_readout(at, rect, indent, &m)
    };
    assert_eq!(read(parts.mute.unwrap()).as_deref(), Some("Mute off"));
    assert_eq!(read(parts.solo.unwrap()).as_deref(), Some("Solo off"));
    assert_eq!(read(parts.curves.unwrap()).as_deref(), Some("Curves shown"));
    let volume = read(parts.dials[0].unwrap()).expect("a reading");
    assert!(volume.starts_with("Volume "), "{volume}");
    assert_eq!(mt.part_said(&part("noise", "gain")), Some(volume));
    assert_eq!(mt.part_said(&part("other", "gain")), None);
    assert_eq!(read(Rect::new(400.0, 40.0, 2.0, 2.0)), None, "the lane");
}

/// **A header has the controls `params` gives it**: a folder that does not sum
/// has its mute and its solo and no dial.
#[test]
fn a_header_has_the_controls_it_is_given() {
    let mt = from_props(&props(
        r#"{"tracks": ["f", "Folder", 100, 1], "params": ["f", "mute", 7, "f", "solo", 8]}"#,
    ));
    let header = mt.header(&mt.tracks[0], 200.0);
    assert!(header.dials.is_empty(), "no dial");
    assert_eq!(
        mt.parts(),
        vec![(part("f", "mute"), 7), (part("f", "solo"), 8)]
    );
}

/// **A drag snaps to the edges of the boxes already on the track**, which is
/// what makes two of them meetable at the sample: with no quantization a
/// hand never lands one box exactly where another ends, so `j` never had
/// two boxes to join. A hand that keeps pulling past the tolerance goes on
/// through and overlaps them, which is a crossfade and legal.
#[test]
fn a_drag_meets_the_box_beside_it_and_j_joins_the_two() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let len = 1000.0;
    // The two halves of a cut: `b` reads on from where `a` stops, which is
    // the other half of what a join needs.
    let mut mt = from_props(&props(
        r#"{"tracks": ["one", "", 100, 1],
            "clips": ["a", "one", 0, 200, 0, "", 0, "b", "one", 500, 200, 200, "", 0]}"#,
    ));
    let inp = input(&m, rect, len);

    // Drag `b` back to *near* where `a` ends: near enough to mean it, and
    // not near enough for a hand to land it by aim.
    let from = xy(&mt, &m, rect, 550.0, len, 0);
    let to = xy(&mt, &m, rect, 253.0, len, 0);
    assert!(matches!(mt.press(from, &inp), Claim::Take(_)));
    mt.drag(to, &inp);
    assert_eq!(
        mt.clips[1].place.offset, 200.0,
        "it met the box beside it exactly"
    );

    // Pull well past the tolerance and it goes on through: an overlap is a
    // crossfade, not a refusal.
    let over = xy(&mt, &m, rect, 400.0, len, 0);
    mt.drag(over, &inp);
    assert_eq!(
        mt.clips[1].place.offset, 350.0,
        "the hand went on through: an overlap is a crossfade, not a refusal"
    );
    mt.release(over, true, &inp);

    // Meeting is what `j` needs: with the two touching, it asks for them.
    mt.clips[1].place.offset = 200.0;
    mt.selected = vec![0, 1];
    let mut clipboard = crate::host::clipboard::Clip::default();
    assert_eq!(
        joined(mt.verb(
            Verb::Join,
            &mut KeyInput {
                mods: Mods::default(),
                clipboard: &mut clipboard,
                cursor: None,
                range: None,
                now_ms: 0.0,
            },
        )),
        vec!["a".to_string(), "b".to_string()],
        "it names the boxes in hand and leaves what they become to the owner"
    );
    assert_eq!(mt.clips.len(), 2, "and edits nothing itself");
}

// **What a join may be over is the material's question, and it moved.**
// Two boxes that read different runs of a source, two on two tracks, a hand
// holding one: the answers are
// `clausters_document::multitrack::picture::read_join`'s, which is the only
// place that knows what each box *reads* rather than what it is called. The
// tests that stood here asserted a second copy of them.

/// **A box is a window onto a source, and an edge stops where the source
/// does** -- unless the multitrack says the box wraps, where past the end is the
/// beginning again. The `loops` prop is that statement, a name set like
/// `hidden`, and what it decides is what a drag may do and what is drawn
/// under a box longer than its samples.
#[test]
fn a_box_that_loops_may_be_pulled_past_its_source_and_one_that_does_not_may_not() {
    let mt = from_props(&props(
        r#"{"tracks": ["one", "", 100, 1],
            "clips": ["a", "one", 0, 500, 0, "", 0, "b", "one", 500, 500, 0, "", 0],
            "loops": "a"}"#,
    ));
    assert!(mt.wraps("a"), "the multitrack said this one wraps");
    assert!(!mt.wraps("b"));
    assert!(mt.contents_of(0).looping);
    assert!(!mt.contents_of(1).looping);
    // Nobody loaded the samples here, so there is no length to stop at --
    // which is the silence an edge used to leave in every case.
    assert!(mt.contents_of(1).total.is_none());
}

/// **The header is a surface, and the track is what it addresses.** A click
/// on the space beside its three controls selects that track -- the second
/// coordinate a paste needs, since the position cursor only says *when* --
/// a double click there makes none, and Delete takes the selected one away
/// with everything on it.
#[test]
fn the_header_selects_a_track_and_delete_takes_it_away() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let len = 1000.0;
    let mut mt = multitrack();
    let inp = input(&m, rect, len);
    // The band beside the controls, on the second track's row: the top of it,
    // which is where the name is drawn and no control is.
    let at = mt.track_rects(rect, &Metrics::default());
    let beside = |i: usize| (f64::from(rect.x) + 4.0, f64::from(at[i].y) + 2.0);

    assert!(matches!(mt.press(beside(1), &inp), Claim::Take(_)));
    assert_eq!(
        mt.track,
        Some(1),
        "a click on the header points at the track"
    );
    // **and holds it**, alone; Ctrl adds another and lets go of it again,
    // and a plain press on a box lets go of the tracks
    let second = mt.tracks[1].name.clone();
    assert_eq!(mt.held_tracks, std::slice::from_ref(&second));
    let ctrl = Input {
        mods: Mods {
            ctrl: true,
            ..Mods::default()
        },
        ..inp
    };
    mt.press(beside(0), &ctrl);
    assert_eq!(
        mt.held_track_names(),
        [mt.tracks[0].name.clone(), second.clone()]
    );
    mt.press(beside(0), &ctrl);
    assert_eq!(mt.held_track_names(), std::slice::from_ref(&second));
    mt.tell_marks = true;
    assert!(
        mt.take_marks().contains(&vec![
            OscType::String("tracks_marked".into()),
            OscType::String(second)
        ]),
        "told to an owner that follows the hand"
    );
    // told by the press that changed them, ahead of what its release edits
    let Claim::Take(take) = mt.press(beside(0), &inp) else {
        panic!("the header takes it");
    };
    assert_eq!(
        take.events.into_messages()[0][0],
        OscType::String("tracks_marked".into())
    );
    mt.release(beside(0), true, &inp);
    mt.press(beside(1), &inp);
    mt.release(beside(1), true, &inp);
    mt.tell_marks = false;

    // **A drag from a header's free space carries its track** through the
    // stack, and the rows are told once, as the hand lets go.
    mt.release(beside(0), true, &inp);
    let first = mt.tracks[0].name.clone();
    mt.press(beside(0), &inp);
    assert!(
        mt.drag(beside(1), &inp).into_messages().is_empty(),
        "on the way"
    );
    assert_eq!(mt.tracks[1].name, first, "the row moved under the hand");
    let told = mt.release(beside(1), true, &inp).into_messages();
    let moved = |name: &str, before: &str, under: i32| {
        vec![vec![
            OscType::String("track_moved".into()),
            OscType::String(name.into()),
            OscType::String(before.into()),
            OscType::Int(under),
        ]]
    };
    assert_eq!(told, moved(&first, "", 0));
    // **let go under the last row**, it says so, though its row is the last
    // already and none moved
    mt.press(beside(1), &inp);
    let under = (beside(1).0, f64::from(rect.y + rect.h) + 400.0);
    mt.drag(under, &inp);
    let told = mt.release(under, true, &inp).into_messages();
    assert_eq!(told, moved(&first, "", 1));
    // and carried off and back, it was not moved
    mt.press(beside(1), &inp);
    mt.drag(beside(0), &inp);
    mt.drag(beside(1), &inp);
    assert!(
        mt.release(beside(1), true, &inp).into_messages().is_empty(),
        "back where it was"
    );
    mt.press(beside(1), &inp);
    mt.drag(beside(0), &inp);
    mt.release(beside(0), true, &inp);
    assert_eq!(mt.tracks[0].name, first, "and back");
    mt.press(beside(1), &inp);
    assert!(
        mt.release(beside(1), true, &inp).into_messages().is_empty(),
        "a click carries nothing"
    );

    // **A double click on a header makes no track**: tracks are made on the
    // empty band under the last header, never from a track's own row. It
    // holds the track, as a click does, and opens its name.
    let twice = Input {
        clicks: 2,
        ..input(&m, rect, len)
    };
    let Claim::Take(take) = mt.press(beside(0), &twice) else {
        panic!("the header takes it");
    };
    assert!(
        take.events
            .into_messages()
            .iter()
            .all(|msg| msg[0] != OscType::String("tracks".into())),
        "no rows reported"
    );
    mt.release(beside(0), true, &inp);
    assert_eq!(mt.tracks.len(), 2, "and nothing was added");
    assert_eq!(mt.track, Some(0), "the track pointed at is held");
    assert!(mt.in_place().is_some(), "its name is open");
    let _ = mt.in_place_given(true);

    // Delete with a track in hand is the track's, and the boxes on it go
    // with it -- one payload, because the rows report is the multitrack's tracks
    // and a track that is not in it is gone with its contents.
    mt.press(beside(0), &input(&m, rect, len));
    let mut clipboard = crate::host::clipboard::Clip::default();
    let events = mt
        .verb(
            Verb::Delete,
            &mut KeyInput {
                mods: Mods::default(),
                clipboard: &mut clipboard,
                cursor: None,
                range: None,
                now_ms: 0.0,
            },
        )
        .expect("a track in hand is what Delete acts on");
    let msgs = events.into_messages();
    assert_eq!(msgs[0][0], OscType::String("tracks".into()));
    assert_eq!(mt.tracks.len(), 1);
    assert!(
        !mt.clips.iter().any(|c| c.track == "noise"),
        "and the boxes on it went with it"
    );
}

/// A double click on bare stack enters nothing: there is no box there, and
/// the press goes back to the container the way a single one does.
#[test]
fn a_double_press_off_the_boxes_still_declines() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let len = 1000.0;
    let mut mt = multitrack();
    let bare = xy(&mt, &m, rect, 800.0, len, 0);
    let twice = Input {
        clicks: 2,
        ..input(&m, rect, len)
    };
    assert!(matches!(mt.press(bare, &twice), Claim::Decline));
}

/// A `/gui_set` of what a query reported is the identity, for the curves as
/// for the two lists that were here before them.
#[test]
fn the_curves_read_back_as_they_were_reported() {
    let mt = curved();
    let reported: Map<String, Value> = mt.info().into_iter().collect();
    let mut echo = Multitrack::default();
    assert!(echo.set("tracks", &reported["tracks"]));
    assert!(echo.set("clips", &reported["clips"]));
    assert!(echo.set("curves", &reported["curves"]));
    assert!(echo.set("layers", &reported["layers"]));
    assert!(echo.set("points", &reported["points"]));
    assert_eq!(echo.curves, mt.curves);
    assert_eq!(echo.layers, mt.layers);
    assert_eq!(echo.points_json(), mt.points_json());
}

/// A curve that survives a new list keeps its points: replacing the
/// declarations is not an edit of what they hold.
#[test]
fn a_curve_that_survives_a_redeclaration_keeps_its_points() {
    let mut mt = curved();
    let before = mt.points_of("gain");
    assert!(mt.set(
        "curves",
        &Value::from(r#"["gain", "noise", "Gain", 0, 1, 60, "pan", "tone", "", -1, 1, 30]"#)
    ));
    assert_eq!(mt.points_of("gain"), before);
    assert_eq!(mt.curves[0].height, 60.0, "and takes its new row height");
    assert!(mt.bodies.contains_key("pan"), "the new one is built empty");
}

/// The report is the same list a `/gui_set clips` would take, so applying
/// what came back is the identity -- which is what makes the payload a
/// *state* rather than a description of a gesture.
#[test]
fn what_comes_back_is_what_a_set_would_take() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let len = 1000.0;
    let mut mt = multitrack();
    let from = xy(&mt, &m, rect, 250.0, len, 0);
    let to = xy(&mt, &m, rect, 350.0, len, 0);
    mt.press(from, &input(&m, rect, len));
    mt.drag(to, &input(&m, rect, len));
    let reported = mt.release(to, true, &input(&m, rect, len));

    let mut echo = multitrack();
    let msgs = reported.into_messages();
    let args = msgs.first().expect("an edit");
    assert!(echo.set("clips", &model::clips_json(&mt.clips)));
    assert_eq!(echo.clips, mt.clips);
    assert_eq!(args.len(), 1 + 7 * 2, "the tag, then a septuple per clip");
}
/// **A marquee catches the clips it covered, of every track it crossed** -- a
/// selection the stack's sweep made is not one track's. It names no band:
/// a time range is over every lane, and is the ruler's to sweep.
#[test]
fn a_sweep_catches_what_it_covered_across_the_stack() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let len = 1000.0;
    let mut mt = multitrack();

    let from = xy(&mt, &m, rect, 100.0, len, 0);
    let to = xy(&mt, &m, rect, 900.0, len, 1);
    let swept = mt.select_in(from, to, &input(&m, rect, len));
    assert_eq!(mt.selected.len(), 2, "one from each track");
    assert!(swept.changed);
    assert_eq!(swept.band, None, "no rows: a range is over every lane");

    // A sweep over one track's time only catches that track's.
    let a = xy(&mt, &m, rect, 100.0, len, 0);
    let b = xy(&mt, &m, rect, 400.0, len, 0);
    mt.select_in(a, b, &input(&m, rect, len));
    assert_eq!(mt.selected, vec![0]);
}

/// **A click off the tracks selects nothing**: below the last one, or in the
/// gap between two, a click is a rectangle of no size that covers no box --
/// it is not a click on the nearest track's box under the same x. A sweep
/// that starts there still takes what it crosses.
#[test]
fn a_click_off_the_tracks_selects_nothing() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    let len = 1000.0;
    let mut mt = multitrack();
    let at = mt.track_rects(rect, &m);
    let x = xy(&mt, &m, rect, 750.0, len, 1).0;

    let below = (x, f64::from(at[1].y + at[1].h) + 50.0);
    assert!(
        below.1 < f64::from(rect.h),
        "inside the view, under the stack"
    );
    mt.select_in(below, below, &input(&m, rect, len));
    assert!(mt.selected.is_empty(), "the last track's box is not taken");

    let gap = f64::from(at[0].y + at[0].h + (at[1].y - at[0].y - at[0].h) / 2.0);
    assert!(at[1].y > at[0].y + at[0].h, "the tracks have a gap");
    let x = xy(&mt, &m, rect, 250.0, len, 0).0;
    mt.select_in((x, gap), (x, gap), &input(&m, rect, len));
    assert!(mt.selected.is_empty(), "the track above's box is not taken");

    // a sweep from below the stack up into the last track takes its box
    let into = xy(&mt, &m, rect, 800.0, len, 1);
    mt.select_in(below, into, &input(&m, rect, len));
    assert_eq!(mt.selected, vec![1]);
}

/// **A click selects the box it landed on, alone.** A press is not yet a
/// gesture -- the same movement is a click or a drag depending on what
/// happens next -- so it is decided on release: a press that moved nothing
/// meant *this one*, and a hand that can point at a box is a hand that can
/// then place the cursor and split it.
#[test]
fn a_click_on_a_box_selects_that_one_and_nothing_leaves() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let len = 1000.0;
    let mut mt = multitrack();
    mt.selected = vec![0, 1];

    // Press and release on the same pixel: the block is let go of and the
    // box under the hand is what is held.
    let on_a = xy(&mt, &m, rect, 250.0, len, 0);
    mt.press(on_a, &input(&m, rect, len));
    let events = mt.release(on_a, true, &input(&m, rect, len));
    assert_eq!(mt.selected, vec![0], "the one it landed on, alone");
    assert!(
        events.into_messages().is_empty(),
        "a selection is the hand's, not the document's"
    );
    assert_eq!(mt.clips[0].place.offset, 0.0, "and nothing moved");

    // A press that *did* move is a drag, and a drag reports the multitrack.
    let over = xy(&mt, &m, rect, 350.0, len, 0);
    mt.press(on_a, &input(&m, rect, len));
    mt.drag(over, &input(&m, rect, len));
    let events = mt.release(over, true, &input(&m, rect, len));
    assert!(!events.into_messages().is_empty(), "a move is an edit");
}

/// **A box taken lets go of the track in hand**, so a Delete after it is the
/// box's and not the track's: by a click, a click adding to the hold, or a
/// sweep.
#[test]
fn a_box_taken_lets_go_of_the_track_in_hand() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let len = 1000.0;
    let mut takes: Vec<(&str, Multitrack)> = Vec::new();
    for how in ["a click", "a click adding", "a sweep"] {
        let mut mt = multitrack();
        mt.track = Some(0);
        mt.held_tracks = vec![mt.tracks[0].name.clone()];
        let at = xy(&mt, &m, rect, 250.0, len, 0);
        let mut held = input(&m, rect, len);
        match how {
            "a sweep" => {
                mt.select_in((at.0 - 5.0, at.1 - 2.0), (at.0 + 5.0, at.1 + 2.0), &held);
            }
            "a click adding" => {
                held.mods.ctrl = true;
                mt.press(at, &held);
                mt.release(at, true, &held);
            }
            _ => {
                mt.press(at, &held);
                mt.release(at, true, &held);
            }
        }
        takes.push((how, mt));
    }
    for (how, mt) in &takes {
        assert_eq!(mt.selected, vec![0], "{how}");
        assert_eq!(mt.track, None, "{how}");
        assert!(mt.held_tracks.is_empty(), "{how}");
    }
}

/// **A block travels rigidly, and grabbing an unselected clip lets go of
/// it** -- the hand that reached past its selection meant the box it reached
/// for.
#[test]
fn a_block_moves_as_one_and_an_unselected_grab_moves_alone() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let len = 1000.0;
    let mut mt = multitrack();
    mt.selected = vec![0, 1];

    let from = xy(&mt, &m, rect, 250.0, len, 0);
    let to = xy(&mt, &m, rect, 350.0, len, 0);
    mt.press(from, &input(&m, rect, len));
    mt.drag(to, &input(&m, rect, len));
    mt.release(to, true, &input(&m, rect, len));
    assert_eq!(mt.clips[0].place.offset, 100.0);
    assert_eq!(mt.clips[1].place.offset, 600.0, "the other one came too");

    // Now grab the one that is *not* selected.
    let mut mt = multitrack();
    mt.selected = vec![1];
    let on_a = xy(&mt, &m, rect, 250.0, len, 0);
    let over = xy(&mt, &m, rect, 350.0, len, 0);
    mt.press(on_a, &input(&m, rect, len));
    mt.drag(over, &input(&m, rect, len));
    mt.release(over, true, &input(&m, rect, len));
    assert_eq!(mt.clips[0].place.offset, 100.0);
    assert_eq!(mt.clips[1].place.offset, 500.0, "it stayed where it was");
    assert_eq!(mt.selected, [0], "the box grabbed is the one held");
}

/// **A control on a header reports its own value** and neither the tracks nor
/// the clips, which it changes nothing of.
#[test]
fn a_header_s_mute_reports_itself_and_neither_list() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let mut mt = multitrack();
    let rows = mt.track_rects(rect, &Metrics::default());
    let band = crate::host::timeline::gutter_band(rows[0], 100.0);
    let parts = track::header_parts(band, &mt.header(&mt.tracks[0], 100.0), &m);
    let mute = parts.mute.expect("the track offers a mute");
    let on = (
        f64::from(mute.x + mute.w / 2.0),
        f64::from(mute.y + mute.h / 2.0),
    );
    let Claim::Take(mut take) = mt.press(on, &input(&m, rect, 1000.0)) else {
        panic!("the header takes the press")
    };
    let wrote = take.events.take_wrote().expect("the mute");
    assert_eq!(
        (wrote.part, wrote.value),
        (part("noise", "mute"), 1.0.into())
    );
    assert!(take.events.into_messages().is_empty(), "and no list");
    assert!(mt.tracks[0].is_on("mute"), "and it flipped");
}

/// `q` asks the owner to quantize what the hand holds, moving nothing
/// here, since how a box lands on the grid is the regions' rule; Delete
/// removes it, reporting the clips as they now stand.
#[test]
fn the_key_verbs_act_on_the_held_set_and_report_the_multitrack() {
    let mut mt = multitrack();
    mt.snap = 400.0;
    mt.selected = vec![0, 1];
    let mut clipboard = crate::host::clipboard::Clip::default();
    fn ki(clip: &mut crate::host::clipboard::Clip) -> KeyInput<'_> {
        KeyInput {
            mods: Mods::default(),
            clipboard: clip,
            cursor: None,
            range: None,
            now_ms: 0.0,
        }
    }

    let before = mt.clips[1].place.offset;
    let quantized = mt
        .verb(Verb::Quantize, &mut ki(&mut clipboard))
        .expect("asked of the owner");
    assert_eq!(
        quantized.into_messages(),
        vec![vec![OscType::String("quantize".into())]]
    );
    assert_eq!(mt.clips[1].place.offset, before, "nothing moved here");

    let removed = mt
        .verb(Verb::Delete, &mut ki(&mut clipboard))
        .expect("asked of the owner");
    assert_eq!(
        removed.into_messages()[0][0],
        OscType::String("delete".into())
    );
    assert!(!mt.clips.is_empty(), "the owner takes them out");
    assert!(mt.selected.is_empty());

    // With nothing held, the keys are not this widget's.
    assert!(mt.verb(Verb::Quantize, &mut ki(&mut clipboard)).is_none());
}
/// **`e` cuts at the window's cursor and `j` asks for the two back.** The
/// window over the contents moves with the cut, so the second half reads on
/// from where the first stopped -- which is what makes the pair joinable,
/// and a fact about the *material*, so what they become is the document's
/// and this only names them.
#[test]
fn a_clip_splits_at_the_cursor_and_joins_back() {
    let mut mt = multitrack();
    let mut clipboard = crate::host::clipboard::Clip::default();
    fn ki(clip: &mut crate::host::clipboard::Clip, cursor: Option<f64>) -> KeyInput<'_> {
        KeyInput {
            mods: Mods::default(),
            clipboard: clip,
            cursor,
            range: None,
            now_ms: 0.0,
        }
    }
    mt.selected = vec![0];

    let cut = mt
        .verb(Verb::Split, &mut ki(&mut clipboard, Some(200.0)))
        .expect("it cut");
    assert_eq!(cut.into_messages()[0][0], OscType::String("clips".into()));
    assert_eq!(mt.clips.len(), 3);
    assert_eq!(mt.clips[0].place.dur, 200.0);
    let tail = mt.clips.last().expect("the second half");
    assert_eq!((tail.place.offset, tail.place.dur), (200.0, 300.0));
    assert_eq!(
        tail.place.start, 200.0,
        "it reads on rather than restarting"
    );
    assert_eq!(
        tail.name, "a 2",
        "a name the client never said, minted here"
    );
    assert_eq!(tail.track, "noise", "and it stayed on its track");

    // Both halves are in the hand, so `j` names both -- the one the client
    // said and the one this minted.
    assert_eq!(
        joined(mt.verb(Verb::Join, &mut ki(&mut clipboard, None))),
        vec!["a".to_string(), "a 2".to_string()]
    );
    assert_eq!(mt.clips.len(), 3, "and the picture waits for the answer");
}

/// **A split and a paste land where the cursor is seen**, between two lines of
/// the grid too: the snap is a drag's.
#[test]
fn a_split_and_a_paste_read_the_cursor_as_it_stands() {
    let mut mt = multitrack();
    assert!(mt.set("snap", &Value::from(100.0)));
    let mut clipboard = regions_block(&[0], 0);
    let mut at = |mt: &mut Multitrack, verb: Verb| {
        let mut input = KeyInput {
            mods: Mods::default(),
            clipboard: &mut clipboard,
            cursor: Some(130.0),
            range: None,
            now_ms: 0.0,
        };
        mt.verb(verb, &mut input).expect("reported").into_messages()
    };
    mt.selected = vec![0];
    at(&mut mt, Verb::Split);
    assert_eq!(mt.clips[0].place.dur, 130.0);
    assert_eq!(at(&mut mt, Verb::Paste)[0][1], OscType::Double(130.0));
}

/// **A correction does not empty the hand.** The client answers a name the
/// host minted with the whole picture, so a `clips` payload arrives right
/// after a split -- between the cut and the `j` that would put it back.
/// Clearing the selection there let the two halves go, and a join had
/// nothing to join.
#[test]
fn a_clips_correction_leaves_the_selection_where_it_was() {
    let mut mt = multitrack();
    mt.selected = vec![0, 1];
    assert!(mt.set(
        "clips",
        &Value::from(r#"["b", "tone", 500, 500, 0, "", 0, "a", "noise", 0, 500, 0, "", 0]"#)
    ));
    assert_eq!(
        mt.selected
            .iter()
            .map(|i| mt.clips[*i].name.as_str())
            .collect::<Vec<_>>(),
        vec!["a", "b"],
        "the same boxes, wherever the new list put them"
    );

    // And a box the picture no longer has is simply not held any more.
    assert!(mt.set("clips", &Value::from(r#"["a", "noise", 0, 500, 0, "", 0]"#)));
    assert_eq!(mt.selected, vec![0]);
}

/// **A split, the correction it draws, and then the join** *(found
/// 2026-09-12 by the user: "j para join no hace nada")*.
///
/// The whole round trip, which the two halves of it passed separately and
/// failed together. The host mints the tail's word (`a 2`) and the document
/// mints its id, so the correction that comes back calls the same box
/// something else -- and a hand re-found by **name** alone let exactly that
/// box go. One box held is nothing to join, and a join that joins nothing
/// said nothing, so the key looked dead.
#[test]
fn a_split_survives_the_correction_that_renames_its_half_and_joins() {
    let mut mt = multitrack();
    let mut clipboard = crate::host::clipboard::Clip::default();
    mt.selected = vec![0];
    mt.verb(
        Verb::Split,
        &mut KeyInput {
            mods: Mods::default(),
            clipboard: &mut clipboard,
            cursor: Some(200.0),
            range: None,
            now_ms: 0.0,
        },
    )
    .expect("it cut");
    assert_eq!(mt.selected.len(), 2, "both halves stay in the hand");

    // The client applied the split, the multitrack minted an id for the half,
    // and the whole picture comes back with that id in place of `a 2`.
    assert!(mt.set(
        "clips",
        &Value::from(
            r#"["a", "noise", 0, 200, 0, "", 0, "20", "noise", 200, 300, 200, "", 0,
                "b", "tone", 500, 500, 0, "", 0]"#
        )
    ));
    assert_eq!(mt.selected.len(), 2, "and the hand still holds both");
    assert!(
        mt.selected.iter().any(|i| mt.clips[*i].name == "20"),
        "the half is held under the name the multitrack kept"
    );

    // So `j` names both -- the head under the name it kept and the half
    // under the one the multitrack gave it, which is the whole point: a hand
    // re-found by name alone would have asked for a join of one box.
    let mut named = joined(mt.verb(
        Verb::Join,
        &mut KeyInput {
            mods: Mods::default(),
            clipboard: &mut clipboard,
            cursor: None,
            range: None,
            now_ms: 0.0,
        },
    ));
    named.sort();
    assert_eq!(named, vec!["20".to_string(), "a".to_string()]);
}

/// **A verb that acts on nothing says why** *(found 2026-09-12 by the user,
/// the second report of the same silence: "toco ctrl-j pero no hace nada.
/// Siguen separados")*.
///
/// A verb that finds nothing to do used to return `false`, and `false`
/// reaches nobody: the key looked dead, which is how a correct refusal
/// teaches "it sometimes does not work". `e` is the one whose answer is
/// the *picture's* and so is decided here; `j`'s is the material's, and it
/// refuses through the document with the same word
/// (`clausters_document::multitrack::picture::read_join`), as `q`'s does
/// through the regions' quantize.
#[test]
fn a_verb_that_acts_on_nothing_says_why_rather_than_nothing() {
    let mut clipboard = crate::host::clipboard::Clip::default();
    let mut press = |mt: &mut Multitrack, verb: Verb| {
        refusal(mt.verb(
            verb,
            &mut KeyInput {
                mods: Mods::default(),
                clipboard: &mut clipboard,
                cursor: Some(200.0),
                range: None,
                now_ms: 0.0,
            },
        ))
    };

    let mut mt = multitrack();
    mt.selected = vec![0];
    assert_eq!(
        press(&mut mt, Verb::Split),
        None,
        "the cursor is inside the held box, so this one cuts"
    );
    assert_eq!(
        press(&mut mt, Verb::Split),
        Some("the cursor is not inside a held box".to_string()),
        "and cutting at the seam again has nothing to cut"
    );
}

/// **A cut half is a clip like any other, and it changes tracks.** The old
/// projection stopped emitting track changes once a split had happened,
/// because the half was a box the view had minted and the gesture state
/// still named the track the press had captured. Here the halves are clips
/// on the stack the drag reads, so the second one drags across like the
/// first.
#[test]
fn a_half_left_by_a_split_still_changes_tracks() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let len = 1000.0;
    let mut mt = multitrack();
    let mut clipboard = crate::host::clipboard::Clip::default();
    mt.selected = vec![0];
    mt.verb(
        Verb::Split,
        &mut KeyInput {
            mods: Mods::default(),
            clipboard: &mut clipboard,
            cursor: Some(200.0),
            range: None,
            now_ms: 0.0,
        },
    )
    .expect("it cut");

    let from = xy(&mt, &m, rect, 350.0, len, 0);
    let to = xy(&mt, &m, rect, 350.0, len, 1);
    mt.press(from, &input(&m, rect, len));
    mt.drag(to, &input(&m, rect, len));
    mt.release(to, true, &input(&m, rect, len));

    let half = mt
        .clips
        .iter()
        .find(|c| c.name == "a 2")
        .expect("the second half");
    assert_eq!(half.track, "tone", "the half went to the track under it");
    assert_eq!(half.place.offset, 200.0, "and it did not move in time");
}

/// The boxes a `join` report names, in the order it names them.
fn joined(events: Option<Events>) -> Vec<String> {
    events
        .map(Events::into_messages)
        .and_then(|m| m.into_iter().next())
        .filter(|msg| msg.first() == Some(&OscType::String("join".into())))
        .map(|msg| {
            msg.into_iter()
                .skip(1)
                .filter_map(|arg| match arg {
                    OscType::String(s) => Some(s),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The reason a verb gave for refusing, or `None` when it did the thing.
/// A refusal is an ordinary event -- `"refused" <verb> <why>` -- so this is
/// how a test reads what the status bar will draw.
fn refusal(events: Option<Events>) -> Option<String> {
    let msg = events?.into_messages().into_iter().next()?;
    (msg.first() == Some(&OscType::String("refused".into()))).then(|| match msg.get(2) {
        Some(OscType::String(s)) => s.clone(),
        _ => String::new(),
    })
}

/// **A drag over the gap between two tracks must not jump.** The pointer
/// crosses pixels no track is drawn on, and a hit test that answers
/// "nowhere" there makes the block snap back to the row the press found --
/// for those frames only, so it flickers, and it jumps two rows at once
/// when the gap is not the one it started beside. That is the glitch the
/// window's own edges had, twice.
///
/// The rule is `graphics::multitrack::bands`', and it is `gestures/nav.rs`'
/// for the widget-tree stack: **a gap belongs to the track above it**, so a
/// pointer between two tracks is on one rather than on nothing.
#[test]
fn a_drag_through_the_gap_between_lanes_does_not_jump() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 420.0);
    let len = 1000.0;
    let mut mt = from_props(&props(
        r#"{"tracks": ["one", "", 100, 1, "two", "", 100, 1, "three", "", 100, 1],
            "clips": ["a", "one", 0, 500, 0, "", 0]}"#,
    ));
    mt.gap = 8.0;

    let at = mt.track_rects(rect, &Metrics::default());
    let from = xy(&mt, &m, rect, 250.0, len, 0);
    mt.press(from, &input(&m, rect, len));

    // The gap between the **second** and the third track: two rows from
    // where the press was, so answering "nowhere" reads as the origin and
    // jumps two rows rather than none.
    let in_gap = f64::from(at[1].y + at[1].h + mt.gap / 2.0);
    mt.drag((from.0, in_gap), &input(&m, rect, len));
    assert_eq!(mt.clips[0].track, "two", "the gap is the track above's");

    // On into the third, and back through the gap: one step each way, and
    // never a return to where the press was.
    mt.drag(xy(&mt, &m, rect, 250.0, len, 2), &input(&m, rect, len));
    assert_eq!(mt.clips[0].track, "three");
    mt.drag((from.0, in_gap), &input(&m, rect, len));
    assert_eq!(mt.clips[0].track, "two", "and not back to \"one\"");
}

/// **Held past the end of the stack, a block stops rather than folding.**
/// The continuous index is clamped, so a hand dragged off the bottom leaves
/// the clip on the last track instead of oscillating back to the first.
#[test]
fn a_drag_past_the_last_lane_stops_at_it() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 320.0);
    let len = 1000.0;
    let mut mt = multitrack();
    let from = xy(&mt, &m, rect, 250.0, len, 0);

    mt.press(from, &input(&m, rect, len));
    mt.drag((from.0, 10_000.0), &input(&m, rect, len));
    assert_eq!(mt.clips[0].track, "tone", "the last one, not the first");
    mt.drag((from.0, -10_000.0), &input(&m, rect, len));
    assert_eq!(
        mt.clips[0].track, "noise",
        "and the first going the other way"
    );
}

/// **A drag must never read an axis it is moving.** A widget on no
/// navigation group rules itself by its own extent, and a drag *changes*
/// the extent -- so re-deriving the axis per frame stretches the
/// pixel-to-time map under the hand, the next step reads further out, and
/// the box accelerates away from the pointer.
///
/// Measured before the fix: 40, 80, 400, 1600, **8675** for equal steps.
/// It is the same miscalculation the window's own edges had.
#[test]
fn a_drag_off_a_group_reads_the_axis_the_press_found() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let len = 1000.0;
    let mut mt = multitrack();
    let mut bare = input(&m, rect, len);
    bare.time = None;

    let from = xy(&mt, &m, rect, 250.0, len, 0);
    mt.press(from, &bare);
    let mut seen = Vec::new();
    for step in [1.0, 2.0, 10.0, 40.0, 100.0] {
        mt.drag((from.0 + step * 20.0, from.1), &bare);
        seen.push((step, mt.clips[0].place.offset));
    }
    // Equal ratios of travel give equal ratios of offset: the map held
    // still even as the multitrack grew under it.
    let (first_step, first) = seen[0];
    for (step, offset) in &seen {
        let want = first * step / first_step;
        assert!(
            (offset - want).abs() < 1.0,
            "step {step}: {offset} against {want} -- the axis moved"
        );
    }
    assert!(
        model::extent(&mt.clips) > len,
        "and the multitrack did grow"
    );
}
/// **An edge is taken on the strip the graphics name for it**, at each end
/// of the box.
#[test]
fn an_edge_is_grabbed_on_its_strip() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let len = 1000.0;
    let mt = multitrack();

    let body = track::track_body(
        mt.track_rects(rect, &Metrics::default())[0],
        false,
        100.0,
        &m,
    );
    let nav = View { start: 0.0, len };
    let (x0, x1) = stack::clip_x(&mt.clips[0], body, &nav, MIN_CLIP_W).expect("on screen");
    let cr = track::clip_rect(body, x0, x1);
    let local = track::clip_local_view(
        body,
        &nav,
        mt.clips[0].place.offset,
        mt.clips[0].place.dur,
        cr,
    );
    let ends = track::clip_ends_on_screen(&local, mt.clips[0].place.dur);
    let (left, right) = track::clip_grips(cr, ends, &m);
    let left = left.expect("its start is on screen");
    let right = right.expect("and so is its end");

    let mid_y = f64::from(cr.y + cr.h / 2.0);
    let on = |r: Rect| (f64::from(r.x + r.w / 2.0), mid_y);
    assert_eq!(
        mt.clip_at(&input(&m, rect, len), on(left)),
        Some((0, Part::Start))
    );
    assert_eq!(
        mt.clip_at(&input(&m, rect, len), on(right)),
        Some((0, Part::End))
    );
    // And the middle is the body, which is what moves it.
    let middle = (f64::from(cr.x + cr.w / 2.0), mid_y);
    assert_eq!(
        mt.clip_at(&input(&m, rect, len), middle),
        Some((0, Part::Body))
    );
}
/// **A box has a middle at every width a hand can aim at**: from one grip's
/// width up, its middle is the body and its ends the edges, each no more than
/// a third of it; narrower it is its end, which makes it longer.
#[test]
fn a_narrow_box_keeps_a_middle_between_its_edges() {
    let m = Metrics::default();
    let part = |w: f32, at: f32| {
        let cr = Rect::new(100.0, 0.0, w, 60.0);
        track::clip_grip_at(cr, (true, true), &m, cr.x + at).map(|(_, side)| side)
    };
    let grip = m.grip_w as i32;
    for w in grip..=4 * grip {
        let w = w as f32;
        assert_eq!(part(w, w / 2.0), None, "the middle of {w}");
        assert_eq!(part(w, 1.0), Some(track::ClipSide::Start), "{w}");
        assert_eq!(part(w, w - 1.0), Some(track::ClipSide::End), "{w}");
    }
    assert_eq!(part(8.0, 4.0), Some(track::ClipSide::End));
    // with its start off screen, what is left of it is the body
    let cr = Rect::new(0.0, 0.0, 24.0, 60.0);
    assert!(track::clip_grip_at(cr, (false, true), &m, 1.0).is_none());
}
/// **A take is asked for once, and again when it is forgotten.** A front
/// asks on every repaint; asking for every take each time re-mapped and
/// re-summarized all of them per frame (found 2026-09-13, reading the walk).
/// A box over a new buffer is asked for on the next repaint, and a take whose
/// samples were just made is asked for again after the host forgets it.
#[test]
fn a_take_is_asked_for_once_and_again_when_forgotten() {
    let mut mt = multitrack();
    assert_eq!(mt.ask_takes(true), vec![0], "a window being built asks all");
    assert!(
        mt.ask_takes(false).is_empty(),
        "a repaint asks nothing more"
    );
    assert_eq!(mt.ask_takes(true), vec![0], "a rebuild still asks all");

    // A join names a new buffer: the next repaint asks for it and no other.
    let joined = from_props(&props(
        r#"{"tracks": ["noise", "", 100, 1],
            "clips": ["a", "noise", 0, 500, 0, "", 0, "j", "noise", 500, 500, 0, "", 3]}"#,
    ));
    mt.clips = joined.clips;
    assert_eq!(mt.ask_takes(false), vec![3]);
    assert!(mt.ask_takes(false).is_empty());

    // A write announced to it: forgotten, it is asked for once more.
    assert!(mt.forget_take(3), "it had been asked for");
    assert!(!mt.forget_take(7), "a take it never asked for is not its");
    assert_eq!(mt.ask_takes(false), vec![3]);
    assert!(mt.ask_takes(false).is_empty());
}

/// **A window composed again keeps what its boxes drew.** An owner that
/// composes its window again (a panel's row, an effect bypassed) builds the
/// element anew, and its takes were drawn empty until each was read again
/// (found 2026-12-10: the boxes blinked on every bypass). The new element
/// carries each take as it was drawn and asks for none of them again.
#[test]
fn a_window_composed_again_keeps_what_its_boxes_drew() {
    let mut was = multitrack();
    assert_eq!(was.ask_takes(true), vec![0]);
    was.bulk_of(
        0,
        Loaded::Raw {
            samples: vec![0.25; 4096],
            channels: 1,
        },
    );
    assert!(was.takes.contains_key(&0), "drawn");

    let mut now = multitrack();
    assert!(now.takes.is_empty(), "built anew, it holds nothing");
    assert!(now.carry_resolved(&was), "the take is carried");
    assert!(now.takes.contains_key(&0));
    assert!(
        now.views.contains_key("a") && now.views.contains_key("b"),
        "and every box views it"
    );
    assert!(
        now.ask_takes(false).is_empty(),
        "nothing is read again: {:?}",
        now.ask_takes(true)
    );

    // a window whose boxes name another buffer carries nothing of it
    let mut other = from_props(&props(
        r#"{"tracks": ["noise", "", 100, 1],
            "clips": ["a", "noise", 0, 500, 0, "", 5]}"#,
    ));
    assert!(!other.carry_resolved(&was));
    assert_eq!(other.ask_takes(false), vec![5]);
}

/// **Buffer 0 is a buffer.** It is the first one an allocator hands out, so
/// a zero sentinel would make the first take a script loads the one take it
/// cannot draw -- which is exactly how this was found, by eye, on the first
/// clip of a multitrack.
#[test]
fn a_clip_over_buffer_zero_has_a_source() {
    let mt = from_props(&props(
        r#"{"tracks": ["one", "", 100, 1],
            "clips": ["a", "one", 0, 10, 0, "", 0,
                      "b", "one", 20, 10, 0, "", -1]}"#,
    ));
    assert_eq!(mt.clips[0].source, 0, "a window onto buffer 0");
    assert_eq!(mt.clips[1].source, model::NO_SOURCE, "and one onto nothing");
    assert_eq!(mt.needs().takes, vec![0], "so exactly one take is fetched");

    // A clip written with no source at all is a window onto nothing, not
    // onto buffer 0.
    let bare = from_props(&props(
        r#"{"tracks": ["one", "", 100, 1], "clips": ["a", "one", 0, 10, 0, ""]}"#,
    ));
    assert!(bare.clips.is_empty(), "six fields is a partial septuple");
}
/// **A track's header is a gutter the group reserves.** It is asked of the
/// element and stamped by the layout as the widest wish on the axis, so a
/// ruler stacked with these tracks starts its ticks over the same sample.
/// Answering zero is a stack with no names and no controls on it.
#[test]
fn the_lanes_ask_for_the_band_their_headers_need() {
    let m = Metrics::default();
    let mt = multitrack();
    assert!(
        mt.gutter(&m) >= m.header_w,
        "a header carrying a name, two toggles and a fader is at least the role"
    );
}

/// **A swept line is a picture driven by the clock**, so the window has to
/// be told: an anchored playhead moves with no message, and nothing else in
/// a multitrack would ask for the frame it moves on.
#[test]
fn an_anchored_playhead_asks_the_window_for_frames() {
    let mut mt = multitrack();
    assert!(!mt.needs().clock, "a stopped transport drives nothing");
    mt.set("playhead_at", &Value::from(0.0));
    assert!(mt.needs().clock, "and an anchored one drives the window");
}
/// **A held edge is the drag's, not the pointer's**: the edge moves under
/// the hand, and the pointer keeps the shape of what the drag does.
#[test]
fn the_edge_a_drag_is_holding_does_not_depend_on_the_pointer() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let len = 1000.0;
    let mut mt = multitrack();

    let body = track::track_body(
        mt.track_rects(rect, &Metrics::default())[0],
        false,
        100.0,
        &m,
    );
    let nav = View { start: 0.0, len };
    let (x0, x1) = stack::clip_x(&mt.clips[0], body, &nav, MIN_CLIP_W).expect("on screen");
    let cr = track::clip_rect(body, x0, x1);
    let (_, right) = {
        let local = track::clip_local_view(
            body,
            &nav,
            mt.clips[0].place.offset,
            mt.clips[0].place.dur,
            cr,
        );
        let ends = track::clip_ends_on_screen(&local, mt.clips[0].place.dur);
        track::clip_grips(cr, ends, &m)
    };
    let right = right.expect("its end is on screen");
    let on_grip = (
        f64::from(right.x + right.w / 2.0),
        f64::from(cr.y + cr.h / 2.0),
    );

    mt.press(on_grip, &input(&m, rect, len));
    assert!(matches!(mt.grab.map(|g| g.part), Some(Part::End)));
    // Pull it well left: the edge is now nowhere near where the press was,
    // and the drag still knows which side it took.
    mt.drag((on_grip.0 - 60.0, on_grip.1), &input(&m, rect, len));
    assert!(mt.clips[0].place.dur < 500.0);
    assert!(
        matches!(mt.grab.map(|g| g.part), Some(Part::End)),
        "the side is the drag's, not the pointer's"
    );
    assert_eq!(
        mt.held_pointer(&input(&m, rect, len)),
        Some(Pointer::EwResize)
    );
}

/// **A join is a list of the parts it is made of**, asked for, drawn and
/// bounded as a take drawn from its file is: its box names no buffer to
/// fetch, and an edge stops where the list does, known the moment the list
/// is named and before any of its summary has arrived.
#[test]
fn a_join_is_a_list_and_its_box_stops_where_the_list_does() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let len = 1000.0;
    // Two 300-frame parts of one file, the second half first.
    let mut mt = from_props(&props(
        r#"{"tracks": ["one", "", 100, 1],
            "clips": ["a", "one", 0, 400, 0, "", 5],
            "lists": {"5": {"channels": 1, "sample_rate": 48000.0, "parts": [
                {"path": "/take.wav", "start": 300, "frames": 300,
                 "source_channels": 1, "source_frames": 600, "source_rate": 48000.0},
                {"path": "/take.wav", "start": 0, "frames": 300,
                 "source_channels": 1, "source_frames": 600, "source_rate": 48000.0}]}}}"#,
    ));
    assert!(
        mt.needs().takes.is_empty(),
        "a join asks for its list once the host names it, never for a buffer"
    );
    assert_eq!(mt.contents_of(0).total, Some(600.0));

    let edge = xy(&mt, &m, rect, 400.0, len, 0);
    let far = xy(&mt, &m, rect, 900.0, len, 0);
    assert!(matches!(
        mt.press(edge, &input(&m, rect, len)),
        Claim::Take(_)
    ));
    mt.drag(far, &input(&m, rect, len));
    mt.release(far, true, &input(&m, rect, len));
    assert_eq!(
        mt.clips[0].place.dur, 600.0,
        "the edge stops where the list ends"
    );
}

/// **A box of samples is the audio editor's view of its take, placed**: a
/// view per box, made from the take's body and filled under a slot key of
/// its own, drawn in the box over the box's window onto the take -- and
/// what a read past the summary brings lands on that box's view and no
/// other, since two boxes over one take show two spans of it.
/// **A group's row draws the sum of what reaches it, greyed, and nothing
/// else**: one slot on the group's row, a row per channel and its traces
/// greyed, summing the box of its track on its fader; a box held is not
/// drawn again over it, a drag of it redraws its span on the row, and a
/// folder's row draws no samples.
#[test]
fn a_group_s_row_draws_the_sum_of_what_it_holds_greyed() {
    use crate::host::widget::element::{Loaded, SlotFrame};
    let group = |sums: u8| {
        from_props(&props(&format!(
            r#"{{"tracks": ["g", "", 100, 1,
                           "one", "", 100, 1],
                "clips": ["a", "one", 0, 400, 100, "", 1],
                "folders": ["one", "g"],
                "folder_sums": ["g", {sums}],
                "folded": "",
                "lists": {{"1": {{"channels": 2, "sample_rate": 48000.0, "parts": [
                    {{"path": "/take.wav", "start": 0, "frames": 1000,
                     "source_channels": 2, "source_frames": 1000,
                     "source_rate": 48000.0}}]}}}}}}"#
        )))
    };
    let world = crate::host::world::World::default();
    let metrics = Metrics::default();
    let ctx = Ctx {
        world: &world,
        metrics: &metrics,
        rect: Rect::new(0.0, 0.0, 1000.0, 300.0),
        indent: 0.0,
        scale: 1.0,
        time: Some(TimeSpace::of(
            View {
                start: 0.0,
                len: 1000.0,
            },
            1000.0,
        )),
        clip: None,
        focused: false,
        hovered: false,
        clock: 0.0,
        text_fit: 1.0,
        covered: 0.0,
        header: None,
    };
    let frames = |mt: &mut Multitrack| {
        for body in mt.secondary_samples() {
            assert!(body.name_list(-7));
        }
        let samples: Vec<f32> = (0..2000).map(|i| (i as f32 / 100.0).sin()).collect();
        mt.bulk_of(
            -7,
            Loaded::Peaks(std::sync::Arc::new(
                crate::waveform::WaveformData::with_multi_pyramid(
                    clausters_core::analysis::peaks::MultiPyramid::build_interleaved(
                        &samples, 2, 64,
                    ),
                ),
            )),
        );
        mt.slots(&ctx)
            .into_iter()
            .filter_map(|(_, f)| match f {
                SlotFrame::Signal {
                    body,
                    overlay,
                    greyed,
                    sum,
                    ..
                } => Some((body.y, overlay, greyed, sum)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let mut mt = group(1);
    let row0 = mt.track_rects(ctx.rect, &metrics)[0];
    let drawn = frames(&mut mt);
    let on_group: Vec<_> = drawn
        .iter()
        .filter(|(y, ..)| *y >= row0.y && *y < row0.y + row0.h)
        .collect();
    assert_eq!(on_group.len(), 1, "one sum on the group's row");
    assert!(!on_group[0].1 && on_group[0].2, "a row per channel, greyed");
    let sum = on_group[0].3.as_ref().expect("the row sums");
    assert_eq!(sum.parts.len(), 1, "the box of the track it holds");
    assert_eq!((sum.parts[0].from, sum.parts[0].to), (0.0, 400.0));
    assert_eq!(sum.parts[0].origin, 100.0, "read from the box's start");
    assert_eq!(sum.channels(), 2, "as many rows as the take has channels");
    assert_eq!(
        drawn.iter().filter(|(_, _, greyed, _)| !greyed).count(),
        1,
        "the box on its own track draws as it always does"
    );
    mt.selected = vec![0];
    let held = frames(&mut mt);
    let on_group: Vec<_> = held
        .iter()
        .filter(|(y, ..)| *y >= row0.y && *y < row0.y + row0.h)
        .collect();
    assert_eq!(on_group.len(), 1, "a held box is not drawn over the sum");
    assert!(on_group[0].3.is_some(), "the one picture is the sum");
    let spans = mt.sum_rects(&ctx, &[0]);
    assert_eq!(spans.len(), 1, "a drag redraws the box's span on the sum");
    assert!(spans[0].y >= row0.y && spans[0].y + spans[0].h <= row0.y + row0.h);
    let mut mt = group(0);
    assert_eq!(frames(&mut mt).len(), 1, "a folder's row draws no samples");
    // **the two are views of one track**: a group shows its minimap, whose
    // strips are the boxes, and a folder its sum
    let strips = |mt: &Multitrack| mt.summaries(ctx.rect, 0.0, &metrics, ctx.time).len();
    assert_eq!(strips(&mt), 1);
    mt.set("summed", &serde_json::json!("g"));
    assert_eq!((strips(&mt), frames(&mut mt).len()), (0, 2));
    let mut mt = group(1);
    mt.set("summed", &serde_json::json!(""));
    assert_eq!((strips(&mt), frames(&mut mt).len()), (1, 1));
}

/// **A sum measured is drawn as the take it is**: over the group's row from
/// the start, ungreyed and with no box of its own, in the place of the
/// added peaks; and a group that holds the group reads it as one part.
#[test]
fn a_measured_sum_is_drawn_in_the_place_of_the_added_one() {
    use crate::host::widget::element::{Loaded, SlotFrame};
    let part = r#"{"path": "/take.wav", "start": 0, "frames": 1000,
                   "source_channels": 1, "source_frames": 1000,
                   "source_rate": 48000.0}"#;
    let list = format!(r#"{{"channels": 1, "sample_rate": 48000.0, "parts": [{part}]}}"#);
    let mut mt = from_props(&props(&format!(
        r#"{{"tracks": ["h", "", 100, 1, "g", "", 100, 1, "one", "", 100, 1],
            "clips": ["a", "one", 0, 400, 0, "", 1],
            "folders": ["g", "h", "one", "g"],
            "folder_sums": ["h", 1, "g", 1],
            "folded": "", "summed": "h g",
            "sums": ["g", -8, 500],
            "lists": {{"1": {list}, "-8": {list}}}}}"#
    )));
    for body in mt.secondary_samples() {
        assert!(body.name_list(-7));
    }
    let samples: Vec<f32> = (0..1000).map(|i| (i as f32 / 100.0).sin()).collect();
    let peaks = std::sync::Arc::new(crate::waveform::WaveformData::with_multi_pyramid(
        clausters_core::analysis::peaks::MultiPyramid::build_interleaved(&samples, 1, 64),
    ));
    for _ in 0..2 {
        mt.bulk_of(-7, Loaded::Peaks(peaks.clone()));
    }
    let sources: Vec<i32> = mt.takes.keys().copied().collect();
    for source in sources {
        if let Some(take) = mt.takes.get_mut(&source) {
            take.bulk(Loaded::Peaks(peaks.clone()));
        }
        mt.refresh_views(source);
    }
    let world = crate::host::world::World::default();
    let metrics = Metrics::default();
    let view = View {
        start: 0.0,
        len: 1000.0,
    };
    let ctx = Ctx {
        world: &world,
        metrics: &metrics,
        rect: Rect::new(0.0, 0.0, 1000.0, 400.0),
        indent: 0.0,
        scale: 1.0,
        time: Some(TimeSpace::of(view, 1000.0)),
        clip: None,
        focused: false,
        hovered: false,
        clock: 0.0,
        text_fit: 1.0,
        covered: 0.0,
        header: None,
    };
    let rows = mt.track_rects(ctx.rect, &metrics);
    let on = |mt: &Multitrack, row: usize| {
        let at = rows[row];
        mt.slots(&ctx)
            .into_iter()
            .filter_map(|(_, f)| match f {
                SlotFrame::Signal {
                    body, greyed, sum, ..
                } if body.y >= at.y && body.y < at.y + at.h => Some((body.w, greyed, sum)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let group = on(&mt, 1);
    assert_eq!(group.len(), 1, "one picture on the row");
    assert!(!group[0].1 && group[0].2.is_none(), "a take, ungreyed");
    assert!(
        (group[0].0 - 500.0).abs() < 1.0,
        "as long as it was rendered"
    );
    let over = on(&mt, 0);
    let sum = over[0].2.as_ref().expect("the group over it adds");
    let part = &sum.parts[0];
    assert!(over[0].1 && sum.parts.len() == 1);
    let crate::host::graphics::signal::sum::SumSource::Group(inner) = &part.source else {
        panic!("the group is one part: {:?}", part.source)
    };
    assert_eq!((inner.parts.len(), inner.parts[0].to), (1, 500.0));
    // nothing is held there, and an edit that moves it puts the added back
    assert!(mt.clips.iter().all(|c| c.name != "sum:g"));
    mt.set("sums", &serde_json::json!([]));
    let group = on(&mt, 1);
    assert!(group[0].1 && group[0].2.is_some(), "the added sum, greyed");
}

/// **A group's sum is what sounds, and a folder's minimap greys what does
/// not**: a track muted, a box muted and what the owner says is silent (a
/// solo elsewhere) are left out of the sum; a group silent itself still
/// shows what it holds, its own mute being its header's; and a box of a
/// muted track is drawn greyed on a folder's row.
#[test]
fn a_group_sums_what_sounds_and_a_folder_greys_what_does_not() {
    use crate::host::widget::element::{Loaded, SlotFrame};
    let two_muted = |mt: &mut Multitrack, muted: bool| {
        for at in [2, 4] {
            stands(mt, at, "mute", f32::from(u8::from(muted)));
        }
    };
    let mut mt = from_props(&props(
        r#"{"tracks": ["g", "", 100, 1, "one", "", 100, 1, "two", "", 100, 1,
                       "f", "", 100, 1, "three", "", 100, 1],
            "clips": ["a", "one", 0, 400, 0, "", 1,
                      "b", "two", 0, 400, 0, "", 1,
                      "c", "three", 0, 400, 0, "", 1],
            "folders": ["one", "g", "two", "g", "three", "f"],
            "folder_sums": ["g", 1, "f", 0],
            "folded": "",
            "lists": {"1": {"channels": 1, "sample_rate": 48000.0, "parts": [
                {"path": "/take.wav", "start": 0, "frames": 1000,
                 "source_channels": 1, "source_frames": 1000,
                 "source_rate": 48000.0}]}}}"#,
    ));
    for body in mt.secondary_samples() {
        assert!(body.name_list(-7));
    }
    let samples: Vec<f32> = (0..1000).map(|i| (i as f32 / 100.0).sin()).collect();
    mt.bulk_of(
        -7,
        Loaded::Peaks(std::sync::Arc::new(
            crate::waveform::WaveformData::with_multi_pyramid(
                clausters_core::analysis::peaks::MultiPyramid::build_interleaved(&samples, 1, 64),
            ),
        )),
    );
    let world = crate::host::world::World::default();
    let metrics = Metrics::default();
    let ctx = Ctx {
        world: &world,
        metrics: &metrics,
        rect: Rect::new(0.0, 0.0, 1000.0, 600.0),
        indent: 0.0,
        scale: 1.0,
        time: Some(TimeSpace::of(
            View {
                start: 0.0,
                len: 1000.0,
            },
            1000.0,
        )),
        clip: None,
        focused: false,
        hovered: false,
        clock: 0.0,
        text_fit: 1.0,
        covered: 0.0,
        header: None,
    };
    let summed = |mt: &Multitrack| {
        mt.slots(&ctx)
            .into_iter()
            .find_map(|(_, f)| match f {
                SlotFrame::Signal { sum: Some(sum), .. } => Some(sum.parts.len()),
                _ => None,
            })
            .unwrap_or(0)
    };
    let heard = |mt: &Multitrack, clip: usize| {
        mt.summaries(ctx.rect, 0.0, &metrics, ctx.time)
            .iter()
            .find(|s| s.clip == clip)
            .map(|s| s.heard)
    };
    assert_eq!(summed(&mt), 2, "both tracks reach the group");
    assert_eq!(heard(&mt, 2), Some(true));
    two_muted(&mut mt, true);
    assert_eq!(summed(&mt), 1, "a track muted is no part of the sum");
    assert_eq!(
        heard(&mt, 2),
        Some(false),
        "and is greyed on a folder's row"
    );
    two_muted(&mut mt, false);
    assert!(mt.set("silent", &Value::from("b")));
    assert_eq!(summed(&mt), 1, "a box muted");
    let greyed_boxes = mt
        .slots(&ctx)
        .into_iter()
        .filter(|(_, f)| {
            matches!(
                f,
                SlotFrame::Signal {
                    greyed: true,
                    sum: None,
                    ..
                }
            )
        })
        .count();
    assert_eq!(greyed_boxes, 1, "and is greyed on its own track");
    assert!(mt.set("silent", &Value::from("one three")));
    assert_eq!(summed(&mt), 1, "a track a solo elsewhere silences");
    assert_eq!(heard(&mt, 2), Some(false));
    assert!(mt.set("silent", &Value::from("g one two")));
    assert_eq!(summed(&mt), 2, "a group silent itself shows what it holds");
    // **what reaches it is what its owner says**, whichever folder holds it: a
    // track of its own that goes to the master is no part, and one outside
    // that is sent to it is, at the send's level
    assert!(mt.set("silent", &Value::from("")));
    let reaching = serde_json::json!(["two", "g", 1.0, 1, "three", "g", 0.5, 0]);
    assert!(mt.set("reaching", &reaching));
    let levels = |mt: &Multitrack| {
        mt.slots(&ctx)
            .into_iter()
            .find_map(|(_, f)| match f {
                SlotFrame::Signal { sum: Some(sum), .. } => {
                    Some(sum.parts.iter().map(|p| p.level).collect::<Vec<_>>())
                }
                _ => None,
            })
            .unwrap_or_default()
    };
    assert_eq!(levels(&mt), [1.0, 0.5]);
    two_muted(&mut mt, true);
    assert_eq!(
        levels(&mt),
        [0.5],
        "a send before the fader is before the mute"
    );
    let held = |mt: &Multitrack, box_: usize| mt.sum_rects(&ctx, &[box_]).len();
    assert_eq!(
        (held(&mt, 0), held(&mt, 2)),
        (0, 1),
        "a drag redraws the sum it is in"
    );
    assert!(mt.set("reaching", &serde_json::json!([])));
    assert_eq!(summed(&mt), 0, "nothing reaches it");
}

#[test]
fn each_box_is_its_own_view_of_its_take_drawn_at_its_window() {
    use crate::host::widget::element::{Loaded, SlotFill, SlotFrame, SlotKey};
    let mut mt = from_props(&props(
        r#"{"tracks": ["one", "", 100, 1],
            "clips": ["a", "one", 0, 400, 100, "", 1,
                      "b", "one", 500, 400, 600, "", 1],
            "lists": {"1": {"channels": 1, "sample_rate": 48000.0, "parts": [
                {"path": "/take.wav", "start": 0, "frames": 1000,
                 "source_channels": 1, "source_frames": 1000, "source_rate": 48000.0}]}}}"#,
    ));
    for body in mt.secondary_samples() {
        assert!(body.name_list(-7));
    }
    // The take's summary, as the disk answers a list: peaks, no samples.
    let samples: Vec<f32> = (0..1000).map(|i| (i as f32 / 100.0).sin()).collect();
    mt.bulk_of(
        -7,
        Loaded::Peaks(std::sync::Arc::new(
            crate::waveform::WaveformData::with_multi_pyramid(
                clausters_core::analysis::peaks::MultiPyramid::build_interleaved(&samples, 1, 64),
            ),
        )),
    );
    let (a, b) = (mt.views["a"].key, mt.views["b"].key);
    assert_ne!(a, b, "a slot each");
    assert!(a != SlotKey::SELF && b != SlotKey::SELF);
    let fills: Vec<SlotKey> = mt
        .fills()
        .into_iter()
        .filter(|(_, f)| matches!(f, SlotFill::Geometry(_)))
        .map(|(k, _)| k)
        .collect();
    assert!(
        fills.contains(&a) && fills.contains(&b),
        "each view fills its own slot: {fills:?}"
    );
    assert!(mt.fills().is_empty(), "and once, until it changes");

    let world = crate::host::world::World::default();
    let metrics = Metrics::default();
    let ctx = Ctx {
        world: &world,
        metrics: &metrics,
        rect: Rect::new(0.0, 0.0, 1000.0, 200.0),
        indent: 0.0,
        scale: 1.0,
        time: Some(TimeSpace::of(
            View {
                start: 0.0,
                len: 1000.0,
            },
            1000.0,
        )),
        clip: None,
        focused: false,
        hovered: false,
        clock: 0.0,
        text_fit: 1.0,
        covered: 0.0,
        header: None,
    };
    let placed: Vec<(SlotKey, f32, View)> = mt
        .slots(&ctx)
        .into_iter()
        .filter_map(|(key, frame)| match frame {
            SlotFrame::Signal {
                body,
                placed: Some(window),
                ..
            } => Some((key, body.x, window)),
            _ => None,
        })
        .collect();
    assert_eq!(placed.len(), 2, "one placed picture per box: {placed:?}");
    let (_, ax, aw) = placed.iter().find(|p| p.0 == a).expect("box a");
    let (_, bx, bw) = placed.iter().find(|p| p.0 == b).expect("box b");
    assert!(ax < bx, "each where its box is");
    assert_eq!(
        (aw.start, aw.len),
        (100.0, 400.0),
        "a's window onto the take"
    );
    assert_eq!((bw.start, bw.len), (600.0, 400.0), "b's");

    // A run of samples read for box b lands on b's view, and only there.
    assert!(
        mt.picture_mut(b)
            .expect("b's view")
            .set_window(600, 1, &[0.5; 400])
    );
    let refilled: Vec<SlotKey> = mt.fills().into_iter().map(|(k, _)| k).collect();
    assert_eq!(refilled, vec![b], "only b's picture changed");
    assert!(mt.picture(SlotKey(i64::MAX)).is_none());
}

/// **A box whose source was written at another rate is bounded in its own
/// samples.** The box is placed and trimmed on the multitrack's axis and the
/// take is counted in its own frames, and an edge that compared the two
/// directly stopped where neither is: a 44.1 kHz take on a 48 kHz multitrack
/// reaches 8.8% further than its frame count says.
#[test]
fn an_edge_stops_where_the_samples_do_at_the_sources_own_rate() {
    use crate::host::widget::element::Loaded;
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let len = 100_000.0;
    // 44100 frames of a 44.1 kHz take, drawn on a 48 kHz axis: 0.91875 frames
    // of source per sample of box, so the whole take is 48000 samples long.
    let mut mt = from_props(&props(
        r#"{"tracks": ["one", "", 100, 1],
            "clips": ["a", "one", 0, 20000, 0, "", 0],
            "rates": ["a", 0.91875]}"#,
    ));
    mt.bulk_of(
        0,
        Loaded::Raw {
            samples: vec![0.25; 44_100],
            channels: 1,
        },
    );
    let contents = mt.contents_of(0);
    assert_eq!(contents.total, Some(44_100.0), "the take's own frames");
    assert!(
        (contents.rate - 0.91875).abs() < 1e-9,
        "and the box's own rate"
    );

    let edge = xy(&mt, &m, rect, 20_000.0, len, 0);
    let far = xy(&mt, &m, rect, 90_000.0, len, 0);
    assert!(matches!(
        mt.press(edge, &input(&m, rect, len)),
        Claim::Take(_)
    ));
    mt.drag(far, &input(&m, rect, len));
    mt.release(far, true, &input(&m, rect, len));
    let dur = mt.clips[0].place.dur;
    assert!(
        (dur - 48_000.0).abs() < 1.0,
        "the whole take, in the multitrack's samples: {dur}"
    );
}

/// **The notes are set like every other list**: a roll opened on a box's
/// sequence edits it, and what the box draws comes back as this prop.
#[test]
fn the_notes_are_replaced_by_a_set() {
    let mut mt = from_props(&props(
        r#"{"clips": ["b", "one", 0, 48000, 0, "", -1],
            "notes": ["b", 0.0, 4800.0, 60.0, 100.0, 0.0]}"#,
    ));
    assert!(mt.apply_prop(
        "notes",
        &Value::String(r#"["c", 0.0, 4800.0, 64.0, 90.0, 0.0]"#.into())
    ));
    assert!(mt.rolls.contains_key("c"), "the box the new list names");
    assert!(!mt.rolls.contains_key("b"), "and the old one is gone");
}

/// **A double click on a box of notes asks for its roll**, and a double click
/// on a box of samples is a press like any other: the multitrack opens no take.
#[test]
fn a_double_click_opens_a_box_of_notes_and_no_take() {
    let m = clausters_gui_draw::metrics::Metrics::default();
    let rect = Rect::new(0.0, 0.0, 800.0, 200.0);
    let len = 1000.0;
    let mut mt = from_props(&props(
        r#"{"tracks": ["noise", "", 100, 1, "tone", "", 100, 1],
            "clips": ["a", "noise", 0, 500, 0, "", 0, "b", "tone", 500, 500, 0, "", -1],
            "notes": ["b", 0.0, 100.0, 60.0, 100.0, 0.0]}"#,
    ));
    let twice = Input {
        clicks: 2,
        ..input(&m, rect, len)
    };
    let at = xy(&mt, &m, rect, 750.0, len, 1);
    let Claim::Take(take) = mt.press(at, &twice) else {
        panic!("the box of notes is taken");
    };
    assert_eq!(
        take.events.into_messages(),
        vec![vec![
            OscType::String("open".into()),
            OscType::String("b".into())
        ]]
    );
    let at = xy(&mt, &m, rect, 250.0, len, 0);
    if let Claim::Take(take) = mt.press(at, &twice) {
        assert!(
            take.events.into_messages().is_empty(),
            "a box of samples opens nothing"
        );
    }
}

/// **The heights, as a whole**: compacting puts every row at its floor and
/// keeps it there through the next payload, as a reader's zoom is kept; a
/// reset takes every zoom back to what the payload states.
#[test]
fn the_rows_compact_and_reset_as_a_whole() {
    let mut mt = multitrack();
    assert!(mt.commanded("compact_tracks").is_some());
    assert!(mt.tracks.iter().all(|t| t.height == MIN_LANE_H));
    // a fader moved resends the rows, at the height they always state
    mt.set(
        "tracks",
        &serde_json::json!(["noise", "", 100, 1, "tone", "", 100, 1]),
    );
    assert!(
        mt.tracks.iter().all(|t| t.height == MIN_LANE_H),
        "a compacted stack stays compact"
    );
    assert!(mt.commanded("reset_heights").is_some());
    assert!(mt.tracks.iter().all(|t| t.height == 100.0));
    // and a word that is not the multitrack's is declined
    assert!(mt.commanded("nope").is_none());
}

/// **Every port of the strip is a curve target**: the menu offers a curve
/// over each port an owner has none over, and the pick asks the owner for it.
#[test]
fn the_menu_offers_a_curve_for_each_port_not_taken() {
    let mut mt = from_props(&props(
        r#"{"tracks": ["noise", "", 100, 1],
            "clips": ["a", "noise", 0, 500, 0, "", 0],
            "curves": ["5", "noise", "gain", 0.0, 1.0, 40],
            "points": ["5", 0, 1.0, 1, 0.0],
            "targets": ["5", "gain"]}"#,
    ));
    let offers: Vec<String> = mt
        .curve_offers(&mt.curves, "noise")
        .iter()
        .filter_map(|entry| entry.verb.clone())
        .collect();
    assert_eq!(
        offers,
        ["curve:noise:pan", "curve:noise:width", "curve:noise:mute"]
    );
    let asked = mt
        .commanded("curve:noise:pan")
        .expect("taken")
        .into_messages();
    assert_eq!(
        asked,
        vec![vec![
            OscType::String("curve".into()),
            OscType::String("noise".into()),
            OscType::String("pan".into()),
        ]]
    );
}

/// **A curve's own row offers that curve first**: whether it drives what
/// it targets and its removal, each asking the owner; a curve turned off
/// (`off`) is checked off and its pick turns it on, and every curve of a
/// track or a box is turned on or off and removed from its menu as well.
#[test]
fn a_curve_s_row_turns_it_off_and_removes_it() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    let inp = Input {
        indent: 200.0,
        ..input(&m, rect, 1000.0)
    };
    let mut mt = from_props(&props(
        r#"{"tracks": ["noise", "", 100, 1],
            "clips": ["a", "noise", 0, 500, 0, "", 0],
            "curves": ["5", "noise", "gain", 0.0, 1.0, 40],
            "points": ["5", 0, 1.0, 1, 0.0],
            "targets": ["5", "gain"]}"#,
    ));
    let row = (0..400)
        .map(f64::from)
        .find(|y| mt.row_kind(&inp, *y) == Some(stack::Row::Curve(0)))
        .expect("a curve row");
    // every pick, submenus' included, with a check's state
    fn picks(entries: &[crate::host::menu::Entry]) -> Vec<(String, Option<bool>)> {
        use crate::host::menu::EntryKind;
        entries
            .iter()
            .flat_map(|e| match &e.kind {
                EntryKind::Submenu(inner) => picks(inner),
                EntryKind::Check(on) => {
                    e.verb.clone().map(|v| (v, Some(*on))).into_iter().collect()
                }
                _ => e.verb.clone().map(|v| (v, None)).into_iter().collect(),
            })
            .collect()
    }
    let verbs = |mt: &Multitrack| picks(&mt.context_at((150.0, row + 2.0), &inp));
    let menu = verbs(&mt);
    assert_eq!(
        menu,
        [
            ("curve_enable:5:0".to_string(), Some(true)),
            ("show:5:0".to_string(), None),
            ("curve_remove:5".to_string(), None)
        ],
        "its own and no track's"
    );
    let header = f64::from(mt.track_rects(rect, &m)[0].y) + 2.0;
    let of_track = picks(&mt.context_at((150.0, header), &inp));
    assert!(
        of_track.iter().any(|(v, _)| v == "curve_remove:5"),
        "and in the track's own curves: {of_track:?}"
    );
    assert_eq!(
        mt.commanded("curve_enable:5:0")
            .expect("taken")
            .into_messages(),
        vec![vec![
            OscType::String("curve_enable".into()),
            OscType::String("5".into()),
            OscType::Int(0),
        ]]
    );
    assert_eq!(
        mt.commanded("curve_remove:5")
            .expect("taken")
            .into_messages(),
        vec![vec![
            OscType::String("curve_remove".into()),
            OscType::String("5".into()),
        ]]
    );
    assert!(mt.set("off", &serde_json::json!("5")));
    assert!(mt.is_off("5"));
    assert_eq!(
        verbs(&mt)[0],
        ("curve_enable:5:1".to_string(), Some(false)),
        "off, and its pick turns it on"
    );
    // a curve with no points yet is told apart from one turned off: drawn
    // quiet as well, its row named as it is
    assert!(mt.set("resting", &serde_json::json!("5")));
    assert!(mt.is_resting("5"));
}

/// **A control of an owner's effect is a curve target too**: the menu
/// offers it beside the strip's ports until a curve drives it, and the pick
/// asks the owner for it, which knows the value its curve starts at.
#[test]
fn the_menu_offers_a_curve_over_an_effect_s_control() {
    let mut mt = from_props(&props(
        r#"{"tracks": ["noise", "", 100, 1],
            "clips": ["a", "noise", 0, 500, 0, "", 0],
            "curves": ["5", "noise", "gain", 0.0, 1.0, 40],
            "points": ["5", 0, 1.0, 1, 0.0],
            "targets": ["5", "gain"],
            "fx_ports": ["noise", "fx/2/freq", "darken freq",
                         "noise", "fx/2/q", "darken q",
                         "a", "fx/1/room", "verb room"]}"#,
    ));
    let offers = |mt: &Multitrack| -> Vec<String> {
        mt.curve_offers(&mt.curves, "noise")
            .iter()
            .filter_map(|entry| entry.verb.clone())
            .filter(|verb| verb.contains("fx/"))
            .collect()
    };
    assert_eq!(offers(&mt), ["curve:noise:fx/2/freq", "curve:noise:fx/2/q"]);
    let asked = mt
        .commanded("curve:noise:fx/2/freq")
        .expect("taken")
        .into_messages();
    assert_eq!(
        asked,
        vec![vec![
            OscType::String("curve".into()),
            OscType::String("noise".into()),
            OscType::String("fx/2/freq".into()),
        ]]
    );
    // a curve driving it takes it off the menu
    assert!(mt.set(
        "curves",
        &serde_json::json!([
            "5", "noise", "gain", 0.0, 1.0, 40, "6", "noise", "freq", 20.0, 20000.0, 40
        ])
    ));
    assert!(mt.set(
        "targets",
        &serde_json::json!(["5", "gain", "6", "fx/2/freq"])
    ));
    assert_eq!(offers(&mt), ["curve:noise:fx/2/q"]);
}

/// **A mute's curve only steps**: the `targets` prop says which port a curve
/// drives, and a toggle's body edits as steps; a box with no color of its own
/// is drawn in its track's.
#[test]
fn a_mute_curve_steps_and_a_box_takes_its_track_s_color() {
    let mut mt = from_props(&props(
        r##"{"tracks": ["noise", "", 100, 1],
            "clips": ["a", "noise", 0, 500, 0, "", 0],
            "curves": ["5", "noise", "mute", 0.0, 1.0, 40, "6", "noise", "pan", -1.0, 1.0, 40],
            "points": ["5", 0, 0.0, 8, 0.0, "6", 0, 0.0, 1, 0.0],
            "colors": ["noise", "#ff0000"]}"##,
    ));
    assert!(mt.set("targets", &serde_json::json!(["5", "mute", "6", "pan"])));
    assert_eq!((mt.bodies["5"].steps(), mt.bodies["6"].steps()), (1, 0));
    let clip = mt.clips[0].clone();
    assert_eq!(mt.box_color(&clip), mt.colors.get("noise").copied());
    let header = mt.header(&mt.tracks[0].clone(), 100.0);
    assert_eq!(
        header.color,
        mt.colors.get("noise").copied(),
        "and the header's strip"
    );
}

/// **A level stands at one place wherever it is shown**: a point of a gain's
/// curve is as far up its row as the header's dial and a fader of the same
/// value are turned, and a pan's curve is read evenly.
#[test]
fn a_gain_curve_is_read_by_the_fader_s_law() {
    let mut mt = from_props(&props(
        r##"{"tracks": ["noise", "", 100, 1],
            "curves": ["5", "noise", "gain", 0.0, 1.9952623, 40, "6", "noise", "pan", -1.0, 1.0, 40],
            "points": ["5", 0, 0.5, 1, 0.0, "6", 0, 0.5, 1, 0.0]}"##,
    ));
    assert!(mt.set("targets", &serde_json::json!(["5", "gain", "6", "pan"])));
    let level = mt.bodies["5"].law();
    assert_eq!(level, crate::host::values::Warp::Fader);
    assert_eq!(
        level.unit(0.5, 0.0, rows::port_range("gain").1, 0.0),
        rows::dial_fraction("gain", 0.5)
    );
    assert!(rows::dial_fraction("gain", 1.0) > 0.8, "unity near the top");
    assert_eq!(mt.bodies["6"].law(), crate::host::values::Warp::Curve);
    // and an effect's frequency as its curve says it turns
    assert!(mt.set("warps", &serde_json::json!(["6", "exp"])));
    assert_eq!(mt.bodies["6"].law(), crate::host::values::Warp::Ratios);
    assert!(mt.set("warps", &serde_json::json!([])));
    // and a list's goes in steps, as its curve says
    assert!(mt.set("stepped", &serde_json::json!(["6", 4])));
    assert_eq!(mt.bodies["6"].steps(), 4);
    assert!(mt.set("stepped", &serde_json::json!([])));
    // and the pointer reads it in decibels, by the header's name for it
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    let time = mt_time(500.0);
    let drawn = mt.curves_on_screen(rect, 100.0, &m, time);
    let read = |name: &str| {
        let (_, row, _) = drawn.iter().find(|(n, ..)| *n == name).unwrap();
        let at = (
            f64::from(row.x + row.w * 0.5),
            f64::from(row.y + row.h * 0.5),
        );
        mt.curve_readout(at, rect, 100.0, &m, time)
            .expect("a reading")
    };
    assert_eq!(read("5"), "Volume  \u{2007}-6.0 dB");
    assert_eq!(read("6"), "Pan  \u{2007}0.50");
}

/// **The pan dial turns the track's pan**, over the strip's `-1..1`, and
/// reports which control it is.
#[test]
fn the_pan_dial_turns_the_pan() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let len = 1000.0;
    let mut mt = multitrack();
    // The band as wide as the header asks, which is what the widget's
    // indent is (the widest header's).
    let indent = mt.header(&mt.tracks[0], 0.0).width(&m);
    let inp = Input {
        indent,
        ..input(&m, rect, len)
    };
    let at = mt.track_rects(rect, &Metrics::default());
    let band = crate::host::timeline::gutter_band(at[0], indent);
    let header = mt.header(&mt.tracks[0], indent);
    assert_eq!(header.dials[1].port, "pan");
    assert_eq!(
        header.dials[1].fraction, 0.5,
        "centred is the middle of the dial"
    );
    let cell = track::header_parts(band, &header, &m).dials[1].expect("a pan dial");
    let on = (
        f64::from(cell.x + cell.w * 0.5),
        f64::from(cell.y + cell.h * 0.5),
    );
    assert!(matches!(mt.press(on, &inp), Claim::Take(_)));
    let mut moved = mt.drag((on.0, on.1 - f64::from(cell.h)), &inp);
    let wrote = moved.take_wrote().expect("the pan");
    assert_eq!(wrote.part.1, "pan");
    assert!(wrote.continuous);
    assert!(shown(&mt, 0, "pan") > 0.0, "up turns it right");
    assert_eq!(wrote.value, Value::from(shown(&mt, 0, "pan")));
    assert_eq!(shown(&mt, 0, "gain"), 1.0, "and moves nothing else");

    // **the rows replaced under the hand, in another order, move no other
    // track's dial**
    let mut rows = mt
        .info()
        .into_iter()
        .find(|(k, _)| k == "tracks")
        .unwrap()
        .1;
    if let Value::Array(flat) = &mut rows {
        let half = flat.len() / 2;
        flat.rotate_left(half);
    }
    assert!(mt.set("tracks", &rows));
    let mut turned = mt.drag((on.0, on.1 - f64::from(cell.h)), &inp);
    assert_eq!(turned.take_wrote().unwrap().part, wrote.part);
    assert!(shown(&mt, 1, "pan") > 0.0 && shown(&mt, 0, "pan") == 0.0);
    mt.release(on, true, &inp);
}

/// **Add track, named where it goes**: the menu's entry carries the place.
#[test]
fn a_track_is_added_where_the_entry_says() {
    let mut mt = multitrack();
    let events = mt.commanded("add_track:1").expect("added");
    assert_eq!(mt.tracks.len(), 3);
    assert_eq!(mt.tracks[0].name, "noise");
    assert_eq!(mt.tracks[2].name, "tone", "the new row stands between");
    assert!(!events.is_empty(), "and the rows are reported");
}

/// **File > Import lands on the held track**: the element names it to the
/// owner with the verb, and names none when no track is held.
#[test]
fn an_import_names_the_held_track() {
    let mut mt = multitrack();
    let none = mt.commanded("import_audio").expect("taken").into_messages();
    assert_eq!(
        none,
        [vec![
            OscType::String("import_audio".into()),
            OscType::String(String::new())
        ]]
    );
    mt.track = Some(1);
    for verb in ["import_midi", "add_notes"] {
        let held = mt.commanded(verb).expect("taken").into_messages();
        assert_eq!(
            held,
            [vec![
                OscType::String(verb.into()),
                OscType::String("tone".into())
            ]]
        );
    }
    // a track of notes: after the one held, or under them all
    for (asked, beside) in [
        ("add_notes_track", "tone"),
        ("beside:add_notes_track::1", ""),
    ] {
        assert_eq!(
            mt.commanded(asked).expect("taken").into_messages(),
            [vec![
                OscType::String("add_notes_track".into()),
                OscType::String(beside.into()),
                OscType::Int(1)
            ]]
        );
    }
}

/// **A box of notes is a window onto a time line that begins**: pulled from
/// the front it stops at the sequence's start, with nothing before it, and
/// pulled from the back it goes on as far as the hand does, past the last
/// note.
#[test]
fn a_box_of_notes_stops_at_its_start_and_runs_on_past_its_end() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let len = 1000.0;
    // the window opens 100 frames into the sequence
    let mut mt = from_props(&props(
        r#"{"tracks": ["one", "", 100, 1],
            "clips": ["b", "one", 400, 200, 100, "", -1],
            "notes": ["b", 100.0, 100.0, 60.0, 100.0, 0.0, "b", 200.0, 100.0, 64.0, 100.0, 0.0]}"#,
    ));
    let mut pull = |from: f64, to: f64| {
        let (a, b) = (
            xy(&mt, &m, rect, from, len, 0),
            xy(&mt, &m, rect, to, len, 0),
        );
        assert!(matches!(mt.press(a, &input(&m, rect, len)), Claim::Take(_)));
        mt.drag(b, &input(&m, rect, len));
        mt.release(b, true, &input(&m, rect, len));
        mt.clips[0].place
    };
    let front = pull(400.0, 100.0);
    assert_eq!(
        (front.offset, front.dur, front.start),
        (300.0, 300.0, 0.0),
        "the start"
    );
    let back = pull(600.0, 950.0);
    assert_eq!(
        (back.offset, back.dur),
        (300.0, 650.0),
        "past the last note"
    );
}

/// **A stack scrolled down draws nothing above itself**: a row half off the
/// top is cut at the stack's edge, not painted over what stands above it --
/// the ruler, the toolbar.
#[test]
fn a_scrolled_stack_paints_inside_its_own_rect() {
    use clausters_gui_draw::draw::Draw;
    use clausters_gui_draw::paint::Mesh;
    use clausters_gui_draw::theme::Theme;
    let mut mt = from_props(&props(
        r#"{"tracks": ["one", "", 100, 1, "two", "", 100, 1,
                       "three", "", 100, 1],
            "clips": ["a", "one", 0, 500, 0, "", -1, "b", "two", 0, 500, 0, "", -1]}"#,
    ));
    mt.scroll = 60.0;
    let world = crate::host::world::World::default();
    let metrics = Metrics::default();
    let rect = Rect::new(0.0, 100.0, 800.0, 200.0);
    let ctx = Ctx {
        world: &world,
        metrics: &metrics,
        rect,
        indent: 120.0,
        scale: 1.0,
        time: None,
        clip: None,
        focused: false,
        hovered: false,
        clock: 0.0,
        text_fit: 1.0,
        covered: 0.0,
        header: None,
    };
    let mut mesh = Mesh::new();
    let theme = Theme::default();
    mt.draw(&mut Draw::new(&mut mesh, &metrics, &theme), &ctx);
    let drawn = mesh.extent().expect("the stack drew");
    assert!(
        drawn.y >= rect.y - 0.5,
        "drawn from {} above the stack at {}",
        drawn.y,
        rect.y
    );
    assert!(drawn.y + drawn.h <= rect.y + rect.h + 0.5);
    assert_eq!(mesh.clip(), None, "and the caller's clip is put back");
}

/// **A box's fades are read off its fade layer**: the trapezoid's sloped
/// sides, each a length and its shape -- so what is veiled is the curve as it
/// stands, a drag included -- and a hidden layer veils nothing.
#[test]
fn a_boxs_fades_are_read_off_its_fade_layer() {
    let mut mt = from_props(&props(
        r#"{"tracks": ["one", "", 100, 1],
            "clips": ["a", "one", 0, 20000, 0, "", 0],
            "layers": ["fade:a", "a", "fade", 0, 1],
            "points": ["fade:a", 0, 0, 4, 0, "fade:a", 480, 1, 1, 0,
                       "fade:a", 19040, 1, 5, -3, "fade:a", 20000, 0, 1, 0]}"#,
    ));
    let (fade_in, fade_out, top) = mt.fade_edges("a").expect("a fade layer");
    assert_eq!(top, 1.0, "the top is the level");
    assert_eq!((fade_in.length, fade_in.shape), (480.0, 4));
    assert_eq!(
        (fade_out.length, fade_out.shape, fade_out.curve),
        (960.0, 5, -3.0)
    );
    assert!(mt.fade_edges("b").is_none(), "no layer, no fades");
    assert!(mt.set("hidden", &Value::from("fade:a")));
    assert!(mt.fade_edges("a").is_none(), "hidden, not veiled");
}

/// **Where two boxes of notes cross, the notes of both are drawn**: every
/// ground is under every note, and a fade greys the notes of its own box and
/// none of the one behind it.
#[test]
fn the_notes_behind_a_box_that_crosses_them_are_drawn() {
    use clausters_gui_draw::draw::Draw;
    use clausters_gui_draw::paint::Mesh;
    use clausters_gui_draw::theme::Theme;
    let world = crate::host::world::World::default();
    let (metrics, theme) = (Metrics::default(), Theme::default());
    let ctx = Ctx {
        world: &world,
        metrics: &metrics,
        rect: Rect::new(0.0, 0.0, 800.0, 200.0),
        indent: 120.0,
        scale: 1.0,
        time: None,
        clip: None,
        focused: false,
        hovered: false,
        clock: 0.0,
        text_fit: 1.0,
        covered: 0.0,
        header: None,
    };
    // the note of "a" lies in the crossing, where "b" fades in over it
    let of = |notes: &str| {
        let mt = from_props(&props(&format!(
            r#"{{"tracks": ["one", "", 160, 0],
                "clips": ["a", "one", 0, 24000, 0, "a", -1, "b", "one", 12000, 24000, 0, "b", -1],
                "layers": ["fade:b", "b", "fade", 0, 1],
                "points": ["fade:b", 0, 0, 1, 0, "fade:b", 12000, 1, 1, 0,
                           "fade:b", 24000, 1, 1, 0, "fade:b", 24000, 1, 1, 0],
                "notes": [{notes}],
                "sample_rate": 48000}}"#
        )));
        let mut mesh = Mesh::new();
        mt.draw(&mut Draw::new(&mut mesh, &metrics, &theme), &ctx);
        mesh
    };
    // how many vertices are in the ink of a note drawn whole
    let ink = |mesh: &Mesh| {
        let alone = of(r#""a", 1000, 4000, 60, 100, 0"#);
        let inks: Vec<_> = alone.colors_by_y().map(|(_, c)| c).collect();
        let bare: Vec<_> = of("").colors_by_y().map(|(_, c)| c).collect();
        let notes = |c: &clausters_gui_draw::theme::Color| inks.contains(c) && !bare.contains(c);
        mesh.colors_by_y().filter(|(_, c)| notes(c)).count()
    };
    let behind = of(r#""a", 13000, 8000, 60, 100, 0"#);
    let clear = of(r#""a", 1000, 8000, 60, 100, 0"#);
    assert!(ink(&clear) > 0);
    assert_eq!(
        ink(&behind),
        ink(&clear),
        "whole, and not greyed by the other"
    );
    let colors: Vec<_> = behind.colors_by_y().map(|(_, c)| c).collect();
    let veil = track::fade_veil(&theme);
    let note = colors.iter().rposition(|c| {
        let bare = of("");
        !bare.colors_by_y().any(|(_, b)| b == *c)
    });
    let ground = colors
        .iter()
        .rposition(|c| *c == veil)
        .expect("it fades in");
    assert!(
        note.expect("a note") > ground,
        "over every ground and its veil"
    );
    // its own fade greys a note, in a color neither whole nor the ground's
    let own = of(r#""b", 0, 8000, 60, 100, 0"#);
    assert!(
        own.vertex_count() > clear.vertex_count(),
        "cut along the fade"
    );
}

/// **A box's samples are drawn at the level it plays them**: its envelope
/// is its fades, its level -- the `levels` prop's above unity, where the
/// fade layer's top stops -- and the curve over its gain where one drives
/// it; a box at unity with none of them has no envelope at all.
#[test]
fn a_boxs_envelope_is_its_fades_its_level_and_its_gain_curve() {
    let mut mt = from_props(&props(
        r#"{"tracks": ["one", "", 100, 1],
            "clips": ["a", "one", 0, 20000, 0, "", 0,
                      "b", "one", 30000, 1000, 0, "", 0],
            "layers": ["fade:a", "a", "fade", 0, 1],
            "points": ["fade:a", 0, 0, 1, 0, "fade:a", 480, 1, 1, 0,
                       "fade:a", 19040, 1, 1, 0, "fade:a", 20000, 0, 1, 0],
            "levels": ["a", 2.0]}"#,
    ));
    let a = mt.clips[0].clone();
    let env = mt
        .envelope_of(&a, &mt.gain_curves())
        .expect("a box with fades");
    assert_eq!(env.level, 2.0, "raised above the top the layer can draw");
    assert!(
        (env.fade(240.0) - 0.5).abs() < 1e-6,
        "half way into its fade"
    );
    assert_eq!(env.amp(10000.0), 2.0);
    let b = mt.clips[1].clone();
    assert!(
        mt.envelope_of(&b, &mt.gain_curves()).is_none(),
        "a box at unity draws its take"
    );
    // a curve over the box's gain stands in for its level
    assert!(mt.set(
        "layers",
        &serde_json::json!(["fade:a", "a", "fade", 0, 1, "g", "b", "gain", 0, 1])
    ));
    assert!(mt.set("targets", &serde_json::json!(["g", "gain"])));
    assert!(mt.set(
        "points",
        &serde_json::json!(["g", 0, 0.0, 1, 0, "g", 1000, 1.0, 1, 0])
    ));
    let env = mt.envelope_of(&b, &mt.gain_curves()).expect("a gain curve");
    assert!((env.amp(500.0) - 0.5).abs() < 1e-6);
}

/// **A box draws its fades**: a box given a quarter of its length to fade in
/// and to fade out paints more than the same box with none -- a veil and a
/// line at each end -- and a fade under a pixel is not drawn at all.
#[test]
fn a_box_paints_its_fades_and_none_under_a_pixel() {
    use clausters_gui_draw::draw::Draw;
    use clausters_gui_draw::paint::Mesh;
    use clausters_gui_draw::theme::Theme;
    let world = crate::host::world::World::default();
    let metrics = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 800.0, 200.0);
    let painted = |fades: &str| {
        let mt = from_props(&props(&format!(
            r#"{{"tracks": ["one", "", 100, 1],
                "clips": ["a", "one", 0, 48000, 0, "", -1],
                "layers": ["fade:a", "a", "fade", 0, 1],
                "points": {fades}}}"#
        )));
        let ctx = Ctx {
            world: &world,
            metrics: &metrics,
            rect,
            indent: 120.0,
            scale: 1.0,
            time: None,
            clip: None,
            focused: false,
            hovered: false,
            clock: 0.0,
            text_fit: 1.0,
            covered: 0.0,
            header: None,
        };
        let mut mesh = Mesh::new();
        let theme = Theme::default();
        mt.draw(&mut Draw::new(&mut mesh, &metrics, &theme), &ctx);
        mt.draw_over(&mut Draw::new(&mut mesh, &metrics, &theme), &ctx);
        mesh.vertex_count()
    };
    let trapezoid = |fade_in: f64, fade_out: f64| {
        format!(
            r#"["fade:a", 0, 0, 4, 0, "fade:a", {fade_in}, 1, 1, 0,
                "fade:a", {}, 1, 1, 0, "fade:a", 48000, 0, 1, 0]"#,
            48000.0 - fade_out
        )
    };
    let plain = painted(&trapezoid(0.0, 0.0));
    let faded = painted(&trapezoid(12000.0, 12000.0));
    assert!(
        faded >= plain + 2 * 12,
        "two traced segments, veiled: {plain} -> {faded}"
    );
    // Under a pixel there is no veil: what is left is the curve's own line,
    // which gains a segment where a fade of one frame breaks it.
    let tiny = painted(&trapezoid(1.0, 1.0));
    assert!(
        tiny < plain + 12,
        "a fade under a pixel veils nothing: {plain} -> {tiny}"
    );
}

/// **A box's fade corner and its flat top are handles**: a press on the
/// corner of its fade envelope's top, or on the top between the corners
/// (the region's level), takes the `fade:` layer, not the box under it; a
/// press below the top is the box's.
#[test]
fn a_fade_corner_and_the_flat_top_are_the_fade_layer_s() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    let mt = from_props(&props(
        r#"{"tracks": ["noise", "", 100, 1],
            "clips": ["a", "noise", 0, 500, 0, "", 0],
            "layers": ["fade:a", "a", "fade", 0, 1],
            "points": ["fade:a", 0, 0, 4, 0, "fade:a", 100, 1, 1, 0,
                       "fade:a", 400, 1, 4, 0, "fade:a", 500, 0, 1, 0]}"#,
    ));
    let time = mt_time(500.0);
    let drawn = mt.curves_on_screen(rect, 100.0, &m, time);
    let (_, layer, _) = drawn
        .iter()
        .find(|(n, ..)| *n == "fade:a")
        .expect("the fade layer is drawn");
    let x = |t: f64| layer.x as f64 + t / 500.0 * layer.w as f64;
    let input = Input {
        time,
        ..input(&m, rect, 1000.0)
    };
    assert_eq!(
        mt.curve_at((x(100.0), layer.y as f64 + 1.0), &input)
            .as_deref(),
        Some("fade:a"),
        "the corner of the fade in"
    );
    assert_eq!(
        mt.curve_at((x(250.0), layer.y as f64 + 1.0), &input)
            .as_deref(),
        Some("fade:a"),
        "the flat top, the level"
    );
    assert_eq!(
        mt.curve_at((x(250.0), (layer.y + layer.h / 2.0) as f64), &input),
        None,
        "below it, the box"
    );
}

/// **A scrolled stack's meters stay inside it too**: tall tracks scrolled
/// down, and the live layer -- the meters, which move every frame and are
/// drawn over everything else -- paints nothing above or below the stack's
/// rectangle.
#[test]
fn a_scrolled_stacks_meters_paint_inside_its_own_rect() {
    use clausters_gui_draw::draw::Draw;
    use clausters_gui_draw::paint::Mesh;
    use clausters_gui_draw::theme::Theme;
    let mut mt = from_props(&props(
        r#"{"tracks": ["one", "", 300, 1, "two", "", 300, 1,
                       "three", "", 300, 1],
            "clips": [],
            "meters": ["one", 100, -1, 2, "two", 110, -1, 2, "three", 120, -1, 2]}"#,
    ));
    mt.scroll = 450.0;
    let world = crate::host::world::World::default();
    let metrics = Metrics::default();
    let rect = Rect::new(0.0, 100.0, 800.0, 200.0);
    let ctx = Ctx {
        world: &world,
        metrics: &metrics,
        rect,
        indent: 120.0,
        scale: 1.0,
        time: None,
        clip: None,
        focused: false,
        hovered: false,
        clock: 0.0,
        text_fit: 1.0,
        covered: 0.0,
        header: None,
    };
    let mut mesh = Mesh::new();
    let theme = Theme::default();
    mt.draw_live(&mut Draw::new(&mut mesh, &metrics, &theme), &ctx);
    let drawn = mesh.extent().expect("the meters drew");
    assert!(
        drawn.y >= rect.y - 0.5,
        "drawn from {} above the stack at {}",
        drawn.y,
        rect.y
    );
    assert!(
        drawn.y + drawn.h <= rect.y + rect.h + 0.5,
        "drawn to {} below the stack's end at {}",
        drawn.y + drawn.h,
        rect.y + rect.h
    );
}

/// **A take drawn from its file is asked for by its list**, the key the host
/// named the list with, and what the disk answers reaches the body that named
/// it -- never a body made for a server buffer of that number. A body the
/// host has not named yet asks for nothing.
#[test]
fn a_listed_take_is_asked_for_by_its_list_and_its_summary_reaches_its_body() {
    let mut mt = from_props(&props(
        r#"{"tracks": ["one", "", 100, 1],
            "clips": ["a", "one", 0, 1000, 0, "", 1],
            "lists": {"1": {"channels": 1, "sample_rate": 48000.0, "parts": [
                {"path": "/nowhere.wav", "start": 0, "frames": 1000,
                 "source_channels": 1, "source_frames": 1000, "source_rate": 48000.0}]}}}"#,
    ));
    assert!(mt.needs().takes.is_empty(), "unnamed, it asks for nothing");
    for body in mt.secondary_samples() {
        assert!(body.name_list(-7));
    }
    assert_eq!(mt.needs().takes, vec![-7], "asked for by its list");
    mt.bulk_of(
        -7,
        Loaded::Raw {
            samples: vec![0.25; 1000],
            channels: 1,
        },
    );
    assert_eq!(mt.takes.len(), 1, "no body made for a buffer -7");
    assert!(
        mt.takes[&1].sample_shape().is_some(),
        "the take's own body holds what was read"
    );
}

/// **The View menu draws a box of samples as either of the audio editor's
/// pictures of its take**: setting `view` makes each take's body again in
/// it, keeping the key the host gave its list, and each box's view with it
/// -- a spectrogram of a list starting with no tile, under the box's key.
#[test]
fn a_box_turns_from_its_waveform_to_its_spectrogram_keeping_its_take() {
    use crate::host::widget::element::{SlotFill, SlotKind};
    let mut mt = from_props(&props(
        r#"{"tracks": ["one", "", 100, 1],
            "clips": ["a", "one", 0, 1000, 0, "", 1],
            "lists": {"1": {"channels": 1, "sample_rate": 48000.0, "parts": [
                {"path": "/take.wav", "start": 0, "frames": 1000,
                 "source_channels": 1, "source_frames": 1000, "source_rate": 48000.0}]}}}"#,
    ));
    for body in mt.secondary_samples() {
        assert!(body.name_list(-7));
    }
    let key = mt.views["a"].key;
    mt.fills();
    assert!(matches!(
        mt.picture_slot(key),
        Some(SlotKind::Geometry { .. })
    ));
    assert!(mt.set("view", &Value::from("spectrogram")));
    assert!(matches!(
        mt.picture_slot(key),
        Some(SlotKind::Texture { .. })
    ));
    assert_eq!(mt.views["a"].key, key, "the same box, the same picture");
    assert_eq!(
        mt.picture(key).and_then(|p| p.source_buffer()),
        Some(-7),
        "the list keeps the key the host gave it"
    );
    let fills = mt.fills();
    assert!(
        fills.iter().any(|(k, f)| *k == key
            && matches!(f, SlotFill::Tiles { batch, .. } if batch.tiles.is_empty())),
        "the box's spectrogram is begun"
    );
    assert!(
        mt.fills()
            .iter()
            .all(|(_, f)| !matches!(f, SlotFill::Tiles { .. })),
        "once"
    );
    assert!(mt.set("view", &Value::from("trace")));
    assert!(matches!(
        mt.picture_slot(key),
        Some(SlotKind::Geometry { .. })
    ));
}

/// **Each picture of a take is read once, however often the view is
/// turned**: the summary read for the waveform and the tiles in the slot of
/// the spectrogram are what turning back draws, with nothing asked and no
/// spectrogram begun again -- until the take is another list.
#[test]
fn turning_the_view_back_asks_for_nothing_it_had_read() {
    use crate::host::widget::element::SlotFill;
    let list = |path: &str| {
        format!(
            r#"{{"1": {{"channels": 1, "sample_rate": 48000.0, "parts": [
                {{"path": "{path}", "start": 0, "frames": 1000,
                 "source_channels": 1, "source_frames": 1000, "source_rate": 48000.0}}]}}}}"#
        )
    };
    let mut mt = from_props(&props(&format!(
        r#"{{"tracks": ["one", "", 100, 1],
            "clips": ["a", "one", 0, 1000, 0, "", 1], "lists": {}}}"#,
        list("/take.wav")
    )));
    let read = |mt: &mut Multitrack, key: i32| {
        for body in mt.secondary_samples() {
            if body.source_buffer().is_none() {
                assert!(body.name_list(key));
            }
        }
        let asked = mt.ask_takes(false);
        for bufnum in &asked {
            mt.bulk_of(
                *bufnum,
                Loaded::Raw {
                    samples: vec![0.25; 1000],
                    channels: 1,
                },
            );
        }
        let begun = mt.fills();
        let begun = begun
            .iter()
            .filter(|(_, f)| matches!(f, SlotFill::Tiles { .. }))
            .count();
        (asked.len(), begun)
    };
    let turn = |mt: &mut Multitrack, view: &str| assert!(mt.set("view", &Value::from(view)));
    assert_eq!(read(&mut mt, -7), (1, 0), "the waveform's summary");
    turn(&mut mt, "spectrogram");
    assert_eq!(read(&mut mt, -7), (1, 1), "the spectrogram, begun");
    for _ in 0..2 {
        turn(&mut mt, "trace");
        assert_eq!(read(&mut mt, -7), (0, 0), "the summary is at hand");
        assert!(mt.takes[&1].sample_shape().is_some());
        turn(&mut mt, "spectrogram");
        assert_eq!(read(&mut mt, -7), (0, 0), "and so are the tiles");
    }
    // another list under the same number is another take
    turn(&mut mt, "trace");
    assert!(mt.set("lists", &Value::from(list("/other.wav"))));
    assert_eq!(read(&mut mt, -8), (1, 0));
    turn(&mut mt, "spectrogram");
    assert_eq!(read(&mut mt, -8), (1, 1));
    // and a card that let go of the pictures has them begun again
    crate::host::widget::element::Slotted::slot_dropped(&mut mt);
    assert_eq!(read(&mut mt, -8).1, 1);
}

/// **A window composed again looks for each box's picture where it was
/// drawn**: the views keep their keys, whatever order the boxes come in
/// now, and begin their spectrograms over the same lists, which is what
/// finds the old ones.
#[test]
fn a_window_composed_again_keeps_the_keys_its_pictures_are_under() {
    use crate::host::widget::element::SlotFill;
    let build = |clips: &str| {
        let mut mt = from_props(&props(&format!(
            r#"{{"tracks": ["one", "", 100, 1], "view": "spectrogram", "keep_analysis": 1,
                "clips": [{clips}],
                "lists": {{"1": {{"channels": 1, "sample_rate": 48000.0, "parts": [
                    {{"path": "/take.wav", "start": 0, "frames": 1000,
                     "source_channels": 1, "source_frames": 1000, "source_rate": 48000.0}}]}}}}}}"#
        )));
        for body in mt.secondary_samples() {
            assert!(body.name_list(-7));
        }
        mt
    };
    let (a, b) = (
        r#""a", "one", 0, 400, 0, "", 1"#,
        r#""b", "one", 500, 400, 0, "", 1"#,
    );
    let begun = |mt: &mut Multitrack| {
        let mut lists = Vec::new();
        for (key, fill) in mt.fills() {
            if let SlotFill::Tiles { of, .. } = fill {
                lists.push((key, of));
            }
        }
        lists.sort_by_key(|(key, _)| *key);
        lists
    };
    let mut was = build(&format!("{a}, {b}"));
    let drawn = begun(&mut was);
    assert_eq!(drawn.len(), 2);
    let mut now = build(&format!(r#"{b}, "c", "one", 950, 40, 0, "", 1, {a}"#));
    now.carry_resolved(&was);
    assert_eq!(now.views["a"].key, was.views["a"].key);
    assert_eq!(now.views["b"].key, was.views["b"].key);
    assert!(!was.views.values().any(|v| v.key == now.views["c"].key));
    let again = begun(&mut now);
    for (key, of) in &drawn {
        assert!(again.contains(&(*key, of.clone())), "the same picture");
    }
}

/// **A box is drawn again only when what it is drawn from moves**: a frame
/// drawn from the kept boxes is the frame a fresh element draws in one pass,
/// a rect of it is drawn from them cut, and a box moved by a set is the one
/// box drawn again: its neighbours on the track and the boxes of the other
/// tracks are copied.
#[test]
fn a_moved_box_is_the_one_box_drawn_again() {
    use clausters_gui_draw::draw::Draw;
    use clausters_gui_draw::paint::Mesh;
    use clausters_gui_draw::theme::Theme;
    let world = crate::host::world::World::default();
    let metrics = Metrics::default();
    let theme = Theme::default();
    let ctx = Ctx {
        world: &world,
        metrics: &metrics,
        rect: Rect::new(0.0, 0.0, 800.0, 300.0),
        indent: 120.0,
        scale: 1.0,
        time: None,
        clip: None,
        focused: false,
        hovered: false,
        clock: 0.0,
        text_fit: 1.0,
        covered: 0.0,
        header: None,
    };
    let clips = |second: i64| {
        format!(
            r#"["a", "one", 0, 24000, 0, "a", -1, "b", "one", {second}, 24000, 0, "b", -1,
               "c", "two", 80000, 24000, 0, "c", -1]"#
        )
    };
    let mt = from_props(&props(&format!(
        r#"{{"tracks": ["one", "", 100, 0, "two", "", 100, 0],
            "clips": {},
            "notes": ["a", 0, 6000, 60, 100, 0, "b", 3000, 6000, 64, 100, 0,
                      "c", 0, 12000, 67, 100, 0],
            "sample_rate": 48000}}"#,
        clips(48_000)
    )));
    let drawn = |mt: &Multitrack| {
        let mut mesh = Mesh::new();
        mt.draw(&mut Draw::new(&mut mesh, &metrics, &theme), &ctx);
        mesh
    };
    // The text's generation is the process's: another test that sends
    // outlines moves it, and every kept box is rightly drawn again. The counts
    // are read only while it stood.
    let generation = clausters_gui_draw::font::generation();
    let stood = || clausters_gui_draw::font::generation() == generation;
    let first = drawn(&mt);
    assert!(!stood() || mt.kept.drawn() == 3, "each box drawn once");
    let again = drawn(&mt);
    assert!(!stood() || mt.kept.drawn() == 3, "and copied after");
    assert!(!stood() || again.near(&first, 0.0));
    assert!(again.near(&drawn(&mt.clone()), 0.0), "the single pass");
    // a rect of the window drawn again copies the boxes it meets, cut
    let mut cut = Mesh::new();
    let rect = Rect::new(150.0, 0.0, 200.0, 300.0);
    let narrow = Ctx {
        clip: Some(rect),
        ..ctx
    };
    cut.set_clip(Some(rect));
    mt.draw(&mut Draw::new(&mut cut, &metrics, &theme), &narrow);
    assert!(!stood() || mt.kept.drawn() == 3, "copied cut into a rect");
    assert!(!cut.is_empty() && cut.positions().all(|(x, _)| (150.0..=350.0).contains(&x)));
    let mut mt = mt;
    // inside the axis, which the last box's end bounds and this one does not
    assert!(mt.set("clips", &serde_json::from_str(&clips(40_000)).unwrap()));
    let moved = drawn(&mt);
    assert!(!stood() || mt.kept.drawn() == 4, "the moved box alone");
    assert!(moved.near(&drawn(&mt.clone()), 0.0), "the single pass");
    assert!(!moved.near(&first, 0.0), "and it moved");
    // new contents are every box's
    assert!(
        mt.set(
            "notes",
            &serde_json::from_str(
                r#"["a", 0, 6000, 61, 100, 0, "b", 3000, 6000, 64, 100, 0,
                "c", 0, 12000, 67, 100, 0]"#
            )
            .unwrap()
        )
    );
    drawn(&mt);
    assert!(
        !stood() || mt.kept.drawn() == 7,
        "new contents are every box's"
    );
}

/// **An owner that follows the hand is told the boxes held**, once each
/// time they change, by their names; a hold set from outside is its own and
/// is not told back.
#[test]
fn the_boxes_held_are_told_to_an_owner_that_follows_them() {
    let mut mt = multitrack();
    mt.selected = vec![1];
    assert!(mt.take_marks().is_empty(), "not asked to tell");
    assert!(mt.set("tell_marks", &Value::from(1)));
    let name = OscType::String(mt.clips[1].name.clone());
    assert_eq!(
        mt.take_marks(),
        vec![
            vec![OscType::String("marked".into()), name],
            vec![OscType::String("tracks_marked".into())]
        ]
    );
    assert!(mt.take_marks().is_empty(), "said once");
    let first = mt.clips[0].name.clone();
    assert!(mt.set("selected", &Value::from(format!("[\"{first}\"]"))));
    assert!(mt.take_marks().is_empty(), "the owner's own hold");

    // **a window composed again keeps what the hand held**: the owner states
    // it, and its own hold is not told back
    let track = mt.tracks[0].name.clone();
    let mut again = from_props(&props(&format!(
        r#"{{"tracks": ["{track}", "", 100, 1],
            "clips": ["{first}", "{track}", 0, 500, 0, "", 0],
            "tell_marks": 1, "selected": ["{first}"], "held_tracks": ["{track}"]}}"#
    )));
    assert_eq!(again.held_names(), [first]);
    assert_eq!(again.held_track_names(), [track]);
    assert!(again.take_marks().is_empty(), "nothing told back");
}

/// **A track added after a fit is seen whole once its owner has answered**:
/// under the name and the height the answer gives it, it is the one the hand
/// made, held and as tall as the rest.
#[test]
fn a_track_added_after_a_fit_is_seen_whole_once_answered() {
    let m = Metrics::default();
    let rows = |names: &[&str]| -> Value {
        let row = |n: &&str| [Value::from(*n), "".into(), 96.into(), 1.into()];
        names.iter().flat_map(row).collect()
    };
    let mut mt = from_props(&props(r#"{"tracks": [], "clips": [], "tell_marks": 1}"#));
    let names = ["1", "2", "3", "4", "5", "6", "7", "8", "9"];
    mt.set("tracks", &rows(&names));
    mt.seen.set((300.0, 1.0));
    mt.drawn_h.set(300.0);
    assert!(mt.fit_heights());
    mt.take_marks();
    mt.add_track(names.len());
    mt.take_marks();
    let answered = [&names[..], &["42"]].concat();
    assert!(mt.set("tracks", &rows(&answered)));
    assert_eq!(mt.tracks[9].height, mt.tracks[0].height);
    let foot = mt.stack(&m).content_height();
    assert!(
        (mt.scroll + 300.0 - foot).abs() < 0.5,
        "{} of {foot}",
        mt.scroll
    );
    assert_eq!(
        (mt.track, mt.held_track_names()),
        (Some(9), vec!["42".to_string()])
    );
    let told = ["tracks_marked", "42"].map(|s| OscType::String(s.into()));
    assert_eq!(mt.take_marks(), [told.to_vec()]);
    // a track of its owner's own is nobody's
    mt.set("tracks", &rows(&[&answered[..], &["50"]].concat()));
    assert_eq!(mt.held_track_names(), ["42"]);
}

/// **A box of a color of its own** is read from the `colors` pairs; one
/// that does not parse is drawn in the theme's.
#[test]
fn a_box_takes_the_color_its_region_states() {
    let mut mt = multitrack();
    let (a, b) = (mt.clips[0].name.clone(), mt.clips[1].name.clone());
    let pairs = format!("[\"{a}\", \"#336699\", \"{b}\", \"blue-ish\"]");
    assert!(mt.set("colors", &Value::from(pairs)));
    assert_eq!(
        mt.colors.get(&a).copied(),
        clausters_gui_draw::theme::Tint::parse("#336699")
    );
    assert!(!mt.colors.contains_key(&b));
}

/// **With no box held, a copy, a cut and a delete are the time range's**,
/// whatever track is held, and the owner is asked; with neither, a copy is
/// nothing and a delete is the track's.
#[test]
fn with_no_box_held_the_verbs_ask_for_the_range() {
    let mut mt = multitrack();
    let mut clip = crate::host::clipboard::Clip::default();
    let mut key = |mt: &mut Multitrack, verb, range| {
        let mut input = crate::host::widget::element::KeyInput {
            mods: Default::default(),
            clipboard: &mut clip,
            cursor: None,
            range,
            now_ms: 0.0,
        };
        mt.verb(verb, &mut input).map(|e| e.into_messages())
    };
    assert_eq!(key(&mut mt, Verb::Copy, None), None, "no range, no box");
    mt.track = Some(0);
    mt.held_tracks = vec![mt.tracks[0].name.clone()];
    let tracks = mt.tracks.len();
    for (verb, tag) in [
        (Verb::Copy, "copy"),
        (Verb::Cut, "cut"),
        (Verb::Delete, "delete"),
    ] {
        assert_eq!(
            key(&mut mt, verb, Some((100.0, 50.0))),
            Some(vec![vec![OscType::String(tag.into())]]),
        );
    }
    assert_eq!(mt.tracks.len(), tracks, "the track held stays");
    key(&mut mt, Verb::Delete, None).expect("the track's");
    assert_eq!(mt.tracks.len(), tracks - 1);
    // **and none is held after**, so another takes nothing
    assert!(mt.held_track_names().is_empty() && mt.track.is_none());
    assert_eq!(key(&mut mt, Verb::Delete, None), None);
    assert_eq!(mt.tracks.len(), tracks - 1);
}

/// **A track let go with Ctrl is not in the hand**: its header is drawn as
/// any other, Delete takes nothing, and the one a verb acts on is one still
/// held.
#[test]
fn a_track_let_go_is_neither_drawn_held_nor_deleted() {
    use clausters_gui_draw::paint::Mesh;
    use clausters_gui_draw::theme::Theme;
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let mut mt = multitrack();
    let ctrl = Input {
        mods: Mods {
            ctrl: true,
            ..Mods::default()
        },
        ..input(&m, rect, 1000.0)
    };
    let header = |mt: &Multitrack, i: usize| {
        let at = mt.track_rects(rect, &m)[i];
        (f64::from(at.x + 4.0), f64::from(at.y + 2.0))
    };
    let world = crate::host::world::World::default();
    let drawn = |mt: &Multitrack| {
        let theme = Theme::default();
        let mut mesh = Mesh::new();
        let ctx = Ctx {
            world: &world,
            metrics: &m,
            rect,
            indent: 120.0,
            scale: 1.0,
            time: None,
            clip: None,
            focused: false,
            hovered: false,
            clock: 0.0,
            text_fit: 1.0,
            covered: 0.0,
            header: None,
        };
        mt.draw(&mut Draw::new(&mut mesh, &m, &theme), &ctx);
        mesh.colors_by_y().collect::<Vec<_>>()
    };
    let click = |mt: &mut Multitrack, i: usize| {
        let at = header(mt, i);
        mt.press(at, &ctrl);
        mt.release(at, true, &ctrl);
    };
    let plain = drawn(&mt);
    click(&mut mt, 0);
    assert_eq!(mt.track, Some(0));
    assert_ne!(drawn(&mt), plain, "a track held is drawn so");
    click(&mut mt, 1);
    click(&mut mt, 1);
    assert_eq!(mt.track, Some(0), "the one still held");
    click(&mut mt, 0);
    assert_eq!(mt.track, None);
    assert_eq!(drawn(&mt), plain, "as before it was held");
    assert!(mt.remove_track().is_none());
}

/// **A frozen track has its mark before its name** in its header, and no other
/// row has one; unfrozen, it is its name alone.
#[test]
fn a_frozen_track_is_marked_in_its_header() {
    let mut mt = multitrack();
    let labels =
        |mt: &Multitrack| -> Vec<String> { mt.tracks.iter().map(|t| mt.header_label(t)).collect() };
    let plain = labels(&mt);
    let name = mt.tracks[0].name.clone();
    mt.set("frozen", &serde_json::json!(name));
    let marked = labels(&mt);
    assert!(marked[0].ends_with(&format!(" {}", plain[0])), "{marked:?}");
    assert_eq!(marked[1..], plain[1..]);
    mt.set("frozen", &serde_json::json!(""));
    assert_eq!(labels(&mt), plain);
}

/// **A track never recorded onto is marked before its name**, beside the
/// frozen's mark where it has both.
#[test]
fn a_safe_track_is_marked_in_its_header() {
    let mut mt = multitrack();
    let labels =
        |mt: &Multitrack| -> Vec<String> { mt.tracks.iter().map(|t| mt.header_label(t)).collect() };
    let plain = labels(&mt);
    let name = serde_json::json!(mt.tracks[0].name.clone());
    mt.set("record_safe", &name);
    let safe = labels(&mt);
    assert!(safe[0].ends_with(&format!(" {}", plain[0])), "{safe:?}");
    assert_eq!(safe[1..], plain[1..]);
    mt.set("frozen", &name);
    assert!(labels(&mt)[0].len() > safe[0].len(), "both marks");
    mt.set("frozen", &serde_json::json!(""));
    mt.set("record_safe", &serde_json::json!(""));
    assert_eq!(labels(&mt), plain);
}

/// **Freeze and Unfreeze are a track's menu's**, offered when the owner
/// says which tracks are frozen: Freeze on a track that plays something
/// and is not frozen, Unfreeze on one that is, both on a group holding one
/// of each; a pick asks the owner by the track's name, since freezing is a
/// render and the pick states nothing of its own.
#[test]
fn freeze_and_unfreeze_are_offered_by_a_track_s_menu() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    let tracks = r#""tracks": ["g", "", 96, 0,
                               "10", "a", 96, 0,
                               "11", "b", 96, 0]"#;
    let clips = r#""clips": ["r1", "10", 0, 500, 0, "", 0, "r2", "11", 0, 500, 0, "", 0]"#;
    let folders = r#""folders": ["10", "g", "11", "g"], "folder_sums": ["g", 1]"#;
    let inp = Input {
        indent: 200.0,
        ..input(&m, rect, 1000.0)
    };
    let verbs = |mt: &Multitrack, i: usize| -> Vec<String> {
        let at = mt.track_rects(rect, &m)[i];
        mt.context_at((150.0, f64::from(at.y) + 2.0), &inp)
            .iter()
            .filter_map(|e| e.verb.clone())
            .filter(|v| v.contains("freeze"))
            .collect()
    };
    let bare = from_props(&props(&format!("{{{tracks}, {clips}, {folders}}}")));
    assert!(verbs(&bare, 1).is_empty(), "not offered");
    let mut mt = from_props(&props(&format!(
        "{{{tracks}, {clips}, {folders}, \"frozen\": \"11\"}}"
    )));
    assert_eq!(verbs(&mt, 1), ["freeze:10"]);
    assert_eq!(verbs(&mt, 2), ["unfreeze:11"]);
    assert_eq!(verbs(&mt, 0), ["freeze:g", "unfreeze:g"], "the group's");
    // over one of the tracks held, of all of them, as Delete is
    mt.held_tracks = ["10", "11"].map(String::from).into_iter().collect();
    assert_eq!(verbs(&mt, 1), ["freeze:10,11", "unfreeze:10,11"]);
    assert_eq!(verbs(&mt, 0), ["freeze:g", "unfreeze:g"], "not one held");
    let picked = mt.commanded("freeze:10,11").expect("taken");
    assert_eq!(
        picked.into_messages()[0].len(),
        3,
        "the verb and each track"
    );
    // the same words with no track are the window's, over the tracks held,
    // and so is every verb of the window's but the view's own
    let own = [
        "add_track",
        "add_notes_track",
        "add_notes",
        "compact_tracks",
        "reset_heights",
        "import_audio",
        "import_midi",
    ];
    for verb in clausters_editing::verbs::WINDOW {
        if !own.contains(&verb.name) {
            assert!(mt.commanded(verb.name).is_none(), "{}", verb.name);
        }
    }
    assert_eq!(
        mt.commanded("unfreeze:11").expect("taken").into_messages(),
        vec![vec![
            OscType::String("unfreeze".into()),
            OscType::String("11".into())
        ]]
    );
}

/// **Ctrl on an edge stretches**: the box takes the new length, its window
/// stays where it began, its picture's rate scales so it fills the box, and
/// the owner is told which box now fills which span -- a stretch is stated,
/// since a box whose edge moved over the same window reads as a trim.
#[test]
fn ctrl_on_an_edge_stretches_the_box() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let len = 1000.0;
    let mut mt = multitrack();
    let mut held = input(&m, rect, len);
    held.mods.ctrl = true;
    let edge = xy(&mt, &m, rect, 500.0, len, 0);
    let pulled = xy(&mt, &m, rect, 750.0, len, 0);
    assert_eq!(mt.pointer_at(edge, &held), Some(Pointer::Stretch));
    assert!(matches!(mt.press(edge, &held), Claim::Take(_)));
    mt.drag(pulled, &held);
    assert_eq!(mt.held_pointer(&held), Some(Pointer::Stretch));
    let stated = mt.release(pulled, true, &held);
    let args = stated.into_messages().remove(0);
    assert_eq!(args[0], OscType::String("stretch".into()));
    assert_eq!(args[1], OscType::String("a".into()));
    let OscType::Double(dur) = args[3] else {
        panic!("a length");
    };
    assert!(dur > 700.0, "it got longer past what a trim allows: {dur}");
    assert_eq!(mt.clips[0].place.start, 0.0, "the window did not slide");
    let rate = mt.rate_of("a");
    assert!(
        (rate - 500.0 / dur).abs() < 1e-9,
        "its picture fills it: {rate}"
    );
}

/// **A folded folder hides the tracks it holds, at any depth, and reports
/// them as they are**: they take no row and none of their boxes is drawn,
/// the tracks under them move up, and a report of the rows still names
/// every track. The folder's nesting column offers the fold toggle when the
/// owner says which folders are folded, and a press asks the owner by name.
#[test]
fn a_folded_folder_hides_its_tracks_and_reports_them() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 600.0);
    let tracks = r#""tracks": ["10", "f", 96, 0,
                               "11", "a", 96, 0,
                               "12", "b", 96, 0,
                               "13", "c", 96, 0]"#;
    let clips = r#""clips": ["r1", "12", 0, 500, 0, "", 0]"#;
    let folders = r#""folders": ["11", "10", "12", "11"]"#;
    let open = from_props(&props(&format!(
        "{{{tracks}, {clips}, {folders}, \"folded\": \"\"}}"
    )));
    let folds = |mt: &Multitrack| -> Vec<Option<usize>> {
        let cols = mt.columns(rect, &m);
        (0..4)
            .map(|i| {
                cols.iter()
                    .find(|c| c.track == i && c.fold.is_some())
                    .map(|c| c.track)
            })
            .collect()
    };
    assert_eq!(
        folds(&open),
        [Some(0), Some(1), None, None],
        "a track that holds none is no folder"
    );
    let rows = open.track_rects(rect, &m);
    assert!(rows.iter().all(|r| r.h > 0.0));
    assert_eq!(open.boxes_on_screen(rect, 0.0, &m, None).len(), 1);

    let mut mt = from_props(&props(&format!(
        "{{{tracks}, {clips}, {folders}, \"folded\": \"10\"}}"
    )));
    assert_eq!(folds(&mt)[0], Some(0), "the folded folder keeps its toggle");
    let folded = mt.track_rects(rect, &m);
    assert_eq!(folded[1].h, 0.0, "the folder's track");
    assert_eq!(folded[2].h, 0.0, "and the one inside it");
    assert_eq!(folded[3].y, rows[1].y, "the next track moves up");
    assert!(
        mt.boxes_on_screen(rect, 0.0, &m, None).is_empty(),
        "a hidden track's box is drawn nowhere"
    );
    let Value::Array(reported) = model::tracks_json(&mt.tracks) else {
        panic!("a report")
    };
    assert_eq!(reported.len(), 4 * 4, "every track is reported");

    let indent = mt.gutter(&m);
    let inp = Input {
        indent,
        ..input(&m, rect, 1000.0)
    };
    let cell = mt
        .columns(inp.rect, &m)
        .into_iter()
        .find(|c| c.track == 0)
        .and_then(|c| c.fold)
        .expect("the toggle");
    let Claim::Take(take) = mt.press(
        (
            f64::from(cell.x + cell.w / 2.0),
            f64::from(cell.y + cell.h / 2.0),
        ),
        &inp,
    ) else {
        panic!("the header takes it")
    };
    assert_eq!(
        take.events.into_messages()[0],
        vec![OscType::String("fold".into()), OscType::String("10".into())]
    );
    assert!(mt.set("folded", &Value::from("")));
    assert!(
        mt.track_rects(rect, &m).iter().all(|r| r.h > 0.0),
        "unfolded"
    );
    // **a track out of sight is left out as one folded away is**, and is
    // still reported
    assert!(mt.set("tracks_hidden", &Value::from("11 12")));
    let hidden = mt.track_rects(rect, &m);
    assert_eq!((hidden[1].h, hidden[2].h), (0.0, 0.0));
    assert!(hidden[0].h > 0.0 && hidden[3].y == rows[1].y);
    assert!(mt.boxes_on_screen(rect, 0.0, &m, None).is_empty());
    assert_eq!(model::tracks_json(&mt.tracks).as_array().unwrap().len(), 16);
}

/// **A row resized resizes the rows that share its height**: the tracks a
/// group names in `heights`, and no other.
#[test]
fn a_row_resized_resizes_its_group() {
    let tracks = r#""tracks": ["10", "a", 96, 0,
                               "11", "b", 96, 0,
                               "12", "c", 96, 0]"#;
    let mut mt = from_props(&props(&format!(
        "{{{tracks}, \"clips\": [], \"heights\": [\"10\", \"50\", \"12\", \"50\"]}}"
    )));
    mt.size_track(0, 150.0);
    let heights: Vec<f32> = mt.tracks.iter().map(|t| t.height).collect();
    assert_eq!(heights, [150.0, 96.0, 150.0]);
    mt.size_track(1, 60.0);
    let heights: Vec<f32> = mt.tracks.iter().map(|t| t.height).collect();
    assert_eq!(heights, [150.0, 60.0, 150.0], "a track in no group alone");
}

/// **A curve's regions are read by the curve's name**, each a span in
/// timeline samples, an empty one dropped; set again, they are the ones
/// there are.
#[test]
fn a_curve_s_regions_are_read_by_its_name() {
    let mut mt = from_props(&props(
        r#"{"tracks": ["10", "a", 96, 0], "clips": [],
            "curve_regions": ["70", 100, 200, "swell", "70", 300, 300, "none",
                              "71", 0, 50, ""]}"#,
    ));
    assert_eq!(mt.curve_regions["70"].len(), 1);
    assert_eq!(mt.curve_regions["70"][0].label, "swell");
    assert_eq!(mt.curve_regions["71"][0].end, 50.0);
    assert!(mt.apply_prop("curve_regions", &serde_json::json!([])));
    assert!(mt.curve_regions.is_empty());
}

/// **A track's take lanes shown are rows under it**, before the next track,
/// with their boxes drawn on them and never reported as the track's; the
/// header offers the lanes' toggle on a track that holds some, and a press
/// asks the owner by name. A sweep over a lane reports the span to promote,
/// its ends pulled onto the lane's box edges; a click on a box of a lane
/// reports the box's span; neither holds a box.
#[test]
fn a_track_s_take_lanes_are_rows_a_sweep_promotes_from() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 800.0);
    let len = 1000.0;
    let body = |extra: &str| {
        from_props(&props(&format!(
            r#"{{"tracks": ["10", "a", 96, 0, "20", "b", 96, 0],
                "clips": ["r1", "10", 0, 500, 0, "", -1, "r2", "20", 0, 500, 0, "", -1],
                "lanes": ["31", "10", "take 2", 48, "32", "10", "take 3", 48],
                "lane_clips": ["r5", "31", 200, 200, 0, "", -1, "r6", "32", 0, 300, 0, "", -1],
                {extra}}}"#
        )))
    };
    let mut mt = body(r#""lanes_shown": "10""#);
    let tracks = mt.track_rects(rect, &m);
    let lanes = mt.lane_rects(rect, &m);
    assert_eq!(lanes[0].y, tracks[0].y + tracks[0].h + mt.gap, "under it");
    assert_eq!(lanes[0].h, 48.0);
    assert_eq!(
        tracks[1].y,
        lanes[1].y + lanes[1].h + mt.gap,
        "before the next track"
    );
    assert_eq!(mt.header(&mt.tracks[0], 0.0).lanes, Some(true), "lit");
    assert_eq!(
        mt.header(&mt.tracks[1], 0.0).lanes,
        None,
        "a track with one lane offers none"
    );
    assert_eq!(mt.boxes_on_screen(rect, 0.0, &m, None).len(), 4);
    let Value::Array(reported) = model::clips_json(&mt.clips) else {
        panic!("a report")
    };
    assert_eq!(reported.len(), 2 * 7, "a lane's boxes are not the track's");

    let inp = input(&m, rect, len);
    let x = |t: f64| {
        let b = track::track_body(rect, false, 100.0, &m);
        f64::from(b.x) + t / len * f64::from(b.w)
    };
    let mid = |r: Rect| f64::from(r.y + r.h / 2.0);
    // with an effect on a track, a press where there is no box is a press on
    // no box: the lanes' boxes have no switch of the effects to be under it
    mt.set("effects", &serde_json::json!(["20", 1]));
    assert_eq!(mt.effects_switch_at((x(900.0), mid(tracks[0])), &inp), None);
    // the hand over a take a click chooses, the beam beside it
    let over = |t: f64| mt.pointer_at((x(t), mid(lanes[0])), &inp);
    assert_eq!(over(300.0), Some(Pointer::Hand));
    assert_eq!(over(700.0), Some(Pointer::Text));
    mt.press((x(900.0), mid(tracks[0])), &inp);
    // a sweep over the first lane, let go near its box's end
    assert!(matches!(
        mt.press((x(100.0), mid(lanes[0])), &inp),
        Claim::Take(_)
    ));
    mt.drag((x(395.0), mid(lanes[0])), &inp);
    let swept = mt
        .release((x(395.0), mid(lanes[0])), true, &inp)
        .into_messages();
    assert_eq!(
        swept[0],
        vec![
            OscType::String("promote".into()),
            OscType::String("31".into()),
            OscType::Double(100.0),
            OscType::Double(400.0),
        ],
        "pulled onto the box's end"
    );
    // one begun just inside its box, from its start
    mt.press((x(203.0), mid(lanes[0])), &inp);
    mt.drag((x(250.0), mid(lanes[0])), &inp);
    mt.drag((x(300.0), mid(lanes[0])), &inp);
    let swept = mt
        .release((x(300.0), mid(lanes[0])), true, &inp)
        .into_messages();
    assert_eq!(
        swept[0][2..],
        [OscType::Double(200.0), OscType::Double(300.0)]
    );
    assert!(mt.selected.is_empty(), "no box is held");
    // a click on the second lane's box: its whole span
    mt.press((x(100.0), mid(lanes[1])), &inp);
    let clicked = mt
        .release((x(100.0), mid(lanes[1])), true, &inp)
        .into_messages();
    assert_eq!(
        clicked[0][1..],
        [
            OscType::String("32".into()),
            OscType::Double(0.0),
            OscType::Double(300.0),
        ]
    );
    // a click on bare lane promotes nothing
    mt.press((x(700.0), mid(lanes[1])), &inp);
    assert!(
        mt.release((x(700.0), mid(lanes[1])), true, &inp)
            .into_messages()
            .is_empty()
    );

    // the toggle asks the owner by the track's name
    let indent = mt.gutter(&m);
    let inp = Input {
        indent,
        ..input(&m, rect, len)
    };
    let band = crate::host::timeline::gutter_band(tracks[0], indent);
    let cell = track::header_parts(band, &mt.header(&mt.tracks[0], indent), &m)
        .lanes
        .expect("the toggle");
    let Claim::Take(take) = mt.press(
        (
            f64::from(cell.x + cell.w / 2.0),
            f64::from(cell.y + cell.h / 2.0),
        ),
        &inp,
    ) else {
        panic!("the header takes it")
    };
    assert_eq!(
        take.events.into_messages()[0],
        vec![
            OscType::String(clausters_apps::multitrack::editor::SHOW_LANES_VERB.into()),
            OscType::String("10".into())
        ]
    );

    // hidden, the lanes take no row and their boxes are drawn nowhere
    let hidden = body(r#""lanes_shown": """#);
    assert_eq!(
        hidden.track_rects(rect, &m)[1].y,
        tracks[0].y + tracks[0].h + hidden.gap
    );
    assert_eq!(hidden.boxes_on_screen(rect, 0.0, &m, None).len(), 2);
    assert_eq!(hidden.header(&hidden.tracks[0], 0.0).lanes, Some(false));
}

/// **A header offers what a recording needs of its track**: the arm toggle and
/// the monitor's switch, on a track that plays regions and no other, each asking
/// the owner by the track's name.
#[test]
fn a_header_arms_its_track_and_monitors_its_input() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    let mut mt = from_props(&props(
        r#"{"tracks": ["10", "a", 96, 0, "20", "b", 96, 0], "boxless": "20",
            "armed": "10", "monitors": ["10", "auto"], "recording": ["10", 100, -1]}"#,
    ));
    let indent = mt.gutter(&m);
    let header = mt.header(&mt.tracks[0], indent);
    assert_eq!(header.arm, Some(true));
    assert_eq!(header.monitor, Some(Monitor::Auto));
    assert_eq!(mt.header(&mt.tracks[1], indent).arm, None, "it plays a bus");
    assert_eq!(mt.recording, [("10".to_string(), 100.0, -1.0)]);
    let inp = Input {
        indent,
        ..input(&m, rect, 1000.0)
    };
    let band = crate::host::timeline::gutter_band(mt.track_rects(rect, &m)[0], indent);
    let parts = track::header_parts(band, &header, &m);
    for (cell, asked) in [(parts.arm, "arm"), (parts.monitor, "monitor")] {
        let cell = cell.expect("the control");
        let at = (
            f64::from(cell.x + cell.w / 2.0),
            f64::from(cell.y + cell.h / 2.0),
        );
        let Claim::Take(take) = mt.press(at, &inp) else {
            panic!("the header takes it")
        };
        assert_eq!(
            take.events.into_messages()[0],
            vec![OscType::String(asked.into()), OscType::String("10".into())]
        );
        mt.release(at, true, &inp);
    }
    // one that waits for its input is told from one that hears it
    mt.set("inputs_wait", &Value::from("10"));
    assert!(mt.header(&mt.tracks[0], indent).input_waits);
    assert!(!mt.header(&mt.tracks[1], indent).input_waits);
    // the owner's answer is what is drawn
    mt.set("armed", &Value::from(""));
    mt.set("recording", &Value::from(Vec::<Value>::new()));
    assert_eq!(mt.header(&mt.tracks[0], indent).arm, Some(false));
    assert!(mt.recording.is_empty());
}

/// **A held box is framed over everything drawn in it**: its fill alone says
/// so only where nothing covers it, and a color of its own, a long fade's
/// veil or a take's picture covers most of it.
#[test]
fn a_held_box_is_framed_over_its_contents() {
    use clausters_gui_draw::draw::Draw;
    use clausters_gui_draw::paint::Mesh;
    use clausters_gui_draw::theme::Theme;
    let world = crate::host::world::World::default();
    let metrics = Metrics::default();
    let ctx = Ctx {
        world: &world,
        metrics: &metrics,
        rect: Rect::new(0.0, 0.0, 1000.0, 200.0),
        indent: 0.0,
        scale: 1.0,
        time: Some(TimeSpace::of(
            View {
                start: 0.0,
                len: 1000.0,
            },
            1000.0,
        )),
        clip: None,
        focused: false,
        hovered: false,
        clock: 0.0,
        text_fit: 1.0,
        covered: 0.0,
        header: None,
    };
    let edge = |mt: &Multitrack| {
        let mut mesh = Mesh::new();
        let theme = Theme::default();
        mt.paint_over(&mut Draw::new(&mut mesh, &metrics, &theme), &ctx);
        mesh.colors_by_y()
            .filter(|(_, c)| *c == theme.selected_edge)
            .count()
    };
    let mut mt = multitrack();
    assert_eq!(edge(&mt), 0, "nothing held, no frame");
    mt.selected = vec![0];
    assert!(edge(&mt) > 0, "the held box is framed");
}

/// **Zoom to Fit fits the tracks to the height they were drawn in**: the
/// whole stack in view, each track as tall as that shares out, and never
/// below a track's floor.
#[test]
fn zoom_to_fit_fits_the_tracks_to_the_height_drawn() {
    let mut mt = multitrack();
    assert!(!mt.fit_rows(), "not drawn yet: nothing to fit to");
    mt.scroll = 30.0;
    mt.seen.set((600.0, 1.0));
    assert!(mt.fit_rows());
    let m = Metrics::default();
    let fitted = mt.stack(&m).content_height();
    assert!((fitted - 600.0).abs() < 1.0, "the stack fills it: {fitted}");
    assert_eq!(mt.scroll, 0.0, "from the top");
    mt.seen.set((10.0, 1.0));
    mt.fit_rows();
    assert!(
        mt.tracks.iter().all(|t| t.height == MIN_LANE_H),
        "never below the floor"
    );
}

/// **Zoom to Fit takes back what a zoom made of the automation rows**, which
/// it scales with the tracks: fitted again, the stack is as it was.
#[test]
fn zoom_to_fit_takes_back_a_zoom_of_the_automation_rows() {
    let mut mt = from_props(&props(
        r##"{"tracks": ["a", "", 100, 1, "b", "", 100, 1],
            "curves": ["5", "a", "gain", 0.0, 1.0, 40]}"##,
    ));
    let m = Metrics::default();
    mt.seen.set((400.0, 1.0));
    mt.drawn_h.set(400.0);
    mt.fit_rows();
    let heights = |mt: &Multitrack| (mt.tracks[0].height, mt.curves[0].height);
    let fitted = heights(&mt);
    Element::zoom_rows(&mut mt, 1.5, &m);
    assert!(heights(&mt).1 > fitted.1);
    mt.fit_rows();
    assert_eq!(heights(&mt), fitted);
}

/// **A zoom of the rows leaves what is worked on where it is**: the held
/// track where it is in view, and the middle of the view otherwise.
#[test]
fn a_zoom_of_the_rows_holds_the_track_in_hand_or_the_middle() {
    let mut mt = multitrack();
    for _ in 0..12 {
        mt.commanded("add_track").expect("added");
    }
    let m = Metrics::default();
    mt.drawn_h.set(300.0);
    mt.held_tracks = vec![mt.tracks[7].name.clone()];
    let middle = |mt: &Multitrack| mt.track_middle(mt.held_track().unwrap(), &m).unwrap();
    let of = |mt: &Multitrack| middle(mt) - mt.scroll;
    mt.scroll = middle(&mt) - 220.0;
    Element::zoom_rows(&mut mt, 1.4, &m);
    assert!((of(&mt) - 220.0).abs() < 1.0, "{}", of(&mt));
    // out of view, it is the middle that stays
    mt.scroll = 0.0;
    mt.scroll = middle(&mt) + 100.0;
    let whole = |mt: &Multitrack| mt.stack(&m).content_height();
    let middle = |mt: &Multitrack| (mt.scroll + 150.0) / whole(mt);
    let was = middle(&mt);
    Element::zoom_rows(&mut mt, 1.0 / 1.2, &m);
    assert!((middle(&mt) - was).abs() < 0.01);
}

/// **Ctrl and the wheel over the headers hold the row under the pointer**,
/// the same part of it, whichever track is in hand.
#[test]
fn the_wheel_zooms_the_rows_about_the_pointer() {
    let mut mt = multitrack();
    for _ in 0..12 {
        mt.commanded("add_track").expect("added");
    }
    let m = Metrics::default();
    let rect = Rect::new(0.0, 20.0, 600.0, 300.0);
    mt.drawn_h.set(rect.h);
    mt.held_tracks = vec![mt.tracks[1].name.clone()];
    mt.scroll = mt.track_middle(6, &m).unwrap() - 200.0;
    let inp = Input {
        mods: Mods {
            ctrl: true,
            ..Mods::default()
        },
        ..input(&m, rect, 1000.0)
    };
    let pointer = (10.0, 230.0);
    let under = |mt: &Multitrack| {
        let rows = mt.track_rects(rect, &m);
        let y = pointer.1 as f32;
        let i = (rows.iter().position(|r| (r.y..r.y + r.h).contains(&y))).unwrap();
        (i, (y - rows[i].y) / rows[i].h)
    };
    let was = under(&mt);
    assert_eq!(was.0, 6);
    for steps in [2.0, 1.0, -2.0] {
        mt.wheel(pointer, (0.0, steps), &inp).expect("taken");
        let now = under(&mt);
        assert!(
            now.0 == was.0 && (now.1 - was.1).abs() < 0.02,
            "{was:?} {now:?}"
        );
    }
}

/// **A folder that does not sum has no strip**: its header is its mute, its
/// solo and its fold; a press on it holds it with every track it holds; and
/// its menu, as every track's, offers the groups a track can go in, the one
/// it can come out of and a folder turned into a group, each reported to the
/// owner; the empty panel under the last track offers new ones.
#[test]
fn a_folder_with_no_strip_holds_its_tracks_and_its_menu_moves_them() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 330.0);
    let len = 1000.0;
    let mut mt = from_props(&props(
        r#"{"tracks": ["f", "Drums", 100, 1,
                       "noise", "", 100, 1,
                       "tone", "", 100, 1],
            "folders": ["noise", "f"],
            "folder_sums": ["f", 0, "e", 0],
            "folded": ""}"#,
    ));
    let folder = mt.header(&mt.tracks[0], 100.0);
    assert!(folder.dials.is_empty() && folder.curves.is_none() && folder.meters.is_empty());
    assert_eq!((folder.mute, folder.solo), (Some(false), Some(false)));
    let track = mt.header(&mt.tracks[1], 100.0);
    assert_eq!(track.dials.len(), 3, "a track keeps its strip");
    // summing, it has its strip
    mt.set("folder_sums", &serde_json::json!(["f", 1]));
    assert_eq!(mt.header(&mt.tracks[0], 100.0).dials.len(), 3);
    mt.set("folder_sums", &serde_json::json!(["f", 0]));

    // a press on the folder's header holds it alone, and what it holds is
    // drawn under it
    let inp = input(&m, rect, len);
    let at = mt.track_rects(rect, &Metrics::default());
    // right of the nesting band, on each track's own header
    let beside = |i: usize| (f64::from(rect.x) + 90.0, f64::from(at[i].y) + 2.0);
    mt.press(beside(0), &inp);
    mt.release(beside(0), true, &inp);
    assert_eq!(mt.held_tracks, ["f"]);
    assert!(mt.under_held("noise") && !mt.under_held("tone") && !mt.under_held("f"));
    let mut taken = mt.clone();
    taken.remove_track().expect("removed");
    let left: Vec<&str> = taken.tracks.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(left, ["tone"], "it goes with what it holds");

    // the menu over the third: into the folder; over the second: out of it
    let verbs = |entries: &[crate::host::menu::Entry]| -> Vec<String> {
        entries
            .iter()
            .flat_map(|e| {
                e.submenu()
                    .map(|s| s.iter().filter_map(|e| e.verb.clone()).collect::<Vec<_>>())
                    .unwrap_or_else(|| e.verb.clone().into_iter().collect())
            })
            .filter(|v| v.starts_with("set_folder") || v.starts_with("folder_sum"))
            .collect()
    };
    let menu = mt.context_at(beside(2), &inp);
    assert_eq!(verbs(&menu), ["set_folder:tone:f"]);
    let menu = mt.context_at(beside(1), &inp);
    assert_eq!(verbs(&menu), ["set_folder:noise:"], "out of its own");
    let menu = mt.context_at(beside(0), &inp);
    assert_eq!(verbs(&menu), ["folder_sum:f"], "a folder becomes a group");
    assert!(menu.iter().any(|e| e.label == "Convert to Group"));
    // **a menu is its item's**: a track's offers a new row above or below
    // it, and not the rows' heights, which are the empty panel's
    let labels = |entries: &[crate::host::menu::Entry]| -> Vec<String> {
        entries.iter().map(|e| e.label.clone()).collect()
    };
    assert!(!labels(&menu).iter().any(|l| l.contains("Heights")));
    assert_eq!(
        labels(&menu)[..5],
        [
            "Rename",
            "New Track",
            "New Track of Notes",
            "New Group",
            "New Folder"
        ]
    );
    let beside: Vec<String> = menu[3]
        .submenu()
        .expect("above and below")
        .iter()
        .filter_map(|e| e.verb.clone())
        .collect();
    assert_eq!(beside, ["beside:make_group:f:0", "beside:make_group:f:1"]);
    assert_eq!(
        mt.commanded("beside:make_group:f:1")
            .expect("taken")
            .into_messages(),
        vec![vec![
            OscType::String("make_group".into()),
            OscType::String("f".into()),
            OscType::Int(1),
        ]]
    );
    let under = (f64::from(rect.x) + 4.0, f64::from(at[2].y + at[2].h) + 10.0);
    assert_eq!(
        labels(&mt.context_at(under, &inp)),
        [
            "New Track",
            "New Track of Notes",
            "New Group",
            "New Folder",
            "",
            "Reset Track Heights",
            "Compact Tracks"
        ]
    );
    assert_eq!(
        mt.commanded("set_folder:tone:f")
            .expect("taken")
            .into_messages(),
        vec![vec![
            OscType::String("set_folder".into()),
            OscType::String("tone".into()),
            OscType::String("f".into()),
        ]]
    );
    assert_eq!(
        mt.commanded("folder_sum:f").expect("taken").into_messages(),
        vec![vec![
            OscType::String("folder_sum".into()),
            OscType::String("f".into()),
        ]]
    );
}

/// **A track that plays no regions takes no box**: a box dragged over a
/// bus track stops on the last row that plays, and goes on past it to one
/// that does; a carry of files over it marks nothing.
#[test]
fn a_box_lands_only_on_a_track_that_plays_regions() {
    use crate::host::widget::element::{Carry, Proxy};
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 330.0);
    let len = 1000.0;
    let three = || {
        from_props(&props(
            r#"{"tracks": ["noise", "", 100, 1,
                           "verb", "", 100, 1,
                           "tone", "", 100, 1],
                "clips": ["a", "noise", 0, 500, 0, "", 0],
                "boxless": "verb"}"#,
        ))
    };
    let mut mt = three();
    let from = xy(&mt, &m, rect, 250.0, len, 0);
    let over = xy(&mt, &m, rect, 250.0, len, 1);
    mt.press(from, &input(&m, rect, len));
    mt.drag(over, &input(&m, rect, len));
    mt.release(over, true, &input(&m, rect, len));
    assert_eq!(mt.clips[0].track, "noise", "the bus track took no box");

    let mut mt = three();
    let past = xy(&mt, &m, rect, 250.0, len, 2);
    mt.press(from, &input(&m, rect, len));
    mt.drag(over, &input(&m, rect, len));
    mt.drag(past, &input(&m, rect, len));
    mt.release(past, true, &input(&m, rect, len));
    assert_eq!(mt.clips[0].track, "tone", "past it, to a track that plays");

    let files = Carry::new("files", serde_json::json!(["/a.wav"]), Proxy::default());
    assert!(!mt.carried_over(&files, over, &input(&m, rect, len)));
    assert!(mt.carried_over(&files, past, &input(&m, rect, len)));
    // and the prop is set again, as every other
    assert!(mt.set("boxless", &Value::from("")));
    assert!(mt.carried_over(&files, over, &input(&m, rect, len)));
}

/// **A folder's row shows its tracks' boxes, and each is that box**: a
/// strip in its track's band, at its own time; a press holds that box
/// alone and a drag moves it in time on its own track; Ctrl adds another,
/// Shift takes the range; a folded folder is still read and edited, a
/// sweep across its row takes the boxes it crosses, and a group's row
/// draws the boxes as their samples.
#[test]
fn a_folder_s_row_shows_and_edits_what_its_tracks_hold() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 440.0);
    let len = 1000.0;
    let folder = || {
        from_props(&props(
            r#"{"tracks": ["f", "", 100, 1,
                           "a", "", 100, 1,
                           "b", "", 100, 1,
                           "c", "", 100, 1],
                "clips": ["x", "a", 0, 200, 0, "", 0,
                          "y", "b", 100, 200, 0, "", 0,
                          "z", "a", 600, 100, 0, "", 0,
                          "w", "c", 0, 100, 0, "", 0],
                "folders": ["a", "f", "b", "f"],
                "folder_sums": ["f", 0],
                "folded": ""}"#,
        ))
    };
    let names = |mt: &Multitrack| -> Vec<String> {
        let mut held: Vec<String> = mt
            .selected
            .iter()
            .map(|&i| mt.clips[i].name.clone())
            .collect();
        held.sort();
        held
    };
    let mut mt = folder();
    let inp = input(&m, rect, len);
    let shown: Vec<usize> = mt
        .summaries(rect, inp.indent, &m, inp.time)
        .iter()
        .map(|s| s.clip)
        .collect();
    assert_eq!(shown, vec![0, 1, 2], "every box of its tracks, none other");

    // the folder's row: its first band is a's, its second b's
    let at = mt.track_rects(rect, &m);
    let body = track::track_body(rect, false, 100.0, &m);
    let band = |t: f64, n: usize| {
        let x = f64::from(body.x) + t / len * f64::from(body.w);
        let inner_h = at[0].h - 4.0;
        (
            x,
            f64::from(at[0].y + 2.0 + inner_h / 4.0 + inner_h / 2.0 * n as f32),
        )
    };
    // a press on x's strip takes x alone, and a drag moves it in time
    let on_x = band(50.0, 0);
    assert!(matches!(mt.press(on_x, &inp), Claim::Take(_)));
    let later = (on_x.0 + 60.0, f64::from(at[3].y + 10.0));
    mt.drag(later, &inp);
    let msgs = mt.release(later, true, &inp).into_messages();
    assert_eq!(msgs[0][0], OscType::String("clips".into()));
    assert!(mt.clips[0].place.offset > 0.0, "moved in time");
    assert_eq!(mt.clips[0].track, "a", "on its own track");
    assert_eq!(mt.clips[1].place.offset, 100.0, "y stayed");
    // over y's span, in b's band: y; a click selects it alone
    let on_y = band(250.0, 1);
    mt.press(on_y, &inp);
    mt.release(on_y, true, &inp);
    assert_eq!(names(&mt), ["y"]);
    // Ctrl adds z, as on a box
    let ctrl = Input {
        mods: Mods {
            ctrl: true,
            ..Mods::default()
        },
        ..inp
    };
    let on_z = band(650.0, 0);
    mt.press(on_z, &ctrl);
    mt.release(on_z, true, &ctrl);
    assert_eq!(names(&mt), ["y", "z"]);

    // folded, its row still shows and moves what it holds
    assert!(mt.set("folded", &Value::from("f")));
    mt.selected.clear();
    let on_z = band(650.0, 0);
    let earlier = (on_z.0 - 30.0, on_z.1);
    mt.press(on_z, &inp);
    mt.drag(earlier, &inp);
    mt.release(earlier, true, &inp);
    assert!(mt.clips[2].place.offset < 600.0);
    assert!(mt.set("folded", &Value::from("")));

    // a sweep across the folder's row takes the boxes whose strips it
    // crosses: both bands', one band's, and none between the two
    mt.select_in(band(150.0, 0), band(400.0, 1), &inp);
    assert_eq!(names(&mt), ["x", "y"]);
    mt.select_in(band(150.0, 0), band(400.0, 0), &inp);
    assert_eq!(names(&mt), ["x"]);
    let between = (band(0.0, 0).1 + band(0.0, 1).1) / 2.0;
    mt.select_in(
        (band(150.0, 0).0, between),
        (band(400.0, 0).0, between),
        &inp,
    );
    assert!(names(&mt).is_empty(), "{:?}", names(&mt));
    mt.select_in(band(150.0, 0), band(400.0, 1), &inp);

    // drawn: a strip held says so, and a group draws none (its boxes are
    // their samples, in the views' slots)
    use clausters_gui_draw::draw::Draw;
    use clausters_gui_draw::paint::Mesh;
    use clausters_gui_draw::theme::Theme;
    let world = crate::host::world::World::default();
    let ctx = Ctx {
        world: &world,
        metrics: &m,
        rect,
        indent: 100.0,
        scale: 1.0,
        time: Some(TimeSpace::of(View { start: 0.0, len }, len)),
        clip: None,
        focused: false,
        hovered: false,
        clock: 0.0,
        text_fit: 1.0,
        covered: 0.0,
        header: None,
    };
    let theme = Theme::default();
    let held_edge = |mt: &Multitrack| {
        let mut mesh = Mesh::new();
        mt.paint_summaries(&mut Draw::new(&mut mesh, &m, &theme), &ctx);
        let edges = mesh
            .colors_by_y()
            .filter(|(_, c)| *c == theme.selected_edge)
            .count();
        (edges, mesh.colors_by_y().count())
    };
    let (edges, drawn) = held_edge(&mt);
    assert!(edges > 0 && drawn > 0);
    mt.selected.clear();
    let (edges, drawn) = held_edge(&mt);
    assert!(edges == 0 && drawn > 0, "drawn, and not held");
    // **a group is not a folder**: its row is its sum, and shows, holds and
    // sweeps no box
    assert!(mt.set("folder_sums", &serde_json::json!(["f", 1])));
    mt.selected = vec![0];
    assert_eq!(held_edge(&mt).1, 0, "a group draws no strips, held or not");
    assert!(mt.summaries(rect, 100.0, &m, ctx.time).is_empty());
    mt.selected.clear();
    let inp = input(&m, rect, len);
    let on_row = xy(&mt, &m, rect, 150.0, len, 0);
    assert!(
        !matches!(mt.press(on_row, &inp), Claim::Take(_)) || mt.selected.is_empty(),
        "a press on a group's row holds no box"
    );
    assert!(
        mt.summaries_swept(&inp, (0.0, len), (0.0, 600.0), &[])
            .is_empty()
    );
}

/// **The nesting band says what holds each track**: a column per track with
/// its number by kind, whatever its name, at the depth it is held, and a
/// group's or a folder's going on as a thin strip down every row it holds;
/// the columns take their width from the headers and none from the axis, and a press
/// on a group's column beside a track it holds is the group's.
#[test]
fn the_nesting_band_numbers_the_tracks_and_spans_what_a_group_holds() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 600.0);
    let mut mt = from_props(&props(
        r#"{"tracks": ["g", "Bus", 80, 0,
                       "a", "", 80, 0,
                       "h", "", 80, 0,
                       "b", "", 80, 0,
                       "c", "", 80, 0,
                       "f", "", 80, 0,
                       "d", "", 80, 0],
            "folders": ["a", "g", "h", "g", "b", "h", "d", "f"],
            "folder_sums": ["g", 1, "h", 1, "f", 0],
            "folded": ""}"#,
    ));
    assert_eq!(mt.numbers(), ["g1", "t1", "g2", "t2", "t3", "f1", "t4"]);
    let w = track::nest_column_w(&m);
    let step = track::nest_step(&m);
    assert!(step * 2.0 < w, "a level takes less than a number does");
    let rows = mt.track_rects(rect, &m);
    let cols = mt.columns(rect, &m);
    let col = |i: usize| {
        cols.iter()
            .find(|c| c.track == i)
            .expect("a column")
            .clone()
    };
    // g1's number is on its row, and its strip runs to the end of b, which
    // g2 inside it holds
    let held = |i: usize| col(i).held.expect("a strip over what it holds");
    assert_eq!((col(0).rect.x, col(0).rect.w), (rect.x, w));
    assert_eq!((col(0).rect.y, col(0).rect.h), (rows[0].y, rows[0].h));
    assert_eq!((held(0).x, held(0).w), (rect.x, step));
    assert_eq!(held(0).y, rows[1].y);
    assert_eq!(held(0).y + held(0).h, rows[3].y + rows[3].h);
    // g2 one step in, its strip over b; b two in, and it holds nothing
    assert_eq!(col(2).rect.x, rect.x + step);
    assert_eq!(held(2).y + held(2).h, rows[3].y + rows[3].h);
    assert_eq!(col(3).rect.x, rect.x + 2.0 * step);
    assert!(col(3).held.is_none());
    // c, held by none, back at the edge
    assert_eq!(col(4).rect.x, rect.x);
    assert_eq!(col(4).rect.h, rows[4].h);
    // the header gives up its columns, and the axis does not move
    let indent = mt.gutter(&m);
    let band = crate::host::timeline::gutter_band(rows[3], indent);
    let own = track::own_band(band, &mt.header(&mt.tracks[3], indent), &m);
    assert_eq!(own.x, band.x + 2.0 * step + w);
    assert_eq!(own.x + own.w, band.x + band.w);
    // a press on g1's column beside b holds g1
    let inp = Input {
        indent,
        ..input(&m, rect, 1000.0)
    };
    let at = (
        f64::from(rect.x + step * 0.5),
        f64::from(rows[3].y + rows[3].h * 0.5),
    );
    assert_eq!(mt.header_at(&inp, at), Some((0, track::HeaderPart::Body)));
    // and its menu is g1's
    let menu = mt.context_at(at, &inp);
    assert!(
        menu.iter()
            .any(|e| e.verb.as_deref() == Some("beside:add_track:g:1")
                || e.submenu().is_some_and(|sub| sub
                    .iter()
                    .any(|e| e.verb.as_deref() == Some("beside:add_track:g:1")))),
        "the group's menu"
    );
    let _ = mt.press(at, &inp);
    assert_eq!(mt.track, Some(0));
}

/// **A header's controls are laid out in the order they matter in**, and
/// where it is too narrow for all of them the last are not drawn; which are
/// shown at all is the owner's to say.
#[test]
fn a_narrow_header_keeps_the_first_of_its_controls() {
    let m = Metrics::default();
    let mut mt = multitrack();
    let laid = |mt: &Multitrack, w: f32| {
        let parts = track::header_parts(
            Rect::new(0.0, 0.0, w, 80.0),
            &mt.header(&mt.tracks[0], w),
            &m,
        );
        let mut at: Vec<(&str, f32)> = [
            ("gain", parts.dials[0]),
            ("mute", parts.mute),
            ("solo", parts.solo),
            ("automation", parts.curves),
            ("pan", parts.dials[1]),
            ("width", parts.dials[2]),
        ]
        .into_iter()
        .filter_map(|(name, cell)| Some((name, cell?.x)))
        .collect();
        at.sort_by(|a, b| a.1.total_cmp(&b.1));
        at.into_iter().map(|(name, _)| name).collect::<Vec<_>>()
    };
    let all = laid(&mt, 400.0);
    assert_eq!(all[..3], ["gain", "mute", "solo"]);
    for w in [0.0, 60.0, 90.0, 120.0, 150.0, 180.0] {
        let some = laid(&mt, w);
        assert_eq!(some, all[..some.len()], "at {w}, the first of them");
    }
    let wide = mt.gutter(&m);
    assert!(mt.set("header_controls", &Value::from("mute gain")));
    assert_eq!(laid(&mt, 400.0), ["gain", "mute"], "in their own order");
    assert!(mt.gutter(&m) < wide, "and the headers ask for less");
    assert!(mt.set("header_controls", &Value::Null));
    assert_eq!(laid(&mt, 400.0), all);
}

/// **The edges of the headers size them**: their right edge the width of
/// all of them, an automation row's bottom edge that row, as a track's
/// bottom edge does its own; each is the window's, so nothing is reported,
/// and the width is kept with the window.
#[test]
fn the_edges_of_the_headers_size_them() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 800.0, 600.0);
    let mut mt = from_props(&props(
        r#"{"tracks": ["one", "", 80, 0],
            "curves": ["gain", "one", "Gain", 0, 1, 40]}"#,
    ));
    let indent = mt.gutter(&m);
    let inp = Input {
        indent,
        ..input(&m, rect, 1000.0)
    };
    let edge = (f64::from(rect.x + indent) - 1.0, 40.0);
    assert_eq!(mt.pointer_at(edge, &inp), Some(Pointer::ColResize));
    assert!(matches!(mt.press(edge, &inp), Claim::Take(_)));
    assert!(mt.drag((edge.0 + 50.0, 40.0), &inp).is_empty());
    assert!(mt.release((edge.0 + 50.0, 40.0), true, &inp).is_empty());
    assert_eq!(mt.gutter(&m), indent + 50.0);
    let kept = mt.info().into_iter().find(|(key, _)| key == "header_w");
    assert_eq!(kept, Some(("header_w".into(), Value::from(indent + 50.0))));
    // held to its bounds
    assert!(mt.set("header_w", &Value::from(1.0)));
    assert_eq!(mt.gutter(&m), MIN_HEADER_W);
    assert!(mt.set("header_w", &Value::Null));
    assert_eq!(mt.gutter(&m), indent, "as wide as what they carry");

    // a track's edge is taken in the gap under it too
    let row = mt.track_rects(rect, &m)[0];
    let edge = (60.0, f64::from(row.y + row.h) + 1.0);
    let was = mt.tracks[0].height;
    assert!(matches!(mt.press(edge, &inp), Claim::Take(_)));
    assert!(mt.drag((60.0, edge.1 + 20.0), &inp).is_empty());
    assert!(mt.release((60.0, edge.1 + 20.0), true, &inp).is_empty());
    assert_eq!(mt.tracks[0].height, was + 20.0);

    let stack = mt.stack(&m);
    let row = stack.rects(rect, 0.0)[1];
    let was = mt.curves[0].height;
    let edge = (60.0, f64::from(row.y + row.h) - 1.0);
    assert_eq!(mt.pointer_at(edge, &inp), Some(Pointer::RowResize));
    assert!(matches!(mt.press(edge, &inp), Claim::Take(_)));
    assert!(mt.drag((60.0, edge.1 + 30.0), &inp).is_empty());
    assert!(mt.release((60.0, edge.1 + 30.0), true, &inp).is_empty());
    assert_eq!(mt.curves[0].height, was + 30.0);
}

/// **A double click on a header names its track**: a field over the name,
/// the name selected whole; what is typed replaces it, Enter asks the owner
/// for it and draws it at once, Escape gives it up, and leaving gives it as
/// Enter does. A name left as it was asks nothing.
#[test]
fn a_double_click_on_a_header_names_its_track() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    let mut mt = multitrack();
    let inp = Input {
        indent: 200.0,
        ..input(&m, rect, 1000.0)
    };
    let row = mt.track_rects(rect, &m)[0];
    let on = (150.0, f64::from(row.y + row.h * 0.5));
    let mut clipboard = crate::host::clipboard::Clip::default();
    let mut typed = |mt: &mut Multitrack, key: Key| {
        crate::host::elements::in_place::key(
            mt,
            &key,
            &mut KeyInput {
                mods: Mods::default(),
                clipboard: &mut clipboard,
                cursor: None,
                range: None,
                now_ms: 0.0,
            },
        )
    };
    let twice = Input { clicks: 2, ..inp };
    let _ = mt.press(on, &twice);
    assert!(mt.in_place().is_some(), "a field is open");
    let field = mt.naming_rect(rect, 200.0, &m).expect("over the name");
    assert!(
        field.x >= rect.x + track::nest_column_w(&m),
        "right of the band"
    );
    for c in "Bass".chars() {
        typed(&mut mt, Key::Char(c));
    }
    let said = typed(&mut mt, Key::Enter).expect("given").into_messages();
    assert_eq!(
        said,
        vec![vec![
            OscType::String("rename_track".into()),
            OscType::String(mt.tracks[0].name.clone()),
            OscType::String("Bass".into()),
        ]]
    );
    assert_eq!(mt.tracks[0].shown(), "Bass", "drawn at once");
    assert!(mt.in_place().is_none());

    // Escape gives it up
    let _ = mt.press(on, &twice);
    typed(&mut mt, Key::Char('x'));
    let left = typed(&mut mt, Key::Escape).expect("taken");
    assert!(left.into_messages().is_empty());
    assert_eq!(mt.tracks[0].shown(), "Bass");

    // leaving gives it (a press elsewhere, the focus going: the host's);
    // one left as it was asks nothing
    let _ = mt.press(on, &twice);
    assert!(
        mt.in_place_given(true).into_messages().is_empty(),
        "unchanged"
    );
    assert!(mt.in_place().is_none());
}

/// **A context menu holds what it is over and offers its kind's menu**: the
/// secondary button over a box not held holds it alone and lists the box's
/// own entries, then the owner's `box_menu`; over a box among several held
/// the hold stays; over a track it holds the track and lists the
/// `track_menu` after the track's own entries; the empty stack has neither.
#[test]
fn a_context_menu_holds_its_item_and_offers_its_kinds_menu() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    let len = 1000.0;
    let mut mt = multitrack();
    mt.set(
        "box_menu",
        &serde_json::json!([{"label": "Nudge Later", "verb": "nudge_later"}]),
    );
    mt.set(
        "track_menu",
        &serde_json::json!([{"label": "Add a Bus", "verb": "add_bus"}]),
    );
    mt.set("tell_marks", &Value::from(true));
    let inp = input(&m, rect, len);
    let last = |menu: &[crate::host::menu::Entry]| menu.last().and_then(|e| e.verb.clone());
    // over box b, held by nothing: held alone, its menu after its own
    let on_b = xy(&mt, &m, rect, 750.0, len, 1);
    let menu = mt.context_held(on_b, &inp);
    assert_eq!(mt.selected, [1]);
    assert_eq!(last(&menu).as_deref(), Some("nudge_later"));
    assert!(
        menu.iter().any(crate::host::menu::Entry::is_separator),
        "after its own entries"
    );
    let told = mt.take_marks();
    assert!(
        told.iter()
            .any(|m| m.first() == Some(&OscType::String("marked".into()))),
        "the owner is told what is held: {told:?}"
    );
    // over box a while both are held: both stay held
    mt.selected = vec![0, 1];
    let on_a = xy(&mt, &m, rect, 250.0, len, 0);
    mt.context_held(on_a, &inp);
    assert_eq!(mt.selected, [0, 1], "a menu over one of several held");
    // over a track's header: the track held, the boxes let go
    let at = mt.track_rects(rect, &m);
    let header = (f64::from(rect.x) + 90.0, f64::from(at[1].y) + 2.0);
    let menu = mt.context_held(header, &inp);
    assert_eq!(mt.held_tracks, ["tone"]);
    assert!(mt.selected.is_empty());
    assert_eq!(mt.track, Some(1));
    assert_eq!(last(&menu).as_deref(), Some("add_bus"));
    // its name typed over, as a double click on the header types it
    let rename = menu[0].verb.clone().expect("a verb");
    assert_eq!(rename, "rename:tone");
    mt.commanded(&rename).expect("done");
    assert_eq!(mt.naming.take().expect("being typed").track, "tone");
    // under the last track: the panel's own, and no kind's menu
    let under = (f64::from(rect.x) + 4.0, f64::from(at[1].y + at[1].h) + 10.0);
    let menu = mt.context_held(under, &inp);
    assert_eq!(last(&menu).as_deref(), Some("compact_tracks"));
}

/// Box `a` (0 to 500) under a fade in of 100 and a fade out of 200.
fn faded() -> Multitrack {
    let mut mt = multitrack();
    let layers = serde_json::json!(["fade:a", "a", "fade", 0, 1]);
    assert!(mt.set("layers", &layers));
    let points = serde_json::json!([
        "fade:a", 0, 0, 4, 0, "fade:a", 100, 1, 1, 0, "fade:a", 300, 1, 4, 0, "fade:a", 500, 0, 1,
        0
    ]);
    assert!(mt.set("points", &points));
    mt
}

/// **Over a fade of a box, what is that fade's comes first**, by the side of
/// the box the pointer is over; over the rest of it only the box's menu.
#[test]
fn a_menu_over_a_fade_offers_the_fade_first() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    let mut mt = faded();
    for (prop, verb) in [
        ("box_menu", "nudge_later"),
        ("fade_in_menu", "fade_in_linear"),
        ("fade_out_menu", "fade_out_linear"),
    ] {
        mt.set(prop, &serde_json::json!([{"label": prop, "verb": verb}]));
    }
    let inp = input(&m, rect, 1000.0);
    let mut fades = |t: f64| -> Vec<String> {
        let menu = mt.context_held(xy(&mt, &m, rect, t, 1000.0, 0), &inp);
        let verbs = menu.iter().filter_map(|e| e.verb.clone());
        verbs.filter(|v| v.starts_with("fade")).collect()
    };
    assert_eq!(fades(50.0), ["fade_in_linear"]);
    assert_eq!(fades(400.0), ["fade_out_linear"]);
    assert!(fades(200.0).is_empty());
}

/// The verbs of the menu at `at`, with what it is over held.
fn menu_verbs(mt: &mut Multitrack, at: (f64, f64), inp: &Input) -> Vec<String> {
    let menu = mt.context_held(at, inp);
    menu.iter().filter_map(|e| e.verb.clone()).collect()
}

/// **The menu over the line of a fade, or over the corner of its top, is the
/// fade's shapes and nothing else**, listed and not a submenu away; beside the
/// line it is the box's.
#[test]
fn a_menu_over_the_line_of_a_fade_is_its_shapes() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    let mut mt = faded();
    let list = |side: &str| {
        serde_json::json!([{"label": side, "menu": [
            {"label": "Linear", "verb": format!("{side}_linear")},
            {"label": "S-curve", "verb": format!("{side}_s_curve")}]}])
    };
    mt.set("fade_in_menu", &list("fade_in"));
    mt.set("fade_out_menu", &list("fade_out"));
    mt.set(
        "box_menu",
        &serde_json::json!([{"label": "Split", "verb": "split"}]),
    );
    let inp = input(&m, rect, 1000.0);
    let (over, _) = mt.curve_place("fade:a", &inp).expect("its fade");
    let at = |t: f64, level: f64| {
        (
            f64::from(over.x) + t / 500.0 * f64::from(over.w),
            f64::from(over.y) + (1.0 - level) * f64::from(over.h),
        )
    };
    let shapes = |side: &str| [format!("{side}_linear"), format!("{side}_s_curve")];
    let half = f64::from(crate::host::structures::points::value_at(
        mt.bodies["fade:a"].points(),
        400.0,
    ));
    assert_eq!(
        menu_verbs(&mut mt, at(400.0, half), &inp),
        shapes("fade_out")
    );
    assert_eq!(mt.selected, [0], "its box is held, which the shapes act on");
    assert_eq!(menu_verbs(&mut mt, at(100.0, 1.0), &inp), shapes("fade_in"));
    assert_eq!(
        menu_verbs(&mut mt, at(300.0, 1.0), &inp),
        shapes("fade_out")
    );
    let beside = menu_verbs(&mut mt, at(200.0, 0.4), &inp);
    assert!(beside.contains(&"split".to_string()), "{beside:?}");
}

/// **The menu over the line of a curve shapes the segment there**, on its own
/// row and over a box: the shape chosen is that segment's alone, told as an
/// edit of the points, and what follows is the curve's and not the box's.
#[test]
fn a_menu_over_a_curve_shapes_its_segment() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 300.0);
    let mut mt = from_props(&props(
        r#"{"tracks": ["one", "", 100, 1],
            "clips": ["a", "one", 0, 1000, 0, "", 0],
            "box_menu": [{"label": "Split", "verb": "split"}],
            "curves": ["g", "one", "gain", 0, 1, 60],
            "layers": ["v", "a", "volume", 0, 1],
            "points": ["g", 0, 0.5, 1, 0, "g", 400, 0.5, 1, 0, "g", 1000, 0.5, 1, 0,
                       "v", 0, 0.5, 1, 0, "v", 400, 0.5, 1, 0, "v", 1000, 0.5, 1, 0]}"#,
    ));
    let inp = input(&m, rect, 1000.0);
    for name in ["g", "v"] {
        let (over, _) = mt.curve_place(name, &inp).expect("drawn");
        let at = (
            f64::from(over.x) + 0.7 * f64::from(over.w),
            f64::from(over.y) + 0.5 * f64::from(over.h),
        );
        let verbs = menu_verbs(&mut mt, at, &inp);
        let shape = format!("point_shape:{name}:1:3");
        assert!(verbs.contains(&shape), "{verbs:?}");
        assert!(verbs.contains(&format!("curve_remove:{name}")), "{verbs:?}");
        assert!(!verbs.contains(&"split".to_string()), "{verbs:?}");
        let told = mt.commanded(&shape).expect("done").into_messages();
        assert_eq!(told.len(), 1);
        assert_eq!(told[0][0], OscType::String("points".into()));
        let shapes: Vec<i32> = mt.bodies[name].points().iter().map(|p| p.shape).collect();
        assert_eq!(shapes, [1, 3, 1]);
    }
}

/// **A fade under another box is asked by its line**, as a press takes it:
/// the menu over the fade out of the box behind is that fade's, over the box
/// it is of, and beside the line it is the box in front's.
#[test]
fn a_menu_over_the_line_of_a_fade_behind_is_that_fade_s() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    let mut mt = from_props(&props(
        r#"{"tracks": ["one", "", 100, 1],
            "clips": ["a", "one", 0, 500, 0, "", 0, "b", "one", 300, 500, 0, "", 0],
            "layers": ["fade:a", "a", "fade", 0, 1, "fade:b", "b", "fade", 0, 1],
            "points": ["fade:a", 0, 0, 1, 0, "fade:a", 10, 1, 1, 0,
                       "fade:a", 300, 1, 1, 0, "fade:a", 500, 0, 1, 0,
                       "fade:b", 0, 0, 1, 0, "fade:b", 200, 1, 1, 0,
                       "fade:b", 490, 1, 1, 0, "fade:b", 500, 0, 1, 0],
            "fade_in_menu": [{"label": "in", "verb": "in"}],
            "fade_out_menu": [{"label": "out", "verb": "out"}]}"#,
    ));
    let inp = input(&m, rect, 1000.0);
    let (over, _) = mt.curve_place("fade:a", &inp).expect("its fade");
    let y = |level: f64| f64::from(over.y) + (1.0 - level) * f64::from(over.h);
    let x = f64::from(over.x) + 460.0 / 500.0 * f64::from(over.w);
    let menu = mt.context_held((x, y(0.2)), &inp);
    let verbs: Vec<String> = menu.iter().filter_map(|e| e.verb.clone()).collect();
    assert!(verbs.contains(&"out".to_string()), "{verbs:?}");
    assert_eq!(mt.selected, [0], "the box it is of");
    mt.selected.clear();
    let menu = mt.context_held((x, y(0.5)), &inp);
    let verbs: Vec<String> = menu.iter().filter_map(|e| e.verb.clone()).collect();
    assert!(verbs.contains(&"in".to_string()), "{verbs:?}");
    assert_eq!(mt.selected, [1], "the one in front");
}

/// **A fade narrower than an edge's grip leaves the edge to the hand**: at
/// every height under the handle of its corner a press there trims.
#[test]
fn a_fade_too_short_to_see_leaves_the_edge() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    let mut mt = faded();
    let points = serde_json::json!([
        "fade:a", 0, 0, 4, 0, "fade:a", 2, 1, 1, 0, "fade:a", 498, 1, 4, 0, "fade:a", 500, 0, 1, 0
    ]);
    assert!(mt.set("points", &points));
    let inp = input(&m, rect, 1000.0);
    let (over, _) = mt.curve_place("fade:a", &inp).expect("its fade");
    let handle = 2.0 * f64::from(m.point_radius + m.hit_slop).max(6.0);
    for x in [over.x + 0.5, over.x + over.w - 0.5] {
        let rows = (over.y as i32 + 1)..((over.y + over.h) as i32);
        let on = |y: i32| (f64::from(x), f64::from(y));
        let under: Vec<i32> = rows
            .skip_while(|y| mt.curve_at(on(*y), &inp).is_some())
            .collect();
        let first = *under.first().expect("rows under the handle");
        assert!(f64::from(first) - f64::from(over.y) <= handle, "{first}");
        for y in under {
            assert_eq!(mt.curve_at(on(y), &inp), None, "at {y}");
            assert_eq!(mt.pointer_at(on(y), &inp), Some(Pointer::EwResize));
        }
    }
}

/// **Inside the time range, the range's menu**: over a box or the slack
/// between, what the owner offers over a range (`area_menu`), with nothing
/// held or let go; outside it, the box's. Over a dial of a header, its
/// default and a curve over it come first, and the reset is done as a
/// double click does it.
#[test]
fn the_range_and_a_dial_have_menus_of_their_own() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    let len = 1000.0;
    let mut mt = multitrack();
    mt.set(
        "box_menu",
        &serde_json::json!([{"label": "Nudge Later", "verb": "nudge_later"}]),
    );
    mt.set(
        "area_menu",
        &serde_json::json!([{"label": "Delete", "verb": "delete"},
                            {"label": "Delete Time", "verb": "delete_time"}]),
    );
    let mut inp = input(&m, rect, len);
    inp.time = inp.time.map(|t| TimeSpace {
        sel: Some((400.0, 400.0)),
        ..t
    });
    let last = |menu: &[crate::host::menu::Entry]| menu.last().and_then(|e| e.verb.clone());
    mt.selected = vec![0];
    let menu = mt.context_held(xy(&mt, &m, rect, 600.0, len, 1), &inp);
    assert_eq!(last(&menu).as_deref(), Some("delete_time"));
    assert_eq!(mt.selected, [0], "what was held stays held");
    let delete = menu[menu.len() - 2].verb.clone().unwrap_or_default();
    assert_eq!(
        mt.commanded(&delete).map(|e| e.into_messages()),
        Some(vec![vec![OscType::String("delete".into())]]),
        "the range's, with a box held"
    );
    assert_eq!(mt.selected, [0]);
    let menu = mt.context_held(xy(&mt, &m, rect, 100.0, len, 0), &inp);
    assert_eq!(last(&menu).as_deref(), Some("nudge_later"), "outside it");

    // a dial: its default first, done as a double click does
    let wide = Input {
        indent: 260.0,
        ..inp
    };
    let at = mt.track_rects(rect, &m)[0];
    let band = crate::host::timeline::gutter_band(at, wide.indent);
    let parts = track::header_parts(band, &mt.header(&mt.tracks[0], wide.indent), &m);
    let cell = parts
        .dials
        .iter()
        .flatten()
        .next()
        .copied()
        .expect("a dial");
    let on_dial = (
        f64::from(cell.x + cell.w * 0.5),
        f64::from(cell.y + cell.h * 0.5),
    );
    let menu = mt.context_held(on_dial, &wide);
    let reset = menu[0].verb.clone().unwrap_or_default();
    assert!(reset.starts_with("port_reset:noise:"), "{reset}");
    let port = reset.rsplit(':').next().unwrap().to_string();
    stands(&mut mt, 0, &port, 0.25);
    let told = mt.commanded(&reset).expect("done");
    assert!(!told.is_empty(), "reported");
    assert_eq!(shown(&mt, 0, &port), rows::port_default(&port));
}

/// **A curve's row in the time range is the range's**, and its break-point is
/// its own there as anywhere: the menu over one starts with its removal, which
/// a curve of two points does not offer and refuses to Ctrl and a click.
#[test]
fn a_curve_s_row_in_the_range_is_the_range_s_but_for_its_points() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let len = 1000.0;
    let mut mt = from_props(&props(
        r#"{"tracks": ["one", "", 100, 1], "clips": [],
            "area_menu": [{"label": "Delete Time", "verb": "delete_time"}],
            "curves": ["g", "one", "gain", 0, 1, 60],
            "points": ["g", 0, 0.5, 1, 0, "g", 400, 0.5, 1, 0, "g", 1000, 0.5, 1, 0]}"#,
    ));
    let mut inp = input(&m, rect, len);
    inp.time = inp.time.map(|t| TimeSpace {
        sel: Some((300.0, 400.0)),
        ..t
    });
    let (place, space) = mt.curve_place("g", &inp).expect("the curve is drawn");
    let at = |t: f64| {
        let x = (t - space.view.start) / len * f64::from(place.w);
        (f64::from(place.x) + x, f64::from(place.y + place.h * 0.5))
    };
    let verbs = |menu: &[crate::host::menu::Entry]| -> Vec<Option<String>> {
        menu.iter().map(|e| e.verb.clone()).collect()
    };
    let menu = mt.context_held(at(600.0), &inp);
    assert_eq!(verbs(&menu), [Some("delete_time".into())]);
    assert!(mt.held_tracks.is_empty(), "nothing is held");
    let menu = mt.context_held(at(400.0), &inp);
    assert_eq!(menu[0].verb.as_deref(), Some("point_remove:g:1"));
    assert!(menu[0].enabled);
    assert!(!verbs(&menu).contains(&Some("delete_time".into())));

    mt.commanded("point_remove:g:1").expect("removed");
    let menu = mt.context_held(at(0.0), &inp);
    assert_eq!(menu[0].verb.as_deref(), Some("point_remove:g:0"));
    assert!(!menu[0].enabled, "of two points none is to spare");
    inp.mods.ctrl = true;
    let Claim::Take(take) = mt.press(at(0.0), &inp) else {
        panic!("the press is taken")
    };
    assert!(take.events.is_refusal());
    assert_eq!(mt.bodies["g"].points().len(), 2);
}

/// The boxes as they are drawn: each one's name, track and offset.
fn drawn_boxes(mt: &Multitrack) -> Vec<(&str, &str, f64)> {
    mt.clips
        .iter()
        .map(|c| (c.name.as_str(), c.track.as_str(), c.place.offset))
        .collect()
}

/// **The boxes stated in the middle of a drag**, in another order, with one more
/// and one fewer, and the tracks reordered under them: the box in the hand is
/// where the hand has it, every other as stated, and the drag goes on and
/// reports it. What it left stands over a list stated before the answer.
#[test]
fn boxes_stated_under_a_drag_keep_the_one_in_the_hand() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let len = 1000.0;
    let mut mt = from_props(&props(
        r#"{"tracks": ["noise", "", 100, 1, "tone", "", 100, 1],
            "clips": ["a", "noise", 0, 200, 0, "", 0, "b", "tone", 500, 200, 0, "", 0,
                      "c", "tone", 800, 100, 0, "", 0]}"#,
    ));
    let at = |mt: &Multitrack, t: f64| xy(mt, &m, rect, t, len, 1);
    let from = at(&mt, 600.0);
    mt.press(from, &input(&m, rect, len));
    mt.drag(at(&mt, 650.0), &input(&m, rect, len));
    assert_eq!(drawn_boxes(&mt)[1], ("b", "tone", 550.0));
    let stated = props(
        r#"{"tracks": ["tone", "", 100, 1, "noise", "", 100, 1],
            "clips": ["d", "noise", 700, 100, 0, "", 0, "b", "tone", 500, 200, 0, "", 0,
                      "a", "noise", 10, 200, 0, "", 0]}"#,
    );
    mt.set("clips", &stated["clips"]);
    mt.set("tracks", &stated["tracks"]);
    assert_eq!(
        drawn_boxes(&mt),
        [
            ("d", "noise", 700.0),
            ("b", "tone", 550.0),
            ("a", "noise", 10.0)
        ]
    );
    // its track is the first row now: the hand stays on it
    let to = xy(&mt, &m, rect, 700.0, len, 0);
    mt.drag(to, &input(&m, rect, len));
    assert_eq!(drawn_boxes(&mt)[1], ("b", "tone", 600.0));
    let said = mt.release(to, true, &input(&m, rect, len));
    assert!(format!("{said:?}").contains("clips"), "{said:?}");
    // one stated before the owner read it
    mt.set("clips", &stated["clips"]);
    assert_eq!(drawn_boxes(&mt)[1], ("b", "tone", 600.0), "as it was left");
    mt.answered();
    mt.set("clips", &stated["clips"]);
    assert_eq!(
        drawn_boxes(&mt)[1],
        ("b", "tone", 500.0),
        "what it says now"
    );
}

/// **A box that is gone ends its drag, and the stack says why**; nothing is
/// reported of the others.
#[test]
fn a_box_gone_under_a_drag_ends_it() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let len = 1000.0;
    let mut mt = multitrack();
    let from = xy(&mt, &m, rect, 250.0, len, 0);
    mt.press(from, &input(&m, rect, len));
    let to = xy(&mt, &m, rect, 300.0, len, 0);
    mt.drag(to, &input(&m, rect, len));
    let stated = props(r#"{"clips": ["b", "tone", 500, 500, 0, "", 0]}"#);
    mt.set("clips", &stated["clips"]);
    let said = refusal(Some(mt.drag(to, &input(&m, rect, len))));
    assert_eq!(
        said.as_deref(),
        Some("the box in the hand is no longer there")
    );
    assert_eq!(drawn_boxes(&mt), [("b", "tone", 500.0)]);
    assert!(mt.release(to, true, &input(&m, rect, len)).is_empty());
}

/// **A stretch keeps its picture's rate** over the rates stated under it.
#[test]
fn rates_stated_under_a_stretch_keep_the_hand_s() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let len = 1000.0;
    let mut mt = multitrack();
    let mut ctrl = input(&m, rect, len);
    ctrl.mods.ctrl = true;
    mt.press(xy(&mt, &m, rect, 500.0, len, 0), &ctrl);
    mt.drag(xy(&mt, &m, rect, 250.0, len, 0), &ctrl);
    let rate = mt.rate_of("a");
    assert!(rate > 1.5, "half as long is twice as fast: {rate}");
    mt.set("rates", &serde_json::json!(["b", 2.0]));
    assert_eq!((mt.rate_of("a"), mt.rate_of("b")), (rate, 2.0));
}

/// **The tracks stated while one is carried**, or its height dragged: the one in
/// the hand is the same one, wherever the list has it now, and the track
/// selected is the same one too.
#[test]
fn tracks_stated_under_a_header_s_drag_keep_the_one_in_the_hand() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 420.0);
    let len = 1000.0;
    let names =
        |mt: &Multitrack| -> Vec<String> { mt.tracks.iter().map(|t| t.name.clone()).collect() };
    let three = r#"{"tracks": ["one", "", 100, 1, "two", "", 100, 1, "three", "", 100, 1],
                    "clips": []}"#;
    let stated = props(
        r#"{"tracks": ["three", "", 100, 1, "new", "", 100, 1, "one", "", 100, 1,
                       "two", "", 100, 1]}"#,
    );
    let mut mt = from_props(&props(three));
    mt.carrying = Some(Carrying {
        track: "one".into(),
        from: 0,
        under: false,
        to: Some(2),
        held: true,
    });
    mt.track = Some(0);
    mt.place_carried();
    assert_eq!(names(&mt), ["two", "three", "one"]);
    mt.set("tracks", &stated["tracks"]);
    assert_eq!(names(&mt), ["three", "new", "one", "two"]);
    assert_eq!(mt.track, Some(2), "the one carried is the one selected");

    // **let go, the owner's order is the one drawn**: a group's place counts
    // the tracks it holds, which the row alone does not
    let mut mt = from_props(&props(three));
    mt.carrying = Some(Carrying {
        track: "one".into(),
        from: 0,
        under: false,
        to: Some(1),
        held: false,
    });
    mt.set("tracks", &stated["tracks"]);
    assert_eq!(names(&mt), ["three", "new", "one", "two"]);
    mt.set("tracks", &props(three)["tracks"]);
    assert_eq!(names(&mt), ["one", "two", "three"], "and the carry is over");

    let mut mt = from_props(&props(three));
    mt.track = Some(1);
    mt.sizing = Some(Sizing {
        what: Sizes::Track("two".into()),
        from: 100.0,
        at: 0.0,
    });
    mt.set("tracks", &stated["tracks"]);
    mt.drag((0.0, 30.0), &input(&m, rect, len));
    let tall: Vec<&str> = mt
        .tracks
        .iter()
        .filter(|t| t.height > 100.0)
        .map(|t| t.name.as_str())
        .collect();
    assert_eq!((tall, mt.track), (vec!["two"], Some(3)));
}

/// **A curve's points stated while one is dragged**, and the curves with them: the
/// point in the hand is where the hand has it, and the rest as stated.
#[test]
fn a_curve_s_points_stated_under_a_drag_keep_the_one_in_the_hand() {
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 220.0);
    let len = 1000.0;
    let curved = props(
        r#"{"tracks": ["one", "", 100, 1], "clips": [],
            "curves": ["g", "one", "gain", 0, 1, 60],
            "points": ["g", 0, 0.5, 1, 0, "g", 400, 0.5, 1, 0, "g", 1000, 0.5, 1, 0]}"#,
    );
    let mut mt = from_props(&curved);
    let time = |mt: &Multitrack, i: usize| mt.bodies["g"].points()[i].time;
    let (place, space) = mt
        .curve_place("g", &input(&m, rect, len))
        .expect("the curve is drawn");
    let x = |t: f64| f64::from(place.x) + (t - space.view.start) / len * f64::from(place.w);
    let y = f64::from(place.y + place.h * 0.5);
    mt.press((x(400.0), y), &input(&m, rect, len));
    assert!(mt.holding.is_some(), "the point is taken");
    mt.drag((x(450.0), y), &input(&m, rect, len));
    assert!((time(&mt, 1) - 450.0).abs() < 3.0);
    mt.set("curves", &curved["curves"]);
    mt.set(
        "points",
        &serde_json::json!([
            "g", 0, 0.2, 1, 0, "g", 100, 0.2, 1, 0, "g", 400, 0.5, 1, 0, "g", 1000, 0.5, 1, 0
        ]),
    );
    assert_eq!(time(&mt, 1), 100.0, "as stated");
    assert!((time(&mt, 2) - 450.0).abs() < 3.0, "in the hand");
    mt.drag((x(500.0), y), &input(&m, rect, len));
    assert!((time(&mt, 2) - 500.0).abs() < 3.0);
    let said = mt.release((x(500.0), y), true, &input(&m, rect, len));
    assert!(format!("{said:?}").contains("points"));
}

/// **What a verb makes is brought into view**: a track added below the
/// window, and those the owner names with `reveal`, moving the stack the
/// least and not at all where one of them is seen whole. A window composed
/// again with the names it had stays where it was.
#[test]
fn a_track_made_outside_the_view_is_scrolled_to() {
    let mut mt = multitrack();
    for _ in 0..8 {
        mt.commanded("add_track").expect("added");
    }
    assert_eq!(mt.scroll, 0.0, "never drawn, it is at its top");
    mt.drawn_h.set(150.0);
    let seen = |mt: &Multitrack, at: usize| {
        let rect = Rect::new(0.0, 0.0, 400.0, 150.0);
        let row = mt.track_rects(rect, &Metrics::default())[at];
        row.y >= -0.5 && row.y + row.h <= 150.5
    };
    mt.commanded("add_track").expect("added");
    let last = mt.tracks.len() - 1;
    assert_eq!(mt.held_tracks, [mt.tracks[last].name.clone()]);
    assert!(seen(&mt, last), "{}", mt.scroll);
    let (first, far) = (mt.tracks[0].name.clone(), mt.tracks[last].name.clone());
    // one of those named is seen: nothing moves
    let stood = mt.scroll;
    assert!(mt.set("reveal", &serde_json::json!([first, far])));
    assert_eq!(mt.scroll, stood);
    assert!(mt.set("reveal", &serde_json::json!([first])));
    assert!(seen(&mt, 0), "{}", mt.scroll);
    mt.scroll = stood;
    let mut again = mt.clone();
    again.drawn_h.set(0.0);
    again.carry_view(&mt);
    assert_eq!(again.scroll, stood);
    again.revealed = vec![mt.tracks[0].name.clone(), "gone".into()];
    again.carry_view(&mt);
    assert!(seen(&again, 0), "{}", again.scroll);
}

/// **A track taken out and put back is as tall as it was left**: an undo
/// brings it back under its name, also through a window composed again in
/// between.
#[test]
fn a_track_put_back_keeps_its_height() {
    let mut mt = from_props(&props(r#"{"tracks": [], "clips": []}"#));
    let say = |mt: &mut Multitrack, tracks: &[&str]| {
        let rows = tracks.iter().map(|t| format!(r#""{t}", "", 100, 1"#));
        let rows = rows.collect::<Vec<_>>().join(", ");
        assert!(mt.set("tracks", &Value::from(format!("[{rows}]"))));
    };
    let height = |mt: &Multitrack, name: &str| {
        let track = mt.tracks.iter().find(|t| t.name == name);
        track.expect("a track").height
    };
    say(&mut mt, &["a", "b"]);
    mt.size_track(1, 37.0);
    say(&mut mt, &["a"]);
    say(&mut mt, &["a", "b"]);
    assert_eq!((height(&mt, "a"), height(&mt, "b")), (100.0, 37.0));
    say(&mut mt, &["a"]);
    let mut again = from_props(&props(r#"{"tracks": [], "clips": []}"#));
    again.carry_view(&mt);
    say(&mut again, &["a", "b"]);
    assert_eq!(height(&again, "b"), 37.0);
}

/// **A click on the line of a box's level or fade is a click on the box**: it
/// selects it alone, and with Ctrl or Shift does what it does beside the
/// line, the first time as the second. A drag of the line goes on being the
/// line's.
#[test]
fn a_click_on_a_box_s_line_is_a_click_on_the_box() {
    let made = || {
        from_props(&props(
            r#"{"tracks": ["one", "", 100, 1],
                "clips": ["a", "one", 0, 200, 0, "", 0, "b", "one", 300, 200, 0, "", 0],
                "layers": ["fade:a", "a", "fade", 0, 1],
                "points": ["fade:a", 0, 0, 1, 0, "fade:a", 20, 0.5, 1, 0,
                           "fade:a", 180, 0.5, 1, 0, "fade:a", 200, 0, 1, 0]}"#,
        ))
    };
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    let with = |mods: Mods| Input {
        time: mt_time(500.0),
        mods,
        ..input(&m, rect, 500.0)
    };
    let (none, ctrl, shift) = (
        Mods::default(),
        Mods {
            ctrl: true,
            ..Mods::default()
        },
        Mods {
            shift: true,
            ..Mods::default()
        },
    );
    let mut mt = made();
    let (_, drawn, _) = mt.curves_on_screen(rect, 100.0, &m, mt_time(500.0))[0];
    let line = (
        f64::from(drawn.x + drawn.w * 0.5),
        f64::from(drawn.y + drawn.h * 0.5),
    );
    assert_eq!(mt.curve_at(line, &with(none)).as_deref(), Some("fade:a"));
    let click = |mt: &mut Multitrack, mods: Mods| {
        assert!(matches!(mt.press(line, &with(mods)), Claim::Take(_)));
        mt.release(line, true, &with(mods)).into_messages()
    };
    mt.selected = vec![1];
    assert!(click(&mut mt, none).is_empty(), "nothing was edited");
    assert_eq!(mt.selected, [0]);
    let mut mt = made();
    mt.selected = vec![1];
    click(&mut mt, ctrl);
    assert_eq!(mt.selected, [1, 0], "the first adds it");
    click(&mut mt, ctrl);
    assert_eq!(mt.selected, [1], "and the second takes it out");
    let mut mt = made();
    mt.selected = vec![1];
    click(&mut mt, shift);
    assert_eq!(mt.selected.len(), 2, "the range to it");
    let mut mt = made();
    mt.selected = vec![1];
    assert!(matches!(mt.press(line, &with(none)), Claim::Take(_)));
    let to = (line.0, line.1 - 20.0);
    mt.drag(to, &with(none));
    let said = mt.release(to, true, &with(none)).into_messages();
    assert_eq!(said[0][0], OscType::String("points".into()));
    assert_eq!(mt.selected, [1], "a drag selects nothing");
}

/// **The stack is never left past its last row**: scrolled to its end and then
/// with fewer tracks shown, the last row's foot is the view's, or the first is
/// at the top where they all fit.
#[test]
fn a_stack_that_shrinks_is_not_scrolled_past_its_end() {
    let mut mt = multitrack();
    for _ in 0..8 {
        mt.commanded("add_track").expect("added");
    }
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 400.0, 200.0);
    mt.drawn_h.set(200.0);
    mt.scroll = mt.clamped_scroll(rect, &m, f32::MAX);
    assert!(mt.scroll > 0.0);
    let foot = |mt: &Multitrack| {
        let last = *mt.track_rects(rect, &m).last().unwrap();
        last.y + last.h
    };
    let end = foot(&mt);
    let height = mt.tracks[0].height;
    mt.tracks.truncate(5);
    assert!(5.0 * height > 200.0, "they do not fit yet");
    assert!((foot(&mt) - end).abs() < 0.5, "{} at {end}", foot(&mt));
    mt.tracks.truncate(1);
    assert_eq!(mt.track_rects(rect, &m)[0].y, 0.0, "all of it is seen");
}

/// **A panel shown over the tracks covers their foot, and the rows scroll on by
/// as much**: the last one is brought above it, a track revealed is above it,
/// the bar ends where it begins, and nothing moves as it opens.
#[test]
fn the_rows_scroll_on_by_what_a_panel_covers() {
    let mut mt = multitrack();
    for _ in 0..8 {
        mt.commanded("add_track").expect("added");
    }
    let m = Metrics::default();
    let rect = Rect::new(0.0, 0.0, 400.0, 300.0);
    mt.drawn_h.set(300.0);
    let last = mt.tracks.len() - 1;
    let foot = |mt: &Multitrack, i: usize| {
        let row = mt.track_rects(rect, &m)[i];
        row.y + row.h
    };
    let stood = foot(&mt, last);
    mt.covered.set(120.0);
    assert_eq!(foot(&mt, last), stood, "opened over them, nothing moves");
    let named = mt.tracks[last].name.clone();
    mt.reveal_tracks(&[named]);
    assert!(foot(&mt, last) <= 180.5, "{}", foot(&mt, last));
    let seen = mt.stack_seen(rect, 0.0, &m).unwrap();
    assert_eq!((seen.body.h, seen.span.seen), (180.0, 180.0));
    assert_eq!(seen.at, seen.span.most());
    mt.covered.set(0.0);
    assert!((foot(&mt, last) - 300.0).abs() < 0.5, "closed, it ends it");
}

/// **A group's sum has the pan of what reaches it**: a mono box on a track hard
/// left gives two channels, the second silent; a box of its own pan and the
/// track's are the two strips one after the other. Beside a box of two channels
/// it is on both sides of the track, and a pan of its own is a balance.
#[test]
fn a_group_s_sum_is_panned_as_it_is_heard() {
    let image_beside = |wide: bool, pan: f64, of_box: f64| {
        let mut mt = from_props(&props(&format!(
            r#"{{"tracks": ["g", "", 100, 1, "one", "", 100, 1],
                "ports": ["one", "pan", {pan}],
                "clips": ["a", "one", 0, 400, 0, "", 1],
                "pans": ["a", {of_box}],
                "folders": ["one", "g"], "folder_sums": ["g", 1], "folded": "",
                "meters": ["g", 10, 12, 2, "one", 20, 22, 2],
                "lists": {{"1": {{"channels": 1, "sample_rate": 48000.0, "parts": [
                    {{"path": "/take.wav", "start": 0, "frames": 1000,
                     "source_channels": 1, "source_frames": 1000,
                     "source_rate": 48000.0}}]}}}}}}"#
        )));
        mt.sync_views();
        let clip = mt.clips[0].clone();
        mt.image_of(&clip, wide, "g", Some(pan))
            .expect("both are two wide")
    };
    let image = |pan, of_box| image_beside(false, pan, of_box);
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let near = |a: [f32; 2], b: [f32; 2]| {
        assert!(
            (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6,
            "{a:?}"
        );
    };
    near(image(0.0, 0.0), [half, half]);
    near(image(-1.0, 0.0), [half, 0.0]);
    near(image(0.0, -1.0), [1.0, 0.0]);
    near(image(0.5, 1.0), [0.0, 1.0]);
    near(image_beside(true, 0.0, 0.0), [1.0, 1.0]);
    near(image_beside(true, 0.0, -1.0), [1.0, 0.0]);
}
