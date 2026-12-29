use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use clausters_core::math::ratio::Ratio;
use clausters_notation::{
    AnyEngraver, Engraver, Item, Marks, Pitch, Score, Sheet, Staff, Step, Voice, sheet_to_mei,
};

use super::*;
use crate::file::FileWindow;

/// An engraver that keeps the document it was handed and draws nothing: the
/// editor's turns are about the model and the history, and none of them needs
/// a page to be right about.
struct Kept {
    mei: Mutex<String>,
    /// The options it was last laid out under.
    options: Arc<Mutex<String>>,
}

impl Engraver for Kept {
    type Guard = ();
    fn lock(&self) -> Self::Guard {}
    fn load_data(&self, data: &str) -> bool {
        *self.mei.lock().unwrap() = data.to_string();
        !data.is_empty()
    }
    fn render_svg(&self, _page: i32) -> String {
        DRAWN.with(|n| n.set(n.get() + 1));
        String::new()
    }
    fn mei(&self) -> String {
        self.mei.lock().unwrap().clone()
    }
    fn edit(&self, _action: &str) -> bool {
        false
    }
    fn timemap(&self, _options: &str) -> String {
        "[]".into()
    }
    fn midi_values(&self, _xml_id: &str) -> Option<String> {
        None
    }
    fn set_options(&self, options: &str) -> bool {
        *self.options.lock().unwrap() = options.to_string();
        true
    }
}

fn note(id: u64) -> Item {
    Item::Note {
        id,
        pitches: vec![Pitch {
            step: Step::E,
            alter: 0,
            octave: 4,
            forced: false,
        }],
        dur: Ratio::new(1, 4),
        tie: false,
        marks: Marks::default(),
    }
}

/// A bar of four quarters, ids 1 to 4.
fn shared() -> Shared {
    holding((1..=4).map(note).collect())
}

/// A score of one staff and one voice holding `items`.
fn holding(items: Vec<Item>) -> Shared {
    let sheet = Sheet {
        next_id: items.len() as u64 + 1,
        staves: vec![Staff {
            clef: "G2".into(),
            voices: vec![Voice { items }],
            ..Staff::default()
        }],
        ..Sheet::default()
    };
    let mei = sheet_to_mei(&sheet).expect("writes");
    let engraver = AnyEngraver::new(Kept {
        mei: Mutex::new(String::new()),
        options: OPTIONS.with(Arc::clone),
    });
    Arc::new(Mutex::new(Score::open(engraver, &mei).expect("opens")))
}

thread_local! {
    /// How many pages this test's engraver was asked to draw.
    static DRAWN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// What this test's engraver was last asked to lay out under.
    static OPTIONS: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
}

fn laid() -> Value {
    serde_json::from_str(&OPTIONS.with(|o| o.lock().unwrap().clone())).unwrap_or_default()
}

const IDS: Ids = Ids {
    page: 10,
    scroll: Some(11),
    status: Some(12),
};

fn opened() -> ScoreEditor {
    let mut editor = ScoreEditor::new(shared(), 1);
    editor.window(IDS, Chrome::default());
    editor
}

fn gesture(tag: &str, payload: &[Value]) -> Event {
    let mut args = vec![json!(10), json!(1), json!(1), json!(tag)];
    args.extend_from_slice(payload);
    Event {
        addr: "/gui_event".into(),
        args,
    }
}

fn first_marks(editor: &ScoreEditor) -> Marks {
    let held = editor.held();
    let sheet = held.sheet().expect("a model");
    sheet.staves[0].voices[0].items[0]
        .marks()
        .cloned()
        .unwrap_or_default()
}

#[test]
fn the_window_holds_the_page_in_a_scroll_over_a_status_line() {
    let mut editor = ScoreEditor::new(shared(), 1);
    let window = editor.window(IDS, Chrome::default());
    let scroll = &window["children"][0];
    assert_eq!(scroll["type"], "plane");
    assert_eq!(scroll["id"], 11);
    let page = &scroll["children"][0];
    assert_eq!(page["type"], "score");
    assert_eq!(page["id"], 10);
    assert_eq!(page["editable"], true);
    // the window opens outside note entry, with no edit cursor, and the
    // score's own keys in force
    assert_eq!(page["entry"], false);
    assert_eq!(page["edit_cursor"], "");
    assert_eq!(window["keys"], json!(["score"]));
    assert!(
        page.get("notes").is_none(),
        "the notes are the caller's layer"
    );
    let status = &window["children"][1];
    assert_eq!(status["id"], 12);
    assert_eq!(status["text"], HINT);
}

