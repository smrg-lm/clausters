//! **What an application's member asks of its caller**, and what one of its
//! runs comes to: the door an application that holds its engine drives a
//! member through ([`Editing::start`], [`Editing::land`],
//! [`Editing::query`]), whatever the member is.
//!
//! A member's action runs in the context as far as it can; what only the
//! caller can do -- the disk, steps carried out on its turn, its threads --
//! it asks through [`Caller`], and a render, the one thing that takes as long
//! as a take is long, is handed back ([`Ran::render`]) for the caller to run
//! on a thread of its own and land. An audio member is driven by its
//! coordinator; a member with no actions of this kind says so.

use crate::turn::Converse as _;
use clausters_editing::apply::Step;
use clausters_editing::audio_playback::LeftPass;
use clausters_editing::pass::Left;
use serde_json::{Value, json};

use super::coordinator::AudioAction;
use super::held::{HeldEngine, PluginNews};
use super::{Editing, Member, MemberId};
use crate::effects::called;
use crate::takes::Header;
use clausters_core::wire::ids::IdSpaces;

/// **What the caller does for a member's run**, at once: the I/O and the
/// threads are the caller's, never the application's.
pub trait Caller {
    /// The header of the sound file at `path`.
    fn header(&mut self, path: &str) -> Result<Header, String>;
    /// **Carries `steps` out** in order, renders included, on the caller's
    /// turn: what a history step does, and a batch with no render.
    fn carry(&mut self, steps: &[Step]) -> Result<(), String>;
    /// Deletes `files`: renders nothing names any more.
    fn delete(&mut self, files: &[String]);
    /// Calls off member `member`'s renders under way, each before its next
    /// step.
    fn call_off(&mut self, member: MemberId);
    /// **The files being recorded are `files`**, said on every turn there may
    /// be any: each is measured as it is written, off the caller's turn, and
    /// one no longer said is let go. A caller that measures none lands them
    /// as any file is, measured once they are there.
    fn follow(&mut self, _files: &[Following]) {}
    /// **What was measured of each of the files at `paths`** since this was
    /// last asked, all as of one instant: those of one recording are told as
    /// far as each other.
    fn measured(&mut self, paths: &[&str]) -> Vec<Option<Buckets>> {
        paths.iter().map(|_| None).collect()
    }
    /// **The file at `path` is whole**: what is left of it is measured and its
    /// peaks written. Whether that is done, so there is nothing to wait for.
    fn followed(&mut self, _path: &str) -> bool {
        true
    }
}

/// **A file being recorded**, to be measured as it is written.
#[derive(Clone, Debug, PartialEq)]
pub struct Following {
    /// The file.
    pub path: String,
    /// Where its peaks are written once it is whole.
    pub peaks: String,
    /// The recording it is of, which others are too: they are measured as far
    /// as each other, though a disk is given each when it is its turn.
    pub recording: u64,
    /// How often it is read, in seconds: how long each piece of it drawn is.
    pub every: f64,
}

/// **Buckets of a summary**, of a file still being written: the `first` one's
/// index in it, and each one's minimum, maximum and mean square, channel by
/// channel.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Buckets {
    /// The first one's index.
    pub first: usize,
    /// How many channels each has.
    pub channels: usize,
    /// Their numbers.
    pub stats: Vec<f32>,
}

/// **What an action raised**: its kind (`value`, `command`, `runtime`), and
/// why.
#[derive(Clone, Debug, PartialEq)]
pub struct Raised {
    /// `value` (a request the editor cannot take), `command` (an operation
    /// refused) or `runtime` (a state the editor is not in any more).
    pub kind: String,
    /// Why.
    pub message: String,
}

/// **A render a run waits on**, handed to the caller to run off its turn:
/// the steps, and the run it resumes ([`Editing::land`]).
#[derive(Debug)]
pub struct Render {
    /// The run it is for.
    pub run: u64,
    /// The steps, a render among them.
    pub steps: Vec<Step>,
}

