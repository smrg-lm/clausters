//! The host's protocol, driven the way a client drives it: definitions,
//! sets, queries, frees, acknowledgements, bindings and the counters a
//! playhead reads.

use super::*;
use std::net::{Ipv4Addr, SocketAddr};

fn from() -> ClientId {
    ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 9000)))
}

fn def_msg(id: i32, json: &str) -> OscPacket {
    OscPacket::Message(OscMessage {
        addr: GUI_DEF.into(),
        args: vec![OscType::Int(id), OscType::String(json.into())],
    })
}

/// **A box the hand made and holds is told again by its owner's name**: the
/// answer that states the boxes again leaves it held, and whoever follows the
/// hand hears so with no gesture; a list that changes no name says nothing.
#[test]
fn a_held_box_named_by_its_owner_is_told_again() {
    let mut host = Host::new();
    let made = r#"["13","10",0,500,0,"",0,"cut","10",500,500,500,"",0]"#;
    let def = format!(
        r#"{{"type":"window","w":600,"h":300,"children":[{{"id":5,"type":"multitrack",
            "tracks":["10","",100,1],"tell_marks":1,"selected":["13","cut"],"held_tracks":[],
            "clips":{made}}}]}}"#
    );
    host.handle_packet(def_msg(1, &def), from());
    let mut told = |clips: &str| {
        let args = vec![
            OscType::Int(5),
            OscType::String("clips".into()),
            OscType::String(clips.into()),
        ];
        let set = OscPacket::Message(OscMessage {
            addr: GUI_SET.into(),
            args,
        });
        let effects = host.handle_packet(set, from());
        let marks = effects.into_iter().filter_map(|e| match e {
            HostEffect::Emit { message, .. } => Some(message.args[3..].to_vec()),
            _ => None,
        });
        marks.collect::<Vec<_>>()
    };
    let named = r#"["13","10",0,500,0,"",0,"14","10",500,500,500,"",0]"#;
    let marked = ["marked", "13", "14"].map(|s| OscType::String(s.into()));
    assert_eq!(told(named), [marked.to_vec()]);
    let moved = r#"["13","10",9,500,0,"",0,"14","10",509,500,500,"",0]"#;
    assert!(told(moved).is_empty());
}

#[test]
fn closing_a_list_window_retires_its_summary_requests_before_another_opens() {
    let mut host = Host::new();
    let window = |sources: usize| {
        let lists: serde_json::Map<String, serde_json::Value> = (1..=sources)
            .map(|source| {
                (
                    source.to_string(),
                    serde_json::json!({"channels":1,"sample_rate":48000.0,
                "parts":[{"path":"/take.wav","start":0,"frames":1000,
                "source_channels":1,"source_frames":1000,"source_rate":48000.0}]}),
                )
            })
            .collect();
        serde_json::json!({"type":"window","children":[{"id":10,"type":"multitrack", "lists":lists}]}).to_string()
    };
    host.handle_packet(def_msg(1, &window(2)), from());
    let old: Vec<i32> = host.lists.keys().copied().collect();
    assert_eq!(old.len(), 2);
    assert!(host.take_relisted().is_empty());
    let mut fetches = super::fetch::BufferFetches::default();
    for key in &old {
        assert!(fetches.want_summary(*key, 256, 1, 1000, 48000.0).is_some());
    }
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_FREE.into(),
            args: vec![OscType::Int(1)],
        }),
        from(),
    );
    // The common front retires these before asking for the next picture.
    let retired = host.take_relisted();
    assert_eq!(retired.len(), 2);
    for key in retired {
        fetches.forget(key);
    }
    host.handle_packet(def_msg(1, &window(1)), from());
    let next = *host.lists.keys().next().unwrap();
    assert!(!old.contains(&next));
    assert!(
        fetches.want_summary(next, 256, 1, 1000, 48000.0).is_some(),
        "no request to a freed list may keep the new summary waiting"
    );
    assert!(
        host.take_relisted().is_empty(),
        "the new list is still retained"
    );
}

/// **A take is asked for again when another peer announces a write to
/// it**: the first ask can find the buffer empty, and the write is what
/// says its samples are there.
#[test]
fn a_take_written_by_another_peer_is_asked_for_again() {
    let mut host = Host::new();
    host.handle_packet(
        def_msg(
            1,
            r#"{"type":"window","title":"w","children":[
                {"id":10,"type":"multitrack",
                 "tracks":["one","",100,0,0,1,1, 0, 1],
                 "clips":["j","one",0,10,0,"",3]}]}"#,
        ),
        from(),
    );
    let ask = |host: &mut Host| {
        host.window_def_mut(1)
            .and_then(|t| t.find_mut(10))
            .and_then(|w| w.kind.as_samples_mut())
            .map(|el| el.ask_takes(false))
            .expect("a multitrack")
    };
    assert_eq!(ask(&mut host), vec![3], "the first repaint asks");
    assert!(ask(&mut host).is_empty(), "and the next does not");
    assert_eq!(host.forget_take(3), vec![1]);
    assert_eq!(ask(&mut host), vec![3], "written, it is asked for again");
    assert!(
        host.forget_take(4).is_empty(),
        "and a take nobody drew is nobody's"
    );
}

/// **A playhead reads the counter named on its view, its window, or the
/// host.** The segment publishes the device clock, which never stops, and
/// each transport's position, which holds while stopped, jumps on a locate
/// and wraps in a loop. A widget reads the one named on it or its nearest
/// ancestor, then its window's, then the host's default -- so one window
/// can hold two views playing two transports.
#[test]
fn a_playhead_reads_the_counter_named_nearest_it() {
    struct Both;
    impl BusSource for Both {
        fn control(&self, _index: usize) -> f32 {
            0.0
        }
        fn sample_clock(&self) -> f64 {
            48_000.0
        }
        fn transport_position(&self, transport: usize) -> f64 {
            1_200.0 + transport as f64
        }
    }
    const TWO: &str = r#"{"type":"window","children":[
        {"id":20,"type":"layout","flow":"row","children":[
            {"id":21,"type":"knob"},
            {"id":22,"type":"knob"}]},
        {"id":30,"type":"knob"}
    ]}"#;
    let mut host = Host::new();
    host.handle_packet(def_msg(1, TWO), from());
    let bus = Both;
    let clocks = |host: &Host| host.head_clocks(1, Some(&bus as &dyn BusSource));
    assert_eq!(clocks(&host).at(Some(21)), 48_000.0, "the host's default");

    host.set_head_clock(HeadClock::Transport(0));
    assert_eq!(clocks(&host).at(Some(21)), 1_200.0);
    host.set_head_clock_of(1, HeadClock::Transport(3));
    assert_eq!(clocks(&host).at(Some(30)), 1_203.0, "the window's");
    host.set_head_clock_of(20, HeadClock::Transport(1));
    host.set_head_clock_of(22, HeadClock::Device);
    let read = clocks(&host);
    assert_eq!(read.at(Some(21)), 1_201.0, "its ancestor's");
    assert_eq!(read.at(Some(22)), 48_000.0, "its own");
    assert_eq!(read.at(Some(30)), 1_203.0, "the window's still");
    assert_eq!(read.at(None), 1_203.0);
    assert_eq!(host.head_clock_of(1, Some(21)), HeadClock::Transport(1));
    let mut drawn = host.transports_drawn(1);
    drawn.sort();
    assert_eq!(drawn, [1, 3]);
    assert!(host.device_drawn(1));
    // No source at all is the same answer everywhere: nothing to read.
    assert_eq!(host.head_clocks(1, None).at(Some(21)), 0.0);

    // Freeing a widget forgets what was named on it.
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_FREE.into(),
            args: vec![OscType::Int(20)],
        }),
        from(),
    );
    assert_eq!(host.transports_drawn(1), [3]);
}

/// **A redefine forgets what a removed widget left, as a free does.** The
/// two used to prune different sets: a clock named on a widget that a
/// redefine dropped stayed named, and a transport stayed polled for it.
#[test]
fn a_redefine_forgets_a_removed_widget_like_a_free() {
    let mut host = Host::new();
    host.handle_packet(
        def_msg(
            1,
            r#"{"type":"window","children":[{"id":20,"type":"knob"},{"id":21,"type":"knob"}]}"#,
        ),
        from(),
    );
    host.set_head_clock_of(20, HeadClock::Transport(4));
    host.focus(1, 20);
    assert_eq!(host.transports_drawn(1), [4]);
    host.handle_packet(
        def_msg(
            1,
            r#"{"type":"window","children":[{"id":21,"type":"knob"}]}"#,
        ),
        from(),
    );
    assert!(
        host.transports_drawn(1).is_empty(),
        "the clock went with it"
    );
    assert!(!host.head_clocks.contains_key(&20));
    assert_eq!(host.focused(), None, "and so did the focus");
}

/// **A take at another rate than the engine's reads a transport as its
/// own frames.** The transport counts the engine's samples and the take is
/// read faster or slower to sound at its pitch, so 44.1 kHz under 48 kHz
/// draws its line at the position times 44.1 over 48 -- on the take's view
/// only, and not on the device clock, whose anchor is the engine's.
#[test]
fn a_take_at_another_rate_reads_the_transport_as_its_own_frames() {
    struct At;
    impl BusSource for At {
        fn control(&self, _index: usize) -> f32 {
            0.0
        }
        fn sample_clock(&self) -> f64 {
            96_000.0
        }
        fn transport_position(&self, _transport: usize) -> f64 {
            48_000.0
        }
    }
    const TAKES: &str = r#"{"type":"window","children":[
        {"id":10,"type":"signal","data":[0.0,0.0],
            "axes":{"x":{"sample_rate":44100.0}}},
        {"id":11,"type":"signal","data":[0.0,0.0],
            "axes":{"x":{"sample_rate":48000.0}}},
        {"id":12,"type":"knob"},
        {"id":13,"type":"pane","playhead_at":0,"axes":{"x":{"sample_rate":44100.0,"link":9}},"children":[]},
        {"id":14,"type":"field","axes":{"x":{"unit":"time","link":9}}},
        {"id":15,"type":"field","axes":{"x":{"unit":"time","link":8}}}
    ]}"#;
    let mut host = Host::new();
    host.handle_packet(def_msg(1, TAKES), from());
    host.set_head_clock_of(1, HeadClock::Transport(2));
    let clocks = |host: &Host| host.head_clocks(1, Some(&At as &dyn BusSource));
    assert_eq!(clocks(&host).at(Some(10)), 48_000.0, "no engine rate yet");

    host.server_rate = 48_000.0;
    let read = clocks(&host);
    assert_eq!(read.at(Some(10)), 44_100.0, "a second of the take");
    assert_eq!(read.at(Some(11)), 48_000.0, "the engine's rate");
    assert_eq!(read.at(Some(12)), 48_000.0, "no samples of its own");
    assert_eq!(read.at(Some(13)), 44_100.0, "a pane, as its take");
    assert_eq!(read.at(Some(14)), 44_100.0, "a ruler, as its axis");
    assert_eq!(read.at(Some(15)), 48_000.0, "an axis with no take on it");
    let clock = host.marks_of(14, &read).expect("the marks of its axis");
    assert!((clock.head - 1.0).abs() < 1e-9, "a second: {}", clock.head);

    // A locate of frame 25_021 sent the nearest engine sample, 27_234,
    // which scales back to 25_021.24: the line stands on the frame.
    struct Located;
    impl BusSource for Located {
        fn control(&self, _index: usize) -> f32 {
            0.0
        }
        fn transport_position(&self, _transport: usize) -> f64 {
            (25_021.0_f64 * 48_000.0 / 44_100.0).round()
        }
    }
    let located = host.head_clocks(1, Some(&Located as &dyn BusSource));
    assert_eq!(located.at(Some(10)), 25_021.0);

    // A transport that plays its take at another speed says so with its
    // position, and every view of it is that much further on.
    use clausters_core::timing::transport_pass::TransportReading;
    struct Faster;
    impl BusSource for Faster {
        fn control(&self, _index: usize) -> f32 {
            0.0
        }
        fn transport_reading(&self, _transport: usize) -> Option<TransportReading> {
            Some(TransportReading {
                position: 48_000,
                speed: 1.5,
                ..TransportReading::default()
            })
        }
    }
    let read = host.head_clocks(1, Some(&Faster as &dyn BusSource));
    assert_eq!(read.at(Some(13)), 66_150.0, "a pane");
    assert_eq!(read.at(Some(14)), 66_150.0, "its ruler");

    host.set_head_clock_of(1, HeadClock::Device);
    assert_eq!(clocks(&host).at(Some(10)), 96_000.0, "the device clock");
}

/// **A client says which counter a window's or a view's playheads read**,
/// by id. Before this the choice was fixed where the segment was opened,
/// so a host launched by a script drew the device clock and nothing else --
/// and a script driving the transport had to anchor the line itself, which
/// cannot express a locate or a loop.
#[test]
fn a_client_says_which_counter_the_playheads_read() {
    let mut host = Host::new();
    host.handle_packet(def_msg(1, TREE), from());
    assert_eq!(
        host.head_clock_of(1, None),
        HeadClock::Device,
        "the default"
    );

    let clock = |id: i32, which: &str, transport: Option<i32>| {
        let mut args = vec![OscType::Int(id), OscType::String(which.into())];
        args.extend(transport.map(OscType::Int));
        OscPacket::Message(OscMessage {
            addr: GUI_CLOCK.into(),
            args,
        })
    };
    assert!(
        !host
            .handle_packet(clock(1, "transport", None), from())
            .is_empty(),
        "the window redraws: the line it draws now means something else"
    );
    assert_eq!(
        host.head_clock_of(1, Some(10)),
        HeadClock::Transport(0),
        "transport 0 unnamed"
    );
    host.handle_packet(clock(10, "transport", Some(2)), from());
    assert_eq!(
        host.head_clock_of(1, Some(10)),
        HeadClock::Transport(2),
        "or the one named, on the view"
    );
    assert_eq!(host.head_clock_of(1, None), HeadClock::Transport(0));

    // A word the host does not know, and an id no window holds, leave it
    // drawing what it was drawing.
    assert!(
        host.handle_packet(clock(10, "nonsense", None), from())
            .is_empty()
    );
    assert!(
        host.handle_packet(clock(99, "device", None), from())
            .is_empty()
    );
    assert_eq!(host.head_clock_of(1, Some(10)), HeadClock::Transport(2));

    host.handle_packet(clock(10, "device", None), from());
    assert_eq!(host.head_clock_of(1, Some(10)), HeadClock::Device);
}

