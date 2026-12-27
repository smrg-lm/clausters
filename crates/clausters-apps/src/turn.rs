//! **What a turn of any application's editor is**: the message a host sends,
//! what kind of turn it came to, and the entry a gesture leaves for the history.
//!
//! Every application answers a host the same way -- a message read by the
//! conversation, a gesture read in the structure's own vocabulary, an entry for
//! the history the caller keeps -- so the words for those are here once rather
//! than once per application.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use clausters_document::history::Direction;
use clausters_editing::conversation::{self, Answer, Conversation, Correction, Message, Turn};

/// The tag a pick in a window's menu bar is reported under.
pub const MENU: &str = "menu";

/// What kind of turn a message came to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// Not this editor's, or not an event at all.
    #[default]
    Nothing,
    /// This editor's window closed.
    Closed,
    /// A walk through the history, which the caller takes and then answers.
    Step,
    /// An edit made against a picture that is gone: refused, and the picture
    /// handed back.
    Stale,
    /// A gesture, read and answered.
    Route,
}

/// One structure's share of an entry to record: how to redo it, how to put it
/// back, and what makes two of them the same thing done the same way.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Leg {
    /// `{"edit": <payload>}`.
    pub forward: Value,
    /// The payload that puts the structure back, read before the edit landed.
    pub backward: Value,
    /// The coalesce key, empty for an edit that never coalesces.
    pub key: String,
    /// **The sources redoing this leg reads** -- the takes a list of parts
    /// names -- which the history holds for as long as the entry can be
    /// walked. Empty for a leg over no sources.
    #[serde(rename = "holdsForward", skip_serializing_if = "Vec::is_empty")]
    pub holds_forward: Vec<u64>,
    /// The sources undoing it reads.
    #[serde(rename = "holdsBackward", skip_serializing_if = "Vec::is_empty")]
    pub holds_backward: Vec<u64>,
}

/// An entry for the history the caller keeps: one gesture, however many edits
/// it took.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Record {
    /// What an undo menu calls it.
    pub label: String,
    /// The structure's legs, in the order they were applied.
    pub legs: Vec<Leg>,
}

/// One message from the host: its address and its arguments,
/// `<id> <seq> <version> <tag> <payload...>`.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Event {
    /// `"/gui_event"` or `"/gui_closed"`.
    pub addr: String,
    /// The arguments, in order.
    #[serde(default)]
    pub args: Vec<Value>,
}

/// A report's number as an integer, whichever way JSON spelled it.
pub(crate) fn int(value: &Value) -> i64 {
    value
        .as_i64()
        .or_else(|| value.as_f64().map(|f| f as i64))
        .unwrap_or(0)
}

/// **The number a panel's widget said**: its first value, or its tag when
/// the widget said it as a word.
pub(crate) fn spoken_number(tag: &str, values: &[Value]) -> Option<f64> {
    values
        .first()
        .and_then(Value::as_f64)
        .or_else(|| tag.parse::<f64>().ok())
}

/// **Whether a report is of the focus**, moved onto the widget or off it:
/// `"focus" 1|0`. The number is what tells it from a field whose text is the
/// word `focus`, which reports it alone.
pub(crate) fn of_focus(tag: &str, values: &[Value]) -> bool {
    tag == "focus" && values.first().is_some_and(Value::is_number)
}

/// **The text a field holds**, as it reports it: the report's tag, with no
/// values after it. `None` for a report of its focus.
pub(crate) fn typed<'a>(tag: &'a str, values: &[Value]) -> Option<&'a str> {
    (!of_focus(tag, values)).then_some(tag)
}

/// **A verb's named arguments**: the object a script handed it, or its
/// JSON text, as the host's wire carries the subject of a context menu's
/// entry (`{"span": 1}`); nothing when it was called with none (a menu, a
/// key) or with another shape.
pub(crate) fn verb_args<T: serde::de::DeserializeOwned>(values: &[Value]) -> Option<T> {
    let value = match values.first()? {
        Value::String(text) => serde_json::from_str::<Value>(text).ok()?,
        other => other.clone(),
    };
    value
        .is_object()
        .then(|| serde_json::from_value(value).ok())
        .flatten()
}

