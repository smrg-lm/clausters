//! **Closing a window that may hold unsaved work**: one rule, for every
//! application.
//!
//! A window is closed by the close mark on its frame, by a desktop window's
//! Escape, or by a File menu's Close. Whether anything is lost depends on who
//! holds the work, and only that:
//!
//! - **A client keeps it** in its own objects -- the score, the sequence,
//!   the multitrack its handler takes back when the window goes -- and says
//!   so when it opens the window (`keeps`): the client can save it, read it,
//!   or open the window again, with its chrome or without. Closing loses
//!   nothing, so nothing is asked, and what becomes of the edited data is
//!   the client's to decide.
//! - **The window is the only holder** otherwise: in a standalone host, in
//!   one opened from a menu (the code editor's), and in one a client opened
//!   without keeping the work -- a sound file the window alone writes. There
//!   an editor with changes its file does not hold asks first -- Don't save,
//!   Cancel, Save -- and the window carries `ask_close`, so the host holds
//!   its close mark for the editor's answer, whichever close it is: the
//!   frame's mark, a dock's tab or its page's.
//!
//! Who opened the window is not the question: a client that keeps nothing
//! leaves the window as alone as a host's own, so the default is to ask.
//! The holder says which when it opens the editor
//! ([`Converse::asks_to_close`]); what each application adds is whether it
//! has something to lose ([`Converse::unsaved`]) and the form it asks in
//! ([`Converse::ask_before`]), which it builds with [`dialog`]. The verb and
//! the turn that reads it are here, so every editor closes by the same rule.
//!
//! **A window's file is not an edit.** What a verb does falls in one of three
//! classes, whatever the application: an edit of the document is an entry of
//! its history; the window's own state (the selection, the cursor, the zoom)
//! is none; and changing **which document the window holds** (File > New,
//! Open, Close file) is none either, since each document has a history of its
//! own: the one let go of takes its order with it, nothing walks back across
//! the change, and what would be lost is asked about here, as a close asks
//! ([`change_file`]). A Save and what waits for it are [`Leaving`].

use serde_json::{Value, json};

use clausters_editing::conversation::Correction;

use crate::turn::{Converse, Turned};

/// **What leads a window's title while it holds unsaved work**: the mark a
/// desktop's document windows wear, so a save or an edit since the last one
/// is seen before a close asks about it.
pub const UNSAVED_MARK: &str = "*";

/// **The title a window shows**: `title`, led by [`UNSAVED_MARK`] when the
/// window is the work's only holder ([`Converse::asks_to_close`]) and holds
/// work its file does not (`unsaved`). A window whose work a client holds
/// loses nothing by a close and wears no mark, as it asks nothing.
#[must_use]
pub fn shown_title(title: &str, asks: bool, unsaved: bool) -> String {
    if asks && unsaved {
        format!("{UNSAVED_MARK}{title}")
    } else {
        title.to_string()
    }
}

/// **The window's close**: what a window carrying `ask_close` reports when
/// its close mark is pressed, and the File menu's Close.
pub const VERB: &str = "close";

/// A question's three buttons, by the name each is numbered under after the
/// form's own prefix (`close:ok`): the one that goes on, `Save` in the close
/// form.
pub const SAVE: &str = "ok";
/// The one apart: `Don't save` in the close form, another name in the one a
/// save over a file asks in ([`OVER`]).
pub const DISCARD: &str = "discard";
/// Keep the window.
pub const CANCEL: &str = "cancel";

/// **What the close form was answered with.**
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Write the work, and close once it is written.
    Save,
    /// Let the work go and close.
    Discard,
    /// Keep the window, and the work in it.
    Cancel,
}

/// The answer a button of the close form is, by its name after the prefix.
#[must_use]
pub fn choice(button: &str) -> Option<Choice> {
    match button {
        SAVE => Some(Choice::Save),
        DISCARD => Some(Choice::Discard),
        CANCEL => Some(Choice::Cancel),
        _ => None,
    }
}

/// **A change of the document a window holds**, from its File menu: a new one
/// in its place, the one at a path, or none. Never an entry of a history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileChange {
    /// A new document, with no file yet.
    New,
    /// The document at this path.
    Open(String),
    /// No document: the window goes on empty.
    Close,
}

