use super::*;

/// **Every preference starts as one of its own values**, under a key its
/// application has once, so a table cannot offer what its reading refuses.
#[test]
fn every_row_takes_what_it_starts_as() {
    for (app, sections) in crate::editing::preferences::table() {
        let mut keys = std::collections::BTreeSet::new();
        assert!(!sections.is_empty(), "{app}");
        for row in sections.iter().flat_map(Section::rows) {
            assert!(keys.insert(&row.key), "{app}: {} twice", row.key);
            assert!(!row.label.is_empty(), "{app}: {} has no words", row.key);
            let taken = row.accept(&row.factory).expect("its own value");
            assert!(row.starts_as(&taken));
            if let Kind::Choice(options) = &row.kind {
                assert!(options.iter().all(|(_, words)| !words.is_empty()), "{app}");
                assert!(row.index_of(&row.factory).is_some());
            }
        }
    }
}

/// **What was chosen goes over the application's own**, whole or not at
/// all, and a null gives one back.
#[test]
fn a_choice_goes_over_the_application_s_own_and_a_null_gives_it_back() {
    let mut p = Preferences::default();
    assert!(p.on(AUDIO, "rms"));
    let moved = p
        .set(&json!({"audio": {"rms": 0, "ruler": "samples"}}))
        .unwrap();
    assert_eq!(moved, json!({"audio": {"rms": false, "ruler": "samples"}}));
    assert!(!p.on(AUDIO, "rms"));
    assert_eq!(p.word(AUDIO, "ruler"), "samples");
    let before = p.clone();
    for bad in [
        json!({"audio": {"rms": true, "ruler": "furlongs"}}),
        json!({"audio": {"color": 1}}),
        json!({"video": {"rms": true}}),
        json!([1]),
    ] {
        assert!(p.set(&bad).is_err(), "{bad}");
        assert_eq!(p, before);
    }
    p.set(&json!({"audio": {"rms": null, "ruler": null}}))
        .unwrap();
    assert_eq!(p, Preferences::default());
    assert_eq!(p.all()["audio"]["rms"], true);
}

/// **A kept file is read for what it has that is right**: a value its
/// preference does not take is passed over and said, and another version's
/// is left out in silence.
#[test]
fn a_kept_file_is_read_for_what_is_right_in_it() {
    let kept = json!({"audio": {"rms": false, "follow": "sideways", "later": 3},
        "notes": {"grid": 1.0 / 3.0}, "later": {"x": 1}, "score": 7});
    let (p, passed) = Preferences::default().read(&kept);
    assert!(!p.on(AUDIO, "rms"));
    assert_eq!(p.word(AUDIO, "follow"), "off");
    assert!((p.number(NOTES, "grid") - 1.0 / 3.0).abs() < 1e-9);
    assert_eq!(passed.len(), 1, "{passed:?}");
    assert_eq!(
        Preferences::default().read(&json!("text")).0,
        Preferences::default(),
        "what is no table chooses nothing"
    );
}

/// **A write lays what moved over what is kept**, another version's entries
/// and another program's left as they are, and never over a file with a
/// mistake in it.
#[test]
fn a_write_keeps_the_rest_of_the_file_and_never_a_damaged_one() {
    let kept = br#"{"audio": {"later": 3, "rms": false}, "later": {"x": 1}}"#;
    let moved = json!({"audio": {"rms": null, "view": "both"}, "notes": {"snap": false}});
    let read: Value = serde_json::from_slice(&merged(Some(kept), &moved).unwrap()).unwrap();
    assert_eq!(
        read,
        json!({"audio": {"later": 3, "view": "both"}, "later": {"x": 1},
            "notes": {"snap": false}})
    );
    assert!(merged(None, &moved).is_ok());
    assert!(merged(Some(b" \n"), &moved).is_ok());
    assert!(merged(Some(b"{\"audio\": {\"rms\": false,}"), &moved).is_err());
    assert!(merged(Some(b"[1]"), &moved).is_err());
}

fn sections() -> Vec<Section> {
    vec![
        Section::new(
            "one",
            "One",
            vec![
                Group::new("", vec![Row::switch("a", "A", true).helped("What A is.")]),
                Group::new(
                    "More",
                    vec![Row::choice("b", "B", &[("x", "X"), ("y", "Y")], "x")],
                ),
            ],
        ),
        Section::new(
            "two",
            "Two",
            vec![Group::new(
                "",
                vec![
                    Row::number("c", "C", (0.0, 10.0), 1.0, 3.0),
                    Row::path("d", "D", &[("choose", "Choose...")]),
                    Row::text("e", "E", "word"),
                ],
            )],
        ),
    ]
}