/// **An action carried as far as it goes**: the effects that are the
/// window's, in order, and its end, or the render it waits on.
#[derive(Debug, Default)]
pub struct Ran {
    /// The window's effects, each `{"kind", ...}`: `echo`, `set`, `publish`,
    /// `band`, `looping`, `bind`, `layers`, `cursor`, `locate`, `changed`,
    /// `closeWindow`, `closedWindow`; and `resync` (every widget drawn
    /// again, after a history step) and `clipboard` (`document`, the
    /// clipboard's).
    pub effects: Vec<Value>,
    /// Its result, or what it raised; `None` while it waits on a render.
    pub end: Option<Result<Value, Raised>>,
    /// The render it waits on, for the caller to run and land.
    pub render: Option<Render>,
}

impl Editing {
    /// **Starts `action` on member `member`** and carries it as far as it
    /// goes: to its end, or to a render it hands back. `action` is read
    /// here, once, from the door's JSON (`{"verb", ...}`, `"window": true`
    /// when a window asked it); `lease` is the clipboard lease its event
    /// was prepared with ([`Editing::exchange_event`]); `ids` are the
    /// engine's, which a member's playback is allocated from.
    pub fn start(
        &mut self,
        member: MemberId,
        action: &Value,
        lease: Option<u64>,
        caller: &mut dyn Caller,
        ids: &mut IdSpaces,
    ) -> Ran {
        // **The window's work called off** (its progress panel's button, or
        // Escape), whichever application has it, and before what it is refused
        // for: the work under way is what it is about. The caller stops the
        // renders, each before its next piece, and a batch that stops so
        // deletes what it wrote.
        if action["verb"] == "event" && action["args"][3] == "call_off" {
            caller.call_off(member);
            return Ran {
                end: Some(Ok(Value::Bool(false))),
                ..Ran::default()
            };
        }
        match self.member(member) {
            Some(Member::Audio(_)) => match AudioAction::read(action) {
                Ok((mut action, window)) => {
                    if let AudioAction::Event { lease: leased, .. } = &mut action {
                        *leased |= lease.is_some();
                    }
                    self.audio_act(member, action, window, lease, caller, ids)
                }
                Err(message) => Ran {
                    end: Some(Err(Raised {
                        kind: "value".into(),
                        message,
                    })),
                    ..Ran::default()
                },
            },
            Some(Member::Multitrack(_)) => {
                let mut ran = self.multitrack_act(member, action, caller, ids);
                self.tell_short(member, &mut ran);
                ran
            }
            Some(Member::Notes(_)) => self.notes_act(member, action, ids),
            #[cfg(feature = "notation")]
            Some(Member::Score(_)) => self.score_act(member, action, ids),
            _ => refused(),
        }
    }

    /// **A render landed**: the run it was for resumed with how it went,
    /// and carried on as far as it goes.
    pub fn land(
        &mut self,
        member: MemberId,
        run: u64,
        result: Result<(), String>,
        lease: Option<u64>,
        caller: &mut dyn Caller,
        ids: &mut IdSpaces,
    ) -> Ran {
        match self.member(member) {
            Some(Member::Audio(_)) => self.audio_landed(member, run, result, lease, caller, ids),
            Some(Member::Multitrack(_)) => {
                let mut ran = self.multitrack_landed(member, run, result, caller, ids);
                self.tell_short(member, &mut ran);
                ran
            }
            #[cfg(feature = "notation")]
            Some(Member::Score(_)) => {
                self.file_landed::<crate::score::editor::ScoreEditor>(member, run, result, ids)
            }
            Some(Member::Notes(_)) => {
                self.file_landed::<crate::notes::editor::NotesEditor>(member, run, result, ids)
            }
            _ => refused(),
        }
    }

    /// **What a script reads of member `member`**: for an audio member,
    /// `transport` (its transport, span, loop switch and state) or `output`
    /// (its meter's levels and the samples played as silence).
    ///
    /// Any member answers `presets`: the presets of each def by name, the
    /// ones kept in the data folder and a plugin's own programs.
    pub fn query(&mut self, member: MemberId, query: &str) -> Value {
        if query == "presets" {
            let Some(engine) = self.engine.as_mut() else {
                return json!({"error": "the window has no engine"});
            };
            engine.read_defs(None);
            let named = crate::effects::preset_names(engine.defs(), engine.presets());
            return json!({ "presets": named });
        }
        match self.member(member) {
            Some(Member::Audio(_)) => self.audio_query(member, query),
            Some(Member::Multitrack(_)) => self.multitrack_query(member, query),
            Some(Member::Notes(_)) => self.notes_query(member, query),
            #[cfg(feature = "notation")]
            Some(Member::Score(_)) => self.score_query(member, query),
            _ => json!({"error": "the member answers no queries"}),
        }
    }