/// A report's number and its word, read as every value on the wire is
/// (`clausters_editing::intake`): a number written as text is that number.
pub(crate) use clausters_editing::intake::{number, text};

/// The fields every editor's outcome shares, so [`turn`] can fill them whatever
/// else an editor's own outcome carries.
pub trait Turned: Default {
    /// Starts an outcome at `version`.
    fn at(version: i64) -> Self;
    /// What kind of turn it was.
    fn set_turn(&mut self, turn: Kind);
    /// What the host is sent.
    fn set_answer(&mut self, answer: Answer);
    /// The stamp and the direction of a walk through the history.
    fn set_step(&mut self, seq: i64, direction: Direction);
    /// The version after the turn -- moved by a route that edited.
    fn version(&self) -> i64;
    /// Whether confirmation changes document contents.
    fn changed(&self) -> bool;
    /// Stamp a completed turn and its acknowledgement with the context version.
    fn confirm(&mut self, version: i64);
    /// Consume the correction answer after an aborted operation.
    fn take_answer(&mut self) -> Option<Answer>;
    /// The stamp of the gesture the answer acknowledges, when it has one.
    fn receipt(&self) -> Option<i64>;
    /// What the answer corrects of the window.
    fn corrections(&self) -> Vec<Correction>;
    /// Whether its holder closes the window ([`crate::closing`]).
    fn set_close(&mut self, close: bool);
}

/// Implements [`Turned`] for an outcome with the usual field names.
macro_rules! turned {
    ($outcome:ty) => {
        impl crate::turn::Turned for $outcome {
            fn at(version: i64) -> Self {
                Self {
                    version,
                    ..Self::default()
                }
            }
            fn set_turn(&mut self, turn: crate::turn::Kind) {
                self.turn = turn;
            }
            fn set_answer(&mut self, answer: clausters_editing::conversation::Answer) {
                self.answer = Some(answer);
            }
            fn set_step(&mut self, seq: i64, direction: clausters_document::history::Direction) {
                use clausters_document::history::Direction;
                self.seq = seq;
                self.redo = direction == Direction::Redo;
                self.to_state = match direction {
                    Direction::To(state) => Some(state),
                    _ => None,
                };
            }
            fn version(&self) -> i64 {
                self.version
            }
            fn changed(&self) -> bool {
                self.changed
            }
            fn take_answer(&mut self) -> Option<clausters_editing::conversation::Answer> {
                self.answer.take()
            }
            fn receipt(&self) -> Option<i64> {
                match self.answer {
                    Some(
                        clausters_editing::conversation::Answer::Ack { seq, .. }
                        | clausters_editing::conversation::Answer::Push { seq, .. },
                    ) => Some(seq),
                    _ => None,
                }
            }
            fn corrections(&self) -> Vec<clausters_editing::conversation::Correction> {
                match &self.answer {
                    Some(clausters_editing::conversation::Answer::Push { corrections, .. }) => {
                        corrections.clone()
                    }
                    _ => Vec::new(),
                }
            }
            fn confirm(&mut self, version: i64) {
                self.version = version;
                if let Some(
                    clausters_editing::conversation::Answer::Ack { doc_version, .. }
                    | clausters_editing::conversation::Answer::Push { doc_version, .. },
                ) = &mut self.answer
                {
                    *doc_version = version;
                }
            }
            fn set_close(&mut self, close: bool) {
                self.close = close;
            }
        }
    };
}
pub(crate) use turned;

