use super::*;
use crate::host::guidef::GuiNode;
use crate::host::{ClientId, GUI_SET, Host, HostEffect};
use clausters_core::wire::osc::{OscMessage, OscPacket};
use serde_json::json;

fn request(props: Value) -> Request {
    Request::read(props.as_object().unwrap())
}

fn s(text: &str) -> OscType {
    OscType::String(text.into())
}

fn drawn(props: Value) -> Drawn {
    let mut d = Drawn::new(20, 1000, request(props), Recent::default());
    d.open();
    d
}

/// A listing of folder `path` holding files `names` and a folder `sub`.
fn listing(path: &str, names: &[&str]) -> Listing {
    let entry = |name: &str, dir: bool| crate::host::files::DirEntry {
        name: name.into(),
        dir,
        size: 0,
        modified: None,
    };
    Listing::ordered(
        path.into(),
        names
            .iter()
            .map(|n| entry(n, false))
            .chain([entry("sub", true)])
            .collect(),
    )
}

/// The props an answer sets on widget `id`, merged.
fn set_on(answer: &Answer, id: i32) -> Map<String, Value> {
    answer
        .set
        .iter()
        .filter(|(w, _)| *w == id)
        .flat_map(|(_, props)| props.iter().cloned())
        .collect()
}

/// The report an answer carries, as text.
fn report(answer: &Answer) -> Option<Vec<String>> {
    answer.report.as_ref().map(|r| {
        r.iter()
            .map(|a| match a {
                OscType::String(s) => s.clone(),
                other => format!("{other:?}"),
            })
            .collect()
    })
}

/// **What each mode offers in its file-type field.**
#[test]
fn a_request_offers_its_kinds_and_every_file_where_it_says() {
    let kinds = json!([["WAV", ["wav", "wave"]], ["FLAC", ["flac"]]]);
    let labels = |r: Request| -> Vec<String> { r.offers().into_iter().map(|o| o.label).collect() };
    assert_eq!(
        labels(request(json!({"kinds": kinds}))),
        [
            "All supported (*.wav, *.wave, *.flac)",
            "WAV (*.wav, *.wave)",
            "FLAC (*.flac)",
            "All files (*.*)"
        ]
    );
    assert_eq!(
        labels(request(json!({"mode": "save", "kinds": kinds}))),
        ["WAV (*.wav, *.wave)", "FLAC (*.flac)"]
    );
    assert_eq!(
        labels(request(
            json!({"mode": "save", "kinds": [["Python", ["py"]]], "all_files": 1})
        )),
        ["Python (*.py)", "All files (*.*)"]
    );
    assert!(request(json!({"mode": "folder"})).offers().is_empty());
    // the kinds also ride as the JSON a set carries a list as
    let carried = request(json!({"kinds": "[[\"MEI\", [\"mei\"]]]"}));
    assert_eq!(carried.kinds[0].extensions, ["mei"]);
}

/// **A save names the file as the kind chosen**, and with every file chosen
/// writes the name as typed; it opens in the folder of the file it writes.
#[test]
fn a_save_writes_the_kind_chosen() {
    let mut d = drawn(
        json!({"mode": "save", "kinds": [["MEI", ["mei"]]], "all_files": true,
        "path": "/scores/a.mei"}),
    );
    assert_eq!((d.dir.as_str(), d.typed.as_str()), ("/scores", "a.mei"));
    d.listed(1001, Ok(&listing("/scores", &["a.mei"])));
    d.event(1002, "b", &[]);
    assert_eq!(
        report(&d.event(1006, "click", &[])),
        Some(vec!["chosen".into(), "MEI".into(), "/scores/b.mei".into()])
    );
    assert!(!d.up, "a choice takes the dialog down");
    d.open();
    d.listed(1001, Ok(&listing("/scores", &["a.mei"])));
    d.event(1003, "", &[OscType::Int(1)]);
    d.event(1002, "notes.txt", &[]);
    assert_eq!(
        report(&d.event(1006, "click", &[])),
        Some(vec![
            "chosen".into(),
            ALL_FILES.into(),
            "/scores/notes.txt".into()
        ])
    );
}

/// A save with no name says so and stays up.
#[test]
fn a_save_with_no_name_says_so() {
    let mut d = drawn(json!({"mode": "save", "kinds": [["WAV", ["wav"]]]}));
    let answer = d.event(1006, "click", &[]);
    assert_eq!(answer.report, None);
    assert!(d.up);
    assert!(d.says.contains("name"));
}

/// **An open opens what is selected, or the path typed**, several at once
/// where it chooses several, and a pick accepts.
#[test]
fn an_open_opens_the_selection_or_the_path_typed() {
    let mut d = drawn(json!({"kinds": [["WAV", ["wav"]]], "multiple": true, "path": "/takes"}));
    assert_eq!(d.dir, "/takes");
    d.event(1001, "select", &[s("/takes/a.wav"), s("/takes/b.wav")]);
    assert_eq!(
        report(&d.event(1006, "click", &[])),
        Some(vec![
            "chosen".into(),
            "WAV".into(),
            "/takes/a.wav".into(),
            "/takes/b.wav".into()
        ])
    );
    d.open();
    d.event(1002, "/elsewhere/c.wav", &[]);
    let went = d.event(1006, "click", &[]);
    assert_eq!(set_on(&went, 1001)["path"], json!("/elsewhere"));
    let done = d.listed(1001, Ok(&listing("/elsewhere", &["c.wav"])));
    assert_eq!(report(&done).unwrap()[2], "/elsewhere/c.wav");
    d.open();
    assert_eq!(
        report(&d.event(1001, "pick", &[s("/takes/d.wav")])).unwrap()[2],
        "/takes/d.wav"
    );
}