    /// **What member `member` holds now, whole, with the context's
    /// `version`**: read in one turn, so no hand's edit falls between two of
    /// its parts, and the version is the one a change notice names. It is
    /// what the member's window would leave if it closed now: a
    /// multitrack's `multitrack` and `snapshot`, a roll's `sequence`, a
    /// page's `mei`, `path` and the `sequence` it reads, when it reads one.
    /// An audio member's take is samples, which cross by disk: its `write`
    /// action writes them, and this answers its version alone, as it does
    /// for a window that holds no document.
    pub fn read(&mut self, member: MemberId) -> Value {
        // a window with no document holds nothing to read
        if self.query(member, "file")["empty"] == true {
            return json!({"version": self.version()});
        }
        let mut held = match self.member(member) {
            Some(Member::Multitrack(_)) => self.closing(member, "read"),
            Some(Member::Notes(_)) => self.roll_closing(member, "read")["left"].take(),
            #[cfg(feature = "notation")]
            Some(Member::Score(_)) => self.roll_closing(member, "read")["left"].take(),
            _ => json!({}),
        };
        if let Some(fields) = held.as_object_mut() {
            fields.remove("kind");
        } else {
            held = json!({});
        }
        held["version"] = json!(self.version());
        held
    }

    /// **The file member `member`'s document was read from or last saved
    /// to**: a take's sound file (the one in view), a multitrack's
    /// multitrack, a roll's or a page's file. `None` for a document that has
    /// none yet (an untitled one, or a client's structure), and for a
    /// window that holds no document.
    pub fn document_path(&self, member: MemberId) -> Option<String> {
        use crate::file::FileWindow;
        match self.member(member)? {
            Member::Audio(editor) => editor.read_from().map(str::to_owned),
            Member::Multitrack(editor) => editor.file().path.clone(),
            Member::Notes(editor) => FileWindow::file_path(editor.as_ref()),
            #[cfg(feature = "notation")]
            Member::Score(editor) => FileWindow::file_path(editor.as_ref()),
            _ => None,
        }
    }

    /// **The members whose pass ended on its own**, in every application:
    /// each believes its transport rolls, and the engine has stopped it at
    /// the end of the take, the selection, the notes, the score or the
    /// multitrack's contents. The caller runs each one's `playing` action,
    /// which takes the stop in and tells the window, so the transport's
    /// state, the play cursor and the actions it refuses while playing are
    /// not left as they were until the next thing the hand does.
    pub fn stopped(&self) -> Vec<MemberId> {
        let mut members = super::coordinator::stopped(self);
        members.extend(self.rolls_stopped());
        members.extend(self.tracks_stopped());
        members
    }

    /// **Why what was asked for is not heard**, each reason once for a window:
    /// the takes the engine could not read, for want of buffers above all.
    pub fn untaken(&mut self) -> Vec<(MemberId, String)> {
        self.untaken.said()
    }

    /// **The plays that began with notes nobody can sound**, and what each
    /// window says of it: the defs its notes name that are neither in the
    /// engine nor kept anywhere it reads.
    pub fn unfound(&mut self) -> Vec<(MemberId, String)> {
        let Some(engine) = self.engine.as_mut() else {
            return Vec::new();
        };
        let rolls = self
            .rolls
            .iter()
            .map(|(member, roll)| (*member, roll.playback.transport()));
        let tracks = self
            .tracks
            .iter()
            .map(|(member, tracks)| (*member, tracks.transport()));
        rolls
            .chain(tracks)
            .filter_map(|(member, transport)| {
                let names = engine.unfound(transport?);
                let quoted: Vec<String> = names.iter().map(|name| format!("{name:?}")).collect();
                (!names.is_empty()).then(|| {
                    let why = match &quoted[..] {
                        [one] => format!("no def is named {one}: its notes are silent"),
                        many => format!(
                            "no def is named {}: their notes are silent",
                            many.join(", ")
                        ),
                    };
                    (member, why)
                })
            })
            .collect()
    }

