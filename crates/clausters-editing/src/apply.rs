//! **Applying an instance's ops**: the handle table, every [`Op`] as the
//! messages it is on the wire, and what those messages have to wait for.
//!
//! [`Instance::reconcile`](crate::instance::Instance::reconcile) says *what* to
//! do and deliberately not how; this is the how, written once. It was written
//! three times -- the Python client's `Playback.apply`, the web client's, and
//! the GUI host's own -- and the host's copy was the one that sent a buffer's
//! fill before its allocation and silenced the multitrack. The clients had it right
//! only because their `Buffer.from_samples` waited for the allocation inside
//! itself, which is a rule nobody could read off the op.
//!
//! So the waiting is **stated**, as [`Step`]s: a message to send, a `/done` to
//! wait for, a barrier to close. An endpoint walks the steps with its own
//! socket and its own way of waiting -- a script blocks, a page awaits, the host
//! resumes on the reply -- and none of them decides what goes on the wire.
//!
//! The numbers come from the endpoint's [`IdSpaces`], which is the core's one
//! allocation policy, so what this hands out cannot collide with anything else
//! the same client allocates.
//!
//! # Taken from the reference client
//!
//! Every message here is the one the Python client's objects send for the same
//! op -- `Group.graph`, `Group`, `Group.add_slot`, `Group.move_slot`, `Synth`, `Node.set`,
//! `Buffer.from_samples`, `Buffer.free`, `Server.transport_group` -- with the
//! same add actions and the same order, so replacing that client's applier
//! with this one changes nothing a server can see.

use clausters_core::dsp::dither::Dither;
use std::collections::HashMap;

use clausters_core::wire::ids::{IdError, IdSpaces, Space};
use clausters_core::wire::osc::{OscMessage, OscType};
use serde_json::{Value, json};

use crate::instance::{Handle, Op, Place, Port, Ports};

/// Where a node goes relative to its target -- the server's add actions.
const ADD_TAIL: i32 = 1;
const ROOT: i32 = 0;
const ADD_BEFORE: i32 = 2;
const ADD_AFTER: i32 = 3;
/// The `/group_sortMode` that says a group's order is its signal's.
const COMPENSATED: i32 = 2;
/// The mode of a group whose children the server keeps in order.
const SORTED: i32 = 1;

/// Group `node` made by `action` at `target`, and called `name`.
fn new_group(node: i32, action: i32, target: i32, name: String) -> Step {
    let mut args: Vec<OscType> = [node, action, target].map(OscType::Int).into();
    args.push(OscType::String(name));
    send("/group_new", args)
}

/// **One thing an endpoint does to carry out the ops**, in order.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// Send this message.
    Send(OscMessage),
    /// Wait for `/done <command> [index]` (or its `/fail`) before the next
    /// step: the command was asynchronous and what follows needs it finished.
    AwaitDone {
        /// The command whose completion is awaited.
        command: String,
        /// The index the `/done` names, where it names one.
        index: Option<i32>,
    },
    /// Close the batch: send `/server_sync id` and wait for its reply, which
    /// the server gives only once every asynchronous command sent earlier has
    /// completed.
    Sync(i32),
    /// **Render a score offline into a file, and wait for it**: what an
    /// edit's processing is when its takes live on disk. Nothing is sent to
    /// the server the other steps go to: the endpoint renders the score on an
    /// offline instance of its own (a `--nrt` process natively, a Worker in a
    /// page) and the queue is released when the file is written.
    Render(Render),
    /// **Measure a file, and wait for it**: its peaks, the summary of a
    /// file opened without one, and its statistics, what an inspector's
    /// Analyze asks for -- the file read once, in blocks, by the endpoint,
    /// and what it measures written with the core's folds
    /// (`clausters_core::analysis::peaks::measure`,
    /// `clausters_core::analysis::statistics`).
    Measure {
        /// The PCM file measured.
        path: String,
        /// Where its peaks are written, the spectral summary beside them.
        /// Empty: not written.
        peaks: String,
        /// Where its statistics are written, as JSON. Empty: not measured.
        statistics: String,
        /// What it is for, as its progress is shown.
        label: String,
    },
    /// **Put a file in the place of another, which is kept**, and wait for
    /// it: what a save over a file a list reads does to keep the list's
    /// frames. The endpoint does it in its own filesystem (the disk natively,
    /// the page's storage in a tab), and there is a whole file at `to` all the
    /// while (`clausters_core::platform::files::replace`).
    Replace {
        /// The file that takes the place.
        from: String,
        /// The place.
        to: String,
        /// Where the file that was there is from then on.
        held: String,
    },
    /// **Copy a file, and wait for it**: what an import that keeps its files
    /// in a multitrack's folder does with each, the user's own left as it
    /// was. The endpoint copies it a piece at a time in its own filesystem
    /// (the disk natively, the page's storage in a tab), named `to` once it
    /// is whole.
    Copy {
        /// The file copied.
        from: String,
        /// Where the copy goes.
        to: String,
    },
    /// **Put a file that is gone back, and wait for it**: written at `path`
    /// from the file held open since it was read
    /// (`clausters_core::platform::files::Kept`), and left alone where a file
    /// is there by then.
    PutBack {
        /// Where it goes.
        path: String,
        /// The file held.
        kept: clausters_core::platform::files::Kept,
    },
    /// **Write cue points into a file just written, and wait for it**: a
    /// take's markers, each a frame and a label (empty for none), added to
    /// the sound file a save wrote (`clausters_core::formats::pcm::write_cue_points`)
    /// in the endpoint's filesystem.
    Mark {
        /// The sound file.
        path: String,
        /// The cue points, in the order of their frames.
        points: Vec<(u64, String)>,
    },
    /// Write a prepared document through the endpoint's file layer, and wait
    /// for confirmation. Paths name disk natively and OPFS in a page.
    Store {
        /// Destination path.
        path: String,
        /// The document's bytes, captured at preparation: text for a
        /// multitrack or a score, binary for a MIDI file.
        contents: Vec<u8>,
    },
}

/// **A list a render reads**, fed by the endpoint's reader into one mono
/// buffer per channel, from `buffer` on, which the score reads with a
/// `TransportDiskIn` each (channel 0 of `buffer + c`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Read {
    /// The first of its buffers.
    pub buffer: i32,
    /// Its parts, in the order they play.
    pub parts: Vec<clausters_document::clipboard::SegmentPart>,
    /// Its channels.
    pub channels: u32,
    /// The rate it is read at, the render's.
    pub rate: f64,
    /// Read from its last frame to its first: a reverse.
    #[serde(default)]
    pub backwards: bool,
    /// **A multitrack's track, read as it plays**: its regions placed on
    /// its frames, in place of `parts`. What a render of a multitrack reads,
    /// which the application that holds the files carries out; it is not
    /// written with the step.
    #[serde(skip)]
    pub placed: Option<Placed>,
}

/// **A track's regions, held for a render**: compared by the list they
/// share, since one is the same reading of one track.
#[derive(Debug, Clone)]
pub struct Placed(pub std::sync::Arc<clausters_document::multitrack::read::PlacedList>);

impl PartialEq for Placed {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Step {
    /// **Whether it works on files** -- a render, a measure, a file moved,
    /// copied or stored, cue points written: what the application that
    /// holds an editor carries out in its filesystem, and never a server.
    pub fn on_files(&self) -> bool {
        match self {
            Step::Render(_)
            | Step::Measure { .. }
            | Step::Replace { .. }
            | Step::Copy { .. }
            | Step::PutBack { .. }
            | Step::Store { .. }
            | Step::Mark { .. } => true,
            Step::Send(_) | Step::AwaitDone { .. } | Step::Sync(_) => false,
        }
    }

    /// **What a step that takes a while is for**, as its progress is shown:
    /// a render's or a measure's label; `None` for every other step.
    pub fn label(&self) -> Option<&str> {
        match self {
            Step::Render(render) => Some(&render.label),
            Step::Measure { label, .. } => Some(label),
            Step::Store { .. } | Step::PutBack { .. } => Some("Save"),
            _ => None,
        }
    }