/// **A folder typed as the name is gone into**, as one selected in the list
/// is, by an open and by a save: from the root or in the folder shown, with
/// its separator at the end or not. Nothing is reported and the name is spent.
#[test]
fn a_folder_typed_as_the_name_is_gone_into() {
    for props in [
        json!({"kinds": [["WAV", ["wav"]]], "path": "/takes"}),
        json!({"mode": "save", "kinds": [["WAV", ["wav"]]], "all_files": 1, "path": "/takes"}),
    ] {
        for typed in ["/other/sub", "/other/sub/"] {
            let mut d = drawn(props.clone());
            if d.request.mode == Mode::Save {
                d.event(1003, "", &[OscType::Int(1)]);
            }
            d.listed(1001, Ok(&listing("/takes", &["a.wav"])));
            d.event(1002, typed, &[]);
            assert_eq!(d.event(1006, "click", &[]).report, None);
            assert_eq!(d.listed(1001, Ok(&listing("/other", &[]))).report, None);
            assert!(d.up);
            assert_eq!(d.typed, "", "{typed}");
        }
        let mut d = drawn(props);
        if d.request.mode == Mode::Save {
            d.event(1003, "", &[OscType::Int(1)]);
        }
        d.listed(1001, Ok(&listing("/takes", &["a.wav"])));
        d.event(1002, "sub", &[]);
        let went = d.event(1006, "click", &[]);
        assert_eq!(went.report, None);
        assert_eq!(set_on(&went, 1001)["path"], json!("/takes/sub"));
        assert_eq!(set_on(&went, 1002)["value"], json!(""));
        assert_eq!(d.dir, "/takes/sub");
    }
}

/// **Several files selected in the chooser are all chosen**: what the list
/// says of a selection, its paths and then its value, which is the last of
/// them, is read as it is sent; a file selected alone after it is that one.
#[test]
fn several_files_selected_are_all_chosen() {
    let mut d = drawn(json!({"kinds": [["WAV", ["wav"]]], "multiple": true, "path": "/takes"}));
    let select = |d: &mut Drawn, files: &[&str]| {
        let paths: Vec<OscType> = files.iter().map(|f| s(f)).collect();
        let last = *files.last().unwrap();
        d.event(1001, "select", &paths);
        d.event(1001, "entry", &[s(last)]);
        d.event(1001, last, &[]);
    };
    select(&mut d, &["/takes/a.wav"]);
    select(&mut d, &["/takes/a.wav", "/takes/b.wav"]);
    assert_eq!(
        report(&d.event(1006, "click", &[])).unwrap()[2..],
        ["/takes/a.wav", "/takes/b.wav"]
    );
    d.open();
    select(&mut d, &["/takes/a.wav", "/takes/b.wav"]);
    select(&mut d, &["/takes/b.wav"]);
    assert_eq!(
        report(&d.event(1006, "click", &[])).unwrap()[2..],
        ["/takes/b.wav"]
    );
}

/// **It opens again where the hand left it**, and a file chosen in a folder
/// left behind is forgotten.
#[test]
fn it_opens_again_where_the_hand_went() {
    let mut d = drawn(json!({"path": "/takes"}));
    d.event(1001, "/takes/a.wav", &[]);
    assert_eq!(d.typed, "a.wav");
    let left = d.event(1001, "path", &[s("/takes/old")]);
    assert_eq!(set_on(&left, 1002)["value"], json!(""));
    assert_eq!(set_on(&left, 1000 + BAR)["path"], json!("/takes/old"));
    d.event(1005, "click", &[]);
    d.open();
    assert_eq!(d.dir, "/takes/old");
}

/// A kind chosen filters the chooser to its extensions, every file to none.
#[test]
fn a_kind_chosen_filters_the_chooser() {
    let mut d = drawn(json!({"kinds": [["WAV", ["wav"]]]}));
    assert_eq!(
        d.event(1003, "", &[OscType::Float(1.0)]).set,
        vec![(1001, vec![("filter".into(), json!([]))])]
    );
    assert_eq!(
        d.event(1003, "0", &[]).set,
        vec![(1001, vec![("filter".into(), json!(["wav"]))])]
    );
}

/// **A folder is the one selected**, which the field says, or the one typed
/// there; with neither it is the one shown, which the empty field says too.
/// It lists folders alone and has no file type.
#[test]
fn a_folder_is_the_one_selected_or_typed_and_else_the_one_shown() {
    let mut d = drawn(json!({"mode": "folder", "path": "/docs"}));
    assert_eq!(d.filter(), [FOLDERS_ONLY]);
    assert!(!d.stand_in().to_string().contains("File type"));
    let chosen = |d: &mut Drawn| report(&d.event(1006, "click", &[])).unwrap()[2].clone();
    let field = |d: &Drawn| {
        let name = find(&d.stand_in(), 1002).unwrap();
        (name["value"].clone(), name["placeholder"].clone())
    };
    assert_eq!(field(&d), (json!(""), json!("/docs")));
    assert_eq!(chosen(&mut d), "/docs");

    let select = |d: &mut Drawn, path: &str| {
        d.event(1001, "select", &[]);
        d.event(1001, "entry", &[s(path)])
    };
    d.open();
    d.listed(1001, Ok(&listing("/docs", &[])));
    let on = select(&mut d, "/docs/sub");
    assert_eq!(set_on(&on, 1002)["value"], json!("sub"));
    assert_eq!(chosen(&mut d), "/docs/sub");

    // let go of, gone into or left, it is not the one chosen
    d.open();
    select(&mut d, "/docs/sub");
    select(&mut d, "");
    assert_eq!(chosen(&mut d), "/docs");
    d.open();
    select(&mut d, "/docs/sub");
    d.event(1001, "path", &[s("/docs/sub")]);
    assert_eq!(field(&d), (json!(""), json!("/docs/sub")));
    select(&mut d, "/docs/sub/deep");
    d.event(1000 + UP, "click", &[]);
    assert_eq!(chosen(&mut d), "/docs");

    // and one typed is, whatever was selected before
    d.open();
    select(&mut d, "/docs/sub");
    d.event(1002, "new", &[]);
    assert_eq!(chosen(&mut d), "/docs/new");
}