    /// **An effect's settings kept by name** in the data folder of the
    /// engine, where every window finds them.
    pub(super) fn keep_preset(
        &mut self,
        preset: &clausters_document::multitrack::presets::Preset,
    ) -> Result<(), String> {
        let engine = self.engine.as_mut().ok_or("the window has no engine")?;
        engine.keep_preset(preset)
    }

    /// **A plugin's own editor asked for by `member`**, over the node its
    /// effect sounds as. Whether it opened is told later
    /// ([`Self::plugin_edits`]).
    pub(super) fn open_plugin_editor(
        &mut self,
        member: MemberId,
        node: Option<i32>,
    ) -> Result<(), String> {
        let node = node.ok_or("the effect does not sound, so it has no editor to open")?;
        let engine = self.engine.as_mut().ok_or("the window has no engine")?;
        engine.open_plugin_editor(node)?;
        self.plugin_editors_asked = Some(member);
        Ok(())
    }

    /// The audio member that hears an effect as one of the nodes `within`,
    /// the window it is in and the effect.
    fn heard_effect(&self, within: &[i32]) -> Option<(MemberId, i32, u64)> {
        (0..self.seats.len() as MemberId).find_map(|member| {
            let Some(Member::Audio(editor)) = self.member(member) else {
                return None;
            };
            let mut nodes = editor.heard_nodes().iter();
            let (effect, _) = nodes.find(|(_, node)| within.contains(node))?;
            Some((member, editor.window_id()?, *effect))
        })
    }

    /// **A plugin that failed as it played**, for the window that sounds it:
    /// which effect it is and why it is silent.
    fn plugin_stopped(&self, within: &[i32], why: &str) -> Option<(MemberId, PluginTold)> {
        let said = |name: &str| PluginTold::Stopped(format!("{name} stopped and is silent: {why}"));
        if let Some((member, _, _)) = self.heard_effect(within) {
            return Some((member, said("the process heard")));
        }
        self.tracks.iter().find_map(|(member, tracks)| {
            let (owner, effect) = within.iter().find_map(|node| tracks.effect_at(*node))?;
            let Some(Member::Multitrack(editor)) = self.member(*member) else {
                return None;
            };
            let name = editor.multitrack().effect(owner, effect).map(called)?;
            Some((*member, said(&name)))
        })
    }

    /// **What plugins' own editors moved**, each as the event that tells
    /// the window sounding the effect ([`crate::multitrack::editor::PLUGIN_MOVED`]):
    /// a multitrack, or an audio editor hearing it over a take;
    /// why an editor asked for did not open, for the member that asked; and
    /// which plugin stopped as it played, for the window that sounds it.
    /// A node none of them sounds as an effect is nobody's.
    pub fn plugin_edits(&mut self) -> Vec<(MemberId, PluginTold)> {
        let Some(engine) = self.engine.as_mut() else {
            return Vec::new();
        };
        let PluginNews {
            edits,
            refusals,
            faults,
        } = engine.plugin_news();
        let mut out = Vec::new();
        for (within, why) in faults {
            out.extend(self.plugin_stopped(&within, &why));
        }
        for edit in edits {
            // **Ctrl+Z in a plugin's window is its owner's**: what the
            // editor moved is an edit of the window that sounds the effect,
            // which steps back as from a key of its own
            let steps = matches!(edit.action.as_str(), "undo" | "redo");
            if let Some((member, window, effect)) = self.heard_effect(&edit.within) {
                if steps {
                    out.push((member, PluginTold::Moved(json!({"verb": edit.action}))));
                    continue;
                }
                let moved = json!({"effect": effect, "control": format!("param:{}", edit.param),
                    "action": edit.action, "value": edit.value});
                let tag = crate::multitrack::editor::PLUGIN_MOVED;
                let event = json!({"verb": "event", "addr": "/gui_event",
                    "args": [window, 0, self.version, tag, moved]});
                out.push((member, PluginTold::Moved(event)));
                continue;
            }
            let found = self.tracks.iter().find_map(|(member, tracks)| {
                let effect = edit
                    .within
                    .iter()
                    .find_map(|node| tracks.effect_at(*node))?;
                Some((*member, effect))
            });
            let Some((member, (owner, effect))) = found else {
                continue;
            };
            if steps {
                out.push((member, PluginTold::Moved(json!({"verb": edit.action}))));
                continue;
            }
            let Some(Member::Multitrack(editor)) = self.member(member) else {
                continue;
            };
            let Some(window) = editor.window_id() else {
                continue;
            };
            let moved = crate::multitrack::editor::PluginMoved {
                owner,
                effect,
                control: format!("param:{}", edit.param),
                action: edit.action,
                value: edit.value,
            };
            let event = json!({
                "verb": "event",
                "addr": "/gui_event",
                "args": [window, 0, self.version, crate::multitrack::editor::PLUGIN_MOVED, moved],
            });
            out.push((member, PluginTold::Moved(event)));
        }
        if let Some(member) = self.plugin_editors_asked {
            for why in refusals {
                out.push((member, PluginTold::Refused(why)));
            }
        }
        out
    }