    /// Which part of the work it is for a step is, and of how many
    /// ([`Render::part`]); the whole of it for a step that is no render.
    pub fn part(&self) -> (u64, u64) {
        match self {
            Step::Render(render) => render.part,
            _ => WHOLE,
        }
    }

    /// This step, a render, writing its file at `rate` ([`Render::to_rate`]).
    #[must_use]
    pub fn at_rate(mut self, rate: f64) -> Step {
        if let Step::Render(render) = &mut self {
            render.to_rate = (rate != render.rate).then_some(rate);
        }
        self
    }

    /// This step, a render, writing its file through `dither`
    /// ([`Render::dither`]).
    #[must_use]
    pub fn dithered(mut self, dither: Dither) -> Step {
        if let Step::Render(render) = &mut self {
            render.dither = dither;
        }
        self
    }

    /// This step, a render, as part `part` of the `of` its work is made in.
    #[must_use]
    pub fn as_part(mut self, part: u64, of: u64) -> Step {
        if let Step::Render(render) = &mut self {
            render.part = (part, of.max(1));
        }
        self
    }

    /// **The files a step writes**, each in a folder that must be there
    /// before the step is carried out: a render's output and its peaks, a
    /// measure's peaks, a copy, a stored document, and both ends of a
    /// replace. None for a step that writes no file.
    pub fn writes(&self) -> Vec<&str> {
        match self {
            Step::Render(render) => [
                render.path.as_str(),
                render.peaks.as_str(),
                render.statistics.as_str(),
            ]
            .into_iter()
            .filter(|path| !path.is_empty())
            .collect(),
            Step::Measure {
                peaks, statistics, ..
            } => [peaks.as_str(), statistics.as_str()]
                .into_iter()
                .filter(|path| !path.is_empty())
                .collect(),
            Step::Replace { to, held, .. } => vec![to, held],
            Step::Copy { to, .. } => vec![to],
            Step::PutBack { path, .. } | Step::Store { path, .. } | Step::Mark { path, .. } => {
                vec![path]
            }
            Step::Send(_) | Step::AwaitDone { .. } | Step::Sync(_) => Vec::new(),
        }
    }
}

/// **An offline render a step asks for**: the score, in the binary format
/// `--nrt` reads, and the file it is rendered into.
#[derive(Debug, Clone, PartialEq)]
pub struct Render {
    /// The binary score.
    pub score: Vec<u8>,
    /// The file the render's output is written to; its extension names the
    /// container (a WAV, a W64 or an RF64).
    pub path: String,
    /// **Where what it writes is measured to**: the peaks of the output,
    /// folded block by block as the render writes them
    /// (`clausters_core::analysis::peaks::measure`), the spectral summary beside them.
    /// Empty: not measured.
    pub peaks: String,
    /// **Where the statistics of what it writes are written**, as JSON,
    /// folded as the peaks are (`clausters_core::analysis::statistics`).
    /// Empty: not measured. A render with no `path` and these is a
    /// measure of a list: what it reads, written nowhere.
    pub statistics: String,
    /// **The lists the score reads**, fed to it by the endpoint's own reader
    /// of takes: the engine reads no file and no list.
    pub reads: Vec<Read>,
    /// The render's sample rate.
    pub rate: f64,
    /// Its output channels.
    pub channels: usize,
    /// The output's sample format (`int16`, `int24`, `float`).
    pub format: String,
    /// **The sample rate of the file it writes**, where it is another than
    /// the render's: what is rendered is taken to it on its way to the file
    /// (`clausters_core::dsp::resample::Converter`). `None` for the render's.
    pub to_rate: Option<f64>,
    /// **What its samples are rounded to the format with**
    /// (`clausters_core::dsp::dither`), after any change of rate.
    pub dither: Dither,
    /// **What the render is for**, as its progress is shown: the words of the
    /// verb that asked for it ("Reverse"). Empty where none did.
    pub label: String,
    /// **Which part of the work it is**, and of how many: the measure and the
    /// gain of a normalize are the two halves of one progress.
    pub part: (u64, u64),
}

/// A render that is the whole of the work it is for.
pub const WHOLE: (u64, u64) = (0, 1);

/// **What an endpoint arranges differently**: how many samples one fill may
/// carry, which is its carrier's bound.
///
/// Where the multitrack is made and how the transport is bound used to differ too --
/// a client bound the multitrack's graph at the root, the GUI host a group of its
/// own -- and they are the same everywhere now ([`Op::Follow`], [`Op::Governed`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Endpoint {
    /// The most samples one `/buffer_setRange` carries -- the endpoint's
    /// transport bound.
    pub chunk: usize,
}

impl Default for Endpoint {
    fn default() -> Self {
        Endpoint { chunk: 8192 }
    }
}

/// **Where a playback's ops are carried out**: into steps an endpoint walks
/// against a server ([`Applier`]), or into the commands of an engine the
/// application holds, pushed as they are applied (which answer no steps). A
/// playback is written once over either.
pub trait Medium: std::fmt::Debug {
    /// Carries `ops` out, allocating from `ids`; the steps left to walk.
    ///
    /// **An allocation that fails leaves out what it was for and no more**:
    /// what it would have made, and every node told to use it, which would
    /// otherwise read or write whatever its control stands at. Everything else
    /// is carried out, and the answer is the space that ran out first, with
    /// the steps of what was made in [`Self::unsent`].
    fn apply(&mut self, ops: Vec<Op>, ids: &mut IdSpaces) -> Result<Vec<Step>, IdError>;
    /// The first bus of the run a handle became, and how long it is.
    fn bus(&self, handle: &str) -> Option<(i32, usize)>;
    /// The node a handle became.
    fn node(&self, handle: &str) -> Option<i32>;
    /// The buffer a handle became.
    fn buffer(&self, handle: &str) -> Option<i32>;
    /// How many nodes it is holding.
    fn node_count(&self) -> usize;

    /// **The steps of an [`Self::apply`] that ran out of a space**, once:
    /// what was made all the same. A medium that leaves no steps has none, and
    /// what nobody takes goes out before the next ops' steps.
    fn unsent(&mut self) -> Vec<Step> {
        Vec::new()
    }

    /// **Whether a node it made was freed by something else** -- a client's
    /// panic, a script's free: what it made is then not what it holds, and
    /// its playback makes it again ([`Self::forget_lost`] first). A medium
    /// that cannot tell answers `false`.
    fn lost(&self) -> bool {
        false
    }

    /// **Whether it has MIDI outputs to send notes out of**
    /// ([`crate::outputs`]): an application's engine has, and a server and a
    /// render have none.
    fn midi_outputs(&self) -> bool {
        false
    }

    /// Forgets the nodes freed by something else, so what is made again is
    /// made from nothing and a free sends nothing for what is gone.
    fn forget_lost(&mut self) {}

    /// **Ops that allocate nothing** -- a def, a barrier, a `/node_run`, a
    /// transport command -- carried out with no id space to take from.
    fn apply_plain(&mut self, ops: Vec<Op>) -> Vec<Step> {
        let mut none = IdSpaces::new(
            clausters_core::wire::ids::ServerShape::DEFAULT,
            clausters_core::wire::ids::IdShare::WHOLE,
        );
        self.apply(ops, &mut none).unwrap_or_default()
    }

    /// **A command of a playback's transport**, as the op that carries it
    /// out: nothing while it has none, since nothing of it is made yet.
    fn on_transport(&mut self, transport: Option<i32>, addr: &str, args: &[OscType]) -> Vec<Step> {
        match transport.and_then(|transport| transport_op(transport, addr, args)) {
            Some(op) => self.apply_plain(vec![op]),
            None => Vec::new(),
        }
    }
}

impl<M: Medium + ?Sized> Medium for Box<M> {
    fn apply(&mut self, ops: Vec<Op>, ids: &mut IdSpaces) -> Result<Vec<Step>, IdError> {
        (**self).apply(ops, ids)
    }

    fn bus(&self, handle: &str) -> Option<(i32, usize)> {
        (**self).bus(handle)
    }

    fn node(&self, handle: &str) -> Option<i32> {
        (**self).node(handle)
    }

    fn midi_outputs(&self) -> bool {
        (**self).midi_outputs()
    }

