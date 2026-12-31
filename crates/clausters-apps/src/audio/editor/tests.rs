use super::*;

fn call(editor: &mut AudioEditor, request: Value) -> Value {
    serde_json::from_str(&call_json(editor, &request.to_string())).unwrap()
}

/// The steps an open operation carries out: the private copy and the join.
fn open(editor: &mut AudioEditor) -> Value {
    match editor.open_steps() {
        Ok(steps) => json!({ "steps": steps_json(&steps) }),
        Err(error) => json!({ "error": error }),
    }
}

/// The steps a save operation carries out, `request` as a save reads it
/// (`path` and `format`), and where it writes.
fn save(editor: &mut AudioEditor, request: Value) -> Value {
    let format = request["format"].as_str().unwrap_or("float").to_string();
    let to = request["path"].as_str().map(str::to_string);
    let written = editor.file.written(FileFormat::of(&format)).unwrap();
    match editor.save_steps(to, &written) {
        Ok((steps, _)) => json!({ "steps": steps_json(&steps), "path": editor.target() }),
        Err(error) => json!({ "error": error }),
    }
}

/// A mono take of 100 frames in buffer 3 at 44.1 kHz, drawn through the join
/// in buffer 9, open in window 900 with its picture in widget 12, and buffers
/// 20 and 21 handed over for new takes.
pub(super) fn opened(channels: u32) -> AudioEditor {
    let mut editor = new_json(
        &json!({"path":"/in/take3.wav","workspace":"/work", "frames": 100, "channels": channels, "rate": 44100})
        .to_string(),
    )
    .unwrap();
    call(&mut editor, json!({"verb": "window", "widget": 12}));
    call(&mut editor, json!({"verb": "sync", "window": 900}));
    editor
}

/// Each part as `(file, start, end)`: the stem of the file it reads.
fn spans(editor: &mut AudioEditor) -> Vec<(String, u64, u64)> {
    let parts = call(editor, json!({"verb": "parts"}))["parts"].clone();
    parts
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            let r = &p["source"]["range"];
            let id = SourceId(p["source"]["source"].as_u64().unwrap());
            let path = editor.file.sources[&id].path.clone();
            let stem = std::path::Path::new(&path)
                .file_stem()
                .unwrap()
                .to_string_lossy()
                .into_owned();
            (
                stem,
                r["start"].as_u64().unwrap(),
                r["end"].as_u64().unwrap(),
            )
        })
        .collect()
}

fn span(file: &str, start: u64, end: u64) -> (String, u64, u64) {
    (file.to_string(), start, end)
}

/// The render steps of `steps`, in order.
fn renders(steps: &Value) -> Vec<Value> {
    steps
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s.get("render").cloned())
        .collect()
}

/// The addresses a turn's steps send, and what they wait for, in order.
fn walk(steps: &Value) -> Vec<String> {
    steps
        .as_array()
        .unwrap()
        .iter()
        .map(|step| {
            if let Some(send) = step.get("send") {
                send["addr"].as_str().unwrap().to_string()
            } else if let Some(awaited) = step.get("await") {
                format!("await {}", awaited["command"].as_str().unwrap())
            } else if step.get("render").is_some() {
                "render".into()
            } else if step.get("replace").is_some() {
                "replace".into()
            } else if step.get("measure").is_some() {
                "measure".into()
            } else {
                "sync".into()
            }
        })
        .collect()
}

/// A message the window sends that asks for a save: whether it did, and the
/// steps the save operation it becomes would write, to where it now names.
fn window_save(editor: &mut AudioEditor, args: Value) -> (bool, Value) {
    let outcome = editor.event(
        &serde_json::from_value(json!({"addr": "/gui_event", "args": args})).unwrap(),
        0,
    );
    assert!(
        outcome.steps.is_none(),
        "a request writes nothing by itself"
    );
    let requested = outcome.save_requested;
    (requested, save(editor, json!({})))
}

fn event(editor: &mut AudioEditor, args: Value) -> Value {
    call(
        editor,
        json!({"verb": "event", "addr": "/gui_event", "version": 0, "args": args}),
    )
}

/// **Opening reads nothing of the file but its peaks, measured once**: the
/// file measured into its peaks in the working folder, no render at all,
/// which the window draws as a list over the file itself.
#[test]
fn opening_measures_the_file_and_draws_its_list() {
    let mut editor = opened(1);
    let steps = open(&mut editor)["steps"].clone();
    assert_eq!(walk(&steps), ["measure"]);
    let measured = &steps[0]["measure"];
    assert_eq!(measured["path"], "/in/take3.wav", "the file itself");
    assert_eq!(measured["label"], "Open", "shown as the open's progress");
    assert_eq!(spans(&mut editor), [span("take3", 0, 100)]);
    let def = call(&mut editor, json!({"verb": "window", "widget": 12}));
    let list = editor
        .shared()
        .told(&def["children"][2]["children"][0]["segments"])
        .expect("a list by reference");
    let file = list.file(list.tree.iter().next().unwrap().part).unwrap();
    assert_eq!(&*file.path, "/in/take3.wav", "the window draws the list");
    assert!(
        file.peaks.as_deref().unwrap().starts_with("/work/take3-"),
        "the peaks are the working folder's"
    );
    assert!(def["children"][2].get("buffer").is_none());
}

/// **A compressed file is decoded at open**: the take is a file of the
/// working folder the open writes with its peaks, the file is never written
/// over (its first save asks for a path), and the window names it.
#[test]
fn a_compressed_file_is_decoded_into_the_working_folder() {
    let mut editor = new_json(
        &json!({"path": "/in/take.mp3", "workspace": "/work", "frames": 100, "channels": 2,
                "rate": 44100, "codec": "mp3"})
        .to_string(),
    )
    .unwrap();
    let steps = open(&mut editor)["steps"].clone();
    assert_eq!(walk(&steps), ["render"]);
    let decoded = &renders(&steps)[0];
    assert_eq!(decoded["path"], "/work/1-decoded.w64");
    assert_eq!(
        (decoded["channels"].clone(), decoded["rate"].clone()),
        (json!(2), json!(44100.0))
    );
    assert_eq!(spans(&mut editor), [span("1-decoded", 0, 100)]);
    let file = editor.file.file();
    assert_eq!(file["untitled"], true, "the first save asks for a path");
    assert_eq!(file["codec"], Value::Null);
    assert_eq!(editor.file.take_name().as_deref(), Some("take.mp3"));
    // a file a part reads in place is measured where it is, as before
    let mut wav = new_json(
        &json!({"path": "/in/take.wav", "workspace": "/work", "frames": 100, "channels": 1,
                "rate": 44100, "codec": "wav"})
        .to_string(),
    )
    .unwrap();
    assert_eq!(walk(&open(&mut wav)["steps"]), ["measure"]);
}

#[test]
fn a_stroke_is_a_new_take_the_size_of_the_stroke_spliced_over_its_frames() {
    let mut editor = opened(1);
    let out = event(
        &mut editor,
        json!([12, 1, 0, "draw", 0, 40, [0.5, -0.5], [0.0, 0.0]]),
    );
    assert_eq!(out["turn"], "route");
    assert_eq!(out["answer"]["seq"], 1);
    let steps = &out["steps"];
    assert_eq!(walk(steps), ["render"]);
    let render = &renders(steps)[0];
    assert_eq!(
        render["path"], "/work/1-2-stroke.w64",
        "a file of the working folder"
    );
    assert_eq!(render["rate"], 44100.0, "at the take's rate");
    assert_eq!(render["label"], "Draw", "its progress named by its verb");
    assert_eq!(
        spans(&mut editor),
        [
            span("take3", 0, 40),
            span("1-2-stroke", 0, 2),
            span("take3", 42, 100)
        ]
    );
    let leg = &out["record"]["legs"][0];
    assert_eq!(leg["forward"]["edit"]["intent"], "parts");
    let before = editor
        .shared()
        .take(leg["backward"]["take"].as_u64().unwrap())
        .unwrap();
    assert_eq!(
        before.parts.count(),
        1,
        "the list before, named by its number"
    );
    // the files each half reads, and the take it names
    assert_eq!(leg["holdsForward"].as_array().unwrap().len(), 3);
    assert_eq!(leg["holdsBackward"].as_array().unwrap().len(), 2);
}

#[test]
fn a_stroke_over_a_wider_take_keeps_the_channels_it_was_not_drawn_on() {
    let mut editor = opened(2);
    let out = event(&mut editor, json!([12, 1, 0, "sample", 1, 10, 0.5, 0.0]));
    let render = &renders(&out["steps"])[0];
    assert_eq!(render["channels"], 2, "every channel of the take");
    assert_eq!(
        spans(&mut editor),
        [
            span("take3", 0, 10),
            span("1-2-stroke", 0, 1),
            span("take3", 11, 100)
        ]
    );
}

#[test]
fn a_stroke_with_no_working_folder_is_refused_and_redrawn() {
    let mut editor = opened(1);
    editor.window_state.workspace = None;
    let out = event(&mut editor, json!([12, 1, 0, "draw", 0, 0, [0.5], [0.0]]));
    assert!(out.get("steps").is_none());
    assert!(
        out["answer"]["reason"]
            .as_str()
            .unwrap()
            .contains("working folder")
    );
    assert_eq!(out["answer"]["corrections"][0]["widget"], 12);
    assert!(out["answer"]["corrections"][0]["props"]["segments"].is_object());
    assert_eq!(spans(&mut editor), [span("take3", 0, 100)]);
}

#[test]
fn a_cut_takes_the_span_out_and_writes_no_samples() {
    let mut editor = opened(1);
    let out = event(&mut editor, json!([12, 1, 0, "cut", 10.0, 20.0]));
    assert_eq!(walk(&out["steps"]), [] as [&str; 0]);
    assert_eq!(
        spans(&mut editor),
        [span("take3", 0, 10), span("take3", 30, 100)]
    );
    assert_eq!(out["record"]["label"], "cut");
    let corrections = &out["answer"]["corrections"];
    let told = editor
        .shared()
        .told(&corrections[0]["props"]["segments"])
        .expect("the new list");
    assert!(
        told.tree.same(&editor.file.contents.parts),
        "the picture is told the new list, the take's own"
    );
    assert_eq!(
        corrections[1],
        json!({"widget": 12, "props": {"cursor": 10, "sel_start": 10, "sel_len": 0}}),
        "the selection is gone, the cursor where the span was"
    );
    assert_eq!(out["selection"]["len"], 0.0);
    assert_eq!(out["cue"], 10);
    assert_eq!(call(&mut editor, json!({"verb": "parts"}))["frames"], 80);

    // all of it: the take is left empty, a file that is a header
    let all = event(&mut editor, json!([12, 2, 1, "cut", 0.0, 80.0]));
    assert!(all["answer"]["reason"].is_null(), "{all}");
    assert!(spans(&mut editor).is_empty());
    assert_eq!(call(&mut editor, json!({"verb": "parts"}))["frames"], 0);
}

/// **A delete is a cut that copies nothing**: the span leaves the list, the
/// history calls it a delete, and the selection goes as a cut's does.
#[test]
fn a_delete_takes_the_span_out_as_a_cut_does() {
    let mut editor = opened(1);
    let out = event(&mut editor, json!([12, 1, 0, "delete", 10.0, 20.0]));
    assert_eq!(
        spans(&mut editor),
        [span("take3", 0, 10), span("take3", 30, 100)]
    );
    assert_eq!(out["record"]["label"], "delete");
    assert!(out.get("clipboard").is_none(), "nothing is copied");
    assert_eq!(out["selection"]["len"], 0.0);
    assert_eq!(out["cue"], 10);
}

#[test]
fn a_paste_of_a_block_is_a_file_of_its_own_put_in_at_the_position() {
    let mut editor = opened(1);
    let clip = Clipboard::samples(1, 3, 44100.0, 0);
    let doc = serde_json::to_string(&clip).unwrap();
    let out = event(
        &mut editor,
        json!([12, 1, 0, "paste", 50.0, "samples", doc, [0.1, 0.2, 0.3]]),
    );
    assert_eq!(walk(&out["steps"]), ["render"]);
    assert_eq!(
        spans(&mut editor),
        [
            span("take3", 0, 50),
            span("1-2-pasted", 0, 3),
            span("take3", 50, 100)
        ]
    );
    assert_eq!(out["record"]["label"], "paste");
}

/// **A paste of another width goes by the paste's rule**: a mono block on
/// both channels of a stereo take, and a stereo block into a mono take
/// mixed, each a file of the take's width.
#[test]
fn a_block_of_another_width_is_fitted_to_the_take() {
    let mut editor = opened(2);
    let mono = serde_json::to_string(&Clipboard::samples(1, 3, 44100.0, 0)).unwrap();
    let out = event(
        &mut editor,
        json!([12, 1, 0, "paste", 50.0, "samples", mono, [0.1, 0.2, 0.3]]),
    );
    assert_eq!(walk(&out["steps"]), ["render"], "{out}");
    assert_eq!(renders(&out["steps"])[0]["channels"], 2);
    assert_eq!(spans(&mut editor)[1], span("1-2-pasted", 0, 3));

    let mut editor = opened(1);
    let stereo = serde_json::to_string(&Clipboard::samples(2, 2, 44100.0, 0)).unwrap();
    let out = event(
        &mut editor,
        json!([
            12,
            1,
            0,
            "paste",
            50.0,
            "samples",
            stereo,
            [0.5, 0.25, 1.0, 0.0]
        ]),
    );
    assert_eq!(walk(&out["steps"]), ["render"], "{out}");
    assert_eq!(renders(&out["steps"])[0]["channels"], 1);
    assert_eq!(spans(&mut editor)[1], span("1-2-pasted", 0, 2));
}