/// **The report's start frame rides as a long**, and a reader that took
/// only `Int` dropped every report without a word -- which is how a whole
/// wire looked like a drawing bug for an afternoon.
#[test]
fn a_stream_report_reads_the_start_frame_in_either_width() {
    let blob = OscType::Blob(vec![0u8; 12]); // one bucket, one channel
    let long = vec![
        OscType::Int(7),
        OscType::Long(512),
        OscType::Int(256),
        blob.clone(),
    ];
    let int = vec![
        OscType::Int(7),
        OscType::Int(512),
        OscType::Int(256),
        blob.clone(),
    ];
    for args in [long, int] {
        let (bufnum, start, bucket, stats) = stream_report(&args).expect("a report");
        assert_eq!((bufnum, start, bucket), (7, 512, 256));
        assert_eq!(stats.len(), 3);
    }
    assert!(
        stream_report(&[OscType::Int(7), OscType::Long(0), OscType::Int(256)]).is_none(),
        "a report without its blob is not one"
    );
}

/// The reply messages among a batch of effects.
fn replies(effects: Vec<HostEffect>) -> Vec<OscMessage> {
    effects
        .into_iter()
        .filter_map(|e| match e {
            HostEffect::Reply(m) => Some(m),
            _ => None,
        })
        .collect()
}

/// The def ids of any OpenWindow effects.
fn opened(effects: &[HostEffect]) -> Vec<i32> {
    effects
        .iter()
        .filter_map(|e| match e {
            HostEffect::OpenWindow(id) => Some(*id),
            _ => None,
        })
        .collect()
}

const TREE: &str = r#"{"type":"window","title":"Filter","children":[
    {"id":10,"type":"knob","label":"cutoff","min":20.0,"max":20000.0,"value":800.0}
]}"#;

/// A def names **any** widget, not only a window, and until now only a
/// window reached the typed tree the front draws -- so a def of anything
/// else was recorded, logged and invisible.
///
/// It is the one channel a widget that was not there can arrive by. Sending
/// it for the *window* rebuilds every widget in it, which is how a clip
/// appearing in one lane came to take the zoom, the scroll and the
/// selection of every other lane; splicing the subtree keeps all of that,
/// because everything outside it is the same object it was.
#[test]
fn a_def_of_a_widget_inside_a_window_is_spliced_into_what_the_front_draws() {
    const STACK: &str = r#"{"type":"window","children":[
        {"id":20,"type":"layout","flow":"col",
         "children":[{"id":30,"type":"knob","value":1.0}]},
        {"id":21,"type":"layout","flow":"col",
         "children":[{"id":40,"type":"knob","value":2.0}]}
    ]}"#;
    let mut host = Host::new();
    host.handle_packet(def_msg(1, STACK), from());

    // One column grows a second knob: a widget that was not there.
    let grown = r#"{"type":"layout","flow":"col","id":21,"children":[
        {"id":40,"type":"knob","value":2.0},
        {"id":41,"type":"knob","value":3.0}
    ]}"#;
    let effects = host.handle_packet(def_msg(21, grown), from());
    let tree = host.window_def(1).expect("the window is still open");
    assert!(
        tree.find(41).is_some(),
        "the new widget reached the tree the front draws"
    );
    assert!(
        tree.find(30).is_some(),
        "and the other column was not rebuilt out from under it"
    );
    assert!(
        effects
            .iter()
            .any(|e| matches!(e, HostEffect::OpenWindow(1))),
        "the window it belongs to is brought up to the tree: {effects:?}"
    );
}

/// A face this host cannot use is **not an error**: the embedded bitmap
/// face is the floor every build draws on, so `/gui_font` never fails a
/// client and never redraws a window it did not change. (A build without
/// the rasterizer takes the same path, one branch earlier.)
#[test]
fn a_typeface_the_host_cannot_read_leaves_it_drawing() {
    let mut host = Host::new();
    host.handle_packet(def_msg(1, TREE), from());
    let font = OscPacket::Message(OscMessage {
        addr: GUI_FONT.into(),
        args: vec![OscType::Blob(b"not a typeface".to_vec())],
    });
    assert!(
        host.handle_packet(font, from()).is_empty(),
        "nothing to redraw: the face did not change"
    );
    assert!(
        host.window_def(1).is_some(),
        "and the window is where it was"
    );
}

/// **Code takes a face of its own**: a `family` on `/gui_font` hands the
/// face to code's weights rather than to the interface, every window
/// redraws, an empty blob gives code the host's face back, and a family no
/// face is handed over for changes nothing.
#[cfg(feature = "font-atlas")]
#[test]
fn a_face_handed_over_for_code_draws_code() {
    let font = |args: Vec<OscType>| {
        OscPacket::Message(OscMessage {
            addr: GUI_FONT.into(),
            args,
        })
    };
    let mut host = Host::new();
    host.handle_packet(def_msg(1, TREE), from());
    let face = clausters_gui_draw::font::atlas::EMBEDDED.to_vec();
    let redraws =
        |effects: &[HostEffect]| effects.iter().any(|e| matches!(e, HostEffect::Redraw(1)));
    let effects = host.handle_packet(
        font(vec![
            OscType::Blob(face.clone()),
            OscType::String("mono".into()),
        ]),
        from(),
    );
    assert!(redraws(&effects), "{effects:?}");
    let effects = host.handle_packet(
        font(vec![OscType::Blob(face), OscType::String("prose".into())]),
        from(),
    );
    assert!(effects.is_empty(), "no such family: {effects:?}");
    let effects = host.handle_packet(
        font(vec![
            OscType::Blob(Vec::new()),
            OscType::String("mono".into()),
        ]),
        from(),
    );
    assert!(redraws(&effects), "the host's own face again: {effects:?}");
}

/// The two host-wide tables are verbs, not launch flags: a client hands one
/// over after the windows are up, and every window redraws -- which is the
/// half `--theme` could never do and the browser could only do by reaching
/// under its client to the binding.
#[test]
fn a_theme_the_host_is_handed_redraws_every_window() {
    let mut host = Host::new();
    host.handle_packet(def_msg(1, TREE), from());
    let before = host.theme.accent;
    let theme = OscPacket::Message(OscMessage {
        addr: GUI_THEME.into(),
        args: vec![OscType::String(r##"{"accent": "#ff0000"}"##.into())],
    });
    let effects = host.handle_packet(theme, from());
    assert_ne!(host.theme.accent, before, "the host's own base moved");
    assert_eq!(
        effects
            .iter()
            .filter(|e| matches!(e, HostEffect::Redraw(1)))
            .count(),
        1,
        "the open window redraws with it"
    );
}

/// **What a group stands on is the ground of all it holds**, a role that
/// follows the theme: a stack inside it washes itself in the same, a set
/// changes both, and with none they stand on the panel's role again.
#[test]
fn a_group_s_ground_is_the_ground_of_all_it_holds() {
    let def = r#"{"type":"window","children":[
        {"id":20,"type":"layout","ground":"field","children":[
            {"id":21,"type":"layout","flow":"stack","children":[{"type":"label","text":"a"}]}]}]}"#;
    let mut host = Host::new();
    host.handle_packet(def_msg(1, def), from());
    let grounds = |host: &Host| {
        let tree = host.window_def(1).expect("the window");
        [20, 21].map(|id| tree.find(id).unwrap().theme.as_ref().unwrap().panel)
    };
    let theme = host.theme.clone();
    assert_ne!(theme.field, theme.panel);
    assert_eq!(grounds(&host), [theme.field; 2]);
    host.handle_packet(
        set_msg(20, "ground", OscType::String("hover".into())),
        from(),
    );
    assert_eq!(grounds(&host), [theme.hover; 2]);
    host.handle_packet(set_msg(20, "ground", OscType::String("".into())), from());
    assert_eq!(grounds(&host), [theme.panel; 2]);
}