/// **What the close form is up for**, and what a Save it was answered with
/// goes on to, once the store is confirmed and only if nothing moved since.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Leaving {
    /// The window closes.
    Window,
    /// The window's document changes.
    File(FileChange),
}

/// **Which button of a [`Question`] loses something**, drawn as one that does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loses {
    /// Going on: the keys are then `Cancel`'s as it comes up.
    Accept,
    /// The button apart.
    Apart,
    /// Neither: whatever is answered, the document is as it was.
    Neither,
}

/// **A question asked before something is lost**: its title, over what the
/// window says is at stake, and what its buttons say beside `Cancel`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Question<'a> {
    pub title: &'a str,
    /// The button that goes on ([`SAVE`]).
    pub accept: &'a str,
    /// The button apart ([`DISCARD`]); none for a question with two answers.
    pub apart: Option<&'a str>,
    /// The button that leaves things as they are ([`CANCEL`]).
    pub cancel: &'a str,
    /// Which of the two loses something.
    pub loses: Loses,
}

/// **What the close form asks.**
pub const UNSAVED: Question = Question {
    title: "Save changes?",
    accept: "Save",
    apart: Some("Don't save"),
    cancel: "Cancel",
    loses: Loses::Apart,
};

/// **What a Save asks over a file that would lose something by it**: another
/// name keeps both ([`crate::on_disk`]).
pub const OVER: Question = Question {
    title: "Save over this file?",
    accept: "Save over it",
    apart: Some("Save as..."),
    cancel: "Cancel",
    loses: Loses::Accept,
};

/// **What a copy in another kind of file asks** where that kind has no place
/// for part of the document: another kind may.
pub const LEFT_OUT: Question = Question {
    title: "Leave part of it out?",
    accept: "Write the copy",
    apart: Some("Save as..."),
    cancel: "Cancel",
    loses: Loses::Neither,
};

/// **What is asked before files in a folder are written over**, by a verb
/// that names them itself: another folder keeps them.
pub const REPLACED: Question = Question {
    title: "Replace the files there?",
    accept: "Replace",
    apart: Some("Another folder..."),
    cancel: "Cancel",
    loses: Loses::Accept,
};

impl Question<'_> {
    /// The props that say it, for the dialog and for its three buttons by
    /// name: what a dialog is built with, and what one that asks several
    /// questions is corrected with as each comes up.
    #[must_use]
    pub fn props(&self, says: &str) -> Vec<(Option<&'static str>, Value)> {
        let asks = self.loses == Loses::Accept;
        let (apart, accept) = match self.loses {
            Loses::Accept => ("outline", "destructive"),
            Loses::Apart => ("destructive", "default"),
            Loses::Neither => ("outline", "default"),
        };
        let mut props = vec![(None, json!({"title": self.title, "description": says}))];
        props.extend(self.apart.map(|label| {
            (
                Some(DISCARD),
                json!({"label": label, "variant": apart, "default": false}),
            )
        }));
        props.push((
            Some(CANCEL),
            json!({"label": self.cancel, "variant": "outline", "default": asks}),
        ));
        props.push((
            Some(SAVE),
            json!({"label": self.accept, "variant": accept, "default": !asks}),
        ));
        props
    }
}

/// **The close form as a dialog**: an alert dialog, which asks before
/// anything is lost and is answered by its buttons alone -- titled with the
/// question ([`UNSAVED`]), `says` (what is not saved) under it, and `Don't
/// save` apart from `Cancel` and `Save`, which has the keys as it comes up.
/// `id` numbers a button by its name ([`SAVE`], [`DISCARD`], [`CANCEL`]);
/// the dialog itself is `dialog_id`.
#[must_use]
pub fn dialog(dialog_id: Option<i32>, says: &str, id: impl Fn(&str) -> Option<i32>) -> Value {
    asking(dialog_id, &UNSAVED, says, json!({}), id)
}