/// **Segments of another width**: a routing is written into the parts' maps
/// and reads nothing, a mix into a mono take is rendered.
#[test]
fn segments_of_another_width_are_routed_or_mixed() {
    let segment = |channels: u32| SegmentPart {
        path: format!("/elsewhere/other{channels}.wav"),
        start: 1_000,
        frames: 20,
        fade_in: 0,
        fade_out: 0,
        fade_in_shape: Default::default(),
        fade_out_shape: Default::default(),
        channels: None,
        source_channels: channels,
        source_frames: 48_000,
        source_rate: 44_100.0,
    };
    let mut editor = opened(2);
    let doc = Clipboard::segments(1, 44_100.0, vec![segment(1)]).to_json();
    let out = event(
        &mut editor,
        json!([12, 1, 0, "paste", 50.0, "segments", doc]),
    );
    assert_eq!(walk(&out["steps"]), [] as [&str; 0], "{out}");
    let parts = call(&mut editor, json!({"verb": "parts"}))["parts"].clone();
    assert_eq!(parts[1]["channels"], json!([0, 0]), "mono on both channels");

    let mut editor = opened(1);
    let doc = Clipboard::segments(2, 44_100.0, vec![segment(2)]).to_json();
    let out = event(
        &mut editor,
        json!([12, 1, 0, "paste", 50.0, "segments", doc]),
    );
    assert_eq!(walk(&out["steps"]), ["render"], "{out}");
    let render = &renders(&out["steps"])[0];
    assert_eq!(render["channels"], 1, "mixed to the take's width");
    assert_eq!(spans(&mut editor)[1], span("1-2-fitted", 0, 20));
}

/// **A paste of segments puts their parts in**: nothing is made, the files
/// they name join the take's.
#[test]
fn a_paste_of_segments_names_their_files_and_makes_nothing() {
    let mut editor = opened(1);
    let part = SegmentPart {
        path: "/elsewhere/other.wav".into(),
        start: 1_000,
        frames: 20,
        fade_in: 0,
        fade_out: 0,
        fade_in_shape: Default::default(),
        fade_out_shape: Default::default(),
        channels: None,
        source_channels: 1,
        source_frames: 48_000,
        source_rate: 44_100.0,
    };
    let doc = Clipboard::segments(1, 44_100.0, vec![part]).to_json();
    let out = event(
        &mut editor,
        json!([12, 1, 0, "paste", 50.0, "segments", doc]),
    );
    assert_eq!(walk(&out["steps"]), [] as [&str; 0]);
    assert_eq!(
        spans(&mut editor),
        [
            span("take3", 0, 50),
            span("other", 1_000, 1_020),
            span("take3", 50, 100)
        ]
    );
}

/// **A take opens with its position cursor on the first frame**, as in any
/// audio editor: there is no take without a cursor, so a selection swept
/// and not let go plays and goes back to where the cursor stands.
#[test]
fn a_take_opens_with_its_cursor_on_the_first_frame() {
    let mut editor = opened(1);
    assert_eq!(call(&mut editor, json!({"verb": "binding"}))["cursor"], 0);
    event(
        &mut editor,
        json!([12, 1, 0, "selection", 20.0, 10.0, false]),
    );
    let play = editor.space();
    assert_eq!((play.start, play.back), (20, 0));
}

/// **A paste lands at its end and is shown whole**: the position cursor
/// goes to the end of what it put in, and where that ran past the view the
/// view opens out to it; a paste inside the view moves nothing of it.
#[test]
fn a_paste_lands_at_its_end_and_is_shown_whole() {
    let mut editor = opened(1);
    let part = |frames| SegmentPart {
        path: "/elsewhere/other.wav".into(),
        start: 0,
        frames,
        fade_in: 0,
        fade_out: 0,
        fade_in_shape: Default::default(),
        fade_out_shape: Default::default(),
        channels: None,
        source_channels: 1,
        source_frames: 48_000,
        source_rate: 44_100.0,
    };
    let view = |out: &Value| -> Option<Value> {
        out["answer"]["corrections"]
            .as_array()?
            .iter()
            .find(|c| c["widget"] == 12 && c["props"].get("view_len").is_some())
            .map(|c| c["props"].clone())
    };
    // the view shows frames 0..60
    event(&mut editor, json!([12, 1, 0, "view", 0.0, 60.0]));
    let doc = Clipboard::segments(1, 44_100.0, vec![part(20)]).to_json();
    let out = event(
        &mut editor,
        json!([12, 2, 0, "paste", 50.0, "segments", doc]),
    );
    assert_eq!(call(&mut editor, json!({"verb": "binding"}))["cursor"], 70);
    assert_eq!(
        view(&out),
        Some(json!({"view_start": 0.0, "view_len": 70.0})),
        "{out}"
    );
    // inside the view: the cursor goes on, the view stays
    let doc = Clipboard::segments(1, 44_100.0, vec![part(5)]).to_json();
    let out = event(
        &mut editor,
        json!([12, 3, 0, "paste", 10.0, "segments", doc]),
    );
    assert_eq!(call(&mut editor, json!({"verb": "binding"}))["cursor"], 15);
    assert_eq!(view(&out), None, "{out}");
    // past the end of the 125 frames: it goes in at the end, and the view
    // opened is measured from there, not from where the paste was asked
    event(&mut editor, json!([12, 4, 0, "view", 0.0, 75.0]));
    let doc = Clipboard::segments(1, 44_100.0, vec![part(20)]).to_json();
    let out = event(
        &mut editor,
        json!([12, 5, 0, "paste", 1_000.0, "segments", doc]),
    );
    assert_eq!(call(&mut editor, json!({"verb": "binding"}))["cursor"], 145);
    assert_eq!(
        view(&out),
        Some(json!({"view_start": 0.0, "view_len": 145.0})),
        "{out}"
    );
}

/// A mix is a sum taken sample for sample, so a block at another rate is
/// refused; its width is fitted as a paste's is.
#[test]
fn a_mix_of_a_block_at_another_rate_is_refused() {
    let mut editor = opened(1);
    let fast = serde_json::to_string(&Clipboard::samples(1, 1, 48000.0, 0)).unwrap();
    let out = event(
        &mut editor,
        json!([12, 2, 0, "mix", 0.0, "samples", fast, [0.1]]),
    );
    assert!(out["answer"]["reason"].as_str().unwrap().contains("Hz"));
    assert_eq!(spans(&mut editor), [span("take3", 0, 100)]);
    let wide = serde_json::to_string(&Clipboard::samples(2, 1, 44100.0, 0)).unwrap();
    let out = event(
        &mut editor,
        json!([12, 3, 0, "mix", 0.0, "samples", wide, [0.1, 0.2]]),
    );
    assert_eq!(walk(&out["steps"]), ["render"], "{out}");
}

/// **A block at another rate pastes as a take at its own rate**, which the
/// list reads at the ratio: nothing is converted on the way in, and a second
/// of the block is a second of the take.
#[test]
fn a_block_at_another_rate_pastes_at_its_own_rate() {
    let mut editor = opened(1);
    let fast = serde_json::to_string(&Clipboard::samples(1, 480, 48000.0, 0)).unwrap();
    let block: Vec<f64> = vec![0.25; 480];
    let out = event(
        &mut editor,
        json!([12, 1, 0, "paste", 50.0, "samples", fast, block]),
    );
    assert_eq!(
        renders(&out["steps"])[0]["rate"],
        48000.0,
        "the take keeps the block's rate"
    );
    assert_eq!(
        spans(&mut editor),
        [
            span("take3", 0, 50),
            span("1-2-pasted", 0, 480),
            span("take3", 50, 100)
        ]
    );
    // 480 frames at 48 kHz are 441 of the take at 44.1 kHz
    assert_eq!(call(&mut editor, json!({"verb": "parts"}))["frames"], 541);
}

#[test]
fn a_list_the_history_hands_back_is_the_take_again() {
    let mut editor = opened(1);
    let out = event(&mut editor, json!([12, 1, 0, "cut", 10.0, 20.0]));
    let before = out["record"]["legs"][0]["backward"].clone();
    assert!(editor.apply(&before));
    assert_eq!(spans(&mut editor), [span("take3", 0, 100)]);
    assert!(!editor.apply(&json!({"intent": "write"})));
}

#[test]
fn a_mix_is_a_new_take_over_the_frames_the_block_lands_on() {
    let mut editor = opened(1);
    let doc = serde_json::to_string(&Clipboard::samples(1, 3, 44100.0, 0)).unwrap();
    let out = event(
        &mut editor,
        json!([12, 1, 0, "mix", 98.0, "samples", doc, [0.1, 0.2, 0.3]]),
    );
    let steps = &out["steps"];
    // the block is a file, of which two frames are mixed and the one past the
    // end of the take makes it longer
    assert_eq!(walk(steps), ["render", "render"]);
    let left = spans(&mut editor);
    assert_eq!(left[..2], [span("take3", 0, 98), span("1-2-mixed", 0, 2)]);
    assert_eq!((left.len(), left[2].1, left[2].2), (3, 2, 3));
    assert_eq!(editor.file.presentation.cursor, 101, "at the block's end");
    assert_eq!(out["record"]["label"], "paste mixed");
}

/// **A save renders the take over its file**, and a file the list reads is
/// never written while it is read: the take is rendered beside it in the
/// working folder and takes the file's place, the file kept there, and the list
/// names the one kept. A save-as names another file.
#[test]
fn a_save_renders_the_take_over_its_file_and_a_save_as_moves_it() {
    let mut editor = opened(1);
    event(&mut editor, json!([12, 1, 0, "cut", 10.0, 20.0]));
    let saved = save(&mut editor, json!({}));
    assert_eq!(saved["path"], "/in/take3.wav");
    assert_eq!(walk(&saved["steps"]), ["render", "replace"]);
    let replaced = &saved["steps"][1]["replace"];
    assert_eq!(replaced["to"], "/in/take3.wav", "the render where it was");
    assert!(
        replaced["held"].as_str().unwrap().starts_with("/work/"),
        "the file the list reads, kept"
    );
    assert!(
        editor
            .file
            .sources
            .values()
            .all(|s| s.path != "/in/take3.wav"),
        "the list reads the moved file"
    );
    let moved = save(
        &mut editor,
        json!({"path": "/takes/b.wav", "format": "int24"}),
    );
    assert_eq!(moved["path"], "/takes/b.wav");
    assert_eq!(
        walk(&moved["steps"])[0],
        "render",
        "a file nothing reads is rendered in place"
    );
    assert_eq!(renders(&moved["steps"])[0]["format"], "int24");
    assert_eq!(save(&mut editor, json!({}))["path"], "/takes/b.wav");
    assert!(save(&mut editor, json!({"format": "mp3"}))["error"].is_string());
}

#[test]
fn ctrl_s_over_the_window_is_a_save() {
    let mut editor = opened(1);
    call(&mut editor, json!({"verb": "sync", "path": "/takes/a.wav"}));
    let out = event(&mut editor, json!([900, 5, 0, "save"]));
    assert_eq!(out["answer"]["seq"], 5);
    assert!(out.get("record").is_none(), "a save is no edit");
    let (requested, saved) = window_save(&mut editor, json!([900, 6, 0, "save"]));
    assert!(requested);
    assert_eq!(walk(&saved["steps"])[0], "render");
    assert_eq!(saved["path"], "/takes/a.wav");
}

/// **The space bar over the window is the application's play**: with nothing
/// placed the take plays whole and goes back to its start; a placed cursor is
/// where it starts and goes back to; a selection plays its span; and the loop
/// switch the host sends beside the verb makes it repeat.
#[test]
fn the_space_bar_asks_the_playback_for_the_pass_the_view_says() {
    let mut editor = opened(1);
    let whole = event(&mut editor, json!([900, 1, 0, "play", 0]));
    assert_eq!(
        whole["play"],
        json!({"start": 0, "pass": {"kind": "until", "end": 100, "back": 0}, "back": 0})
    );
    let placed = event(&mut editor, json!([12, 2, 0, "locate", 40]));
    assert_eq!(placed["cue"], 40, "the playback is cued on the cursor");
    let from = event(&mut editor, json!([900, 3, 0, "play", 0]));
    assert_eq!(from["play"]["start"], 40);
    assert_eq!(from["play"]["back"], 40);
    event(&mut editor, json!([12, 4, 0, "selection", 10, 20]));
    let looped = event(&mut editor, json!([900, 5, 0, "play", 1]));
    assert_eq!(
        looped["play"],
        json!({"start": 10, "pass": {"kind": "loop", "from": 10, "to": 30}, "back": 40})
    );
}

/// **The caller sets what a hand would**: a span in seconds is the frames a
/// sweep leaves, drawn as its band and played by the space bar; a cursor is
/// where a stop goes back to; and the play is the one the space bar asks for.
#[test]
fn a_span_and_a_cursor_set_by_the_caller_are_what_the_space_bar_plays() {
    let mut editor = opened(1);
    let band = call(
        &mut editor,
        json!({"verb": "span", "span": [10.0 / 44100.0, 30.0 / 44100.0]}),
    );
    assert_eq!(band, json!({"sel_start": 10, "sel_len": 20}));
    let cue = call(&mut editor, json!({"verb": "locate", "at": 40.0 / 44100.0}));
    assert_eq!(cue["cue"], 40);
    call(&mut editor, json!({"verb": "looping", "on": true}));
    let play = call(&mut editor, json!({"verb": "play"}));
    assert_eq!(
        play,
        json!({"start": 10, "pass": {"kind": "loop", "from": 10, "to": 30}, "back": 40})
    );
    let none = call(&mut editor, json!({"verb": "span", "span": null}));
    assert_eq!(
        none,
        json!({"sel_start": 0, "sel_len": 0}),
        "no span, no band"
    );
    call(&mut editor, json!({"verb": "looping", "on": false}));
    let whole = call(&mut editor, json!({"verb": "play"}));
    assert_eq!(whole["start"], 40, "from the cursor");
}