fn find(node: &Value, id: i32) -> Option<&Value> {
    if node["id"] == json!(id) {
        return Some(node);
    }
    node["children"]
        .as_array()?
        .iter()
        .find_map(|child| find(child, id))
}

/// The widget the dialog shows `label` on, or under.
fn control(dialog: &Value, label: &str) -> Value {
    fn walk(node: &Value, label: &str) -> Option<Value> {
        let children = node["children"].as_array()?;
        for (i, child) in children.iter().enumerate() {
            if child["label"] == label {
                return Some(child.clone());
            }
            if child["variant"] == "caption" && child["text"] == label {
                return children.get(i + 1).cloned();
            }
            if let Some(found) = walk(child, label) {
                return Some(found);
            }
        }
        None
    }
    walk(dialog, label).unwrap_or_else(|| panic!("no {label}"))
}

fn id(widget: &Value) -> i32 {
    i32::try_from(widget["id"].as_i64().unwrap()).unwrap()
}

/// **The window is any table's**: a list of the sections beside the page of
/// the one chosen, each preference with its control, and every widget its
/// own number from the base.
#[test]
fn the_window_shows_whatever_sections_it_is_given() {
    let sections = sections();
    let shown = Shown::new(
        &sections,
        700,
        Some("two"),
        &|_, row| match row.key.as_str() {
            "d" => json!("/docs"),
            _ => row.factory.clone(),
        },
    );
    let dialog = shown.dialog();
    assert_eq!(
        (dialog["modal"] == true, dialog["id"].clone()),
        (true, json!(700))
    );
    let list = find(&dialog, 701).unwrap();
    assert_eq!(list["options"], json!(["One", "Two"]));
    assert_eq!(list["index"], 1, "opened at the section asked");
    assert_eq!(find(&dialog, 702).unwrap()["index"], 1);
    assert_eq!(control(&dialog, "A")["value"], 1);
    assert_eq!(control(&dialog, "B")["options"], json!(["X", "Y"]));
    assert_eq!(control(&dialog, "C")["value"], 3.0);
    assert_eq!(control(&dialog, "D")["text"], "/docs");
    let mut ids = Vec::new();
    fn walk(node: &Value, ids: &mut Vec<i64>) {
        ids.extend(node["id"].as_i64());
        for child in node["children"].as_array().into_iter().flatten() {
            walk(child, ids);
        }
    }
    walk(&dialog, &mut ids);
    ids.sort_unstable();
    let count = i64::try_from(Shown::ids(&sections)).unwrap();
    assert_eq!(ids, (700..700 + count).collect::<Vec<_>>());
    assert!(shown.owns(700) && !shown.owns(699));
    assert!(!shown.owns(700 + i32::try_from(count).unwrap()));
}

