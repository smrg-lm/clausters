//! **The host's side of the file dialog**: a `file_dialog` in a tree
//! replaced by what its presenter stands it in with, its `open` and its
//! request set over the wire, what its own widgets say answered here, and
//! its report delivered as an event of the element.
//!
//! **The storage's own dialog** is here too ([`Host::open_storage`]): the one
//! file dialog no caller asked for, put in over whichever window performed
//! the `opfs` verb and freed as it closes.

#[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
use clausters_apps::takes::Heard;
use clausters_apps::takes::Listen;
use clausters_core::wire::osc::{OscMessage, OscType};
use serde_json::{Map, Value, json};

use super::{Answer, Drawn, IDS, KIND, Presenter, Request, flag};
use crate::host::files::Listing;
use crate::host::guidef::GuiNode;
use crate::host::{Host, HostEffect, diag};

/// **One file dialog the host presents**: what presents it, the props it
/// was asked with, and the block of ids its widgets take.
#[derive(Debug)]
pub(crate) struct Presented {
    presenter: Box<dyn Presenter + Send>,
    props: Map<String, Value>,
    pub(super) base: i32,
    /// **Where the keys go once the tree is in**: a dialog a def opened
    /// gives them to its first stop after the window settles its own.
    keys: Option<i32>,
    /// The window the host opened it over, for the storage's own dialog,
    /// whose report is the host's and not a caller's.
    over: Option<i32>,
}

/// The props that are the request's, set over the wire as they are defined.
const REQUEST: [&str; 7] = [
    "mode",
    "kinds",
    "all_files",
    "multiple",
    "path",
    "title",
    "accept",
];

impl Host {
    /// **Every `file_dialog` in `node` stood in for** by its presenter, as
    /// the tree is defined: the same element keeps its presenter, and with
    /// it where the hand was, across a window drawn again. An `open` the
    /// def states is taken; a def that states none leaves the dialog as it
    /// stands.
    pub(in crate::host) fn present_file_dialogs(&mut self, node: &mut GuiNode) {
        if node.kind == KIND {
            let Some(id) = node.id else {
                return diag::warn!("{KIND}: a file dialog needs an id");
            };
            let request = Request::read(&node.props);
            if !self.file_dialogs.contains_key(&id) {
                let Some(base) = self
                    .widget_ids
                    .alloc_block(IDS)
                    .and_then(|b| i32::try_from(b).ok())
                else {
                    return diag::warn!("{KIND} {id}: the host's widget ids are spent");
                };
                let presenter =
                    Box::new(Drawn::new(id, base, request.clone(), self.recent.clone()));
                self.file_dialogs.insert(
                    id,
                    Presented {
                        presenter,
                        props: Map::new(),
                        base,
                        keys: None,
                        over: None,
                    },
                );
            }
            let Some(shown) = self.file_dialogs.get_mut(&id) else {
                return;
            };
            shown.props = node.props.clone();
            shown.presenter.update(request);
            match node.props.get("open").map(flag) {
                Some(true) if !shown.presenter.is_up() => {
                    shown.keys = shown
                        .presenter
                        .open()
                        .set
                        .into_iter()
                        .find(|(_, props)| props.iter().any(|(k, _)| k == "focus"))
                        .map(|(id, _)| id);
                }
                Some(true) => {}
                Some(false) => {
                    // what it played stops once the tree is in
                    let _ = shown.presenter.close();
                }
                None => {}
            }
            match serde_json::from_value::<GuiNode>(shown.presenter.stand_in()) {
                Ok(stand_in) => *node = stand_in,
                Err(e) => diag::warn!("{KIND} {id}: {e}"),
            }
            return;
        }
        for child in &mut node.children {
            self.present_file_dialogs(child);
        }
    }

    /// **The storage's own dialog opened over window `window`** (the `opfs`
    /// verb): the file dialog with nothing to choose, where a hand makes,
    /// renames and deletes what is stored and copies files in and out. It is
    /// in the window's tree as any dialog is and no caller's: it answers to
    /// the host, which frees it as it closes. Nothing happens under another
    /// dialog.
    pub(in crate::host) fn open_storage(&mut self, window: i32, effects: &mut Vec<HostEffect>) {
        if self.window_def(window).is_none() || self.dialog(window).is_some() {
            return;
        }
        let Some(id) = self
            .widget_ids
            .alloc_block(1)
            .and_then(|id| i32::try_from(id).ok())
        else {
            return diag::warn!("the storage's dialog: the host's widget ids are spent");
        };
        // it is made anew each time, so where it was left is the host's to say
        let left = (self.recent.lock().ok()).and_then(|r| r.here().map(str::to_string));
        let path = left.unwrap_or_else(|| "/".into());
        let asked = json!({"mode": "manage", "title": "OPFS", "path": path, "open": 1});
        let mut node = storage_node(id, asked);
        self.present_file_dialogs(&mut node);
        if let Some(shown) = self.file_dialogs.get_mut(&id) {
            shown.over = Some(window);
        }
        if self.put_over(window, &node, effects) {
            self.focus_opened_file_dialogs(effects);
        }
    }

