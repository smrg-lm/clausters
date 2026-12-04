//! **The question before a quit, and the saving it was answered with**: the
//! half of [`quit`](super) that needs a form, which a host holding
//! applications has.

use std::collections::VecDeque;

use clausters_apps::closing::{self, Choice};
use clausters_apps::quitting::{self, Said};

use super::super::audio_app::ToApp;
use super::*;

/// The structure the host's own question is numbered under.
const QUESTION: i64 = -7;

/// The question's window where there is no dock, in logical pixels: the form
/// and the list at its longest.
const ALONE: (i32, i32) = (480, 320);

/// **The question, up**: its window and its widgets, and the documents it
/// lists with whether each is ticked.
#[derive(Clone, Debug)]
pub(crate) struct Question {
    pub window: i32,
    pub ids: quitting::Ids,
    documents: Vec<(Unsaved, bool)>,
}

/// **The ticked documents being saved**: the one under way, the ones after it
/// and the ones left unticked, which nothing lets go of before the end.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Saving {
    pub at: Unsaved,
    left: VecDeque<Unsaved>,
    let_go: Vec<Unsaved>,
}

impl Host {
    /// **The host's question goes up**: one alert over the dock listing
    /// `work`, each ticked but for `let_go`, in a window of the host's own
    /// along the dock's top edge.
    pub(super) fn ask_question(
        &mut self,
        work: Vec<Unsaved>,
        let_go: &[Unsaved],
        effects: &mut Vec<HostEffect>,
    ) {
        let Some((window, ids)) = self.question_ids(work.len()) else {
            return;
        };
        let documents: Vec<(Unsaved, bool)> = work
            .into_iter()
            .map(|doc| {
                let ticked = !let_go.contains(&doc);
                (doc, ticked)
            })
            .collect();
        let listed: Vec<(&str, bool)> = documents
            .iter()
            .map(|(doc, ticked)| (doc.title.as_str(), *ticked))
            .collect();
        // the dialog stands over the dock, and takes no room in the window
        let title = match self.turning {
            Some(_) => quitting::PROJECT_TITLE,
            None => quitting::TITLE,
        };
        let mut def = json!({
            "type": "window", "id": window, "title": title,
            "dock_edge": "top", "h": 1,
            "children": [quitting::dialog(&ids, title, &listed)],
        });
        if !self.dock {
            // with no dock to stand over it is a window of its own
            def["w"] = json!(ALONE.0);
            def["h"] = json!(ALONE.1);
        }
        self.question = Some(Question {
            window,
            ids,
            documents,
        });
        self.number_own(&mut def, QUESTION, "quit");
        self.define_own(window, &def, effects);
    }

    /// The question's window and its widgets, with a box for each of
    /// `documents` when there are several.
    fn question_ids(&mut self, documents: usize) -> Option<(i32, quitting::Ids)> {
        let mut id = |key: &str| self.own_widget(QUESTION, "quit", key);
        let window = id("window")?;
        let form = closing::Ids {
            dialog: id("dialog")?,
            save: id(closing::SAVE)?,
            discard: id(closing::DISCARD)?,
            cancel: id(closing::CANCEL)?,
        };
        let boxes = if documents > 1 { documents } else { 0 };
        let ticks = (0..boxes)
            .map(|n| id(&format!("tick:{n}")))
            .collect::<Option<Vec<i32>>>()?;
        Some((window, quitting::Ids { form, ticks }))
    }