/// **What an editor answers for, in one conversation turn.** Everything a turn
/// does that is not the editor's own -- reading the message, the history walk,
/// the refusal of a stale gesture, the acknowledgement -- is [`turn`]'s; these
/// are the parts that differ from one application to the next.
pub trait Converse {
    /// The editor's outcome.
    type Outcome: Turned;
    /// The conversation it keeps.
    fn conversation(&mut self) -> &mut Conversation;
    /// Its window, when it has one open.
    fn window_id(&self) -> Option<i32>;
    /// Its window closed.
    fn closed(&mut self);
    /// Whether `widget` is one of its own for a gesture with this tag.
    fn owns(&self, widget: i64, tag: &str) -> bool;
    /// **Whether `widget` is a button of one of its forms**: its click is what
    /// it does, and the value that rises and falls with the hand says nothing
    /// ([`crate::forms::read`]).
    fn is_button(&self, _widget: i64) -> bool {
        false
    }
    /// **Its list of the history** ([`crate::history_list`]), where its
    /// window has one: a row chosen there is a step of the window's.
    fn history_list(&self) -> Option<i32> {
        None
    }
    /// The corrections that put `widget` back as the structure has it.
    fn resync(&mut self, widget: i64) -> Vec<Correction>;
    /// One gesture read in the structure's own vocabulary: the reason it was
    /// refused, if it was, and the corrections the acknowledgement carries.
    /// What else it did goes on `out`.
    fn route(
        &mut self,
        widget: i64,
        tag: &str,
        values: &[Value],
        out: &mut Self::Outcome,
    ) -> (Option<String>, Vec<Correction>);
    /// **A carry let go over `widget`** (`"dropped" kind items place`,
    /// `values` its arguments after the tag): what the surface did with it,
    /// or the reason it did nothing, for a widget of its own that takes one;
    /// `None` for any other. A drop names no data a gesture was made
    /// against, so it is never stale.
    fn dropped(
        &mut self,
        _widget: i64,
        _values: &[Value],
        _out: &mut Self::Outcome,
    ) -> Option<Option<String>> {
        None
    }
    /// **What the window's widgets that keep with the document were left
    /// as** (`"kept"`, [`crate::chrome::remember`]), by their names: kept
    /// with the document where its file has room for it. An editor whose
    /// file has none leaves it to the project, by path, so by default it
    /// keeps nothing.
    fn kept(&mut self, _state: serde_json::Map<String, Value>) {}
    /// **Whether the window is the work's only holder**, so a close with
    /// something unsaved asks first ([`crate::closing`]). A client holds its
    /// own structure and loses nothing by a close, so by default no.
    fn asks_to_close(&self) -> bool {
        false
    }
    /// **Whether it has a form to ask in**: the close form, numbered by its
    /// holder. A window that asks without one could not ask at all.
    fn has_close_form(&self) -> bool {
        false
    }
    /// **Whether one of its forms is up**, waiting for the hand.
    fn asking(&self) -> bool {
        false
    }
    /// Whether the structure holds changes its file does not.
    fn unsaved(&self) -> bool {
        false
    }
    /// **Whether `change` lets go of work its file does not hold**: everything
    /// unsaved, where a window holds one document; a window that holds several
    /// says which of them goes.
    fn loses(&self, _change: &crate::closing::FileChange) -> bool {
        self.unsaved()
    }
    /// **Ask before `leaving`**: the editor's close form shown, or why it
    /// could not be. An editor that says it asks ([`asks_to_close`]) has one.
    ///
    /// [`asks_to_close`]: Self::asks_to_close
    fn ask_before(
        &mut self,
        _leaving: crate::closing::Leaving,
        _out: &mut Self::Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        (
            Some(
                "this window has changes that are not saved, and no form to ask about them".into(),
            ),
            Vec::new(),
        )
    }
    /// **The window's document changes**, nothing being lost by it: named on
    /// the turn for whoever drives the editor. Only an editor with file verbs
    /// is asked ([`crate::closing::change_file`]).
    fn change_now(&mut self, _change: crate::closing::FileChange, _out: &mut Self::Outcome) {}
    /// **The files on disk the window holds** ([`crate::on_disk`]), which it
    /// looks at when it comes back: none for an editor with no file.
    fn on_disk(&mut self) -> Vec<&mut crate::on_disk::OnDisk> {
        Vec::new()
    }
    /// **Whether the document of the file at `path` has unsaved work**: the
    /// window's, for a window of one file.
    fn unsaved_in(&self, _path: &str) -> bool {
        self.unsaved()
    }
    /// **The file at `path` read again**, which another program changed
    /// while the window had nothing unsaved in it: as the window's own open
    /// of it reads it, a new history with it.
    fn read_changed(&mut self, path: &str, out: &mut Self::Outcome) {
        self.change_now(crate::closing::FileChange::Open(path.into()), out);
    }
    /// **What went from where the editor keeps files of its own**, looked at
    /// as the window comes back, after the files it holds: a cache measured
    /// again (`out` carries the renders that make it), and what cannot be
    /// made again said, once. Nothing for an editor that keeps none.
    fn came_back(&mut self, _out: &mut Self::Outcome) -> Option<String> {
        None
    }
    /// **The question of which to keep** of the file at `path`, which another
    /// program changed while the window had unsaved work in it
    /// ([`crate::on_disk::CHANGED`]): only said, for a window with no form to
    /// ask it in.
    fn ask_changed(
        &mut self,
        path: &str,
        _out: &mut Self::Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let name = [crate::files::name(path).to_string()];
        (crate::on_disk::said(&name, &[], &[]), Vec::new())
    }
    /// A verb of the window itself -- a save, a play -- answered before the
    /// conversation reads the message; `true` when it was one.
    fn window_verb(
        &mut self,
        _message: &Message,
        _args: &[Value],
        _out: &mut Self::Outcome,
    ) -> bool {
        false
    }
    /// **Whether a pick in the window's menu bar is read as its verb**: the
    /// host reports one as `"menu" <verb>`, and for an editor whose entries
    /// are the verbs its keys and its tools say ([`crate::chrome`]) the two
    /// are one message -- Save is `save` from the menu and from Ctrl+S. An
    /// editor whose entries say something of their own reads them itself.
    fn reads_menu_as_verbs(&self) -> bool {
        true
    }
}