    /// **A window defined again under the storage's own dialog keeps it**: its
    /// owner's tree does not name it, so it is put back as it stands.
    pub(in crate::host) fn keep_storage(&mut self, window: i32, node: &mut GuiNode) {
        for (id, shown) in &self.file_dialogs {
            if shown.over == Some(window) {
                let mut props = shown.props.clone();
                props.remove("open");
                node.children.push(storage_node(*id, Value::Object(props)));
            }
        }
    }

    /// **The keys given to the dialogs a def just opened**, once the window
    /// is in and has settled where its own go.
    pub(in crate::host) fn focus_opened_file_dialogs(&mut self, effects: &mut Vec<HostEffect>) {
        let keys: Vec<i32> = self
            .file_dialogs
            .values_mut()
            .filter_map(|shown| shown.keys.take())
            .collect();
        for id in keys {
            self.set_props(id, vec![("focus".into(), Value::from(1))], effects);
        }
    }

    /// **A set of a file dialog**: its `open`, and what it asks; answers the
    /// props that are neither, which are its stand-in's.
    pub(in crate::host) fn set_file_dialog(
        &mut self,
        id: i32,
        props: Vec<(String, Value)>,
        effects: &mut Vec<HostEffect>,
    ) -> Vec<(String, Value)> {
        let mut rest = Vec::new();
        let mut opened = None;
        let mut asked = false;
        let Some(shown) = self.file_dialogs.get_mut(&id) else {
            return props;
        };
        for (key, value) in props {
            if key == "open" {
                opened = Some(flag(&value));
            } else if REQUEST.contains(&key.as_str()) {
                shown.props.insert(key, value);
                asked = true;
            } else {
                rest.push((key, value));
            }
        }
        if asked {
            shown.presenter.update(Request::read(&shown.props));
        }
        let answer = match opened {
            Some(true) => shown.presenter.open(),
            Some(false) => shown.presenter.close(),
            None => Answer::default(),
        };
        self.answer_file_dialog(id, answer, effects);
        rest
    }

    /// **An event of a file dialog's own widgets**, which no client hears:
    /// `true` when it was one.
    pub(in crate::host) fn file_dialog_event(&mut self, message: &OscMessage) -> bool {
        let Some(OscType::Int(widget)) = message.args.first() else {
            return false;
        };
        let Some((&id, _)) = self
            .file_dialogs
            .iter()
            .find(|(_, shown)| shown.presenter.owns(*widget))
        else {
            return false;
        };
        let (tag, args) = match message.args.get(3) {
            Some(OscType::String(tag)) => (tag.as_str(), message.args.get(4..).unwrap_or(&[])),
            _ => ("", message.args.get(3..).unwrap_or(&[])),
        };
        let answer = match self.file_dialogs.get_mut(&id) {
            Some(shown) => shown.presenter.event(*widget, tag, args),
            None => return false,
        };
        let mut effects = Vec::new();
        self.answer_file_dialog(id, answer, &mut effects);
        self.pending_effects.extend(effects);
        true
    }

    /// Whether widget `widget` is one of a file dialog's, which hears what
    /// its folder holds.
    pub(in crate::host) fn file_dialog_hears(&self, widget: i32) -> bool {
        self.file_dialogs
            .values()
            .any(|shown| shown.presenter.owns(widget))
    }

    /// **A file dialog's chooser listed its folder**: the dialog told, and
    /// what it answers carried out with the host's next effects.
    pub(in crate::host) fn file_dialog_listed(
        &mut self,
        widget: i32,
        listing: Result<&Listing, &str>,
    ) {
        let Some((&id, shown)) = self
            .file_dialogs
            .iter_mut()
            .find(|(_, shown)| shown.presenter.owns(widget))
        else {
            return;
        };
        let answer = shown.presenter.listed(widget, listing);
        let mut effects = Vec::new();
        self.answer_file_dialog(id, answer, &mut effects);
        self.pending_effects.extend(effects);
    }

    /// **What a presenter answered, carried out**: its widgets set, and its
    /// report delivered as an event of element `id` -- to what this host
    /// owns, or to the client whose window it is.
    fn answer_file_dialog(&mut self, id: i32, answer: Answer, effects: &mut Vec<HostEffect>) {
        for (widget, props) in answer.set {
            self.set_props(widget, props, effects);
        }
        for ask in answer.listen {
            self.listen(id, ask);
        }
        self.listening_settled();
        let Some(report) = answer.report else {
            return;
        };
        // the storage's own dialog has no caller: it closed, so it goes
        if self.file_dialogs.get(&id).is_some_and(|d| d.over.is_some()) {
            return self.free_own(id, effects);
        }
        let Some(def_id) = self.registry.root_of(id) else {
            return;
        };
        self.report(def_id, id, report, effects);
    }