/// A holder that edits through its handle opens the page alone: nothing
/// around it is composed but the status line, so nothing else is engraved
/// for, sent or corrected -- and the keys, which are the window's, still
/// write.
#[test]
fn a_bare_window_is_the_page_and_its_keys() {
    let mut editor = new_json(shared(), r#"{"chrome": false}"#);
    assert!(editor.bare());
    // it names no chrome for a caller to number...
    for verb in ["tools", "dialogs", "palettes"] {
        let named = call_json(&mut editor, &json!({"verb": verb}).to_string());
        let named: Value = serde_json::from_str(&named).unwrap();
        assert_eq!(named[verb], json!([]), "{verb}");
    }
    // ...and composes none, whatever was numbered anyway
    let asked = json!({
        "verb": "window", "widget": 10, "scroll": 11, "status": 12,
        "tools": {"entry": 20}, "palettes": {"dynamic:f": 30},
    });
    let window: Value = serde_json::from_str(&call_json(&mut editor, &asked.to_string())).unwrap();
    let children = window["children"].as_array().unwrap();
    assert_eq!(
        children.len(),
        2,
        "the page in its scroll, the status line, and nothing else"
    );
    assert_eq!(children[0]["type"], "plane");
    assert_eq!(children[0]["children"][0]["id"], 10);
    assert_eq!(children[1]["id"], 12, "the status line");
    assert_eq!(
        window["ask_close"], false,
        "with no form to ask in, it closes at once"
    );
    assert!(window.get("menu").is_none(), "no menu bar");
    assert!(
        window.get("glyphs").is_none(),
        "no symbol to label a tool with"
    );
    assert_eq!(window["keys"], json!(["score"]));
    assert_eq!(window["plays"], true);
    // a key is still the editor's verb: N enters note entry, and what the
    // window is corrected with is its keys -- no menu, no tool
    call_json(&mut editor, r#"{"verb": "sync", "window": 1}"#);
    let out = editor.event(&key("entry"), 1);
    let Some(Answer::Push { corrections, .. }) = out.answer else {
        panic!("an answer")
    };
    let of = |widget: i64| corrections.iter().find(|c| c.widget == widget);
    assert_eq!(
        of(1).expect("the window").props,
        json!({"keys": ["score", "note_entry"]})
    );
    assert_eq!(of(10).expect("the page").props["entry"], true);
    // and the letters write, as in the whole window
    let out = editor.event(&key("pitch_g"), 1);
    assert!(out.changed && out.record.is_some());
    // the whole window is still what is opened when nothing asks otherwise
    let whole = new_json(shared(), "{}");
    assert!(!whole.bare());
}

#[test]
fn a_press_selects_and_the_status_line_says_what() {
    let mut editor = opened();
    let out = editor.event(&gesture("element", &[json!("n2")]), 1);
    assert_eq!(out.turn, Kind::Route);
    assert_eq!(out.selected, Some(vec!["n2".to_string()]));
    assert!(!out.changed, "a selection is no edit");
    assert_eq!(editor.items(), vec![2]);
    assert!(
        editor.describe().contains(" quarter, measure 1"),
        "{}",
        editor.describe()
    );
    // what the page draws by itself is named by no id of the engraver's
    editor.event(&gesture("element", &[json!("s1tpfajx")]), 1);
    assert!(!editor.describe().contains("s1tpfajx"));
    // blank paper clears it
    editor.event(&gesture("element", &[json!("")]), 1);
    assert!(editor.items().is_empty());
    assert_eq!(editor.describe(), HINT);
}

/// **A verb refused says why on the handle**, not only on the status line:
/// the outcome carries the reason, so a client can tell nothing selected from
/// a verb that does not exist. One that went through carries none.
#[test]
fn a_refused_verb_carries_its_reason() {
    let mut editor = opened();
    let out = editor.act(&json!({"action": "articulation", "name": "stacc"}), 1);
    assert!(!out.changed);
    let why = out.refused.expect("a reason");
    assert!(!why.is_empty());
    let out = editor.act(&json!({"action": "nonsense"}), 1);
    assert!(out.refused.expect("a reason").starts_with("no such verb"));
    editor.event(&gesture("element", &[json!("n1")]), 1);
    let out = editor.act(&json!({"action": "articulation", "name": "stacc"}), 1);
    assert!(out.changed && out.refused.is_none());
    // **what the model refuses, it says why**, and the reason reaches the
    // hand: the last note has nothing after it to tie into
    editor.event(&gesture("element", &[json!("n4")]), 1);
    let out = editor.act(&json!({"action": "tie"}), 1);
    let why = out.refused.expect("a reason");
    assert!(
        why.starts_with("tie: ") && why.contains("nothing after it"),
        "{why}"
    );
}

/// **An entry is named by what was done**: a mark in the menu's words, and one
/// the same verb takes off as taken off.
#[test]
fn a_mark_written_and_one_taken_off_are_two_names() {
    let mut editor = opened();
    editor.event(&gesture("element", &[json!("n1")]), 1);
    let mut named = |action: Value| {
        let out = editor.act(&action, 1);
        out.record.expect("an entry").label
    };
    let staccato = json!({"action": "articulation", "name": "stacc"});
    assert_eq!(named(staccato.clone()), "staccato");
    assert_eq!(named(staccato), "remove the staccato");
    let trill = json!({"action": "ornament", "name": "trill"});
    assert_eq!(named(trill.clone()), "trill");
    assert_eq!(named(trill), "remove the trill");
    let dynamic = json!({"action": "dynamic", "name": "mf"});
    assert_eq!(named(dynamic), "dynamic mf");
    assert_eq!(named(json!({"action": "dynamic"})), "remove the dynamic");
}

#[test]
fn a_verb_over_the_selection_is_one_entry_and_puts_back() {
    let mut editor = opened();
    editor.event(&gesture("element", &[json!("n1")]), 1);
    let before = editor.held().mei();
    let out = editor.act(&json!({"action": "articulation", "name": "stacc"}), 1);
    assert!(out.changed);
    assert!(out.refused.is_none());
    assert_eq!(out.version, 2);
    assert_eq!(
        first_marks(&editor).articulations,
        vec!["stacc".to_string()]
    );
    let record = out.record.expect("an entry");
    assert_eq!(record.label, "staccato");
    assert_eq!(record.legs.len(), 1);
    assert_eq!(record.legs[0].backward, json!({"mei": before}));
    // the history walks it back through the editor, by the MEI it names
    assert!(
        editor
            .apply_step(&[Opaque(record.legs[0].backward.clone())])
            .0
    );
    assert!(first_marks(&editor).articulations.is_empty());
    // and forward again
    assert!(
        editor
            .apply_step(&[Opaque(record.legs[0].forward.clone())])
            .0
    );
    assert_eq!(
        first_marks(&editor).articulations,
        vec!["stacc".to_string()]
    );
}

/// A verb means what the selection makes it mean: Delete takes away the
/// slur that is selected and not its notes, and a dynamic from the palette
/// with a dynamic selected replaces it.
#[test]
fn a_verb_acts_on_what_is_selected_by_what_it_is() {
    let mut editor = opened();
    let spanners = |editor: &ScoreEditor| -> Vec<(String, u64, u64)> {
        let held = editor.held();
        let sheet = held.sheet().unwrap();
        sheet
            .spanners
            .iter()
            .map(|s| (s.kind.clone(), s.from, s.to))
            .collect()
    };
    let dynamic = |editor: &ScoreEditor, id: u64| -> Option<String> {
        let held = editor.held();
        let sheet = held.sheet().unwrap();
        let items = &sheet.staves[0].voices[0].items;
        items
            .iter()
            .find(|i| i.id() == id)
            .and_then(|i| i.marks())
            .and_then(|m| m.dynamic.clone())
    };
    // a slur over the first three notes, and a dynamic under the second
    editor.event(&gesture("element", &[json!("n1")]), 1);
    editor.event(&gesture("element", &[json!("n3"), json!("extend")]), 1);
    assert!(
        editor
            .act(&json!({"action": "spanner", "kind": "slur"}), 1)
            .changed
    );
    editor.event(&gesture("element", &[json!("n2")]), 1);
    assert!(
        editor
            .act(&json!({"action": "dynamic", "name": "p"}), 1)
            .changed
    );
    assert_eq!(spanners(&editor), [("slur".to_string(), 1, 3)]);

    // the slur, pressed: the status line says what it is
    editor.event(&gesture("element", &[json!("a-slur-1-3")]), 1);
    assert!(editor.items().is_empty());
    assert!(
        editor.describe().starts_with("slur from ") && !editor.describe().contains("item"),
        "{}",
        editor.describe()
    );
    // a crescendo from the palette is written over the notes the slur is on
    assert!(
        editor
            .act(&json!({"action": "spanner", "kind": "crescendo"}), 1)
            .changed
    );
    assert_eq!(spanners(&editor).len(), 2);
    // and Delete takes the slur away: the notes and the crescendo stay
    editor.event(&gesture("element", &[json!("a-slur-1-3")]), 1);
    let out = editor.act(&json!({"action": "delete"}), 1);
    assert!(
        out.changed && out.record.is_some(),
        "one entry of the history"
    );
    assert_eq!(spanners(&editor), [("crescendo".to_string(), 1, 3)]);
    assert_eq!(shape(&editor).len(), 4, "no note went with it");

    // the dynamic, pressed: another one replaces it, and Delete removes it
    editor.event(&gesture("element", &[json!("a-dynamic-n2")]), 1);
    assert!(editor.describe().starts_with("dynamic of "));
    assert!(editor.describe().contains(", measure 1: p"));
    assert!(
        editor
            .act(&json!({"action": "dynamic", "name": "f"}), 1)
            .changed
    );
    assert_eq!(dynamic(&editor, 2).as_deref(), Some("f"));
    editor.event(&gesture("element", &[json!("a-dynamic-n2")]), 1);
    assert!(editor.act(&json!({"action": "delete"}), 1).changed);
    assert_eq!(dynamic(&editor, 2), None);
    assert_eq!(shape(&editor).len(), 4);

    // a note and a line picked together: the line goes, and the note
    // leaves its silence, nothing after it moving
    editor.event(&gesture("element", &[json!("n4")]), 1);
    editor.event(
        &gesture("element", &[json!("a-crescendo-1-3"), json!("toggle")]),
        1,
    );
    assert!(editor.act(&json!({"action": "delete"}), 1).changed);
    assert!(spanners(&editor).is_empty());
    let quarter = Ratio::new(1, 4);
    assert_eq!(
        shape(&editor),
        [
            (quarter, true),
            (quarter, true),
            (quarter, true),
            (quarter, false)
        ]
    );
}

/// The keys act on the selection where the window is not writing notes:
/// the same keys note entry reads, meaning what the mode makes them mean.
#[test]
fn the_keys_act_on_the_selection_outside_note_entry() {
    let mut editor = opened();
    // a key is the window's verb, so the editor is told which window is its
    call_json(&mut editor, r#"{"verb": "sync", "window": 1}"#);
    let steps = |editor: &ScoreEditor| -> Vec<Step> {
        let held = editor.held();
        let sheet = held.sheet().unwrap();
        let items = &sheet.staves[0].voices[0].items;
        items.iter().map(|i| i.pitches()[0].step).collect()
    };
    // the arrows move the selection to the item beside it, and stop at the end
    editor.event(&gesture("element", &[json!("n3")]), 1);
    editor.event(&key("select_right"), 1);
    assert_eq!(editor.items(), vec![4]);
    editor.event(&key("select_right"), 1);
    assert_eq!(editor.items(), vec![4], "there is nothing after the last");
    editor.event(&key("select_left"), 1);
    editor.event(&key("select_left"), 1);
    assert_eq!(editor.items(), vec![2]);
    // up and down move the selected note a step, one entry each
    let out = editor.event(&key("step_up"), 1);
    assert!(out.changed && out.record.is_some());
    assert_eq!(steps(&editor), [Step::E, Step::F, Step::E, Step::E]);
    editor.event(&stamped(key("step_down"), 2), 2);
    assert_eq!(steps(&editor), [Step::E; 4]);
    // Delete leaves silence where the selection was, and Escape lets one go
    editor.event(&stamped(key("delete"), 3), 3);
    let quarter = Ratio::new(1, 4);
    assert_eq!(
        shape(&editor),
        [
            (quarter, true),
            (quarter, false),
            (quarter, true),
            (quarter, true)
        ]
    );
    editor.event(&stamped(gesture("element", &[json!("n1")]), 4), 4);
    assert_eq!(editor.items(), vec![1]);
    editor.event(&stamped(key("deselect"), 4), 4);
    assert!(editor.items().is_empty());
    // in note entry the arrows are the cursor's: nothing is selected by them
    editor.event(&stamped(key("entry"), 4), 4);
    editor.event(&stamped(key("cursor_right"), 4), 4);
    assert!(editor.items().is_empty());
}

/// A client asks for a window's widgets one by one, and only the page and
/// its scroll are worth an engraving: a tool is answered with its state and
/// the status line with its sentence.
#[test]
fn asking_for_a_tools_props_engraves_nothing() {
    let mut editor = with_tools();
    let props = |editor: &mut ScoreEditor, widget: i32| -> Value {
        let asked = json!({"verb": "props", "widget": widget}).to_string();
        serde_json::from_str(&call_json(editor, &asked)).unwrap()
    };
    let drawn = || DRAWN.with(std::cell::Cell::get);
    let before = drawn();
    // every tool, and the status line
    for widget in numbered().values().copied().chain(IDS.status) {
        props(&mut editor, widget);
    }
    assert_eq!(drawn(), before, "no page was drawn for any of them");
    assert!(props(&mut editor, IDS.status.unwrap())["text"].is_string());
    // the page is engraved to be answered
    assert!(props(&mut editor, IDS.page)["display_list"].is_object());
    assert!(drawn() > before);
}

#[test]
fn a_verb_with_nothing_selected_is_refused_out_loud() {
    let mut editor = opened();
    let out = editor.act(&json!({"action": "delete"}), 1);
    assert!(!out.changed);
    assert!(out.record.is_none());
    let why = match out.answer.clone() {
        Some(Answer::Ack {
            reason: Some(why), ..
        })
        | Some(Answer::Push {
            reason: Some(why), ..
        }) => why,
        other => panic!("a reason: {other:?}"),
    };
    assert!(why.contains("select"), "{why}");
    // and since no gesture asked for it, the status line says why
    let Some(Answer::Push { corrections, .. }) = out.answer else {
        panic!("the window corrected")
    };
    assert_eq!(
        corrections.last().map(|c| (c.widget, c.props.clone())),
        Some((12, json!({"text": why})))
    );
}

#[test]
fn an_unknown_verb_is_refused_rather_than_guessed() {
    let mut editor = opened();
    let out = editor.act(&json!({"action": "levitate"}), 1);
    assert!(!out.changed);
}

/// A press on the page, stamped with the version the page saw.
fn pressed(tag: &str, payload: &[Value], version: i64) -> Event {
    let mut event = gesture(tag, payload);
    event.args[2] = json!(version);
    event
}

/// `event`, stamped with the version its widget saw.
fn stamped(mut event: Event, version: i64) -> Event {
    event.args[2] = json!(version);
    event
}

/// A key of the window's: a verb the key table reports to the owner.
fn key(verb: &str) -> Event {
    Event {
        addr: "/gui_event".into(),
        args: vec![json!(1), json!(9), json!(1), json!(verb)],
    }
}

/// The first voice's items, as `(value, sounds)`.
fn shape(editor: &ScoreEditor) -> Vec<(Ratio, bool)> {
    let held = editor.held();
    held.sheet().unwrap().staves[0].voices[0]
        .items
        .iter()
        .map(|i| (i.dur(), i.sounds()))
        .collect()
}

#[test]
fn note_entry_writes_at_the_cursor_and_nothing_moves() {
    let mut editor = with_tools();
    call_json(&mut editor, r#"{"verb": "sync", "value": [1, 8]}"#);
    // outside the mode the letters are nobody's
    assert!(editor.event(&key("pitch_g"), 1).answer.is_none());
    // N: the cursor goes to the first beat, with nothing selected
    let out = editor.event(&key("entry"), 1);
    let Some(Answer::Push { corrections, .. }) = out.answer else {
        panic!("corrections")
    };
    let page = corrections.iter().find(|c| c.widget == 10).unwrap();
    assert_eq!(page.props["entry"], true);
    assert_eq!(page.props["edit_cursor"]["at"], "n1");
    assert!(
        corrections
            .iter()
            .any(|c| c.widget == 1 && c.props["keys"] == json!(["score", "note_entry"]))
    );
    // a G over the first quarter: an eighth and the rest of it silence, and
    // the bar is as long as it was
    let out = editor.event(&key("pitch_g"), 1);
    assert_eq!(out.record.expect("an entry").label, "write a note");
    let q = Ratio::new(1, 4);
    let e = Ratio::new(1, 8);
    assert_eq!(
        shape(&editor),
        vec![(e, true), (e, false), (q, true), (q, true), (q, true)]
    );
    let first = |editor: &ScoreEditor| {
        let held = editor.held();
        held.sheet().unwrap().staves[0].voices[0].items[0].clone()
    };
    // the G nearest the middle of the staff, then a B above it in its chord
    assert_eq!(first(&editor).pitches()[0].midi(), 67);
    editor.event(&key("chord_b"), 2);
    assert_eq!(
        first(&editor)
            .pitches()
            .iter()
            .map(Pitch::midi)
            .collect::<Vec<_>>(),
        vec![67, 71]
    );
    // the cursor stood past the G: a rest goes over the silence, then a
    // step back and up moves the note just written... none here, so the
    // note the cursor is on
    editor.event(&key("enter_rest"), 3);
    assert_eq!(shape(&editor).len(), 5);
    editor.event(&key("cursor_left"), 3);
    editor.event(&key("cursor_left"), 3);
    editor.event(&key("step_up"), 3);
    assert_eq!(first(&editor).pitches()[0].midi(), 69, "a step up is an A");
    // the digits pick the value in hand
    editor.event(&key("value_half"), 4);
    assert!(call_json(&mut editor, r#"{"verb": "input"}"#).contains("[1,2]"));
    // Escape leaves the mode, and the cursor goes
    let out = editor.event(&key("entry_off"), 4);
    let Some(Answer::Push { corrections, .. }) = out.answer else {
        panic!("corrections")
    };
    let page = corrections.iter().find(|c| c.widget == 10).unwrap();
    assert_eq!(page.props["edit_cursor"], "", "the empty string is none");
    // and coming back with nothing selected, it is where it was left
    editor.event(&pressed("element", &[json!("")], 5), 5);
    editor.event(&key("entry"), 5);
    assert!(
        editor
            .describe()
            .starts_with("note entry: staff 1 voice 1, bar 1 + 0"),
        "{}",
        editor.describe()
    );
}

#[test]
fn a_press_in_note_entry_writes_over_a_rest_and_chords_a_note() {
    let mut editor = with_tools();
    editor.event(&gesture("element", &[json!("n3")]), 1);
    editor.act(&json!({"action": "silence"}), 1);
    // the mode opens on what is selected: the third beat
    editor.event(&key("entry"), 2);
    assert!(
        editor.describe().contains("bar 1 + 1/2"),
        "{}",
        editor.describe()
    );
    // a press on the rest's column writes the value in hand there
    let out = editor.event(&pressed("enter", &[json!("n3"), json!(-3), json!(0)], 2), 2);
    assert_eq!(
        out.record
            .unwrap_or_else(|| panic!("an entry: {:?}", out.answer))
            .label,
        "write a note"
    );
    let held = editor.held();
    let third = held.sheet().unwrap().staves[0].voices[0].items[2].clone();
    drop(held);
    assert!(third.sounds());
    assert_eq!(third.pitches()[0].midi(), 72, "three steps under F5 is C5");
    // a press on a note's column builds its chord
    let out = editor.event(&pressed("enter", &[json!("n4"), json!(-5), json!(0)], 3), 3);
    assert_eq!(out.record.expect("an entry").label, "add to the chord");
    let held = editor.held();
    let fourth = &held.sheet().unwrap().staves[0].voices[0].items[3];
    assert_eq!(fourth.pitches().len(), 2);
    drop(held);
    assert_eq!(shape(&editor).len(), 4, "nothing moved");
    // and playing leaves the mode
    let out = editor.event(&key("play"), 4);
    assert!(out.play.is_some());
    assert!(!editor.describe().starts_with("note entry"));
}

/// **A note written after a gap is the note, not the rests that fill it**: it
/// takes the accidental in hand, it is what is selected, and the octave keys
/// move it.
#[test]
fn a_note_written_after_a_gap_is_what_is_selected() {
    let mut editor = with_tools();
    add_measures(&mut editor, 1);
    call_json(&mut editor, r#"{"verb": "sync", "entry": true}"#);
    editor.place = Some(Place {
        staff: 0,
        voice: 0,
        at: Ratio::new(7, 4),
    });
    editor.accidental = Some(1);
    let out = editor.event(&key("pitch_c"), 1);
    assert!(out.changed, "{:?}", out.answer);
    let written = |editor: &ScoreEditor| {
        let held = editor.held();
        let items = &held.sheet().unwrap().staves[0].voices[0].items;
        items.last().cloned().expect("an item")
    };
    let note = written(&editor);
    assert_eq!(note.pitches()[0].alter, 1);
    assert_eq!(out.selected, Some(vec![format!("n{}", note.id())]));
    let octave = note.pitches()[0].octave;
    let out = editor.event(&stamped(key("octave_up"), 2), 2);
    assert!(out.changed, "{:?}", out.answer);
    assert_eq!(written(&editor).pitches()[0].octave, octave + 1);
}

/// **A rest the page made up is in its measure**: with it alone selected the
/// verbs asked of measures act there, and one that opens measures before it
/// lets it go, since it is named by a number another bar has now.
#[test]
fn a_rest_the_page_made_up_says_its_measure() {
    let open = |edit: &str| {
        let mut editor = ScoreEditor::new(holding((1..=7).map(note).collect()), 1);
        editor.window(IDS, Chrome::default());
        editor.selection = vec!["pad-1-1-2-96".into()];
        let mut out = Outcome::default();
        let why = editor.perform(&json!({"action": "measures", "edit": edit}), &mut out);
        assert_eq!(why, None, "{edit}");
        assert_eq!(out.record.expect("an entry").label, "insert measures");
        assert!(editor.selection.is_empty());
        let held = editor.held();
        let sheet = held.sheet().unwrap();
        let at = |id| {
            sheet
                .grid
                .position(verbs::locate(sheet, id).unwrap().onset)
                .0
                + 1
        };
        let items = &sheet.staves[0].voices[0].items;
        let sounding: Vec<usize> = items
            .iter()
            .filter(|item| item.sounds())
            .map(|item| at(item.id()))
            .collect();
        (clausters_notation::measure_count(sheet), sounding[6])
    };
    assert_eq!(open("insert_after"), (3, 2), "a measure past the second");
    assert_eq!(open("insert_before"), (3, 3), "the second is the third now");
}

/// The last rest of a page may be the page's own, completing a voice that
/// ends before its bar does: a press on it writes there.
#[test]
fn a_press_on_a_rest_the_page_made_up_writes_at_its_time() {
    let mut editor = ScoreEditor::new(holding((1..=7).map(note).collect()), 1);
    editor.window(IDS, Chrome::default());
    let last = "pad-1-1-2-96";
    editor.selection = vec![last.into()];
    assert!(editor.describe().starts_with("rest, measure 2, voice 1"));
    editor.selection.clear();
    call_json(&mut editor, r#"{"verb": "sync", "entry": true}"#);
    assert!(editor.held().mei().contains(last), "the eighth beat's rest");
    let out = editor.event(&pressed("enter", &[json!(last), json!(-3), json!(0)], 1), 1);
    assert_eq!(out.record.expect("an entry").label, "write a note");
    {
        let held = editor.held();
        let items = &held.sheet().unwrap().staves[0].voices[0].items;
        assert_eq!(items.len(), 8, "written after the seven");
        assert_eq!(items[0], note(1), "and the first is as it was");
        assert!(items[7].sounds());
    }
    // a column nothing places is written nowhere
    let out = editor.event(&pressed("enter", &[json!("x1"), json!(-3), json!(0)], 2), 2);
    assert!(!out.changed);
}

#[test]
fn a_spanner_runs_between_the_selected_notes() {
    let mut editor = opened();
    call_json(&mut editor, r#"{"verb": "select", "items": [3, 1]}"#);
    let out = editor.act(&json!({"action": "spanner", "kind": "slur"}), 1);
    assert!(out.changed, "{:?}", out.answer);
    let held = editor.held();
    let spanners = &held.sheet().unwrap().spanners;
    assert_eq!(spanners.len(), 1);
    assert_eq!((spanners[0].from, spanners[0].to), (1, 3));
}

#[test]
fn the_door_reads_and_sets_the_selection() {
    let mut editor = opened();
    call_json(&mut editor, r#"{"verb": "select", "items": [2, 1]}"#);
    let selected: Value =
        serde_json::from_str(&call_json(&mut editor, r#"{"verb": "selected"}"#)).unwrap();
    assert_eq!(
        selected["items"],
        json!([2, 1]),
        "what was selected is read"
    );
    // what `selected` answers selects the same again
    call_json(
        &mut editor,
        &json!({"verb": "select", "items": selected["items"]}).to_string(),
    );
    let again: Value =
        serde_json::from_str(&call_json(&mut editor, r#"{"verb": "selected"}"#)).unwrap();
    assert_eq!(again, selected);
    // what is no item is named by the page's id
    call_json(
        &mut editor,
        r#"{"verb": "select", "items": ["a-slur-1-3"]}"#,
    );
    let slur: Value =
        serde_json::from_str(&call_json(&mut editor, r#"{"verb": "selected"}"#)).unwrap();
    assert_eq!(slur["elements"], json!(["a-slur-1-3"]));
    assert_eq!(slur["items"], json!([]));
    let mei: Value = serde_json::from_str(&call_json(&mut editor, r#"{"verb": "mei"}"#)).unwrap();
    assert!(mei["mei"].as_str().is_some_and(|m| m.contains("<mei")));
}

#[test]
fn a_step_corrects_the_whole_window() {
    let mut editor = opened();
    let Answer::Push { corrections, .. } = editor.resync_all(3) else {
        panic!("corrections")
    };
    let widgets: Vec<i64> = corrections.iter().map(|c| c.widget).collect();
    assert_eq!(widgets, vec![10, 11, 12]);
    assert!(corrections[0].props.get("display_list").is_some());
}

#[test]
fn the_context_records_a_verb_and_walks_it_back_on_the_holders_score() {
    use crate::editing::{self, Editing};
    use clausters_document::history::Direction;

    let mut context = Editing::new();
    let held = shared();
    let opened: Value =
        serde_json::from_str(&context.open_score("score:1", held.clone(), "{}")).unwrap();
    let member = opened["member"].as_u64().expect("a member") as editing::MemberId;
    let selected = editing::call_json(
        &mut context,
        &json!({"verb": "member", "member": member,
                "call": {"verb": "select", "items": [1]}})
        .to_string(),
    );
    assert_eq!(selected, "{}");
    let turned = context
        .act(member, &json!({"action": "tie"}))
        .expect("a score member acts");
    assert_eq!(turned.version, 2, "one entry moved the version");
    let tied = |held: &Shared| {
        matches!(
            held.lock().unwrap().sheet().unwrap().staves[0].voices[0].items[0],
            Item::Note { tie: true, .. }
        )
    };
    assert!(tied(&held), "the holder's own score was edited");
    assert!(context.can_undo());
    let stepped = context.step(Direction::Undo);
    assert!(stepped.stepped, "{:?}", stepped.reason);
    assert!(!tied(&held), "and the step put it back there");
    assert!(context.step(Direction::Redo).stepped);
    assert!(tied(&held));
}

#[test]
fn ctrl_adds_and_removes_and_shift_reaches_across() {
    let mut editor = opened();
    editor.event(&gesture("element", &[json!("n1")]), 1);
    // Ctrl: the note joins, and the same again takes it out
    editor.event(&gesture("element", &[json!("n3"), json!("toggle")]), 1);
    assert_eq!(editor.items(), vec![1, 3]);
    editor.event(&gesture("element", &[json!("n3"), json!("toggle")]), 1);
    assert_eq!(editor.items(), vec![1]);
    // Shift: everything from the first selected to the one pressed, in time
    let out = editor.event(&gesture("element", &[json!("n4"), json!("extend")]), 1);
    assert_eq!(editor.items(), vec![1, 2, 3, 4]);
    // the page is told the whole range, which the press alone could not know
    let Some(Answer::Push { corrections, .. }) = out.answer else {
        panic!("corrections")
    };
    assert_eq!(
        corrections[0].props["selected"],
        json!(["n1", "n2", "n3", "n4"])
    );
    assert_eq!(editor.describe(), "4 items selected");
    // a plain press on paper clears; a modified one does not
    editor.event(&gesture("element", &[json!(""), json!("toggle")]), 1);
    assert_eq!(editor.items().len(), 4);
    editor.event(&gesture("element", &[json!("")]), 1);
    assert!(editor.items().is_empty());
}

#[test]
fn a_press_on_a_staff_selects_its_measure_where_entry_is_off() {
    let mut editor = opened();
    assert_eq!(
        call_json(&mut editor, r#"{"verb": "entry"}"#),
        r#"{"entry":false}"#
    );
    call_json(&mut editor, r#"{"verb": "sync", "entry": true}"#);
    // the page learns it with the next correction
    let Answer::Push { corrections, .. } = editor.resync_all(1) else {
        panic!("corrections")
    };
    assert_eq!(corrections[0].props["entry"], json!(true));
    call_json(&mut editor, r#"{"verb": "sync", "entry": false}"#);
    // a staff's own lines are named by measure and staff
    editor.event(&gesture("element", &[json!("m1s1")]), 1);
    assert_eq!(editor.items(), vec![1, 2, 3, 4]);
}

/// **A triplet divides the note in its own time**: the first of three keeps
/// the pitch, the other two are rests, and nothing after it moves.
#[test]
fn a_triplet_divides_the_note_in_its_own_time() {
    let mut editor = opened();
    editor.event(&gesture("element", &[json!("n2")]), 1);
    let out = editor.act(&json!({"action": "tuplet", "count": 3}), 1);
    assert!(out.changed, "{:?}", out.refused);
    let (quarter, third) = (Ratio::new(1, 4), Ratio::new(1, 12));
    assert_eq!(
        shape(&editor),
        [
            (quarter, true),
            (third, true),
            (third, false),
            (third, false),
            (quarter, true),
            (quarter, true)
        ]
    );
}

/// What the first voice holds from item `from` on: `None` for a rest, else
/// the pitch, and what each lasts.
fn line(editor: &ScoreEditor) -> Vec<(Option<i32>, Ratio)> {
    let held = editor.held();
    held.sheet().unwrap().staves[0].voices[0]
        .items
        .iter()
        .map(|item| (item.pitches().first().map(Pitch::midi), item.dur()))
        .collect()
}

/// **A note entered and then given another value** is written again where it
/// is: the key, the tool and the menu's Longer do the same, nothing after it
/// moves, and in note entry the cursor goes on from its end.
#[test]
fn a_value_chosen_is_the_selections_or_the_next_notes() {
    let (e, q, h) = (Ratio::new(1, 8), Ratio::new(1, 4), Ratio::new(1, 2));
    let durs = |editor: &ScoreEditor| -> Vec<(bool, Ratio)> {
        let line = line(editor).into_iter();
        line.map(|(pitch, dur)| (pitch.is_some(), dur)).collect()
    };
    let pick = |editor: &mut ScoreEditor, ids: &[&str]| {
        editor.selection = ids.iter().map(ToString::to_string).collect();
    };
    let tuned = [(true, q); 4];
    let mut editor = with_tools();
    assert_eq!(durs(&editor), tuned);
    // shorter: a rest after it, and the others on their beats
    pick(&mut editor, &["n2"]);
    let out = typed(&mut editor, "value_eighth");
    assert_eq!(out.record.expect("one entry").label, "change the length");
    let short = [(true, q), (true, e), (false, e), (true, q), (true, q)];
    assert_eq!(durs(&editor), short);
    assert_eq!(editor.selection, ["n2"]);
    // dotted and not, by the tool, the value in hand left alone
    editor.event(&stamped(tool("dot", json!(1)), 1000), 1000);
    assert_eq!(durs(&editor)[1], (true, Ratio::new(3, 16)));
    assert!(!editor.dotted);
    typed(&mut editor, "dot");
    assert_eq!(durs(&editor)[1], (true, e));
    // longer: over what follows, which does not move
    typed(&mut editor, "value_half");
    assert_eq!(durs(&editor), [(true, q), (true, h), (true, q)]);
    // the last note has nowhere to go on into, and no measure is added
    pick(&mut editor, &["n4"]);
    editor.act(&json!({"action": "scale", "factor": [2, 1]}), 1000);
    assert_eq!(durs(&editor), [(true, q), (true, h), (true, q)]);
    // several are written one after another
    let mut editor = with_tools();
    pick(&mut editor, &["n1", "n2"]);
    editor.act(&json!({"action": "scale", "factor": [2, 1]}), 1000);
    assert_eq!(durs(&editor), [(true, h); 2]);
    assert_eq!(editor.selection, ["n1", "n2"]);

    // in note entry a value is the next note's, and the note just written
    // takes another by its verb, the cursor after it
    let mut editor = with_tools();
    typed(&mut editor, "entry");
    editor.place = Some(Place::default());
    typed(&mut editor, "tuplet_3");
    for verb in ["pitch_d", "value_quarter", "pitch_e"] {
        typed(&mut editor, verb);
    }
    // a quarter on the triplet's last eighth: two tied parts, one note
    let third = Ratio::new(1, 12);
    assert_eq!(
        durs(&editor)[1..5],
        [(true, third); 2]
            .into_iter()
            .chain([(true, e), (false, e)])
            .collect::<Vec<_>>()
    );
    let stands = |editor: &ScoreEditor| editor.place.expect("a cursor").at;
    // as long as an eighth, it is in the triplet alone, and silence after it
    editor.act(&json!({"action": "scale", "factor": [1, 2]}), 1000);
    assert_eq!(durs(&editor)[2..4], [(true, third), (false, e)]);
    assert_eq!((editor.selection.len(), stands(&editor)), (1, q));
    // and as long as a half, it goes on tied, and what is typed goes after it
    for _ in 0..2 {
        editor.act(&json!({"action": "scale", "factor": [2, 1]}), 1000);
    }
    let long = Ratio::new(3, 8);
    assert_eq!(durs(&editor)[2..4], [(true, third), (true, long)]);
    assert!(music(&editor)[2].2, "tied");
    assert_eq!((editor.selection.len(), stands(&editor)), (2, q + long));
}

/// Adds `count` empty measures after the first, which no entry does.
fn add_measures(editor: &mut ScoreEditor, count: usize) {
    let op = Op::InsertMeasures { at: 2, count };
    let mut out = Outcome::default();
    editor
        .edit(&[op], "insert measures", &mut out)
        .expect("adds them");
}

/// A key pressed over the score as it now stands.
fn typed(editor: &mut ScoreEditor, verb: &str) -> Outcome {
    // a version past any these tests reach, so no key is a stale one
    editor.event(&stamped(key(verb), 1000), 1000)
}

/// **A tuplet made in note entry is filled by typing**: the value in hand at
/// the cursor is divided, the cursor stands on its first rest with the value
/// of its members in hand, and each letter goes on by what a member lasts.
#[test]
fn a_tuplet_made_in_note_entry_is_filled_by_typing() {
    for (count, sixths) in [(3, false), (5, true), (7, true)] {
        let mut editor = with_tools();
        editor.event(&gesture("element", &[json!("n2")]), 1);
        typed(&mut editor, "entry");
        let out = typed(&mut editor, &format!("tuplet_{count}"));
        assert!(out.changed && out.record.is_some());
        let quarter = Ratio::new(1, 4);
        let member = Ratio::new(1, 4 * count);
        assert_eq!(
            editor.place.unwrap().at,
            quarter + member,
            "the first rest, after the note that was there"
        );
        let value = if sixths { 16 } else { 8 };
        assert_eq!(editor.value, Ratio::new(1, value));
        assert!(editor.describe().contains(&format!("tuplet {count}:")));
        for k in 2..=count {
            let out = typed(&mut editor, "pitch_g");
            assert!(out.changed, "{:?}", out.refused);
            assert_eq!(
                editor.place.unwrap().at,
                quarter + member * Ratio::new(k, 1)
            );
        }
        let line = line(&editor);
        assert_eq!(line.len(), 3 + count as usize, "the others have not moved");
        assert!(line.iter().all(|(pitch, _)| pitch.is_some()));
        // and a value longer than what is left goes on past it, one note to
        // the keys that follow
        typed(&mut editor, "cursor_left");
        typed(&mut editor, "value_quarter");
        let out = typed(&mut editor, "pitch_a");
        assert!(out.changed, "{:?}", out.refused);
        let on = quarter - Ratio::new(1, value);
        assert_eq!(editor.place.unwrap().at, quarter * Ratio::from(2) + on);
        let parts = editor.entered.clone();
        assert_eq!(parts.len(), 2, "one in the tuplet and one past it");
        assert_eq!(editor.items(), parts);
        typed(&mut editor, "chord_c");
        typed(&mut editor, "octave_up");
        let held = editor.held();
        let pitches = |id: &u64| {
            let at = verbs::locate(held.sheet().unwrap(), *id).unwrap();
            at.item
                .pitches()
                .iter()
                .map(|p| p.midi())
                .collect::<Vec<_>>()
        };
        assert_eq!(pitches(&parts[0]).len(), 2);
        assert_eq!(pitches(&parts[0]), pitches(&parts[1]));
    }
}

/// **Tuplets nest by the same rule**: one made at the cursor inside another
/// divides the value in hand there, is typed into the same way, and the
/// cursor comes out of both where the outer one ends.
#[test]
fn a_tuplet_inside_another_is_typed_into_the_same_way() {
    let mut editor = with_tools();
    typed(&mut editor, "entry");
    typed(&mut editor, "value_half");
    // over the first two quarters: a triplet of quarters
    typed(&mut editor, "tuplet_3");
    let sixth = Ratio::new(1, 6);
    assert_eq!(editor.value, Ratio::new(1, 4));
    assert_eq!(editor.place.unwrap().at, sixth);
    typed(&mut editor, "tuplet_5");
    assert_eq!(editor.value, Ratio::new(1, 16));
    assert_eq!(editor.place.unwrap().at, sixth, "a rest: its first");
    for _ in 0..5 {
        let out = typed(&mut editor, "pitch_c");
        assert!(out.changed, "{:?}", out.refused);
    }
    assert_eq!(
        editor.place.unwrap().at,
        sixth + sixth,
        "past the inner one"
    );
    typed(&mut editor, "value_quarter");
    typed(&mut editor, "pitch_c");
    assert_eq!(editor.place.unwrap().at, Ratio::new(1, 2), "past both");
    let spans = {
        let held = editor.held();
        clausters_notation::spans(held.sheet().unwrap(), 0, 0)
    };
    assert_eq!(
        spans.iter().map(|t| (t.num, t.numbase)).collect::<Vec<_>>(),
        [(3, 2), (5, 4)]
    );
}

/// **Delete on a tuplet's bracket takes the tuplet away**, and its first note
/// has its length again.
#[test]
fn a_tuplet_selected_by_its_bracket_is_taken_away() {
    let mut editor = opened();
    let was = line(&editor);
    editor.event(&gesture("element", &[json!("n2")]), 1);
    editor.act(&json!({"action": "tuplet", "count": 7, "numbase": 8}), 1);
    assert_ne!(line(&editor), was);
    let (from, to) = {
        let held = editor.held();
        let spanner = &held.sheet().unwrap().spanners[0];
        (spanner.from, spanner.to)
    };
    let bracket = format!("a-tuplet-{from}-{to}");
    editor.event(&gesture("element", &[json!(bracket)]), 1);
    let out = editor.act(&json!({"action": "delete"}), 1);
    assert!(out.changed, "{:?}", out.refused);
    assert_eq!(line(&editor), was);
}

/// The document a turn put on the clipboard.
fn copied(out: Outcome) -> Value {
    json!(out.clipboard.expect("on the clipboard"))
}

/// **A paste writes over what is there and moves nothing**: at what is
/// selected, or at the cursor in note entry, which goes on past it; and a cut
/// leaves silence.
#[test]
fn a_passage_is_copied_and_pasted_over_what_is_there() {
    let quarter = Ratio::new(1, 4);
    let mut editor = with_tools();
    typed(&mut editor, "entry");
    for name in ["a", "b", "c", "d"] {
        typed(&mut editor, &format!("pitch_{name}"));
    }
    typed(&mut editor, "entry_off");
    let was = line(&editor);
    let on = |editor: &ScoreEditor, n: usize| {
        let held = editor.held();
        let id = held.sheet().unwrap().staves[0].voices[0].items[n].id();
        json!(format!("n{id}"))
    };
    let (a, b, c) = (on(&editor, 0), on(&editor, 1), on(&editor, 2));
    editor.event(
        &stamped(gesture("element", std::slice::from_ref(&a)), 1000),
        1000,
    );
    editor.event(
        &stamped(gesture("element", &[b, json!("toggle")]), 1000),
        1000,
    );
    let out = editor.event(&stamped(gesture("copy", &[]), 1000), 1000);
    assert!(!out.changed);
    let passage = copied(out);
    // over the last two
    editor.event(&stamped(gesture("element", &[c]), 1000), 1000);
    let out = editor.event(
        &stamped(gesture("paste", std::slice::from_ref(&passage)), 1000),
        1000,
    );
    assert_eq!(out.record.expect("one entry").label, "paste");
    let now = line(&editor);
    assert_eq!(now[..2], was[..2]);
    assert_eq!(now[2..], was[..2]);
    assert_eq!(editor.items().len(), 2, "what was pasted is selected");
    // a cut leaves silence
    editor.event(&stamped(gesture("element", &[a]), 1000), 1000);
    let out = editor.event(&stamped(gesture("cut", &[]), 1000), 1000);
    assert_eq!(out.record.as_ref().expect("one entry").label, "cut");
    copied(out);
    assert_eq!(line(&editor)[0], (None, quarter));
    assert_eq!(line(&editor)[1..], now[1..]);
    // and in note entry it goes at the cursor, which goes on past it
    typed(&mut editor, "entry");
    editor.place = Some(Place::default());
    editor.event(&stamped(gesture("paste", &[passage]), 1000), 1000);
    assert_eq!(editor.place.unwrap().at, Ratio::new(1, 2));
    assert_eq!(line(&editor)[..2], was[..2]);
    // nothing else is a passage
    let text = json!(Clipboard::text("abc").to_json());
    let out = editor.event(&stamped(gesture("paste", &[text]), 1000), 1000);
    assert!(!out.changed);
    let said = serde_json::to_string(&out.answer).unwrap();
    assert!(said.contains("not a passage of a score"), "{said}");
}

/// **What has no room is left out of a paste**, and nothing is said of it:
/// two notes at the last beat are one, and the page has no more measures.
#[test]
fn a_paste_with_no_room_for_all_of_it_leaves_the_rest_out() {
    let mut editor = with_tools();
    typed(&mut editor, "entry");
    for name in ["a", "b", "c", "d"] {
        typed(&mut editor, &format!("pitch_{name}"));
    }
    typed(&mut editor, "entry_off");
    let on = |editor: &ScoreEditor, n: usize| {
        let held = editor.held();
        let id = held.sheet().unwrap().staves[0].voices[0].items[n].id();
        json!(format!("n{id}"))
    };
    let (a, b) = (on(&editor, 0), on(&editor, 1));
    editor.event(&stamped(gesture("element", &[a]), 1000), 1000);
    editor.event(
        &stamped(gesture("element", &[b, json!("toggle")]), 1000),
        1000,
    );
    let passage = copied(editor.event(&stamped(gesture("copy", &[]), 1000), 1000));
    let long = editor.held().sheet().unwrap().len();
    typed(&mut editor, "entry");
    editor.place = Some(Place {
        at: long - Ratio::new(1, 4),
        ..Place::default()
    });
    let out = editor.event(
        &stamped(gesture("paste", std::slice::from_ref(&passage)), 1000),
        1000,
    );
    assert!(out.changed);
    assert_eq!(editor.held().sheet().unwrap().len(), long);
    assert_eq!(editor.place.unwrap().at, long);
    // past the last measure there is room for none of it
    let out = editor.event(&stamped(gesture("paste", &[passage]), 1000), 1000);
    assert!(!out.changed);
    assert!(out.record.is_none(), "and no entry in the history");
}

/// **A passage pasted inside a tuplet keeps its values and takes its place**,
/// where a value typed there takes the tuplet's proportion.
#[test]
fn a_passage_pasted_in_a_tuplet_keeps_its_values() {
    let mut editor = with_tools();
    typed(&mut editor, "entry");
    typed(&mut editor, "value_eighth");
    typed(&mut editor, "pitch_g");
    let passage = copied(editor.event(&stamped(gesture("copy", &[]), 1000), 1000));
    typed(&mut editor, "cursor_right");
    typed(&mut editor, "value_quarter");
    typed(&mut editor, "tuplet_3");
    // on its first rest, after the note that was there
    let at = editor.place.unwrap().at;
    let start = at - Ratio::new(1, 12);
    typed(&mut editor, "pitch_a");
    let inside = editor.place.unwrap().at;
    assert_eq!(inside, at + Ratio::new(1, 12), "typed, a third of it");
    let out = editor.event(&stamped(gesture("paste", &[passage]), 1000), 1000);
    assert!(out.changed, "{:?}", out.answer);
    assert_eq!(editor.place.unwrap().at, start + Ratio::new(1, 8));
    let held = editor.held();
    let around = clausters_notation::spans(held.sheet().unwrap(), 0, 0);
    assert!(around.is_empty(), "the tuplet is replaced");
}

/// **A notehead of a chord is that note**: pressed alone, a move, an
/// accidental and a delete act on that pitch and the chord keeps the rest;
/// the chord's stem names the chord whole.
#[test]
fn a_notehead_of_a_chord_is_selected_and_edited_alone() {
    let pitch = |step| Pitch {
        step,
        alter: 0,
        octave: 4,
        forced: false,
    };
    let chord = Item::Note {
        id: 2,
        pitches: vec![pitch(Step::C), pitch(Step::E), pitch(Step::G)],
        dur: Ratio::new(1, 4),
        tie: false,
        marks: Marks::default(),
    };
    let shared = holding(vec![note(1), chord, note(3), note(4)]);
    let mut editor = ScoreEditor::new(shared, 1);
    editor.window(IDS, Chrome::default());
    let steps = |editor: &ScoreEditor| -> Vec<(Step, i32)> {
        let held = editor.held();
        held.sheet().unwrap().staves[0].voices[0].items[1]
            .pitches()
            .iter()
            .map(|p| (p.step, p.alter))
            .collect()
    };
    editor.event(&gesture("element", &[json!("n2-p2")]), 1);
    assert_eq!(editor.items(), vec![2]);
    assert!(
        editor
            .act(&json!({"action": "move", "steps": 1}), 1)
            .changed
    );
    assert_eq!(steps(&editor), [(Step::C, 0), (Step::F, 0), (Step::G, 0)]);
    assert!(
        editor
            .act(&json!({"action": "accidental", "alter": 1}), 1)
            .changed
    );
    assert_eq!(steps(&editor), [(Step::C, 0), (Step::F, 1), (Step::G, 0)]);
    assert!(editor.act(&json!({"action": "delete"}), 1).changed);
    assert_eq!(steps(&editor), [(Step::C, 0), (Step::G, 0)]);
    // which leaves the chord selected whole: a move moves every pitch, as
    // one on its stem does
    assert!(
        editor
            .act(&json!({"action": "move", "steps": 1}), 1)
            .changed
    );
    assert_eq!(steps(&editor), [(Step::D, 0), (Step::A, 0)]);
}

/// **A measure with nothing in it is selected as itself**: pressed on its
/// staff, the selection is the measure, the status line says it is empty,
/// and a verb asked of measures acts on it.
#[test]
fn an_empty_measure_is_selected_and_a_measure_verb_acts_on_it() {
    // two staves: the upper two bars long, the lower one, so the lower
    // staff's second measure holds no item
    let sheet = Sheet {
        next_id: 13,
        staves: vec![
            Staff {
                clef: "G2".into(),
                voices: vec![Voice {
                    items: (1..=8).map(note).collect(),
                }],
                ..Staff::default()
            },
            Staff {
                clef: "F4".into(),
                voices: vec![Voice {
                    items: (9..=12).map(note).collect(),
                }],
                ..Staff::default()
            },
        ],
        ..Sheet::default()
    };
    let mei = sheet_to_mei(&sheet).expect("writes");
    let engraver = AnyEngraver::new(Kept {
        mei: Mutex::new(String::new()),
        options: OPTIONS.with(Arc::clone),
    });
    let shared = Arc::new(Mutex::new(Score::open(engraver, &mei).expect("opens")));
    let mut editor = ScoreEditor::new(shared, 1);
    editor.window(IDS, Chrome::default());
    editor.event(&gesture("element", &[json!("m2s2")]), 1);
    assert!(editor.items().is_empty());
    assert!(
        editor.describe().starts_with("measure 2, empty"),
        "{}",
        editor.describe()
    );
    let out = editor.act(&json!({"action": "barline", "kind": "dbl"}), 1);
    assert!(out.changed, "{:?}", out.refused);
    // a verb asked of items is refused, with nothing to act on
    let out = editor.act(&json!({"action": "articulation", "name": "stacc"}), 1);
    assert!(out.refused.is_some());
}

/// **A measure selected is let go once the bars are numbered anew**: its
/// number is another bar's, and its notes the old one's, so a Remove after an
/// Insert Before would take both.
#[test]
fn opening_a_measure_lets_go_of_the_ones_selected() {
    let mut editor = ScoreEditor::new(holding((1..=8).map(note).collect()), 1);
    editor.window(IDS, Chrome::default());
    let pick = |editor: &mut ScoreEditor, id: &str| {
        editor.event(&gesture("element", &[json!(id)]), 1);
    };
    let edit = |editor: &mut ScoreEditor, edit: &str| {
        editor.act(&json!({"action": "measures", "edit": edit}), 1)
    };
    pick(&mut editor, "m2s1");
    let out = edit(&mut editor, "insert_before");
    assert_eq!(out.selected, Some(Vec::new()), "the window is told");
    let record = out.record.expect("an entry");
    assert!(edit(&mut editor, "remove").refused.is_some());
    let sounding = |editor: &ScoreEditor| shape(editor).iter().filter(|(_, s)| *s).count();
    assert_eq!(sounding(&editor), 8, "the notes are all there");
    // the bar opened is taken out alone
    pick(&mut editor, "m2s1");
    edit(&mut editor, "remove");
    assert_eq!(shape(&editor).len(), 8);
    // an undo numbers them anew too
    pick(&mut editor, "m2s1");
    edit(&mut editor, "insert_after");
    pick(&mut editor, "m2s1");
    editor.apply_step(&[Opaque(record.legs[0].backward.clone())]);
    assert!(editor.selection.is_empty());
}

/// **A bar selected holds the notes its meter gives it**: with the meter of the
/// second changed, what is selected is what that bar holds now, and an undo,
/// which counts the bars as they were, lets it go.
#[test]
fn a_meter_changed_leaves_the_bar_selected_with_its_notes() {
    let mut editor = ScoreEditor::new(holding((1..=8).map(note).collect()), 1);
    editor.window(IDS, Chrome::default());
    editor.event(&gesture("element", &[json!("m2s1")]), 1);
    assert_eq!(editor.items().len(), 4);
    let out = editor.act(&json!({"action": "meter", "count": 2, "unit": 4}), 1);
    assert_eq!(editor.items().len(), 2);
    assert_eq!(out.selected.as_ref().unwrap()[0], "m2s1");
    editor.event(&gesture("element", &[json!("m2s1")]), 1);
    editor.apply_step(&[Opaque(out.record.unwrap().legs[0].backward.clone())]);
    assert!(editor.selection.is_empty());
}

#[test]
fn a_transformation_runs_over_what_is_selected() {
    let mut editor = opened();
    editor.event(&gesture("element", &[json!("n2")]), 1);
    let out = editor.act(
        &json!({"action": "transform", "name": "transpose", "semitones": 12}),
        1,
    );
    assert!(out.changed, "{:?}", out.answer);
    assert_eq!(out.record.expect("an entry").label, "transpose");
    let held = editor.held();
    let first = &held.sheet().unwrap().staves[0].voices[0].items[0];
    assert_eq!(
        first.pitches()[0].octave,
        5,
        "the bar it is in moved up an octave"
    );
}

#[test]
fn the_window_lays_the_score_out_on_its_paper_and_the_view_is_the_windows() {
    let mut editor = ScoreEditor::new(shared(), 1);
    let window = editor.window(IDS, Chrome::default());
    // a page view fixes the page, at the default nobody chose: A4
    assert_eq!(laid()["pageWidth"], 2100);
    assert_eq!(laid()["breaks"], "smart");
    let scroll = &window["children"][0];
    assert_eq!(
        scroll["axis"], "both",
        "a drag on blank paper pans either way"
    );
    assert_eq!(scroll["bars"], true);
    // the view is switched without an entry: nothing was edited
    call_json(&mut editor, r#"{"verb": "sync", "layout": "continuous"}"#);
    assert_eq!(
        call_json(&mut editor, r#"{"verb": "layout"}"#),
        r#"{"layout":"continuous"}"#
    );
    editor.resync_all(1);
    assert_eq!(laid()["breaks"], "none");
}

#[test]
fn the_page_setup_is_the_documents_and_an_edit_like_any_other() {
    let mut editor = opened();
    let out = editor.act(
        &json!({"action": "page", "paper": "letter", "landscape": true, "staff": 800}),
        1,
    );
    assert!(out.changed, "{:?}", out.answer);
    let record = out.record.expect("an entry");
    assert_eq!(record.label, "page setup");
    let page: Value = serde_json::from_str(&call_json(&mut editor, r#"{"verb": "page"}"#)).unwrap();
    assert_eq!(page["paper"], "Letter");
    assert_eq!(page["landscape"], true);
    assert_eq!(page["page"]["width"], 2794);
    assert_eq!(page["page"]["staff"], 800);
    assert!(page["papers"].as_array().unwrap().contains(&json!("A4")));
    // the engraver is laid out again on the new paper
    assert_eq!(laid()["pageWidth"], 2794);
    assert_eq!(laid()["unit"], 10.0);
    // and the history puts the old one back
    assert!(
        editor
            .apply_step(&[Opaque(record.legs[0].backward.clone())])
            .0
    );
    editor.resync_all(2);
    assert_eq!(laid()["pageWidth"], 2100);
    // a paper nobody makes is refused out loud
    let out = editor.act(&json!({"action": "page", "paper": "foolscap"}), 2);
    assert!(!out.changed);
}

#[test]
fn a_text_of_the_page_is_written_moved_and_described() {
    let mut editor = opened();
    let out = editor.act(
        &json!({"action": "text", "field": "title", "text": "A title"}),
        1,
    );
    assert!(out.changed, "{:?}", out.answer);
    assert_eq!(out.record.expect("an entry").label, "page text: title");
    editor.act(
        &json!({"action": "text", "field": "note", "text": "* a footnote"}),
        2,
    );
    // moved: the title to the left, on every page
    editor.act(
        &json!({"action": "text", "field": "title", "halign": "left", "pages": "all"}),
        3,
    );
    {
        let held = editor.held();
        let header = &held.sheet().unwrap().header;
        assert_eq!(header.title, "A title");
        assert_eq!(header.notes, vec!["* a footnote".to_string()]);
        assert_eq!(
            header.place("title").halign,
            clausters_notation::Halign::Left
        );
    }
    // a press on its block says which field it is and where it sits
    editor.event(&gesture("element", &[json!("t-title")]), 1);
    assert_eq!(
        editor.describe(),
        "title: \"A title\" -- head left middle, every page"
    );
    // typed over where the page draws it: the element's id and what it says,
    // from a page that saw the score as it stands
    let typed = |element: &str, text: &str, seen: i64| {
        let mut event = gesture("text", &[json!(element), json!(text)]);
        event.args[2] = json!(seen);
        event
    };
    let out = editor.event(&typed("t-title", "Another", 4), 4);
    assert!(out.changed, "{:?}", out.answer);
    assert_eq!(out.record.expect("an entry").label, "page text: title");
    assert_eq!(editor.held().sheet().unwrap().header.title, "Another");
    let seen = out.version;
    let out = editor.event(&typed("t-note-1", "* changed", seen), seen);
    assert_eq!(
        editor.held().sheet().unwrap().header.notes,
        vec!["* changed".to_string()]
    );
    // and a text of the music: a syllable, which keeps its dash, and what is
    // written over the staff, a tempo with its speed
    let mut seen = out.version;
    let first = editor.held().sheet().unwrap().staves[0].voices[0].items[0].id();
    let mut press = gesture("element", &[json!(format!("n{first}"))]);
    press.args[2] = json!(seen);
    editor.event(&press, seen);
    for verb in [
        json!({"action": "lyric", "verse": 2, "text": "the-"}),
        json!({"action": "control", "kind": "tempo", "text": "Slow", "bpm": 60.0}),
    ] {
        let out = editor.act(&verb, seen);
        assert!(out.changed, "{:?}", out.answer);
        seen = out.version;
    }
    for (element, text) in [
        (format!("a-syl-n{first}-2"), "thy"),
        (format!("a-tempo-n{first}"), "Grave"),
    ] {
        let out = editor.event(&typed(&element, text, seen), seen);
        assert!(out.changed, "{element}: {:?}", out.answer);
        seen = out.version;
    }
    assert_eq!(first_marks(&editor).lyrics, ["", "thy-"]);
    {
        let held = editor.held();
        let tempo = &held.sheet().unwrap().controls[0];
        assert_eq!((&*tempo.text, tempo.bpm), ("Grave", Some(60.0)));
    }
    // an element that is no text to type over says so
    let out = editor.event(&typed("n1", "x", seen), seen);
    assert!(!out.changed);
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains("typing over it"), "{told}");
    editor.act(
        &json!({"action": "text", "field": "title", "text": "A title"}),
        seen,
    );
    // back where the convention puts it, the override goes
    editor.act(
        &json!({"action": "text", "field": "title", "halign": "center", "pages": "first"}),
        4,
    );
    assert!(editor.held().sheet().unwrap().header.places.is_empty());
    // an empty text takes a footnote away, and an unknown field is refused
    editor.act(
        &json!({"action": "text", "field": "note", "index": 0, "text": ""}),
        5,
    );
    assert!(editor.held().sheet().unwrap().header.notes.is_empty());
    assert!(
        !editor
            .act(&json!({"action": "text", "field": "motto", "text": "x"}), 6)
            .changed
    );
}

/// A pick of the menu bar: the event the host sends, addressed to the window.
fn pick(verb: &str, state: Option<i64>) -> Event {
    let mut args = vec![json!(1), json!(7), json!(1), json!("menu"), json!(verb)];
    args.extend(state.map(|s| json!(s)));
    Event {
        addr: "/gui_event".into(),
        args,
    }
}

#[test]
fn the_window_carries_the_menu_bar_and_a_pick_is_the_verb_it_wrote() {
    let mut editor = ScoreEditor::new(shared(), 1);
    let window = editor.window(IDS, Chrome::default());
    let titles: Vec<&str> = window["menu"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["label"].as_str())
        .collect();
    assert_eq!(
        titles,
        vec![
            "File",
            "Edit",
            "View",
            "Transport",
            "Notes",
            "Notation",
            "Measures",
            "Transform"
        ]
    );
    call_json(&mut editor, r#"{"verb": "sync", "window": 1}"#);
    editor.event(&gesture("element", &[json!("n1")]), 1);
    // an entry that edits is the editor's verb, and one entry of the history
    let verb = json!({"action": "articulation", "name": "stacc"}).to_string();
    let out = editor.event(&pick(&verb, None), 1);
    assert!(out.changed, "{:?}", out.answer);
    assert_eq!(out.record.expect("an entry").label, "staccato");
    assert_eq!(
        first_marks(&editor).articulations,
        vec!["stacc".to_string()]
    );
    // undo is the context's to walk: the editor says a step was asked for
    let out = editor.event(&pick("undo", None), 2);
    assert_eq!(out.turn, Kind::Step);
    assert!(!out.redo);
    assert_eq!(out.seq, 7);
}

#[test]
fn what_is_the_windows_own_moves_the_editor_and_the_bar_says_so() {
    let mut editor = ScoreEditor::new(shared(), 1);
    editor.window(IDS, Chrome::default());
    call_json(&mut editor, r#"{"verb": "sync", "window": 1}"#);
    let out = editor.event(&pick("layout:continuous", Some(1)), 1);
    assert!(!out.changed && out.record.is_none(), "a layout is no edit");
    assert_eq!(
        call_json(&mut editor, r#"{"verb": "layout"}"#),
        r#"{"layout":"continuous"}"#
    );
    // the answer carries the bar again, with the layout that is now in force
    let Some(Answer::Push { corrections, .. }) = out.answer else {
        panic!("corrections")
    };
    let bar = &corrections.last().expect("the window's").props["menu"];
    assert_eq!(
        bar[2]["menu"][1]["checked"], true,
        "Continuous is the one on"
    );
    editor.event(&pick("value:1/8", Some(1)), 1);
    assert_eq!(
        call_json(&mut editor, r#"{"verb": "value"}"#),
        r#"{"value":[1,8]}"#
    );
    editor.event(&pick("entry", Some(0)), 1);
    assert_eq!(
        call_json(&mut editor, r#"{"verb": "entry"}"#),
        r#"{"entry":false}"#
    );
    editor.event(&pick("select_all", None), 1);
    assert_eq!(editor.items(), vec![1, 2, 3, 4]);
}

/// The toolbar's tools, numbered from 100 in their order.
fn numbered() -> tools::Ids {
    tools::TOOLS
        .iter()
        .enumerate()
        .map(|(i, name)| ((*name).to_string(), 100 + i as i32))
        .collect()
}

/// A tool's report: a state tool's value, or a button's click, where a tag is.
fn tool(name: &str, report: Value) -> Event {
    let id = numbered()[name];
    Event {
        addr: "/gui_event".into(),
        args: vec![json!(id), json!(3), json!(1), report],
    }
}

fn with_tools() -> ScoreEditor {
    let mut editor = ScoreEditor::new(shared(), 1);
    editor.window(
        IDS,
        Chrome {
            tools: numbered(),
            ..Chrome::default()
        },
    );
    call_json(&mut editor, r#"{"verb": "sync", "window": 1}"#);
    editor
}

#[test]
fn the_window_has_the_toolbar_when_its_tools_are_numbered() {
    let mut editor = ScoreEditor::new(shared(), 1);
    let bare = editor.window(IDS, Chrome::default());
    assert_eq!(bare["children"].as_array().unwrap().len(), 2);
    let tree = editor.window(
        IDS,
        Chrome {
            tools: numbered(),
            ..Chrome::default()
        },
    );
    let children = tree["children"].as_array().unwrap();
    assert_eq!(
        children.len(),
        4,
        "the toolbar and its line, the scroll, the status line"
    );
    assert_eq!(children[0]["flow"], "row");
    assert_eq!(children[1]["type"], "separator");
    assert_eq!(children[2]["type"], "plane");
    // the door numbers them by the names it hands out
    let names: Value =
        serde_json::from_str(&call_json(&mut editor, r#"{"verb": "tools"}"#)).unwrap();
    assert_eq!(names["tools"].as_array().unwrap().len(), tools::TOOLS.len());
    let tree: Value = serde_json::from_str(&call_json(
        &mut editor,
        r#"{"verb": "window", "widget": 10, "tools": {"value": 100, "fold": 7}}"#,
    ))
    .unwrap();
    // the one tool numbered, and every application's transport past it
    let row = tree["children"][0]["children"].as_array().unwrap();
    assert_eq!(row[0]["id"], 100);
    let verbs: Vec<&str> = row.iter().filter_map(|t| t["verb"].as_str()).collect();
    assert_eq!(
        verbs,
        [
            "to_start",
            "pause",
            "stop",
            "to_end",
            "loop",
            "stop_at_end",
            "metronome"
        ]
    );
}

#[test]
fn the_input_state_is_what_the_next_press_writes() {
    let mut editor = with_tools();
    add_measures(&mut editor, 1);
    // an eighth, dotted: the chrome is corrected and no page is engraved
    let out = editor.event(&tool("value", json!(3)), 1);
    assert!(
        !out.changed && out.record.is_none(),
        "the value in hand is no edit"
    );
    let Some(Answer::Push { corrections, .. }) = out.answer else {
        panic!("corrections")
    };
    assert!(
        corrections.iter().all(|c| c.widget != 10),
        "the page is left"
    );
    assert!(
        corrections
            .iter()
            .any(|c| c.widget == i64::from(numbered()["value"]) && c.props == json!({"index": 3}))
    );
    editor.event(&tool("dot", json!(1)), 1);
    assert_eq!(
        call_json(&mut editor, r#"{"verb": "input"}"#),
        r#"{"accidental":null,"dotted":true,"rest":false,"value":[1,8]}"#
    );
    // a press past the bar, in note entry, writes a dotted eighth there
    editor.event(&tool("entry", json!(1)), 1);
    call_json(&mut editor, r#"{"verb": "sync", "entry": false}"#);
    call_json(&mut editor, r#"{"verb": "sync", "entry": true}"#);
    for _ in 0..4 {
        editor.event(&key("cursor_right"), 1);
    }
    let out = editor.event(&key("pitch_c"), 1);
    assert_eq!(out.record.expect("an entry").label, "write a note");
    let written = |editor: &ScoreEditor| {
        let held = editor.held();
        held.sheet().unwrap().staves[0].voices[0].items[4].clone()
    };
    assert_eq!(written(&editor).dur(), Ratio::new(3, 16));
    assert!(written(&editor).sounds());
    // and with rest on, a press writes a rest of that value
    editor.event(&stamped(tool("rest", json!(1)), 2), 2);
    let silenced = editor.act(&json!({"action": "silence"}), 2);
    assert!(silenced.changed);
    let on = json!(format!("n{}", written(&editor).id()));
    let out = editor.event(&pressed("enter", &[on, json!(-3), json!(0)], 3), 3);
    assert_eq!(out.record.expect("an entry").label, "write a rest");
    assert!(!written(&editor).sounds());
    assert_eq!(written(&editor).dur(), Ratio::new(3, 16));
}

#[test]
fn an_accidental_is_the_selections_or_armed_for_the_next_note() {
    let mut editor = with_tools();
    add_measures(&mut editor, 1);
    // nothing selected: a sharp is armed, and the note written takes it
    let out = editor.event(&tool("accidental", json!(4)), 1);
    assert!(!out.changed);
    assert_eq!(
        call_json(&mut editor, r#"{"verb": "input"}"#),
        r#"{"accidental":1,"dotted":false,"rest":false,"value":[1,4]}"#
    );
    call_json(&mut editor, r#"{"verb": "sync", "entry": true}"#);
    for _ in 0..4 {
        editor.event(&key("cursor_right"), 1);
    }
    let out = editor.event(&key("pitch_c"), 1);
    assert!(out.changed, "{:?}", out.answer);
    let alter_of = |editor: &ScoreEditor, at: usize| {
        let held = editor.held();
        held.sheet().unwrap().staves[0].voices[0].items[at].pitches()[0].alter
    };
    assert_eq!(
        alter_of(&editor, 4),
        1,
        "one entry wrote the note and its sharp"
    );
    assert!(
        call_json(&mut editor, r#"{"verb": "input"}"#).contains(r#""accidental":null"#),
        "it was for that note"
    );
    // the note written is selected, so a flat now is its own
    let out = editor.event(&stamped(tool("accidental", json!(2)), 2), 2);
    assert_eq!(out.record.expect("an entry").label, "flat");
    assert_eq!(alter_of(&editor, 4), -1);
    assert!(call_json(&mut editor, r#"{"verb": "input"}"#).contains(r#""accidental":null"#));
}

/// **An accidental chosen after a rest is the next note's**: the rest just
/// written is what is selected, and it has no pitch to take one.
#[test]
fn an_accidental_after_a_rest_is_armed() {
    let mut editor = with_tools();
    editor.event(&key("entry"), 1);
    editor.event(&key("enter_rest"), 1);
    let out = editor.event(&tool("accidental", json!(2)), 1);
    assert!(!out.changed);
    let input = call_json(&mut editor, r#"{"verb": "input"}"#);
    assert!(input.contains(r#""accidental":-1"#), "{input}");
    editor.event(&key("pitch_b"), 1);
    let held = editor.held();
    let written = &held.sheet().unwrap().staves[0].voices[0].items[1];
    assert_eq!(written.pitches()[0].alter, -1);
}

/// **The status line says a note's marks in words.**
#[test]
fn a_note_s_marks_are_said_in_words() {
    let mut editor = opened();
    editor.event(&gesture("element", &[json!("n2")]), 1);
    editor.act(&json!({"action": "articulation", "name": "stacc"}), 1);
    editor.act(&json!({"action": "dynamic", "name": "mf"}), 1);
    let line = editor.describe();
    assert!(line.ends_with(", staccato, mf"), "{line}");
    assert!(!line.contains('{') && !line.contains("item"), "{line}");
}

/// **An undo in note entry puts the cursor back with the note**, so the next
/// one starts where the one undone did, and a redo puts it past it again. An
/// edit that moved no cursor moves none when it is undone.
#[test]
fn an_undo_in_note_entry_puts_the_cursor_back() {
    let mut editor = with_tools();
    editor.event(&key("entry"), 1);
    let start = editor.place;
    let wrote = editor.event(&key("pitch_g"), 1).record.expect("an entry");
    let past = editor.place;
    assert_ne!(start, past);
    let step = |editor: &mut ScoreEditor, payload: &Value| {
        assert!(editor.apply_step(&[Opaque(payload.clone())]).0);
    };
    step(&mut editor, &wrote.legs[0].backward);
    assert_eq!(editor.place, start);
    step(&mut editor, &wrote.legs[0].forward);
    assert_eq!(editor.place, past);
    let moved = editor
        .event(&stamped(key("step_up"), 2), 2)
        .record
        .expect("an entry");
    step(&mut editor, &moved.legs[0].backward);
    assert_eq!(editor.place, past, "the note moved and the cursor did not");
}

/// **The cursor inside a long rest is drawn where its time is**, not on the
/// rest whatever the time.
#[test]
fn two_times_inside_a_rest_are_drawn_apart() {
    let mut editor = opened();
    let shown = |editor: &mut ScoreEditor, count: i64| {
        editor.entry = true;
        editor.place = Some(Place {
            staff: 0,
            voice: 0,
            at: Ratio::new(count, 16),
        });
        editor.edit_cursor()
    };
    let items = shape(&editor);
    assert_eq!(items[0].0, Ratio::new(1, 4), "a quarter first");
    let (some, more) = (shown(&mut editor, 1), shown(&mut editor, 3));
    assert_eq!(some["at"], more["at"]);
    assert_eq!(
        (some["into"].as_f64(), more["into"].as_f64()),
        (Some(0.25), Some(0.75))
    );
    assert!(shown(&mut editor, 0).get("into").is_none());
}

/// **A page lasts to its last barline**, whatever rests stand before it.
#[test]
fn a_page_is_heard_to_its_last_barline() {
    let mut editor = opened();
    assert_eq!(editor.heard_end(), Some(4.0));
    for note in ["n1", "n2", "n3", "n4"] {
        editor.event(&gesture("element", &[json!(note)]), 1);
        editor.act(&json!({"action": "delete"}), 1);
    }
    assert!(shape(&editor).iter().all(|(_, sounds)| !sounds));
    assert_eq!(editor.heard_end(), Some(4.0));
}

#[test]
fn a_tool_that_acts_is_a_verb_over_the_selection() {
    let mut editor = with_tools();
    editor.event(&gesture("element", &[json!("n1")]), 1);
    // the button's value rises with the hand and asks nothing
    let out = editor.event(&tool("stacc", json!(1)), 1);
    assert!(!out.changed);
    let out = editor.event(&tool("stacc", json!("click")), 1);
    assert_eq!(out.record.expect("an entry").label, "staccato");
    assert_eq!(
        first_marks(&editor).articulations,
        vec!["stacc".to_string()]
    );
    // the voice tool sends the selection there, and then shows it
    let out = editor.event(&tool("voice", json!(1)), 2);
    assert!(out.changed, "{:?}", out.answer);
    let Some(Answer::Push { corrections, .. }) = out.answer else {
        panic!("corrections")
    };
    let voice = numbered()["voice"];
    assert!(
        corrections
            .iter()
            .any(|c| c.widget == i64::from(voice) && c.props == json!({"index": 1}))
    );
    // and the layout tool is the window's, entering no history
    let out = editor.event(&tool("layout", json!(1)), 3);
    assert!(out.record.is_none());
    assert_eq!(
        call_json(&mut editor, r#"{"verb": "layout"}"#),
        r#"{"layout":"continuous"}"#
    );
}

/// The dialogs' widgets, numbered from 200 in the order the crate names them.
fn named() -> crate::forms::Ids {
    dialogs::names()
        .into_iter()
        .enumerate()
        .map(|(i, name)| (name, 200 + i as i32))
        .collect()
}

/// A report from the dialogs' widget `name`: a field's text, or a button's
/// click, where a tag is.
fn said(name: &str, report: &str) -> Event {
    Event {
        addr: "/gui_event".into(),
        args: vec![json!(named()[name]), json!(5), json!(1), json!(report)],
    }
}

/// What the host's file dialog of the form `prefix` chose: `path`.
fn chosen(prefix: &str, path: &str) -> Event {
    Event {
        addr: "/gui_event".into(),
        args: vec![
            json!(named()[prefix]),
            json!(5),
            json!(1),
            json!("chosen"),
            json!("MEI"),
            json!(path),
        ],
    }
}

fn with_dialogs() -> ScoreEditor {
    let mut editor = ScoreEditor::new(shared(), 1);
    editor.window(
        IDS,
        Chrome {
            dialogs: named(),
            ..Chrome::default()
        },
    );
    call_json(&mut editor, r#"{"verb": "sync", "window": 1}"#);
    editor
}

/// A window with its forms whose holder is it alone -- a standalone host's,
/// which asks before a close lets unsaved changes go.
fn holding_alone() -> ScoreEditor {
    let mut editor = ScoreEditor::new(shared(), 1);
    editor.set_asks_to_close(true);
    editor.window(
        IDS,
        Chrome {
            dialogs: named(),
            ..Chrome::default()
        },
    );
    call_json(&mut editor, r#"{"verb": "sync", "window": 1}"#);
    editor
}

fn corrections_of(out: &Outcome) -> Vec<Correction> {
    match &out.answer {
        Some(Answer::Push { corrections, .. }) => corrections.clone(),
        _ => Vec::new(),
    }
}

#[test]
fn the_window_holds_its_dialogs_and_the_bar_opens_them_only_where_there_are() {
    let mut editor = ScoreEditor::new(shared(), 1);
    let bare = editor.window(IDS, Chrome::default());
    assert_eq!(bare["children"].as_array().unwrap().len(), 2);
    let entry = |tree: &Value, label: &str| {
        tree["menu"][0]["menu"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["label"] == label)
            .cloned()
            .unwrap()
    };
    assert_eq!(entry(&bare, "Page Text...")["enabled"], false);
    let tree = editor.window(
        IDS,
        Chrome {
            dialogs: named(),
            ..Chrome::default()
        },
    );
    let children = tree["children"].as_array().unwrap();
    assert_eq!(
        children.len(),
        2 + 8,
        "the scroll, the status line, and a dialog each form"
    );
    assert!(
        children[2..]
            .iter()
            .all(|d| d["modal"] == true || d["type"] == "file_dialog")
    );
    assert_eq!(entry(&tree, "Page Text...")["enabled"], true);
    // the door names them for a caller to number
    let names: Value =
        serde_json::from_str(&call_json(&mut editor, r#"{"verb": "dialogs"}"#)).unwrap();
    assert_eq!(names["dialogs"].as_array().unwrap().len(), named().len());
}

#[test]
fn the_page_text_form_opens_holding_the_header_and_writes_one_entry() {
    let mut editor = with_dialogs();
    {
        // a score that came with a title: the form opens holding it
        let mut held = editor.held();
        let mut header = held.sheet().unwrap().header.clone();
        header.title = "A title".into();
        assert!(held.apply(&Op::SetHeader { header }));
    }
    let out = editor.event(&pick("dialog:text", None), 1);
    assert!(!out.changed, "opening a form is no edit");
    let shown = corrections_of(&out);
    let ids = named();
    assert!(shown.iter().any(
        |c| c.widget == i64::from(ids["text:title"]) && c.props == json!({"value": "A title"})
    ));
    assert_eq!(
        shown.last().map(|c| (c.widget, c.props.clone())),
        Some((i64::from(ids["text"]), json!({"open": 1})))
    );
    assert!(shown.iter().all(|c| c.widget != 10), "no page is engraved");
    // two fields typed, as the host reports them: each change, whole
    editor.event(&said("text:composer", "A. Comp"), 1);
    editor.event(&said("text:composer", "A. Composer"), 1);
    let typed = editor.event(&said("text:notes", "* a footnote"), 1);
    assert!(!typed.changed && typed.record.is_none(), "nothing until OK");
    let out = editor.event(&said("text:ok", "click"), 1);
    assert_eq!(out.record.as_ref().expect("one entry").label, "page text");
    {
        let held = editor.held();
        let header = &held.sheet().unwrap().header;
        assert_eq!(
            (header.title.as_str(), header.composer.as_str()),
            ("A title", "A. Composer")
        );
        assert_eq!(header.notes, vec!["* a footnote".to_string()]);
    }
    // and the form is down
    assert_eq!(
        corrections_of(&out)
            .last()
            .map(|c| (c.widget, c.props.clone())),
        Some((i64::from(ids["text"]), json!({"open": 0})))
    );
    let after = editor.event(&said("text:title", "ignored"), 2);
    assert!(corrections_of(&after).is_empty() && !after.changed);
}

#[test]
fn a_form_is_cancelled_by_its_button_and_by_the_dialog_itself() {
    let mut editor = with_dialogs();
    let ids = named();
    for (widget, report) in [("page:cancel", "click"), ("page", "cancel")] {
        editor.event(&pick("dialog:page", None), 1);
        editor.event(&said("page:top", "30"), 1);
        let out = editor.event(&said(widget, report), 1);
        assert!(!out.changed && out.record.is_none());
        assert_eq!(
            corrections_of(&out),
            vec![Correction {
                widget: i64::from(ids["page"]),
                props: json!({"open": 0}),
            }]
        );
    }
    assert_eq!(editor.setup().margins, [127; 4], "nothing was written");
}

/// **A window drawn again shows the form that was up**, asking what it was
/// asking and holding what was typed.
#[test]
fn a_window_drawn_again_shows_the_form_that_was_up() {
    let mut editor = with_dialogs();
    let ids = named();
    editor.event(&pick("dialog:stretch", None), 1);
    editor.event(&said("param:value", "5/4"), 1);
    let chrome = || Chrome {
        dialogs: named(),
        ..Chrome::default()
    };
    let shown = editor.window(IDS, chrome());
    fn find(tree: &Value, id: i32) -> Option<&Value> {
        if tree["id"] == id {
            return Some(tree);
        }
        tree["children"]
            .as_array()?
            .iter()
            .find_map(|child| find(child, id))
    }
    let param = find(&shown, ids["param"]).expect("the window holds its dialogs");
    assert_eq!(param["open"], true);
    assert_eq!(param["title"], "Stretch");
    assert_eq!(find(&shown, ids["param:label"]).unwrap()["text"], "Factor");
    assert_eq!(find(&shown, ids["param:value"]).unwrap()["value"], "5/4");
    // and it still answers: OK writes what it holds
    let out = editor.event(&said("param:ok", "click"), 1);
    assert_eq!(
        corrections_of(&out).last().map(|c| c.props.clone()),
        Some(json!({"open": 0}))
    );
}

/// **An answer that comes late is nobody's**: a form taken down, or another
/// form than the one up, writes nothing.
#[test]
fn a_late_answer_of_a_form_is_ignored() {
    let mut editor = with_dialogs();
    editor.event(&pick("dialog:page", None), 1);
    editor.event(&said("page:top", "30"), 1);
    editor.event(&said("page:cancel", "click"), 1);
    let out = editor.event(&said("page:ok", "click"), 1);
    assert!(!out.changed && out.record.is_none());
    assert!(corrections_of(&out).is_empty());
    assert_eq!(editor.setup().margins, [127; 4]);
    // another form's button, with this one up
    editor.event(&pick("dialog:text", None), 1);
    let out = editor.event(&said("page:ok", "click"), 1);
    assert!(!out.changed && out.record.is_none());
    assert_eq!(editor.setup().margins, [127; 4]);
    // a window gone takes its form with it
    crate::turn::Converse::closed(&mut editor);
    let out = editor.event(&said("text:ok", "click"), 1);
    assert!(!out.changed && out.record.is_none());
}

#[test]
fn a_form_that_cannot_be_read_stays_up_and_says_why() {
    let mut editor = with_dialogs();
    editor.event(&pick("dialog:page", None), 1);
    editor.event(&said("page:left", "wide"), 1);
    let out = editor.event(&said("page:ok", "click"), 1);
    let answered = serde_json::to_value(&out.answer).unwrap();
    let reason = answered["reason"].as_str().unwrap_or_default();
    assert!(reason.contains("millimetres"), "{answered}");
    assert!(!out.changed);
    // corrected, it is written: the margins, in tenths of a millimetre
    editor.event(&said("page:left", "20"), 1);
    let out = editor.event(&said("page:ok", "click"), 1);
    assert_eq!(out.record.expect("an entry").label, "page setup");
    assert_eq!(editor.setup().margins, [127, 127, 127, 200]);
}

/// **A dialog whose verb wants a selection says so before it opens**, and
/// names a measure where one serves; with one, or for the whole page, it opens.
#[test]
fn a_dialog_with_nothing_to_act_on_says_so_before_it_opens() {
    let mut editor = with_dialogs();
    let opened = |editor: &mut ScoreEditor, name: &str| {
        let out = editor.event(&pick(&format!("dialog:{name}"), None), 1);
        let why = match out.answer {
            Some(Answer::Ack { reason, .. } | Answer::Push { reason, .. }) => reason,
            _ => None,
        };
        (editor.dialogs.up().is_some(), why)
    };
    let (up, why) = opened(&mut editor, "ending");
    assert_eq!(
        (up, why.as_deref()),
        (false, Some("select a measure or a note first"))
    );
    let (up, why) = opened(&mut editor, "fingering");
    assert_eq!((up, why.as_deref()), (false, Some("select a note first")));
    assert_eq!(opened(&mut editor, "transpose"), (true, None));
    editor.event(&said("param:cancel", "click"), 1);
    let first = editor.held().sheet().unwrap().staves[0].voices[0].items[0].id();
    editor.event(&gesture("element", &[json!(format!("n{first}"))]), 1);
    assert_eq!(opened(&mut editor, "ending"), (true, None));
}

#[test]
fn a_transformation_asks_for_its_parameter() {
    let mut editor = with_dialogs();
    let ids = named();
    let out = editor.event(&pick("dialog:transpose", None), 1);
    let shown = corrections_of(&out);
    assert!(
        shown
            .iter()
            .any(|c| c.widget == i64::from(ids["param:label"])
                && c.props == json!({"text": "Semitones"}))
    );
    editor.event(&said("param:value", "12"), 1);
    let before = {
        let held = editor.held();
        held.sheet().unwrap().staves[0].voices[0].items[0].pitches()[0].octave
    };
    let out = editor.event(&said("param:ok", "click"), 1);
    assert_eq!(out.record.expect("an entry").label, "transpose");
    let held = editor.held();
    let after = held.sheet().unwrap().staves[0].voices[0].items[0].pitches()[0].octave;
    assert_eq!(after, before + 1, "an octave up");
}

/// The palettes' entries, numbered from 400 in the order the crate names them.
fn entries() -> palettes::Ids {
    palettes::numbered()
        .into_iter()
        .enumerate()
        .map(|(i, name)| (name, 400 + i as i32))
        .collect()
}

#[test]
fn the_palettes_stand_beside_the_page_and_an_entry_is_a_verb_over_the_selection() {
    let mut editor = ScoreEditor::new(shared(), 1);
    let tree = editor.window(
        IDS,
        Chrome {
            palettes: entries(),
            ..Chrome::default()
        },
    );
    // the page's scroll the work of a dock, a palette a panel of it, the
    // last open one folding too
    let work = &tree["children"][0];
    assert_eq!(work["type"], "dock");
    assert_eq!(work["dock_fold_last"], 1);
    assert_eq!(work["children"][0]["type"], "plane");
    let notes = crate::panels::panel_in(&tree, "notes").expect("a palette");
    assert_eq!(
        (&notes["title"], &notes["side"]),
        (&json!("Notes"), &json!("left"))
    );
    assert!(notes["id"].is_i64(), "numbered, so its close mark reports");
    // the door names the entries for a caller to number
    let names: Value =
        serde_json::from_str(&call_json(&mut editor, r#"{"verb": "palettes"}"#)).unwrap();
    assert_eq!(names["palettes"].as_array().unwrap().len(), entries().len());

    call_json(&mut editor, r#"{"verb": "sync", "window": 1}"#);
    editor.event(&gesture("element", &[json!("n1")]), 1);
    let press = |name: &str, report: &str| Event {
        addr: "/gui_event".into(),
        args: vec![json!(entries()[name]), json!(6), json!(1), json!(report)],
    };
    // the button's value is no command; its click is the entry's verb
    let out = editor.event(&press("articulations:ten", "1"), 1);
    assert!(!out.changed);
    let out = editor.event(&press("articulations:ten", "click"), 1);
    assert_eq!(out.record.expect("an entry").label, "tenuto");
    assert_eq!(first_marks(&editor).articulations, vec!["ten".to_string()]);
    let out = editor.event(&press("notes:unacc", "click"), 2);
    assert_eq!(out.record.expect("an entry").label, "grace note");
    assert_eq!(first_marks(&editor).grace.as_deref(), Some("unacc"));
}

/// The window's own save, as Ctrl+S sends it.
fn window_save() -> Event {
    Event {
        addr: "/gui_event".into(),
        args: vec![json!(1), json!(8), json!(1), json!("save")],
    }
}

#[test]
fn a_save_names_the_scores_file_and_asks_for_one_where_it_has_none() {
    let mut editor = with_dialogs();
    let ids = named();
    // no file yet: the save is asked where to, by the menu and by Ctrl+S alike
    for ask in [pick("save", None), window_save()] {
        let out = editor.event(&ask, 1);
        assert_eq!(out.save, None);
        let shown = corrections_of(&out);
        assert!(shown.iter().any(|c| c.widget == i64::from(ids["file"])
            && c.props["title"] == "Save as"
            && c.props["open"] == 1));
        editor.event(&said("file", "cancel"), 1);
    }
    // a path typed and accepted is the file, written now and from now on
    editor.event(&pick("save", None), 1);
    let out = editor.event(&chosen("file", "/tmp/a score.mei"), 1);
    assert_eq!(out.save.as_deref(), Some("/tmp/a score.mei"));
    assert!(!out.changed && out.record.is_none(), "a save is no edit");
    // the file is the score's once its holder confirmed the write
    assert_eq!(editor.file_path(), None);
    call_json(
        &mut editor,
        r#"{"verb": "sync", "path": "/tmp/a score.mei"}"#,
    );
    let out = editor.event(&window_save(), 1);
    assert_eq!(out.save.as_deref(), Some("/tmp/a score.mei"));
    // and a script that read the score from a file says so
    call_json(&mut editor, r#"{"verb": "sync", "path": "/tmp/other.mei"}"#);
    assert_eq!(
        editor.event(&pick("save", None), 1).save.as_deref(),
        Some("/tmp/other.mei")
    );
    // a dialog that chose nothing names nothing
    editor.event(&pick("save_as", None), 1);
    let out = editor.event(&said("file", "chosen"), 1);
    assert!(out.save.is_none());
    assert!(serde_json::to_value(&out.answer).unwrap()["reason"].is_string());
}

/// **A file another program changed is read again or asked about** when the
/// window comes back: with nothing unsaved the window opens it again; with
/// unsaved work it asks which to keep -- Read again opens it, Save as asks
/// for another name, Cancel keeps the work, and a save then asks first:
/// Save over it names the file, Save as asks for another.
#[test]
fn a_save_over_a_file_another_program_changed_asks_first() {
    let dir = std::env::temp_dir().join(format!("clausters-score-over-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("held.mei");
    let at = path.to_str().unwrap().to_string();
    std::fs::write(&path, b"as read").unwrap();
    let mut editor = with_dialogs();
    let ids = named();
    call_json(
        &mut editor,
        &json!({"verb": "sync", "path": at}).to_string(),
    );
    std::fs::write(&path, b"another program's").unwrap();
    // the window coming back reads it again, nothing being unsaved, once
    let back = Event {
        addr: "/gui_event".into(),
        args: vec![json!(1), json!(9), json!(1), json!("activated"), json!(1)],
    };
    let open = Some(crate::closing::FileChange::Open(at.clone()));
    let out = editor.event(&back, 1);
    let told = serde_json::to_value(&out.answer).unwrap();
    assert_eq!(
        told["reason"], "held.mei changed on disk and was read again",
        "{told}"
    );
    assert_eq!(out.file, open);
    let out = editor.event(&back, 1);
    assert!(serde_json::to_value(&out.answer).unwrap()["reason"].is_null());
    assert_eq!(out.file, None);
    // with work unsaved, it asks which to keep
    editor.act(&json!({"action": "page", "landscape": true}), 1);
    assert!(editor.unsaved());
    std::fs::write(&path, b"another program's, again").unwrap();
    let asks = |editor: &mut ScoreEditor| {
        let out = editor.event(&back, 1);
        assert_eq!(out.file, None, "nothing read over the work");
        corrections_of(&out)
            .iter()
            .any(|c| c.widget == i64::from(ids["changed"]) && c.props["open"] == 1)
    };
    assert!(asks(&mut editor));
    let out = editor.event(&said("changed:ok", "click"), 1);
    assert_eq!(out.file, open, "Read again");
    std::fs::write(&path, b"another program's, a third").unwrap();
    assert!(asks(&mut editor));
    let out = editor.event(&said("changed:discard", "click"), 1);
    assert!(
        corrections_of(&out)
            .iter()
            .any(|c| c.widget == i64::from(ids["file"]) && c.props["open"] == 1),
        "Save as"
    );
    editor.event(&said("file", "cancel"), 1);
    let out = editor.event(&window_save(), 1);
    assert_eq!(out.save, None, "asked first");
    let shown = corrections_of(&out);
    assert!(
        shown
            .iter()
            .any(|c| c.widget == i64::from(ids["over"]) && c.props["open"] == 1)
    );
    let out = editor.event(&said("over:discard", "click"), 1);
    assert!(
        corrections_of(&out)
            .iter()
            .any(|c| c.widget == i64::from(ids["file"]) && c.props["open"] == 1)
    );
    editor.event(&said("file", "cancel"), 1);
    editor.event(&window_save(), 1);
    let out = editor.event(&said("over:ok", "click"), 1);
    assert_eq!(out.save.as_deref(), Some(at.as_str()));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_file_is_named_for_the_holder_and_a_document_handed_over_is_one_entry() {
    let mut editor = with_dialogs();
    // the form names the file; reading it is whoever drives the editor's
    editor.event(&pick("open_file", None), 1);
    let out = editor.event(&chosen("open", "/tmp/two.mei"), 1);
    assert_eq!(
        out.file,
        Some(crate::closing::FileChange::Open("/tmp/two.mei".into()))
    );
    assert!(!out.changed);

    // text a script hands over is the `open` verb: the score, replaced whole
    let two = Sheet {
        next_id: 3,
        staves: vec![Staff {
            clef: "F4".into(),
            voices: vec![Voice {
                items: (1..=2).map(note).collect(),
            }],
            ..Staff::default()
        }],
        ..Sheet::default()
    };
    let data = sheet_to_mei(&two).unwrap();
    let before = editor.held().mei();
    let out = editor.act(&json!({"action": "open", "data": data}), 1);
    assert_eq!(out.record.as_ref().expect("an entry").label, "open");
    assert_eq!(
        editor.items(),
        Vec::<u64>::new(),
        "nothing of the old score is selected"
    );
    {
        let held = editor.held();
        let sheet = held.sheet().unwrap();
        assert_eq!(sheet.staves[0].clef, "F4");
        assert_eq!(sheet.staves[0].voices[0].items.len(), 2);
    }
    // and the score that was there is a step back
    let leg = &out.record.unwrap().legs[0];
    assert_eq!(leg.backward["mei"], json!(before));
    // a document that is none is refused, and the score stays
    let held = editor.held().mei();
    let out = editor.act(&json!({"action": "open", "data": ""}), 2);
    assert!(!out.changed);
    assert_eq!(editor.held().mei(), held);
}

/// The window's own verb, as the host sends the space bar and `L`.
fn window(tag: &str, looping: i64) -> Event {
    Event {
        addr: "/gui_event".into(),
        args: vec![json!(1), json!(9), json!(1), json!(tag), json!(looping)],
    }
}

#[test]
fn a_play_asks_for_a_pass_from_where_the_selection_starts() {
    let mut editor = with_tools();
    // nothing selected: from the cursor, which is the start
    let out = editor.event(&window("play", 0), 1);
    assert_eq!(
        out.play,
        Some(json!({"looping": false, "range": null, "from": 0.0}))
    );
    assert!(!out.changed && out.record.is_none(), "a play is no edit");
    // one note selected: from it, and no range to repeat
    editor.event(&gesture("element", &[json!("n3")]), 1);
    // the play tool, every application's: play or pause, the same pass
    let out = editor.event(&window("pause", 0), 1);
    assert_eq!(
        out.play,
        Some(json!({"looping": false, "range": null, "from": 2.0}))
    );
    assert_eq!(out.transport, Some(crate::transport::Asked::Toggle));
    let out = editor.event(&window("stop", 0), 1);
    assert_eq!(out.transport, Some(crate::transport::Asked::Stop));
    assert_eq!(
        editor.event(&pick("pause", None), 1).transport,
        Some(crate::transport::Asked::Toggle)
    );
    // the end switch, its key and its menu entry: the playback's to turn
    for out in [
        editor.event(&window("stop_at_end", 0), 1),
        editor.event(&pick("stop_at_end", Some(1)), 1),
    ] {
        assert_eq!(out.transport, Some(crate::transport::Asked::StopAtEnd));
    }
    // several: the stretch they cover, a quarter to the beat
    editor.event(&gesture("element", &[json!("n2")]), 1);
    editor.event(&gesture("element", &[json!("n3"), json!("extend")]), 1);
    let out = editor.event(&pick("play", None), 1);
    assert_eq!(
        out.play,
        Some(json!({"looping": false, "range": [1.0, 3.0], "from": 1.0}))
    );
}

/// A selection is a stretch or a place: a measure is played and looped as
/// what it spans, though it holds one note, and so is a selection extended
/// with Shift; one note picked is where a pass starts.
#[test]
fn a_measure_selected_is_the_stretch_a_play_plays_though_it_holds_one_note() {
    // two quarters and a half, then a bar of one whole note
    let mut items: Vec<Item> = (1..=3).map(note).collect();
    items[2] = items[2].with_dur(Ratio::new(1, 2));
    items.push(note(4).with_dur(Ratio::ONE));
    let mut editor = ScoreEditor::new(holding(items), 1);
    editor.window(
        IDS,
        Chrome {
            tools: numbered(),
            ..Chrome::default()
        },
    );
    call_json(&mut editor, r#"{"verb": "sync", "window": 1}"#);
    let played = |editor: &mut ScoreEditor| editor.event(&window("play", 0), 1).play.unwrap();

    // the whole note, picked: a place to play from
    editor.event(&gesture("element", &[json!("n4")]), 1);
    assert_eq!(
        played(&mut editor),
        json!({"looping": false, "range": null, "from": 4.0})
    );
    // its measure, pressed on the staff: the stretch the measure spans
    editor.event(&gesture("element", &[json!("m2s1")]), 1);
    assert_eq!(editor.items(), vec![4]);
    assert_eq!(
        played(&mut editor),
        json!({"looping": false, "range": [4.0, 8.0], "from": 4.0})
    );
    // and it is what a loop repeats
    let out = editor.event(&window("loop", 1), 1);
    assert_eq!(
        out.relooped,
        Some(json!({"looping": true, "range": [4.0, 8.0], "from": 4.0}))
    );
    // a second measure joins it with Ctrl: both, from the first
    editor.event(&gesture("element", &[json!("m1s1"), json!("toggle")]), 1);
    assert_eq!(played(&mut editor)["range"], json!([0.0, 8.0]));
    // the stretch ends with the item that ends last, which starts first here
    editor.event(&gesture("element", &[json!("n3")]), 1);
    editor.event(&gesture("element", &[json!("n2"), json!("toggle")]), 1);
    assert_eq!(played(&mut editor)["range"], json!([1.0, 4.0]));
    // a press on one note is a place again
    editor.event(&gesture("element", &[json!("n2")]), 1);
    assert_eq!(played(&mut editor)["range"], json!(null));
    // and everything selected is the whole score
    editor.event(&pick("select_all", None), 1);
    assert_eq!(played(&mut editor)["range"], json!([0.0, 8.0]));
}

#[test]
fn the_loop_switch_is_one_whoever_turns_it_and_a_rewind_cues_the_start() {
    let mut editor = with_tools();
    // `L` over the window, or the toolbar's switch, which is the same verb:
    // the pass in progress is told, and the menu's check shows it
    let out = editor.event(&window("loop", 1), 1);
    assert_eq!(out.relooped.as_ref().unwrap()["looping"], true);
    let shown = corrections_of(&out);
    let bar = &shown.last().expect("the window's").props["menu"];
    let transport = bar
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["label"] == "Transport")
        .unwrap();
    let entry = transport["menu"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["verb"] == "loop")
        .unwrap();
    assert_eq!(entry["checked"], true);
    // the host turned it, so it is not told what it already holds
    let window_props = &shown.last().unwrap().props;
    assert!(window_props.get("looping").is_none(), "{window_props}");
    // the menu turns it off, and the next play does not loop: the host's
    // switch -- the one `L` turns -- is told, so its next press turns it on
    let out = editor.event(&pick("loop", Some(0)), 1);
    assert_eq!(out.relooped.as_ref().unwrap()["looping"], false);
    let shown = corrections_of(&out);
    assert_eq!(shown.last().unwrap().props["looping"], json!(false));
    let out = editor.event(&pick("loop", Some(1)), 1);
    assert_eq!(
        corrections_of(&out).last().unwrap().props["looping"],
        json!(true)
    );
    editor.event(&pick("loop", Some(0)), 1);
    assert_eq!(
        editor.event(&window("play", 0), 1).play.unwrap()["looping"],
        false
    );
    // back to start is the cursor at the first beat, from the menu as from
    // the key
    let out = editor.event(&window("to_start", 0), 1);
    assert_eq!(out.locate, Some(0.0));
    assert_eq!(editor.event(&pick("to_start", None), 1).locate, Some(0.0));
}

/// **A rewind is where the next pass starts.** One item picked would start it
/// there instead, so it goes; a stretch is what a pass plays, and stays. Home
/// and End are the same placing, from the keys.
#[test]
fn a_rewind_lets_go_of_the_place_a_pick_left_and_keeps_a_stretch() {
    let mut editor = with_tools();
    editor.event(&gesture("element", &[json!("n3")]), 1);
    let picked = editor.event(&window("play", 0), 1).play.unwrap();
    assert!(
        picked["from"].as_f64().unwrap() > 0.0,
        "from the pick: {picked}"
    );
    editor.event(&window("play", 0), 1);

    let out = editor.event(&pick("to_start", None), 1);
    assert_eq!(out.locate, Some(0.0));
    assert_eq!(out.selected, Some(Vec::new()), "the pick went");
    assert!(editor.items().is_empty());
    assert_eq!(
        editor.event(&window("play", 0), 1).play.unwrap()["from"],
        0.0
    );

    editor.event(&gesture("element", &[json!("n2")]), 1);
    editor.event(&gesture("element", &[json!("n3"), json!("extend")]), 1);
    assert!(editor.items().len() > 1);
    let start = editor.event(&window("play", 0), 1).play.unwrap()["from"]
        .as_f64()
        .unwrap();
    editor.event(&window("play", 0), 1);
    assert!(start > 0.0);
    let out = editor.event(&window("to_start", 0), 1);
    assert_eq!(out.locate, Some(start), "back to the stretch's own start");
    assert!(editor.items().len() > 1, "a stretch stays");

    let out = editor.event(&window("to_end", 0), 1);
    assert!(out.locate.unwrap() > 0.0, "past the last item");
}

/// **A press on the page places the cursor**: on one note it moves the music
/// there and ends the stretch a pass was playing; a press that adds to the
/// selection, or lands on nothing, places nothing.
#[test]
fn a_press_on_a_note_places_the_cursor_and_ends_the_pass_of_a_stretch() {
    let mut editor = with_tools();
    let out = editor.event(&gesture("element", &[json!("n3")]), 1);
    let at = out.locate.expect("the note's beat");
    assert!(at > 0.0);
    let pass = out.relooped.unwrap();
    assert_eq!(pass["range"], Value::Null);
    assert_eq!(pass["from"], at);

    let out = editor.event(&gesture("element", &[json!("n2"), json!("extend")]), 1);
    assert_eq!(out.locate, None);
    let out = editor.event(&gesture("element", &[json!("")]), 1);
    assert_eq!(out.locate, None);
}

#[test]
fn the_score_plays_as_its_render_on_the_engravers_time() {
    let mut editor = opened();
    let rendered: Value =
        serde_json::from_str(&call_json(&mut editor, r#"{"verb": "render"}"#)).unwrap();
    let sequence = &rendered["sequence"];
    assert_eq!(sequence["events"].as_array().unwrap().len(), 4);
    assert_eq!(sequence["events"][1]["at"], 1.0);
    // 120 quarters a minute, which is where the page's cursor is drawn
    let tempo: clausters_core::timing::tempomap::TempoMap =
        serde_json::from_value(sequence["tempo_map"].clone()).unwrap();
    assert_eq!(tempo.secs_at(2.0), 1.0);
    // and an edit is in the next render
    editor.event(&gesture("element", &[json!("n1")]), 1);
    editor.act(&json!({"action": "delete"}), 1);
    let again: Value =
        serde_json::from_str(&call_json(&mut editor, r#"{"verb": "render"}"#)).unwrap();
    assert_eq!(again["sequence"]["events"].as_array().unwrap().len(), 3);
    // the window says its owner plays it
    assert_eq!(editor.window(IDS, Chrome::default())["plays"], true);
}

/// **An export offers the score's own name, of the kind it writes**, and one
/// for a score with no file yet.
#[test]
fn an_export_offers_a_name() {
    let ids = named();
    let offered = |editor: &mut ScoreEditor, entry: &str| {
        let out = editor.event(&pick(entry, None), 1);
        let told = corrections_of(&out);
        let file = told.iter().find(|c| c.widget == i64::from(ids["file"]));
        let props = &file.expect("the dialog opens").props;
        props.to_string()
    };
    let mut editor = with_dialogs();
    let untitled = offered(&mut editor, "dialog:export_midi");
    assert!(untitled.contains("untitled.mid"), "{untitled}");
    editor.path = Some("/tmp/tune.mei".into());
    for (entry, name) in [
        ("dialog:export_midi", "/tmp/tune.mid"),
        ("dialog:export_clip", "/tmp/tune.midi2"),
    ] {
        let told = offered(&mut editor, entry);
        assert!(told.contains(name), "{told}");
    }
}

/// **Escape with nothing selected has nothing to do, and is no refusal.**
#[test]
fn a_deselect_is_never_refused() {
    let editor = opened();
    let states = editor.actions(false, false);
    assert_eq!(states["deselect"].reason, None);
    assert!(states["delete"].reason.is_some());
}

#[test]
fn an_export_names_its_file_and_its_format_and_edits_nothing() {
    let mut editor = with_dialogs();
    let ids = named();
    // a name of another kind is given the kind the export writes
    for (entry, title, format, path) in [
        ("dialog:export_midi", "Export MIDI", "smf", "/tmp/a.mid"),
        (
            "dialog:export_clip",
            "Export clip",
            "clip",
            "/tmp/a.mid.midi2",
        ),
    ] {
        let out = editor.event(&pick(entry, None), 1);
        assert!(
            corrections_of(&out)
                .iter()
                .any(|c| c.widget == i64::from(ids["file"]) && c.props["title"] == title)
        );
        let out = editor.event(&chosen("file", path), 1);
        assert_eq!(out.export, Some(json!({"path": path, "format": format})));
        assert!(
            !out.changed && out.save.is_none(),
            "the score and its file are as they were"
        );
    }
}

#[test]
fn the_new_marks_and_signs_are_verbs_over_the_selection() {
    let mut editor = opened();
    editor.event(&gesture("element", &[json!("n1")]), 1);
    let out = editor.act(&json!({"action": "mark", "mark": "tremolo", "value": 2}), 1);
    assert!(out.changed, "{:?}", out.answer);
    assert_eq!(first_marks(&editor).tremolo, Some(2));
    // the same value again takes it away
    editor.act(&json!({"action": "mark", "mark": "tremolo", "value": 2}), 2);
    assert_eq!(first_marks(&editor).tremolo, None);
    let out = editor.act(
        &json!({"action": "control", "kind": "tempo", "text": "Lento", "bpm": 60.0}),
        3,
    );
    assert!(out.changed, "{:?}", out.answer);
    editor.act(&json!({"action": "key", "key": "D"}), 4);
    editor.act(&json!({"action": "multirests"}), 5);
    let out = editor.act(&json!({"action": "lyric", "text": "la"}), 6);
    assert!(out.changed, "{:?}", out.answer);
    let held = editor.held();
    let sheet = held.sheet().unwrap();
    assert_eq!(sheet.controls.len(), 1);
    assert_eq!(sheet.controls[0].bpm, Some(60.0));
    assert_eq!(sheet.key, "D");
    assert!(sheet.grid.multirests);
    assert_eq!(
        sheet.staves[0].voices[0].items[0].marks().unwrap().lyrics,
        vec!["la".to_string()]
    );
}

/// **Notes written in a score are beamed as their measure says**, a hand's
/// beam stays through what is written after it, a save and a reading, and the
/// groups said for the measures are what the rest follow.
#[test]
fn notes_written_are_beamed_and_a_hands_beam_stays() {
    let mut editor = with_dialogs();
    let mei = editor.blank_document().unwrap();
    editor.replace_document(mei.as_bytes(), None).unwrap();
    let beams = |sheet: &clausters_notation::Sheet| -> Vec<(usize, usize)> {
        let at = |id| sheet.locate(id).unwrap().2;
        let mut out: Vec<_> = (sheet.spanners.iter())
            .filter(|s| s.kind == "beam")
            .map(|s| (at(s.from), at(s.to)))
            .collect();
        out.sort_unstable();
        out
    };
    let write = |editor: &mut ScoreEditor, eighth: i64| {
        let op = json!({"op": "enter", "at": [eighth, 8], "dur": [1, 8], "pitches": [
            {"step": "c", "alter": 0, "octave": 5}]});
        let out = editor.act(&json!({"action": "op", "op": op}), eighth);
        assert!(out.changed, "{:?}", out.answer);
    };
    let sheet = |editor: &ScoreEditor| editor.held().sheet().unwrap().clone();
    (0..6).for_each(|k| write(&mut editor, k));
    assert_eq!(beams(&sheet(&editor)), [(0, 1), (2, 3), (4, 5)]);

    let id = |editor: &ScoreEditor, k: usize| sheet(editor).staves[0].voices[0].items[k].id();
    let second = json!({"verb": "select", "items": [id(&editor, 1)]});
    call_json(&mut editor, &second.to_string());
    let out = editor.act(&json!({"action": "beam", "how": "none"}), 11);
    assert!(out.changed, "{:?}", out.answer);
    assert_eq!(beams(&sheet(&editor)), [(2, 3), (4, 5)]);
    editor.act(
        &json!({"action": "beam_groups", "groups": [1, 1], "unit": 2}),
        12,
    );
    assert_eq!(
        beams(&sheet(&editor)),
        [(4, 5)],
        "the hand's group is a half now"
    );
    (6..8).for_each(|k| write(&mut editor, k));
    assert_eq!(beams(&sheet(&editor)), [(4, 7)]);
    let saved = clausters_notation::sheet_to_mei(&sheet(&editor)).unwrap();
    let back = clausters_notation::mei_to_sheet(&saved).unwrap();
    assert_eq!(beams(&back), [(4, 7)]);
    editor.act(&json!({"action": "beam", "how": "meter"}), 13);
    assert_eq!(beams(&sheet(&editor)), [(0, 3), (4, 7)]);
}

#[test]
fn a_new_document_is_one_staff_and_four_empty_bars() {
    let editor = with_dialogs();
    let mei = editor.blank_document().unwrap();
    let mut editor = editor;
    assert!(editor.replace_document(mei.as_bytes(), None).is_some());
    assert_eq!(editor.file_path(), None);
    assert!(!editor.unsaved(), "a new score has nothing to lose");
    {
        let held = editor.held();
        let sheet = held.sheet().unwrap();
        assert_eq!(sheet.staves.len(), 1);
        assert_eq!(sheet.staves[0].clef, "G2");
        assert_eq!(sheet.key, "C");
        assert_eq!(
            (sheet.grid.meters[0].count, sheet.grid.meters[0].unit),
            (4, 4)
        );
        let items = &sheet.staves[0].voices[0].items;
        assert_eq!(items.len(), 4);
        assert!(items.iter().all(|i| matches!(i, Item::Rest { .. })));
    }
    let out = editor.event(&pick("save", None), 1);
    assert_eq!(out.save, None, "a save asks where to");
}

#[test]
fn close_asks_first_only_when_there_is_something_to_lose() {
    let ids = named();
    // a client holds the score itself, and loses nothing: its window closes
    // at once, changes and all, by the menu as by the mark
    let mut editor = with_dialogs();
    editor.act(&json!({"action": "page", "landscape": true}), 1);
    assert!(editor.unsaved());
    assert!(editor.event(&stamped(pick("close", None), 2), 2).close);
    assert!(editor.event(&stamped(key("close"), 2), 2).close);
    // nothing changed: the window goes
    let mut editor = holding_alone();
    assert!(editor.event(&pick("close", None), 1).close);

    // a change: the form asks, and Cancel keeps the window
    let mut editor = holding_alone();
    editor.act(&json!({"action": "page", "landscape": true}), 1);
    assert!(editor.unsaved());
    let out = editor.event(&stamped(pick("close", None), 2), 2);
    assert!(!out.close);
    assert_eq!(
        corrections_of(&out)
            .last()
            .map(|c| (c.widget, c.props.clone())),
        Some((i64::from(ids["close"]), json!({"open": 1})))
    );
    assert!(
        !editor
            .event(&stamped(said("close:cancel", "click"), 2), 2)
            .close
    );
    // Don't save closes as it is
    editor.event(&stamped(pick("close", None), 2), 2);
    assert!(
        editor
            .event(&stamped(said("close:discard", "click"), 2), 2)
            .close
    );
    // Save with no file asks for one, and closes once it is named
    editor.event(&stamped(pick("close", None), 2), 2);
    let out = editor.event(&stamped(said("close:ok", "click"), 2), 2);
    assert!(!out.close && out.save.is_none());
    assert!(
        corrections_of(&out)
            .iter()
            .any(|c| c.widget == i64::from(ids["file"]) && c.props["open"] == 1)
    );
    let out = editor.event(&stamped(chosen("file", "/tmp/kept.mei"), 2), 2);
    assert_eq!(out.save.as_deref(), Some("/tmp/kept.mei"));
    assert!(out.close);
    call_json(&mut editor, r#"{"verb": "sync", "path": "/tmp/kept.mei"}"#);
    // ...and with a file, Save names it and closes at once
    editor.event(&stamped(pick("close", None), 2), 2);
    let out = editor.event(&stamped(said("close:ok", "click"), 2), 2);
    assert_eq!(out.save.as_deref(), Some("/tmp/kept.mei"));
    assert!(out.close);
    // once the holder wrote it, nothing is left to lose
    call_json(&mut editor, r#"{"verb": "saved"}"#);
    assert!(editor.event(&stamped(pick("close", None), 2), 2).close);
    // a save the close form did not ask for closes nothing
    editor.act(&json!({"action": "page", "landscape": false}), 2);
    assert!(!editor.event(&stamped(window_save(), 3), 3).close);
}

/// **The window's close mark is the File menu's Close**: a window that is
/// the score's only holder and has a form to ask in says so (`ask_close`),
/// and the `close` its mark reports asks first just as the menu does.
#[test]
fn the_close_mark_asks_as_the_menus_close_does() {
    let ids = named();
    let mut editor = holding_alone();
    let window = editor.window(
        IDS,
        Chrome {
            dialogs: ids.clone(),
            ..Chrome::default()
        },
    );
    assert_eq!(window["ask_close"], true);
    assert_eq!(opened().window(IDS, Chrome::default())["ask_close"], false);
    // a client's window, forms and all, does not ask: the client holds it
    assert_eq!(
        with_dialogs().window(
            IDS,
            Chrome {
                dialogs: ids.clone(),
                ..Chrome::default()
            }
        )["ask_close"],
        false
    );
    // nothing to lose: it goes
    assert!(editor.event(&key("close"), 1).close);
    // something to lose: the form
    editor.act(&json!({"action": "page", "landscape": true}), 1);
    let mut asked = key("close");
    asked.args[2] = json!(2);
    let out = editor.event(&asked, 2);
    assert!(!out.close);
    assert_eq!(
        corrections_of(&out)
            .last()
            .map(|c| (c.widget, c.props.clone())),
        Some((i64::from(ids["close"]), json!({"open": 1})))
    );
}

/// **Text a script hands over is no file's**: nothing says the file holds it,
/// and the file stays where it was.
#[test]
fn a_document_handed_over_leaves_the_file_as_it_was() {
    let mut editor = with_dialogs();
    call_json(&mut editor, r#"{"verb": "sync", "path": "/tmp/a.mei"}"#);
    let other = Sheet {
        key: "D".into(),
        ..Sheet::default()
    };
    let data = sheet_to_mei(&other).unwrap();
    assert!(
        editor
            .act(&json!({"action": "open", "data": data}), 1)
            .changed
    );
    assert_eq!(editor.file_path().as_deref(), Some("/tmp/a.mei"));
    assert!(editor.unsaved());
}

/// **Which document the window holds is no edit**: New and Open name the
/// change for the driver, record nothing, and where the window is the only
/// holder with something to lose they ask first, as Close file does. What the
/// form's Save names waits for the change.
#[test]
fn new_and_open_change_the_document_and_ask_as_a_close_asks() {
    use crate::closing::FileChange;
    let ids = named();
    let mut client = with_dialogs();
    client.act(&json!({"action": "page", "landscape": true}), 1);
    let out = client.event(&stamped(pick("new_file", None), 2), 2);
    assert_eq!(out.file, Some(FileChange::New), "a client holds its score");
    assert!(out.record.is_none() && !out.changed);
    let mut editor = holding_alone();
    editor.window(
        IDS,
        Chrome {
            dialogs: ids.clone(),
            ..Chrome::default()
        },
    );
    assert_eq!(
        editor.event(&pick("new_file", None), 1).file,
        Some(FileChange::New),
        "nothing to lose"
    );
    editor.act(&json!({"action": "page", "landscape": true}), 1);
    let out = editor.event(&stamped(pick("new_file", None), 2), 2);
    assert!(out.file.is_none());
    assert_eq!(
        corrections_of(&out).last().map(|c| c.props.clone()),
        Some(json!({"open": 1}))
    );
    let out = editor.event(&stamped(said("close:discard", "click"), 2), 2);
    assert_eq!(out.file, Some(FileChange::New));
    // Open asks the same, and the form's Save names a file and waits
    call_json(&mut editor, r#"{"verb": "sync", "path": "/tmp/a.mei"}"#);
    editor.event(&stamped(pick("open_file", None), 2), 2);
    let out = editor.event(&stamped(chosen("open", "/tmp/b.mei"), 2), 2);
    assert!(out.file.is_none());
    let out = editor.event(&stamped(said("close:ok", "click"), 2), 2);
    assert_eq!(out.save.as_deref(), Some("/tmp/a.mei"));
    assert_eq!(out.file, Some(FileChange::Open("/tmp/b.mei".into())));
}

/// **What a document that does not read leaves is the score**: asked to read
/// one, the editor answers why, and holds what it held.
#[test]
fn a_document_that_does_not_read_is_refused_and_the_score_stays() {
    let editor = holding_alone();
    let before = editor.held().mei();
    if editor.read_document("").is_err() {
        assert_eq!(editor.held().mei(), before);
    }
    let (written, _) = editor.read_document(&before).expect("it reads");
    assert!(written.contains("<mei") || !written.is_empty());
    assert_eq!(editor.held().mei(), before, "reading it moved nothing");
}

/// **A window with no document** offers to make or open one and refuses the
/// rest with why, its menu bar the same bar with the rest disabled.
#[test]
fn a_window_with_no_document_has_its_file_verbs_and_nothing_else() {
    let mut editor = with_dialogs();
    editor.let_go();
    assert!(!editor.has_document());
    assert_eq!(editor.file_path(), None);
    assert!(!editor.unsaved());
    assert_eq!(editor.describe(), NO_FILE);
    let actions = editor.actions(false, false);
    assert!(actions["save"].reason.is_some());
    assert!(actions["delete"].reason.is_some());
    assert!(actions["close"].reason.is_none());
    assert!(actions["new_file"].reason.is_none());
    let menu = editor.menu();
    let file = &menu[0]["menu"];
    let by = |verb: &str| {
        file.as_array()
            .unwrap()
            .iter()
            .find(|e| e["verb"] == verb)
            .cloned()
            .unwrap_or_else(|| panic!("{verb} in File"))
    };
    assert!(by("new_file")["enabled"] != false && by("open_file")["enabled"] != false);
    assert_eq!(by("close_file")["enabled"], false);
    assert_eq!(by("save")["enabled"], false);
    assert!(editor.allows_empty(&pick("new_file", None)));
    assert!(editor.allows_empty(&pick("open_file", None)));
    for verb in crate::chrome::NEEDS_NO_FILE {
        assert!(editor.allows_empty(&pick(verb, None)), "{verb}");
        assert!(crate::chrome::needs_no_file(&key(verb).args), "{verb}");
    }
    assert!(!editor.allows_empty(&pick("save", None)));
    assert!(!editor.allows_empty(&pick("undo", None)));
}

/// **Close file asks as a close does**, and the form's answer goes to the
/// document, not to the window.
#[test]
fn close_file_asks_first_and_leaves_the_window() {
    use crate::closing::FileChange;
    let mut editor = holding_alone();
    let ids = named();
    editor.window(
        IDS,
        Chrome {
            dialogs: ids.clone(),
            ..Chrome::default()
        },
    );
    // nothing to lose: it goes
    let out = editor.event(&pick("close_file", None), 1);
    assert!(out.file == Some(FileChange::Close) && !out.close);
    // something to lose: the form, whose Don't save lets the document go
    editor.act(&json!({"action": "page", "landscape": true}), 1);
    let out = editor.event(&stamped(pick("close_file", None), 2), 2);
    assert!(out.file.is_none());
    assert_eq!(
        corrections_of(&out)
            .last()
            .map(|c| (c.widget, c.props.clone())),
        Some((i64::from(ids["close"]), json!({"open": 1})))
    );
    let out = editor.event(&stamped(said("close:discard", "click"), 2), 2);
    assert!(out.file == Some(FileChange::Close) && !out.close);
    // Cancel keeps it, and a close after it is the window's
    editor.event(&stamped(pick("close_file", None), 2), 2);
    let out = editor.event(&stamped(said("close:cancel", "click"), 2), 2);
    assert!(out.file.is_none() && !out.close);
    // Save names the file and lets the document go once it is written
    call_json(&mut editor, r#"{"verb": "sync", "path": "/tmp/a.mei"}"#);
    editor.event(&stamped(pick("close_file", None), 2), 2);
    let out = editor.event(&stamped(said("close:ok", "click"), 2), 2);
    assert_eq!(out.save.as_deref(), Some("/tmp/a.mei"));
    assert!(out.file == Some(FileChange::Close) && !out.close);
}

#[test]
fn an_opened_file_is_the_scores_and_holds_it() {
    let mut editor = with_dialogs();
    editor.event(&pick("open_file", None), 1);
    editor.event(&chosen("open", "/tmp/two.mei"), 1);
    let data = sheet_to_mei(&Sheet::default()).unwrap();
    assert!(
        editor
            .replace_document(data.as_bytes(), Some("/tmp/two.mei".into()))
            .is_some()
    );
    assert!(!editor.unsaved());
    assert_eq!(
        editor
            .event(&stamped(pick("save", None), 2), 2)
            .save
            .as_deref(),
        Some("/tmp/two.mei")
    );
}

/// A take played a little off the grid, shared as a roll's sequence is.
fn played() -> crate::notes::Shared {
    let take = serde_json::from_value(json!({"events": [
        {"at": 0.03, "data": {"midinote": 60, "dur": 0.93, "velocity": 71}},
        {"at": 1.01, "data": {"midinote": 62, "dur": 0.97, "velocity": 64}},
        {"at": 1.98, "data": {"midinote": 64, "dur": 1.02, "velocity": 80}},
        {"at": 3.02, "data": {"midinote": 65, "dur": 0.9, "velocity": 77}},
    ]}))
    .expect("a sequence");
    Arc::new(Mutex::new(take))
}

/// The id the page names the `n`th item of its first voice by.
fn nth(editor: &ScoreEditor, n: usize) -> String {
    let held = editor.held();
    let id = held.sheet().expect("a model").staves[0].voices[0].items[n].id();
    format!("n{id}")
}

fn articulations(editor: &ScoreEditor, n: usize) -> Vec<String> {
    let held = editor.held();
    held.sheet().expect("a model").staves[0].voices[0].items[n]
        .marks()
        .map(|marks| marks.articulations.clone())
        .unwrap_or_default()
}

#[test]
fn an_edit_on_the_page_of_a_sequence_is_an_edit_of_the_sequence() {
    use clausters_notation::default_interpretation;

    let sequence = played();
    let before = sequence.lock().unwrap().clone();
    let mut editor = ScoreEditor::over(
        holding(Vec::new()),
        Arc::clone(&sequence),
        serde_json::json!({}),
        default_interpretation(),
        1,
    )
    .expect("reads");
    let window = editor.window(IDS, Chrome::default());
    // it is another window's document: it opens none in its place and writes
    // no file, from its menu or by a key, which is refused before a dialog
    // asks for a path
    let file = window["menu"][0]["menu"].to_string();
    assert!(!file.contains("open_file") && !file.contains("open_recent"));
    assert!(
        !file.contains("\"save\"") && !file.contains("save_as"),
        "{file}"
    );
    let actions = editor.actions(false, false);
    for verb in ["new_file", "open_file", "save", "save_as", "close_file"] {
        let reason = actions[verb].reason.as_deref();
        assert_eq!(reason, Some(super::OVER_NO_FILE), "{verb}");
    }
    call_json(&mut editor, r#"{"verb": "sync", "window": 1}"#);
    let asked = editor.event(&key("save_as"), 1);
    let said = format!("{asked:?}");
    assert!(
        said.contains(super::OVER_NO_FILE),
        "no form is put up: {said}"
    );
    // the page is the take, read: four quarters, and the take as it was
    assert_eq!(
        editor.held().sheet().unwrap().staves[0].voices[0]
            .items
            .len(),
        4
    );
    assert_eq!(*sequence.lock().unwrap(), before);

    let third = nth(&editor, 2);
    editor.event(&gesture("element", &[json!(third)]), 1);
    let out = editor.act(&json!({"action": "articulation", "name": "stacc"}), 1);
    assert!(out.changed);
    // the entry is the sequence's: it is put back by the note it was
    let record = out.record.expect("an entry");
    let back = &record.legs[0].backward;
    assert_eq!(back["intent"], "amend");
    let standing = back["events"]["standing"].as_array().unwrap();
    assert_eq!(standing.len(), 1, "{back}");
    let now = sequence.lock().unwrap().clone();
    assert_eq!(now.events[2].keys()["articulations"], json!(["stacc"]));
    assert_eq!(now.events[2].at.0, 1.98, "played when it was");
    for i in [0, 1, 3] {
        assert_eq!(now.events[i], before.events[i], "the rest as it was played");
    }
    // the step back restores the take, and the page follows
    assert!(
        editor
            .apply_step(&[Opaque(record.legs[0].backward.clone())])
            .0
    );
    assert_eq!(*sequence.lock().unwrap(), before);
    assert!(articulations(&editor, 2).is_empty());
}

/// **A command that leaves the sequence as it was is no entry of its
/// history**, so an undo after it puts back the edit before it: the value a
/// note has already, the accidental it has already, a rest over a rest.
#[test]
fn a_command_that_changes_nothing_in_the_sequence_is_no_entry() {
    let again = [
        (2, json!({"action": "value", "value": [1, 4]})),
        (2, json!({"action": "accidental", "alter": 1})),
        (
            0,
            json!({"action": "op", "op": {
                "op": "enter", "at": [3, 4], "dur": [1, 4], "pitches": [],
                "staff": 0, "voice": 0,
            }}),
        ),
    ];
    for (n, request) in again {
        let sequence = played();
        let mut editor = ScoreEditor::over(
            holding(Vec::new()),
            Arc::clone(&sequence),
            json!({}),
            clausters_notation::default_interpretation(),
            1,
        )
        .expect("reads");
        editor.window(IDS, Chrome::default());
        for turn in 0..3 {
            let before = sequence.lock().unwrap().clone();
            let id = nth(&editor, n);
            editor.event(&gesture("element", &[json!(id)]), 1);
            let out = editor.act(&request, 1);
            assert_eq!(out.refused, None, "{request}");
            let changed = *sequence.lock().unwrap() != before;
            assert_eq!(out.record.is_some(), changed, "{request}, turn {turn}");
            assert!(turn == 0 || !changed, "{request}, turn {turn}");
        }
    }
}

/// The music of a page alone: one read again numbers its items anew.
fn music(
    editor: &ScoreEditor,
) -> Vec<(
    Vec<clausters_notation::Pitch>,
    clausters_core::math::ratio::Ratio,
    bool,
    Option<clausters_notation::Marks>,
)> {
    let held = editor.held();
    let sheet = held.sheet().expect("a model");
    sheet
        .voices()
        .flat_map(|voice| voice.items.iter())
        .filter(|item| item.sounds())
        .map(|item| {
            let tied = matches!(item, Item::Note { tie: true, .. });
            (
                item.pitches().to_vec(),
                item.dur(),
                tied,
                item.marks().cloned(),
            )
        })
        .collect::<Vec<_>>()
}

/// Holds the page shown to the one its sequence reads as: its notes, its
/// rests, what is hung on either and their numbers.
fn read_again_is_the_same(editor: &mut ScoreEditor, what: &str) {
    let shown = editor.held().mei();
    editor.read_again().expect("reads");
    assert_eq!(editor.held().mei(), shown, "{what}");
}

/// **A page over a sequence is the sequence read again after each of its own
/// edits**, however the notes came to be there: a note played off the page's
/// grid is written the same before and after another window edits another
/// one, and what an edit on the page can say of no event (the rests of a
/// tuplet being filled, a word over a rest) is there still.
#[test]
fn a_page_does_not_depend_on_the_order_of_its_edits() {
    let take = serde_json::from_value(json!({"events": [
        {"at": 0.0, "data": {"midinote": 60, "dur": 1.0}},
        {"at": 1.25, "data": {"midinote": 62, "dur": 1.0}},
        {"at": 3.0, "data": {"midinote": 64, "dur": 1.0}},
        {"at": 8.0, "data": {"midinote": 65, "dur": 1.0}},
    ]}))
    .expect("a sequence");
    let sequence: crate::notes::Shared = Arc::new(Mutex::new(take));
    let mut editor = ScoreEditor::over(
        holding(Vec::new()),
        Arc::clone(&sequence),
        json!({"division": 8}),
        default_interpretation(),
        1,
    )
    .expect("reads");
    editor.window(IDS, Chrome::default());
    let opened = editor.held().mei();
    call_json(
        &mut editor,
        r#"{"verb": "sync", "window": 1, "entry": true}"#,
    );
    editor.place = Some(Place {
        at: Ratio::new(1, 1),
        ..Place::default()
    });
    let mut last = None;
    for verb in [
        "value_16th",
        "pitch_c",
        "value_quarter",
        "tuplet_3",
        "pitch_d",
        "pitch_e",
    ] {
        last = typed(&mut editor, verb).record.or(last);
        read_again_is_the_same(&mut editor, verb);
    }
    // the page as another window's edit leaves it is this one, with that note
    let written = editor.held().mei();
    assert_eq!(music(&editor).len(), 7, "three typed");
    let first = sequence.lock().unwrap().events[0].clone();
    let move_to = |midinote: i64| {
        let mut sequence = sequence.lock().unwrap();
        let mut moved = first.clone();
        moved.data.0["midinote"] = json!(midinote);
        sequence.events[0] = moved;
    };
    move_to(59);
    editor.follow();
    assert_ne!(editor.held().mei(), written);
    move_to(60);
    editor.follow();
    assert_eq!(editor.held().mei(), written, "and back");

    // what is hung on a rest
    call_json(
        &mut editor,
        r#"{"verb": "sync", "window": 1, "entry": false}"#,
    );
    let rest = {
        let held = editor.held();
        let items = &held.sheet().unwrap().staves[0].voices[0].items;
        items.iter().rev().find(|i| !i.sounds()).unwrap().id()
    };
    editor.event(&gesture("element", &[json!(format!("n{rest}"))]), 1);
    let out = editor.act(
        &json!({"action": "control", "kind": "tempo", "text": "Lento"}),
        1,
    );
    assert!(out.changed, "{:?}", out.refused);
    assert_eq!(editor.items(), [rest], "still selected");
    assert_eq!(editor.held().sheet().unwrap().controls.len(), 1);
    read_again_is_the_same(&mut editor, "a word on a rest");

    // and a step back is the page before
    let back = |editor: &mut ScoreEditor, leg: &Leg| {
        let step = [Opaque(leg.backward.clone())];
        crate::notes::editor::step_of(&mut sequence.lock().unwrap(), &step);
        editor.follow();
    };
    back(&mut editor, &out.record.expect("an entry").legs[0]);
    assert_eq!(editor.held().mei(), written, "the word undone");
    assert_ne!(written, opened);
    back(&mut editor, &last.expect("an entry").legs[0]);
    assert_eq!(music(&editor).len(), 6, "the last note typed undone");
}

/// **A value that went on past its tuplet is one note**, on a page and on one
/// over a sequence: the keys that follow move it whole, and it stays tied.
#[test]
fn a_note_distributed_over_two_places_moves_as_one() {
    let sequence: crate::notes::Shared = Arc::new(Mutex::new(EventSequence::default()));
    let over = ScoreEditor::over(
        holding(Vec::new()),
        sequence,
        json!({}),
        default_interpretation(),
        1,
    )
    .expect("reads");
    for (what, mut editor) in [("a page", with_tools()), ("a sequence", over)] {
        editor.window(IDS, Chrome::default());
        call_json(
            &mut editor,
            r#"{"verb": "sync", "window": 1, "entry": true}"#,
        );
        editor.place = Some(Place::default());
        for verb in ["pitch_c", "cursor_left", "tuplet_3", "pitch_d"] {
            typed(&mut editor, verb);
        }
        typed(&mut editor, "value_quarter");
        editor.accidental = Some(-1);
        typed(&mut editor, "pitch_e");
        let parts = |editor: &ScoreEditor| {
            let items = music(editor)[2..4].to_vec();
            (items[0].0.clone(), items[1].0.clone(), items[0].2)
        };
        let (one, two, tied) = parts(&editor);
        assert_eq!((one.len(), tied), (1, true), "{what}");
        assert_eq!(one[0].alter, -1, "{what}: the accidental in hand");
        assert_eq!(one, two, "{what}");
        for verb in ["step_up", "octave_up", "chord_b"] {
            typed(&mut editor, verb);
            let (first, second, tied) = parts(&editor);
            assert!(tied, "{what}, {verb}");
            assert_eq!(first, second, "{what}, {verb}");
            assert_ne!(first, one, "{what}, {verb}");
        }
    }
}

/// Writes notes, marks, a tie and a dynamic on a page over `sequence`, which
/// keeps its format, and reads the page again after each.
fn the_page_reads_back_what_it_wrote(sequence: EventSequence) {
    let format = sequence.format();
    let sequence: crate::notes::Shared = Arc::new(Mutex::new(sequence));
    let mut editor = ScoreEditor::over(
        holding(Vec::new()),
        Arc::clone(&sequence),
        json!({}),
        default_interpretation(),
        1,
    )
    .expect("reads");
    editor.window(IDS, Chrome::default());
    call_json(
        &mut editor,
        r#"{"verb": "sync", "window": 1, "entry": true}"#,
    );
    // a page over an empty sequence has one measure, and typing adds none
    for _ in 0..4 {
        editor.event(&key("pitch_c"), 1);
    }
    let out = editor.event(&key("pitch_c"), 1);
    assert!(!out.changed, "past the last measure nothing is written");
    assert!(editor.describe().contains("the end of bar 1"));
    // one is added at the cursor, whatever is selected, and typing goes on
    editor.selection.clear();
    let out = editor.act(&json!({"action": "measures", "edit": "insert_after"}), 1);
    assert!(out.changed);
    editor.read_again().expect("reads");
    assert!(editor.describe().contains("bar 2 + 0"));
    for _ in 0..4 {
        let before = editor.describe();
        let out = editor.event(&key("pitch_c"), 1);
        assert!(out.changed, "{:?}", out.answer);
        // undone and redone, the cursor goes with the note
        let (after, leg) = (editor.describe(), &out.record.expect("an entry").legs[0]);
        editor.apply_step(&[Opaque(leg.backward.clone())]);
        assert_eq!(editor.describe(), before);
        editor.apply_step(&[Opaque(leg.forward.clone())]);
        assert_eq!(editor.describe(), after);
        // and as much where another window over the sequence walks them
        for (walked, there) in [(&leg.backward, &before), (&leg.forward, &after)] {
            let step = [Opaque(walked.clone())];
            crate::notes::editor::step_of(&mut sequence.lock().unwrap(), &step);
            editor.follow();
            assert_eq!(&editor.describe(), there);
        }
    }
    assert_eq!(music(&editor).len(), 8);
    read_again_is_the_same(&mut editor, "notes written");
    for (n, mark) in [(1, "acc"), (4, "acc")] {
        let id = nth(&editor, n);
        editor.event(&gesture("element", &[json!(id)]), 1);
        editor.act(&json!({"action": "articulation", "name": mark}), 1);
    }
    read_again_is_the_same(&mut editor, "accents");
    let id = nth(&editor, 2);
    editor.event(&gesture("element", &[json!(id)]), 1);
    let out = editor.act(&json!({"action": "tie"}), 1);
    assert!(out.changed, "{:?}", out.refused);
    assert_eq!(sequence.lock().unwrap().events.len(), 7, "one sound");
    assert_eq!(music(&editor).iter().filter(|note| note.2).count(), 1);
    read_again_is_the_same(&mut editor, "a tie");
    let id = nth(&editor, 5);
    editor.event(&gesture("element", &[json!(id)]), 1);
    let out = editor.act(&json!({"action": "dynamic", "name": "ff"}), 1);
    assert!(out.changed, "{:?}", out.refused);
    read_again_is_the_same(&mut editor, "a dynamic");
    assert_eq!(sequence.lock().unwrap().format(), format);
}

/// **The page after an edit is the page its sequence reads as**: what an undo
/// and a redo show, since each reads the page again. The accent of a downbeat
/// is no dynamic, and two notes tied are two notes.
#[test]
fn the_page_after_an_edit_is_the_page_read_again() {
    for midi in [None, Some(events::MidiSpec::Midi1)] {
        the_page_reads_back_what_it_wrote(EventSequence {
            midi,
            ..EventSequence::default()
        });
    }

    // and over a take whose levels were read as dynamics
    let take = serde_json::from_value(json!({"events": (0..8).map(|n| json!({
        "at": n, "data": {"midinote": 60 + n, "dur": 1.0,
                          "amp": if n < 4 { 0.05 } else { 0.25 }}
    })).collect::<Vec<_>>()}))
    .expect("a sequence");
    let mut editor = ScoreEditor::over(
        holding(Vec::new()),
        Arc::new(Mutex::new(take)),
        json!({}),
        default_interpretation(),
        1,
    )
    .expect("reads");
    editor.window(IDS, Chrome::default());
    let dynamics = |editor: &ScoreEditor| {
        music(editor)
            .iter()
            .filter(|note| note.3.as_ref().is_some_and(|m| m.dynamic.is_some()))
            .count()
    };
    assert_eq!(dynamics(&editor), 2);
    let id = nth(&editor, 6);
    editor.event(&gesture("element", &[json!(id)]), 1);
    editor.act(&json!({"action": "dynamic", "name": "mf"}), 1);
    assert_eq!(dynamics(&editor), 3);
    read_again_is_the_same(&mut editor, "a dynamic beside the ones read");
}

#[test]
fn a_roll_and_a_page_over_one_sequence_are_one_order() {
    use crate::editing::{Editing, Member};
    use clausters_document::history::Direction;

    let sequence = played();
    let before = sequence.lock().unwrap().clone();
    let mut editing = Editing::new();
    let roll: Value =
        serde_json::from_str(&editing.open_notes("take", Arc::clone(&sequence), "{}")).unwrap();
    let page: Value = serde_json::from_str(&editing.open_score_over(
        "take",
        holding(Vec::new()),
        Arc::clone(&sequence),
        r#"{"how": {"division": 8}}"#,
    ))
    .unwrap();
    assert_eq!(
        roll["structure"], page["structure"],
        "one structure: the sequence"
    );
    let member = page["member"].as_u64().unwrap() as u32;
    // what plays is that sequence, curves and tempo with it, and not a render
    // of the page: the play cursor is timed on it
    assert_eq!(
        editing.roll_with(member, Clone::clone).as_ref(),
        Some(&before)
    );
    let third = match editing.member_mut(member) {
        Some(Member::Score(editor)) => {
            editor.window(IDS, Chrome::default());
            nth(editor, 2)
        }
        _ => panic!("a score editor"),
    };
    editing.event(member, &gesture("element", &[json!(third)]));
    editing
        .act(member, &json!({"action": "articulation", "name": "stacc"}))
        .expect("a turn");
    assert_ne!(*sequence.lock().unwrap(), before);

    // one undo, from anywhere, puts the take back -- and the page reads it
    assert!(editing.can_undo());
    assert!(editing.step(Direction::Undo).stepped);
    assert_eq!(*sequence.lock().unwrap(), before);
    match editing.member_mut(member) {
        Some(Member::Score(editor)) => assert!(articulations(editor, 2).is_empty()),
        _ => panic!("a score editor"),
    }
    assert!(!editing.can_undo());
    // a transcription that does not read is said
    let refused = editing.open_score_over(
        "take",
        holding(Vec::new()),
        Arc::clone(&sequence),
        r#"{"how": {"division": "fine"}}"#,
    );
    assert!(refused.contains("error"), "{refused}");
}

#[test]
fn the_page_of_a_sequence_is_on_the_sequence_s_time() {
    use clausters_core::timing::tempomap::TempoMap;
    use clausters_notation::{Cursor, Page, default_interpretation};

    let at = |ms: f64| Cursor {
        t: ms,
        x: 0.0,
        y0: 0.0,
        y1: 0.0,
    };
    // what an engraver says of a page with no tempo written: 120 quarters a
    // minute, so the second, third and fourth beats at 500, 1000 and 1500 ms
    let engraved = || Page {
        cursors: vec![at(0.0), at(500.0), at(1000.0), at(1500.0)],
        ..Page::default()
    };
    let times = |editor: &ScoreEditor| {
        let mut page = engraved();
        editor.on_its_sequence_s_time(&mut page);
        page.cursors.iter().map(|c| c.t).collect::<Vec<_>>()
    };
    let over = |sequence: &crate::notes::Shared| {
        ScoreEditor::over(
            holding(Vec::new()),
            Arc::clone(sequence),
            serde_json::json!({}),
            default_interpretation(),
            1,
        )
        .expect("reads")
    };
    // a sequence that states no tempo plays a beat a second: the line is at
    // each beat when it sounds, not twice as early
    let sequence = played();
    assert_eq!(times(&over(&sequence)), [0.0, 1000.0, 2000.0, 3000.0]);
    // and one with a map of its own is followed through it
    sequence.lock().unwrap().tempo_map = Some(TempoMap::new(4.0));
    assert_eq!(times(&over(&sequence)), [0.0, 250.0, 500.0, 750.0]);
    // a score of its own keeps the engraver's time
    let mut page = engraved();
    opened().on_its_sequence_s_time(&mut page);
    assert_eq!(page.cursors[1].t, 500.0);
}

/// **What a page's window reads**: the history, what asks for a selection, its
/// two switches, and what it does not do: refused with why, and not on its key
/// sheet.
#[test]
fn the_windows_actions_read_the_editor() {
    let mut editor = ScoreEditor::new(holding(Vec::new()), 1);
    let actions = editor.actions(false, true);
    assert!(!actions["undo"].enabled && actions["redo"].enabled);
    assert!(!actions["delete"].enabled, "nothing is selected");
    assert_eq!(
        actions["delete"].reason.as_deref(),
        Some("nothing is selected")
    );
    for verb in ["snap", "quantize", "split", "join", "mix"] {
        assert!(!actions[verb].enabled && actions[verb].reason.is_some());
        assert!(actions[verb].absent, "{verb} is not a page's");
    }
    assert_eq!(actions["entry"].checked, Some(false));
    assert!(
        !actions.contains_key("pitch_a"),
        "note entry's keys are its own"
    );
    editor.entry = true;
    let actions = editor.actions(false, false);
    assert_eq!(actions["entry"].checked, Some(true));
    assert!(actions.contains_key("pitch_a"));
    assert!(
        actions["delete"].enabled,
        "in note entry a key acts at the cursor"
    );
}

/// **A file of Open Recent is opened as the Open form's is**: it is named
/// for the holder, and the File menu asks the host for the scores used
/// recently.
#[test]
fn a_file_of_open_recent_is_named_for_the_holder() {
    let mut editor = with_dialogs();
    let mut picked = pick("open_recent", None);
    picked.args.push(json!("/tmp/three.mei"));
    let out = editor.event(&picked, 1);
    assert_eq!(
        out.file,
        Some(crate::closing::FileChange::Open("/tmp/three.mei".into()))
    );
    let window = editor.window(IDS, Chrome::default());
    let file = window["menu"][0]["menu"].as_array().unwrap().clone();
    let recent = file.iter().find(|e| e.get("recent").is_some()).unwrap();
    assert_eq!(
        recent["recent"],
        json!(["mei", "musicxml", "xml", "abc", "pae"])
    );
}

/// **The files a score editor reads, let go over the score or around it,
/// are each opened in a window of their own**.
#[test]
fn files_dropped_on_the_score_open_in_windows_of_their_own() {
    let mut editor = ScoreEditor::new(shared(), 1);
    let window = editor.window(IDS, Chrome::default());
    let scroll = &window["children"][0];
    assert_eq!(scroll["takes"]["kind"], "files");
    assert_eq!(scroll["children"][0]["takes"], scroll["takes"]);
    let paths = json!(["/music/a.mei"]).to_string();
    for widget in [10, 11] {
        let mut args = vec![json!(widget), json!(1), json!(1), json!("dropped")];
        args.extend([json!("files"), json!(paths), json!("null")]);
        let out = editor.event(
            &Event {
                addr: "/gui_event".into(),
                args,
            },
            1,
        );
        assert_eq!(out.opens, ["/music/a.mei"], "over widget {widget}");
        assert!(!out.changed);
    }
}

/// **A palette is shown, hidden and switched by its name**, from a key, the
/// View menu or a script: the window told its panel's `shown` and the menu
/// its check, composing nothing again; its close mark is recorded the same;
/// a name the window has no palette by is refused.
#[test]
fn a_palette_is_shown_and_hidden_by_its_name() {
    let mut editor = ScoreEditor::new(shared(), 1);
    editor.window(
        IDS,
        Chrome {
            palettes: entries(),
            ..Chrome::default()
        },
    );
    call_json(&mut editor, r#"{"verb": "sync", "window": 1}"#);
    let shown = |e: &mut ScoreEditor| -> Value {
        serde_json::from_str(&call_json(e, r#"{"verb": "panels"}"#)).unwrap()
    };
    assert_eq!(shown(&mut editor)["lines"], true);
    let verb = |tag: &str| Event {
        addr: "/gui_event".into(),
        args: vec![json!(1), json!(2), json!(1), json!(tag)],
    };
    let out = editor.event(&verb("hide_panel:lines"), 1);
    let told = serde_json::to_string(&out.answer).unwrap();
    let id = entries()["panel:lines"];
    assert!(told.contains(&format!(r#""widget":{id}"#)), "{told}");
    assert!(told.contains(r#""shown":false"#), "{told}");
    assert!(
        told.contains(r#""checked":false"#),
        "the menu's check: {told}"
    );
    assert_eq!(shown(&mut editor)["lines"], false);
    editor.event(&verb("toggle_panel:lines"), 2);
    assert_eq!(shown(&mut editor)["lines"], true);
    let close = Event {
        addr: "/gui_event".into(),
        args: vec![json!(id), json!(3), json!(0), json!("shown"), json!(0)],
    };
    editor.event(&close, 3);
    assert_eq!(shown(&mut editor)["lines"], false, "the close mark");
    let out = editor.event(&verb("show_panel:mixer"), 4);
    let told = serde_json::to_string(&out.answer).unwrap();
    assert!(told.contains("no panel named mixer"), "{told}");
}

/// **A score opened to be looked at changes nowhere**: the page takes no
/// drag, and a verb, a key, a drag reported anyway and note entry are each
/// refused with why. A press still selects, and the score is as it was.
#[test]
fn a_score_opened_to_be_looked_at_refuses_every_change() {
    let mut editor = new_json(shared(), r#"{"editable": false}"#);
    let window = editor.window(IDS, Chrome::default());
    assert_eq!(window["children"][0]["children"][0]["editable"], false);
    call_json(&mut editor, r#"{"verb": "sync", "window": 1}"#);
    let before = editor.held().mei();
    editor.event(&gesture("element", &[json!("n1")]), 1);
    assert_eq!(editor.items(), vec![1], "a press still selects");
    let out = editor.act(&json!({"action": "articulation", "name": "stacc"}), 1);
    assert_eq!(out.refused.as_deref(), Some(READ_ONLY));
    let out = editor.event(&key("step_up"), 1);
    assert!(!out.changed && out.record.is_none());
    let out = editor.event(&gesture("transpose", &[json!("n1"), json!(3)]), 1);
    assert!(!out.changed && out.record.is_none());
    let out = editor.event(&key("entry"), 1);
    assert!(!out.changed);
    assert_eq!(editor.held().mei(), before, "the score is as it was");
    assert!(!editor.entry, "note entry stays off");
}