/// **One turn of an editor's conversation**: the message the host sent, read
/// and answered, the gesture in it handed to the editor's
/// [`Converse::route`].
pub fn turn<E: Converse>(editor: &mut E, event: &Event, version: i64) -> E::Outcome {
    let unwrapped;
    let mut args = &event.args;
    // **A menu entry is its verb**: `<id> <seq> <version> "menu" <verb>` is
    // read as `<id> <seq> <version> <verb>` from the window
    if editor.reads_menu_as_verbs()
        && args.get(3).and_then(Value::as_str) == Some(MENU)
        && args.len() > 4
        && editor.window_id().map(i64::from) == args.first().map(int)
    {
        let mut moved = args.clone();
        moved.remove(3);
        unwrapped = moved;
        args = &unwrapped;
    }
    // **A row of the history is a step to its state**, asked of the window
    // as an undo is
    let stepped;
    if let (Some(window), Some(list)) = (editor.window_id(), editor.history_list())
        && args.first().map(int) == Some(i64::from(list))
    {
        let tag = args.get(3).map(text).unwrap_or_default();
        let Some(verb) = crate::history_list::verb(&tag, args.get(4..).unwrap_or_default()) else {
            return E::Outcome::at(version);
        };
        let mut said = args.clone();
        said.truncate(3);
        said[0] = window.into();
        said.push(verb.into());
        stepped = said;
        args = &stepped;
    }
    let widget = args.first().map_or(0, int);
    let tag = args.get(3).map(text).unwrap_or_default();
    let window = editor.window_id();
    let message = Message {
        addr: event.addr.clone(),
        argc: args.len(),
        widget,
        seq: args.get(1).map_or(0, int),
        against: args.get(2).map_or(0, int),
        owns: editor.owns(widget, &tag),
        report: matches!(
            tag.as_str(),
            "press" | "release" | "marked" | "tracks_marked" | "curves_marked"
        ) || crate::transport::moves(&tag)
            || tag != "click" && editor.is_button(widget),
        tag,
        version,
        is_window: window.is_some()
            && (args.is_empty() || i64::from(window.unwrap_or_default()) == widget),
    };
    let mut out = E::Outcome::at(version);
    // **The window's close is every editor's**, by one rule
    if message.addr == "/gui_event" && message.is_window && message.tag == crate::closing::VERB {
        let (reason, corrections) = crate::closing::close(editor, &mut out);
        out.set_turn(Kind::Route);
        out.set_answer(conversation::answer(
            message.seq,
            out.version(),
            reason,
            corrections,
        ));
        return out;
    }
    // **The window came back**: what changed on disk meanwhile is read again
    // or asked about, by one rule too. One put away (`0`) asks for nothing
    if message.addr == "/gui_event" && message.is_window && message.tag == crate::on_disk::BACK {
        let (mut said, mut corrections) = (None, Vec::new());
        if args.get(4).map(int) == Some(1) {
            let found = crate::on_disk::news(editor.on_disk().into_iter());
            let ask = !editor.asking();
            let back = crate::on_disk::back(found, ask, |path| editor.unsaved_in(path));
            for path in &back.again {
                editor.read_changed(path, &mut out);
            }
            said = back.said;
            if let Some(path) = &back.ask {
                let (reason, shown) = editor.ask_changed(path, &mut out);
                corrections = shown;
                said = [said, reason]
                    .into_iter()
                    .flatten()
                    .reduce(|a, b| format!("{a}; {b}"));
            }
            let gone = editor.came_back(&mut out);
            said = [said, gone]
                .into_iter()
                .flatten()
                .reduce(|a, b| format!("{a}; {b}"));
        }
        out.set_turn(Kind::Route);
        out.set_answer(conversation::answer(
            message.seq,
            out.version(),
            said,
            corrections,
        ));
        return out;
    }
    // **What the window's widgets that keep with the document were left
    // as**, by one rule too: the editor keeps it where its file has room
    if message.addr == "/gui_event" && message.is_window && message.tag == crate::chrome::KEPT {
        if let Some(Value::Object(state)) = args.get(4).and_then(|v| match v {
            Value::String(text) => serde_json::from_str(text).ok(),
            other => Some(other.clone()),
        }) {
            editor.kept(state);
        }
        out.set_turn(Kind::Route);
        out.set_answer(conversation::answer(
            message.seq,
            out.version(),
            None,
            Vec::new(),
        ));
        return out;
    }
    // **A drop on a surface that takes it**, by one rule too
    if message.addr == "/gui_event"
        && message.tag == "dropped"
        && let Some(reason) = editor.dropped(widget, args.get(4..).unwrap_or_default(), &mut out)
    {
        out.set_turn(Kind::Route);
        out.set_answer(conversation::answer(
            message.seq,
            out.version(),
            reason,
            Vec::new(),
        ));
        return out;
    }
    if editor.window_verb(&message, args, &mut out) {
        return out;
    }
    match editor.conversation().read(&message) {
        Turn::Nothing => {}
        Turn::Closed => {
            out.set_turn(Kind::Closed);
            editor.closed();
        }
        Turn::Step { seq, direction } => {
            out.set_turn(Kind::Step);
            out.set_step(seq, direction);
        }
        Turn::Stale {
            widget,
            seq,
            reason,
        } => {
            out.set_turn(Kind::Stale);
            let corrections = editor.resync(widget);
            out.set_answer(conversation::answer(
                seq,
                version,
                Some(reason),
                corrections,
            ));
        }
        Turn::Route { widget, seq } => {
            out.set_turn(Kind::Route);
            let values = args.get(4..).unwrap_or_default();
            let (reason, corrections) = editor.route(widget, &message.tag, values, &mut out);
            let after = out.version();
            editor.conversation().applied(after);
            out.set_answer(conversation::answer(seq, after, reason, corrections));
        }
    }
    out
}