/// **A question before something is lost, as an alert dialog**: the one every
/// `question` is asked in, the props `accept` over its going on button's --
/// the form a quit asks in ([`crate::quitting`]) is this one over every
/// document.
#[must_use]
pub fn asking(
    dialog_id: Option<i32>,
    question: &Question,
    says: &str,
    accept: Value,
    id: impl Fn(&str) -> Option<i32>,
) -> Value {
    let spring = json!({"type": "separator", "weight": 1, "line": false});
    // the button apart at the start, the others at the end
    let (mut apart, mut end) = (Vec::new(), vec![spring]);
    for (name, mut props) in question.props(says) {
        let (Some(name), Some(map)) = (name, props.as_object_mut()) else {
            continue;
        };
        map.insert("type".into(), json!("button"));
        map.insert("id".into(), json!(id(name)));
        if name == SAVE
            && let Value::Object(accept) = &accept
        {
            map.extend(accept.clone());
        }
        match name {
            DISCARD => apart.push(props),
            _ => end.push(props),
        }
    }
    apart.extend(end);
    let buttons = json!({
        "type": "layout",
        "flow": "row",
        "hug": true,
        "pack": true,
        "margin": 0,
        "gap": FOOTER_GAP,
        "children": apart,
    });
    json!({
        "type": "layout",
        "id": dialog_id,
        "modal": true,
        "alert": true,
        "hug": true,
        "title": question.title,
        "description": says,
        "flow": "col",
        "children": [buttons],
    })
}

/// Between the buttons of a dialog's footer.
pub const FOOTER_GAP: &str = "gap_lg";

/// **The close form's widgets, numbered by the window's holder**: the
/// dialog and its three buttons. An application with no dialogs of its own
/// composes the form with these ([`held`]); one that has forms already asks
/// [`dialog`] among them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ids {
    /// The dialog.
    pub dialog: i32,
    /// `Save`.
    pub save: i32,
    /// `Don't save`.
    pub discard: i32,
    /// `Cancel`.
    pub cancel: i32,
}

impl Ids {
    /// Whether `widget` is one of the form's.
    #[must_use]
    pub fn contains(&self, widget: i64) -> bool {
        [self.dialog, self.save, self.discard, self.cancel]
            .iter()
            .any(|id| i64::from(*id) == widget)
    }

    /// The button named `name` ([`SAVE`], [`DISCARD`], [`CANCEL`]).
    #[must_use]
    pub fn button(&self, name: &str) -> Option<i32> {
        match name {
            SAVE => Some(self.save),
            DISCARD => Some(self.discard),
            CANCEL => Some(self.cancel),
            _ => None,
        }
    }

    /// **What a report from the form answers**: a button's click, or the
    /// dialog's own `cancel` (its close mark, Escape).
    #[must_use]
    pub fn read(&self, widget: i64, tag: &str) -> Option<Choice> {
        let is = |id: i32| i64::from(id) == widget;
        if is(self.dialog) {
            return (tag == "cancel").then_some(Choice::Cancel);
        }
        if tag != "click" {
            return None;
        }
        if is(self.save) {
            Some(Choice::Save)
        } else if is(self.discard) {
            Some(Choice::Discard)
        } else if is(self.cancel) {
            Some(Choice::Cancel)
        } else {
            None
        }
    }
}

/// **The close form as a window holds it**: the dialog, closed -- in the
/// window from the start, so asking is a correction of its `open`
/// ([`shown`]) and nothing is defined.
#[must_use]
pub fn held(ids: &Ids, says: &str) -> Value {
    let mut form = dialog(Some(ids.dialog), says, |name| ids.button(name));
    form["open"] = json!(false);
    form
}

/// **What `form` is corrected with to ask `question`**, said as `says`, and
/// come up: one held dialog asks every question of a window that has no forms
/// of its own.
#[must_use]
pub fn asked(form: &Ids, question: &Question, says: &str) -> Vec<Correction> {
    let widget = |name: Option<&str>| name.map_or(Some(form.dialog), |name| form.button(name));
    (question.props(says).into_iter())
        .filter_map(|(name, props)| {
            Some(Correction {
                widget: i64::from(widget(name)?),
                props,
            })
        })
        .chain(shown(form, true))
        .collect()
}