    fn buffer(&self, handle: &str) -> Option<i32> {
        (**self).buffer(handle)
    }

    fn node_count(&self) -> usize {
        (**self).node_count()
    }

    fn unsent(&mut self) -> Vec<Step> {
        (**self).unsent()
    }

    fn lost(&self) -> bool {
        (**self).lost()
    }

    fn forget_lost(&mut self) {
        (**self).forget_lost();
    }
}

impl Medium for Applier {
    fn apply(&mut self, ops: Vec<Op>, ids: &mut IdSpaces) -> Result<Vec<Step>, IdError> {
        Applier::apply(self, ops, ids)
    }

    fn bus(&self, handle: &str) -> Option<(i32, usize)> {
        Applier::bus(self, handle)
    }

    fn node(&self, handle: &str) -> Option<i32> {
        Applier::node(self, handle)
    }

    fn buffer(&self, handle: &str) -> Option<i32> {
        Applier::buffer(self, handle)
    }

    fn node_count(&self) -> usize {
        Applier::node_count(self)
    }

    fn unsent(&mut self) -> Vec<Step> {
        std::mem::take(&mut self.unsent)
    }
}

/// **What an instance's handles became** in one medium: the nodes, buses
/// and buffers its ops made, each taken from the id spaces as it is made
/// and given back as it is freed. Every medium keeps its own -- an
/// endpoint's [`Applier`], an engine an application holds -- and carries out
/// the same op the same way against it; what differs is only what the op
/// becomes, a message or an engine's command.
#[derive(Debug, Clone, Default)]
pub struct Handles {
    nodes: HashMap<Handle, i32>,
    buses: HashMap<Handle, (i32, usize)>,
    /// The buses of `buses` that are audio buses, which go back to their own
    /// space.
    audio: std::collections::HashSet<Handle>,
    buffers: HashMap<Handle, i32>,
    /// The groups at the top of the server's tree, where another playback's
    /// stand beside them.
    top: std::collections::HashSet<Handle>,
    /// The nodes that are one synth, whose controls are mapped by the node's
    /// own command and not as a graph's ports.
    plain: std::collections::HashSet<Handle>,
    /// The handles nothing was made for, a space having run out.
    unmade: std::collections::HashSet<Handle>,
}

impl Handles {
    /// **Whether `op` can be carried out**: not where it makes a node told
    /// to use what was never made ([`Medium::apply`]), which is then not made
    /// either.
    pub fn admits(&mut self, op: &Op) -> bool {
        if let Some(freed) = op.frees() {
            self.unmade.remove(freed);
        }
        let admitted = !op.uses().any(|used| self.unmade.contains(used));
        if let Some(handle) = op.makes() {
            if admitted {
                self.unmade.remove(handle);
            } else {
                self.unmade.insert(handle.clone());
            }
        }
        admitted
    }

    /// The space `handle` was to be allocated from had no room for it.
    pub fn fell_short(&mut self, handle: Option<Handle>) {
        self.unmade.extend(handle);
    }

    /// The node a handle became.
    #[must_use]
    pub fn node(&self, handle: &str) -> Option<i32> {
        self.nodes.get(handle).copied()
    }

    /// Whether a node some handle became is not `alive` any more.
    #[must_use]
    pub fn lost(&self, alive: impl Fn(i32) -> bool) -> bool {
        self.nodes.values().any(|&node| !alive(node))
    }

    /// Forgets every handle whose node is not `alive`, as a free forgets
    /// what it took.
    pub fn forget_lost(&mut self, alive: impl Fn(i32) -> bool) {
        self.nodes.retain(|_, node| alive(*node));
        self.top.retain(|handle| self.nodes.contains_key(handle));
        self.plain.retain(|handle| self.nodes.contains_key(handle));
    }

    /// The first bus of the run a handle became, and how long it is.
    #[must_use]
    pub fn bus(&self, handle: &str) -> Option<(i32, usize)> {
        self.buses.get(handle).copied()
    }

    /// The buffer a handle became.
    #[must_use]
    pub fn buffer(&self, handle: &str) -> Option<i32> {
        self.buffers.get(handle).copied()
    }

    /// How many nodes it is holding.
    #[must_use]
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// **A node for `handle`**, taken from `ids`.
    pub fn new_node(&mut self, handle: Handle, ids: &mut IdSpaces) -> Result<i32, IdError> {
        let node = ids.alloc(Space::Nodes, 1)? as i32;
        self.nodes.insert(handle, node);
        Ok(node)
    }

    /// **A node of one synth for `handle`**, taken from `ids`.
    pub fn new_synth(&mut self, handle: Handle, ids: &mut IdSpaces) -> Result<i32, IdError> {
        self.plain.insert(handle.clone());
        self.new_node(handle, ids)
    }

    /// Whether `handle` is one synth, whose controls are its own.
    #[must_use]
    pub fn is_synth(&self, handle: &str) -> bool {
        self.plain.contains(handle)
    }

    /// **A plain group for `handle`** and what it is called: at `place`, or at
    /// the top of the server's tree, where one beside a group of the top is
    /// too.
    pub fn new_group(
        &mut self,
        handle: Handle,
        place: Option<&Place>,
        ids: &mut IdSpaces,
    ) -> Result<(i32, String), IdError> {
        let top = match place {
            None => true,
            Some(Place::Before(beside) | Place::After(beside)) => self.top.contains(beside),
            Some(Place::In(_)) => false,
        };
        let node = self.new_node(handle.clone(), ids)?;
        if top {
            self.top.insert(handle.clone());
        }
        let name = self.called(&handle, None).unwrap_or_default();
        Ok((node, name))
    }

    /// **What the group `handle` became is called** in the server's tree:
    /// `name`, or what its handle says of it, which is its last part. A group
    /// at the top has its id in it too, since every playback of a server has
    /// one of the same name there.
    #[must_use]
    pub fn called(&self, handle: &str, name: Option<&str>) -> Option<String> {
        let node = self.node(handle)?;
        let last = handle.rsplit('/').next().unwrap_or(handle);
        // a name of digits alone is a node's id
        let digits = last.chars().all(|c| c.is_ascii_digit());
        let of_handle = || match digits {
            true => handle.replace('/', ":"),
            false => last.to_string(),
        };
        let name = name.map_or_else(of_handle, str::to_string);
        Some(match self.top.contains(handle) {
            true => format!("{name}:{node}"),
            false => name,
        })
    }

    /// What `from` became is `to`'s ([`Op::Rename`]).
    pub fn rename(&mut self, from: &str, to: Handle) {
        for table in [&mut self.nodes, &mut self.buffers] {
            if let Some(held) = table.remove(from) {
                table.insert(to.clone(), held);
            }
        }
        if let Some(held) = self.buses.remove(from) {
            self.buses.insert(to.clone(), held);
        }
        let marks = [&mut self.audio, &mut self.top, &mut self.plain];
        for marked in marks.into_iter().chain([&mut self.unmade]) {
            if marked.remove(from) {
                marked.insert(to.clone());
            }
        }
    }

    /// **The node `handle` became, out of the table**, with every node of
    /// `forget` -- what freeing a group frees inside it, which only leaves
    /// the table, since a second free would name a node already gone. Its
    /// id comes back when the node ends (`IdSpaces::node_ended`), not here.
    pub fn free_node(&mut self, handle: &str, forget: &[Handle]) -> Option<i32> {
        let node = self.nodes.remove(handle);
        self.top.remove(handle);
        self.plain.remove(handle);
        for handle in forget {
            self.nodes.remove(handle);
            self.plain.remove(handle);
        }
        node
    }

    /// **A run of `channels` buses for `handle`** (at least one), audio
    /// buses or control buses, taken from `ids`.
    pub fn new_bus(
        &mut self,
        handle: Handle,
        channels: usize,
        audio: bool,
        ids: &mut IdSpaces,
    ) -> Result<(i32, usize), IdError> {
        let channels = channels.max(1);
        let space = if audio {
            Space::AudioBuses
        } else {
            Space::ControlBuses
        };
        let first = ids.alloc(space, channels)? as i32;
        if audio {
            self.audio.insert(handle.clone());
        }
        self.buses.insert(handle, (first, channels));
        Ok((first, channels))
    }

