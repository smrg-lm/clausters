//! **The score editor's menu bar**: every action the application has, as the
//! tree of entries the window carries, and what a pick of one asks for.
//!
//! A menu is a value of the window, and a pick reports the entry's **verb**.
//! So a verb here is either a word of the window's own -- `undo`, `redo`,
//! `select_all`, `layout:page`, `entry`, `value:1/8`, `dialog:text` -- or, for everything that
//! edits the score, the editor's verb itself as it is written
//! ([`super::verbs::Action`], as JSON): the menu states what it asks for, and
//! nothing between the entry and the edit has to know the two agree.
//!
//! What an entry shows of the editor's state -- which layout, whether entry is
//! on, the value in hand, the paper -- is read from [`State`] when the menu is
//! built, and the menu is sent again when that state moves.

use serde_json::{Value, json};

use clausters_core::math::ratio::Ratio;
use clausters_notation::{PAPERS, View};

use super::dialogs::Form;

/// What the menu shows of the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State<'a> {
    /// How the window looks at the score.
    pub view: View,
    /// Whether a press on empty staff writes a note.
    pub entry: bool,
    /// The written value a note is entered with.
    pub value: Ratio,
    /// The paper the score is on, when it is a known one.
    pub paper: Option<&'a str>,
    /// Whether the page is wider than tall.
    pub landscape: bool,
    /// Whether the window has the dialogs: an entry that opens one is
    /// disabled in a window composed without them.
    pub dialogs: bool,
    /// Whether a pass loops.
    pub looping: bool,
    /// Whether the window has a document: with none its bar is the same,
    /// and only what makes or opens one, and the close, are taken.
    pub document: bool,
    /// Whether the page is of a sequence another window holds: it opens no
    /// file in its place, so its menu has no New, Open or Close File.
    pub over: bool,
    /// The palettes, each its title, its entry's verb and whether it is
    /// shown: none in a window composed without them.
    pub palettes: &'a [(&'static str, String, bool)],
    /// Whether the list of the history is shown; `None` in a window composed
    /// without panels.
    pub history: Option<bool>,
}

/// The written values a note is entered with, longest first, and their names.
pub const VALUES: &[(&str, (i64, i64))] = &[
    ("Whole", (1, 1)),
    ("Half", (1, 2)),
    ("Quarter", (1, 4)),
    ("Eighth", (1, 8)),
    ("16th", (1, 16)),
    ("32nd", (1, 32)),
    ("64th", (1, 64)),
];

/// An entry that edits: its label, and the editor's verb as it is written.
fn act(label: &str, action: Value) -> Value {
    json!({"label": label, "verb": action.to_string()})
}

/// An entry the verb tables word: the score's, and the window's under it
/// ([`crate::chrome::word`]), as every application's bar names its verbs.
fn word(verb: &str) -> Value {
    crate::chrome::word(clausters_editing::verbs::SCORE, verb)
}

/// An entry that opens the form `form` ([`Form::named`]), disabled where the
/// window has no dialogs.
fn form(label: &str, form: &str, dialogs: bool) -> Value {
    json!({"label": label, "verb": format!("dialog:{form}"), "enabled": dialogs})
}

/// One of several: on when it is the one in force.
fn one_of(label: &str, verb: String, group: &str, on: bool) -> Value {
    json!({"label": label, "verb": verb, "group": group, "checked": on})
}

fn sub(label: &str, entries: Vec<Value>) -> Value {
    json!({"label": label, "menu": entries})
}

/// **The menu bar**, as the window's `menu` value, its labels in header
/// capitalization.
#[must_use]
pub fn menu(state: &State<'_>) -> Value {
    clausters_editing::verbs::titled(entries(state))
}

/// Every entry of `entries` that needs a document
/// ([`NEEDS_NO_FILE`](crate::chrome::NEEDS_NO_FILE)), disabled: a window with nothing open keeps its menu bar, as every
/// application's does, and says by it what it cannot do yet.
fn disable_without_document(entries: &mut Value) {
    let Some(list) = entries.as_array_mut() else {
        return;
    };
    for entry in list {
        let Some(map) = entry.as_object_mut() else {
            continue;
        };
        if let Some(menu) = map.get_mut("menu") {
            disable_without_document(menu);
            continue;
        }
        let verb = map.get("verb").and_then(Value::as_str).unwrap_or("");
        if !crate::chrome::NEEDS_NO_FILE.contains(&verb) {
            map.insert("enabled".into(), json!(false));
        }
    }
}