/// The correction that puts the close form up, or takes it down.
#[must_use]
pub fn shown(ids: &Ids, up: bool) -> Vec<Correction> {
    vec![Correction {
        widget: i64::from(ids.dialog),
        props: json!({"open": i32::from(up)}),
    }]
}

/// **Whether a window asks before it closes** (its `ask_close` prop): only
/// when its holder said the window is the work's only one, and it has a form
/// to ask in.
#[must_use]
pub fn asks(holder_asks: bool, has_form: bool) -> bool {
    holder_asks && has_form
}

/// **Whether `editor`'s window asks before it closes**, by [`asks`]: the
/// one reading of it, which the host writes on every application's window
/// as it draws it, so no application's window can leave it out.
#[must_use]
pub fn window_asks<E: Converse + ?Sized>(editor: &E) -> bool {
    asks(editor.asks_to_close(), editor.has_close_form())
}

/// **A close asked of `editor`'s window**: at once, unless the window is the
/// work's only holder and has something to lose -- then the editor's form
/// asks. The reason it could not ask, or the corrections that show the form.
pub fn close<E: Converse>(
    editor: &mut E,
    out: &mut E::Outcome,
) -> (Option<String>, Vec<Correction>) {
    if editor.asks_to_close() && editor.unsaved() {
        return editor.ask_before(Leaving::Window, out);
    }
    out.set_close(true);
    (None, Vec::new())
}