    /// The buses `handle` became, given back to their space.
    pub fn free_bus(&mut self, handle: &str, ids: &mut IdSpaces) {
        if let Some((first, channels)) = self.buses.remove(handle) {
            let space = if self.audio.remove(handle) {
                Space::AudioBuses
            } else {
                Space::ControlBuses
            };
            // A refused release means the table and the spaces went out of
            // step, which the spaces report; the bus is gone either way.
            let _ = ids.release(space, i64::from(first), channels);
        }
    }

    /// **A buffer for `handle`**, taken from `ids`.
    pub fn new_buffer(&mut self, handle: Handle, ids: &mut IdSpaces) -> Result<i32, IdError> {
        let bufnum = ids.alloc(Space::Buffers, 1)? as i32;
        self.buffers.insert(handle, bufnum);
        Ok(bufnum)
    }

    /// The buffer `handle` became, out of the table and given back.
    pub fn free_buffer(&mut self, handle: &str, ids: &mut IdSpaces) -> Option<i32> {
        let bufnum = self.buffers.remove(handle)?;
        let _ = ids.release(Space::Buffers, i64::from(bufnum), 1);
        Some(bufnum)
    }

    /// **The ports as the controls they set**, buses and buffers resolved
    /// through the table; a port naming nothing made is left out.
    #[must_use]
    pub fn controls(&self, ports: &Ports) -> Vec<(String, f32)> {
        ports
            .iter()
            .filter_map(|(name, port)| {
                let value = match port {
                    Port::Number(value) => *value as f32,
                    Port::Bus { bus, offset } => {
                        let (first, _) = self.bus(bus)?;
                        (first + *offset as i32) as f32
                    }
                    Port::Buffer { buffer } => self.buffer(buffer)? as f32,
                    Port::Node { node } => self.node(node)? as f32,
                };
                Some((name.clone(), value))
            })
            .collect()
    }
}

/// **What the ops made**, and the steps that make more.
#[derive(Debug, Clone)]
pub struct Applier {
    endpoint: Endpoint,
    handles: Handles,
    next_sync: i32,
    /// The steps of the last ops that ran out of a space ([`Medium::unsent`]).
    unsent: Vec<Step>,
}

impl Applier {
    /// An applier that has made nothing yet.
    pub fn new(endpoint: Endpoint) -> Applier {
        Applier {
            endpoint,
            handles: Handles::default(),
            next_sync: 1,
            unsent: Vec::new(),
        }
    }

    /// The node a handle became.
    pub fn node(&self, handle: &str) -> Option<i32> {
        self.handles.node(handle)
    }

    /// The first bus of the run a handle became, and how long it is -- what a
    /// meter strip is read from.
    pub fn bus(&self, handle: &str) -> Option<(i32, usize)> {
        self.handles.bus(handle)
    }

    /// The buffer a handle became.
    pub fn buffer(&self, handle: &str) -> Option<i32> {
        self.handles.buffer(handle)
    }

    /// How many nodes it is holding.
    pub fn node_count(&self) -> usize {
        self.handles.node_count()
    }

    /// **The ops as steps**, allocating from `ids`.
    ///
    /// The order is the crate's: a def before the graph that names it, a
    /// buffer before the reader pointed at it, a node freed before the one that
    /// replaces it. An allocation that fails leaves out what it was for
    /// ([`Medium::apply`]).
    pub fn apply(&mut self, ops: Vec<Op>, ids: &mut IdSpaces) -> Result<Vec<Step>, IdError> {
        let mut steps = std::mem::take(&mut self.unsent);
        let mut short = None;
        for op in ops {
            if !self.handles.admits(&op) {
                continue;
            }
            let handle = op.makes().cloned();
            if let Err(e) = self.one(op, ids, &mut steps) {
                self.handles.fell_short(handle);
                short.get_or_insert(e);
            }
        }
        match short {
            None => Ok(steps),
            Some(e) => {
                self.unsent = steps;
                Err(e)
            }
        }
    }