/// **An open goes into the folder selected**, and opens nothing: the file
/// selected before it is not what the hand is on.
#[test]
fn an_open_goes_into_the_folder_selected() {
    let mut d = drawn(json!({"path": "/takes"}));
    d.event(1001, "select", &[s("/takes/a.wav")]);
    d.event(1001, "entry", &[s("/takes/a.wav")]);
    d.event(1001, "select", &[]);
    let on = d.event(1001, "entry", &[s("/takes/sub")]);
    assert_eq!(set_on(&on, 1002)["value"], json!(""));
    let went = d.event(1006, "click", &[]);
    assert_eq!((went.report.is_none(), d.is_up()), (true, true));
    assert_eq!(set_on(&went, 1001)["path"], json!("/takes/sub"));
    d.event(1006, "click", &[]);
    assert!(d.says.contains("Select a file"), "{}", d.says);
}

/// **What is not seen selected is neither chosen nor acted on**: a hidden
/// folder left out again, one that is gone when its folder is listed again,
/// and a file another kind leaves out.
#[test]
fn what_is_not_seen_selected_is_let_go() {
    let mut d = drawn(json!({"mode": "folder", "path": "/docs"}));
    let rename = d.tool_id(Tool::Rename);
    d.event(1000 + HIDDEN, "click", &[]);
    d.event(1001, "entry", &[s("/docs/.cache")]);
    let hidden = d.event(1000 + HIDDEN, "click", &[]);
    assert_eq!(set_on(&hidden, rename)["enabled"], json!(false));
    assert_eq!((d.entry.as_deref(), d.typed.as_str()), (None, ""));

    d.event(1001, "entry", &[s("/docs/sub")]);
    d.listed(1001, Ok(&listing("/docs", &[])));
    assert_eq!(d.entry.as_deref(), Some("/docs/sub"), "still there");
    d.event(1001, "entry", &[s("/docs/gone")]);
    d.listed(1001, Ok(&listing("/docs", &[])));
    assert_eq!((d.entry.as_deref(), d.typed.as_str()), (None, ""));

    let mut d = drawn(json!({"path": "/takes", "kinds": [["WAV", ["wav"]], ["MEI", ["mei"]]]}));
    d.event(1001, "select", &[s("/takes/a.wav")]);
    d.event(1001, "entry", &[s("/takes/a.wav")]);
    let other = d.event(1003, "", &[OscType::Int(2)]);
    assert_eq!(set_on(&other, 1002)["value"], json!(""));
    assert!(d.selected.is_empty() && d.entry.is_none());
}

/// **A save makes folders and changes nothing else**: a new folder's name is
/// typed in the chooser, and the name field is the file's, left alone.
#[test]
fn a_save_only_makes_folders() {
    let mut d = drawn(json!({"mode": "save", "path": "/a/untitled.py"}));
    d.open();
    let tree = d.stand_in();
    assert_eq!(find(&tree, 1001).unwrap()["tools"], json!(["new_folder"]));
    assert!(!tree.to_string().contains("Rename") && !tree.to_string().contains("Delete"));
    let folder = d.event(d.tool_id(Tool::NewFolder), "click", &[]);
    let asked = set_on(&folder, 1001);
    assert_eq!(asked["tool"], json!("new_folder"));
    assert_eq!(asked["focus"], json!(1));
    assert!(set_on(&folder, 1002).is_empty());
    d.event(1001, "changed", &[s("")]);
    d.event(1001, "select", &[]);
    d.event(1001, "entry", &[s("/a/takes")]);
    assert_eq!(d.typed, "untitled.py");
}

/// **The tools are the chooser's, asked for by name**: a rename is enabled
/// over an entry, and the dialog says why one was refused.
#[test]
fn the_tools_ask_the_chooser_and_say_its_answer() {
    let mut d = drawn(json!({"path": "/a"}));
    let tree = d.stand_in();
    assert_eq!(
        find(&tree, 1001).unwrap()["tools"],
        json!(["new_folder", "rename"])
    );
    let rename = d.tool_id(Tool::Rename);
    assert_eq!(
        find(&tree, rename).unwrap()["enabled"],
        json!(false),
        "nothing is selected"
    );
    // a folder is renamed as a file is
    let on = d.event(1001, "entry", &[s("/a/takes")]);
    assert_eq!(set_on(&on, rename)["enabled"], json!(true));
    let asked = d.event(rename, "click", &[]);
    assert_eq!(set_on(&asked, 1001)["tool"], json!("rename"));
    // a file renamed is the one selected, and the name follows it
    let moved = d.event(1001, "select", &[s("/a/y.wav")]);
    assert_eq!(set_on(&moved, 1002)["value"], json!("y.wav"));
    // why it was refused is said, until it is typed again
    let why = "x.wav: there is one already.";
    d.event(1001, "refused", &[s("rename"), s(why)]);
    assert_eq!(d.says, why);
    d.event(1001, "unrefused", &[s("rename")]);
    assert_eq!(d.says, "");
    d.event(1001, "changed", &[s("/a/x.wav: busy")]);
    assert_eq!(d.says, "/a/x.wav: busy");
}

/// Escape, the close mark and Cancel report a cancel.
#[test]
fn a_cancel_is_reported() {
    let mut d = drawn(json!({}));
    assert_eq!(
        report(&d.event(1000, "cancel", &[])),
        Some(vec!["cancel".into()])
    );
    assert_eq!(
        d.event(1005, "click", &[]),
        Answer::default(),
        "down already"
    );
}

/// **A file saved is named for the kind it is written as**: another kind
/// chosen changes the name's extension, and a name typed with another kind's
/// is a file of that one.
#[test]
fn the_kind_and_the_name_of_a_save_say_the_same() {
    let kinds = json!([["Sequence", ["clseq"]], ["MIDI file", ["mid", "midi"]]]);
    let mut d = drawn(json!({"mode": "save", "kinds": kinds, "path": "/a/line.2.clseq"}));
    d.listed(1001, Ok(&listing("/a", &[])));
    let set = d.event(1000 + TYPE, "1", &[]);
    assert_eq!(set_on(&set, 1000 + NAME)["value"], json!("line.2.mid"));
    d.event(1000 + NAME, "line.2.clseq", &[]);
    let chosen = d.event(1006, "click", &[]);
    assert_eq!(report(&chosen).unwrap()[2], "/a/line.2.clseq");
    // a name of none of them takes the kind's
    d.open();
    d.listed(1001, Ok(&listing("/a", &[])));
    d.event(1000 + TYPE, "1", &[]);
    d.event(1000 + NAME, "line", &[]);
    let chosen = d.event(1006, "click", &[]);
    assert_eq!(report(&chosen).unwrap()[2], "/a/line.mid");
}

