//! **An editing application's members, carried out by the application that
//! holds their engine**: every action of a member run to its end in the
//! application's process.
//!
//! The editing context (`Editing::start`, in `clausters_apps::editing`)
//! carries a member's action as far as it goes and asks its caller for what
//! is the caller's ([`Caller`]): a file's header, the files on disk, steps
//! carried out, files deleted. [`App`] answers those here, over an engine
//! the application holds, runs on threads of its own the renders a run waits
//! on, and hands back only what is the window's (props to set, the window
//! drawn again, an answer, the file bound), which the host draws.
//!
//! **A render does not hold the application.** A run that waits on a render
//! hands it to a thread of its own and stops; the next [`App::landed`]
//! resumes it with how the render went, so a render of another file starts
//! meanwhile and either lands first. A history step is carried to its end in
//! place, renders included, since what it undoes is waited for by the step
//! that asked.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use clausters_apps::editing::{Buckets, Caller, Editing, Following, MemberId, call_json};
use clausters_apps::takes::{Header, Heard, Listen};
use clausters_core::wire::ids::{IdSpaces, ServerShape};
use clausters_editing::apply::Step;
use serde_json::{Value, json};

pub use clausters_apps::editing::Raised;

use crate::AppEngine;
use crate::device::EngineConfig;
use crate::following::Followed;
use crate::held::Readers;
use crate::listening::{self, Listening};

/// **An action carried as far as it goes**: the effects that are the
/// window's, in order, and its end -- `None` while it waits on a render.
#[derive(Debug)]
pub struct Ran {
    /// The member it is of.
    pub member: MemberId,
    /// What the caller named the action by, handed back with its end.
    pub token: u64,
    /// The window's effects, each `{"kind", ...}` as the coordinator says
    /// them (`clausters_apps::editing::Ran`), and `progress` (`label`,
    /// `done`, `total`; `done` null once a render has ended).
    pub effects: Vec<Value>,
    /// Its result, or what it raised; `None` while a render runs.
    pub end: Option<Result<Value, Raised>>,
}

/// What a render thread says back.
enum Note {
    /// How far a render has got.
    Progress {
        member: MemberId,
        /// What the render is for, in its verb's words.
        label: String,
        done: Option<u64>,
        total: u64,
    },
    /// A render ended: the run it was for, and how it went.
    Landed {
        member: MemberId,
        token: u64,
        run: u64,
        result: Result<(), String>,
        lease: Option<u64>,
    },
}

/// **An editing application's half that holds its engine**: the engine, the ids
/// its nodes, buses and buffers are numbered from, and the renders in
/// flight.
pub struct App {
    engine: Arc<Mutex<AppEngine>>,
    ids: IdSpaces,
    /// A file heard on its own, once one was asked for.
    listening: Option<Listening>,
    /// That it stopped with its engine, until it is said ([`Self::heard`]).
    unheard: Option<Heard>,
    notes: (Sender<Note>, Receiver<Note>),
    /// Each member's renders under way, which [`App::forget`] lets go.
    live: HashMap<MemberId, Vec<Arc<AtomicBool>>>,
    /// The renders handed off and not landed yet, a member each.
    rendering: Vec<MemberId>,
    /// The files being recorded, measured as they are written.
    followed: Followed,
    /// The runs whose save waits for a recording to land, by member.
    waiting: HashMap<MemberId, u64>,
    /// Whether a recording is under way, or on its way to its track.
    recording: bool,
    /// Whether a recording landed on its tracks and nobody was told
    /// ([`Self::take_recorded`]).
    recorded: bool,
    /// The thread it was made on, which looks for what landed: a render
    /// that ends wakes it, since it is no longer [`busy`](App::busy) once
    /// the render's thread is done.
    waker: std::thread::Thread,
}

impl std::fmt::Debug for App {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("App").finish_non_exhaustive()
    }
}

/// **What the application does for a run, at once** ([`Caller`]): the
/// disk, and the steps carried out on its turn.
struct Here<'a> {
    live: &'a mut HashMap<MemberId, Vec<Arc<AtomicBool>>>,
    followed: &'a mut Followed,
}

impl Caller for Here<'_> {
    fn header(&mut self, path: &str) -> Result<Header, String> {
        listening::header(path)
    }

    fn carry(&mut self, steps: &[Step]) -> Result<(), String> {
        crate::steps::carry(steps, |_, _, _| {})
    }

    fn delete(&mut self, files: &[String]) {
        for path in files {
            if let Err(e) = clausters_core::platform::files::remove_file(path)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!("the audio editor could not delete {path}: {e}");
            }
        }
    }

    fn call_off(&mut self, member: MemberId) {
        for live in self.live.remove(&member).unwrap_or_default() {
            live.store(false, Ordering::Release);
        }
    }

    fn follow(&mut self, files: &[Following]) {
        self.followed.follow(files);
    }

    fn measured(&mut self, paths: &[&str]) -> Vec<Option<Buckets>> {
        self.followed.measured(paths)
    }

    fn followed(&mut self, path: &str) -> bool {
        self.followed.whole(path)
    }
}