    fn one(&mut self, op: Op, ids: &mut IdSpaces, steps: &mut Vec<Step>) -> Result<(), IdError> {
        match op {
            Op::Def { family, spec } => steps.push(send(
                "/def_send",
                vec![OscType::String(family), OscType::String(spec.to_string())],
            )),
            Op::Barrier => steps.push(self.sync()),
            Op::Graph {
                handle,
                parent,
                graph,
                ports,
                name,
            } => {
                let Some(target) = self.node(&parent) else {
                    return Ok(());
                };
                let node = self.handles.new_node(handle.clone(), ids)?;
                let mut args = vec![
                    OscType::String(graph),
                    OscType::Int(node),
                    OscType::Int(ADD_TAIL),
                    OscType::Int(target),
                ];
                args.extend(self.ports(&ports));
                steps.push(send("/graph_new", args));
                steps.extend(self.name(&handle, name.as_deref()));
            }
            Op::Name { handle, name } => steps.extend(self.name(&handle, Some(&name))),
            Op::Rename { from, to } => self.handles.rename(&from, to),
            Op::Order { handle, place } => {
                let (command, beside) = match &place {
                    Place::Before(node) => ("/node_before", node),
                    Place::After(node) => ("/node_after", node),
                    Place::In(group) => ("/group_tail", group),
                };
                if let (Some(node), Some(beside)) = (self.node(&handle), self.node(beside)) {
                    let pair = match place {
                        Place::In(_) => [beside, node],
                        _ => [node, beside],
                    };
                    steps.push(send(command, pair.map(OscType::Int).into()));
                }
            }
            // A group at the top, following: `Group` and
            // `Server.transport_follow`.
            Op::Follow { handle, transport } => {
                let (node, name) = self.handles.new_group(handle, None, ids)?;
                steps.push(new_group(node, ADD_TAIL, ROOT, name));
                steps.push(send(
                    "/transport_follow",
                    vec![OscType::Int(transport), OscType::Int(node)],
                ));
                steps.push(Step::AwaitDone {
                    command: "/transport_follow".into(),
                    index: None,
                });
            }
            Op::Governed {
                handle,
                parent,
                transport,
            } => {
                let Some(target) = self.node(&parent) else {
                    return Ok(());
                };
                let (node, name) = self
                    .handles
                    .new_group(handle, Some(&Place::In(parent)), ids)?;
                steps.push(new_group(node, ADD_TAIL, target, name));
                steps.push(send(
                    "/transport_group",
                    vec![OscType::Int(transport), OscType::Int(node)],
                ));
                steps.push(Step::AwaitDone {
                    command: "/transport_group".into(),
                    index: None,
                });
            }
            Op::Compensate { handle } => {
                if let Some(node) = self.node(&handle) {
                    steps.push(send(
                        "/group_sortMode",
                        vec![OscType::Int(node), OscType::Int(COMPENSATED)],
                    ));
                }
            }
            Op::Parallel { handle } => {
                if let Some(node) = self.node(&handle) {
                    for (command, mode) in [("/group_sortMode", SORTED), ("/group_parallel", 1)] {
                        steps.push(send(command, vec![OscType::Int(node), OscType::Int(mode)]));
                    }
                }
            }
            Op::AudioBus { handle, channels } => {
                self.handles.new_bus(handle, channels, true, ids)?;
            }
            Op::Run { handle, run } => {
                if let Some(node) = self.node(&handle) {
                    steps.push(send(
                        "/node_run",
                        vec![OscType::Int(node), OscType::Int(i32::from(run))],
                    ));
                }
            }
            Op::Group { handle, place } => {
                let (at, action) = match &place {
                    Place::Before(node) => (node, ADD_BEFORE),
                    Place::After(node) => (node, ADD_AFTER),
                    Place::In(group) => (group, ADD_TAIL),
                };
                let Some(target) = self.node(at) else {
                    return Ok(());
                };
                let (node, name) = self.handles.new_group(handle, Some(&place), ids)?;
                steps.push(new_group(node, action, target, name));
            }
            Op::Slot {
                handle,
                target,
                slot,
                ports,
            } => {
                let Some(instance) = self.node(&target) else {
                    return Ok(());
                };
                let node = self.handles.new_node(handle, ids)?;
                let mut args = vec![
                    OscType::Int(instance),
                    OscType::String(slot),
                    OscType::Int(node),
                ];
                args.extend(self.ports(&ports));
                steps.push(send("/graph_addSlot", args));
            }
            Op::Insert {
                handle,
                target,
                slot,
                def,
                ports,
            } => {
                let Some(instance) = self.node(&target) else {
                    return Ok(());
                };
                let node = self.handles.new_node(handle, ids)?;
                let mut args = vec![
                    OscType::Int(instance),
                    OscType::String(slot),
                    OscType::Int(node),
                    OscType::String(def),
                ];
                args.extend(self.ports(&ports));
                steps.push(send("/graph_addSlot", args));
            }
            Op::Synth {
                handle,
                def,
                target,
                ports,
            } => {
                let Some(group) = self.node(&target) else {
                    return Ok(());
                };
                let node = self.handles.new_synth(handle, ids)?;
                let mut args = vec![
                    OscType::String(def),
                    OscType::Int(node),
                    OscType::Int(ADD_TAIL),
                    OscType::Int(group),
                ];
                args.extend(self.ports(&ports));
                steps.push(send("/synth_new", args));
            }
            Op::Voices {
                handle,
                def,
                target,
                voices,
                ports,
            } => {
                let Some(group) = self.node(&target) else {
                    return Ok(());
                };
                let node = self.handles.new_node(handle, ids)?;
                let mut args = voices_args(def, node, group, voices);
                args.extend(self.ports(&ports));
                steps.push(send("/voices_new", args));
            }
            // A control bus is the client's to count and the server's to hold:
            // nothing goes on the wire.
            Op::Bus { handle, channels } => {
                self.handles.new_bus(handle, channels, false, ids)?;
            }
            // **Allocate, wait, fill, close** -- `Buffer.from_samples`. The
            // allocation is asynchronous, so a fill sent before its `/done` is
            // refused and the table reads nothing.
            Op::Buffer { handle, samples } => {
                let bufnum = self.handles.new_buffer(handle, ids)?;
                steps.push(send(
                    "/buffer_alloc",
                    vec![
                        OscType::Int(bufnum),
                        OscType::Int(samples.len().max(1) as i32),
                        OscType::Int(1),
                    ],
                ));
                steps.push(Step::AwaitDone {
                    command: "/buffer_alloc".into(),
                    index: Some(bufnum),
                });
                if !samples.is_empty() {
                    let chunk = self.endpoint.chunk.max(1);
                    for (i, run) in samples.chunks(chunk).enumerate() {
                        let blob = clausters_core::wire::osc::sample_blob(run);
                        steps.push(send(
                            "/buffer_setRange",
                            vec![
                                OscType::Int(bufnum),
                                OscType::Int((i * chunk) as i32),
                                OscType::Blob(blob),
                            ],
                        ));
                    }
                    steps.push(self.sync());
                }
            }
            Op::Set { handle, ports } => {
                if let Some(node) = self.node(&handle) {
                    let mut args = vec![OscType::Int(node)];
                    args.extend(self.ports(&ports));
                    steps.push(send("/node_set", args));
                }
            }
            Op::Move { handle, target } => {
                if let (Some(slot), Some(instance)) = (self.node(&handle), self.node(&target)) {
                    steps.push(send(
                        "/graph_moveSlot",
                        vec![OscType::Int(slot), OscType::Int(instance)],
                    ));
                }
            }
            Op::Map { handle, port, bus } => {
                if let (Some(node), Some((index, _))) = (self.node(&handle), self.bus(&bus)) {
                    steps.push(send(
                        self.maps(&handle),
                        vec![
                            OscType::Int(node),
                            OscType::String(port),
                            OscType::Int(index),
                        ],
                    ));
                }
            }
            // A handle with nothing behind it is a node that is already gone,
            // and a message naming one would reach whatever holds that id next.
            Op::Unmap { handle, port } => {
                if let Some(node) = self.node(&handle) {
                    steps.push(send(
                        self.maps(&handle),
                        vec![OscType::Int(node), OscType::String(port), OscType::Int(-1)],
                    ));
                }
            }
            // The id comes back when the server says the node ended
            // (`IdSpaces::node_ended`), not here: it is in flight until then.
            Op::Free { handle, forget } => {
                if let Some(node) = self.handles.free_node(&handle, &forget) {
                    steps.push(send("/node_free", vec![OscType::Int(node)]));
                }
            }
            Op::FreeBus { handle } => self.handles.free_bus(&handle, ids),
            Op::FreeBuffer { handle } => {
                if let Some(bufnum) = self.handles.free_buffer(&handle, ids) {
                    steps.push(send("/buffer_free", vec![OscType::Int(bufnum)]));
                }
            }
            Op::FreeDef { names } => {
                if !names.is_empty() {
                    steps.push(send(
                        "/def_free",
                        names.into_iter().map(OscType::String).collect(),
                    ));
                }
            }
            Op::TransportRun { transport, rolling } => steps.extend(transport_command(
                transport,
                if rolling {
                    "/transport_play"
                } else {
                    "/transport_stop"
                },
                Vec::new(),
            )),
            Op::TransportLocate { transport, sample } => steps.extend(transport_command(
                transport,
                "/transport_locateSample",
                vec![OscType::Long(sample)],
            )),
            Op::TransportLoop { transport, span } => steps.extend(transport_command(
                transport,
                "/transport_loop",
                span.map_or_else(Vec::new, |(start, end)| {
                    vec![OscType::Long(start), OscType::Long(end)]
                }),
            )),
            Op::TransportChain {
                transport,
                spans,
                repeats,
            } => {
                let mut args = Vec::new();
                if !spans.is_empty() {
                    args.push(OscType::Int(i32::from(repeats)));
                }
                args.extend(
                    (spans.iter())
                        .flat_map(|(start, end)| [OscType::Long(*start), OscType::Long(*end)]),
                );
                steps.extend(transport_command(transport, "/transport_chain", args));
            }
            Op::TransportEnd { transport, mark } => steps.extend(transport_command(
                transport,
                "/transport_end",
                mark.map_or_else(Vec::new, |(end, back)| {
                    vec![OscType::Long(end), OscType::Long(back)]
                }),
            )),
            Op::TransportFade { transport, samples } => steps.extend(transport_command(
                transport,
                "/transport_fade",
                vec![OscType::Long(samples)],
            )),
            // **The cue is an engine's an application holds**, never sent
            // over the wire: a server a client plays has no reader to ready
            // (`TransportDiskIn` reads only what an application feeds it).
            // The same for a recount: only an application reads its takes at
            // a speed.
            Op::TransportCue { .. }
            | Op::TransportReset { .. }
            | Op::TransportOpen { .. }
            | Op::Live { .. }
            | Op::TransportRecount { .. } => {}
            Op::FillBus { handle, value } => {
                if let Some((bus, channels)) = self.handles.bus(&handle) {
                    steps.push(send(
                        "/bus_fill",
                        vec![
                            OscType::Int(bus),
                            OscType::Int(channels as i32),
                            OscType::Float(value),
                        ],
                    ));
                }
            }
            Op::Lane {
                transport,
                lane,
                target,
            } => steps.extend(transport_command(
                transport,
                "/lane_new",
                vec![OscType::Int(lane), OscType::Int(target)],
            )),
            Op::LaneSet { lane, data } => {
                steps.push(send(
                    "/lane_set",
                    vec![OscType::Int(lane), OscType::String(data)],
                ));
                steps.push(Step::AwaitDone {
                    command: "/lane_set".into(),
                    index: None,
                });
            }
            Op::LaneAmend { lane, data } => {
                steps.push(send(
                    "/lane_amend",
                    vec![OscType::Int(lane), OscType::String(data)],
                ));
                steps.push(Step::AwaitDone {
                    command: "/lane_amend".into(),
                    index: None,
                });
            }
            Op::LaneFree { lane } => {
                steps.push(send("/lane_free", vec![OscType::Int(lane)]));
                steps.push(Step::AwaitDone {
                    command: "/lane_free".into(),
                    index: None,
                });
            }
        }
        Ok(())
    }