/// **A save over a file the folder holds asks first**, in a dialog over this
/// one that names it and has Cancel under the keys: nothing is written until
/// Replace is pressed there, and Escape answers no.
#[test]
fn a_save_over_a_file_asks_before_replacing_it() {
    let mut d = drawn(json!({"mode": "save", "kinds": [["WAV", ["wav"]]], "path": "/takes/a.wav"}));
    d.listed(1001, Ok(&listing("/takes", &["a.wav"])));
    let (question, yes, no) = (d.at(QUESTION), d.at(YES), d.at(NO));
    assert_eq!(find(&d.stand_in(), question).unwrap()["open"], json!(false));
    for refuse in [(question, "cancel"), (no, "click")] {
        let asked = d.event(1006, "click", &[]);
        assert_eq!(asked.report, None);
        let up = set_on(&asked, question);
        assert_eq!(up["open"], json!(true));
        assert!(up["title"].as_str().unwrap().contains("a.wav"));
        assert!(up["description"].as_str().unwrap().contains("/takes"));
        assert_eq!(set_on(&asked, yes)["label"], json!("Replace"));
        let tree = d.stand_in();
        assert_eq!(find(&tree, no).unwrap()["default"], json!(true));
        let let_go = d.event(refuse.0, refuse.1, &[]);
        assert_eq!((let_go.report.is_none(), d.is_up()), (true, true));
        assert_eq!(set_on(&let_go, question)["open"], json!(0));
    }
    d.event(1006, "click", &[]);
    let chosen = d.event(yes, "click", &[]);
    assert_eq!(report(&chosen).unwrap()[2], "/takes/a.wav");
    assert_eq!(set_on(&chosen, question)["open"], json!(0));
    // a new file is written at once
    d.open();
    d.listed(1001, Ok(&listing("/takes", &["a.wav"])));
    d.event(1002, "b", &[]);
    assert_eq!(
        report(&d.event(1006, "click", &[])).unwrap()[2],
        "/takes/b.wav"
    );
}

/// **A delete has no folder to fall back to**, in any mode: where a folder is
/// chosen the one shown may be the answer, and it is never what is deleted,
/// nor is a path typed.
#[test]
fn a_delete_is_never_of_the_folder_shown_or_of_one_typed() {
    for mode in ["open", "folder", "manage"] {
        let mut d = drawn(json!({"mode": mode, "path": "/home/ana"}));
        d.listed(1001, Ok(&listing("/home/ana", &[])));
        let nothing = |d: &mut Drawn| {
            let pressed = d.event(d.tool_id(Tool::Delete), "click", &[]);
            assert_eq!(d.asking, None, "{mode}");
            assert!(set_on(&pressed, 1001).is_empty(), "{mode}");
        };
        nothing(&mut d);
        d.event(1002, "/home/ana", &[]);
        nothing(&mut d);
        d.event(1001, "entry", &[s("/home/ana/sub")]);
        d.event(1001, "entry", &[s("")]);
        nothing(&mut d);
        // the chooser's own menu asks in the same dialog
        d.event(1001, "entry", &[s("/home/ana/sub")]);
        let asked = d.event(1001, "delete", &[s("/home/ana/sub")]);
        assert!(set_on(&asked, 1001).is_empty(), "{mode}");
        let title = set_on(&asked, d.at(QUESTION))["title"].clone();
        assert_eq!(title, json!("Delete the folder \"sub\"?"), "{mode}");
        let gone = d.event(d.at(YES), "click", &[]);
        assert_eq!(
            set_on(&gone, 1001)["change"],
            json!([{"op": "remove", "path": "/home/ana/sub"}]),
            "{mode}"
        );
    }
}

/// **A delete is asked about in the same dialog**, of the entry selected and
/// never of the folder it is in, and only its Delete asks the chooser.
#[test]
fn a_delete_asks_of_the_entry_selected() {
    let mut d = drawn(json!({"path": "/a"}));
    assert!(d.tool(Tool::Delete).set.iter().all(|(id, _)| *id == 1004));
    assert_eq!(d.asking, None, "nothing is selected");
    d.event(1001, "select", &[s("/a/b.mid")]);
    d.event(1001, "entry", &[s("/a/b.mid")]);
    let (question, yes, no) = (d.at(QUESTION), d.at(YES), d.at(NO));
    let asked = d.tool(Tool::Delete);
    assert!(set_on(&asked, 1001).is_empty());
    assert_eq!(
        set_on(&asked, question)["title"],
        json!("Delete the file \"b.mid\"?")
    );
    assert!(!set_on(&d.event(no, "click", &[]), 1001).contains_key("change"));
    d.tool(Tool::Delete);
    // what is selected meanwhile is not what was asked about
    d.event(1001, "entry", &[s("/a/takes")]);
    let gone = d.event(yes, "click", &[]);
    assert_eq!(
        set_on(&gone, 1001)["change"],
        json!([{"op": "remove", "path": "/a/b.mid"}])
    );
    d.event(1001, "select", &[]);
    d.event(1001, "entry", &[s("/a/takes")]);
    let asked = d.tool(Tool::Delete);
    assert_eq!(
        set_on(&asked, question)["title"],
        json!("Delete the folder \"takes\"?")
    );
}