/// The menu bar's entries, as the editor words them.
fn entries(state: &State<'_>) -> Value {
    let mut bar = document_entries(state);
    if !state.document {
        disable_without_document(&mut bar);
    }
    bar
}

/// **The Notes menu's verbs over the notes selected**: moved a step or an
/// octave, made longer or shorter, tied, divided into a tuplet, put in the
/// other voice.
fn note_verbs(dialogs: bool) -> Vec<Value> {
    let sep = || json!("-");
    vec![
        act("Step up", json!({"action": "move", "steps": 1})),
        act("Step down", json!({"action": "move", "steps": -1})),
        act("Octave up", json!({"action": "move", "steps": 7})),
        act("Octave down", json!({"action": "move", "steps": -7})),
        sep(),
        act("Longer", json!({"action": "scale", "factor": [2, 1]})),
        act("Shorter", json!({"action": "scale", "factor": [1, 2]})),
        act("Tie", json!({"action": "tie"})),
        sub("Tuplet", {
            let mut counts: Vec<Value> = (2..=9).map(|n| word(&format!("tuplet_{n}"))).collect();
            counts.push(sep());
            counts.push(form("Other...", "tuplet", dialogs));
            counts
        }),
        act("Other voice", json!({"action": "voice"})),
    ]
}

/// **The Measures menu's verbs over the measures selected**: one opened or
/// taken out, and what is written in it -- its clef, its key, its meter, how
/// it ends and what breaks after it.
fn measure_verbs(dialogs: bool) -> Vec<Value> {
    let sep = || json!("-");
    let named = |action: &str| {
        super::palettes::offers(action)
            .into_iter()
            .map(|(label, verb)| {
                let mut entry = act(&label, verb);
                entry["as_written"] = json!(true);
                entry
            })
            .collect()
    };
    vec![
        act(
            "Insert before",
            json!({"action": "measures", "edit": "insert_before"}),
        ),
        act(
            "Insert after",
            json!({"action": "measures", "edit": "insert_after"}),
        ),
        act("Remove", json!({"action": "measures", "edit": "remove"})),
        sep(),
        sub("Clef", named("clef")),
        sub("Key", named("key")),
        sub("Meter", {
            let mut meters: Vec<Value> = [(2, 4), (3, 4), (4, 4), (6, 8), (9, 8), (12, 8)]
                .iter()
                .map(|(count, unit)| {
                    act(
                        &format!("{count}/{unit}"),
                        json!({"action": "meter", "count": count, "unit": unit}),
                    )
                })
                .collect();
            meters.push(sep());
            meters.push(form("Other...", "meter", dialogs));
            meters
        }),
        form("Beam Groups...", "beam_groups", dialogs),
        sub(
            "Barline",
            [
                ("Single", "single"),
                ("Double", "dbl"),
                ("Final", "end"),
                ("Repeat start", "rptstart"),
                ("Repeat end", "rptend"),
                ("Repeat both", "rptboth"),
                ("Invisible", "invis"),
            ]
            .iter()
            .map(|(label, kind)| act(label, json!({"action": "barline", "kind": kind})))
            .collect(),
        ),
        sub(
            "Break",
            [("System", "system"), ("Page", "page"), ("None", "none")]
                .iter()
                .map(|(label, kind)| act(label, json!({"action": "break", "kind": kind})))
                .collect(),
        ),
    ]
}

/// **The Notation menu**: what is written over the notes selected -- a
/// slur or a hairpin, a dynamic, an articulation, an ornament.
fn notation_verbs() -> Vec<Value> {
    let sep = || json!("-");
    let mark =
        |label: &str, key: &str, name: &str| act(label, json!({"action": key, "name": name}));
    vec![
        act("Slur", json!({"action": "spanner", "kind": "slur"})),
        act(
            "Crescendo",
            json!({"action": "spanner", "kind": "crescendo"}),
        ),
        act(
            "Diminuendo",
            json!({"action": "spanner", "kind": "diminuendo"}),
        ),
        sub(
            "Beam",
            [
                ("Join", "join"),
                ("Break Before", "break"),
                ("None", "none"),
                ("By the Meter", "meter"),
            ]
            .iter()
            .map(|(label, how)| act(label, json!({"action": "beam", "how": how})))
            .collect(),
        ),
        sep(),
        sub(
            "Dynamic",
            ["pp", "p", "mp", "mf", "f", "ff"]
                .iter()
                .map(|name| {
                    // a mark is written as the page writes it
                    let mut entry = mark(name, "dynamic", name);
                    entry["as_written"] = json!(true);
                    entry
                })
                .chain([act("None", json!({"action": "dynamic"}))])
                .collect(),
        ),
        sub(
            "Articulation",
            [
                ("Staccato", "stacc"),
                ("Accent", "acc"),
                ("Tenuto", "ten"),
                ("Marcato", "marc"),
            ]
            .iter()
            .map(|(label, name)| mark(label, "articulation", name))
            .collect(),
        ),
        sub(
            "Ornament",
            [
                ("Trill", "trill"),
                ("Mordent", "mordent"),
                ("Turn", "turn"),
                ("Fermata", "fermata"),
            ]
            .iter()
            .map(|(label, name)| mark(label, "ornament", name))
            .chain([act("None", json!({"action": "ornament"}))])
            .collect(),
        ),
        sep(),
        act("Clear marks", json!({"action": "clear_marks"})),
    ]
}