/// **An application is drawn in its own tables**: a scope's colors and sizes
/// hold in the windows that name it, a dialog put in one of them included,
/// and a window that enters or leaves a scope is drawn again in what it is
/// now in.
#[test]
fn a_scope_s_tables_hold_in_the_windows_that_name_it() {
    let window = |keys: &str| {
        format!(
            r#"{{"type":"window","keys":{keys},"children":[
                {{"id":20,"type":"layout","children":[{{"id":21,"type":"label","text":"a"}}]}}]}}"#
        )
    };
    let mut host = Host::new();
    host.handle_packet(def_msg(1, &window(r#"["editor"]"#)), from());
    host.handle_packet(def_msg(2, r#"{"type":"window","children":[]}"#), from());
    let send = |host: &mut Host, addr: &str, table: &str| {
        host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: addr.into(),
                args: vec![OscType::String(table.into())],
            }),
            from(),
        )
    };
    let accent = |host: &Host, window: i32, id: i32| {
        let tree = host.window_def(window).unwrap();
        tree.find(id).unwrap().theme.as_ref().unwrap().accent
    };
    host.set_ui_scale(1, 2.0);
    let (own, pad) = (host.theme.accent, host.metrics.pad);
    let red = [1.0, 0.0, 0.0, 1.0];

    let effects = send(
        &mut host,
        GUI_THEME,
        r##"{"editor": {"accent": "#ff0000"}}"##,
    );
    assert!(effects.iter().any(|e| matches!(e, HostEffect::Redraw(1))));
    send(&mut host, GUI_METRICS, r#"{"editor": {"pad": 11}}"#);
    assert_eq!(accent(&host, 1, 21), red);
    assert_eq!(accent(&host, 2, 2), own);
    assert_eq!(host.metrics_for(1).pad, 22.0, "at the window's own scale");
    assert_eq!(host.metrics_for(2).pad, pad);
    assert_eq!((host.theme.accent, host.metrics.pad), (own, pad));

    // a subtree defined into the window is in its scope
    host.handle_packet(def_msg(21, r#"{"type":"label","text":"b"}"#), from());
    assert_eq!(accent(&host, 1, 21), red);

    // the look moves under the scope's table
    host.choose_look(1, "theme_light").unwrap();
    assert_eq!(accent(&host, 1, 21), red);
    let ground = |host: &Host| {
        host.window_def(1)
            .unwrap()
            .theme
            .as_ref()
            .unwrap()
            .background
    };
    assert_eq!(ground(&host), host.theme.background);

    // out of the scope, and in it again
    let keys = |host: &mut Host, keys: &str| {
        host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: GUI_SET.into(),
                args: vec![
                    OscType::Int(1),
                    OscType::String("keys".into()),
                    OscType::String(keys.into()),
                ],
            }),
            from(),
        )
    };
    keys(&mut host, "[]");
    assert_ne!(accent(&host, 1, 21), red);
    assert_eq!(host.metrics_for(1).pad, pad * 2.0);
    keys(&mut host, r#"["editor"]"#);
    assert_eq!(accent(&host, 1, 21), red);
    assert_eq!(host.metrics_for(1).pad, 22.0);
}

/// **The reader's themes**: one in force in every window, an application's
/// own over it, by the menu's verbs; a script's in their place and given back;
/// and the tables in force read whole.
#[test]
fn a_theme_goes_in_force_whole_and_is_given_back() {
    struct Files;
    impl themes::Shelf for Files {
        fn read(&self) -> Vec<(String, String)> {
            let file = |name: &str, text: &str| (format!("{name}.toml"), text.to_string());
            vec![
                file("red", "look = \"light\"\n[theme]\naccent = \"#ff0000\""),
                file("wide", "[theme]\nring = \"#00ff00\"\n[metrics]\npad = 11"),
            ]
        }
    }
    let mut host = Host::new();
    host.keep_themes(Box::new(Files));
    host.handle_packet(
        def_msg(1, r#"{"type":"window","keys":["editor"],"children":[]}"#),
        from(),
    );
    host.handle_packet(
        def_msg(2, r#"{"type":"window","metrics":{"pad":3},"children":[]}"#),
        from(),
    );
    let own = host.metrics.pad;
    let ask = |host: &mut Host, request: &str| -> serde_json::Value {
        let effects = host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: GUI_STYLE.into(),
                args: vec![OscType::Int(7), OscType::String(request.into())],
            }),
            from(),
        );
        let reply = effects.iter().find_map(|e| match e {
            HostEffect::Reply(m) => Some(m.args[1].clone()),
            _ => None,
        });
        let Some(OscType::String(doc)) = reply else {
            panic!("no answer")
        };
        serde_json::from_str(&doc).unwrap()
    };
    let read = |host: &mut Host, scope: &str| ask(host, scope)["ok"].clone();

    let whole = read(&mut host, "{}");
    assert_eq!(whole["look"], "dark");
    assert_eq!(whole["themes"], serde_json::json!(["red", "wide"]));
    assert_eq!(whole["metrics"]["pad"], serde_json::json!(f64::from(own)));
    let roles = whole["theme"].as_object().unwrap().len();
    assert_eq!(roles, clausters_gui_draw::theme::Theme::NAMES.len());

    host.choose_look(1, "theme_use:red").unwrap();
    host.choose_look(1, "theme_here:wide").unwrap();
    assert!(host.choose_look(2, "theme_here:wide").is_err(), "no scope");
    assert!(host.choose_look(1, "theme_use:mauve").is_err());
    let every = read(&mut host, "{}");
    assert_eq!(
        (&every["look"], &every["name"]),
        (&"light".into(), &"red".into())
    );
    assert_eq!(every["theme"]["accent"], "#ff0000");
    let editor = read(&mut host, r#"{"scope": "editor"}"#);
    assert_eq!(editor["name"], "wide");
    assert_eq!(editor["theme"]["accent"], "#ff0000", "over the host's");
    assert_eq!(editor["theme"]["focus"], "#00ff00");
    assert_eq!(host.metrics_for(1).pad, 11.0);
    assert_eq!(host.metrics_for(2).pad, 3.0, "the window's own");

    // a script's, in place of the reader's, and given back
    let laid = ask(
        &mut host,
        r##"{"lay": {"look": "dark", "theme": {"accent": "#0000ff", "mauve": "#0000ff"}}}"##,
    );
    assert_eq!(laid["ok"]["look"], "dark");
    assert_eq!(laid["ok"]["theme"]["accent"], "#0000ff");
    assert_eq!(laid["ok"]["warnings"].as_array().unwrap().len(), 1);
    host.memory_read();
    assert_eq!(read(&mut host, "{}")["theme"]["accent"], "#0000ff");
    let back = ask(&mut host, r#"{"lay": null}"#);
    assert_eq!(back["ok"]["look"], "light");
    assert_eq!(back["ok"]["theme"]["accent"], "#ff0000");
    assert_eq!(
        ask(&mut host, r#"{"lay": "mauve"}"#)["error"]["type"],
        "value"
    );

    host.choose_look(1, "theme_use:").unwrap();
    let none = read(&mut host, "{}");
    assert!(none["name"].is_null());
    assert_eq!(
        none["look"], "light",
        "the look the theme chose is the reader's"
    );
}

/// A role the host does not know is reported and skipped, exactly as the
/// launch-time table's is -- the verb refuses nothing and never leaves a
/// window unpainted over a typo.
#[test]
fn an_unknown_role_is_skipped_rather_than_refused() {
    let mut host = Host::new();
    host.handle_packet(def_msg(1, TREE), from());
    let theme = OscPacket::Message(OscMessage {
        addr: GUI_THEME.into(),
        args: vec![OscType::String(r##"{"nonsense": "#ff0000"}"##.into())],
    });
    assert!(
        !host.handle_packet(theme, from()).is_empty(),
        "the window still redraws: the table was applied, one role short"
    );

    // And a payload that is not an object at all is the client's mistake,
    // so nothing happens rather than something partial.
    let bad = OscPacket::Message(OscMessage {
        addr: GUI_THEME.into(),
        args: vec![OscType::String("not json".into())],
    });
    assert!(host.handle_packet(bad, from()).is_empty());
}

/// The metrics table is the same verb for lengths, `scale` included -- the
/// reserved key that regenerates the whole set at a density.
#[test]
fn metrics_arrive_the_same_way_and_scale_regenerates_the_set() {
    let mut host = Host::new();
    host.handle_packet(def_msg(1, TREE), from());
    let before = host.metrics.pad;
    let metrics = OscPacket::Message(OscMessage {
        addr: GUI_METRICS.into(),
        args: vec![OscType::String(r#"{"scale": 2.0}"#.into())],
    });
    let effects = host.handle_packet(metrics, from());
    assert_ne!(host.metrics.pad, before, "every length regenerated");
    assert!(effects.iter().any(|e| matches!(e, HostEffect::Redraw(1))));
}

/// Motion is the host's, on by default and turned off or on again by
/// `/gui_motion`; off, no window is drawn for it.
#[test]
fn motion_is_the_hosts_and_the_wire_turns_it_off() {
    let mut host = Host::new();
    host.handle_packet(def_msg(1, TREE), from());
    assert!(host.motion());
    host.entrance_begin(1, 0.0, false);
    let part = super::motion::Part::Dialog(5);
    assert_eq!(host.entrance(1).map(|e| e.progress(&part)), Some(0.0));
    host.entrance_end(1, true);
    assert_eq!(host.entering(10.0), vec![1]);
    let off = |on: i32| {
        OscPacket::Message(OscMessage {
            addr: GUI_MOTION.into(),
            args: vec![OscType::Int(on)],
        })
    };
    host.handle_packet(off(0), from());
    assert!(!host.motion());
    assert!(
        host.entering(10.0).is_empty(),
        "off, nothing is drawn for it"
    );
    host.entrance_begin(1, 20.0, false);
    assert!(host.entrance(1).is_none(), "and nothing is kept");
    host.handle_packet(off(1), from());
    assert!(host.motion());
}

/// A `/gui_set` may carry its samples as a **blob**, which is the door a
/// client past the inline ceiling needs: a native one rewrites the file it
/// spilled to, and a page has no file. The bytes expand to exactly the
/// array the inline `data` prop would have held, so nothing downstream
/// learns a second shape -- what a live view then does with them is the
/// `data` path that already existed.
#[test]
fn a_set_carries_bulk_samples_as_a_blob() {
    const WAVE: &str = r#"{"type":"window","children":[
        {"id":20,"type":"waveform","data":[0.0,0.0]}
    ]}"#;
    let mut host = Host::new();
    host.handle_packet(def_msg(1, WAVE), from());

    let mut bytes = Vec::new();
    for s in [0.25f32, -0.5, 0.75] {
        bytes.extend_from_slice(&s.to_le_bytes());
    }
    let set = OscPacket::Message(OscMessage {
        addr: GUI_SET.into(),
        args: vec![
            OscType::Int(20),
            OscType::String("data".into()),
            OscType::Blob(bytes),
        ],
    });
    host.handle_packet(set, from());

    let widget = host.registry().get(20).expect("the widget is there");
    let Some(serde_json::Value::Array(data)) = widget.props.get("data") else {
        panic!("the blob did not become the samples: {:?}", widget.props);
    };
    let read: Vec<f64> = data.iter().filter_map(serde_json::Value::as_f64).collect();
    assert_eq!(read.len(), 3);
    assert!((read[1] + 0.5).abs() < 1e-6, "little-endian f32, in order");

    // A length that is not whole f32s is a client's mistake, and is dropped
    // rather than read as a shorter run: the pair never becomes a prop, so
    // the widget keeps the samples it had.
    let bad = OscPacket::Message(OscMessage {
        addr: GUI_SET.into(),
        args: vec![
            OscType::Int(20),
            OscType::String("data".into()),
            OscType::Blob(vec![1, 2, 3]),
        ],
    });
    host.handle_packet(bad, from());
    let after = host.registry().get(20).expect("still there");
    let Some(serde_json::Value::Array(kept)) = after.props.get("data") else {
        panic!("the samples went away");
    };
    assert_eq!(kept.len(), 3, "the ragged blob changed nothing");
}

#[test]
fn window_def_opens_a_window_and_stores_the_typed_def() {
    let mut host = Host::new();
    let effects = host.handle_packet(def_msg(1, TREE), from());
    assert_eq!(opened(&effects), vec![1], "a window root opens a window");
    assert_eq!(host.registry().len(), 2, "window + knob in the registry");
    assert!(
        host.window_def(1).is_some(),
        "the typed window def is stored"
    );
}

/// **A capture names a window and a path**: the host hands a window it has
/// to the front, which holds the GPU, and answers one it has not at once,
/// with the reason -- so a client waiting on the answer is never left
/// waiting on nothing.
#[test]
fn a_capture_goes_to_the_front_or_is_answered_with_why_not() {
    let mut host = Host::new();
    host.handle_packet(def_msg(1, TREE), from());
    let capture = |host: &mut Host, window: i32| {
        host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: GUI_CAPTURE.into(),
                args: vec![OscType::Int(window), OscType::String("shot.png".into())],
            }),
            from(),
        )
    };
    let effects = capture(&mut host, 1);
    let [HostEffect::Capture { window, path }] = &effects[..] else {
        panic!("the front is asked to draw it: {effects:?}");
    };
    assert_eq!((*window, path.as_str()), (1, "shot.png"));

    let answered = replies(capture(&mut host, 99));
    assert_eq!(answered.len(), 1);
    assert_eq!(answered[0].addr, GUI_CAPTURED);
    assert_eq!(
        answered[0].args,
        vec![
            OscType::Int(99),
            OscType::String("shot.png".into()),
            OscType::String("no such window".into()),
        ]
    );
}

/// **A hand played to a window is read once, here**: the kind, the point
/// (an int or a float, as a client writes it) and the modifiers, handed to
/// the front as one event -- and a word the host does not know, or a window
/// it does not have, is said and dropped rather than guessed at.
#[test]
fn a_pointer_event_is_read_and_handed_to_the_front() {
    let mut host = Host::new();
    host.handle_packet(def_msg(1, TREE), from());
    let pointer = |host: &mut Host, args: Vec<OscType>| {
        host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: GUI_POINTER.into(),
                args,
            }),
            from(),
        )
    };
    let s = |v: &str| OscType::String(v.into());
    let effects = pointer(
        &mut host,
        vec![
            OscType::Int(1),
            s("press"),
            OscType::Int(40),
            OscType::Float(12.5),
            s("shift+ctrl"),
        ],
    );
    let [
        HostEffect::Pointer {
            window: 1,
            kind: PointerKind::Press,
            x,
            y,
            mods,
        },
    ] = &effects[..]
    else {
        panic!("the front is handed the press: {effects:?}");
    };
    assert_eq!((*x, *y), (40.0, 12.5));
    assert_eq!(
        *mods,
        PointerMods {
            shift: true,
            ctrl: true,
            alt: false
        }
    );
    let plain = pointer(
        &mut host,
        vec![
            OscType::Int(1),
            s("release"),
            OscType::Float(1.0),
            OscType::Float(2.0),
        ],
    );
    assert!(matches!(
        &plain[..],
        [HostEffect::Pointer { kind: PointerKind::Release, mods, .. }] if *mods == PointerMods::default()
    ));
    for args in [
        vec![
            OscType::Int(1),
            s("hover"),
            OscType::Int(0),
            OscType::Int(0),
        ],
        vec![
            OscType::Int(1),
            s("move"),
            OscType::Int(0),
            OscType::Int(0),
            s("hyper"),
        ],
        vec![
            OscType::Int(99),
            s("move"),
            OscType::Int(0),
            OscType::Int(0),
        ],
        vec![OscType::Int(1), s("move"), OscType::Int(0)],
    ] {
        assert!(pointer(&mut host, args).is_empty(), "nothing guessed");
    }
}

/// **A scripted key is read as the key table spells it** (`/gui_keypress`) and a
/// typed text as a key per character (`/gui_text`): a letter is what the
/// keyboard gives under its modifiers, a newline is Enter, and a key, a
/// modifier or a character the host cannot type is said and dropped.
#[test]
fn a_key_and_a_text_are_read_and_handed_to_the_front() {
    use crate::host::widget::element::Key;
    let mut host = Host::new();
    host.handle_packet(def_msg(1, TREE), from());
    let send = |host: &mut Host, addr: &str, args: Vec<OscType>| {
        host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: addr.into(),
                args,
            }),
            from(),
        )
    };
    let s = |v: &str| OscType::String(v.into());
    let keys = |effects: &[HostEffect]| match effects {
        [
            HostEffect::Keys {
                window: 1,
                keys,
                mods,
            },
        ] => (keys.clone(), *mods),
        other => panic!("the front is handed the keys: {other:?}"),
    };
    let ctrl = PointerMods {
        ctrl: true,
        ..PointerMods::default()
    };
    let shift = PointerMods {
        shift: true,
        ..PointerMods::default()
    };
    for (args, want) in [
        (
            vec![OscType::Int(1), s("Z"), s("ctrl")],
            (Key::Char('z'), ctrl),
        ),
        (
            vec![OscType::Int(1), s("a"), s("shift")],
            (Key::Char('A'), shift),
        ),
        (
            vec![OscType::Int(1), s("a")],
            (Key::Char('a'), PointerMods::default()),
        ),
        (
            vec![OscType::Int(1), s(" ")],
            (Key::Char(' '), PointerMods::default()),
        ),
        (
            vec![OscType::Int(1), s("space")],
            (Key::Char(' '), PointerMods::default()),
        ),
        (
            vec![OscType::Int(1), s("enter")],
            (Key::Enter, PointerMods::default()),
        ),
        (
            vec![OscType::Int(1), s("Tab")],
            (Key::Tab, PointerMods::default()),
        ),
        (
            vec![OscType::Int(1), s("F5")],
            (Key::F(5), PointerMods::default()),
        ),
    ] {
        let (got, mods) = keys(&send(&mut host, GUI_KEYPRESS, args));
        assert_eq!((got, mods), (vec![want.0], want.1));
    }
    let (typed, mods) = keys(&send(
        &mut host,
        GUI_TEXT,
        vec![OscType::Int(1), s("A\u{e9}\nb")],
    ));
    assert_eq!(
        typed,
        vec![
            Key::Char('A'),
            Key::Char('\u{e9}'),
            Key::Enter,
            Key::Char('b')
        ]
    );
    assert_eq!(mods, PointerMods::default());
    for (addr, args) in [
        (GUI_KEYPRESS, vec![OscType::Int(1), s("hyper")]),
        (GUI_KEYPRESS, vec![OscType::Int(1), s("F13")]),
        (GUI_KEYPRESS, vec![OscType::Int(1), s("a"), s("hyper")]),
        (GUI_KEYPRESS, vec![OscType::Int(99), s("a")]),
        (GUI_KEYPRESS, vec![OscType::Int(1)]),
        (GUI_TEXT, vec![OscType::Int(1), s("a\u{7}b")]),
        (GUI_TEXT, vec![OscType::Int(99), s("ab")]),
    ] {
        assert!(send(&mut host, addr, args).is_empty(), "nothing guessed");
    }
}

/// A host antialiases what it draws unless it is told not to.
#[test]
fn a_host_draws_with_four_samples_unless_told() {
    assert_eq!(Host::new().msaa, crate::host::DEFAULT_MSAA);
    assert_eq!(crate::host::DEFAULT_MSAA, 4);
}

/// A window that names a `remember` key opens at the size it was last left
/// at, over what it declares and over what it holds; one that names none
/// keeps nothing, and a size under the window's floor is lifted to it.
#[test]
fn a_window_opens_at_the_size_it_was_left_at() {
    let mut host = Host::new();
    let kept = r#"{"type":"window","w":420,"h":300,"remember":"mixer","children":[
        {"id":10,"type":"slider","label":"mix"}
    ]}"#;
    host.handle_packet(def_msg(1, kept), from());
    assert_eq!(host.window_size(1), Some((420, 300)), "nothing kept yet");

    // made larger by a person on a display at 2: kept in logical pixels
    host.set_ui_scale(1, 2.0);
    host.window_resized(1, (1800, 1000));
    assert_eq!(host.remembered.size("mixer"), Some((900, 500)));

    // freed and opened again, under another id: the key is what is kept
    host.handle_packet(def_msg(2, kept), from());
    assert_eq!(host.window_size(2), Some((900, 500)));
    assert_eq!(host.window_size_px(2), None, "nothing to fit at its scale");

    // a window naming no key keeps nothing
    host.handle_packet(def_msg(3, TREE), from());
    host.window_resized(3, (999, 777));
    assert_eq!(host.window_size(3), Some((640, 360)));

    // a size smaller than the window's floor opens at the floor
    host.remembered.set_size("mixer", (1, 1));
    let (w, h) = host.window_size(2).unwrap();
    assert!(w > 1 && h > 1, "lifted to the floor: {w}x{h}");
}