    /// **What the engine's defs changing reaches**: the catalogs shown,
    /// read again, so a def sent or removed while an effects' or a
    /// processes' panel is shown is listed there at once; and the
    /// multitracks that left effects out for want of their def, sounded
    /// again, so a plugin's def made from its effect's reference plays once
    /// it lands. Answers the members whose window is drawn again; looked for
    /// only while either is there, and read only when the defs changed.
    pub fn follow_defs(&mut self, ids: &mut IdSpaces) -> Vec<MemberId> {
        let shown: Vec<MemberId> = (0..self.seats.len() as MemberId)
            .filter(|&member| match self.member_mut(member) {
                Some(Member::Multitrack(editor)) => editor.effects_panel(),
                Some(Member::Audio(editor)) => editor.processes_panel(),
                _ => false,
            })
            .collect();
        let waiting = self.waiting_for_defs();
        let Some(engine) = self
            .engine
            .as_mut()
            .filter(|_| !shown.is_empty() || !waiting.is_empty())
        else {
            return Vec::new();
        };
        let stamp = engine.def_stamp();
        if stamp == self.defs_seen {
            return Vec::new();
        }
        self.defs_seen = stamp;
        if !shown.is_empty() {
            engine.read_defs(None);
            let (catalog, presets) = (engine.defs(), engine.presets());
            for &member in &shown {
                match self.member_mut(member) {
                    Some(Member::Multitrack(editor)) => {
                        editor.set_catalog(catalog.clone());
                        editor.set_presets(presets.clone());
                    }
                    Some(Member::Audio(editor)) => {
                        editor.set_catalog(catalog.clone());
                        editor.set_presets(presets.clone());
                    }
                    _ => {}
                }
            }
        }
        self.sound_again(&waiting, ids);
        shown
    }

    /// **What something else freed is made again**, in every application --
    /// a client's panic on the engine, a script's free: each playback that
    /// lost a node forgets what is gone and frees what is left, keeping its
    /// transport. A multitrack is made again at once and a roll or a page
    /// makes itself on its next play; the audio members are answered, and
    /// the caller runs each one's `sound` action, which syncs its file in
    /// view as an open does. Looked for only when the engine's tree changed.
    pub fn recover(&mut self, ids: &mut IdSpaces) -> Vec<MemberId> {
        let Some(revision) = self.engine.as_ref().map(|engine| engine.tree_revision()) else {
            return Vec::new();
        };
        if revision == self.tree_seen {
            return Vec::new();
        }
        self.tree_seen = revision;
        for roll in self.rolls.values_mut() {
            if roll.playback.lost() {
                let _ = roll.playback.recover(ids);
            }
        }
        self.remake_lost_multitracks(ids);
        let audio = super::coordinator::recover(self, ids);
        if let Some(engine) = self.engine.as_mut() {
            engine.settle_freed();
        }
        audio
    }
}

/// **The members whose engine was let go of** ([`Editing::let_go_of_engine`]),
/// to be made again on the next one: the multitracks that sounded, the audio
/// members with a file on it, and the pass each of them, a roll or a page was
/// on, or had paused.
#[derive(Debug, Default)]
pub struct Unheard {
    multitracks: Vec<(MemberId, Option<Left>)>,
    rolls: Vec<(MemberId, Left)>,
    audio: Vec<(MemberId, Option<LeftPass>)>,
}