/// The Edit menu's verbs over what is selected: the clipboard's, its deletion
/// and its silencing.
fn selection_verbs() -> Vec<Value> {
    let sep = || json!("-");
    vec![
        word("cut"),
        word("copy"),
        word("paste"),
        sep(),
        word("select_all"),
        sep(),
        act("Delete", json!({"action": "delete"})),
        act("Silence", json!({"action": "silence"})),
    ]
}

/// **The menus over what a page holds**, which the secondary button opens
/// with what is under it selected (`docs/app-behavior.md`, "A context menu is
/// its item's"), by the prop of the page each is: over a note or a rest
/// (`item_menu`), the Edit, Notes and Notation verbs over what is selected;
/// over a slur, a dynamic, a tuplet's bracket or any other mark
/// (`mark_menu`), its deletion and the marks that take its place; over a
/// measure (`measure_menu`), the Edit and Measures verbs; over the paper and
/// its text (`page_menu`), a paste and the page's setup -- the bar's own
/// entries, in its words. `dialogs`, whether the window has the forms an entry
/// opens.
#[must_use]
pub fn item_menus(dialogs: bool) -> [(&'static str, Value); 4] {
    let sep = || json!("-");
    let joined = |lists: Vec<Vec<Value>>| {
        let mut out: Vec<Value> = Vec::new();
        for list in lists {
            if !out.is_empty() {
                out.push(sep());
            }
            out.extend(list);
        }
        clausters_editing::verbs::titled(Value::Array(out))
    };
    [
        (
            "item_menu",
            joined(vec![
                selection_verbs(),
                note_verbs(dialogs),
                notation_verbs(),
            ]),
        ),
        (
            "mark_menu",
            joined(vec![
                vec![act("Delete", json!({"action": "delete"}))],
                notation_verbs(),
            ]),
        ),
        (
            "measure_menu",
            joined(vec![selection_verbs(), measure_verbs(dialogs)]),
        ),
        (
            "page_menu",
            joined(vec![
                vec![word("paste"), word("select_all")],
                page_forms(dialogs),
            ]),
        ),
    ]
}

/// The forms of the page: its setup and its text.
fn page_forms(dialogs: bool) -> Vec<Value> {
    vec![
        form("Page setup...", "page", dialogs),
        form("Page text...", "text", dialogs),
    ]
}

/// The menu bar's entries over a document.
fn document_entries(state: &State<'_>) -> Value {
    let sep = || json!("-");
    let transform = |label: &str, params: Value| {
        let mut action = json!({"action": "transform"});
        if let (Some(action), Value::Object(params)) = (action.as_object_mut(), params) {
            action.extend(params);
        }
        act(label, action)
    };
    json!([
        file_menu(state),
        sub(
            "Edit",
            [word("undo"), word("redo"), sep()]
                .into_iter()
                .chain(selection_verbs())
                .collect(),
        ),
        sub(
            "View",
            vec![
                one_of(
                    "Page",
                    "layout:page".into(),
                    "layout",
                    state.view == View::Page
                ),
                one_of(
                    "Continuous",
                    "layout:continuous".into(),
                    "layout",
                    state.view == View::Continuous,
                ),
                sep(),
            ]
            .into_iter()
            .chain((!state.palettes.is_empty()).then(|| {
                sub(
                    "Palettes",
                    state
                        .palettes
                        .iter()
                        .map(|(title, verb, shown)| {
                            json!({"label": title, "verb": verb, "checked": shown})
                        })
                        .collect(),
                )
            }))
            .chain(state.history.map(|shown| {
                json!({"label": crate::history_list::TITLE,
                    "verb": crate::panels::entry(crate::history_list::PANEL), "checked": shown})
            }))
            .chain([crate::chrome::theme_menu()])
            .collect(),
        ),
        // **the one transport** ([`crate::transport`]), its loop a check
        // that reads the score's switch
        sub("Transport", {
            let mut entries = crate::transport::entries(clausters_editing::verbs::SCORE);
            for entry in &mut entries {
                if entry["verb"] == "loop" {
                    entry["checked"] = json!(state.looping);
                }
            }
            entries.push(sep());
            entries.extend(crate::transport::midi_outputs(
                clausters_editing::verbs::SCORE,
            ));
            entries
        }),
        sub(
            "Notes",
            vec![
                json!({"label": "Note entry", "verb": "entry", "checked": state.entry}),
                sub(
                    "Value",
                    VALUES
                        .iter()
                        .map(|(name, (n, d))| {
                            one_of(
                                name,
                                format!("value:{n}/{d}"),
                                "value",
                                state.value == Ratio::new(*n, *d),
                            )
                        })
                        .collect(),
                ),
                sep(),
            ]
            .into_iter()
            .chain(note_verbs(state.dialogs))
            .collect(),
        ),
        sub("Notation", notation_verbs()),
        sub("Measures", measure_verbs(state.dialogs)),
        sub(
            "Transform",
            vec![
                transform(
                    "Transpose octave up",
                    json!({"name": "transpose", "semitones": 12}),
                ),
                transform(
                    "Transpose octave down",
                    json!({"name": "transpose", "semitones": -12}),
                ),
                transform(
                    "Transpose fifth up",
                    json!({"name": "transpose", "semitones": 7, "steps": 4}),
                ),
                transform(
                    "Transpose fifth down",
                    json!({"name": "transpose", "semitones": -7, "steps": -4}),
                ),
                sep(),
                transform("Invert", json!({"name": "invert"})),
                transform("Retrograde", json!({"name": "retrograde"})),
                sep(),
                transform("Augment", json!({"name": "stretch", "factor": [2, 1]})),
                transform("Diminish", json!({"name": "stretch", "factor": [1, 2]})),
                transform("Repeat", json!({"name": "repeat", "count": 2})),
                sep(),
                form("Transpose...", "transpose", state.dialogs),
                form("Stretch...", "stretch", state.dialogs),
                form("Repeat...", "repeat", state.dialogs),
            ],
        ),
    ])
}

/// **The File menu**: every application's ([`crate::chrome::file_menu`]),
/// with the page's own -- its paper, its setup and its text -- and the
/// exports between the score's writing and the close. Open and Save As ask
/// a form, so they are taken where the window has no dialogs.
fn file_menu(state: &State<'_>) -> Value {
    let paper = sub(
        "Paper",
        PAPERS
            .iter()
            .map(|p| {
                json!({
                    "label": p.name,
                    "verb": json!({"action": "page", "paper": p.name}).to_string(),
                    "group": "paper",
                    "checked": state.paper == Some(p.name),
                })
            })
            .collect(),
    );
    let orientation = sub(
        "Orientation",
        vec![
            json!({
                "label": "Portrait",
                "verb": json!({"action": "page", "landscape": false}).to_string(),
                "group": "orientation",
                "checked": !state.landscape,
            }),
            json!({
                "label": "Landscape",
                "verb": json!({"action": "page", "landscape": true}).to_string(),
                "group": "orientation",
                "checked": state.landscape,
            }),
        ],
    );
    let mut file = crate::chrome::file_menu(&crate::chrome::File {
        files: !state.over,
        saves: !state.over,
        recent: Some(super::dialogs::SCORES),
        own: vec![
            page_forms(state.dialogs)
                .into_iter()
                .chain([paper, orientation])
                .collect(),
            vec![
                form("Export MIDI...", "export_midi", state.dialogs),
                form("Export clip...", "export_clip", state.dialogs),
            ],
        ],
        ..crate::chrome::File::new(clausters_editing::verbs::SCORE)
    });
    for entry in file["menu"].as_array_mut().into_iter().flatten() {
        if matches!(entry["verb"].as_str(), Some("open_file" | "save_as"))
            && let Some(map) = entry.as_object_mut()
        {
            map.insert("enabled".into(), json!(state.dialogs));
        }
    }
    file
}

/// **What a pick asks for.**
#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    /// An edit: the editor's verb, as it is written.
    Act(Value),
    /// A step back through the history.
    Undo,
    /// A step forward.
    Redo,
    /// Everything on the page, selected.
    SelectAll,
    /// A form, opened over the window.
    Dialog(Form),
    /// A new score in place of this one.
    New,
    /// The score, written to its file.
    Save,
    /// The document let go of, the window staying with none.
    CloseFile,
    /// The window, closed -- asking first when the score has changes its
    /// file does not hold.
    Close,
    /// Play, or stop what plays.
    Play,
    /// A transport button: play or pause, or stop.
    Transport(crate::transport::Asked),
    /// Back to start.
    Rewind,
    /// On to the end.
    ToEnd,
    /// Whether a pass loops.
    Loop(bool),
    /// The window looks at the score this way.
    Layout(View),
    /// A press on empty staff writes a note, or stops writing one.
    Entry(bool),
    /// The value a note is entered with.
    Value(Ratio),
    /// **A file of Open Recent**, whose path comes with the pick
    /// ([`crate::chrome::recent_pick`]).
    Recent,
    /// A verb this menu never wrote.
    Unknown,
}