    /// The command that maps what `handle` became: a graph's port, or the
    /// control of a node that is one synth.
    fn maps(&self, handle: &str) -> &'static str {
        match self.handles.is_synth(handle) {
            true => "/node_map",
            false => "/graph_map",
        }
    }

    /// The group `handle` became, called `name` or what its handle says.
    fn name(&self, handle: &str, name: Option<&str>) -> Option<Step> {
        let name = self.handles.called(handle, name)?;
        let node = OscType::Int(self.node(handle)?);
        Some(send("/group_name", vec![node, OscType::String(name)]))
    }

    fn sync(&mut self) -> Step {
        let id = self.next_sync;
        self.next_sync += 1;
        Step::Sync(id)
    }

    /// A port list as OSC pairs, every reference resolved through the tables.
    ///
    /// A port naming a resource the table does not hold is left out and the
    /// rest of the node still arrives: the reconciler does not emit one, and a
    /// whole strip that does not come because one port could not resolve is
    /// worse than a strip with that port unset.
    fn ports(&self, ports: &Ports) -> Vec<OscType> {
        self.handles
            .controls(ports)
            .into_iter()
            .flat_map(|(name, value)| [OscType::String(name), OscType::Float(value)])
            .collect()
    }
}

pub(crate) fn send(addr: &str, args: Vec<OscType>) -> Step {
    Step::Send(OscMessage {
        addr: addr.into(),
        args,
    })
}

/// **A transport command as the op that carries it out** in a medium, or
/// `None` for an address no op names: `/transport_play`, `/transport_stop`,
/// `/transport_locateSample`, `/transport_loop` and `/transport_end` (each
/// with its two samples, or none to clear) and `/transport_fade`.
pub(crate) fn transport_op(transport: i32, addr: &str, args: &[OscType]) -> Option<Op> {
    let long = |i: usize| match args.get(i) {
        Some(OscType::Long(v)) => *v,
        _ => 0,
    };
    Some(match addr {
        "/transport_play" => Op::TransportRun {
            transport,
            rolling: true,
        },
        "/transport_stop" => Op::TransportRun {
            transport,
            rolling: false,
        },
        "/transport_locateSample" => Op::TransportLocate {
            transport,
            sample: long(0),
        },
        "/transport_loop" => Op::TransportLoop {
            transport,
            span: (args.len() == 2).then(|| (long(0), long(1))),
        },
        "/transport_end" => Op::TransportEnd {
            transport,
            mark: (args.len() == 2).then(|| (long(0), long(1))),
        },
        "/transport_fade" => Op::TransportFade {
            transport,
            samples: long(0),
        },
        _ => return None,
    })
}

/// What `/voices_new` is told before its controls: `voices` voices of `def`,
/// node `node`, last in `group`.
#[must_use]
pub fn voices_args(def: String, node: i32, group: i32, voices: usize) -> Vec<OscType> {
    vec![
        OscType::String(def),
        OscType::Int(node),
        OscType::Int(ADD_TAIL),
        OscType::Int(group),
        OscType::Int(voices as i32),
    ]
}

/// A command on `transport` whose `/done` the rest waits for: the transport's
/// id in front, where every transport command carries it. Both playbacks
/// drive their transport through it.
pub(crate) fn transport_command(transport: i32, addr: &str, args: Vec<OscType>) -> Vec<Step> {
    let mut with_id = vec![OscType::Int(transport)];
    with_id.extend(args);
    vec![
        send(addr, with_id),
        Step::AwaitDone {
            command: addr.into(),
            index: None,
        },
    ]
}

/// **The steps as JSON**, for a client that walks them in its own language.
///
/// `{"send": {"addr", "args"}}` with each argument tagged by its OSC type --
/// `{"i": n}`, `{"f": x}`, `{"s": "..."}`, `{"h": n}` for an `int64`,
/// `{"b": [x, ...]}` for a blob of little-endian `f32`, which the client
/// packs, and `{"x": "hex"}` for a blob of any other bytes; `{"await": {"command",
/// "index"}}`; `{"sync": id}`.
/// **A count or an index of frames, as it crosses the wire**: an `int32`
/// where it fits and an `int64` past it, which the server reads for a span's
/// start and length -- never one wrapped negative at twelve hours of audio.
pub fn count_arg(n: u64) -> OscType {
    match i32::try_from(n) {
        Ok(n) => OscType::Int(n),
        Err(_) => OscType::Long(i64::try_from(n).unwrap_or(i64::MAX)),
    }
}

pub fn steps_json(steps: &[Step]) -> Value {
    Value::Array(
        steps
            .iter()
            .map(|step| match step {
                Step::Send(message) => json!({"send": {
                    "addr": message.addr,
                    "args": message.args.iter().map(arg_json).collect::<Vec<_>>(),
                }}),
                Step::AwaitDone { command, index } => {
                    json!({"await": {"command": command, "index": index}})
                }
                Step::Sync(id) => json!({ "sync": id }),
                Step::Replace { from, to, held } => {
                    json!({"replace": {"from": from, "to": to, "held": held}})
                }
                Step::Copy { from, to } => json!({"copy": {"from": from, "to": to}}),
                Step::PutBack { path, .. } => json!({"putBack": {"path": path}}),
                Step::Mark { path, points } => json!({"mark": {"path": path, "points": points}}),
                // a text document reads as itself, and any other as hex, as
                // a render's score does
                Step::Store { path, contents } => match std::str::from_utf8(contents) {
                    Ok(text) => json!({"store": {"path": path, "contents": text}}),
                    Err(_) => json!({"store": {"path": path, "hex": hex(contents)}}),
                },
                Step::Measure {
                    path,
                    peaks,
                    statistics,
                    label,
                } => json!({"measure": {"path": path, "peaks": peaks,
                    "statistics": statistics, "label": label}}),
                Step::Render(render) => json!({"render": {
                    "score": hex(&render.score),
                    "path": render.path,
                    "peaks": render.peaks,
                    "statistics": render.statistics,
                    "reads": render.reads,
                    "rate": render.rate,
                    "channels": render.channels,
                    "format": render.format,
                    "to_rate": render.to_rate,
                    "dither": render.dither,
                    "label": render.label,
                    "part": [render.part.0, render.part.1],
                }}),
            })
            .collect(),
    )
}

/// Bytes as lowercase hex, the way a step's blob argument rides.
fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Hex back to bytes, or `None` for text that is not.
fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok())
        .collect()
}