/// **A window finds its widgets as they were left**: what a widget that
/// names itself keeps (a choice's index, a scroll's view, a view's
/// vertical window) is taken as the window is freed and set on the widget
/// of the same name the next time a window of the same key is defined,
/// under any id; a widget that names nothing is defined as its def says.
#[test]
fn a_window_finds_its_widgets_as_they_were_left() {
    let mut host = Host::new();
    let kept = r#"{"type":"window","w":420,"h":300,"remember":"mixer","children":[
        {"id":10,"type":"choice","options":["a","b","c"],"remember":"mode"},
        {"id":11,"type":"plane","axis":"both","content_w":2000,"content_h":2000,
         "remember":"page","children":[{"type":"label","text":"x"}]},
        {"id":12,"type":"toggle","label":"loose"},
        {"id":13,"type":"signal","view":"trace","data":[0.0,1.0,0.0,-1.0],
         "remember":{"name":"take","with":"application"}}
    ]}"#;
    host.handle_packet(def_msg(1, kept), from());
    let set = |host: &mut Host, id: i32, key: &str, value: Value| {
        let mut effects = Vec::new();
        assert!(host.set_props(id, vec![(key.into(), value)], &mut effects));
    };
    set(&mut host, 10, "index", Value::from(2));
    set(&mut host, 11, "view_y", Value::from(300.0));
    set(&mut host, 12, "value", Value::from(1));
    set(&mut host, 13, "y_start", Value::from(0.25));
    set(&mut host, 13, "y_len", Value::from(0.5));
    let state = |host: &Host, window: i32, id: i32| {
        host.window_def(window)
            .and_then(|tree| tree.find(id))
            .map(Widget::kept)
            .unwrap_or_default()
    };
    let before = (
        state(&host, 1, 10),
        state(&host, 1, 11),
        state(&host, 1, 13),
    );
    assert_eq!(before.0["index"], 2);
    assert_eq!(before.2["y_len"], 0.5);
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_FREE.into(),
            args: vec![OscType::Int(1)],
        }),
        from(),
    );
    // opened again under another id: the key and the names are what is kept
    host.handle_packet(def_msg(2, kept), from());
    assert_eq!(state(&host, 2, 10), before.0, "the choice");
    assert_eq!(
        state(&host, 2, 11)["view_y"],
        before.1["view_y"],
        "the scroll"
    );
    assert_eq!(state(&host, 2, 13), before.2, "the view's window");
    let loose = host.window_def(2).and_then(|t| t.find(12)).unwrap();
    let WidgetKind::Custom(el) = &loose.kind else {
        panic!()
    };
    assert_eq!(el.value(), Some(OscType::Int(0)), "it names nothing");
    // a redefinition keeps what is there now, and lays nothing over it
    set(&mut host, 10, "index", Value::from(0));
    host.handle_packet(def_msg(2, kept), from());
    assert_eq!(state(&host, 2, 10)["index"], 0);
}

/// **A widget that leaves the tree and comes back is as it was left**: a
/// panel closed is composed with nothing in it, and shown again its divider
/// stands where the hand put it. The window closed meanwhile keeps it too, and
/// so does one that opens with the panel closed.
#[test]
fn a_panel_shown_again_is_as_it_was_left() {
    let mut host = Host::new();
    let shown = r#"{"type":"window","w":420,"h":300,"remember":"Files","children":[
        {"id":4,"type":"layout","flow":"col","children":[
            {"id":5,"type":"layout","h":80,"remember":"list"},
            {"id":6,"type":"label","text":"x"}]}]}"#;
    let closed = r#"{"type":"window","w":420,"h":300,"remember":"Files","children":[
        {"id":6,"type":"label","text":"x"}]}"#;
    let height = |host: &Host| {
        let tree = host.window_def(1).expect("the window");
        tree.find(5).and_then(|w| w.kept().get("h").cloned())
    };
    host.handle_packet(def_msg(1, shown), from());
    let list = host.window_defs.get_mut(&1).unwrap().find_mut(5).unwrap();
    assert!(list.place.apply("h", &Value::from(140.0)));
    list.place.split_moved = true;
    assert_eq!(height(&host), Some(Value::from(140.0)));
    host.handle_packet(def_msg(1, closed), from());
    assert_eq!(height(&host), None);
    host.handle_packet(def_msg(1, shown), from());
    assert_eq!(height(&host), Some(Value::from(140.0)), "shown again");
    // the window closed with the panel away, and opened so
    host.handle_packet(def_msg(1, closed), from());
    let mut effects = Vec::new();
    host.free_own(1, &mut effects);
    host.handle_packet(def_msg(1, closed), from());
    host.handle_packet(def_msg(1, shown), from());
    assert_eq!(height(&host), Some(Value::from(140.0)), "another day");
}

/// **A window defined again keeps what a hand left its remembered widgets
/// as**, those with no id among them: a section folded and a strip scrolled
/// stay so when the owner composes the window again, though it states the
/// section's first fold.
#[test]
fn a_window_defined_again_keeps_its_folds_and_scrolls() {
    let mut host = Host::new();
    let def = r#"{"type":"window","w":420,"h":300,"children":[
        {"type":"plane","flow":"row","axis":"x","remember":"band","children":[
            {"type":"layout","title":"Mixer","frame":true,"collapsed":false,
             "remember":"Mixer","children":[{"id":5,"type":"label","text":"x"}]},
            {"type":"layout","title":"Groups","frame":true,"collapsed":false,
             "remember":"Groups","children":[
                {"type":"label","text":"a long row of words, wider than the window is"}]}
        ]}
    ]}"#;
    host.handle_packet(def_msg(1, def), from());
    let named = |host: &mut Host, name: &str, key: &str, value: Value| {
        let tree = host.window_defs.get_mut(&1).expect("the window");
        let mut stack = vec![tree];
        while let Some(w) = stack.pop() {
            if w.remember.as_ref().is_some_and(|r| r.name == name) {
                assert!(super::widget::apply_widget(w, key, &value), "{key}");
                return;
            }
            stack.extend(w.children.iter_mut());
        }
        panic!("no {name}");
    };
    named(&mut host, "Groups", "collapsed", Value::from(true));
    named(&mut host, "band", "view_x", Value::from(120.0));
    let state = |host: &Host, name: &str| {
        host.window_def(1)
            .and_then(|tree| {
                tree.descendants()
                    .find(|w| w.remember.as_ref().is_some_and(|r| r.name == name))
                    .map(Widget::kept)
            })
            .unwrap_or_default()
    };
    assert_eq!(state(&host, "Groups")["collapsed"], true);
    // the owner composes its window again, the section's first fold stated
    host.handle_packet(def_msg(1, def), from());
    assert_eq!(state(&host, "Groups")["collapsed"], true, "the fold");
    assert_eq!(state(&host, "Mixer")["collapsed"], false, "the other");
    assert_eq!(state(&host, "band")["view_x"], 120.0, "the scroll");
}

/// **A view on a timeline finds the window over it as it was left**, held
/// by its group, though the extent it is a window of is known only after
/// the window is defined again.
#[test]
fn a_timeline_view_finds_its_window_as_it_was_left() {
    let mut host = Host::new();
    let kept = r#"{"type":"window","remember":"take","children":[
        {"id":21,"type":"signal","view":"trace","link":1,"remember":"wave",
         "data":[0.0,1.0,0.0,-1.0]}]}"#;
    host.handle_packet(def_msg(1, kept), from());
    host.set_timeline_total(21, 1000);
    let mut effects = Vec::new();
    host.set_props(
        21,
        vec![
            ("view_start".into(), Value::from(300.0)),
            ("view_len".into(), Value::from(100.0)),
        ],
        &mut effects,
    );
    let nav = |host: &Host| {
        host.timeline_nav(21)
            .map(|(view, _)| (view.start, view.len))
    };
    assert_eq!(nav(&host), Some((300.0, 100.0)));
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_FREE.into(),
            args: vec![OscType::Int(1)],
        }),
        from(),
    );
    host.handle_packet(def_msg(2, kept), from());
    host.set_timeline_total(21, 1000);
    assert_eq!(nav(&host), Some((300.0, 100.0)));
}

/// **What a widget keeps with the document is its owner's**: told as
/// `"kept" json` once it moved and only then, never kept by the host, and
/// handed back in the window's `kept` prop (at a def or a set) onto the
/// widgets of those names, which is then not told back.
#[test]
fn what_a_window_keeps_with_its_document_is_told_and_handed_back() {
    let mut host = Host::new();
    let doc = r#"{"type":"window","remember":"Audio","children":[
        {"id":10,"type":"choice","options":["a","b","c"],
         "remember":{"name":"mode","with":"document"}},
        {"id":11,"type":"choice","options":["a","b"],"remember":"look"}
    ]}"#;
    host.handle_packet(def_msg(1, doc), from());
    assert_eq!(host.kept_to_tell(1), None, "nothing moved");
    let mut effects = Vec::new();
    host.set_props(10, vec![("index".into(), Value::from(2))], &mut effects);
    host.set_props(11, vec![("index".into(), Value::from(1))], &mut effects);
    let told = host.kept_to_tell(1).expect("the mode moved");
    let OscType::String(verb) = &told[0] else {
        panic!("{told:?}")
    };
    assert_eq!(verb, "kept");
    let OscType::String(text) = &told[1] else {
        panic!("{told:?}")
    };
    let state: Value = serde_json::from_str(text).unwrap();
    assert_eq!(state["mode"]["index"], 2);
    assert!(
        state.get("look").is_none(),
        "the application's is the host's"
    );
    assert_eq!(host.kept_to_tell(1), None, "told once");

    // freed: the host keeps none of it
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_FREE.into(),
            args: vec![OscType::Int(1)],
        }),
        from(),
    );
    assert!(!host.remembered.widgets("Audio").contains_key("mode"));
    host.handle_packet(def_msg(2, doc), from());
    let index =
        |host: &Host| host.window_def(2).and_then(|t| t.find(10)).unwrap().kept()["index"].clone();
    assert_eq!(index(&host), 0, "opened with no document's state");

    // handed back by the owner, at a set and at a def: laid, and not told back
    let handed = Value::from(r#"{"mode":{"index":1}}"#);
    host.set_props(2, vec![("kept".into(), handed)], &mut effects);
    assert_eq!(index(&host), 1);
    assert_eq!(host.kept_to_tell(2), None);
    let with_kept = doc.replacen(
        r#""remember":"Audio","#,
        r#""remember":"Audio","kept":{"mode":{"index":2}},"#,
        1,
    );
    host.handle_packet(def_msg(2, &with_kept), from());
    assert_eq!(index(&host), 2);
    assert_eq!(host.kept_to_tell(2), None);
}