    /// **What file dialog `id` asks of the sound file selected in it**, on
    /// the applications' engine, opened the first time it is asked for: the
    /// one engine this host always has, on the machine the files are on,
    /// whatever server a script plays on. A file dialog is heard one at a
    /// time, the last that asked.
    fn listen(&mut self, id: i32, ask: Listen) {
        self.listening = Some(id);
        self.ask_listening(ask);
    }

    /// `ask` handed to the applications' engine; one that cannot be is said
    /// where the dialog says things.
    fn ask_listening(&mut self, ask: Listen) {
        #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
        if let Err(why) = self
            .audio_host()
            .ask(crate::host::audio_app::ToApp::Listen(ask))
        {
            diag::warn!("{KIND}: the file selected cannot be heard: {why}");
        }
        #[cfg(not(any(not(target_arch = "wasm32"), feature = "apps")))]
        let _ = ask;
    }

    /// **A dialog that closed, or whose element is gone, is heard no more**:
    /// what sounded stops and is let go of.
    fn listening_settled(&mut self) {
        let up = |id: i32| {
            self.file_dialogs
                .get(&id)
                .is_some_and(|d| d.presenter.is_up())
        };
        if self.listening.is_some_and(|id| !up(id)) {
            self.listening = None;
            self.ask_listening(Listen::Close);
        }
    }

    /// **What the engine said of the file a dialog asked about**, told to
    /// the dialog.
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    pub(in crate::host) fn file_dialog_heard(&mut self, heard: &Heard) {
        let Some(id) = self.listening else { return };
        let Some(shown) = self.file_dialogs.get_mut(&id) else {
            return;
        };
        let answer = shown.presenter.heard(heard);
        let mut effects = Vec::new();
        self.answer_file_dialog(id, answer, &mut effects);
        self.pending_effects.extend(effects);
    }

    /// The file dialogs whose element is gone, forgotten, and their ids
    /// given back.
    pub(in crate::host) fn file_dialogs_forget_gone(&mut self) {
        let gone: Vec<i32> = self
            .file_dialogs
            .keys()
            .copied()
            .filter(|id| !self.registry.contains(*id))
            .collect();
        for id in gone {
            if let Some(shown) = self.file_dialogs.remove(&id) {
                for k in 0..IDS as i32 {
                    self.widget_ids.free(i64::from(shown.base + k));
                }
                if shown.over.is_some() {
                    self.widget_ids.free(i64::from(id));
                }
            }
        }
        self.listening_settled();
    }
}

/// The `file_dialog` node `id`, with `props`.
fn storage_node(id: i32, props: Value) -> GuiNode {
    GuiNode {
        id: Some(id),
        kind: KIND.into(),
        props: match props {
            Value::Object(props) => props,
            _ => Map::new(),
        },
        children: Vec::new(),
    }
}

#[cfg(test)]
impl Host {
    /// The storage's own dialog over window `window`, when it is up.
    pub(crate) fn storage_over(&self, window: i32) -> Option<i32> {
        self.file_dialogs
            .iter()
            .find(|(_, shown)| shown.over == Some(window))
            .map(|(&id, _)| id)
    }

    /// Whether file dialog `id` is up.
    pub(crate) fn file_dialog_up(&self, id: i32) -> bool {
        self.file_dialogs
            .get(&id)
            .is_some_and(|shown| shown.presenter.is_up())
    }

    /// **The file at `path` selected in file dialog `id`** of window
    /// `def_id`, as its chooser says it.
    pub(crate) fn file_dialog_select(&mut self, def_id: i32, id: i32, path: &str) {
        let Some(base) = self.file_dialogs.get(&id).map(|shown| shown.base) else {
            return;
        };
        let select = vec![
            OscType::String("select".into()),
            OscType::String(path.into()),
        ];
        let selected = self.event_message(base + super::FILES, 0, select);
        self.deliver(def_id, &selected);
    }

    /// **File dialog `id` of window `def_id` answered by a hand**: `name`
    /// typed in its name field, and its accepting button pressed.
    pub(crate) fn file_dialog_answer(&mut self, def_id: i32, id: i32, name: &str) {
        let Some(base) = self.file_dialogs.get(&id).map(|shown| shown.base) else {
            return;
        };
        let typed = self.event_message(base + super::NAME, 0, vec![OscType::String(name.into())]);
        self.deliver(def_id, &typed);
        let click = self.event_message(
            base + super::ACCEPT,
            0,
            vec![OscType::String("click".into())],
        );
        self.deliver(def_id, &click);
    }
}