/// **Steps read back** from [`steps_json`]'s own shape: what a client hands a
/// [`Runner`](crate::run::Runner) after a playback answered it. A step this
/// cannot read is left out rather than guessed, and so is an argument.
pub fn steps_from_json(steps: &Value) -> Vec<Step> {
    let Some(steps) = steps.as_array() else {
        return Vec::new();
    };
    steps
        .iter()
        .filter_map(|step| {
            if let Some(send) = step.get("send") {
                return Some(Step::Send(OscMessage {
                    addr: send.get("addr")?.as_str()?.to_string(),
                    args: send
                        .get("args")
                        .and_then(Value::as_array)
                        .map(|args| args.iter().filter_map(arg_from_json).collect())
                        .unwrap_or_default(),
                }));
            }
            if let Some(wait) = step.get("await") {
                return Some(Step::AwaitDone {
                    command: wait.get("command")?.as_str()?.to_string(),
                    index: wait.get("index").and_then(Value::as_i64).map(|i| i as i32),
                });
            }
            if let Some(stored) = step.get("store") {
                return Some(Step::Store {
                    path: stored.get("path")?.as_str()?.to_string(),
                    contents: match stored.get("contents").and_then(Value::as_str) {
                        Some(text) => text.as_bytes().to_vec(),
                        None => unhex(stored.get("hex")?.as_str()?)?,
                    },
                });
            }
            if let Some(replaced) = step.get("replace") {
                return Some(Step::Replace {
                    from: replaced.get("from")?.as_str()?.to_string(),
                    to: replaced.get("to")?.as_str()?.to_string(),
                    held: replaced.get("held")?.as_str()?.to_string(),
                });
            }
            if let Some(marked) = step.get("mark") {
                return Some(Step::Mark {
                    path: marked.get("path")?.as_str()?.to_string(),
                    points: marked
                        .get("points")?
                        .as_array()?
                        .iter()
                        .filter_map(|p| {
                            Some((p.get(0)?.as_u64()?, p.get(1)?.as_str()?.to_string()))
                        })
                        .collect(),
                });
            }
            if let Some(copied) = step.get("copy") {
                return Some(Step::Copy {
                    from: copied.get("from")?.as_str()?.to_string(),
                    to: copied.get("to")?.as_str()?.to_string(),
                });
            }
            if let Some(measured) = step.get("measure") {
                let text = |key: &str| {
                    measured
                        .get(key)
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string()
                };
                return Some(Step::Measure {
                    path: measured.get("path")?.as_str()?.to_string(),
                    peaks: text("peaks"),
                    statistics: text("statistics"),
                    label: text("label"),
                });
            }
            if let Some(render) = step.get("render") {
                return Some(Step::Render(Render {
                    score: unhex(render.get("score")?.as_str()?)?,
                    path: render.get("path")?.as_str()?.to_string(),
                    peaks: render
                        .get("peaks")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    statistics: render
                        .get("statistics")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    reads: render
                        .get("reads")
                        .cloned()
                        .and_then(|reads| serde_json::from_value(reads).ok())
                        .unwrap_or_default(),
                    rate: render.get("rate")?.as_f64()?,
                    channels: render.get("channels")?.as_u64()? as usize,
                    format: render
                        .get("format")
                        .and_then(Value::as_str)
                        .unwrap_or("float")
                        .to_string(),
                    to_rate: render.get("to_rate").and_then(Value::as_f64),
                    dither: render
                        .get("dither")
                        .cloned()
                        .and_then(|dither| serde_json::from_value(dither).ok())
                        .unwrap_or_default(),
                    label: render
                        .get("label")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    part: render
                        .get("part")
                        .cloned()
                        .and_then(|part| serde_json::from_value(part).ok())
                        .unwrap_or(WHOLE),
                }));
            }
            step.get("sync")
                .and_then(Value::as_i64)
                .map(|id| Step::Sync(id as i32))
        })
        .collect()
}

/// One argument read back from [`arg_json`]'s tagged shape.
pub fn arg_from_json(arg: &Value) -> Option<OscType> {
    if let Some(v) = arg.get("i") {
        return Some(OscType::Int(v.as_i64()? as i32));
    }
    if let Some(v) = arg.get("h") {
        return Some(OscType::Long(v.as_i64()?));
    }
    if let Some(v) = arg.get("f") {
        return Some(OscType::Float(v.as_f64()? as f32));
    }
    if let Some(v) = arg.get("s") {
        return Some(OscType::String(v.as_str()?.to_string()));
    }
    if let Some(v) = arg.get("x").and_then(Value::as_str) {
        let bytes = (0..v.len() / 2)
            .map(|i| u8::from_str_radix(v.get(2 * i..2 * i + 2)?, 16).ok())
            .collect::<Option<Vec<u8>>>()?;
        return Some(OscType::Blob(bytes));
    }
    let samples: Vec<f32> = arg
        .get("b")?
        .as_array()?
        .iter()
        .map(|v| v.as_f64().unwrap_or(0.0) as f32)
        .collect();
    Some(OscType::Blob(clausters_core::wire::osc::sample_blob(
        &samples,
    )))
}