    /// **An event of the host's own question**, which no client hears:
    /// `true` when it was one.
    pub(in crate::host) fn question_event(&mut self, def_id: i32, message: &OscMessage) -> bool {
        let Some(question) = self.question.as_mut().filter(|q| q.window == def_id) else {
            return false;
        };
        let Some(OscType::Int(widget)) = message.args.first() else {
            return true;
        };
        let (tag, value) = match message.args.get(3) {
            Some(OscType::String(tag)) => (tag.as_str(), 0.0),
            Some(OscType::Int(on)) => ("", f64::from(*on)),
            _ => ("", 0.0),
        };
        let Some(said) = question.ids.read(i64::from(*widget), tag, value) else {
            return true;
        };
        let mut effects = Vec::new();
        match said {
            Said::Tick(n, on) => {
                if let Some((_, ticked)) = question.documents.get_mut(n) {
                    *ticked = on;
                }
                let ticked = question.documents.iter().filter(|(_, t)| *t).count();
                let save = question.ids.form.save;
                let props = quitting::save_button(ticked, question.documents.len());
                if let Value::Object(props) = props {
                    self.set_props(save, props.into_iter().collect(), &mut effects);
                }
            }
            Said::Choice(choice) => {
                let documents = std::mem::take(&mut question.documents);
                self.drop_question(&mut effects);
                match choice {
                    Choice::Discard => self.end_quit_now(&mut effects),
                    Choice::Cancel => self.call_off(&mut effects),
                    Choice::Save => {
                        let (left, let_go): (Vec<_>, Vec<_>) =
                            documents.into_iter().partition(|(_, ticked)| *ticked);
                        let of = |list: Vec<(Unsaved, bool)>| list.into_iter().map(|(doc, _)| doc);
                        self.save_next(of(left).collect(), of(let_go).collect(), &mut effects);
                    }
                }
            }
        }
        self.pending_effects.extend(effects);
        true
    }

    /// The host's question taken down, if it is up.
    pub(super) fn drop_question(&mut self, effects: &mut Vec<HostEffect>) {
        if let Some(question) = self.question.take() {
            self.free_own(question.window, effects);
        }
    }

    /// **The next of `left` shown and saved by its holder**, passing the ones
    /// that hold nothing to lose any more. With none, the quit ends, or asks
    /// again when there is work the hand was not asked about.
    fn save_next(
        &mut self,
        mut left: VecDeque<Unsaved>,
        let_go: Vec<Unsaved>,
        effects: &mut Vec<HostEffect>,
    ) {
        let work = self.would_lose();
        while let Some(at) = left.pop_front() {
            if !work.contains(&at) {
                continue;
            }
            effects.extend(at.window.map(HostEffect::Raise));
            let asked = match (at.holder, at.window, self.quitter) {
                (Holder::Client, window, Some(to)) => {
                    let call = json!({"do": "save", "window": window, "title": at.title});
                    effects.push(HostEffect::Send {
                        to,
                        msg: OscMessage {
                            addr: GUI_DOCK_QUIT.into(),
                            args: vec![OscType::String(call.to_string())],
                        },
                    });
                    true
                }
                (Holder::Application, Some(window), _) => {
                    let file = at.file;
                    self.audio_host().ask(ToApp::Save { window, file }).is_ok()
                }
                _ => false,
            };
            if asked {
                self.quit = Some(Quitting::Saving(Saving { at, left, let_go }));
            } else {
                self.call_off(effects);
            }
            return;
        }
        self.quit = None;
        if work.iter().all(|doc| let_go.contains(doc)) {
            self.end_quit_now(effects);
        } else if self.ask_or_end(&let_go, effects) == DockClose::All {
            effects.push(HostEffect::DockClose(DockClose::All));
        }
    }

    /// **The document being saved was, or was not**, as `holder` says: the
    /// next goes, or the quit is called off.
    fn saved_by(&mut self, holder: Holder, saved: bool, effects: &mut Vec<HostEffect>) {
        match self.quit.take() {
            Some(Quitting::Saving(saving)) if saving.at.holder == holder => {
                if saved {
                    // a client that declares only what changes need not say
                    // what it just saved
                    self.declared.retain(|doc| *doc != saving.at);
                    self.save_next(saving.left, saving.let_go, effects);
                } else {
                    self.call_off(effects);
                }
            }
            other => self.quit = other,
        }
    }

    /// An application's Save ended ([`ToApp::Save`]).
    pub(in crate::host) fn application_saved(
        &mut self,
        saved: bool,
        effects: &mut Vec<HostEffect>,
    ) {
        self.saved_by(Holder::Application, saved, effects);
    }

    /// The client answered `{"do": "save"}`.
    pub(super) fn owner_saved(&mut self, saved: bool, effects: &mut Vec<HostEffect>) {
        self.saved_by(Holder::Client, saved, effects);
    }

    /// The quit ended where nothing closes the dock in answer: its close
    /// carried out as an effect.
    fn end_quit_now(&mut self, effects: &mut Vec<HostEffect>) {
        if self.end_quit(effects) == DockClose::All {
            effects.push(HostEffect::DockClose(DockClose::All));
        }
    }
}