/// **A hand's report says what to keep**, in the preference's own value; the
/// list turns the page; and what changed elsewhere corrects its control.
#[test]
fn a_report_is_read_as_the_preference_it_changes() {
    let mut shown = Shown::new(&sections(), 10, None, &|_, row| row.factory.clone());
    let dialog = shown.dialog();
    let said = |shown: &mut Shown, widget: i32, tag: &str, values: &[Value]| {
        shown.event(widget, tag, values).expect("its own").said
    };
    let b = id(&control(&dialog, "B"));
    let chosen = |key: &str, value: Value| {
        Some(Said::Chosen {
            key: key.into(),
            value,
        })
    };
    assert_eq!(
        said(&mut shown, b, "", &[json!(1)]),
        chosen("b", json!("y"))
    );
    // a value alone reads as the tag, as every form has it
    assert_eq!(said(&mut shown, b, "0", &[]), chosen("b", json!("x")));
    assert_eq!(said(&mut shown, b, "9", &[]), None, "no such option");
    assert_eq!(said(&mut shown, b, "focus", &[json!(1)]), None);
    let a = id(&control(&dialog, "A"));
    assert_eq!(
        said(&mut shown, a, "", &[json!(0.0)]),
        chosen("a", json!(false))
    );
    let e = id(&control(&dialog, "E"));
    assert_eq!(said(&mut shown, e, "new", &[]), chosen("e", json!("new")));
    let choose = id(&control(&dialog, "Choose..."));
    assert_eq!(
        said(&mut shown, choose, "click", &[]),
        Some(Said::Pressed {
            key: "d".into(),
            name: "choose".into()
        })
    );
    assert_eq!(said(&mut shown, choose, "", &[json!(1)]), None, "its rise");
    let turned = shown.event(11, "", &[json!(1)]).unwrap();
    assert_eq!(
        turned.set,
        [(12, Map::from_iter([("index".into(), json!(1))]))]
    );
    assert_eq!(turned.said, None);
    // a path's is not given back: it has nothing to go back to
    let restore = (10..10 + i32::try_from(Shown::ids(&sections())).unwrap())
        .filter(|id| find(&dialog, *id).is_some_and(|w| w["label"] == "Restore defaults"))
        .collect::<Vec<_>>();
    assert_eq!(
        said(&mut shown, restore[1], "click", &[]),
        Some(Said::Restored(vec!["c".into(), "e".into()]))
    );
    // `a` was switched off, `e` typed over: the control of each is put back
    let set = shown.refresh(&|_, row| row.factory.clone());
    assert_eq!(set.len(), 2);
    assert_eq!(set[0], (a, Map::from_iter([("value".into(), json!(1))])));
    assert_eq!(said(&mut shown, 10, "cancel", &[]), Some(Said::Closed));
    assert_eq!(said(&mut shown, 13, "click", &[]), Some(Said::Closed));
    assert!(shown.event(9, "click", &[]).is_none());
}

/// **Every preference reaches a window open over its application**, by some
/// verb or call of the window's: one that maps to nothing would be chosen
/// and do nothing until a new window opened. The space bar is the host's,
/// and so is the view that goes to the position cursor; the engine's boot it
/// again under every window (`App::reopen`).
#[test]
fn every_preference_reaches_a_window_open_now() {
    for (app, sections) in crate::editing::preferences::table() {
        for row in sections.iter().flat_map(Section::rows) {
            // the host's own, read as a key is pressed or a cursor is put
            if [ENGINE, MIDI].contains(app)
                || [SPACE_BAR, CURSOR_IN_VIEW].contains(&row.key.as_str())
            {
                continue;
            }
            let changed = Map::from_iter([(row.key.clone(), row.factory.clone())]);
            let applied = crate::editing::preferences::applied(app, &changed);
            assert!(!applied.is_empty(), "{app}: {} reaches no window", row.key);
        }
    }
}

/// **What changed is what is in force now and was not**, a value given back
/// to the application's own included.
#[test]
fn what_changed_is_what_is_in_force_now() {
    let before = Preferences::default();
    let mut after = before.clone();
    after
        .set(&json!({"audio": {"rms": false}, "notes": {"snap": true}}))
        .unwrap();
    let changed = after.changed(&before);
    assert_eq!(
        json!(changed),
        json!({"audio": {"rms": false}}),
        "snap was on"
    );
    after.set(&json!({"audio": {"rms": null}})).unwrap();
    let back = Preferences::default().changed(&after);
    assert!(back.is_empty() && after.changed(&before).is_empty());
}

/// **What the machine has is chosen by its name**, among the names found, and
/// one that is not there now is kept and shown as it is.
#[test]
fn a_device_is_chosen_by_name_and_kept_while_it_is_unplugged() {
    let mut row = Row::found("output", "Output");
    row.kind = Kind::Named(vec!["Desk".into(), "Phones".into()]);
    assert_eq!(row.accept(&json!("Later")), Ok(json!("Later")));
    let shown = |value: &str| Value::Object(row.showing(&json!(value)));
    assert_eq!(
        shown(""),
        json!({"options": ["System default", "Desk", "Phones"], "index": 0})
    );
    assert_eq!(shown("Phones")["index"], 2);
    assert_eq!(
        shown("Gone"),
        json!({"options": ["System default", "Desk", "Phones", "Gone (not found)"], "index": 3})
    );
}