/// **`L` over the window changes the pass in progress**: how it ends now,
/// read off the view as a play's is, and no play.
#[test]
fn the_loop_key_asks_the_pass_in_progress_to_follow() {
    let mut editor = opened(1);
    event(&mut editor, json!([12, 2, 0, "selection", 10, 20]));
    let looped = event(&mut editor, json!([900, 3, 0, "loop", 1]));
    assert!(looped.get("play").is_none(), "no play");
    assert_eq!(
        looped["pass"],
        json!({"kind": "loop", "from": 10, "to": 30})
    );
}

/// **A selection redrawn is the span a loop in progress follows**: every
/// move of the sweep says the span; its release marker says to put the head
/// into it without moving the cursor. A click empties the selection at its press
/// -- gives the loop the whole take back and places nothing.
#[test]
fn a_redrawn_selection_is_the_span_a_loop_in_progress_follows() {
    let mut editor = opened(1);
    let pressed = event(&mut editor, json!([12, 1, 0, "selection", 10, 0]));
    assert_eq!(
        pressed["follow"],
        json!({"from": 0, "to": 100, "place": false}),
        "no selection: the take"
    );
    let swept = event(&mut editor, json!([12, 2, 0, "selection", 10, 20]));
    assert_eq!(
        swept["follow"],
        json!({"from": 10, "to": 30, "place": false})
    );
    let let_go = event(&mut editor, json!([12, 3, 0, "selection", 10, 20, true]));
    assert_eq!(
        let_go["follow"],
        json!({"from": 10, "to": 30, "place": true})
    );
    // the window is told the position cursor went to the span's start, where
    // the play cursor is cued: the two move together
    assert_eq!(let_go["cue"], 10);
    assert!(
        let_go["answer"]["corrections"].as_array().is_some_and(|c| c
            .iter()
            .any(|c| c["widget"] == 12 && c["props"]["cursor"] == 10)),
        "{let_go}"
    );
    // A cursor placed anywhere else is a mark, and the loop is left alone.
    let marked = event(&mut editor, json!([12, 4, 0, "locate", 60]));
    assert!(marked.get("follow").is_none());
    event(&mut editor, json!([12, 5, 0, "selection", 60, 0]));
    let clicked = event(&mut editor, json!([12, 6, 0, "locate", 60]));
    assert!(clicked.get("follow").is_none(), "a click places no head");
}

/// A release names the exact selected frames even far into a take, and puts
/// the position cursor at the selection's first frame.
#[test]
fn a_selection_far_into_a_take_is_matched_to_the_frame() {
    // An hour at 48 kHz, and an odd frame in it.
    let mut editor = new_json(
        &json!({"path":"/in/take3.wav","workspace":"/work", "frames": 200_000_000_u64, "channels": 1, "rate": 48000})
        .to_string(),
    )
    .unwrap();
    call(&mut editor, json!({"verb": "window", "widget": 12}));
    let far = 172_800_001_u64;
    event(&mut editor, json!([12, 1, 0, "selection", far, 20]));
    let beside = event(&mut editor, json!([12, 2, 0, "locate", far + 1]));
    assert!(beside.get("follow").is_none(), "a frame away is elsewhere");
    let let_go = event(&mut editor, json!([12, 3, 0, "selection", far, 20, true]));
    assert_eq!(let_go["follow"]["place"], json!(true));
    assert_eq!(editor.file.presentation.cursor, far);
    assert_eq!(let_go["cue"], json!(far), "the music goes there too");
}

/// **The level meter stands beside the take** once a playback says where it
/// writes, and the window says the space bar is its own.
#[test]
fn the_window_carries_the_meter_and_plays_its_own_take() {
    let mut editor = opened(2);
    let bare = call(
        &mut editor,
        json!({"verb": "window", "widget": 12, "meter": 13}),
    );
    assert_eq!(
        bare["children"].as_array().unwrap().len(),
        3,
        "the toolbar, its line and the take: nothing measures it yet"
    );
    assert_eq!(bare["plays"], true);
    call(
        &mut editor,
        json!({"verb": "sync", "meters": {"bus": 40, "channels": 2}}),
    );
    let window = call(
        &mut editor,
        json!({"verb": "window", "widget": 12, "meter": 13}),
    );
    let meter = &window["children"][2]["children"][0]["children"][1]["children"][0];
    assert_eq!(meter["type"], "meter");
    assert_eq!(meter["id"], 13);
    assert_eq!(meter["bus"], 40);
    assert_eq!(meter["rate"], "control");
    assert_eq!(meter["scale"], "db", "an amplitude, read in decibels");
    assert_eq!(meter["channels"], 2);
}

/// The audio editor opened with its dialogs numbered from 400, in the order
/// the crate names them.
fn with_dialogs(facts: Value) -> (AudioEditor, BTreeMap<String, i64>) {
    let mut editor = opened(2);
    call(&mut editor, facts);
    let names = call(&mut editor, json!({"verb": "dialogs"}))["dialogs"].clone();
    let ids: BTreeMap<String, i64> = names
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, n)| (n.as_str().unwrap().to_string(), 400 + i as i64))
        .collect();
    let window = call(
        &mut editor,
        json!({"verb": "window", "widget": 12, "dialogs": ids}),
    );
    assert!(
        window.to_string().contains("\"Save as\""),
        "the window holds its dialogs"
    );
    (editor, ids)
}

/// **A file not written yet asks where it goes**: Ctrl+S opens the host's
/// file dialog rather than writing, then asks the depth, and its `OK`
/// writes the join there -- the path the file is from then on.
#[test]
fn an_untitled_file_is_saved_through_the_save_as_form() {
    let (mut editor, ids) = with_dialogs(json!({"verb": "sync", "untitled": true}));
    assert_eq!(
        call(&mut editor, json!({"verb": "file"}))["path"],
        Value::Null
    );
    assert_eq!(
        call(&mut editor, json!({"verb": "files"}))["files"][0]["label"],
        "untitled"
    );
    let asked = event(&mut editor, json!([900, 1, 0, "save"]));
    assert!(asked.get("steps").is_none(), "nothing is written yet");
    assert_eq!(
        corrections_of(&asked, ids["file"])["open"],
        1,
        "the host's dialog"
    );
    assert_eq!(corrections_of(&asked, ids["file"])["mode"], "save");

    let depth = event(
        &mut editor,
        json!([ids["file"], 2, 0, "chosen", "WAV", "/takes/new.wav"]),
    );
    assert!(depth.get("steps").is_none(), "the depth is asked first");
    assert_eq!(corrections_of(&depth, ids["depth"])["open"], 1);
    let ok = event(&mut editor.clone(), json!([ids["depth:ok"], 3, 0, "click"]));
    assert_eq!(corrections_of(&ok, ids["depth"]), json!({"open": 0}));
    let (requested, saved) = window_save(&mut editor, json!([ids["depth:ok"], 3, 0, "click"]));
    assert!(requested);
    assert_eq!(renders(&saved["steps"])[0]["path"], "/takes/new.wav");
    let file = call(&mut editor, json!({"verb": "file"}));
    assert_eq!(file["path"], "/takes/new.wav");
    assert_eq!(file["untitled"], false);
    // **the list names it by the file it was saved as**, untitled no more
    let label = |editor: &mut AudioEditor| {
        call(editor, json!({"verb": "files"}))["files"][0]["label"].clone()
    };
    assert_eq!(label(&mut editor), "new.wav");
    // and the next Ctrl+S writes there with no form
    let (requested, again) = window_save(&mut editor, json!([900, 4, 0, "save"]));
    assert!(requested);
    assert_eq!(walk(&again["steps"]), ["render"]);
    assert_eq!(renders(&again["steps"])[0]["path"], "/takes/new.wav");
}

/// A save-as starts at the file the take is written to; its dialog
/// cancelled takes the form down and changes nothing.
#[test]
fn a_save_as_starts_at_its_file_and_cancel_closes_it() {
    let (mut editor, ids) = with_dialogs(json!({"verb": "sync", "path": "/takes/a.wav"}));
    let shown = event(&mut editor, json!([900, 1, 0, "save_as"]));
    assert_eq!(corrections_of(&shown, ids["file"])["path"], "/takes/a.wav");
    let cancelled = event(&mut editor, json!([ids["file"], 2, 0, "cancel"]));
    assert_eq!(corrections_of(&cancelled, ids["file"]), json!({"open": 0}));
    assert_eq!(
        call(&mut editor, json!({"verb": "file"}))["path"],
        "/takes/a.wav"
    );
}

/// **A new file is the client's to open**: the form opens on the window's
/// shape, in 32-bit float, and its `OK` names the shape asked for in the
/// outcome -- with no frames, since a new file has no samples, and no
/// length to ask.
#[test]
fn the_new_file_form_names_a_shape_for_the_client() {
    let (mut editor, ids) = with_dialogs(json!({"verb": "sync"}));
    assert!(!ids.contains_key("new:seconds"), "no length is asked");
    let shown = event(&mut editor, json!([900, 1, 0, "new_file"]));
    let text = shown["answer"]["corrections"].to_string();
    assert!(
        text.contains("\"value\":\"2\"") && text.contains("44100"),
        "{text}"
    );
    event(&mut editor, json!([ids["new:channels"], 2, 0, "4"]));
    let made = event(&mut editor, json!([ids["new:ok"], 4, 0, "click"]));
    assert_eq!(
        made["newFile"],
        json!({"channels": 4, "frames": 0, "rate": 44100.0, "format": "float"})
    );
    event(&mut editor, json!([900, 5, 0, "new_file"]));
    event(&mut editor, json!([ids["new:rate"], 6, 0, "fast"]));
    let refused = event(&mut editor, json!([ids["new:ok"], 7, 0, "click"]));
    assert!(refused.get("newFile").is_none());
    assert!(refused["answer"]["reason"].is_string());
}

/// **A new file has no samples, and is saved in the format it was made
/// in**: an open, empty take, written nowhere yet, whose first save asks
/// for a path and writes 32-bit float.
#[test]
fn a_new_file_is_an_empty_take_in_its_format() {
    let mut editor = new_json(
        &json!({"workspace": "/work", "frames": 0, "channels": 2, "rate": 48000,
                "untitled": true, "sample_format": "float"})
        .to_string(),
    )
    .unwrap();
    assert!(
        walk(&open(&mut editor)["steps"]).is_empty(),
        "nothing to write"
    );
    assert!(spans(&mut editor).is_empty(), "no samples");
    let file = editor.file.file();
    assert_eq!(file["untitled"], true);
    assert_eq!(file["format"], "float");
    assert_eq!(file["channels"], 2);
    assert_eq!(
        call(&mut editor, json!({"verb": "binding"}))["empty"],
        Value::Null
    );
}

/// A window composed without the dialogs saves an untitled file nowhere and
/// says so, and opens no form.
#[test]
fn without_dialogs_an_untitled_save_is_refused() {
    let mut editor = opened(1);
    call(&mut editor, json!({"verb": "sync", "untitled": true}));
    let out = event(&mut editor, json!([900, 1, 0, "save"]));
    assert!(out["answer"]["reason"].as_str().unwrap().contains("path"));
    let form = event(&mut editor, json!([900, 2, 0, "new_file"]));
    assert!(
        form["answer"]["reason"]
            .as_str()
            .unwrap()
            .contains("dialogs")
    );
}

/// **Folding is the editor's view state**: a script's verb, a menu entry
/// carrying its channel and a press on a strip's name all change one list, and
/// each answers with the take widget's `folded` prop.
#[test]
fn channels_fold_solo_and_unfold_through_one_state() {
    let mut editor = opened(4);
    let folded = |out: &Value| out["answer"]["corrections"][0]["props"]["folded"].clone();
    let act = call(
        &mut editor,
        json!({"verb": "fold_channel", "version": 0, "channel": 2}),
    );
    assert_eq!(folded(&act), json!([2]));
    let solo = event(&mut editor, json!([900, 1, 0, "solo_channel:1"]));
    assert_eq!(folded(&solo), json!([0, 2, 3]));
    let unfold = event(&mut editor, json!([12, 2, 0, "unfold", 3]));
    assert_eq!(folded(&unfold), json!([0, 2]));
    assert_eq!(
        call(&mut editor, json!({"verb": "folded"}))["folded"],
        json!([0, 2])
    );
    let window = call(&mut editor, json!({"verb": "window", "widget": 12}));
    assert!(
        window.to_string().contains("\"folded\":[0,2]"),
        "the window draws it"
    );
    assert!(
        window.to_string().contains("solo_channel:3"),
        "a menu entry per channel"
    );
    let all = event(&mut editor, json!([900, 3, 0, "show_all_channels"]));
    assert_eq!(folded(&all), json!([]));
    let wrong = call(
        &mut editor,
        json!({"verb": "fold_channel", "version": 0, "channel": 9}),
    );
    assert!(
        wrong["answer"]["reason"]
            .as_str()
            .unwrap()
            .contains("channel 9")
    );
}

/// **A field's focus is not its text**: the host reports `"focus" 1` when a
/// field takes the keyboard, and the form keeps what was typed.
#[test]
fn a_fields_focus_report_is_not_what_it_holds() {
    let (mut editor, ids) = with_dialogs(json!({"verb": "sync"}));
    event(&mut editor, json!([900, 1, 0, "new_file"]));
    event(&mut editor, json!([ids["new:channels"], 2, 0, "focus", 1]));
    event(&mut editor, json!([ids["new:channels"], 3, 0, "3"]));
    event(&mut editor, json!([ids["new:channels"], 4, 0, "focus", 0]));
    let made = event(&mut editor, json!([ids["new:ok"], 5, 0, "click"]));
    assert_eq!(made["newFile"]["channels"], 3);
    event(&mut editor, json!([900, 6, 0, "save_as"]));
    event(
        &mut editor,
        json!([ids["file"], 7, 0, "chosen", "WAV", "/in/focus.wav"]),
    );
    event(&mut editor, json!([ids["depth:format"], 8, 0, "focus", 1]));
    let (_, saved) = window_save(&mut editor, json!([ids["depth:ok"], 9, 0, "click"]));
    assert_eq!(renders(&saved["steps"])[0]["path"], "/in/focus.wav");
}