/// **The storage on its own selects several entries, as a file explorer
/// does**, and they are deleted together, asked once: files and folders,
/// what each folder holds with it. A rename is of one entry.
#[test]
fn the_storage_deletes_every_entry_selected_asked_once() {
    let mut d = drawn(json!({"mode": "manage", "path": "/a"}));
    assert_eq!(find(&d.stand_in(), 1001).unwrap()["multiple"], json!(true));
    let one = drawn(json!({"path": "/a"}));
    assert_eq!(
        find(&one.stand_in(), 1001).unwrap()["multiple"],
        json!(false)
    );
    d.listed(1001, Ok(&listing("/a", &["b.mid", "c.wav"])));
    d.event(1001, "select", &[s("/a/b.mid"), s("/a/c.wav")]);
    let usable = d.event(1001, "entry", &[s("/a/sub"), s("/a/b.mid"), s("/a/c.wav")]);
    let rename = d.tool_id(Tool::Rename);
    assert_eq!(set_on(&usable, rename)["enabled"], json!(false), "of one");
    assert!(d.usable(Tool::Delete), "where the storage has it, a page's");
    let asked = d.tool(Tool::Delete);
    let words = set_on(&asked, d.at(QUESTION));
    assert_eq!(words["title"], json!("Delete these 3 entries?"));
    let says = words["description"].as_str().unwrap();
    assert!(says.starts_with("\"sub\", \"b.mid\" and \"c.wav\", in /a; the folder goes"));
    let gone = d.event(d.at(YES), "click", &[]);
    assert_eq!(
        set_on(&gone, 1001)["change"],
        json!([
            {"op": "remove", "path": "/a/sub"},
            {"op": "remove", "path": "/a/b.mid"},
            {"op": "remove", "path": "/a/c.wav"},
        ])
    );
    // the chooser's own delete names them all, and one is renamed again
    let asked = d.event(1001, "delete", &[s("/a/sub"), s("/a/b.mid")]);
    let title = set_on(&asked, d.at(QUESTION))["title"].clone();
    assert_eq!(title, json!("Delete these 2 entries?"));
    d.event(d.at(NO), "click", &[]);
    let one = d.event(1001, "entry", &[s("/a/b.mid")]);
    assert_eq!(set_on(&one, rename)["enabled"], json!(true));
}

/// **A save before its folder is listed, or to another folder**, is decided
/// once the folder is in: the dialog goes there first, the name kept.
#[test]
fn a_save_elsewhere_goes_there_first() {
    let mut d = drawn(json!({"mode": "save", "kinds": [["WAV", ["wav"]]], "path": "/takes/a.wav"}));
    d.event(1002, "/elsewhere/c", &[]);
    let went = d.event(1006, "click", &[]);
    assert_eq!(went.report, None);
    assert_eq!(set_on(&went, 1001)["path"], json!("/elsewhere"));
    assert_eq!(set_on(&went, 1002)["value"], json!("c.wav"));
    let done = d.listed(1001, Ok(&listing("/elsewhere", &[])));
    assert_eq!(report(&done).unwrap()[2], "/elsewhere/c.wav");
    // a folder that cannot be listed says why, and nothing is written
    d.open();
    d.event(1002, "/nowhere/c", &[]);
    d.event(1006, "click", &[]);
    let failed = d.listed(1001, Err("/nowhere: not found"));
    assert_eq!(failed.report, None);
    assert!(d.says.contains("not found"));
}

/// **A save of a name with no folder starts where the last file was**, in a
/// project or in none, as every dialog with nowhere of its own does.
#[test]
fn a_save_of_a_new_file_starts_in_the_folder_used_last() {
    let recent = Recent::default();
    recent.lock().unwrap().used("/takes/drums/kick.wav", false);
    let asked = request(json!({"mode": "save", "path": "untitled.mei"}));
    let mut d = Drawn::new(20, 1000, asked, recent);
    let opened = d.open();
    assert_eq!(set_on(&opened, 1001)["path"], json!("/takes/drums"));
    assert_eq!(set_on(&opened, 1002)["value"], json!("untitled.mei"));
}

/// **A save chosen notes its folder and not its file**, which is there only
/// once it is written, and may never be: the save can be called off.
#[test]
fn a_save_chosen_notes_its_folder_alone() {
    let recent = Recent::default();
    let asked = request(json!({"mode": "save", "path": "/takes/drums/new.wav"}));
    let mut d = Drawn::new(20, 1000, asked, recent.clone());
    d.open();
    let chosen = d.chosen(vec!["/takes/drums/new.wav".into()]);
    assert!(chosen.report.is_some());
    let mut recent = recent.lock().unwrap();
    assert_eq!(recent.files(&[]), [""; 0]);
    assert_eq!(recent.folders(), ["/takes/drums"]);
}