/// **An owner keeps an entry of the project the host is in**, under its own
/// key (`/gui_keep`): read back, taken away by a null, and refused where the
/// host is in no project.
#[test]
fn an_owner_keeps_an_entry_of_the_project() {
    let mut host = Host::new();
    let keep = |host: &mut Host, args: Vec<OscType>| -> Value {
        let effects = host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: GUI_KEEP.into(),
                args,
            }),
            from(),
        );
        let reply = effects
            .iter()
            .find_map(|effect| match effect {
                HostEffect::Send { msg, .. } | HostEffect::Reply(msg) => Some(msg.clone()),
                _ => None,
            })
            .expect("answered");
        let OscType::String(text) = &reply.args[1] else {
            panic!("{reply:?}")
        };
        serde_json::from_str(text).unwrap()
    };
    let s = |text: &str| OscType::String(text.into());
    let refused = keep(&mut host, vec![OscType::Int(1), s("editor")]);
    assert!(refused.get("error").is_some(), "{refused}");
    let folder = std::env::temp_dir().join("a-project-never-written");
    host.set_project(Some(clausters_core::formats::project::Project::told(
        folder,
    )))
    .unwrap();
    let read = keep(&mut host, vec![OscType::Int(2), s("editor")]);
    assert_eq!(read["ok"]["entry"], Value::Null);
    keep(
        &mut host,
        vec![OscType::Int(3), s("editor"), s(r#"{"open":["a.py"]}"#)],
    );
    let read = keep(&mut host, vec![OscType::Int(4), s("editor")]);
    assert_eq!(read["ok"]["entry"]["open"][0], "a.py");
    keep(&mut host, vec![OscType::Int(5), s("editor"), s("null")]);
    let read = keep(&mut host, vec![OscType::Int(6), s("editor")]);
    assert_eq!(read["ok"]["entry"], Value::Null);
}

/// **A project is held by one program at a time**: a second does not start
/// in it nor go to it, is told who holds it, and the holder brings its window
/// to the front; let go of, the project can be gone to.
#[test]
fn a_project_is_held_by_one_host_at_a_time() {
    use crate::host::holder::memory::{Machine, Memory};
    use clausters_core::formats::project::Project;
    use std::sync::{Arc, Mutex};

    let dir = std::env::temp_dir().join(format!("host-held-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let one = Project::create(&dir.join("one")).unwrap();
    let two = Project::create(&dir.join("two")).unwrap();
    let root = |p: &Project| p.root().to_string_lossy().into_owned();
    let machine = Arc::new(Mutex::new(Machine::default()));
    let program = |me: u32| {
        let mut host = Host::new();
        host.hold_projects(Box::new(Memory {
            machine: machine.clone(),
            me,
        }));
        host.handle_packet(def_msg(1, TREE), from());
        host
    };
    let raised = |host: &mut Host| {
        host.take_effects()
            .iter()
            .any(|e| matches!(e, HostEffect::Raise(1)))
    };
    let go = |host: &mut Host, seq: i32, folder: &str| -> Value {
        let fx = host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: GUI_PROJECT.into(),
                args: vec![OscType::Int(seq), OscType::String(folder.into())],
            }),
            from(),
        );
        let reply = fx
            .iter()
            .find_map(|effect| match effect {
                HostEffect::Send { msg, .. } | HostEffect::Reply(msg) => Some(msg.clone()),
                _ => None,
            })
            .expect("answered");
        let OscType::String(text) = &reply.args[1] else {
            panic!("{reply:?}")
        };
        serde_json::from_str(text).unwrap()
    };

    let mut first = program(1);
    first.set_project(Some(one.clone())).unwrap();
    let mut second = program(2);
    let why = second.set_project(Some(one.clone())).unwrap_err();
    assert!(why.contains(&root(&one)), "{why}");
    assert_eq!(second.project(), None, "it starts in none");
    assert!(raised(&mut first), "the holder comes to the front");
    assert!(!raised(&mut second));

    assert_eq!(go(&mut second, 1, &root(&two))["ok"]["root"], root(&two));
    let refused = go(&mut second, 2, &root(&one));
    assert_eq!(refused["error"]["type"], "command", "{refused}");
    assert_eq!(second.project(), Some(&two), "it stays");
    assert!(raised(&mut first));

    // let go of, it is free; the project left is too
    assert_eq!(go(&mut first, 3, "")["ok"]["root"], Value::Null);
    assert_eq!(go(&mut second, 4, &root(&one))["ok"]["root"], root(&one));
    assert_eq!(go(&mut first, 5, &root(&two))["ok"]["root"], root(&two));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A window asks for what it declared -- and, with `hug`, for what it holds
/// on the axes its content settles, keeping the declared number on the
/// others. This is the workaround it retires: a single control in a window
/// used to need `weight` to stop being a strip under an empty pane, and now
/// the pane is the control's own size.
#[test]
fn a_hugging_window_asks_for_the_size_of_its_content() {
    let mut host = Host::new();
    host.handle_packet(def_msg(1, TREE), from());
    assert_eq!(host.window_size(1), Some((640, 360)), "the defaults");

    let hugging = r#"{"type":"window","w":420,"hug":1,"children":[
        {"id":10,"type":"knob","label":"cutoff","min":20.0,"max":20000.0,"value":800.0}
    ]}"#;
    host.handle_packet(def_msg(2, hugging), from());
    let (kw, kh) = host.window_size(2).expect("a window asks for a size");
    let knob = host.window_def(2).unwrap().hug_size(&host.metrics, 1.0);
    // The content **plus the status bar**: a window fitted to what it holds
    // is fitted to the chrome under it too, or the band would be taken out
    // of the pixels the knob was measured to need. A window is whole pixels,
    // so it takes the next one up of what a line of text made fractional.
    assert_eq!(
        (kw as f32, kh as f32),
        (
            knob.0.unwrap().ceil(),
            (knob.1.unwrap() + host.metrics.status_h).ceil()
        ),
    );
    assert!(kw < 420 && kh < 360, "the window is the knob: {kw}x{kh}");

    // The declared number is what stands where the content is elastic: a
    // horizontal slider spans whatever track it is given, and says so.
    let along = r#"{"type":"window","w":420,"hug":1,"children":[
        {"id":11,"type":"slider","label":"mix"}
    ]}"#;
    host.handle_packet(def_msg(3, along), from());
    let (w, h) = host.window_size(3).expect("a window asks for a size");
    assert_eq!(w, 420, "nothing under it knows a width");
    assert!(h < 360, "and it is a strip, not the default pane: {h}");

    // The second half of the question: once the shell has written a scale,
    // the answer is measured with the table the layout will actually use.
    // Only a hugging window has one -- a window that declared its size is
    // not to be resized under it.
    assert_eq!(host.window_size_px(1), None, "nothing to fit");
    host.set_ui_scale(2, 1.25);
    let (pw, ph) = host.window_size_px(2).expect("a hugging window is asked");
    let at_scale = host
        .window_def(2)
        .unwrap()
        .hug_size(host.metrics_for(2), 1.25);
    // Through the same rounding the accessor does: a window is asked for in
    // whole pixels and the measurement is not (a scaled text size need not
    // land on one), so comparing the raw float only ever passed by luck.
    assert_eq!(
        (pw as f32, ph as f32),
        (
            at_scale.0.unwrap().ceil().max(1.0),
            (at_scale.1.unwrap() + host.metrics_for(2).status_h)
                .ceil()
                .max(1.0)
        )
    );
    assert!(
        pw as f32 >= kw as f32 * 1.25 - 1.0 && ph as f32 >= kh as f32 * 1.25 - 1.0,
        "the exact answer is not allowed to come out under the estimate:              {pw}x{ph} vs {kw}x{kh} at 1.25"
    );
}

#[test]
fn def_then_query_replies_with_gui_info() {
    let mut host = Host::new();
    host.handle_packet(def_msg(1, TREE), from());

    let query = OscPacket::Message(OscMessage {
        addr: GUI_QUERY.into(),
        args: vec![OscType::Int(10)],
    });
    let out = replies(host.handle_packet(query, from()));
    assert_eq!(out.len(), 1);
    let info = &out[0];
    assert_eq!(info.addr, GUI_INFO);
    assert_eq!(info.args[0], OscType::Int(10));
    assert_eq!(info.args[1], OscType::String("knob".into()));
    // The reply carries the knob's props as k/v pairs, ints and fractions
    // kept apart; `value` is a fraction, and a double.
    let pos = info
        .args
        .iter()
        .position(|a| *a == OscType::String("value".into()))
        .expect("value key present");
    assert_eq!(info.args[pos + 1], OscType::Double(800.0));
}

/// **A query answers what the widget is, not what it was defined as.** A
/// gesture writes the render tree and never the document, so a dragged
/// control used to report its def-time value forever -- which is the one
/// answer a script cannot check any other way.
#[test]
fn a_query_reports_what_a_gesture_left_behind() {
    use crate::host::gestures::{GestureCtx, Gestures};

    let mut host = Host::new();
    host.handle_packet(
        def_msg(
            1,
            r#"{"type":"window","margin":0,"children":[
                {"id":10,"type":"slider","min":0.0,"max":1.0,"value":0.0}]}"#,
        ),
        from(),
    );
    let queried = |host: &mut Host, key: &str| -> Option<OscType> {
        let out = replies(host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: GUI_QUERY.into(),
                args: vec![OscType::Int(10)],
            }),
            from(),
        ));
        let args = &out[0].args;
        let at = args
            .iter()
            .position(|a| *a == OscType::String(key.into()))?;
        args.get(at + 1).cloned()
    };
    assert_eq!(queried(&mut host, "value"), Some(OscType::Double(0.0)));

    // Drag the slider to the right end of the groove it was actually
    // placed on, so the press lands where the renderer drew it.
    let rect = host
        .layout_window(1, 400, 200)
        .unwrap()
        .iter()
        .find(|p| p.widget.id == Some(10))
        .expect("the slider is placed")
        .rect;
    let mut g = Gestures::default();
    let ctx = GestureCtx::new(1, 400, 200);
    let (x, y) = (
        (rect.x + rect.w - 2.0) as f64,
        (rect.y + rect.h * 0.5) as f64,
    );
    g.press(&mut host, &ctx, x, y);
    g.release(&mut host, &ctx, x, y);
    let dragged = match queried(&mut host, "value") {
        Some(OscType::Double(v)) => v,
        other => panic!("no float value: {other:?}"),
    };
    assert!(
        dragged > 0.5,
        "the query reports the drag, not the def: {dragged}"
    );

    // ...and a `/gui_set` still wins, because it writes both surfaces.
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_SET.into(),
            args: vec![
                OscType::Int(10),
                OscType::String("value".into()),
                OscType::Float(0.25),
            ],
        }),
        from(),
    );
    assert_eq!(queried(&mut host, "value"), Some(OscType::Double(0.25)));
}

#[test]
fn query_for_unknown_id_still_answers() {
    let mut host = Host::new();
    let query = OscPacket::Message(OscMessage {
        addr: GUI_QUERY.into(),
        args: vec![OscType::Int(42)],
    });
    let out = replies(host.handle_packet(query, from()));
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].args[0], OscType::Int(42));
    assert_eq!(out[0].args[1], OscType::String(String::new()));
}

/// One host, one logical table, one resolved table per window -- and the
/// shell is the only side that says what a window's scale is.
#[test]
fn each_window_resolves_the_table_at_its_own_scale() {
    let mut host = Host::new();
    host.handle_packet(def_msg(1, TREE), from());
    host.handle_packet(def_msg(2, TREE), from());
    assert_eq!(host.ui_scale(1), 1.0, "no shell has reported one yet");
    assert_eq!(host.metrics_for(1), &host.metrics);

    assert!(host.set_ui_scale(1, 2.0));
    assert!(!host.set_ui_scale(1, 2.0), "the same scale changes nothing");
    assert_eq!(host.ui_scale(1), 2.0);
    assert_eq!(host.metrics_for(1).control_h, host.metrics.control_h * 2.0);
    assert_eq!(
        host.metrics_for(2),
        &host.metrics,
        "the other window is on its own display"
    );

    // A new logical table (a `[gui.metrics]` overlay, the browser's
    // `metrics(json)`) reaches every window at the scale it is on.
    let sizes = serde_json::json!({"control_h": 30.0});
    host.lay_metrics(style::Layer::Config, sizes.as_object().unwrap());
    assert_eq!(host.metrics_for(1).control_h, 60.0);
    assert_eq!(host.metrics_for(2).control_h, 30.0);

    // Freeing the window drops what the shell reported for it.
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_FREE.into(),
            args: vec![OscType::Int(1)],
        }),
        from(),
    );
    assert_eq!(host.ui_scale(1), 1.0);
}

#[test]
fn set_updates_a_live_widget() {
    let mut host = Host::new();
    host.handle_packet(def_msg(1, TREE), from());
    let set = OscPacket::Message(OscMessage {
        addr: GUI_SET.into(),
        args: vec![
            OscType::Int(10),
            OscType::String("value".into()),
            OscType::Float(440.0),
        ],
    });
    host.handle_packet(set, from());
    assert_eq!(
        host.registry().get(10).unwrap().props["value"],
        Value::from(440.0)
    );
}

#[test]
fn free_drops_the_subtree_and_closes_the_window() {
    let mut host = Host::new();
    host.handle_packet(def_msg(1, TREE), from());
    let free = OscPacket::Message(OscMessage {
        addr: GUI_FREE.into(),
        args: vec![OscType::Int(1)],
    });
    let effects = host.handle_packet(free, from());
    assert!(
        effects
            .iter()
            .any(|e| matches!(e, HostEffect::CloseWindow(1))),
        "freeing a window def closes its window"
    );
    assert!(host.registry().is_empty());
    assert!(host.window_def(1).is_none());
}

#[test]
fn waveform_blob_rides_the_def_message() {
    let mut host = Host::new();
    let blob: Vec<u8> = [0.5f32, -0.5]
        .iter()
        .flat_map(|x| x.to_le_bytes())
        .collect();
    let json = r#"{"type":"window","children":[{"id":9,"type":"signal","view":"trace","blob":0}]}"#;
    let msg = OscPacket::Message(OscMessage {
        addr: GUI_DEF.into(),
        args: vec![
            OscType::Int(2),
            OscType::String(json.into()),
            OscType::Blob(blob),
        ],
    });
    let effects = host.handle_packet(msg, from());
    assert_eq!(opened(&effects), vec![2]);
    let tree = host.window_def(2).unwrap();
    let data = tree.children[0]
        .signal()
        .and_then(|el| el.source.data())
        .expect("expected a waveform");
    assert_eq!(&data.samples[..], &[0.5, -0.5]);
}

#[test]
fn named_def_persists_and_gui_load_reinstantiates_it() {
    let mut dir = std::env::temp_dir();
    dir.push(format!(
        "clausters_gui_host_store_{:?}",
        std::time::Instant::now()
    ));
    let store = native::store::GuiStore::open(&dir).unwrap();
    let mut host = Host::new().with_store(store);

    // A named GuiDef auto-persists on /gui_def.
    let tree = r#"{"type":"window","name":"inst","title":"I","children":[
        {"id":10,"type":"knob","value":0.5}
    ]}"#;
    host.handle_packet(def_msg(3, tree), from());
    assert!(host.window_def(3).is_some());

    // Free it: the live def is gone, but the persisted copy remains.
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_FREE.into(),
            args: vec![OscType::Int(3)],
        }),
        from(),
    );
    assert!(host.window_def(3).is_none());

    // /gui_load rebuilds it under its saved id and reopens the window.
    let effects = host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_LOAD.into(),
            args: vec![OscType::String("inst".into())],
        }),
        from(),
    );
    assert_eq!(opened(&effects), vec![3], "loading reopens the window");
    assert!(host.window_def(3).is_some());

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn bundle_is_unwrapped_in_order() {
    use clausters_core::wire::osc::{IMMEDIATE, OscBundle};
    let mut host = Host::new();
    let bundle = OscPacket::Bundle(OscBundle {
        timetag: IMMEDIATE,
        content: vec![
            def_msg(1, TREE),
            OscPacket::Message(OscMessage {
                addr: GUI_QUERY.into(),
                args: vec![OscType::Int(1)],
            }),
        ],
    });
    let out = replies(host.handle_packet(bundle, from()));
    assert_eq!(out.len(), 1, "the query inside the bundle is answered");
    assert_eq!(out[0].args[1], OscType::String("window".into()));
}

fn ack_msg(args: Vec<OscType>) -> OscPacket {
    OscPacket::Message(OscMessage {
        addr: GUI_ACK.into(),
        args,
    })
}

#[test]
fn an_acknowledgement_retires_what_it_covers_and_records_the_state() {
    let mut host = Host::new();
    host.definers.insert(1, ClientId::Web(0));
    let a = host.stamp(1, 10);
    let b = host.stamp(1, 11);

    host.handle_packet(
        ack_msg(vec![
            OscType::Int(a),
            OscType::Int(7),
            OscType::Int(4),
            OscType::Int(2),
            OscType::String("snapped to the grid".into()),
        ]),
        ClientId::Web(0),
    );

    // One rule and no branch: everything at or below the stamp is settled,
    // and what is still out stays out.
    assert!(!host.outbox.borrow().is_pending(1, 10));
    assert!(host.outbox.borrow().is_pending(1, 11));
    assert_eq!(host.outbox.borrow().pending()[0].seq, b);

    let last = host.last_said(1).expect("the owner said something");
    assert_eq!(last.doc_version, 7);
    assert_eq!(last.generations.get(&4), Some(&2));
    assert_eq!(last.reason.as_deref(), Some("snapped to the grid"));
}