impl App {
    /// The application half over `engine`.
    pub fn new(engine: Arc<Mutex<AppEngine>>) -> App {
        // the applications' half of the engine's ids, a client's beside it
        let shape = engine.lock().map_or(ServerShape::DEFAULT, |e| e.shape());
        App {
            engine,
            ids: IdSpaces::new(shape, crate::APPS_SHARE),
            listening: None,
            unheard: None,
            notes: channel(),
            live: HashMap::new(),
            rendering: Vec::new(),
            followed: Followed::default(),
            waiting: HashMap::new(),
            recording: false,
            recorded: false,
            waker: std::thread::current(),
        }
    }

    /// **Member `member`'s window is gone**: its renders are called off,
    /// each before its next step -- a reverse of a day goes on writing its
    /// pieces otherwise, for a folder that is gone -- and it leaves
    /// `editing`, the renders only it wrote deleted.
    pub fn forget(&mut self, editing: &mut Editing, member: MemberId) {
        let mut here = Here {
            live: &mut self.live,
            followed: &mut self.followed,
        };
        here.call_off(member);
        for freed in editing.window_gone(member, &mut self.ids) {
            here.delete(&freed.files);
        }
    }

    /// **Whether a recording landed on its tracks since this was last asked**:
    /// an edit that ends no ask of anybody's, so whoever holds the window is
    /// told of it as of a hand's.
    pub fn take_recorded(&mut self) -> bool {
        std::mem::take(&mut self.recorded)
    }

    /// **Whether something under way may land unasked**: a render on its
    /// thread, a recording, or the engine's transport rolling ([`AppEngine::busy`]). A
    /// caller that looks for what landed looks often only then.
    pub fn busy(&self) -> bool {
        self.live
            .values()
            .flatten()
            .any(|r| r.load(Ordering::Acquire) && Arc::strong_count(r) > 1)
            || self.recording
            || self.engine.lock().unwrap_or_else(|e| e.into_inner()).busy()
    }

    /// **Whether a render of member `member` is under way**: handed off, and
    /// not taken back by [`landed`](Self::landed) yet.
    pub fn rendering(&self, member: MemberId) -> bool {
        self.rendering.contains(&member)
    }

    /// **A sound file heard on its own**: `ask` carried out, on a transport
    /// and at a level that are no member's, and what there is to say of it.
    pub fn listen(&mut self, ask: Listen) -> Option<Heard> {
        let engine = &self.engine;
        self.listening
            .get_or_insert_with(|| Listening::new(Arc::clone(engine)))
            .listen(ask, &mut self.ids)
    }

    /// **What the file heard on its own came to since**: its end, said once.
    pub fn heard(&mut self) -> Option<Heard> {
        if let Some(stopped) = self.unheard.take() {
            return Some(stopped);
        }
        self.listening.as_mut()?.turn(&mut self.ids)
    }

    /// **Boots the engine again with `config`** ([`AppEngine::reopen`]) and
    /// brings `editing`'s members back onto it: every pass pauses where it is,
    /// and each member has its takes, its tracks and its transport as they
    /// were, at the new rate and over the new width. The second of the pair is
    /// what each member came to, as [`Self::landed`] answers it, whether the
    /// configuration was taken or not, since the engine was booted again either
    /// way.
    ///
    /// Refused while something is being recorded, before anything is touched.
    pub fn reopen(
        &mut self,
        editing: &mut Editing,
        config: &EngineConfig,
    ) -> (Result<(), String>, Vec<Ran>) {
        if editing.recording() {
            let why = "something is being recorded: the engine is changed once it is stopped";
            return (Err(why.into()), Vec::new());
        }
        self.again(editing, |engine| engine.reopen(config))
    }

    /// **Goes on over another device where the engine's was lost**
    /// ([`AppEngine::go_on`]), its members brought back onto it as
    /// [`Self::reopen`] brings them, or `None` where it is there still. What
    /// was being recorded ends with the device, and what came in of it lands
    /// on its tracks.
    pub fn go_on(&mut self, editing: &mut Editing) -> Option<Vec<Ran>> {
        if !self.lock().lost() {
            return None;
        }
        let cut = editing.recordings_cut(&mut self.ids);
        let (_, mut ran) = self.again(editing, |engine| {
            engine.go_on();
            Ok(())
        });
        for (member, said) in editing.recordings_kept(cut) {
            ran.push(self.went(member, 0, said, None));
        }
        self.recording = editing.recording();
        Some(ran)
    }