/// One argument in the tagged shape a client reads.
pub fn arg_json(arg: &OscType) -> Value {
    match arg {
        OscType::Int(v) => json!({ "i": v }),
        OscType::Float(v) => json!({ "f": v }),
        OscType::String(v) => json!({ "s": v }),
        OscType::Long(v) => json!({ "h": v }),
        // A blob of samples travels as its numbers, which is what a fill is.
        // Anything else -- a bundle `/sched_atTransport` carries -- goes as its
        // bytes, in hex: four bytes read as an `f32` can be a NaN or an
        // infinity, which JSON has no number for.
        OscType::Blob(bytes) => {
            let samples: Vec<f32> = clausters_core::wire::osc::blob_samples(bytes).collect();
            if bytes.len() % 4 == 0 && samples.iter().all(|s| s.is_finite()) {
                json!({ "b": samples })
            } else {
                json!({ "x": bytes.iter().map(|b| format!("{b:02x}")).collect::<String>() })
            }
        }
        other => json!({ "s": format!("{other:?}") }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clausters_core::wire::ids::{IdShare, ServerShape};

    fn ids() -> IdSpaces {
        IdSpaces::new(
            ServerShape {
                max_nodes: 1024,
                audio_buses: 1024,
                outputs: 2,
                inputs: 0,
                control_buses: 16384,
                buffers: 1024,
                transports: 8,
                event_buses: 64,
            },
            IdShare::WHOLE,
        )
    }

    fn addrs(steps: &[Step]) -> Vec<String> {
        steps
            .iter()
            .map(|s| match s {
                Step::Send(m) => m.addr.clone(),
                Step::AwaitDone { command, .. } => format!("await {command}"),
                Step::Sync(_) => "sync".into(),
                Step::Render(r) => format!("render {}", r.path),
                Step::Measure { peaks, .. } => format!("measure {peaks}"),
                Step::Replace { to, .. } => format!("replace {to}"),
                Step::Copy { to, .. } => format!("copy {to}"),
                Step::PutBack { path, .. } => format!("put back {path}"),
                Step::Store { path, .. } => format!("store {path}"),
                Step::Mark { path, .. } => format!("mark {path}"),
            })
            .collect()
    }

    /// **A table is filled after its buffer exists, and the step says so.**
    ///
    /// The defect behind this module: an endpoint that sent the fill right
    /// after the allocation had every fill refused, and a curve over an empty
    /// table silenced the multitrack. The wait is part of the answer now.
    #[test]
    fn a_buffer_is_allocated_awaited_filled_and_closed() {
        let mut applier = Applier::new(Endpoint { chunk: 2 });
        let steps = applier
            .apply(
                vec![Op::Buffer {
                    handle: "curvebuf".into(),
                    samples: vec![0.5, 1.0, 0.25],
                }],
                &mut ids(),
            )
            .unwrap();
        assert_eq!(
            addrs(&steps),
            [
                "/buffer_alloc",
                "await /buffer_alloc",
                "/buffer_setRange",
                "/buffer_setRange",
                "sync"
            ],
            "chunked by the endpoint's bound and closed with one barrier"
        );
        assert_eq!(applier.buffer("curvebuf"), Some(0));
    }

    /// The messages are the reference client's: the transport's group at the
    /// root and bound, the graph at its tail, a group before the node named, a
    /// slot inside its instance, and node ids from the client's own space.
    #[test]
    fn nodes_are_placed_as_the_reference_client_places_them() {
        let mut applier = Applier::new(Endpoint::default());
        let mut spaces = ids();
        let steps = applier
            .apply(
                vec![
                    Op::Follow {
                        handle: "transport".into(),
                        transport: 1,
                    },
                    Op::Graph {
                        handle: "multitrack".into(),
                        parent: "transport".into(),
                        graph: "mt.multitrack".into(),
                        ports: Ports::new(),
                        name: None,
                    },
                    Op::Group {
                        handle: "curves".into(),
                        place: Place::Before("multitrack".into()),
                    },
                    Op::Slot {
                        handle: "track:1".into(),
                        target: "multitrack".into(),
                        slot: "tracks".into(),
                        ports: Ports::new(),
                    },
                ],
                &mut spaces,
            )
            .unwrap();
        let Step::Send(group) = &steps[0] else {
            panic!("the transport's group first")
        };
        assert_eq!(group.addr, "/group_new");
        assert_eq!(group.args[0], OscType::Int(1000), "the client range");
        assert_eq!(group.args[1], OscType::Int(ADD_TAIL));
        assert_eq!(group.args[2], OscType::Int(ROOT), "at the root");
        assert_eq!(
            addrs(&steps)[1..],
            [
                "/transport_follow",
                "await /transport_follow",
                "/graph_new",
                "/group_name",
                "/group_new",
                "/graph_addSlot"
            ]
        );
        // every group is called what its handle says, one at the top with its
        // id: another playback has one of the same name there
        let name = |step: &Step| match step {
            Step::Send(message) => message.args.last().cloned(),
            _ => None,
        };
        let called = [0, 4, 5].map(|n| name(&steps[n]));
        let said = ["transport:1000", "multitrack", "curves"];
        assert_eq!(called, said.map(|name| Some(OscType::String(name.into()))));
        let Step::Send(graph) = &steps[3] else {
            unreachable!()
        };
        assert_eq!(
            graph.args[3],
            OscType::Int(1000),
            "the multitrack inside the transport's group"
        );
    }

    /// **A curve drives a node of one synth by the node's own command**, and a
    /// graph's port by the graph's: the other is refused.
    #[test]
    fn a_map_is_the_command_of_what_it_maps() {
        let mut applier = Applier::new(Endpoint::default());
        let mut spaces = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
        let map = |handle: &str| Op::Map {
            handle: handle.into(),
            port: "gain".into(),
            bus: "curve".into(),
        };
        let ops = vec![
            Op::Follow {
                handle: "top".into(),
                transport: 1,
            },
            Op::Bus {
                handle: "curve".into(),
                channels: 1,
            },
            Op::Synth {
                handle: "one".into(),
                def: "s".into(),
                target: "top".into(),
                ports: Ports::new(),
            },
            map("one"),
            map("top"),
        ];
        let sent = addrs(&applier.apply(ops, &mut spaces).unwrap());
        assert_eq!(sent[sent.len() - 2..], ["/node_map", "/graph_map"]);
    }

    /// **A move names both nodes from the table**, and a move whose slot or
    /// instance has nothing behind it sends nothing.
    #[test]
    fn a_move_is_one_message_naming_both_nodes() {
        let mut applier = Applier::new(Endpoint::default());
        let mut spaces = ids();
        let made = applier
            .apply(
                vec![
                    Op::Follow {
                        handle: "transport".into(),
                        transport: 1,
                    },
                    Op::Graph {
                        handle: "multitrack".into(),
                        parent: "transport".into(),
                        graph: "mt.multitrack.2".into(),
                        ports: Ports::new(),
                        name: None,
                    },
                    Op::Slot {
                        handle: "track:1".into(),
                        target: "multitrack".into(),
                        slot: "tracks".into(),
                        ports: Ports::new(),
                    },
                    Op::Slot {
                        handle: "track:2".into(),
                        target: "multitrack".into(),
                        slot: "tracks".into(),
                        ports: Ports::new(),
                    },
                    Op::Slot {
                        handle: "clip:3".into(),
                        target: "track:1".into(),
                        slot: "clips.1".into(),
                        ports: Ports::new(),
                    },
                ],
                &mut spaces,
            )
            .unwrap();
        assert!(!made.is_empty());
        let steps = applier
            .apply(
                vec![
                    Op::Move {
                        handle: "clip:3".into(),
                        target: "track:2".into(),
                    },
                    Op::Move {
                        handle: "clip:9".into(),
                        target: "track:2".into(),
                    },
                ],
                &mut spaces,
            )
            .unwrap();
        let [Step::Send(moved)] = &steps[..] else {
            panic!("one message: {steps:?}")
        };
        assert_eq!(moved.addr, "/graph_moveSlot");
        assert_eq!(
            moved.args,
            vec![
                OscType::Int(applier.node("clip:3").unwrap()),
                OscType::Int(applier.node("track:2").unwrap()),
            ]
        );
    }

    /// A port resolves through the table; one naming nothing is left out.
    #[test]
    fn ports_resolve_through_the_table() {
        let mut applier = Applier::new(Endpoint::default());
        let mut spaces = ids();
        applier
            .apply(
                vec![
                    Op::Bus {
                        handle: "meter".into(),
                        channels: 2,
                    },
                    Op::Follow {
                        handle: "transport".into(),
                        transport: 1,
                    },
                    Op::Graph {
                        handle: "multitrack".into(),
                        parent: "transport".into(),
                        graph: "mt.multitrack".into(),
                        ports: [
                            ("gain".to_string(), Port::Number(0.5)),
                            (
                                "out".to_string(),
                                Port::Bus {
                                    bus: "meter".into(),
                                    offset: 1,
                                },
                            ),
                            (
                                "nowhere".to_string(),
                                Port::Buffer {
                                    buffer: "missing".into(),
                                },
                            ),
                        ]
                        .into_iter()
                        .collect(),
                        name: None,
                    },
                ],
                &mut spaces,
            )
            .unwrap();
        let (first, _) = applier.bus("meter").unwrap();
        let steps = applier
            .apply(
                vec![Op::Set {
                    handle: "multitrack".into(),
                    ports: [(
                        "out".to_string(),
                        Port::Bus {
                            bus: "meter".into(),
                            offset: 1,
                        },
                    )]
                    .into_iter()
                    .collect(),
                }],
                &mut spaces,
            )
            .unwrap();
        let Step::Send(set) = &steps[0] else {
            unreachable!()
        };
        assert_eq!(set.args[2], OscType::Float((first + 1) as f32));
    }

    /// Freeing takes the resources back to the spaces they came from, except a
    /// node id, which is in flight until the server says the node ended.
    #[test]
    fn frees_give_back_what_they_took() {
        let mut applier = Applier::new(Endpoint::default());
        let mut spaces = ids();
        applier
            .apply(
                vec![
                    Op::Bus {
                        handle: "b".into(),
                        channels: 2,
                    },
                    Op::Buffer {
                        handle: "t".into(),
                        samples: vec![],
                    },
                    Op::Follow {
                        handle: "transport".into(),
                        transport: 1,
                    },
                    Op::Graph {
                        handle: "multitrack".into(),
                        parent: "transport".into(),
                        graph: "g".into(),
                        ports: Ports::new(),
                        name: None,
                    },
                ],
                &mut spaces,
            )
            .unwrap();
        let steps = applier
            .apply(
                vec![
                    Op::FreeBus { handle: "b".into() },
                    Op::FreeBuffer { handle: "t".into() },
                    Op::Free {
                        handle: "multitrack".into(),
                        forget: vec![],
                    },
                ],
                &mut spaces,
            )
            .unwrap();
        assert_eq!(addrs(&steps), ["/buffer_free", "/node_free"]);
        assert_eq!(spaces.in_use(Space::ControlBuses), 0);
        assert_eq!(spaces.in_use(Space::Buffers), 0);
        assert_eq!(
            spaces.in_use(Space::Nodes),
            2,
            "the transport's group and the multitrack, until their /node_end"
        );
    }

    /// The JSON a client walks: typed arguments, and a blob as its samples.
    #[test]
    fn steps_are_read_back_as_they_were_written() {
        let steps = vec![
            Step::Send(OscMessage {
                addr: "/buffer_setRange".into(),
                args: vec![
                    OscType::Int(3),
                    OscType::Long(1 << 40),
                    OscType::Float(0.5),
                    OscType::String("x".into()),
                    OscType::Blob(clausters_core::wire::osc::sample_blob(&[0.25, -1.0])),
                ],
            }),
            Step::AwaitDone {
                command: "/buffer_alloc".into(),
                index: Some(3),
            },
            Step::AwaitDone {
                command: "/transport_play".into(),
                index: None,
            },
            Step::Sync(9),
            Step::Store {
                path: "/sessions/document.json".into(),
                contents: "{\"channels\":2}\n".into(),
            },
        ];
        assert_eq!(steps_from_json(&steps_json(&steps)), steps);
    }

    #[test]
    fn steps_cross_as_typed_json() {
        let steps = vec![
            send(
                "/buffer_setRange",
                vec![
                    OscType::Int(3),
                    OscType::Int(0),
                    OscType::Blob(0.5f32.to_le_bytes().to_vec()),
                ],
            ),
            Step::AwaitDone {
                command: "/buffer_alloc".into(),
                index: Some(3),
            },
            Step::Sync(1),
        ];
        let json = steps_json(&steps);
        assert_eq!(json[0]["send"]["args"][2]["b"][0], 0.5);
        assert_eq!(json[1]["await"]["index"], 3);
        assert_eq!(json[2]["sync"], 1);
    }
}