/// **What the verb a pick reported asks for**; `state` is the entry's state
/// after the pick, where it holds one.
#[must_use]
pub fn read(verb: &str, state: Option<i64>) -> Pick {
    if verb.starts_with('{') {
        return serde_json::from_str(verb).map_or(Pick::Unknown, Pick::Act);
    }
    if let Some(form) = verb.strip_prefix("dialog:") {
        return Form::named(form).map_or(Pick::Unknown, Pick::Dialog);
    }
    if let Some(view) = verb.strip_prefix("layout:").and_then(View::parse) {
        return Pick::Layout(view);
    }
    if let Some(value) = verb.strip_prefix("value:") {
        let ratio = value.split_once('/').and_then(|(n, d)| {
            let (n, d): (i64, i64) = (n.parse().ok()?, d.parse().ok()?);
            (n > 0 && d > 0).then(|| Ratio::new(n, d))
        });
        return ratio.map_or(Pick::Unknown, Pick::Value);
    }
    match verb {
        "undo" => Pick::Undo,
        "redo" => Pick::Redo,
        "select_all" => Pick::SelectAll,
        "new_file" => Pick::New,
        "open_file" => Pick::Dialog(Form::File(super::dialogs::File::Open)),
        crate::chrome::OPEN_RECENT => Pick::Recent,
        "save_as" => Pick::Dialog(Form::File(super::dialogs::File::SaveAs)),
        "save" => Pick::Save,
        "close_file" => Pick::CloseFile,
        "close" => Pick::Close,
        "play" => Pick::Play,
        "to_start" => Pick::Rewind,
        "to_end" => Pick::ToEnd,
        verb if verb.starts_with("tuplet_") => verb["tuplet_".len()..]
            .parse::<u32>()
            .map_or(Pick::Unknown, |count| {
                Pick::Act(json!({"action": "tuplet", "count": count}))
            }),
        verb if crate::transport::asked(verb).is_some() => {
            crate::transport::asked(verb).map_or(Pick::Unknown, Pick::Transport)
        }
        "loop" => Pick::Loop(state.is_none_or(|on| on != 0)),
        "entry" => Pick::Entry(state.is_none_or(|on| on != 0)),
        _ => Pick::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::score::verbs::Action;

    fn state() -> State<'static> {
        State {
            view: View::Page,
            entry: true,
            value: Ratio::new(1, 4),
            paper: Some("A4"),
            landscape: false,
            over: false,
            dialogs: true,
            document: true,
            looping: false,
            palettes: &[],
            history: None,
        }
    }

    /// Every entry of a menu, however deep.
    fn entries(menu: &Value, out: &mut Vec<Value>) {
        for entry in menu.as_array().into_iter().flatten() {
            match entry.get("menu") {
                Some(inner) => entries(inner, out),
                None if entry.is_object() => out.push(entry.clone()),
                None => {}
            }
        }
    }

    #[test]
    fn every_entry_that_edits_is_a_verb_the_editor_reads() {
        let mut all = Vec::new();
        entries(&menu(&state()), &mut all);
        for (_, menu) in item_menus(true) {
            entries(&menu, &mut all);
        }
        assert!(
            all.len() > 50,
            "the bar holds the application: {}",
            all.len()
        );
        for entry in &all {
            let verb = entry["verb"].as_str().expect("a verb");
            // the look and the preferences are the host's, which performs
            // them and tells no editor
            if crate::chrome::LOOK.contains(&verb)
                || [crate::preferences::VERB, crate::transport::MIDI_PORTS].contains(&verb)
            {
                continue;
            }
            // the MIDI output is the window's own, which `pick` takes
            // before it reads any other
            if verb == crate::transport::MIDI_OUTPUT {
                continue;
            }
            // the clipboard's are asked of the page, which the window's verbs
            // address, and it reports them itself
            if matches!(verb, "cut" | "copy" | "paste") {
                continue;
            }
            match read(verb, entry["checked"].as_bool().map(i64::from)) {
                Pick::Unknown => panic!("{verb} is a verb nothing reads"),
                Pick::Act(action) => {
                    serde_json::from_value::<Action>(action.clone())
                        .unwrap_or_else(|why| panic!("{action} is no verb of the editor: {why}"));
                }
                _ => {}
            }
        }
    }

    /// **With nothing open the bar is the same bar**: every menu is there,
    /// and only New, Open, Open Recent and Close are taken.
    #[test]
    fn a_window_with_no_document_keeps_its_menu_bar() {
        let open = menu(&state());
        let empty = menu(&State {
            document: false,
            ..state()
        });
        let titles = |bar: &Value| -> Vec<Value> {
            bar.as_array()
                .unwrap()
                .iter()
                .map(|m| m["label"].clone())
                .collect()
        };
        assert_eq!(titles(&empty), titles(&open));
        let mut all = Vec::new();
        entries(&empty, &mut all);
        let taken: Vec<&str> = all
            .iter()
            .filter(|e| e["enabled"] != false)
            .filter_map(|e| e["verb"].as_str())
            .collect();
        assert_eq!(
            taken,
            [
                "new_file",
                "open_file",
                "open_recent",
                "preferences",
                "close",
                "theme_light",
                "theme_dark",
                "theme_system"
            ]
        );
    }

    /// **The score's File menu is every application's**: the file's
    /// section on top, then the page's own and the exports, then the close.
    #[test]
    fn the_file_menu_is_every_application_s() {
        use crate::chrome::tests::{FILE_SECTION, file_labels};
        let labels = file_labels(&menu(&state()));
        assert_eq!(labels[..FILE_SECTION.len()], FILE_SECTION);
        assert_eq!(
            labels[FILE_SECTION.len()..],
            [
                "-",
                "Page Setup...",
                "Page Text...",
                "Paper",
                "Orientation",
                "-",
                "Export MIDI...",
                "Export Clip...",
                "-",
                "Preferences...",
                "-",
                "Close",
            ]
        );
        // Open and Save As ask a form: a window without dialogs has them off
        let bare = menu(&State {
            dialogs: false,
            ..state()
        });
        let mut all = Vec::new();
        entries(&bare, &mut all);
        for verb in ["open_file", "save_as"] {
            let entry = all.iter().find(|e| e["verb"] == verb).unwrap();
            assert_eq!(entry["enabled"], false, "{verb}");
        }
    }

    #[test]
    fn the_bar_shows_the_state_it_is_built_from() {
        let mut all = Vec::new();
        entries(&menu(&state()), &mut all);
        let on = |verb: &str| {
            all.iter()
                .find(|e| e["verb"] == verb)
                .and_then(|e| e["checked"].as_bool())
        };
        assert_eq!(on("layout:page"), Some(true));
        assert_eq!(on("layout:continuous"), Some(false));
        assert_eq!(on("value:1/4"), Some(true));
        assert_eq!(on("value:1/8"), Some(false));
        assert_eq!(on("entry"), Some(true));
        let a4 = all.iter().find(|e| e["label"] == "A4").unwrap();
        assert_eq!(a4["checked"], true);
    }

    #[test]
    fn a_pick_is_read_back_as_what_it_asks() {
        assert_eq!(read("undo", None), Pick::Undo);
        assert_eq!(
            read("layout:continuous", Some(1)),
            Pick::Layout(View::Continuous)
        );
        assert_eq!(read("value:1/8", Some(1)), Pick::Value(Ratio::new(1, 8)));
        assert_eq!(read("entry", Some(0)), Pick::Entry(false));
        assert_eq!(read("value:0/8", None), Pick::Unknown);
        assert_eq!(read("fold", None), Pick::Unknown);
        assert_eq!(read("dialog:page", None), Pick::Dialog(Form::Page));
        assert_eq!(read("save", None), Pick::Save);
        assert_eq!(read("play", None), Pick::Play);
        assert_eq!(read("loop", Some(1)), Pick::Loop(true));
        assert_eq!(read("dialog:fold", None), Pick::Unknown);
    }
}