/// **A file to open is the client's to open**, as a new one is: what the
/// host's dialog chose is named in the outcome.
#[test]
fn the_open_file_form_names_a_path_for_the_client() {
    let (mut editor, ids) = with_dialogs(json!({"verb": "sync"}));
    let shown = event(&mut editor, json!([900, 1, 0, "open_file"]));
    assert_eq!(corrections_of(&shown, ids["open"])["open"], 1);
    let opened = event(
        &mut editor,
        json!([
            ids["open"],
            2,
            0,
            "chosen",
            "All supported",
            "/takes/b.flac",
            "/takes/c.wav"
        ]),
    );
    assert_eq!(
        opened["openFile"],
        json!({"paths": ["/takes/b.flac", "/takes/c.wav"]})
    );
    assert_eq!(corrections_of(&opened, ids["open"]), json!({"open": 0}));
    assert!(opened.get("steps").is_none(), "nothing is written");
}

/// The props the answer `turned` corrects widget `id` with, merged.
fn corrections_of(turned: &Value, id: i64) -> Value {
    let mut props = serde_json::Map::new();
    for c in turned["answer"]["corrections"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if c["widget"] == id
            && let Some(map) = c["props"].as_object()
        {
            props.extend(map.clone());
        }
    }
    Value::Object(props)
}

/// The widget numbered `id` in a window's tree.
fn widget_in(tree: &Value, id: i64) -> Option<&Value> {
    if tree["id"] == id {
        return Some(tree);
    }
    tree["children"]
        .as_array()?
        .iter()
        .find_map(|child| widget_in(child, id))
}

/// **The open form is the host's file dialog**: it asks for the audio
/// files, several at once; cancelled, it goes down and opens nothing.
#[test]
fn the_open_form_is_the_host_s_file_dialog() {
    let (mut editor, ids) = with_dialogs(json!({"verb": "sync"}));
    let window = call(
        &mut editor,
        json!({"verb": "window", "widget": 12, "dialogs": ids}),
    );
    let drawn = widget_in(&window, ids["open"]).expect("the dialog is in the window");
    assert_eq!(drawn["type"], "file_dialog");
    assert_eq!(drawn["multiple"], true);
    assert!(drawn["kinds"].to_string().contains("flac"));
    event(&mut editor, json!([900, 1, 0, "open_file"]));
    let cancelled = event(&mut editor, json!([ids["open"], 2, 0, "cancel"]));
    assert_eq!(corrections_of(&cancelled, ids["open"]), json!({"open": 0}));
    assert!(cancelled.get("openFile").is_none());
}

/// **A window drawn again while the open form is up shows it again**; a
/// window closed has no form up when it opens again.
#[test]
fn a_redrawn_window_keeps_the_form_up_and_a_closed_one_drops_it() {
    let (mut editor, ids) = with_dialogs(json!({"verb": "sync"}));
    event(&mut editor, json!([900, 1, 0, "open_file"]));
    let redrawn = call(
        &mut editor,
        json!({"verb": "window", "widget": 12, "dialogs": ids}),
    );
    assert_eq!(widget_in(&redrawn, ids["open"]).unwrap()["open"], true);

    call(
        &mut editor,
        json!({"verb": "event", "addr": "/gui_closed", "version": 0, "args": [900]}),
    );
    let reopened = call(
        &mut editor,
        json!({"verb": "window", "widget": 12, "dialogs": ids}),
    );
    assert!(
        widget_in(&reopened, ids["open"])
            .unwrap()
            .get("open")
            .is_none()
    );
    call(&mut editor, json!({"verb": "sync", "window": 900}));
    let ignored = event(
        &mut editor,
        json!([ids["open"], 5, 0, "chosen", "WAV", "/takes/a.wav"]),
    );
    assert!(ignored.get("openFile").is_none());
}

/// **File > Close file names the file in focus by its identity**, which
/// `close_file` reads -- not by the buffer its join is drawn in. Closing the
/// last file leaves the editor open with none.
#[test]
fn the_close_file_entry_names_the_focused_file_by_its_identity() {
    let mut editor = opened(1);
    let asked = event(&mut editor, json!([900, 1, 0, "close_file"]));
    let action = &asked["fileAction"];
    assert_eq!(action["verb"], "close_file");
    let closed = call(
        &mut editor,
        json!({"verb": "close_file", "file": action["file"]}),
    );
    assert!(closed.get("error").is_none(), "{closed}");
    assert_eq!(closed["empty"], true);
    assert!(closed.get("close").is_none(), "the window is not closed");
    assert!(closed["binding"].is_null());
    assert_eq!(closed["restructure"], true, "drawn again, empty");
}

/// **A window with no file open says nothing of the one closed**: neither its
/// statistics nor its rate and depth in the status bar.
#[test]
fn a_closed_file_is_said_nowhere() {
    let mut editor = opened(1);
    let mut measured = clausters_core::analysis::statistics::Statistics::new(1, 48_000.0);
    measured.push(&[0.5, -0.25]);
    editor.file.statistics = Some((editor.file.revision, measured.finish()));
    assert!(editor.statistics().is_some());
    assert_ne!(editor.status_items(), json!([]));
    let file = editor.file.id.0;
    call(&mut editor, json!({"verb": "close_file", "file": file}));
    assert!(editor.statistics().is_none());
    assert_eq!(editor.status_items(), json!([]));
}

/// **An editor with no file open** is the application on its own: its window
/// keeps the menu bar, the file list and the dialogs and says how to open a
/// file where the take would be; the window's own verbs are answered and
/// every verb that acts on a file is refused, saying why.
#[test]
fn an_editor_opens_with_no_file_and_answers_only_the_window_s_verbs() {
    let mut editor = new_json(r#"{"empty":true,"window":900}"#).unwrap();
    let names = call(&mut editor, json!({"verb": "dialogs"}))["dialogs"].clone();
    let ids: BTreeMap<String, i64> = names
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, n)| (n.as_str().unwrap().to_string(), 400 + i as i64))
        .collect();
    let tree = call(
        &mut editor,
        json!({"verb": "window", "widget": 12, "filesWidget": 20, "dialogs": ids}),
    );
    let placeholder = widget_in(&tree, 12).expect("the take's place");
    assert_eq!(placeholder["type"], "label");
    assert_eq!(placeholder["text"], crate::chrome::NO_FILE);
    assert!(tree["menu"].is_array(), "the menu bar stays");
    assert!(widget_in(&tree, 20).is_some(), "the file list stays");
    assert!(widget_in(&tree, ids["open"]).is_some(), "the dialogs stay");
    assert!(!tree.to_string().contains("\"signal\""), "no take is drawn");

    assert_eq!(
        call(&mut editor, json!({"verb": "binding"})),
        json!({"empty": true})
    );
    assert_eq!(
        call(&mut editor, json!({"verb": "file"})),
        json!({"empty": true})
    );
    assert_eq!(
        call(&mut editor, json!({"verb": "playback"}))["active"],
        false
    );
    assert_eq!(
        call(&mut editor, json!({"verb": "files"}))["files"],
        json!([])
    );
    let playing = call(&mut editor, json!({"verb": "playing", "file": null}));
    assert!(
        playing["corrections"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["widget"] == 20),
        "nothing addressed to a take, pane or meter the window does not draw: {playing}"
    );
    for verb in ["parts", "save", "span", "play", "view_wave", "envelope"] {
        assert_eq!(
            call(&mut editor, json!({"verb": verb}))["error"],
            NO_FILE_OPEN,
            "{verb}"
        );
    }

    let saved = event(&mut editor, json!([900, 1, 0, "save"]));
    assert_eq!(saved["answer"]["reason"], NO_FILE_OPEN);
    let shown = event(&mut editor, json!([900, 2, 0, "open_file"]));
    assert_eq!(corrections_of(&shown, ids["open"])["open"], 1);
    let picked = event(
        &mut editor,
        json!([ids["open"], 3, 0, "chosen", "WAV", "/a.wav"]),
    );
    assert_eq!(picked["openFile"], json!({"paths": ["/a.wav"]}));

    let actions = editor.actions(1, ServerInstance::default(), false, false, false, false);
    for verb in [
        "new_file",
        "open_file",
        "close",
        "keys",
        "toggle_panel:files",
    ] {
        assert!(actions[verb].enabled, "{verb}");
    }
    for verb in ["save", "cut", "close_file", "play"] {
        assert_eq!(
            actions[verb].reason.as_deref(),
            Some(NO_FILE_OPEN),
            "{verb}"
        );
    }
}