/// Where `transport` is on `engine`, in its samples.
pub(super) fn here(engine: Option<&dyn HeldEngine>, transport: Option<i32>) -> u64 {
    let position = engine.zip(transport);
    position
        .and_then(|(engine, transport)| engine.position(transport))
        .unwrap_or(0)
}

impl Editing {
    /// **Everything the members made on the engine is freed**, before it is
    /// booted again: each pass pauses where it is, and each keeps its
    /// transport.
    /// Answers what [`Self::engine_again`] makes again.
    pub fn let_go_of_engine(&mut self, ids: &mut IdSpaces) -> Unheard {
        let mut rolls = Vec::new();
        for (member, roll) in &mut self.rolls {
            let here = here(self.engine.as_deref(), roll.playback.transport());
            let left = roll.playback.left(here, roll.rate);
            rolls.extend(left.map(|left| (*member, left)));
            let _ = roll.playback.recover(ids);
        }
        Unheard {
            multitracks: self.let_go_multitracks(ids),
            rolls,
            audio: super::coordinator::let_go(self, ids),
        }
    }

    /// **The engine is another one**, at its own rate and its own width:
    /// every member counts by them from here on, and the multitracks, the
    /// rolls and the pages of `unheard` are made again on it, the pass each
    /// was on paused where it was. Answers the audio members, whose `sound`
    /// action the caller runs, as after [`Self::recover`], and then
    /// [`Self::audio_again`]; a roll or a page nothing was playing makes
    /// itself on its next play.
    pub fn engine_again(&mut self, unheard: &Unheard, ids: &mut IdSpaces) -> Vec<MemberId> {
        let Some((rate, outputs, tree)) = (self.engine.as_ref())
            .map(|engine| (engine.rate(), engine.outputs(), engine.tree_revision()))
        else {
            return Vec::new();
        };
        for roll in self.rolls.values_mut() {
            roll.rate = rate;
            roll.playback.set_outputs(outputs);
        }
        for tracks in self.tracks.values_mut() {
            tracks.rate = rate;
            tracks.playback.set_outputs(outputs);
        }
        super::coordinator::count_at(self, rate);
        let sounded: Vec<MemberId> = unheard.multitracks.iter().map(|(m, _)| *m).collect();
        self.sound_again(&sounded, ids);
        for (member, left) in &unheard.multitracks {
            if let (Some(tracks), Some(left)) = (self.tracks.get_mut(member), left) {
                tracks.playback.go_on(left.clone());
            }
        }
        for (member, left) in &unheard.rolls {
            if let Some(mut roll) = self.rolls.remove(member) {
                roll.playback.set_length(self.roll_length(*member));
                self.roll_with(*member, |sequence| {
                    (roll.playback)
                        .go_on(left.clone(), sequence, rate, ids)
                        .unwrap_or_default()
                });
                self.rolls.insert(*member, roll);
            }
        }
        self.tree_seen = tree;
        unheard.audio.iter().map(|(member, _)| *member).collect()
    }

    /// The pass each audio member of `unheard` was on, paused where it was,
    /// once its file is on the engine again.
    pub fn audio_again(&mut self, unheard: Unheard) {
        for (member, left) in unheard.audio {
            if let Some(left) = left {
                super::coordinator::go_on(self, member, left);
            }
        }
    }
}

/// What a member that runs no actions answers one.
fn refused() -> Ran {
    Ran {
        end: Some(Err(Raised {
            kind: "value".into(),
            message: "the member runs no actions".into(),
        })),
        ..Ran::default()
    }
}

/// **What the engine told of plugins' own editors**, for a member
/// ([`Editing::plugin_edits`]).
#[derive(Debug, Clone, PartialEq)]
pub enum PluginTold {
    /// A move, as the action that tells the member's window of it, or the
    /// step of the history asked for.
    Moved(Value),
    /// Why an editor the member asked for did not open.
    Refused(String),
    /// Which of its effects stopped while it played, and why.
    Stopped(String),
}