#[test]
fn an_acknowledgement_with_nothing_to_say_is_still_an_acknowledgement() {
    // A refusal *is* this message: the owner pushed the previous value and
    // stamped it, so there is no reason and no generation to report -- and
    // the pending edit must still retire, or the host waits forever on an
    // answer it already has.
    let mut host = Host::new();
    host.definers.insert(1, ClientId::Web(0));
    let seq = host.stamp(1, 10);
    host.handle_packet(
        ack_msg(vec![OscType::Int(seq), OscType::Int(0)]),
        ClientId::Web(0),
    );
    assert!(host.outbox.borrow().pending().is_empty());
    assert_eq!(host.last_said(1).unwrap().reason, None);
}

#[test]
fn a_malformed_acknowledgement_changes_nothing() {
    let mut host = Host::new();
    host.definers.insert(1, ClientId::Web(0));
    host.stamp(1, 10);
    host.handle_packet(ack_msg(vec![]), ClientId::Web(0));
    assert_eq!(host.outbox.borrow().pending().len(), 1);
}

#[test]
fn freeing_a_window_drops_the_edits_it_had_in_flight() {
    let mut host = Host::new();
    host.handle_packet(
        def_msg(1, r#"{"type":"window","children":[]}"#),
        ClientId::Web(0),
    );
    host.stamp(1, 10);
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_FREE.into(),
            args: vec![OscType::Int(1)],
        }),
        ClientId::Web(0),
    );
    assert!(host.outbox.borrow().pending().is_empty());
}

#[test]
fn redefining_a_window_drops_the_edits_it_had_in_flight() {
    // Found while writing the owner's side of the version check: a redefine replaces the
    // whole tree, so an edit in flight against the old one has nothing to
    // resolve to -- its widget may be gone, or its id may now belong to
    // something else. The owner answers nothing for it, so without this the
    // pending set stays open against an acknowledgement never coming.
    let mut host = Host::new();
    host.handle_packet(
        def_msg(1, r#"{"type":"window","children":[]}"#),
        ClientId::Web(0),
    );
    host.stamp(1, 10);
    let other = host.stamp(2, 20);
    host.handle_packet(
        def_msg(1, r#"{"type":"window","children":[]}"#),
        ClientId::Web(0),
    );
    let outbox = host.outbox.borrow();
    assert_eq!(outbox.pending().len(), 1, "only that window's");
    assert_eq!(outbox.pending()[0].seq, other);
}

fn bind_msg(id: i32, target: Vec<OscType>) -> OscPacket {
    let mut args = vec![OscType::Int(id)];
    args.extend(target);
    OscPacket::Message(OscMessage {
        addr: GUI_BIND.into(),
        args,
    })
}

#[test]
fn bound_widget_forwards_to_the_audio_server_and_unbinds() {
    use clausters_core::wire::osc::decode_packet;
    use std::net::UdpSocket;
    use std::time::Duration;

    // A throwaway socket standing in for the audio server, to capture the
    // message a bound widget forwards (one process, so loopback delivers).
    let fake_server = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
    fake_server
        .set_read_timeout(Some(Duration::from_millis(500)))
        .unwrap();
    let leg = ServerLeg::connect(fake_server.local_addr().unwrap()).unwrap();

    let mut host = Host::new().with_server(leg);
    host.handle_packet(def_msg(1, TREE), from()); // a window with knob id 10

    host.handle_packet(
        bind_msg(
            10,
            vec![
                OscType::String("server".into()),
                OscType::String("/node_set".into()),
                OscType::Int(1000),
                OscType::String("cutoff".into()),
            ],
        ),
        from(),
    );
    assert!(host.is_bound(10));

    // A value change goes straight to the server (bypassing the script).
    assert!(host.forward(10, OscType::Float(440.0)));
    let mut buf = [0u8; 1024];
    let (len, _) = fake_server.recv_from(&mut buf).expect("forwarded datagram");
    let msg = match decode_packet(&buf[..len]).unwrap() {
        OscPacket::Message(m) => m,
        other => panic!("expected a message, got {other:?}"),
    };
    assert_eq!(msg.addr, "/node_set");
    assert_eq!(
        msg.args,
        vec![
            OscType::Int(1000),
            OscType::String("cutoff".into()),
            OscType::Float(440.0)
        ]
    );

    // Unbinding (no target) restores the event path: forward stops handling.
    host.handle_packet(bind_msg(10, vec![]), from());
    assert!(!host.is_bound(10));
    assert!(!host.forward(10, OscType::Float(1.0)));
}

fn set_msg(id: i32, key: &str, value: OscType) -> OscPacket {
    OscPacket::Message(OscMessage {
        addr: GUI_SET.into(),
        args: vec![OscType::Int(id), OscType::String(key.into()), value],
    })
}

/// **A def's pages and their picker share a parameter**: a script's set of
/// it, of the picker or of the parameter, shows on both, and the query of any
/// answers it.
#[test]
fn a_stack_reads_the_parameter_its_picker_shows() {
    const TABS: &str = r#"{"type":"window","params":[{"id":50,"value":0,"label":"view"}],
        "children":[
        {"id":10,"type":"toggle","value":{"param":50}},
        {"id":20,"type":"layout","flow":"stack","index":{"param":50},"children":[
            {"id":21,"type":"label","text":"one"},
            {"id":22,"type":"label","text":"two"}]}]}"#;
    let mut host = Host::new();
    host.handle_packet(def_msg(1, TABS), from());
    let page = |host: &Host| match host.window_def(1).unwrap().find(20).unwrap().kind {
        widget::WidgetKind::Stack { index, .. } => index,
        ref other => panic!("expected a stack, got {other:?}"),
    };
    let effects = host.handle_packet(set_msg(50, "value", OscType::Int(1)), from());
    assert!(effects.iter().any(|e| matches!(e, HostEffect::Redraw(1))));
    assert_eq!(page(&host), 1);
    assert_eq!(host.live_props(10)["value"], serde_json::json!(true));
    // a set of the control states the parameter it shows
    host.handle_packet(set_msg(10, "value", OscType::Int(0)), from());
    assert_eq!(page(&host), 0);
    assert_eq!(host.live_props(50)["value"], serde_json::json!(0));
    assert_eq!(host.registry().get(10).unwrap().props["label"], "view");
}

/// A hidden page is still on the axis: a `stack` skips a page's *layout*,
/// not its membership, so a scroll bound to one view moves the one behind
/// it too and a switch shows it already there. Same property as the GPU
/// slot it keeps -- both are read from the tree, not from the placements.
#[test]
fn a_hidden_stack_page_still_belongs_to_its_navigation_group() {
    const PAGES: &str = r#"{"type":"window","children":[
        {"id":20,"type":"layout","flow":"stack","index":0,"children":[
            {"id":21,"type":"signal","view":"trace","data":[0.0,1.0,0.0,-1.0,0.0,1.0,0.0,-1.0],"link":1},
            {"id":22,"type":"signal","view":"spectrogram","data":[0.0,1.0,0.0,-1.0,0.0,1.0,0.0,-1.0],"link":1}]}]}"#;
    let mut host = Host::new();
    host.handle_packet(def_msg(1, PAGES), from());
    let nav = |host: &Host, id: i32| {
        host.timelines()
            .nav(timeline::group_key(id, Some(1)))
            .expect("a linked view is on a group")
    };
    // The extent is the front's to report (it is the loaded data's), so a
    // headless test says it: eight samples on the axis.
    host.set_timeline_total(21, 8);
    host.set_timeline_total(22, 8);
    // One group, so the hidden page reads the same window as the shown one.
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_SET.into(),
            args: vec![
                OscType::Int(21),
                OscType::String("view_len".into()),
                OscType::Float(4.0),
                OscType::String("view_start".into()),
                OscType::Float(2.0),
            ],
        }),
        from(),
    );
    assert!((nav(&host, 21).start - 2.0).abs() < 0.001);
    assert_eq!(
        nav(&host, 22),
        nav(&host, 21),
        "the page nobody is looking at moved with the axis"
    );
    // And it is a member because the tree says so: the collector that
    // registers the groups walks the widgets, not the rectangles.
    assert!(host.window_def(1).unwrap().find(22).unwrap().is_timeline());
}

/// A def written in the model's vocabulary is recorded -- and answered to a
/// query -- with its chrome flat: the type stays as the script wrote it, so
/// a reply is in the vocabulary it asked in, while the axis pair (a
/// structural prop, which `/gui_info` cannot carry) lands where the host
/// itself reads it.
#[test]
fn a_query_answers_with_the_chrome_an_axis_pair_carried() {
    const LANE: &str = r#"{"type":"window","children":[
        {"id":40,"type":"signal","view":"trace","data":[0.0,1.0],
         "axes":{"x":{"unit":"beats","tempo":2.0},"y":{"min":-2.0,"max":2.0}}}]}"#;
    let mut host = Host::new();
    host.handle_packet(def_msg(1, LANE), from());
    let widget = host.registry.get(40).expect("the element is registered");
    assert_eq!(widget.kind, "signal", "the type is answered as written");
    assert!(!widget.props.contains_key("axes"));
    assert_eq!(widget.props["ruler"], serde_json::json!("beats"));
    assert_eq!(widget.props["tempo"], serde_json::json!(2.0));
    assert_eq!(widget.props["min"], serde_json::json!(-2.0));
}

#[test]
fn freeing_a_bound_widget_drops_its_binding() {
    let mut host = Host::new();
    host.handle_packet(def_msg(1, TREE), from());
    host.handle_packet(
        bind_msg(
            10,
            vec![
                OscType::String("server".into()),
                OscType::String("/bus_set".into()),
                OscType::Int(7),
            ],
        ),
        from(),
    );
    assert!(host.is_bound(10));
    // Freeing the window (root 1) takes knob 10 -- and its binding -- with it.
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_FREE.into(),
            args: vec![OscType::Int(1)],
        }),
        from(),
    );
    assert!(!host.is_bound(10));
}

#[test]
fn binding_without_a_server_is_registered_but_swallows() {
    // No --server: the bind is accepted (and warned), and forward still
    // reports it handled the value so it does not leak to the script.
    let mut host = Host::new();
    host.handle_packet(def_msg(1, TREE), from());
    host.handle_packet(
        bind_msg(
            10,
            vec![
                OscType::String("server".into()),
                OscType::String("/node_set".into()),
                OscType::Int(1000),
                OscType::String("cutoff".into()),
            ],
        ),
        from(),
    );
    assert!(host.is_bound(10));
    assert!(
        host.forward(10, OscType::Float(1.0)),
        "swallowed, not emitted"
    );
}

// ---- the two doors: a def sent as JSON, and a def built in Rust ----

/// **Parity is the whole promise of the Rust door**: a tree built with the
/// typed builder and the same tree sent as a `/gui_def` document must
/// leave the host in the same state -- the same typed widget tree, the same
/// recorded document. They meet at `GuiNode`, so this is what proves the
/// two entrances share one definition path rather than resembling it.
#[test]
fn a_tree_built_in_rust_defines_what_the_document_defines() {
    let json = r#"{"type":"window","title":"Mixer","w":400,"h":300,"children":[
        {"id":2,"type":"layout","flow":"row","children":[
            {"id":3,"type":"knob","label":"amp","max":2.0},
            {"id":4,"type":"meter","bus":0}]}]}"#;
    let mut sent = Host::new();
    sent.handle_packet(def_msg(1, json), from());

    let mut built = Host::new();
    let effects = built.define(
        1,
        crate::tree::window()
            .prop("title", "Mixer")
            .prop("w", 400)
            .prop("h", 300)
            .child(
                crate::tree::layout()
                    .id(2)
                    .prop("flow", "row")
                    .child(
                        crate::tree::node("knob")
                            .id(3)
                            .prop("label", "amp")
                            .prop("max", 2.0),
                    )
                    .child(crate::tree::node("meter").id(4).prop("bus", 0)),
            ),
    );

    assert!(
        effects
            .iter()
            .any(|e| matches!(e, HostEffect::OpenWindow(1))),
        "a window root opens its window through either door: {effects:?}"
    );
    assert_eq!(
        format!("{:?}", built.window_def(1).unwrap()),
        format!("{:?}", sent.window_def(1).unwrap()),
        "the typed trees differ"
    );
    // And the document each recorded is the same one, which is what
    // persistence, reload and `/gui_query` all read.
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&built.def_json[&1]).unwrap(),
        serde_json::from_slice::<serde_json::Value>(&sent.def_json[&1]).unwrap(),
    );
}

/// A registered element reaches the host through the Rust door with nothing
/// added to the builder -- the host's seam and the builder meeting, which is
/// the case a program embedding the crate actually has.
#[test]
fn a_registered_element_defines_through_the_rust_door() {
    #[derive(Debug, Clone)]
    struct Pad(i32);
    impl crate::Element for Pad {
        fn kept(&self) -> &'static [&'static str] {
            &[]
        }

        fn set(&mut self, _key: &str, _v: &Value) -> bool {
            false
        }
        fn draw(
            &self,
            _d: &mut clausters_gui_draw::draw::Draw,
            _ctx: &crate::host::widget::element::Ctx,
        ) {
        }
        fn value(&self) -> Option<OscType> {
            Some(OscType::Int(self.0))
        }
        fn clone_box(&self) -> Box<dyn crate::Element> {
            Box::new(self.clone())
        }
    }
    crate::register("test_door_pad", |props, _| {
        Ok(Box::new(Pad(
            props.get("n").and_then(Value::as_i64).unwrap_or(0) as i32,
        )))
    });

    let mut host = Host::new();
    host.define(
        1,
        crate::tree::window().child(crate::tree::node("test_door_pad").id(2).prop("n", 7)),
    );
    assert_eq!(
        host.window_def(1)
            .unwrap()
            .find(2)
            .unwrap()
            .kind
            .event_value(),
        Some(OscType::Int(7)),
    );
    crate::unregister("test_door_pad");
}