/// **The first file added to an empty editor** is the one in focus, and the
/// window draws it.
#[test]
fn a_file_added_to_an_empty_editor_comes_into_focus() {
    let mut editor = new_json(r#"{"empty":true,"window":900}"#).unwrap();
    call(&mut editor, json!({"verb": "window", "widget": 12}));
    let added = call(
        &mut editor,
        json!({"verb": "add_file", "path":"/in/take50.wav","workspace":"/work", "frames": 200, "channels": 1,
               "rate": 48000, "path": "/a.wav"}),
    );
    assert!(added.get("error").is_none(), "{added}");
    assert_eq!(added["binding"]["id"], 2);
    let files = call(&mut editor, json!({"verb": "files"}))["files"].clone();
    assert_eq!(files.as_array().unwrap().len(), 1);
    let tree = call(&mut editor, json!({"verb": "window", "widget": 12}));
    assert_ne!(
        widget_in(&tree, 12).unwrap()["type"],
        "label",
        "the take is drawn"
    );
    assert_eq!(call(&mut editor, json!({"verb": "parts"}))["frames"], 200);
}

/// **A copy is the span's parts, by location**: no step, no buffer, a
/// clipboard of segments naming the files; a paste into another editor, at
/// another rate, puts the parts in and makes nothing. No sample moves.
#[test]
fn a_copy_names_the_span_s_files_and_a_paste_elsewhere_reads_them() {
    let mut editor = opened(1);
    let copied = event(&mut editor, json!([12, 1, 0, "copy", 10.0, 20.0]));
    assert!(copied.get("steps").is_none(), "nothing is made");
    assert!(copied.get("clipboardBuffer").is_none());
    let doc = copied["clipboard"].as_str().unwrap().to_string();
    let clip: Value = serde_json::from_str(&doc).unwrap();
    assert_eq!(clip["content"]["kind"], "segments");
    assert_eq!(clip["content"]["frames"], 20);
    // the copy is held by reference, and names the files it reads
    assert_eq!(clip["content"]["held"]["files"], json!(["/in/take3.wav"]));
    let held = editor
        .shared()
        .copy(clip["content"]["held"]["id"].as_u64().unwrap())
        .unwrap();
    let first = held.tree.iter().next().unwrap().part;
    assert_eq!(first.source.range.unwrap().start, 10);
    assert!(copied.get("record").is_none(), "a copy is not an edit");
    assert_eq!(spans(&mut editor), [span("take3", 0, 100)]);

    let mut other = new_json(
        &json!({"path":"/in/take30.wav","workspace":"/work2", "frames": 100, "channels": 1, "rate": 48000})
        .to_string(),
    )
    .unwrap();
    // two editors of one context keep their copies in one place
    other.share(editor.shared().clone());
    call(&mut other, json!({"verb": "window", "widget": 12}));
    let pasted = event(
        &mut other,
        json!([12, 1, 0, "paste", 50.0, "segments", doc]),
    );
    assert_eq!(walk(&pasted["steps"]), [] as [&str; 0]);
    assert_eq!(
        spans(&mut other),
        [
            span("take30", 0, 50),
            span("take3", 10, 30),
            span("take30", 50, 100)
        ]
    );
    // 20 frames at 44.1 kHz are 22 of a take at 48 kHz, read at the ratio
    assert_eq!(call(&mut other, json!({"verb": "parts"}))["frames"], 122);
}

#[test]
fn a_cut_waits_for_copy_completion_and_checks_its_original_target() {
    let mut editor = opened(1);
    let prepared = event(&mut editor, json!([12, 1, 0, "copy_cut", 10, 20]));
    assert!(prepared["continued"].is_object());
    assert!(!prepared["changed"].as_bool().unwrap_or(false));
    assert_eq!(spans(&mut editor), [span("take3", 0, 100)]);
    let completed = editor.act(&prepared["continued"], 0);
    assert!(completed.changed);
    assert_eq!(
        spans(&mut editor),
        [span("take3", 0, 10), span("take3", 30, 100)]
    );
    let duplicate = editor.act(&prepared["continued"], 1);
    assert!(!duplicate.changed);
    assert_eq!(
        spans(&mut editor),
        [span("take3", 0, 10), span("take3", 30, 100)]
    );
}

#[test]
fn a_copy_mixes_into_a_span_a_rate_mismatch_refuses_and_a_width_is_fitted() {
    let mut editor = opened(1);
    let copied = event(&mut editor, json!([12, 1, 0, "copy", 0, 20]));
    let doc = copied["clipboard"].as_str().unwrap();
    let mixed = event(&mut editor, json!([12, 2, 0, "mix", 90, "segments", doc]));
    assert!(mixed["changed"].as_bool().unwrap());
    assert_eq!(walk(&mixed["steps"]), ["render"]);
    assert_eq!(
        spans(&mut editor),
        [
            span("take3", 0, 90),
            span("1-2-mixed", 0, 10),
            span("take3", 10, 20)
        ],
        "what runs past the take makes it longer"
    );
    let mut invalid: Value = serde_json::from_str(doc).unwrap();
    invalid["content"]["sample_rate"] = json!(48000);
    let refused = event(
        &mut editor,
        json!([12, 3, 1, "mix", 0, "segments", invalid.to_string()]),
    );
    assert!(refused["answer"]["reason"].is_string());
    assert!(refused.get("steps").is_none());
    let mut wide: Value = serde_json::from_str(doc).unwrap();
    wide["content"]["channels"] = json!(2);
    let fitted = event(
        &mut editor,
        json!([12, 4, 1, "paste", 0, "segments", wide.to_string()]),
    );
    assert_eq!(walk(&fitted["steps"]), ["render"], "a stereo copy is mixed");
}

#[test]
fn truncated_and_non_numeric_sample_payloads_refuse_without_allocating() {
    for samples in [
        json!([0.1]),
        json!([0.1, 0.2, 0.3, 0.4]),
        json!([0.1, "bad", 0.3]),
    ] {
        let mut editor = opened(1);
        let doc = Clipboard::samples(1, 3, 44100.0, 0).to_json();
        let refused = event(
            &mut editor,
            json!([12, 1, 0, "paste", 0, "samples", doc, samples]),
        );
        assert!(refused["answer"]["reason"].is_string());
        assert!(refused.get("steps").is_none());
        assert_eq!(spans(&mut editor), [span("take3", 0, 100)]);
    }
}

/// **A window coming back looks at its files on disk**: a file another program
/// changed is read again when it has no changes, and with changes asked about
/// (said, in a window with no dialogs), each change once; a file gone is
/// said once; a window put away says nothing.
#[test]
fn a_file_changed_on_disk_is_read_again_when_the_window_comes_back() {
    let dir = std::env::temp_dir().join(format!("clausters-audio-back-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("take3.wav");
    std::fs::write(&path, b"as read").unwrap();
    let mut editor = new_json(
        &json!({"path": path, "workspace": "/work", "frames": 100, "channels": 1,
                "rate": 44100})
        .to_string(),
    )
    .unwrap();
    call(&mut editor, json!({"verb": "window", "widget": 12}));
    call(&mut editor, json!({"verb": "sync", "window": 900}));
    let mut seq = 3;
    let mut came = |editor: &mut AudioEditor, back: i64| {
        seq += 1;
        let out = event(editor, json!([900, seq, 0, "activated", back]));
        (out["answer"]["reason"].clone(), out["readAgain"].clone())
    };
    assert!(came(&mut editor, 1).0.is_null(), "unchanged");
    std::fs::write(&path, b"another program's").unwrap();
    assert!(
        came(&mut editor, 0).0.is_null(),
        "a window put away says nothing"
    );
    let id = editor.file.id.0;
    let (said, again) = came(&mut editor, 1);
    assert_eq!(said, "take3.wav changed on disk and was read again");
    assert_eq!(again, json!([[id, path]]));
    assert!(came(&mut editor, 1).0.is_null(), "said once");
    editor.file.dirty = true;
    std::fs::write(&path, b"another program's again").unwrap();
    let (said, again) = came(&mut editor, 1);
    assert_eq!(said, "take3.wav changed on disk");
    assert!(again.is_null(), "work unsaved is not read over");
    editor.file.dirty = false;
    std::fs::remove_file(&path).unwrap();
    assert_eq!(came(&mut editor, 1).0, "take3.wav is no longer on disk");
    assert!(came(&mut editor, 1).0.is_null(), "said once");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// **A long span is reversed in pieces, from its end**: each piece of it
/// reversed into a file of its own, the pieces in the reverse order of the
/// span's, so what a render holds at once is a piece and never the span.
#[test]
fn a_long_span_is_reversed_in_pieces_from_its_end() {
    let piece = super::REVERSE_PIECE;
    let frames = 2 * piece + 1_000;
    let mut editor = new_json(
        &json!({"path":"/in/long.wav","workspace":"/work", "frames": frames, "channels": 1,
                "rate": 48000})
        .to_string(),
    )
    .unwrap();
    call(&mut editor, json!({"verb": "window", "widget": 12}));
    call(&mut editor, json!({"verb": "sync", "window": 900}));
    let out = event(
        &mut editor,
        json!([12, 1, 0, "reverse", 0.0, frames as f64]),
    );
    assert!(out["answer"]["reason"].is_null(), "{out}");
    let got = spans(&mut editor);
    let stems: Vec<&str> = got.iter().map(|(s, _, _)| s.as_str()).collect();
    assert_eq!(stems.len(), 3, "{got:?}");
    for (k, stem) in stems.iter().enumerate() {
        assert!(stem.ends_with(&format!("reversed-{k}")), "{got:?}");
    }
    let lens: Vec<u64> = got.iter().map(|(_, a, b)| b - a).collect();
    assert_eq!(lens, [piece, piece, 1_000], "the end first");
    // every piece's progress is the operation's, not a file's
    let labels: Vec<Value> = renders(&out["steps"])
        .iter()
        .map(|r| r["label"].clone())
        .collect();
    assert_eq!(labels, vec![json!("Reverse"); 3]);
}

/// **The spectrogram's settings panel stands beside the take**, its widgets
/// numbered with the dialogs': the View menu's entry shows it and redraws
/// the window, a report from one of its widgets tells the take's pictures
/// their props, and a script's `set_spectrogram` changes the settings and
/// tells the panel what it shows. A value none takes changes nothing.
#[test]
fn the_spectrogram_settings_panel_sets_the_pictures_props() {
    let (mut editor, ids) = with_dialogs(json!({"verb": "sync"}));
    assert!(
        ids.contains_key("settings:window"),
        "numbered with the dialogs"
    );
    let window = call(
        &mut editor,
        json!({"verb": "window", "widget": 12, "dialogs": ids}),
    );
    assert!(
        !window.to_string().contains("Window size"),
        "hidden at first"
    );
    assert!(
        window.to_string().contains("\"window_size\":1024"),
        "the picture carries the settings"
    );
    let shown = event(
        &mut editor,
        json!([900, 1, 0, "toggle_panel:spectrogram_settings"]),
    );
    assert_eq!(shown["restructure"], true, "the window is drawn again");
    let window = call(
        &mut editor,
        json!({"verb": "window", "widget": 12, "dialogs": ids}),
    );
    let text = window.to_string();
    assert!(text.contains("Window size") && text.contains("Normalize bands"));
    // a choice reports its index: 2048 frames
    let chosen = event(&mut editor, json!([ids["settings:window"], 2, 0, 3]));
    let corrections = &chosen["answer"]["corrections"];
    assert_eq!(corrections[0]["widget"], 12);
    assert_eq!(corrections[0]["props"]["window_size"], 2048);
    assert_eq!(corrections[0]["props"]["hop"], 512);
    // the overlap reports the index of the one chosen
    event(&mut editor, json!([ids["settings:overlap"], 3, 0, 3]));
    assert_eq!(
        call(&mut editor, json!({"verb": "spectrogram"}))["spectrogram"]["overlap"],
        0.875
    );
    let set = call(
        &mut editor,
        json!({"verb": "set_spectrogram", "version": 0, "scale": "note", "tuning": 432.0}),
    );
    let corrections = set["answer"]["corrections"].to_string();
    assert!(
        corrections.contains("\"freq_scale\":\"note\""),
        "{corrections}"
    );
    assert!(
        corrections.contains(&format!("\"widget\":{}", ids["settings:tuning"])),
        "the panel shows it: {corrections}"
    );
    let refused = call(
        &mut editor,
        json!({"verb": "set_spectrogram", "version": 0, "window": 3000}),
    );
    assert!(refused["answer"]["reason"].is_string());
    let settings = &call(&mut editor, json!({"verb": "spectrogram"}))["spectrogram"];
    assert_eq!(
        (&settings["window"], &settings["scale"], &settings["tuning"]),
        (&json!(2048), &json!("note"), &json!(432.0))
    );
    // the menu's entry reads checked while it is up
    let actions = editor.actions(0, Default::default(), false, false, false, false);
    assert_eq!(
        actions["toggle_panel:spectrogram_settings"].checked,
        Some(true)
    );
}

/// **What waits for a save goes only over what it wrote**: work newer than the
/// write keeps the window, and a save refused lets nothing go. The form goes
/// down when it is answered.
#[test]
fn what_waits_for_a_save_stays_over_work_it_does_not_hold() {
    use crate::closing::Leaving;
    let (mut editor, _) = with_dialogs(json!({"verb": "sync", "asks": true}));
    event(&mut editor, json!([12, 1, 0, "cut", 10.0, 20.0]));
    assert!(editor.file.dirty);
    let mut out = Outcome::default();
    crate::turn::Converse::ask_before(&mut editor, Leaving::Window, &mut out);
    let mut landed = Outcome::default();
    let (reason, _) = editor.after_save(&mut landed);
    assert!(reason.is_some_and(|why| why.contains("stays open")));
    assert!(!landed.close);
    assert!(editor.window_state.leaving.is_none());

    crate::turn::Converse::ask_before(&mut editor, Leaving::Window, &mut out);
    let down = editor.save_form_answered();
    assert_eq!(down.len(), 1, "the form goes down");
    assert!(editor.window_state.dialogs.up().is_none());
    assert!(editor.save_form_answered().is_empty());
    assert!(
        editor.window_state.leaving.is_some(),
        "what it was up for waits for the write"
    );
    editor.save_refused();
    assert!(editor.window_state.leaving.is_none());
}

/// **The window carries `ask_close` only where it asks**, and has a form to
/// ask in.
#[test]
fn only_a_window_with_no_client_holds_its_close_mark() {
    let (mut client, ids) = with_dialogs(json!({"verb": "sync"}));
    let held = call(
        &mut client,
        json!({"verb": "window", "widget": 12, "dialogs": ids}),
    );
    assert_eq!(held["ask_close"], false);
    let (mut alone, ids) = with_dialogs(json!({"verb": "sync", "asks": true}));
    let held = call(
        &mut alone,
        json!({"verb": "window", "widget": 12, "dialogs": ids}),
    );
    assert_eq!(held["ask_close"], true);
    let mut bare = opened(1);
    call(&mut bare, json!({"verb": "sync", "asks": true}));
    assert_eq!(
        call(&mut bare, json!({"verb": "window", "widget": 12}))["ask_close"],
        false
    );
}

/// **A file is saved in its bit depth**: the one it was made in, or opened
/// in, whatever the take is processed in, until a Save as chooses another
/// -- and New opens on the window's file's depth.
#[test]
fn a_file_is_saved_in_the_bit_depth_it_was_made_or_opened_in() {
    // opened in 24 bits, it is saved in 24 bits
    let opened24 = new_json(
        &json!({"path": "/in/take24.wav", "workspace": "/work", "frames": 100,
                "channels": 1, "rate": 48000, "codec": "wav", "sample_format": "int24"})
        .to_string(),
    )
    .unwrap();
    assert_eq!(opened24.file.save_format(), "int24");
    // made in 16 bits, the same
    let made16 = new_json(
        &json!({"workspace": "/work", "frames": 0, "channels": 2, "rate": 48000,
                "untitled": true, "sample_format": "int16"})
        .to_string(),
    )
    .unwrap();
    assert_eq!(made16.file.save_format(), "int16");
    assert_eq!(made16.file.file()["format"], "int16");
    // opened in 8 bits, it stays 8 bits: integers are kept integers
    let opened8 = new_json(
        &json!({"path": "/in/take8.wav", "workspace": "/work", "frames": 100,
                "channels": 1, "rate": 48000, "codec": "wav", "sample_format": "int8"})
        .to_string(),
    )
    .unwrap();
    assert_eq!(opened8.file.save_format(), "int8");
    // a 20-bit FLAC goes to the narrowest depth that holds it, and a lossy
    // file, which states none, to float
    let flac20 = new_json(
        &json!({"path": "/in/take.flac", "workspace": "/work", "frames": 100,
                "channels": 1, "rate": 48000, "codec": "flac", "sample_format": "int20"})
        .to_string(),
    )
    .unwrap();
    assert_eq!(flac20.file.save_format(), "int24");
    let mp3 = new_json(
        &json!({"path": "/in/take.mp3", "workspace": "/work", "frames": 100,
                "channels": 1, "rate": 48000, "codec": "mp3"})
        .to_string(),
    )
    .unwrap();
    assert_eq!(mp3.file.save_format(), "float");

    // New opens on the window's file's depth, and the depth a Save as asks
    // after its path on it too, where another is chosen
    let (mut editor, ids) = with_dialogs(json!({"verb": "sync"}));
    editor.file.sample_format = Some("int24".into());
    let shown = event(&mut editor, json!([900, 1, 0, "new_file"]));
    assert_eq!(
        corrections_of(&shown, ids["new:format"]),
        json!({"index": 3})
    );
    event(&mut editor, json!([ids["new:cancel"], 2, 0, "click"]));
    event(&mut editor, json!([900, 3, 0, "save_as"]));
    let shown = event(
        &mut editor,
        json!([ids["file"], 4, 0, "chosen", "WAV", "/takes/sixteen.wav"]),
    );
    assert_eq!(
        corrections_of(&shown, ids["depth:format"]),
        json!({"index": 3})
    );
    event(&mut editor, json!([ids["depth:format"], 5, 0, "4"]));
    event(&mut editor, json!([ids["depth:ok"], 6, 0, "click"]));
    assert_eq!(editor.file.save_format(), "int16");
    assert_eq!(editor.target(), "/takes/sixteen.wav");
}

/// **A file of Open Recent is the client's to open**, as the Open form's
/// are: the pick the host reports names it in the outcome, and the File
/// menu asks the host for the audio files used recently.
#[test]
fn a_file_of_open_recent_names_a_path_for_the_client() {
    let (mut editor, _) = with_dialogs(json!({"verb": "sync"}));
    let opened = event(
        &mut editor,
        json!([900, 2, 0, "menu", "open_recent", "/takes/d.wav"]),
    );
    assert_eq!(opened["openFile"], json!({"paths": ["/takes/d.wav"]}));
    let menu = crate::chrome::menu(crate::chrome::App::Audio, true, true);
    let file = menu[0]["menu"].as_array().unwrap();
    let recent = file.iter().find(|e| e.get("recent").is_some()).unwrap();
    assert_eq!(recent["label"], "Open Recent");
    assert!(
        recent["recent"]
            .as_array()
            .unwrap()
            .contains(&json!("flac"))
    );
}

/// **The status bar says the file shown**: its rate, its bit depth and its
/// format, each a section the reader may hide by its key -- read from what
/// the editor holds, so a file not made yet says what it will be.
#[test]
fn the_status_bar_says_the_file_shown() {
    let editor = new_json(
        &json!({"path": "/in/take24.wav", "workspace": "/work", "frames": 100,
                "channels": 1, "rate": 48000, "codec": "wav", "sample_format": "int24"})
        .to_string(),
    )
    .unwrap();
    let said = |e: &AudioEditor| -> Vec<(String, String)> {
        e.status_items()
            .as_array()
            .unwrap()
            .iter()
            .map(|s| {
                (
                    s["key"].as_str().unwrap().into(),
                    s["text"].as_str().unwrap().into(),
                )
            })
            .collect()
    };
    let pairs = |v: &[(&str, &str)]| -> Vec<(String, String)> {
        v.iter()
            .map(|(k, t)| (k.to_string(), t.to_string()))
            .collect()
    };
    assert_eq!(
        said(&editor),
        pairs(&[
            ("sample_rate", "48 kHz"),
            ("bit_depth", "24-bit"),
            ("file_format", "WAV")
        ])
    );
    // a file with no codec said is named by its extension; a depth it has
    // not said is left out
    let editor = opened(1);
    assert_eq!(
        said(&editor),
        pairs(&[("sample_rate", "44.1 kHz"), ("file_format", "WAV")])
    );
}

/// **The take's markers are on its ruler, and follow its time**: one put
/// down on the ruler is an edit of the take, a name typed its own, a cut
/// takes the ones inside it and pulls the rest in, a script reads and sets
/// them, and a save writes them into the file as its cue points.
#[test]
fn the_take_s_markers_are_on_its_ruler_and_follow_its_time() {
    let mut editor = new_json(
        &json!({"path":"/in/take3.wav","workspace":"/work", "frames": 100, "channels": 1, "rate": 100})
            .to_string(),
    )
    .unwrap();
    call(
        &mut editor,
        json!({"verb": "window", "widget": 12, "ruler": 13}),
    );
    call(&mut editor, json!({"verb": "sync", "window": 900}));
    let out = event(&mut editor, json!([13, 1, 0, "markers", 30.0, "1", ""]));
    assert_eq!(out["record"]["label"], "place a marker");
    let told = out["answer"].to_string();
    assert!(
        told.contains("\"widget\":13") && told.contains("\"markers\""),
        "{told}"
    );
    event(
        &mut editor,
        json!([13, 2, 1, "markers", 30.0, "hit", "", 80.0, "2", ""]),
    );
    let said =
        |editor: &mut AudioEditor| call(editor, json!({"verb": "markers"}))["markers"].clone();
    // each read as its time, its text and its colour, none here
    assert_eq!(
        said(&mut editor),
        json!([[0.3, "hit", null], [0.8, "2", null]])
    );
    // a cut before both pulls them in; one over a marker takes it
    event(&mut editor, json!([12, 3, 2, "cut", 10.0, 10.0]));
    assert_eq!(
        editor.cue_points(editor.file.rate),
        [(20, "hit".into()), (70, "2".into())]
    );
    event(&mut editor, json!([12, 4, 3, "cut", 15.0, 10.0]));
    assert_eq!(editor.cue_points(editor.file.rate), [(60, "2".into())]);
    // a save writes them into what it wrote, before it takes the file's place
    let saved = save(&mut editor, json!({}));
    let steps = saved["steps"].as_array().unwrap();
    let marked = steps.iter().position(|s| s.get("mark").is_some()).unwrap();
    assert_eq!(steps[marked]["mark"]["points"], json!([[60, "2"]]));
    assert_eq!(
        steps[marked]["mark"]["path"],
        steps[marked + 1]["replace"]["from"],
        "the render, before it is put in place"
    );
    // a script sets them whole, in any order, one edit, a colour or none
    let set = call(
        &mut editor,
        json!({"verb": "setmarkers", "markers": [[0.5, "b", "#ff0000"], [0.1, null]]}),
    );
    assert!(set.get("error").is_none(), "{set}");
    assert_eq!(
        said(&mut editor),
        json!([[0.1, null, null], [0.5, "b", "#ff0000"]])
    );
}

/// **A history step tells the strip the markers it leaves**: the widget that
/// shows them answers its props with the ones the take holds now, the
/// window's ruler or, where it has none, the take's view; no other does.
#[test]
fn a_step_tells_the_strip_the_markers_it_leaves() {
    for (window, strip) in [
        (json!({"verb": "window", "widget": 12, "ruler": 13}), 13),
        (json!({"verb": "window", "widget": 12}), 12),
    ] {
        let mut editor = opened(1);
        call(&mut editor, window);
        let shown = |editor: &mut AudioEditor, widget: i32| {
            call(editor, json!({"verb": "props", "widget": widget}))["markers"].clone()
        };
        let out = event(&mut editor, json!([strip, 1, 0, "markers", 30.0, "1", ""]));
        let leg = &out["record"]["legs"][0];
        assert_eq!(shown(&mut editor, strip), json!([30.0, "1", ""]));
        assert!(editor.apply(&leg["backward"]));
        assert_eq!(shown(&mut editor, strip), json!([]), "undone");
        assert!(editor.apply(&leg["forward"]["edit"]));
        assert_eq!(shown(&mut editor, strip), json!([30.0, "1", ""]), "redone");
        if strip == 13 {
            assert_eq!(shown(&mut editor, 12), Value::Null);
        }
    }
}

/// **A file's cue points open as the take's markers.**
#[test]
fn a_file_s_cue_points_open_as_the_take_s_markers() {
    let dir = std::env::temp_dir().join(format!("clausters-marked-take-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("marked.wav");
    let at = path.to_str().unwrap();
    let mut writer = clausters_core::formats::pcm::Writer::create(at, 1, 100.0, "int16").unwrap();
    writer.write(&[0.0; 100]).unwrap();
    writer.finalize().unwrap();
    clausters_core::formats::pcm::write_cue_points(at, &[(25, "intro".into())]).unwrap();
    let editor = new_json(
        &json!({"path": at, "workspace": dir.join("work"), "frames": 100, "channels": 1, "rate": 100})
            .to_string(),
    )
    .unwrap();
    assert_eq!(
        editor.markers_said(),
        [clausters_document::marker::Said(
            0.25,
            Some("intro".into()),
            None
        )]
    );
    assert!(
        editor
            .file
            .disk
            .as_ref()
            .unwrap()
            .at_stake(at, None)
            .is_none(),
        "nothing a save would lose"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// **The three verbs over the audio editor's panels**, by name, from the
/// window and from a script: shown, hidden, switched, the menu's entry
/// checked by it, and a name it has not refused with the window as it was.
#[test]
fn the_panel_verbs_show_hide_and_switch_each_panel_by_name() {
    use crate::panels::Panels;
    let mut editor = opened(1);
    for name in ["files", "spectrogram_settings", "processes", "markers"] {
        let shown = |e: &AudioEditor| crate::panels::shown(e, name).unwrap();
        let before = shown(&editor);
        let out = event(
            &mut editor,
            json!([900, 1, 0, format!("toggle_panel:{name}")]),
        );
        assert_eq!(out["restructure"], true, "{name}");
        assert_eq!(shown(&editor), !before, "{name}");
        let actions = editor.actions(0, Default::default(), false, false, false, false);
        assert_eq!(
            actions[format!("toggle_panel:{name}").as_str()].checked,
            Some(!before),
            "{name}"
        );
        let out = call(&mut editor, json!({"verb": format!("show_panel:{name}")}));
        assert!(out.get("error").is_none(), "{name}: {out}");
        assert!(shown(&editor), "{name}");
        call(&mut editor, json!({"verb": format!("hide_panel:{name}")}));
        assert!(!shown(&editor), "{name}");
    }
    assert_eq!(
        editor.panels().iter().map(|p| p.0).collect::<Vec<_>>(),
        [
            "files",
            "spectrogram_settings",
            "spectral_edit",
            "processes",
            "gain_envelope",
            "markers",
            "history"
        ]
    );
    let refused = event(&mut editor, json!([900, 2, 0, "show_panel:mixer"]));
    assert_eq!(
        refused["answer"]["reason"],
        "this window has no panel named mixer"
    );
    assert!(refused.get("restructure").is_none_or(|r| r == false));
}

/// **The channels an edit acts on are one state**: a script's verb, a menu
/// entry and a press on a channel's ruler change it, each answers with the
/// pictures' `edited` prop, and the whole take named is none chosen.
#[test]
fn the_channels_an_edit_acts_on_are_one_state() {
    let mut editor = opened(3);
    let edited = |out: &Value| out["answer"]["corrections"][0]["props"]["edited"].clone();
    let read =
        |e: &mut AudioEditor| call(e, json!({"verb": "edited_channels"}))["channels"].clone();
    assert_eq!(read(&mut editor), json!([0, 1, 2]));
    let set = json!({"verb": "edit_channels", "version": 0, "channels": [2, 0]});
    let out = call(&mut editor, set);
    assert_eq!(edited(&out), json!([0, 2]));
    // a menu entry chooses its channel alone, and again gives them all back
    let one = event(&mut editor, json!([900, 1, 0, "edit_channel:1"]));
    assert_eq!(edited(&one), json!([1]));
    let window = call(&mut editor, json!({"verb": "window", "widget": 12}));
    assert!(window.to_string().contains("\"edited\":[1]"));
    assert!(window.to_string().contains("edit_channel:2"));
    let press = event(&mut editor, json!([12, 2, 0, "edit_channel", 2, true]));
    assert_eq!(edited(&press), json!([1, 2]), "beside the one chosen");
    event(&mut editor, json!([12, 3, 0, "edit_channel", 2, true]));
    let last = event(&mut editor, json!([12, 4, 0, "edit_channel", 1, true]));
    assert_eq!(edited(&last), json!([1]), "an edit acts on something");
    let all = event(&mut editor, json!([12, 5, 0, "edit_channel", 1, false]));
    assert_eq!(edited(&all), json!([]));
    event(&mut editor, json!([12, 6, 0, "edit_channel", 0, false]));
    event(&mut editor, json!([900, 7, 0, "edit_all_channels"]));
    assert_eq!(read(&mut editor), json!([0, 1, 2]));
    let wrong = json!({"verb": "edit_channels", "version": 0, "channels": [3]});
    let out = call(&mut editor, wrong);
    assert!(
        out["answer"]["reason"]
            .as_str()
            .unwrap()
            .contains("channel 3")
    );
}

/// **An edit of a channel chosen leaves the others and the take's length**:
/// a cut silences the span in it and reads nothing, and a paste, a mix and a
/// reverse go over it alone, through one render of the span more.
#[test]
fn an_edit_of_a_chosen_channel_goes_over_it_alone() {
    let mut e = opened(2);
    let length = e.length();
    let widths = |e: &AudioEditor| {
        let clip = e.list();
        clip.iter().map(|p| p.channels.clone()).collect::<Vec<_>>()
    };
    e.edit_channels(&json!([1]));
    let mut out = Outcome::default();
    e.copy_span(&[json!(10), json!(20)], &mut out).unwrap();
    let clip = out.clipboard.unwrap();
    assert!(
        clip.contains("\"channels\":1,"),
        "as wide as it copies: {clip}"
    );
    let (_, cut, steps) = e.cut("cut", &[json!(10), json!(20)]).unwrap().unwrap();
    assert_eq!(cut.frames(), length);
    assert!(steps.is_empty(), "silence is the part's map");
    assert_eq!(cut.to_vec()[1].channels, Some(vec![0, -1]));
    let at = |start: u64| [json!(start), json!(0), json!(clip.clone())];
    let mut landing = None;
    let (_, pasted, steps) = e.paste(&at(40), &mut landing).unwrap().unwrap();
    assert_eq!((pasted.frames(), landing), (length, Some(60)));
    assert_eq!(steps.len(), 1, "one render of the span");
    // one that runs past the end makes the take longer
    let (_, longer, _) = e.paste(&at(length - 5), &mut landing).unwrap().unwrap();
    assert_eq!(longer.frames(), length + 15);
    let (_, mixed, steps) = e.mix(&at(40), &mut landing).unwrap().unwrap();
    assert_eq!((mixed.frames(), steps.len()), (length, 2));
    let (_, turned, _) = e.reverse(&[json!(0), json!(30)]).unwrap().unwrap();
    assert_eq!(turned.frames(), length);
    assert_eq!(widths(&e), vec![None], "nothing landed yet");
}

/// **A paste over a channel chosen moves no marker and leaves the cursor at
/// the block's end**, and its redo puts it back there.
#[test]
fn a_paste_over_a_channel_leaves_time_where_it_was() {
    let mut e = opened(2);
    let marked = json!({"verb": "setmarkers", "markers": [[0.001, "here"]]});
    call(&mut e, marked);
    let before = e.file.contents.markers.clone();
    e.edit_channels(&json!([0]));
    let mut out = Outcome::default();
    e.copy_span(&[json!(0), json!(20)], &mut out).unwrap();
    let clip = out.clipboard.unwrap();
    let pasted = event(&mut e, json!([12, 1, 0, "paste", 30, 0, clip]));
    assert_eq!(pasted["changed"], true, "{pasted}");
    assert_eq!(e.file.contents.markers, before);
    assert_eq!(e.file.presentation.cursor, 50);
    let half = &pasted["record"]["legs"][0]["forward"]["edit"];
    assert!(half["moved"].is_null(), "it moves no time: {half}");
}

/// An editor of a take of two seconds with both its views up, the spectrogram
/// in widget 13.
fn over_both(channels: u32) -> AudioEditor {
    let mut editor = new_json(
        &json!({"path":"/in/take3.wav","workspace":"/work", "frames": 96_000,
            "channels": channels, "rate": 48_000})
        .to_string(),
    )
    .unwrap();
    call(
        &mut editor,
        json!({"verb": "window", "widget": 12, "lane": 13}),
    );
    call(&mut editor, json!({"verb": "sync", "window": 900}));
    call(&mut editor, json!({"verb": "view_both"}));
    editor
}

/// Whether a render of `steps` sends `word`: a score is its bytes in hex.
fn sends(steps: &Value, word: &str) -> bool {
    let hex: String = word.bytes().map(|b| format!("{b:02x}")).collect();
    renders(steps)
        .iter()
        .any(|r| r["score"].as_str().is_some_and(|s| s.contains(&hex)))
}

/// The props an outcome corrects `widget` with, together.
fn told(out: &Value, widget: i64) -> serde_json::Map<String, Value> {
    let corrections = out["answer"]["corrections"].as_array();
    let mut props = serde_json::Map::new();
    let of_it = |c: &&Value| c["widget"] == widget;
    for told in corrections.into_iter().flatten().filter(of_it) {
        props.extend(told["props"].as_object().unwrap().clone());
    }
    props
}

/// **How the take is listened to is the window's**: a control, the figure
/// beside it and a script say one thing, whatever file is in focus, and what
/// plays is handed over at the speed they say.
#[test]
fn how_a_take_is_listened_to_is_the_windows() {
    use crate::audio::listening::Control;
    let mut editor = over_both(1);
    let window = editor.window(12, None).to_string();
    let (gain, speed) = (
        i64::from(editor.listening_id(Control::Gain).unwrap()),
        i64::from(editor.listening_id(Control::Speed).unwrap()),
    );
    for id in [gain, speed] {
        assert!(window.contains(&format!("\"param\":{id}")), "{window}");
        assert!(editor.owns(id, "value"));
    }
    let revision = |editor: &mut AudioEditor| editor.held_takes(48_000.0, |_, _| true)[0].revision;
    let as_it_is = revision(&mut editor);

    // a hand's turn: the speed is the one it lets go at, none of those it
    // passes, and the control that says it is not told its own value back
    event(&mut editor, json!([speed, 1, 0, "begin"]));
    for (seq, passed) in [(2, 1.4), (3, 2.0)] {
        let out = event(&mut editor, json!([speed, seq, 0, "value", passed]));
        assert_eq!(editor.listening().speed, 1.0, "{out}");
        assert!(told(&out, speed).is_empty(), "{out}");
    }
    let out = event(&mut editor, json!([speed, 4, 0, "end"]));
    assert_eq!(editor.listening().speed, 2.0, "{out}");
    assert!(told(&out, speed).is_empty(), "{out}");
    // the gain follows the hand
    event(&mut editor, json!([gain, 5, 0, "begin"]));
    event(&mut editor, json!([gain, 6, 0, "value", 0.25]));
    assert_eq!(editor.listening().gain, 0.25);
    event(&mut editor, json!([gain, 7, 0, "end"]));
    assert_ne!(revision(&mut editor), as_it_is);
    assert_eq!(editor.held_takes(48_000.0, |_, _| true)[0].speed, 2.0);

    // a script's: the controls follow
    let out = call(
        &mut editor,
        json!({"verb": "set_listening", "gain": 0.5, "speed": 1}),
    );
    assert_eq!(told(&out, gain)["value"], 0.5, "{out}");
    assert_eq!(told(&out, speed)["value"], 1.0);
    assert_eq!(revision(&mut editor), as_it_is, "and the take is as it was");
    let refused = call(&mut editor, json!({"verb": "set_listening", "speed": 40}));
    assert!(refused["answer"]["reason"].is_string(), "{refused}");
    let said = call(&mut editor, json!({"verb": "listening"}));
    assert_eq!(said["listening"], json!({"gain": 0.5, "speed": 1.0}));
    // no edit of the take
    let states = editor.actions(0, Default::default(), false, false, false, false);
    assert!(!states["undo"].enabled);
}

/// **One button goes round the three views, showing the one it is on**, and
/// two verbs step the brush.
#[test]
fn the_view_button_shows_the_view_it_is_on() {
    let mut editor = over_both(1);
    let icon = |editor: &mut AudioEditor| {
        let states = editor.actions(0, Default::default(), false, false, false, false);
        states["next_view"].icon.clone().unwrap()
    };
    let mut seen = Vec::new();
    for (i, view) in [Views::Stacked, Views::Waveform, Views::Spectrogram]
        .into_iter()
        .enumerate()
    {
        assert_eq!(editor.file.presentation.views, view);
        seen.push(icon(&mut editor));
        event(&mut editor, json!([900, i, 0, "next_view"]));
    }
    assert_eq!(editor.file.presentation.views, Views::Stacked);
    seen.sort();
    seen.dedup();
    assert_eq!(seen.len(), 3, "{seen:?}");

    let was = editor.spectral().brush;
    let out = event(&mut editor, json!([900, 5, 0, "brush_larger"]));
    assert!(editor.spectral().brush > was);
    assert_eq!(told(&out, 13)["brush"], editor.spectral().brush);
    // its own menu names a width, and checks the one it has
    let window = editor.window(12, None).to_string();
    assert!(window.contains("\"brush_size:48\""));
    let out = event(&mut editor, json!([900, 6, 0, "brush_size:48"]));
    assert_eq!(told(&out, 13)["brush"], 48.0, "{out}");
    let sizes = editor.brush_actions(0).into_iter();
    let on: Vec<String> = sizes
        .filter(|(_, state)| state.checked == Some(true))
        .map(|(name, _)| name)
        .collect();
    assert_eq!(on, ["brush_size:48"]);
}

/// **A tool is a drag of the spectrogram's alone**: the waveform sweeps time
/// whichever is in hand, and one taken with no spectrogram up shows it.
#[test]
fn a_tool_is_the_spectrogram_s_drag_and_never_the_waveform_s() {
    let mut editor = over_both(1);
    let out = event(&mut editor, json!([900, 1, 0, "tool_lasso"]));
    assert_eq!(told(&out, 13)["gestures"]["drag"], "lasso");
    assert_eq!(told(&out, 12)["gestures"]["drag"], "select");
    call(&mut editor, json!({"verb": "view_wave"}));
    let out = call(&mut editor, json!({"verb": "set_spectral", "tool": "box"}));
    assert_eq!(editor.file.presentation.views, Views::Stacked);
    assert_eq!(out["restructure"], true, "{out}");
    let refused = call(
        &mut editor,
        json!({"verb": "set_spectral", "tool": "hammer"}),
    );
    assert!(refused["answer"]["reason"].is_string(), "{refused}");
    assert_eq!(editor.spectral().tool, "box");
}

/// **A region is the selection's second axis**: an edit of it renders the
/// stretch with its context, changes nothing past a window from it, and a cut
/// over it takes no time out; a selection made since is another's.
#[test]
fn an_edit_of_a_region_is_a_render_around_it() {
    let mut editor = over_both(1);
    event(
        &mut editor,
        json!([13, 1, 0, "selection", 48_000, 4_800, 1_000.0, 2_000.0, true]),
    );
    let said = call(&mut editor, json!({"verb": "region"}));
    assert_eq!(said["region"]["low"], 1_000.0, "{said}");
    assert_eq!(said["region"]["start"], 1.0);

    let refused = event(&mut editor, json!([12, 2, 0, "reverse", 48_000, 4_800]));
    assert!(refused["answer"]["reason"].is_string(), "{refused}");

    let out = event(&mut editor, json!([900, 3, 0, "spectral_attenuate"]));
    assert_eq!(out["changed"], true, "{out}");
    let window = editor.window_state.settings.window as u64;
    assert!(sends(&out["steps"], "/buffer_spectral"));
    assert_eq!(
        renders(&out["steps"]).len(),
        2,
        "its context, then the edit"
    );
    let spans = spans(&mut editor);
    assert_eq!((spans[0].1, spans[0].2), (0, 48_000 - window));
    assert_eq!(spans[1].2 - spans[1].1, 4_800 + 2 * window);
    assert_eq!((spans[2].1, spans[2].2), (52_800 + window, 96_000));
    assert_eq!(editor.length(), 96_000);
    assert!(editor.region().is_some(), "it can be edited again");

    // Delete takes the region out of the sound, and no time with it
    event(&mut editor, json!([12, 4, 0, "delete", 48_000, 4_800]));
    assert_eq!(editor.length(), 96_000);
    // a stretch of time swept over the waveform has no band
    event(
        &mut editor,
        json!([12, 5, 0, "selection", 48_000, 4_800, true]),
    );
    assert!(editor.region().is_none());
    event(&mut editor, json!([12, 6, 0, "delete", 48_000, 4_800]));
    assert_eq!(editor.length(), 96_000 - 4_800);
}

/// **A brush edits what it passed over, and selects nothing**; a fill longer
/// than its window reaches is refused, saying how long one may be.
#[test]
fn a_brush_edits_where_it_passed() {
    let mut editor = over_both(2);
    call(
        &mut editor,
        json!({"verb": "set_spectral", "tool": "brush", "paint": "erase"}),
    );
    let mask = json!({"cols": 2, "rows": 1, "bits": [1]}).to_string();
    let out = event(
        &mut editor,
        json!([13, 1, 0, "paint", 10_000, 2_000, 500.0, 900.0, mask]),
    );
    assert_eq!(out["changed"], true, "{out}");
    assert!(sends(&out["steps"], "erase"));
    assert!(editor.file.presentation.selection.is_none());
    call(
        &mut editor,
        json!({"verb": "set_spectral", "paint": "fill"}),
    );
    let refused = event(
        &mut editor,
        json!([13, 2, 0, "paint", 0, 96_000 * 2, 500.0, 900.0]),
    );
    let long =
        clausters_core::dsp::spectral::FILL_COLUMNS * editor.window_state.settings.window / 4;
    match long >= 96_000 {
        true => assert_eq!(refused["changed"], true, "{refused}"),
        false => assert!(refused["answer"]["reason"].is_string(), "{refused}"),
    }
}

/// **A script selects a region as a hand does**, and reads it back.
#[test]
fn a_script_selects_a_region() {
    let mut editor = over_both(1);
    let out = call(
        &mut editor,
        json!({"verb": "select_region", "start": 0.5, "end": 1.0, "low": 300.0, "high": 600.0,
            "mask": [[true, false], [true, true]]}),
    );
    assert_eq!(told(&out, 13)["sel_min"], 300.0, "{out}");
    assert_eq!(told(&out, 13)["sel_start"], 24_000);
    assert_eq!(told(&out, 12)["sel_len"], 24_000);
    let said = call(&mut editor, json!({"verb": "region"}));
    assert_eq!(said["region"]["mask"], json!([[true, false], [true, true]]));
    let refused = call(
        &mut editor,
        json!({"verb": "select_region", "start": 1.0, "end": 1.0}),
    );
    assert!(refused["answer"]["reason"].is_string(), "{refused}");
    let none = call(&mut editor, json!({"verb": "region"}));
    assert!(none["region"].is_null());
}

/// The region of `editor`'s take from 1 s for a tenth, between 1 and 2 kHz.
fn swept(editor: &mut AudioEditor, seq: i64) {
    event(
        editor,
        json!([
            13,
            seq,
            0,
            "selection",
            48_000,
            4_800,
            1_000.0,
            2_000.0,
            true
        ]),
    );
}

/// What `tag` over `editor`'s window is prepared as.
fn asked(editor: &AudioEditor, args: Value) -> Option<operations::Command> {
    editor.command_for(&Event {
        addr: "/gui_event".into(),
        args: args.as_array().unwrap().clone(),
    })
}

/// **A region is rendered alone to be copied or measured, and with none
/// selected a copy is of the stretch of time**, which a measure takes whole
/// and which is heard as it is; with nothing selected both are refused.
#[test]
fn a_region_alone_is_what_a_copy_over_it_is_of() {
    use operations::Command;
    let mut editor = over_both(1);
    let copy = json!([12, 1, 0, "copy", 48_000, 4_800]);
    assert!(matches!(
        asked(&editor, copy.clone()),
        Some(Command::Edit(_))
    ));
    let measure = json!([900, 2, 0, "measure_region"]);
    assert!(asked(&editor, measure.clone()).is_none());
    for (verb, why) in [
        ("measure_region", region::NOTHING_TO_MEASURE),
        ("hear_region", region::NO_REGION),
    ] {
        let refused = event(&mut editor, json!([900, 3, 0, verb]));
        assert_eq!(refused["answer"]["reason"], why, "{verb}");
        let states = editor.actions(0, Default::default(), false, false, false, false);
        assert!(!states[verb].enabled, "{verb}");
    }
    editor.file.presentation.selection = Some((48_000, 52_800));
    assert!(matches!(
        asked(&editor, measure.clone()),
        Some(Command::Isolate(_))
    ));
    let states = editor.actions(0, Default::default(), false, false, false, false);
    assert!(states["measure_region"].enabled && !states["hear_region"].enabled);
    // every frequency of a stretch is the take: it is measured, not rendered
    let (steps, _) = editor.isolate(Use::Measure, 0).unwrap();
    assert_eq!(steps.len(), 1);
    assert!(!sends(&steps_json(&steps), "/buffer_spectral"));
    swept(&mut editor, 4);
    let isolates = |asked, used| matches!(asked, Some(Command::Isolate(u)) if u == used);
    assert!(isolates(asked(&editor, copy), Use::Copy));
    assert!(isolates(asked(&editor, measure), Use::Measure));
    let cut = json!([12, 5, 0, "copy_cut", 48_000, 4_800]);
    assert!(isolates(asked(&editor, cut), Use::Cut));

    let (steps, _) = editor.isolate(Use::Hear, 0).unwrap();
    assert!(sends(&steps_json(&steps), "isolate"));
    let paths = |steps: &[Step]| {
        let steps = steps_json(steps);
        let out = renders(&steps).into_iter().map(|r| r["path"].clone());
        out.collect::<Vec<_>>()
    };
    let (again, _) = editor.isolate(Use::Hear, 0).unwrap();
    assert_ne!(paths(&steps), paths(&again), "a file is written once");
}

/// **A region heard alone is rendered once for each region**, once the hand
/// lets go of it, and never while another is swept.
#[test]
fn a_region_heard_alone_is_followed_as_it_is_let_go() {
    let mut editor = over_both(1);
    swept(&mut editor, 1);
    assert!(!editor.follow_region(), "it is not heard");
    event(&mut editor, json!([900, 2, 0, "hear_region"]));
    assert!(editor.follow_region() && !editor.follow_region());
    let sweep =
        |to: i64, let_go: bool| json!([13, 3, 0, "selection", 0, to, 1_000.0, 2_000.0, let_go]);
    // what is heard stays while the next one is swept, though the press has
    // nothing selected yet
    let source = *editor.file.sources.keys().next().unwrap();
    editor.hear_alone_as(source);
    let press = json!([13, 3, 0, "selection", 0, 0]);
    event(&mut editor, press.clone());
    assert!(editor.heard_alone(&editor.file).is_some(), "swept");
    event(&mut editor, sweep(2_000, false));
    assert!(editor.heard_alone(&editor.file).is_some(), "swept");
    assert!(!editor.follow_region());
    // a click lets go of the region, and the take is heard
    event(&mut editor, press);
    event(&mut editor, json!([13, 3, 0, "locate", 0]));
    assert!(editor.heard_alone(&editor.file).is_none(), "a click");
    event(&mut editor, sweep(4_000, true));
    assert!(editor.follow_region());
    event(&mut editor, json!([900, 4, 0, "hear_region"]));
    swept(&mut editor, 5);
    assert!(!editor.follow_region());
}

/// **The gain curve follows the time that moves under it**: a cut brings the
/// points after it earlier and takes the ones in it, a paste takes them
/// later, and an undo puts them back. A flat one stays as long as the take.
#[test]
fn the_gain_curve_follows_a_cut_and_a_paste() {
    let mut editor = opened(1);
    editor.ensure_envelope();
    let rate = editor.file.rate;
    let points = |editor: &AudioEditor| {
        let quads = editor.envelope_quads(true);
        let of = quads.chunks(4).map(|q| (q[0].round(), q[1]));
        of.collect::<Vec<_>>()
    };
    let flat = points(&editor);
    event(&mut editor, json!([12, 1, 0, "cut", 10, 20]));
    assert_eq!(points(&editor), [(0.0, 1.0), (80.0, 1.0)], "from {flat:?}");

    let mut editor = opened(1);
    let end = 100.0 / rate;
    let at = 60.0 / rate;
    let mut out = Outcome::default();
    editor.set_envelope(
        &[
            0.0, 1.0, 1.0, 0.0, at, 0.5, 1.0, 0.0, at, 0.25, 1.0, 0.0, end, 0.25, 1.0, 0.0,
        ],
        &mut out,
    );
    let drawn = points(&editor);
    let cut = event(&mut editor, json!([12, 1, 1, "cut", 70, 10]));
    assert_eq!(points(&editor).last(), Some(&(90.0, 0.25)));
    assert!(editor.apply(&cut["record"]["legs"][0]["backward"]));
    assert_eq!(points(&editor), drawn);
    event(&mut editor, json!([12, 2, 1, "cut", 0, 20]));
    let earlier = points(&editor);
    assert!(
        earlier.contains(&(40.0, 0.5)) && earlier.contains(&(40.0, 0.25)),
        "{earlier:?}"
    );
    assert_eq!(earlier.last(), Some(&(80.0, 0.25)));
    editor.curve_spliced(10, 10, 30);
    assert!(
        points(&editor).contains(&(70.0, 0.5)),
        "{:?}",
        points(&editor)
    );
}

/// **A region carried through a file of its own is mixed back where it was**:
/// a copy of what was pasted leads as the one pasted did, wherever in the
/// file it stands by then, and a copy of another stretch does not.
#[test]
fn a_copy_of_a_paste_that_leads_leads_as_much() {
    let mut editor = opened(1);
    let copied = |editor: &mut AudioEditor, start: u64, len: u64| {
        let mut out = Outcome::default();
        let values = [json!(start), json!(len)];
        editor.copy_span(&values, &mut out).unwrap();
        serde_json::from_str::<Clipboard>(&out.clipboard.unwrap()).unwrap()
    };
    let copy = copied(&mut editor, 0, 20);
    assert_eq!(copy.lead(), 0);
    let copy = copy.leading(6).to_json();
    let pasted = event(&mut editor, json!([12, 1, 0, "paste", 100, 0, copy]));
    assert_eq!(copied(&mut editor, 100, 20).lead(), 6);
    assert_eq!(copied(&mut editor, 101, 19).lead(), 0);
    event(&mut editor, json!([12, 2, 1, "cut", 0, 30]));
    assert_eq!(copied(&mut editor, 70, 20).lead(), 6);
    event(&mut editor, json!([12, 3, 2, "cut", 72, 3]));
    assert_eq!(copied(&mut editor, 70, 17).lead(), 0, "its start is cut");
    assert!(editor.apply(&pasted["record"]["legs"][0]["forward"]["edit"]));
    assert_eq!(copied(&mut editor, 100, 20).lead(), 6, "the paste again");
}

/// **A mix puts what a copy leads up to at the position**, and what would
/// come before the take is left out.
#[test]
fn a_copy_that_leads_is_mixed_from_before_the_position() {
    let mut editor = opened(1);
    let mut out = Outcome::default();
    editor.copy_span(&[json!(0), json!(20)], &mut out).unwrap();
    let copy: Clipboard = serde_json::from_str(&out.clipboard.unwrap()).unwrap();
    let mixed = |editor: &mut AudioEditor, at: u64, lead: u64| {
        let copy = copy.clone().leading(lead).to_json();
        let (_, list, _) = editor
            .mix(&[json!(at), json!(0), json!(copy)], &mut None)
            .unwrap()
            .unwrap();
        let mut from = 0;
        for part in list.to_vec() {
            let range = part.source.range.unwrap();
            let to = from + range.end - range.start;
            if editor.file.sources[&part.source.source]
                .path
                .contains("mixed")
            {
                return (from, to);
            }
            from = to;
        }
        panic!("nothing was mixed");
    };
    assert_eq!(mixed(&mut editor, 40, 0), (40, 60));
    assert_eq!(mixed(&mut editor, 40, 5), (35, 55));
    assert_eq!(mixed(&mut editor, 3, 5), (0, 18));
}

/// **The channels' entries say what they are of**: chosen, folded, or shown
/// alone.
#[test]
fn a_channels_entries_are_checked_as_it_is() {
    let mut e = opened(3);
    let on = |e: &AudioEditor| -> Vec<String> {
        let states = e.channel_actions(0).into_iter();
        let on = states.filter(|(_, state)| state.checked == Some(true));
        on.map(|(name, _)| name).collect()
    };
    assert_eq!(on(&e), ["edit_all_channels"]);
    e.edit_channels(&json!([1]));
    e.fold_channel(Some(0));
    assert_eq!(on(&e), ["edit_channel:1", "fold_channel:0"]);
    e.fold_channel(Some(1));
    assert!(on(&e).contains(&"solo_channel:2".to_string()));
    assert!(opened(1).channel_actions(0).is_empty());
}

/// **A hand writes nothing on a channel left out of the edits**, and draws on
/// one chosen.
#[test]
fn a_stroke_over_a_channel_left_out_is_refused() {
    let mut e = opened(2);
    e.edit_channels(&json!([1]));
    let refused = event(&mut e, json!([12, 1, 0, "draw", 0, 40, [0.5], [0.0]]));
    let why = refused["answer"]["reason"].as_str().unwrap();
    assert!(why.starts_with("channel 1 is left out"), "{why}");
    let drawn = event(&mut e, json!([12, 2, 0, "draw", 1, 40, [0.5], [0.0]]));
    assert_eq!(drawn["changed"], true);
}

/// **A save in a depth of integers says what it cuts**, and one of floats,
/// which holds it, says nothing.
#[test]
fn a_save_says_what_passes_full_scale() {
    use clausters_core::analysis::peaks::MultiPyramid;
    let folder = std::env::temp_dir().join(format!("clausters-over-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("over.peaks");
    let mut e = opened(1);
    let mut samples = vec![0.5f32; 100];
    samples[50] = -2.0;
    MultiPyramid::build_interleaved(&samples, 1, 16)
        .write_cache(&path)
        .unwrap();
    for source in e.file.sources.values_mut() {
        source.peaks = path.to_string_lossy().into_owned();
    }
    let said = e.cut_by("int16").expect("6 dB over");
    assert!(said.contains("6.0 dB") && said.contains("16-bit"), "{said}");
    assert_eq!(e.cut_by("float"), None);
    std::fs::remove_file(&path).unwrap();
    std::fs::remove_dir(&folder).unwrap();
}

/// **The list of files marks the ones that hold unsaved work**, as the title
/// marks the window.
#[test]
fn the_list_marks_a_file_with_unsaved_work() {
    let mut e = opened(1);
    e.window_state.asks = true;
    let name = |e: &mut AudioEditor| {
        e.refresh_files();
        e.file_rows().0[0].name.clone()
    };
    assert_eq!(name(&mut e), "take3.wav");
    event(&mut e, json!([12, 1, 0, "cut", 10.0, 20.0]));
    assert_eq!(name(&mut e), "*take3.wav");
    // and a step of the history says it as the edit does
    e.window_state.files_widget = Some(77);
    let told = serde_json::to_value(e.resync_all(2)).unwrap();
    assert!(told.to_string().contains("*take3.wav"), "{told}");
    // which a window shown again asks by the verb every editor answers
    let asked = call(&mut e, json!({"verb": "resync"}));
    assert!(asked.to_string().contains("*take3.wav"), "{asked}");
}

/// **A compressed file is the document a window reads until it is saved as
/// another**: it is named after it, its Save As offers its name as the kind
/// written, and its length is the file's whatever was cut.
#[test]
fn a_decoded_file_is_named_and_measured_as_the_file_it_is() {
    let mut e = new_json(
        r#"{"path":"/in/take1.mp3","workspace":"/work","frames":48000,"rate":48000,
            "channels":2,"codec":"mp3"}"#,
    )
    .unwrap();
    e.window_state.widget = Some(12);
    assert_eq!(e.read_from(), Some("/in/take1.mp3"));
    assert_eq!(e.file_holding("/in/take1.mp3"), Some(e.focused_file()));
    let own = e.inspected().unwrap();
    assert_eq!((&*own.container, own.shape.frames), ("MP3", 48000));
    event(&mut e, json!([12, 1, 0, "cut", 10.0, 20.0]));
    assert!(e.length() < 48000, "the take is shorter");
    assert_eq!(
        e.inspected().unwrap().shape.frames,
        48000,
        "the file is not"
    );
}

/// **A Save as asks the rate, the depth and the dither after the path**, on
/// what the file is, writes what was chosen, and the saves after it repeat it;
/// the take stays at its own rate.
#[test]
fn a_save_as_asks_the_rate_the_depth_and_the_dither() {
    let (mut editor, ids) = with_dialogs(json!({"verb": "sync"}));
    event(&mut editor, json!([900, 9, 0, "save_as"]));
    let shown = event(
        &mut editor,
        json!([ids["file"], 1, 0, "chosen", "WAV", "/takes/cd.wav"]),
    );
    assert_eq!(corrections_of(&shown, ids["depth:rate"])["value"], "44100");
    assert_eq!(
        corrections_of(&shown, ids["depth:dither"])["enabled"],
        false
    );
    event(&mut editor, json!([ids["depth:rate"], 2, 0, "22050"]));
    let depth = event(&mut editor, json!([ids["depth:format"], 3, 0, 4]));
    assert_eq!(corrections_of(&depth, ids["depth:dither"])["enabled"], true);
    event(&mut editor, json!([ids["depth:dither"], 4, 0, 2]));
    event(&mut editor, json!([ids["depth:ok"], 5, 0, "click"]));
    let kept = editor.file.save_as();
    assert_eq!(kept.format.as_deref(), Some("int16"));
    assert_eq!(kept.sample_rate, Some(22_050.0));
    assert_eq!(kept.dither, Dither::Shaped);
    assert_eq!(editor.file.rate, 44_100.0);
    let written = editor.file.written(kept).unwrap();
    let (steps, _) = editor.save_steps(None, &written).unwrap();
    let written = &steps_json(&steps)[0]["render"];
    assert_eq!(written["to_rate"], 22_050.0);
    assert_eq!(written["dither"], "shaped");
}