/// **The engine's section is in every application's window**, kept under its
/// own word: the names found reach its controls, and what is said of its last
/// choice stands in it alone.
#[test]
fn the_engine_s_section_is_shown_in_every_application() {
    let p = Preferences::default();
    for (app, _) in crate::editing::preferences::table() {
        if [ENGINE, MIDI].contains(app) {
            continue;
        }
        let sections = p.shown_in(app);
        let ours: Vec<_> = sections.iter().filter(|s| s.of == ENGINE).collect();
        assert_eq!(ours.len(), 1, "{app}");
        let mut shown = Shown::new(&sections, 10, None, &|_, row| row.factory.clone());
        let set = shown.offer(ENGINE, engine::OUTPUT, &["Desk".to_string()]);
        assert_eq!(set.len(), 1, "{app}");
        assert_eq!(set[0].1["options"], json!(["System default", "Desk"]));
        assert!(shown.offer("", engine::OUTPUT, &[]).is_empty());
        let said = shown.note(ENGINE, "no such rate");
        assert_eq!(said.len(), 1);
        assert_eq!(
            find(&shown.dialog(), said[0].0).unwrap()["text"],
            "no such rate"
        );
        assert!(shown.note(ENGINE, "no such rate").is_empty(), "said once");
        let back = shown.note(ENGINE, "");
        assert_eq!(back[0].1["text"], ours[0].about, "what there is to know");
    }
}

/// **The MIDI ports are as many names as are asked for**: made and taken out by
/// their count, each closed by its own button and named as it is typed over,
/// in every application that plays notes and in no other.
#[test]
fn the_midi_ports_are_made_named_and_closed() {
    let p = Preferences::default();
    let shows = |app: &str| p.shown_in(app).iter().any(|s| s.of == MIDI);
    assert!(shows(MULTITRACK) && shows(NOTES) && shows(SCORE) && !shows(AUDIO));
    let sections = p.shown_in(NOTES);
    let mut shown = Shown::new(&sections, 10, Some("midi"), &|_, row| row.factory.clone());
    let dialog = shown.dialog();
    let count = id(&control(&dialog, "Input ports"));
    let ports = |change: Option<Change>| match change.expect("its own").said {
        Some(Said::Chosen { key, value }) => Some((key, value)),
        _ => None,
    };
    let inputs = |names: &[&str]| Some(("inputs".to_string(), json!(names)));
    let change = shown.event(count, "", &[json!(3)]).unwrap();
    assert_eq!(change.of, MIDI);
    let on = |props: &Map<String, Value>| props.get("shown") == Some(&json!(1));
    assert_eq!(change.set.iter().filter(|(_, props)| on(props)).count(), 3);
    assert_eq!(
        ports(Some(change)),
        inputs(&["MIDI In 1", "MIDI In 2", "MIDI In 3"])
    );
    // the second line: its field and its button are the two after it
    let second = count + 4;
    let line = find(&dialog, second).unwrap();
    assert_eq!(line["shown"], 0, "one port until chosen");
    let (name, close) = (id(&line["children"][0]), id(&line["children"][1]));
    // typed, and one name once the field is left
    assert_eq!(ports(shown.event(name, "Pads", &[])), None);
    let left = shown.event(name, "focus", &[json!(0)]);
    assert_eq!(ports(left), inputs(&["MIDI In 1", "Pads", "MIDI In 3"]));
    // a name another has is put back as it was
    shown.event(name, "MIDI In 1", &[]);
    let back = shown.leave().unwrap();
    assert_eq!(back.said, None);
    assert!(
        back.set
            .iter()
            .any(|(id, props)| *id == name && props["value"] == "Pads")
    );
    let closed = shown.event(close, "click", &[]);
    assert_eq!(ports(closed), inputs(&["MIDI In 1", "MIDI In 3"]));
    // the number a new one has is the first that is free
    assert_eq!(
        ports(shown.event(count, "", &[json!(3)])),
        inputs(&["MIDI In 1", "MIDI In 3", "MIDI In 2"])
    );
    let row = p.row(MIDI, midi::OUTPUTS).unwrap();
    assert_eq!(
        row.accept(&json!(2)),
        Ok(json!(["MIDI Out 1", "MIDI Out 2"]))
    );
    assert_eq!(row.accept(&json!([])), Ok(json!([])));
    for bad in [
        json!(["a", "a"]),
        json!([" "]),
        json!([3]),
        json!(17),
        json!("a"),
    ] {
        assert!(row.accept(&bad).is_err(), "{bad}");
    }
}