/// **A write of a reading asks for the live layers alone.** A label that
/// says `live` draws its text there, so a set of that text leaves the
/// window's picture standing; any other prop of it, and any prop of a label
/// that does not say so, is a change of the picture where the label is.
#[test]
fn a_set_of_a_live_prop_asks_for_the_live_layers_alone() {
    let mut host = Host::new();
    host.handle_packet(
        def_msg(
            1,
            r#"{"type":"window","children":[
                {"id":2,"type":"label","text":"0.000 s","live":true},
                {"id":3,"type":"label","text":"name"}]}"#,
        ),
        from(),
    );
    let mut set = |id: i32, props: Vec<(&str, serde_json::Value)>| {
        let mut effects = Vec::new();
        let props = props.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        assert!(host.set_props(id, props, &mut effects));
        effects
    };
    assert!(matches!(
        set(2, vec![("text", "1.250 s".into())]).as_slice(),
        [HostEffect::RedrawLive(1)]
    ));
    // a prop of the picture: the parts of it the label covers
    assert!(matches!(
        set(2, vec![("text", "1.5 s".into()), ("text_size", 2.0.into())]).as_slice(),
        [HostEffect::RedrawParts(1)]
    ));
    assert!(matches!(
        set(3, vec![("text", "other".into())]).as_slice(),
        [HostEffect::RedrawParts(1)]
    ));
}

/// **A pane draws its take's play cursor, so it reads the transport in the
/// take's frames**: the pane owns the axis, and its rate is the take's.
#[test]
fn a_pane_over_a_take_at_another_rate_reads_the_transport_as_its_frames() {
    struct At;
    impl BusSource for At {
        fn control(&self, _index: usize) -> f32 {
            0.0
        }
        fn transport_position(&self, _transport: usize) -> f64 {
            48_000.0
        }
    }
    let tree = |rate: f64| {
        format!(
            r#"{{"type":"window","children":[{{"type":"pane","id":5,
            "axes":{{"x":{{"sample_rate":{rate},"unit":"time"}}}},"children":[
            {{"id":10,"type":"signal","data":[0.0,0.0]}}]}}]}}"#
        )
    };
    let mut host = Host::new();
    host.server_rate = 48_000.0;
    host.handle_packet(def_msg(1, &tree(44_100.0)), from());
    host.set_head_clock_of(1, HeadClock::Transport(2));
    let read = |host: &Host, id| {
        host.head_clocks(1, Some(&At as &dyn BusSource))
            .at(Some(id))
    };
    assert_eq!(
        read(&host, 5),
        44_100.0,
        "the pane draws a second of the take"
    );
    assert_eq!(read(&host, 10), 44_100.0);
    host.handle_packet(def_msg(1, &tree(48_000.0)), from());
    assert_eq!(read(&host, 5), 48_000.0, "a take at the engine's rate");
}

/// **A listing goes only to the chooser that asked for it.** A window
/// defined again holds a new chooser over the same directory, and the answer
/// to the old one's ask is refused; a window freed takes nothing.
#[test]
fn a_listing_reaches_only_the_chooser_that_asked() {
    let window = r#"{"type":"window","title":"w","children":[
        {"id":10,"type":"files","path":"/takes"}]}"#;
    let listing = || {
        Ok(files::Listing::ordered(
            "/takes".into(),
            vec![files::DirEntry {
                name: "a.wav".into(),
                dir: false,
                size: 4,
                modified: None,
            }],
        ))
    };
    let mut host = Host::new();
    host.handle_packet(def_msg(1, window), from());
    let asks = host.pending_listings();
    assert_eq!(asks.len(), 1);
    let (def, widget, old) = asks[0].clone();
    assert_eq!((def, widget, old.path.as_str()), (1, 10, "/takes"));
    assert!(host.pending_listings().is_empty(), "asked once");

    host.handle_packet(def_msg(1, window), from());
    let (_, _, new) = host.pending_listings()[0].clone();
    assert_eq!(new.path, old.path);
    assert!(
        !host.deliver_listing(1, 10, old.ticket, listing()),
        "the window drawn again holds another chooser"
    );
    assert!(host.deliver_listing(1, 10, new.ticket, listing()));
    assert!(
        !host.deliver_listing(2, 10, new.ticket, listing()),
        "no such window"
    );
}

/// **A chooser changes the storage it lists**: its owner asks with the
/// `change` prop, the front carries the change out once, and the chooser
/// says how it went (`"changed"`, empty when it went well, the reason when
/// it did not) and lists its folder again.
#[test]
fn a_chooser_carries_a_change_out_says_how_it_went_and_lists_again() {
    use crate::host::gestures::GestureEffect;
    use serde_json::json;
    let dir = std::env::temp_dir().join(format!("clausters-change-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.txt"), b"a").unwrap();
    let path = std::fs::canonicalize(&dir)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let window = format!(
        r#"{{"type":"window","title":"w","children":[{{"id":10,"type":"files","path":"{path}"}}]}}"#
    );
    let mut host = Host::new();
    host.handle_packet(def_msg(1, &window), from());
    let (_, _, ask) = host.pending_listings()[0].clone();
    assert!(host.deliver_listing(1, 10, ask.ticket, files::list_dir(&ask.path)));
    assert!(host.pending_changes().is_empty(), "nothing asked");

    let set = |change: serde_json::Value| {
        OscPacket::Message(OscMessage {
            addr: GUI_SET.into(),
            args: vec![
                OscType::Int(10),
                OscType::String("change".into()),
                OscType::String(change.to_string()),
            ],
        })
    };
    let a = format!("{path}/a.txt");
    let b = format!("{path}/b.txt");
    let path_c = format!("{path}/c.txt");
    host.handle_packet(set(json!({"op": "rename", "path": a, "to": b})), from());
    let changes = host.pending_changes();
    assert_eq!(changes.len(), 1);
    assert!(host.pending_changes().is_empty(), "asked once");
    assert!(
        host.registry
            .get(10)
            .is_some_and(|w| !w.props.contains_key("change")),
        "a change is kept nowhere, so a window built again does not do it again"
    );
    let (def, widget, ask) = changes[0].clone();
    assert_eq!(ask.change, files::Change::Rename(a.clone(), b.clone()));
    let done = files::change_disk(&ask.change);
    let effects = host.deliver_changed(def, widget, &ask, done);
    let said: Vec<_> = effects
        .iter()
        .filter_map(|e| match e {
            GestureEffect::Emit { args, .. } => Some(args.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        said,
        vec![
            vec![
                OscType::String("changed".into()),
                OscType::String(String::new())
            ],
            // what is selected, which the change moved
            vec![OscType::String("select".into()), OscType::String(b.clone())],
            vec![OscType::String("entry".into()), OscType::String(b.clone())],
            // for whoever holds the file by the path it had
            vec![
                OscType::String("renamed".into()),
                OscType::String(a.clone()),
                OscType::String(b.clone())
            ],
        ]
    );
    assert!(std::path::Path::new(&b).exists() && !std::path::Path::new(&a).exists());
    let (_, _, again) = host.pending_listings()[0].clone();
    assert_eq!(again.path, path, "the folder is listed again");
    assert!(
        host.deliver_changed(def, widget, &ask, Ok(())).is_empty(),
        "an end is taken once"
    );

    // a change the disk refuses says why
    host.handle_packet(
        set(json!({"op": "rename", "path": a, "to": path_c})),
        from(),
    );
    let (def, widget, ask) = host.pending_changes()[0].clone();
    let done = files::change_disk(&ask.change);
    let effects = host.deliver_changed(def, widget, &ask, done);
    let Some(GestureEffect::Emit { args, .. }) = effects.first() else {
        panic!("the chooser says how it went");
    };
    assert!(matches!(&args[1], OscType::String(why) if why.contains("a.txt")));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// **`/gui_server` points a running host at an audio server**: its share of
/// the server's ids is taken at once, and the leg and the segment are the
/// front's to open, with a UDP address's carrier read off.
#[test]
fn a_client_points_a_running_host_at_its_server() {
    let mut host = Host::new();
    let effects = host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_SERVER.into(),
            args: vec![
                OscType::String("udp://127.0.0.1:57110".into()),
                OscType::String("/dev/shm/clausters".into()),
                OscType::String("1/2".into()),
            ],
        }),
        from(),
    );
    assert!(
        matches!(&effects[..], [HostEffect::Server { addr, shm: Some(shm) }]
            if addr == "127.0.0.1:57110" && shm == "/dev/shm/clausters"),
        "{effects:?}"
    );
    assert_eq!(
        host.ids().share(),
        clausters_core::wire::ids::IdShare::new(1, 2).unwrap()
    );
    // with neither a segment nor a share: the leg alone
    let effects = host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_SERVER.into(),
            args: vec![
                OscType::String("127.0.0.1:57110".into()),
                OscType::String(String::new()),
                OscType::String(String::new()),
            ],
        }),
        from(),
    );
    assert!(
        matches!(&effects[..], [HostEffect::Server { addr, shm: None }] if addr == "127.0.0.1:57110"),
        "{effects:?}"
    );
}

/// **The host's icons and the score editor's own symbols never share a
/// codepoint**: the table of outlines is one for every window, so a score
/// editor opened beside other windows drew its symbols in their icons when
/// the two sets began at the same private codepoint.
#[cfg(feature = "notation")]
#[test]
fn the_icons_and_the_score_editors_symbols_are_apart() {
    use clausters_gui_draw::font::outline;
    let own = clausters_apps::score::icons::OWN;
    for name in outline::icon_names() {
        if let Some(c) = outline::icon(name) {
            assert!((c as u32) < own, "icon {name} at {:X}", c as u32);
        }
    }
}