/// **A change of the document in `editor`'s window** (File > New, Open, Close
/// file): at once, unless the window is the work's only holder and has
/// something to lose -- then the form a close asks in asks first. A window a
/// client holds hands the document back, so nothing is lost and nothing is
/// asked.
pub fn change_file<E: Converse>(
    editor: &mut E,
    change: FileChange,
    out: &mut E::Outcome,
) -> (Option<String>, Vec<Correction>) {
    if editor.asks_to_close() && editor.loses(&change) {
        return editor.ask_before(Leaving::File(change), out);
    }
    editor.change_now(change, out);
    (None, Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::turn::{self, Event, Kind};
    use clausters_editing::conversation::{Answer, Conversation};

    #[derive(Debug, Default)]
    struct Out {
        turn: Kind,
        answer: Option<Answer>,
        seq: i64,
        redo: bool,
        to_state: Option<usize>,
        changed: bool,
        version: i64,
        close: bool,
    }
    turn::turned!(Out);

    /// An editor with nothing of its own but what the rule asks of one.
    struct Any {
        conversation: Conversation,
        unsaved: bool,
        alone: bool,
    }

    impl Converse for Any {
        type Outcome = Out;
        fn conversation(&mut self) -> &mut Conversation {
            &mut self.conversation
        }
        fn window_id(&self) -> Option<i32> {
            Some(1)
        }
        fn closed(&mut self) {}
        fn owns(&self, _widget: i64, _tag: &str) -> bool {
            false
        }
        fn resync(&mut self, _widget: i64) -> Vec<Correction> {
            Vec::new()
        }
        fn route(
            &mut self,
            _widget: i64,
            _tag: &str,
            _values: &[Value],
            _out: &mut Out,
        ) -> (Option<String>, Vec<Correction>) {
            (None, Vec::new())
        }
        fn asks_to_close(&self) -> bool {
            self.alone
        }
        fn unsaved(&self) -> bool {
            self.unsaved
        }
    }

    /// **Only a window that asks before it closes wears the unsaved mark**,
    /// and only while it holds unsaved work.
    #[test]
    fn the_unsaved_mark_leads_the_title_of_a_window_that_would_ask() {
        assert_eq!(shown_title("song", true, true), "*song");
        assert_eq!(shown_title("song", true, false), "song");
        assert_eq!(
            shown_title("song", false, true),
            "song",
            "a client holds it"
        );
    }

    fn closed(unsaved: bool, alone: bool) -> Out {
        let mut editor = Any {
            conversation: Conversation::new(0),
            unsaved,
            alone,
        };
        let event = Event {
            addr: "/gui_event".into(),
            args: vec![json!(1), json!(7), json!(0), json!(VERB)],
        };
        turn::turn(&mut editor, &event, 0)
    }

    /// **Any editor closes by the rule**: at once, unless its window is the
    /// work's only holder and has something to lose -- and one with no form
    /// to ask in then says so and stays.
    #[test]
    fn every_editor_closes_by_one_rule() {
        for (unsaved, alone) in [(false, false), (true, false), (false, true)] {
            let out = closed(unsaved, alone);
            assert!(out.close, "unsaved {unsaved}, alone {alone}");
            assert_eq!(out.turn, Kind::Route);
        }
        let out = closed(true, true);
        assert!(!out.close, "the only holder, with something to lose");
        let why = match out.answer {
            Some(Answer::Push { reason, .. }) | Some(Answer::Ack { reason, .. }) => reason,
            _ => None,
        }
        .expect("a reason");
        assert!(why.contains("not saved"), "{why}");
    }

    #[test]
    fn the_form_numbers_its_three_buttons_and_reads_them_back() {
        let ids = |name: &str| {
            Some(match name {
                SAVE => 1,
                DISCARD => 2,
                _ => 3,
            })
        };
        let form = dialog(Some(9), "Unsaved.", ids);
        assert_eq!(form["id"], 9);
        assert_eq!(
            (&form["modal"], &form["alert"]),
            (&json!(true), &json!(true))
        );
        assert_eq!(
            (&form["title"], &form["description"]),
            (&json!(UNSAVED.title), &json!("Unsaved."))
        );
        let buttons = form["children"][0]["children"].as_array().unwrap();
        let labels: Vec<&str> = buttons.iter().filter_map(|b| b["label"].as_str()).collect();
        assert_eq!(labels, ["Don't save", "Cancel", "Save"]);
        assert_eq!(buttons[3]["default"], true, "Save has the keys");
        assert_eq!(choice("ok"), Some(Choice::Save));
        assert_eq!(choice("discard"), Some(Choice::Discard));
        assert_eq!(choice("cancel"), Some(Choice::Cancel));
        assert_eq!(choice("title"), None);
        assert!(asks(true, true) && !asks(false, true) && !asks(true, false));
    }

    /// **Only a button that loses something is drawn as one**, and where going
    /// on does, the keys are Cancel's.
    #[test]
    fn a_question_marks_the_button_that_loses_something() {
        let drawn = |question: Question| {
            let props = question.props("");
            let of = |name: &str| {
                let found = props.iter().find(|(of, _)| *of == Some(name));
                found.map_or(Value::Null, |(_, props)| props.clone())
            };
            let lost = |name: &str| of(name)["variant"] == "destructive";
            (lost(DISCARD), lost(SAVE), of(CANCEL)["default"] == true)
        };
        assert_eq!(drawn(UNSAVED), (true, false, false));
        assert_eq!(drawn(OVER), (false, true, true));
        assert_eq!(drawn(LEFT_OUT), (false, false, false));
    }

    /// The form a window holds is its dialog, closed, up by a correction,
    /// and its buttons and its own close are read back as the three answers.
    #[test]
    fn a_held_form_is_a_closed_dialog_and_reads_its_answers() {
        let ids = Ids {
            dialog: 21,
            save: 22,
            discard: 23,
            cancel: 24,
        };
        let form = held(&ids, "Unsaved.");
        assert_eq!(
            (
                form["id"].clone(),
                form["open"].clone(),
                form["modal"].clone()
            ),
            (json!(21), json!(false), json!(true))
        );
        let up = shown(&ids, true);
        assert_eq!(
            (up[0].widget, up[0].props.clone()),
            (21, json!({"open": 1}))
        );
        assert_eq!(ids.read(22, "click"), Some(Choice::Save));
        assert_eq!(ids.read(23, "click"), Some(Choice::Discard));
        assert_eq!(ids.read(24, "click"), Some(Choice::Cancel));
        assert_eq!(ids.read(21, "cancel"), Some(Choice::Cancel));
        assert_eq!(ids.read(22, "focus"), None);
        assert!(ids.contains(21) && !ids.contains(20) && !ids.contains(25));
    }
}