    /// What became of the engine's device ([`AppEngine::take_device_said`]).
    pub fn device_said(&mut self) -> Vec<(bool, String)> {
        self.lock().take_device_said()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, AppEngine> {
        self.engine.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The engine changed by `change`, with what `editing` had on it let go
    /// before and made again after.
    fn again(
        &mut self,
        editing: &mut Editing,
        change: impl FnOnce(&mut AppEngine) -> Result<(), String>,
    ) -> (Result<(), String>, Vec<Ran>) {
        let unheard = editing.let_go_of_engine(&mut self.ids);
        if let Some(listening) = &mut self.listening {
            self.unheard = listening.let_go(&mut self.ids);
        }
        let (opened, shape) = {
            let mut engine = self.engine.lock().unwrap_or_else(|e| e.into_inner());
            let opened = change(&mut engine);
            (opened, engine.shape())
        };
        // a device of another width has its first private bus elsewhere, and
        // nothing of the members' is held now
        if let Err(e) = self.ids.reshape(shape, crate::APPS_SHARE) {
            tracing::warn!("the applications go on in the ids they had: {e}");
        }
        let mut out = Vec::new();
        for member in editing.engine_again(&unheard, &mut self.ids) {
            let sound = json!({"verb": "sound", "window": true});
            out.push(self.act(editing, member, sound, 0, None));
        }
        editing.audio_again(unheard);
        (opened, out)
    }

    /// The engine it holds.
    pub fn engine(&self) -> &Arc<Mutex<AppEngine>> {
        &self.engine
    }

    /// **Has `editing` play its members on this engine**; called once,
    /// before the first opens.
    pub fn hold(&self, editing: &mut Editing) {
        editing.hold_engine(Box::new(Readers::new(Arc::clone(&self.engine))));
    }

    /// One verb of the context's door.
    pub fn call(&mut self, editing: &mut Editing, request: &Value) -> Value {
        serde_json::from_str(&call_json(editing, &request.to_string())).unwrap_or(Value::Null)
    }

    /// **What a script reads of member `member`** (`Editing::query`).
    pub fn query(&mut self, editing: &mut Editing, member: MemberId, query: &str) -> Value {
        editing.query(member, query)
    }

    /// **Starts `action` on member `member`** and carries it as far as
    /// it goes; `token` comes back with its end. `lease` is the clipboard
    /// lease its event was prepared with (`Editing::exchange_event`).
    pub fn act(
        &mut self,
        editing: &mut Editing,
        member: MemberId,
        action: Value,
        token: u64,
        lease: Option<u64>,
    ) -> Ran {
        let ran = editing.start(
            member,
            &action,
            lease,
            &mut Here {
                live: &mut self.live,
                followed: &mut self.followed,
            },
            &mut self.ids,
        );
        self.recording = editing.recording();
        // a save that waits for a recording ends as that one lands
        if ran.end.is_none() && ran.render.is_none() && editing.save_waits(member) {
            self.waiting.insert(member, token);
        }
        self.went(member, token, ran, lease)
    }

    /// **Takes back what the engine handed over** and resumes every run whose
    /// render landed, in the order they landed; a render's progress comes
    /// back as a `progress` effect of a [`Ran`] with no end, and a member
    /// whose pass ended on its own as the [`Ran`] of its `playing` action.
    pub fn landed(&mut self, editing: &mut Editing) -> Vec<Ran> {
        self.engine.lock().unwrap_or_else(|e| e.into_inner()).pump();
        let mut out = Vec::new();
        while let Ok(note) = self.notes.1.try_recv() {
            match note {
                Note::Progress {
                    member,
                    label,
                    done,
                    total,
                } => out.push(Ran {
                    member,
                    token: 0,
                    effects: vec![json!({"kind": "progress", "label": label,
                        "done": done, "total": total})],
                    end: None,
                }),
                Note::Landed {
                    member,
                    token,
                    run,
                    result,
                    lease,
                } => {
                    if let Some(at) = self.rendering.iter().position(|&m| m == member) {
                        self.rendering.swap_remove(at);
                    }
                    let ran = editing.land(
                        member,
                        run,
                        result,
                        lease,
                        &mut Here {
                            live: &mut self.live,
                            followed: &mut self.followed,
                        },
                        &mut self.ids,
                    );
                    out.push(self.went(member, token, ran, lease));
                }
            }
        }
        // **A pass that ended on its own is taken in**: the transport stopped
        // at its end, and the member hears it now rather than at the next
        // thing asked of it, and its window is told as a window's run is.
        for member in editing.stopped() {
            let playing = json!({"verb": "playing", "window": true});
            out.push(self.act(editing, member, playing, 0, None));
        }
        // the metronome of a pass that rolls on and on goes on with it
        editing.metronomes(&mut self.ids);
        // a recording followed to the regions it leaves
        let before = editing.version();
        let recorded = editing.recordings(
            &mut Here {
                live: &mut self.live,
                followed: &mut self.followed,
            },
            &mut self.ids,
        );
        self.recorded |= editing.version() != before;
        for (member, ran) in recorded {
            let ends = !editing.save_waits(member);
            let token = ends.then(|| self.waiting.remove(&member)).flatten();
            out.push(self.went(member, token.unwrap_or(0), ran, None));
        }
        self.recording = editing.recording();
        if let Some((member, ran)) = editing.input_opened() {
            out.push(self.went(member, 0, ran, None));
        }
        // **A play that began with notes nobody can sound** says so
        for (member, reason) in editing.untaken().into_iter().chain(editing.unfound()) {
            out.push(Ran {
                member,
                token: 0,
                effects: vec![json!({"kind": "say", "reason": reason})],
                end: None,
            });
        }
        editing.let_effects_go(&mut self.ids);
        // **What something else freed is made again**: a panic on the
        // engine, a script's free. An audio member syncs its file in view
        // again through its own action, as an open does.
        for member in editing.recover(&mut self.ids) {
            let sound = json!({"verb": "sound", "window": true});
            out.push(self.act(editing, member, sound, 0, None));
        }
        // **What a plugin's own editor moved** reaches the multitrack that
        // sounds the effect as a move of its window, and a refusal to open
        // one is said there
        for (member, told) in editing.plugin_edits() {
            out.push(match told {
                clausters_apps::editing::PluginTold::Moved(event) => {
                    self.act(editing, member, event, 0, None)
                }
                clausters_apps::editing::PluginTold::Refused(why)
                | clausters_apps::editing::PluginTold::Stopped(why) => Ran {
                    member,
                    token: 0,
                    effects: vec![json!({"kind": "say", "reason": why})],
                    end: None,
                },
            });
        }
        // **A def sent or removed is listed by the catalogs shown**
        for member in editing.follow_defs(&mut self.ids) {
            out.push(Ran {
                member,
                token: 0,
                effects: vec![json!({"kind": "publish"})],
                end: None,
            });
        }
        out
    }

    /// What a run came to, its render handed to a thread of its own.
    fn went(
        &mut self,
        member: MemberId,
        token: u64,
        ran: clausters_apps::editing::Ran,
        lease: Option<u64>,
    ) -> Ran {
        if let Some(render) = ran.render {
            self.hand_off(member, token, render.run, render.steps, lease);
        }
        Ran {
            member,
            token,
            effects: ran.effects,
            end: ran.end,
        }
    }

    /// **A render carried out off the application's turn**: the steps on a
    /// thread of their own, their progress and their end said back.
    fn hand_off(
        &mut self,
        member: MemberId,
        token: u64,
        run: u64,
        steps: Vec<Step>,
        lease: Option<u64>,
    ) {
        self.rendering.push(member);
        let tx = self.notes.0.clone();
        let waker = self.waker.clone();
        let live = Arc::new(AtomicBool::new(true));
        let renders = self.live.entry(member).or_default();
        renders.retain(|r| r.load(Ordering::Acquire) && Arc::strong_count(r) > 1);
        renders.push(Arc::clone(&live));
        // the window is told at once that a render runs, not a tenth of a
        // second into it
        if let Some((label, (part, of))) =
            (steps.iter()).find_map(|step| step.label().map(|label| (label, step.part())))
        {
            let _ = tx.send(Note::Progress {
                member,
                label: label.to_string(),
                done: Some(part),
                total: of,
            });
        }
        let spawned = clausters_core::platform::threads::spawn("audio-render", move || {
            let mut last = web_time::Instant::now();
            let mut told = |label: &str, done, total| {
                // at most ten times a second, so a long render costs the
                // window nothing
                if last.elapsed().as_millis() >= 100 {
                    last = web_time::Instant::now();
                    let _ = tx.send(Note::Progress {
                        member,
                        label: label.to_string(),
                        done: Some(done),
                        total,
                    });
                }
            };
            let result = crate::steps::carry_while(&steps, &live, &mut told);
            drop(live);
            let _ = tx.send(Note::Progress {
                member,
                label: String::new(),
                done: None,
                total: 0,
            });
            let _ = tx.send(Note::Landed {
                member,
                token,
                run,
                result,
                lease,
            });
            waker.unpark();
        });
        if let Err(e) = spawned {
            let _ = self.notes.0.send(Note::Landed {
                member,
                token,
                run,
                result: Err(format!("no thread for the render: {e}")),
                lease,
            });
        }
    }
}