/// **The dock's close is the quit of the client that said it quits the
/// application**: with nothing to lose it is told to end (`{"do": "quit"}`),
/// what it declares of its own documents puts the host's question up, a
/// declaration of a client that does not quit it is refused, and a second
/// close the client did not answer closes it all. A host nobody said that
/// for closes its panes.
#[test]
fn the_dock_close_is_asked_of_the_client_that_quits() {
    let dock = |host: &mut Host, call: &str| {
        host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: GUI_DOCK.into(),
                args: vec![OscType::Int(1), OscType::String(call.into())],
            }),
            from(),
        )
    };
    let told = |fx: &[HostEffect], addr: &str| {
        fx.iter().find_map(|e| match e {
            HostEffect::Send { msg, .. } if msg.addr == addr => Some(msg.args.clone()),
            _ => None,
        })
    };
    let mut host = Host::new();
    host.dock = true;
    let mut fx = Vec::new();
    assert_eq!(host.dock_close(&mut fx), DockClose::Panes);
    let registered = dock(&mut host, r#"{"verb": "own_quit"}"#);
    assert_eq!(
        told(&registered, GUI_DOCK_UNSAVED),
        Some(vec![OscType::String(r#"{"unsaved":[]}"#.into())]),
        "told what the applications would lose: {registered:?}"
    );
    // nothing to lose: told to end, and a second close ends it anyway
    let mut fx = Vec::new();
    assert_eq!(host.dock_close(&mut fx), DockClose::Asked);
    assert_eq!(
        told(&fx, GUI_DOCK_QUIT),
        Some(vec![OscType::String(r#"{"do":"quit"}"#.into())]),
        "{fx:?}"
    );
    assert_eq!(host.dock_close(&mut Vec::new()), DockClose::All);
    // its own work: the host asks
    dock(&mut host, r#"{"verb": "own_unsaved", "unsaved": ["a.py"]}"#);
    let mut fx = Vec::new();
    assert_eq!(host.dock_close(&mut fx), DockClose::Asked);
    assert!(told(&fx, GUI_DOCK_QUIT).is_none(), "asked first: {fx:?}");
    assert!(host.question.is_some(), "the host's question is up");
    assert_eq!(host.dock_close(&mut Vec::new()), DockClose::All);
    assert!(host.question.is_none());
    // only the client that quits declares
    let other = host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_DOCK.into(),
            args: vec![
                OscType::Int(2),
                OscType::String(r#"{"verb": "own_unsaved", "unsaved": []}"#.into()),
            ],
        }),
        ClientId::Udp(std::net::SocketAddr::from(([127, 0, 0, 1], 9))),
    );
    assert!(format!("{other:?}").contains("error"), "{other:?}");
    // a script's close plays the window's
    let effects = dock(&mut host, r#"{"verb": "close"}"#);
    assert!(
        effects
            .iter()
            .any(|e| matches!(e, HostEffect::DockClose(DockClose::Asked))),
        "{effects:?}"
    );
}

/// **A change of project asks about the files of the client that quits the
/// application**, which go with the project as the applications' windows do:
/// with none unsaved it goes at once.
#[test]
fn a_change_of_project_asks_about_the_quitter_s_files() {
    use clausters_core::formats::project::Project;
    let dir = std::env::temp_dir().join(format!("host-turn-asks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let one = Project::create(&dir.join("one")).unwrap();
    let call = |host: &mut Host, addr: &str, args: Vec<OscType>| {
        host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: addr.into(),
                args,
            }),
            from(),
        )
    };
    let dock = |host: &mut Host, json: &str| {
        call(
            host,
            GUI_DOCK,
            vec![OscType::Int(1), OscType::String(json.into())],
        )
    };
    let answered = |fx: &[HostEffect]| {
        fx.iter().any(|e| {
            matches!(e, HostEffect::Send { msg, .. } | HostEffect::Reply(msg)
                if msg.args.first() == Some(&OscType::Int(7)))
        })
    };
    let mut host = Host::new();
    host.dock = true;
    dock(&mut host, r#"{"verb": "own_quit"}"#);
    dock(&mut host, r#"{"verb": "own_unsaved", "unsaved": ["a.py"]}"#);
    let folder = one.root().to_string_lossy().into_owned();
    let fx = call(
        &mut host,
        GUI_PROJECT,
        vec![OscType::Int(7), OscType::String(folder.clone())],
    );
    assert!(!answered(&fx), "it waits for the hand: {fx:?}");
    assert!(host.question.is_some(), "the files are asked about");
    assert_eq!(host.project(), None);

    let mut host = Host::new();
    host.dock = true;
    dock(&mut host, r#"{"verb": "own_quit"}"#);
    let fx = call(
        &mut host,
        GUI_PROJECT,
        vec![OscType::Int(7), OscType::String(folder)],
    );
    assert!(answered(&fx), "nothing to lose: {fx:?}");
    assert_eq!(host.project(), Some(&one));
    let _ = std::fs::remove_dir_all(&dir);
}

/// **A bundle mounted by the host** draws its ids from the host's own
/// tables (`host::bundle`, the mount).
mod dock;
mod frame;
mod reconcile;

/// **A window's minimum**, read through the host (`host::layout`'s floor).
mod window_minimum {
    /// **The root's floor is the window's minimum**, bars included, and a
    /// window holding one button is still more than a pixel wide.
    #[test]
    fn the_window_minimum_is_its_root_floor() {
        let mut host = crate::host::Host::new();
        let def = r#"{"type":"window","w":1,"h":1,"children":[
            {"id":2,"type":"knob","label":"k"},{"id":3,"type":"button","label":"b"}]}"#;
        host.handle_packet(
            clausters_core::wire::osc::OscPacket::Message(clausters_core::wire::osc::OscMessage {
                addr: crate::host::protocol::GUI_DEF.into(),
                args: vec![
                    clausters_core::wire::osc::OscType::Int(1),
                    clausters_core::wire::osc::OscType::String(def.into()),
                ],
            }),
            crate::host::protocol::ClientId::Udp(std::net::SocketAddr::from((
                std::net::Ipv4Addr::LOCALHOST,
                9000,
            ))),
        );
        let (w, h) = host.window_min_px(1).expect("a window");
        let m = *host.metrics_for(1);
        let floor = host.window_def(1).unwrap().min_size(&m, m.ui_scale);
        assert_eq!(w, floor.0.ceil() as u32);
        assert!(h >= floor.1.ceil() as u32, "and the window's bars over it");
        assert!(w as f32 >= m.knob_d && h as f32 >= m.knob_d, "{w}x{h}");
    }
}

/// **A playhead's window repaints when its counter moves** (`host::live`'s
/// needs, and the host's reading of the counters).
mod playhead_repaints {
    use crate::host::live::tests::{fed, repaints, tree};

    /// **A window that shows a playhead and nothing fed live is repainted
    /// when the playhead's counter moves, and not otherwise.** A transport
    /// that is stopped holds its position, so an editor's window is still
    /// while nothing plays; a meter beside the page is fed on every frame,
    /// and such a window is painted whatever the counter does.
    #[test]
    fn a_playhead_repaints_its_window_only_when_its_counter_moves() {
        use crate::host::Host;
        use crate::host::world::HeadClocks;

        let page = tree(
            r#"{"type":"window","children":[
                {"id":5,"type":"score","playhead_at":0,"vb":[100,100],"prims":[]}]}"#,
        );
        assert!(!fed(&page), "a page is fed by nothing");
        let metered = tree(
            r#"{"type":"window","children":[
                {"id":5,"type":"score","playhead_at":0,"vb":[100,100],"prims":[]},
                {"id":6,"type":"meter","bus":0}]}"#,
        );
        assert!(fed(&metered), "a meter is");
        // **Fed, and still kept**: a multitrack's meters, a `meter` and a
        // scope are fed on every tick and drawn on their live layers, so the
        // window keeps its picture; a shader `canvas` that follows the clock
        // draws into the picture, and its window is drawn whole.
        let tracks = tree(
            r#"{"type":"window","children":[
                {"id":5,"type":"multitrack","tracks":["one","",100,0,0,1.0,1, 0, 1],
                 "meters":["one",10,12,2]},
                {"id":7,"type":"scope","bus":3,"rate":"control"}]}"#,
        );
        assert!(fed(&tracks) && !repaints(&tracks));
        assert!(!repaints(&metered), "a meter is its live layer");
        let shaded = tree(r#"{"type":"window","children":[{"id":6,"type":"canvas"}]}"#);
        assert!(fed(&shaded) && repaints(&shaded));
        assert!(!repaints(&page), "a page's cursor is on its live layer");

        let mut host = Host::new();
        let at = |position: f64| HeadClocks::uniform(position);
        assert!(host.playheads_moved(1, at(0.0)), "the first frame is drawn");
        assert!(
            !host.playheads_moved(1, at(0.0)),
            "stopped: the line is where it was"
        );
        assert!(host.playheads_moved(1, at(480.0)), "rolling, or located");
        assert!(!host.playheads_moved(1, at(480.0)));
        // each window has its own line
        assert!(host.playheads_moved(2, at(480.0)));
    }
}

mod bundle_mount {
    use clausters_core::wire::osc::OscType;
    use serde_json::Value;

    use super::super::bundle::tests::symbolic;
    use super::super::bundle::{Mount, mount};
    use clausters_core::formats::bundle::ParamInput;

    /// The milestone's whole point on this leg: one bundle, mounted twice, with
    /// nothing shared between the instances.
    #[test]
    fn one_bundle_mounts_twice_without_colliding() {
        let (manifest, template) = symbolic();
        let mut host = crate::host::Host::new();
        let (ids, widgets) = host.mount_ids();
        let first = mount(
            &manifest,
            &template,
            "/data/fm",
            ids,
            widgets,
            &ParamInput::default(),
        )
        .unwrap();
        let second = mount(
            &manifest,
            &template,
            "/data/fm",
            ids,
            widgets,
            &ParamInput::default(),
        )
        .unwrap();

        assert_ne!(first.def_id, second.def_id);
        // Distinct node ids in the boot /synth_new ...
        let node_of = |m: &Mount| m.messages.last().unwrap().args[1].clone();
        assert_ne!(node_of(&first), node_of(&second));
        // ... and distinct buses in the meter each one draws.
        let bus_of = |m: &Mount| {
            let tree: Value = serde_json::from_slice(&m.tree).unwrap();
            tree["children"][0]["bus"].clone()
        };
        assert_ne!(bus_of(&first), bus_of(&second));
        // The declared sample is read into each instance's own buffer.
        assert_eq!(first.messages[0].addr, "/buffer_allocRead");
        assert_eq!(
            first.messages[0].args[1],
            OscType::String("/data/fm/audio/hit.wav".into())
        );
        assert_ne!(first.messages[0].args[0], second.messages[0].args[0]);

        // **One allocator for the bundle and for the host**: a node the host
        // makes afterwards -- a voice, its monitor -- is none of the bundle's.
        let later = host.alloc_nodes(1).map(OscType::Int).unwrap();
        assert_ne!(later, node_of(&first));
        assert_ne!(later, node_of(&second));
        // ...and the bundle's widgets are in the host's own window, which no
        // client of this host allocates from.
        assert!(i64::from(first.def_id) >= clausters_core::wire::widgetids::HOST_BASE);
    }
}

/// **A dialog of a dialog's own tree stands over it**: placed after it,
/// and the one in reach while it is up; two dialogs side by side are both.
#[test]
fn a_dialog_over_a_dialog_is_the_one_in_reach() {
    use super::chrome::{modal_start, modals_start};
    let m = clausters_gui_draw::metrics::Metrics::default();
    let tree = |json: &str| {
        let node: super::guidef::GuiNode = serde_json::from_str(json).unwrap();
        super::widget::Widget::from_node(1, &node, &[]).unwrap()
    };
    let area = clausters_gui_draw::rect::Rect::new(0.0, 0.0, 400.0, 300.0);
    let json = |open: bool| {
        format!(
            r#"{{"type":"window","children":[
                {{"id":2,"type":"layout","modal":true,"children":[
                    {{"id":3,"type":"label","text":"a"}},
                    {{"id":4,"type":"layout","modal":true,"open":{open},"children":[
                        {{"id":5,"type":"button","label":"b"}}]}}]}},
                {{"id":6,"type":"label","text":"c"}}]}}"#
        )
    };
    for (open, reached) in [(false, 2), (true, 4)] {
        let w = tree(&json(open));
        let placed = super::layout::layout(area, &w, &m);
        let at = |found: Option<usize>| placed[found.unwrap()].widget.id;
        assert_eq!(at(modals_start(&placed)), Some(2));
        assert_eq!(at(modal_start(&placed)), Some(reached));
        let up = super::actions::dialog_of(&w).and_then(|d| d.id);
        assert_eq!(up, Some(reached), "the tree says the same");
    }
    let two = tree(
        r#"{"type":"window","children":[
            {"id":2,"type":"layout","modal":true,"children":[]},
            {"id":3,"type":"layout","modal":true,"children":[]}]}"#,
    );
    let placed = super::layout::layout(area, &two, &m);
    assert_eq!(modal_start(&placed), modals_start(&placed));
}

/// **A multitrack spans its boxes, not the takes in them**: a box's source,
/// whole, arriving under the multitrack's id leaves the axis at the boxes'
/// end, so Zoom to Fit shows them.
#[test]
fn a_multitrack_spans_its_boxes_not_the_takes_in_them() {
    let mut host = Host::new();
    let def = r#"{"type":"window","children":[
        {"id":5,"type":"multitrack","link":1,
         "tracks":["one","",100,0,0,1.0,1,0,1],
         "clips":["a","one",0,48000,0,"a",-1]}]}"#;
    host.handle_packet(def_msg(1, def), from());
    host.sync_track_totals();
    let total = |host: &Host| host.timeline_nav(5).map(|(_, total)| total);
    assert_eq!(total(&host), Some(48000), "the boxes' end");
    host.set_take_total(5, 480_000);
    assert_eq!(
        total(&host),
        Some(48000),
        "a take inside a box is not the axis"
    );
}

/// **What a script writes on a parameter that is the server's goes to the
/// server**, under the parameter's id or one of its views', as a hand's does;
/// a control of its own only shows what it is set to, and a reading is not
/// sent back.
#[test]
fn a_script_s_value_of_a_bound_parameter_is_written_to_the_server() {
    use clausters_core::wire::osc::decode_packet;
    use std::net::UdpSocket;
    use std::time::Duration;

    let fake_server = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
    fake_server
        .set_read_timeout(Some(Duration::from_millis(500)))
        .unwrap();
    let leg = ServerLeg::connect(fake_server.local_addr().unwrap()).unwrap();
    let mut host = Host::new().with_server(leg);
    let tree = r#"{"type":"window",
        "params":[{"id":50,"value":0.5,"bind":["/node_set",1000,"amp"]}],
        "children":[
            {"id":10,"type":"knob","value":{"param":50}},
            {"id":11,"type":"knob","value":0.5,"bind":["/node_set",1001,"amp"]}]}"#;
    host.handle_packet(def_msg(1, tree), from());
    let set = |host: &mut Host, id: i32, value: f32| {
        let args = vec![
            OscType::Int(id),
            OscType::String("value".into()),
            OscType::Float(value),
        ];
        let message = OscMessage {
            addr: GUI_SET.into(),
            args,
        };
        host.handle_packet(OscPacket::Message(message), from());
    };
    set(&mut host, 50, 0.25);
    set(&mut host, 11, 0.125);
    host.read_back(&OscMessage {
        addr: "/node_set".into(),
        args: vec![
            OscType::Int(1000),
            OscType::String("amp".into()),
            OscType::Float(1.0),
        ],
    });
    set(&mut host, 10, 0.75);
    let sent = || {
        let mut buf = [0u8; 1024];
        let (len, _) = fake_server.recv_from(&mut buf).expect("a datagram");
        match decode_packet(&buf[..len]).unwrap() {
            OscPacket::Message(m) => m.args,
            other => panic!("expected a message, got {other:?}"),
        }
    };
    let amp = |node: i32, value: f32| {
        vec![
            OscType::Int(node),
            OscType::String("amp".into()),
            OscType::Float(value),
        ]
    };
    assert_eq!(sent(), amp(1000, 0.25));
    assert_eq!(sent(), amp(1000, 0.75), "and nothing between them");
}

/// **A button that opens a choice shows the one in force**, in its short
/// words, or in its label's where the entry has none; and its own where none
/// is in force or the menu holds no choice.
#[test]
fn a_button_over_a_choice_shows_the_one_in_force() {
    let shown = |on: &str| {
        let mut host = Host::new();
        let reading = |name: &str| {
            format!(
                r#""{name}":{{"kind":"choice","group":"grid","target":{{"kind":"window"}},
                   "enabled":true,"checked":{}}}"#,
                name == on
            )
        };
        let def = format!(
            r#"{{"type":"window","actions":{{{},{},"cut":{{"kind":"command",
                "target":{{"kind":"window"}},"enabled":true}}}},"children":[
               {{"id":5,"type":"button","label":"Grid","menu":[
                 {{"label":"Cut","verb":"cut"}},
                 {{"label":"Eighth note","verb":"eighth","short":"1/8"}},
                 {{"label":"Beat","verb":"beat"}}]}}]}}"#,
            reading("eighth"),
            reading("beat"),
        );
        host.handle_packet(def_msg(1, &def), from());
        let tree = host.window_def(1).expect("a window");
        let menu = tree
            .find(5)
            .and_then(|w| w.menu.as_deref())
            .expect("a menu");
        super::actions::chosen(tree, menu).and_then(|state| state.label)
    };
    assert_eq!(shown("eighth").as_deref(), Some("1/8"));
    assert_eq!(shown("beat").as_deref(), Some("Beat"));
    assert_eq!(shown("cut"), None);
}

/// **A window over an engine of its own has its buses recorded there**, and
/// the server the host is attached to is asked for the others' alone; a view
/// of no bus asks nobody.
#[test]
fn an_application_window_s_buses_are_its_engine_s() {
    struct Own;
    impl super::BusSource for Own {
        fn control(&self, _index: usize) -> f32 {
            0.0
        }
    }
    let spectrum = |bus: i32| {
        format!(
            r#"{{"type":"window","children":[
                {{"id":{},"type":"signal","view":"spectrum","bus":{bus}}}]}}"#,
            100 + bus
        )
    };
    let mut host = Host::new();
    host.window_sources.insert(1, std::sync::Arc::new(Own));
    for (window, bus) in [(1, 8), (2, 4), (3, -1)] {
        host.handle_packet(def_msg(window, &spectrum(bus)), from());
    }
    assert_eq!(host.watched_buses, [4]);
    assert_eq!(host.app_watched_buses, [8]);
    assert_eq!(super::turned(&[1, 2], &[2, 3]), [(3, true), (1, false)]);
}