/// **A save opens with the name's stem selected**, so what is typed
/// replaces it and the extension stays.
#[test]
fn a_save_opens_with_the_stem_selected() {
    let mut d = Drawn::new(
        20,
        1000,
        request(json!({"mode": "save", "path": "/t/take.2.wav"})),
        Recent::default(),
    );
    let opened = d.open();
    assert_eq!(set_on(&opened, 1002)["select"], json!([0, 6]));
    assert!(d.stand_in().to_string().contains(r#""select":[0,6]"#));
    assert_eq!(files::stem_len(".bashrc"), 7);
    assert_eq!(files::stem_len("notes"), 5);
}

/// **The bar says where the chooser is, as its listing resolved it**, and
/// back, forward and up walk the folders the hand went through.
#[test]
fn back_forward_and_up_walk_where_the_hand_went() {
    let mut d = drawn(json!({}));
    let resolved = d.listed(1001, Ok(&listing("/home/ana", &[])));
    assert_eq!(set_on(&resolved, 1000 + BAR)["path"], json!("/home/ana"));
    assert_eq!(set_on(&resolved, 1000 + BACK)["enabled"], json!(false));
    d.event(1001, "path", &[s("/home/ana/sub")]);
    let up = d.event(1000 + UP, "click", &[]);
    assert_eq!(set_on(&up, 1001)["path"], json!("/home/ana"));
    let bar = d.event(1000 + BAR, GO, &[s("/home")]);
    assert_eq!(set_on(&bar, 1001)["path"], json!("/home"));
    assert_eq!(d.back, ["/home/ana", "/home/ana/sub", "/home/ana"]);
    let back = d.event(1000 + BACK, "click", &[]);
    assert_eq!(set_on(&back, 1001)["path"], json!("/home/ana"));
    assert_eq!(set_on(&back, 1000 + FORWARD)["enabled"], json!(true));
    let forward = d.event(1000 + FORWARD, "click", &[]);
    assert_eq!(set_on(&forward, 1001)["path"], json!("/home"));
    assert!(d.forward.is_empty());
}

/// **The path typed**: the field takes the bar's place with the path
/// selected; Enter goes where it says, Escape gives the bar back and the
/// dialog stays up.
#[test]
fn a_path_typed_goes_with_enter_and_escape_gives_the_bar_back() {
    let mut d = drawn(json!({"path": "/takes"}));
    let typing = d.event(1000 + BAR, EDIT, &[]);
    assert_eq!(set_on(&typing, 1000 + PLACE)["index"], json!(1));
    assert_eq!(set_on(&typing, 1000 + PATH)["select"], json!([0, 6]));
    d.event(1000 + PATH, "/scores/old", &[]);
    let went = d.event(1006, "click", &[]);
    assert_eq!(went.report, None, "Enter goes, it chooses nothing");
    assert_eq!(set_on(&went, 1001)["path"], json!("/scores/old"));
    assert_eq!(set_on(&went, 1000 + PLACE)["index"], json!(0));
    d.event(1000 + BAR, EDIT, &[]);
    let back = d.event(1000, "cancel", &[]);
    assert_eq!(back.report, None);
    assert!(d.up && !d.editing);
    assert_eq!(
        set_on(&back, 1001)["focus"],
        json!(1),
        "the keys back to the files"
    );
}

/// **The places go where they say**: the root first, and a folder an
/// open chose in offered by every dialog of the host, the next one
/// included, and marked while it is the folder shown.
#[test]
fn the_places_go_where_they_say_and_the_folders_used_are_shared() {
    let recent = Recent::default();
    let mut open = Drawn::new(20, 1000, request(json!({"path": "/takes"})), recent.clone());
    let mut save = Drawn::new(30, 2000, request(json!({"mode": "save"})), recent.clone());
    open.open();
    let to_root = open.event(1000 + PLACES, "select", &[OscType::Int(0)]);
    assert_eq!(open.dir, "/");
    assert_eq!(set_on(&to_root, 1000 + FILES)["path"], json!("/"));
    assert_eq!(set_on(&to_root, 1000 + PLACES)["selected"], json!([0]));
    assert_eq!(
        set_on(
            &open.event(1001, "path", &[s("/takes/drums")]),
            1000 + PLACES
        )["selected"],
        json!([])
    );
    open.event(1001, "pick", &[s("/takes/drums/kick.wav")]);
    let opened = save.open();
    let rows = set_on(&opened, 2000 + PLACES)["rows"].clone();
    let last = rows.as_array().and_then(|r| r.last()).cloned();
    assert_eq!(last, Some(json!(["drums"])), "the folder the open chose in");
    let n = rows.as_array().map_or(0, Vec::len) as i32;
    save.event(2000 + PLACES, "select", &[OscType::Int(n - 1)]);
    assert_eq!(save.dir, "/takes/drums");
    assert!(save.stand_in().to_string().contains("places"));
}

/// **The hidden files show on asking**, by the eye or its chord, and the
/// chooser's order and what it shows are kept for the next opening.
#[test]
fn the_hidden_files_and_the_order_are_kept_between_openings() {
    let mut d = drawn(json!({"path": "/takes"}));
    let tree = d.stand_in().to_string();
    assert!(tree.contains(HIDDEN_CHORD) && tree.contains("Show hidden files"));
    let shown = d.event(1000 + HIDDEN, "click", &[]);
    assert_eq!(set_on(&shown, 1001)["show_hidden"], json!(true));
    assert_eq!(set_on(&shown, 1000 + HIDDEN)["icon"], json!("eye"));
    d.event(1001, "sort", &[OscType::Int(2), s("down")]);
    d.event(1005, "click", &[]);
    d.open();
    let tree = d.stand_in();
    let files = find(&tree, 1001).expect("the chooser");
    assert_eq!(files["show_hidden"], json!(true));
    assert_eq!(files["sort"], json!([2, "down"]));
}

/// Node `id` of a stand-in.
fn find(tree: &Value, id: i32) -> Option<Value> {
    if tree["id"] == json!(id) {
        return Some(tree.clone());
    }
    tree["children"]
        .as_array()?
        .iter()
        .find_map(|c| find(c, id))
}

fn from() -> ClientId {
    ClientId::Udp("127.0.0.1:9".parse().unwrap())
}

fn def(host: &mut Host, json: &str) {
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: crate::host::GUI_DEF.into(),
            args: vec![OscType::Int(1), OscType::String(json.into())],
        }),
        from(),
    );
}

fn set(host: &mut Host, props: Vec<OscType>) {
    let mut args = vec![OscType::Int(20)];
    args.extend(props);
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_SET.into(),
            args,
        }),
        from(),
    );
}

const WINDOW: &str = r#"{"type":"window","title":"w","children":[
    {"id":20,"type":"file_dialog","mode":"save","kinds":[["WAV",["wav"]]],"path":"/takes/a.wav"}]}"#;

/// **The element in a window**: it stands in as the dialog the host draws,
/// opens on its `open`, answers its own widgets and reports what was chosen
/// as an event of the element, which goes to the window's client.
#[test]
fn a_file_dialog_in_a_window_reports_what_was_chosen() {
    let mut host = Host::new();
    def(&mut host, WINDOW);
    let base = host.file_dialogs[&20].base;
    assert!(
        host.registry.contains(base + FILES),
        "the chooser stands in"
    );
    assert_eq!(host.registry.get(20).unwrap().kind.as_str(), "layout");
    set(&mut host, vec![s("open"), OscType::Int(1)]);
    let info = host.registry.get(base + FILES).unwrap();
    assert_eq!(info.props.get("path"), Some(&json!("/takes")));
    // the chooser's folder listed, which the dialog hears
    for (def, widget, ask) in host.pending_listings() {
        assert!(host.deliver_listing(def, widget, ask.ticket, Ok(listing("/takes", &["a.wav"]))));
    }
    assert_eq!(
        host.registry.get(base + BAR).unwrap().props.get("path"),
        Some(&json!("/takes"))
    );
    let typed = host.event_message(base + NAME, 0, vec![s("b")]);
    assert!(host.deliver(1, &typed), "the dialog's own, heard by nobody");
    let click = host.event_message(base + ACCEPT, 0, vec![s("click")]);
    assert!(host.deliver(1, &click));
    let reported: Vec<OscMessage> = host
        .take_effects()
        .into_iter()
        .filter_map(|e| match e {
            HostEffect::Emit { def_id: 1, message } => Some(message),
            _ => None,
        })
        .collect();
    assert_eq!(reported.len(), 1);
    assert_eq!(reported[0].args[0], OscType::Int(20));
    assert_eq!(
        reported[0].args[3..],
        [s("chosen"), s("WAV"), s("/takes/b.wav")]
    );
}

/// **A window drawn again keeps the dialog as it stands**, and a window
/// without it forgets it and gives its ids back.
#[test]
fn a_window_drawn_again_keeps_the_dialog_and_one_without_it_forgets_it() {
    let mut host = Host::new();
    def(&mut host, WINDOW);
    set(&mut host, vec![s("open"), OscType::Int(1)]);
    let base = host.file_dialogs[&20].base;
    def(&mut host, WINDOW);
    assert_eq!(host.file_dialogs[&20].base, base);
    assert_eq!(
        host.registry.get(20).unwrap().props.get("open"),
        Some(&json!(true)),
        "still up"
    );
    def(&mut host, r#"{"type":"window","title":"w","children":[]}"#);
    assert!(host.file_dialogs.is_empty());
}

/// **The storage on its own has nothing to choose**: no name, no file type,
/// one button that closes it, and a file picked does nothing; what is
/// selected is what its tools act on.
#[test]
fn the_storage_on_its_own_chooses_nothing() {
    let mut d = drawn(json!({"mode": "manage", "path": "/"}));
    let tree = d.stand_in().to_string();
    for gone in [NAME, TYPE, CANCEL] {
        assert!(!tree.contains(&format!("\"id\":{}", 1000 + gone)), "{gone}");
    }
    d.listed(1001, Ok(&listing("/", &["a.wav"])));
    let mut all = d.open();
    for (tag, args) in [
        ("select", vec![s("/a.wav")]),
        ("entry", vec![s("/a.wav")]),
        ("pick", vec![s("/a.wav")]),
        ("path", vec![s("/sub")]),
    ] {
        all.set.extend(d.event(1001, tag, &args).set);
    }
    assert!(d.up, "a pick chooses nothing");
    assert!(
        set_on(&all, 1000 + NAME).is_empty() && set_on(&all, 1000 + TYPE).is_empty(),
        "what is not there is not set"
    );
    assert_eq!(
        report(&d.event(1000 + ACCEPT, "click", &[])),
        Some(vec!["cancel".into()])
    );
    assert!(!d.up);
}

/// **The host opens the storage over any window, and nobody hears of it**:
/// it is up once, stays up over a window its owner defines again, and as it
/// closes it leaves the window and gives its ids back.
#[test]
fn the_storage_opens_over_a_window_and_goes_as_it_closes() {
    let mut host = Host::new();
    let window = r#"{"type":"window","children":[{"id":2,"type":"text"}]}"#;
    let define = |host: &mut Host| {
        host.define(1, GuiNode::parse(window.as_bytes()).unwrap());
    };
    define(&mut host);
    let mut effects = Vec::new();
    host.open_storage(1, &mut effects);
    let id = host.storage_over(1).expect("the storage's dialog");
    assert_eq!(host.dialog(1).and_then(|d| d.id), Some(id));
    let focused = host.focused().map(|(window, _)| window);
    assert_eq!(focused, Some(1), "with the keys in it");
    host.open_storage(1, &mut effects);
    assert_eq!(host.file_dialogs.len(), 1, "one at a time");

    define(&mut host);
    assert_eq!(host.dialog(1).and_then(|d| d.id), Some(id), "it stays up");
    assert_eq!(host.registry.root_of(id), Some(1));

    let base = host.file_dialogs[&id].base;
    let close = host.event_message(base + ACCEPT, 0, vec![s("click")]);
    assert!(host.file_dialog_event(&close));
    assert!(host.dialog(1).is_none() && host.storage_over(1).is_none());
    assert!(!host.registry.contains(id) && !host.registry.contains(base));
    assert!(
        !host
            .pending_effects
            .iter()
            .any(|e| matches!(e, HostEffect::Emit { .. })),
        "the window's owner hears nothing"
    );
    define(&mut host);
    assert!(host.dialog(1).is_none(), "and it does not come back");
}

/// **The storage opens again where it was left**, though each time it is
/// another dialog, and the next file dialog starts there.
#[test]
fn the_storage_opens_again_in_the_folder_it_was_left_in() {
    let mut host = Host::new();
    let window = r#"{"type":"window","children":[{"id":2,"type":"text"}]}"#;
    host.define(1, GuiNode::parse(window.as_bytes()).unwrap());
    let mut effects = Vec::new();
    let shown = |host: &Host| {
        let id = host.storage_over(1).expect("the storage's dialog");
        let base = host.file_dialogs[&id].base;
        let files = host.registry.get(base + FILES).expect("its chooser");
        (base, files.props["path"].clone())
    };
    host.open_storage(1, &mut effects);
    let (base, at) = shown(&host);
    assert_eq!(at, "/");
    let into = host.event_message(base + FILES, 0, vec![s("path"), s("/song")]);
    assert!(host.file_dialog_event(&into));
    let close = host.event_message(base + ACCEPT, 0, vec![s("click")]);
    assert!(host.file_dialog_event(&close));
    host.open_storage(1, &mut effects);
    assert_eq!(shown(&host).1, "/song");
    assert_eq!(places::start(&host.recent), Some("/song".into()));
}

/// A window's files are the disk's, so its host offers no storage to manage,
/// whoever asks for the verb.
#[test]
fn a_window_s_host_offers_no_storage_of_its_own() {
    let host = Host::new();
    assert!(!host.offers(1, "opfs"));
    assert!(host.offers(1, "keys"));
}

/// An open of sound files, up, with `path` selected in it.
fn hearing(path: &str) -> (Drawn, Answer) {
    let mut d = drawn(json!({"mode": "open", "kinds": [["WAV", ["wav"]]], "path": "/takes"}));
    let files = d.at(FILES);
    d.listed(files, Ok(&listing("/takes", &["a.wav", "b.wav", "n.txt"])));
    let answer = d.event(files, "select", &[s(path)]);
    (d, answer)
}

fn header() -> clausters_apps::takes::Header {
    clausters_apps::takes::Header {
        frames: 72_000,
        channels: 2,
        rate: 48_000.0,
        codec: "wav".into(),
        sample_format: Some("int24".into()),
        tags: Vec::new(),
        time_reference: None,
    }
}

/// **The row stands where sound files are opened**, or any file is, and in
/// no other dialog.
#[test]
fn a_dialog_that_opens_sounds_has_the_row_they_are_heard_from() {
    let has = |props: Value| {
        let d = drawn(props);
        find(&d.stand_in(), d.at(SOUND_PLAY)).is_some()
    };
    assert!(has(json!({"kinds": [["WAV", ["wav"]]]})));
    assert!(has(json!({"mode": "open"})), "any file");
    assert!(!has(json!({"kinds": [["MIDI", ["mid"]]]})));
    assert!(!has(json!({"mode": "save", "kinds": [["WAV", ["wav"]]]})));
    assert!(!has(json!({"mode": "folder"})));
    assert!(!has(json!({"mode": "manage"})));
}

/// **A sound file selected is asked about, and its row says what it is**; a
/// word about a file selected no more is not shown.
#[test]
fn a_sound_selected_says_what_it_is() {
    let (mut d, answer) = hearing("/takes/a.wav");
    let about = |path: &str| Heard::About {
        path: path.into(),
        header: Ok(header()),
    };
    assert_eq!(answer.listen, [Listen::About("/takes/a.wav".into())]);
    assert_eq!(set_on(&answer, d.at(SOUND_PLAY))["enabled"], false);
    assert!(d.heard(&about("/takes/b.wav")).set.is_empty());
    let said = d.heard(&about("/takes/a.wav"));
    assert_eq!(
        set_on(&said, d.at(SOUND_SAYS))["text"],
        "48 kHz 24-bit stereo 0:01.500"
    );
    assert_eq!(set_on(&said, d.at(SOUND_PLAY))["enabled"], true);
    // a file that is no sound has nothing to hear
    let files = d.at(FILES);
    let answer = d.event(files, "select", &[s("/takes/n.txt")]);
    assert!(answer.listen.is_empty());
    assert_eq!(set_on(&answer, d.at(SOUND_PLAY))["enabled"], false);
}

/// **The button plays what is selected and stops it**, the level is the
/// row's own and kept, another selection stops what sounds, and why a file
/// did not sound is said.
#[test]
fn the_sound_selected_is_played_and_stopped() {
    let (mut d, _) = hearing("/takes/a.wav");
    let (play, level) = (d.at(SOUND_PLAY), d.at(SOUND_LEVEL));
    let read = Heard::About {
        path: "/takes/a.wav".into(),
        header: Ok(header()),
    };
    assert!(
        d.event(play, "click", &[]).listen.is_empty(),
        "not read yet"
    );
    d.heard(&read);
    let turned = d.event(level, "", &[OscType::Float(0.5)]);
    assert_eq!(turned.listen, [Listen::Level(0.5)]);
    let played = Listen::Play {
        path: "/takes/a.wav".into(),
        level: 0.5,
    };
    let answer = d.event(play, "click", &[]);
    assert_eq!(answer.listen, [played]);
    assert_eq!(set_on(&answer, play)["icon"], "square");
    assert_eq!(d.event(play, "click", &[]).listen, [Listen::Stop]);
    d.event(play, "click", &[]);
    let ended = d.heard(&Heard::Stopped(None));
    assert_eq!(set_on(&ended, play)["icon"], "play", "at its end");
    d.event(play, "click", &[]);
    let files = d.at(FILES);
    let other = d.event(files, "select", &[s("/takes/b.wav")]);
    assert_eq!(
        other.listen,
        [Listen::Stop, Listen::About("/takes/b.wav".into())]
    );
    let failed = d.heard(&Heard::Stopped(Some("no engine".into())));
    assert_eq!(set_on(&failed, d.at(SAYS))["text"], "no engine");
    // another dialog of the host opens at the level this one left
    let mut other = Drawn::new(3, 2000, d.request.clone(), d.recent.clone());
    let opened = other.open();
    assert_eq!(set_on(&opened, other.at(SOUND_LEVEL))["value"], 0.5);
    // closed and opened again: nothing selected, the level kept
    d.close();
    d.open();
    let row = d.stand_in();
    assert_eq!(find(&row, level).unwrap()["value"], 0.5);
    assert_eq!(find(&row, play).unwrap()["enabled"], false);
}

/// **Of several files, the row is of the one chosen last**, wherever the list
/// has it, and so is the name; a dialog closed leaves its row at rest.
#[test]
fn the_sound_row_is_of_the_file_chosen_last() {
    let mut d = drawn(json!({"kinds": [["WAV", ["wav"]]], "multiple": true, "path": "/takes"}));
    let mut asked = Vec::new();
    for (selected, last) in [
        (vec!["/takes/b.wav"], "/takes/b.wav"),
        (vec!["/takes/a.wav", "/takes/b.wav"], "/takes/a.wav"),
    ] {
        let paths: Vec<OscType> = selected.iter().map(|f| s(f)).collect();
        asked.extend(d.event(1001, "select", &paths).listen);
        asked.extend(d.event(1001, "entry", &[s(last)]).listen);
    }
    let about = |path: &str| Listen::About(path.into());
    assert_eq!(asked, [about("/takes/b.wav"), about("/takes/a.wav")]);
    assert_eq!(d.typed, "a.wav");
    let gone = d.close();
    assert_eq!(set_on(&gone, d.at(SOUND_PLAY))["enabled"], false);
    assert_eq!(
        set_on(&gone, d.at(SOUND_SAYS))["text"],
        "Select a sound file to hear it"
    );
}
