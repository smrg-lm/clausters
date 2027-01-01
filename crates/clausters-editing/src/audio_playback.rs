//! **How the audio editor is played**: its nodes, its transport, and the
//! steps that carry every verb out.
//!
//! The multitrack's is [`crate::playback`]; this is the audio editor's, built
//! the same way and over its own defs ([`clausters_core::graphs::audio_editor`]). It
//! sends nothing: every verb answers [`Step`]s, and the caller -- a client's
//! editor, or the GUI host -- sends them and waits where they say.
//!
//! # One structure, one file in focus
//!
//! An audio editor works on several files at once and plays one of them. So
//! there is one structure per playback: an editor group that **follows** the
//! editor's transport, holding a group the transport **governs** and the
//! output after it. Every open file is one `ae.play` instance in the governed
//! group, all writing the editor's bus, and **every one but the file in focus
//! is paused** (`/node_run 0`): the transport's freeze is the governed group's
//! own flag and a child's is its own, so a thaw does not wake a paused file.
//! Switching files pauses one instance and runs another; nothing is rebuilt.
//!
//! **Several files may sound together**, on the one transport
//! ([`AudioEditorPlayback::play_with`]): a window of takes recorded side by
//! side plays them as one, each its own instance on the editor's bus, which
//! sums them. The file in focus still rules the pass -- its frames are what
//! a locate, a loop and an end are measured in -- and the others run beside
//! it until a play of one file alone pauses them again.
//!
//! # The transport is the editor's own
//!
//! One allocated from the caller's id spaces (`Space::Transports`) the first
//! time it needs it, not the multitrack's: playing a take never moves a
//! multitrack's position, and an endpoint's playback never plays on another's
//! -- a client's audio editor and the GUI host's take monitor are two of
//! these on one server, each on its own. [`AudioEditorPlayback::close`]
//! releases it. It is given a ramp ([`FADE_SECS`]), so a stop rolls
//! out while the output's declick falls to zero and a play rises from it, and
//! neither edge clicks.
//!
//! # Frames and samples
//!
//! A file is addressed in **its own frames** -- a cursor, a selection, the end
//! of the take -- and the transport in **engine samples**: the two are one
//! number only while the take was recorded at the engine's rate. The reader
//! scales its phase by `BufRateScale`, and every position this sends is the
//! frame at the engine's rate, so a 44.1 kHz take in a 48 kHz session plays at
//! its pitch and ends where it ends.
//!
//! **A take heard at another speed** ([`AudioEditorPlayback::set_speed`]) is
//! read by whoever holds it into as many samples as it lasts at that speed,
//! and the crossing here is that much shorter or longer: a frame, a loop and
//! an end are where they are in the take at any speed.

use std::collections::{BTreeMap, BTreeSet};

use clausters_core::graphs::audio_editor as ae;
use clausters_core::wire::ids::{IdError, IdSpaces};

use crate::apply::{Applier, Endpoint, Medium, Step};
use clausters_document::multitrack::nodes::PlannedEffect;

use crate::instance::{Instance, Op, Port, Ports};
use crate::pass::{self, Held, Pass, Passes};
use crate::playback::EffectReading;

/// How long a stop and a play ramp, in seconds: short enough that nobody hears
/// it as a fade, long enough that nobody hears an edge as a click.
pub const FADE_SECS: f64 = 0.005;

const EDITOR: &str = "editor";
const GOVERNED: &str = "editor/transport";
const OUTPUT: &str = "editor/output";
const BUS: &str = "editor/bus";
const METER: &str = "editor/meter";

fn play_handle(file: u64) -> String {
    format!("play:{file}")
}

fn reader_handle(file: u64, channel: usize) -> String {
    format!("reader:{file}:{channel}")
}

/// One open file, as it is sounding.
#[derive(Clone, Debug, PartialEq)]
struct File {
    channels: usize,
    /// The buffer each channel's reader plays: one for every channel, or
    /// one each (a mono stream per channel an application feeds).
    buffers: Vec<i32>,
    frames: u64,
    /// The take's own rate.
    rate: f64,
    /// Which of its channels each channel of its play graph is: the take's
    /// own order, but where some of them are heard through effects
    /// ([`AudioEditorPlayback::set_chain`]).
    order: Vec<usize>,
}

/// A pass left paused: its file, the frame of it and how it ends
/// ([`AudioEditorPlayback::left`]).
pub type LeftPass = (u64, u64, Pass);

/// **The audio editor, as it is playing**, its ops carried out in `M`: steps
/// for a server by default, or an engine the application holds.
#[derive(Debug, Clone)]
pub struct AudioEditorPlayback<M: Medium = Applier> {
    applier: M,
    /// The transport it plays on, once it has one, and whether
    /// [`Self::close`] gives it back.
    transport: Held,
    /// The engine's rate, as last synced.
    rate: f64,
    /// The editor bus's width, `0` while nothing is built.
    width: usize,
    /// The level its output is heard at ([`Self::set_level`]).
    level: f64,
    /// How fast its takes are read ([`Self::set_speed`]).
    speed: f64,
    /// The defs already sent, by name.
    sent: BTreeSet<String>,
    files: BTreeMap<u64, File>,
    /// The file that plays: every other one is paused, but those in `with`.
    focus: Option<u64>,
    /// The files that sound together with the one in focus.
    with: BTreeSet<u64>,
    /// The file the window shows, which need not be the one that plays: a
    /// pass goes on while the window looks at another file.
    viewed: Option<u64>,
    /// **Whether the transport rolls and its pass loops**: the rules every
    /// editor plays by ([`crate::pass`]), which this carries out on the file
    /// in focus.
    passes: Passes,
    /// **The effects heard as a take plays** ([`Self::set_chain`]): the chain
    /// of an instance that plays no multitrack, whose holder is a file's play
    /// graph, so a chain is made, told and freed by the multitrack's rule.
    chains: Instance,
    /// The file whose play graph holds the chain, while one does.
    heard: Option<u64>,
}

impl File {
    /// The buffer channel `channel`'s reader plays.
    fn buffer(&self, channel: usize) -> i32 {
        self.buffers
            .get(channel)
            .or_else(|| self.buffers.first())
            .copied()
            .unwrap_or(-1)
    }

    /// How far from its own the channel of the play graph is that channel
    /// `channel` is read onto.
    fn shift_of(&self, channel: usize) -> Port {
        let place = self.order.iter().position(|c| *c == channel);
        Port::from(place.unwrap_or(channel) as f64 - channel as f64)
    }

    /// The ports that point its play graph at the editor's bus.
    fn out_ports(&self) -> Ports {
        match self.channels {
            // a mono take goes to both sides
            1 => out_ports(&[0, 1]),
            _ => out_ports(&self.order),
        }
    }
}

impl AudioEditorPlayback {
    /// A playback that has made nothing yet and holds no transport, carrying
    /// out its steps for `endpoint`: it allocates a transport of its own the
    /// first time it needs one ([`Self::alloc_transport`]).
    pub fn new(endpoint: Endpoint) -> AudioEditorPlayback {
        AudioEditorPlayback::in_medium(Applier::new(endpoint))
    }

    /// A playback on transport `transport`, which is the caller's to name and
    /// is not given back.
    pub fn on(endpoint: Endpoint, transport: i32) -> AudioEditorPlayback {
        AudioEditorPlayback::in_medium_on(Applier::new(endpoint), transport)
    }
}

impl<M: Medium> AudioEditorPlayback<M> {
    /// A playback that has made nothing yet and holds no transport, its ops
    /// carried out in `medium`.
    pub fn in_medium(medium: M) -> AudioEditorPlayback<M> {
        AudioEditorPlayback {
            applier: medium,
            transport: Held::taken(),
            rate: 48_000.0,
            width: 0,
            level: 1.0,
            speed: 1.0,
            sent: BTreeSet::new(),
            files: BTreeMap::new(),
            focus: None,
            with: BTreeSet::new(),
            viewed: None,
            passes: Passes::default(),
            chains: Instance::new(),
            heard: None,
        }
    }

    /// [`Self::in_medium`] on transport `transport`, which is the caller's
    /// to name and is not given back.
    pub fn in_medium_on(medium: M, transport: i32) -> AudioEditorPlayback<M> {
        AudioEditorPlayback {
            transport: Held::named(transport),
            ..AudioEditorPlayback::in_medium(medium)
        }
    }

    /// The medium its ops are carried out in.
    pub fn medium(&self) -> &M {
        &self.applier
    }

    /// The transport it plays on -- what its commands name, and what a view
    /// drawing its play cursor reads -- or `None` before it has one.
    pub fn transport(&self) -> Option<i32> {
        self.transport.get()
    }

    /// **The transport it plays on, allocated from `ids` the first time**: one no
    /// other playback of this endpoint holds, nor any other client of the
    /// server. [`IdError::Exhausted`] when every one is in use -- the server
    /// has a fixed number of them (`--transports`).
    pub fn alloc_transport(&mut self, ids: &mut IdSpaces) -> Result<i32, IdError> {
        self.transport.alloc(ids)
    }

    /// Releases the transport it allocated, when it holds one.
    fn give_back(&mut self, ids: &mut IdSpaces) -> Result<(), IdError> {
        self.transport.give_back(ids)
    }

    /// **Makes file `file` sound as it now is**: `buffer`, holding `frames`
    /// frames of `channels` channels at `take_rate`, on an engine running at
    /// `rate`. The first call builds the editor's structure; a later one sets
    /// only what moved -- a new join is a new buffer and a new length, which
    /// reach the readers already there, so an edit while it plays is heard at
    /// once and nothing restarts. A file of another width is made again.
    ///
    /// A file that is not in focus is made paused; the first file is the
    /// focus.
    #[allow(clippy::too_many_arguments)]
    pub fn sync(
        &mut self,
        file: u64,
        buffer: i32,
        channels: usize,
        frames: u64,
        take_rate: f64,
        rate: f64,
        ids: &mut IdSpaces,
    ) -> Result<Vec<Step>, IdError> {
        self.sync_buffers(file, vec![buffer], channels, frames, take_rate, rate, ids)
    }

    /// [`Self::sync`] with **a buffer per channel**: channel `c`'s reader
    /// plays `buffers[c]`, a mono stream, which is how an application that
    /// holds its engine hands each reader its own fed stream.
    #[allow(clippy::too_many_arguments)]
    pub fn sync_streams(
        &mut self,
        file: u64,
        buffers: Vec<i32>,
        frames: u64,
        take_rate: f64,
        rate: f64,
        ids: &mut IdSpaces,
    ) -> Result<Vec<Step>, IdError> {
        let channels = buffers.len();
        self.sync_buffers(file, buffers, channels, frames, take_rate, rate, ids)
    }

    #[allow(clippy::too_many_arguments)]
    fn sync_buffers(
        &mut self,
        file: u64,
        buffers: Vec<i32>,
        channels: usize,
        frames: u64,
        take_rate: f64,
        rate: f64,
        ids: &mut IdSpaces,
    ) -> Result<Vec<Step>, IdError> {
        let channels = channels.clamp(1, ae::MAX_CHANNELS);
        if rate > 0.0 && rate.is_finite() {
            self.rate = rate;
        }
        let take_rate = if take_rate > 0.0 && take_rate.is_finite() {
            take_rate
        } else {
            self.rate
        };
        let rebuild = self
            .files
            .get(&file)
            .is_some_and(|f| f.channels != channels);
        let mut steps = Vec::new();
        if rebuild {
            // the effects go before the graph that holds them; whoever hears
            // them states them again over the new one
            steps.extend(self.clear_chain(file, ids)?);
        }
        steps.extend(self.defs(channels, ids.shape().outputs));
        steps.extend(self.structure(ae::width(channels), ids)?);
        let now = File {
            channels,
            buffers,
            frames,
            rate: take_rate,
            order: match self.files.get(&file) {
                Some(was) if was.channels == channels => was.order.clone(),
                _ => (0..channels).collect(),
            },
        };
        let mut ops = Vec::new();
        match self.files.get(&file) {
            Some(was) if was == &now => {}
            Some(was) if was.channels == channels => {
                let span = self.frames_to_samples(&now, frames) as f64;
                for channel in 0..channels {
                    ops.push(Op::Set {
                        handle: reader_handle(file, channel),
                        ports: ports(&[
                            (ae::BUF, Port::from(f64::from(now.buffer(channel)))),
                            (ae::SPAN, Port::from(span)),
                        ]),
                    });
                }
            }
            was => {
                if let Some(was) = was {
                    ops.push(self.free_file(file, was.channels));
                }
                self.focus.get_or_insert(file);
                ops.extend(self.make_file(file, &now));
            }
        }
        self.files.insert(file, now);
        steps.extend(self.applier.apply(ops, ids)?);
        Ok(steps)
    }

    /// **Frees what file `file` made**; the last file closed frees the
    /// editor's whole structure, so the node tree is the one before the first
    /// file opened. **The transport stays the editor's**, back at its start:
    /// a window with no file open goes on reading it, and the next file plays
    /// on it. Given back here, the next file took another, and the window's
    /// clock and play cursor stood still on the one before for as long as it
    /// was open; [`Self::close`] gives it back.
    pub fn close_file(&mut self, file: u64, ids: &mut IdSpaces) -> Result<Vec<Step>, IdError> {
        let Some(channels) = self.files.get(&file).map(|f| f.channels) else {
            return Ok(Vec::new());
        };
        if self.files.len() == 1 {
            let mut steps = self.clear(ids)?;
            steps.extend(self.cue(0));
            return Ok(steps);
        }
        let mut steps = self.clear_chain(file, ids)?;
        self.files.remove(&file);
        self.with.remove(&file);
        if self.focus == Some(file) {
            self.focus = None;
            if self.passes.rolling() {
                steps.extend(self.pause());
            }
            self.passes.end_pause();
            // what sounded with it pauses with it
            let beside: Vec<Op> = std::mem::take(&mut self.with)
                .into_iter()
                .map(|f| Op::Run {
                    handle: play_handle(f),
                    run: false,
                })
                .collect();
            steps.extend(self.apply_plain(beside));
        }
        let op = self.free_file(file, channels);
        steps.extend(self.applier.apply(vec![op], ids)?);
        Ok(steps)
    }

    /// **The effects file `file` is heard through as it plays**: `chain`,
    /// inserted on what its readers read and before the editor's bus, so the
    /// take on disk is as it was and what sounds is what a render of the list
    /// would write. `graphs` are the ones a mono effect on a wider take plays
    /// through ([`clausters_document::multitrack::nodes::Plan::fit_effects`]).
    ///
    /// One file is heard so at a time: the chain leaves the one that held it.
    /// Stated again with only a value or a bypass moved, only that is told,
    /// and nothing restarts. A file not open, or wider than a track may be,
    /// holds none.
    ///
    /// **Over some of its channels** (`on`, in order; none for every one) the
    /// chain is as wide as they are: they are read onto the first channels
    /// the effects are inserted on, and leave them for the ones they are.
    pub fn set_chain(
        &mut self,
        file: u64,
        chain: &[PlannedEffect],
        graphs: &[serde_json::Value],
        on: Option<&[u32]>,
        ids: &mut IdSpaces,
    ) -> Result<Vec<Step>, IdError> {
        let mut steps = Vec::new();
        if let Some(held) = self.heard.filter(|held| *held != file) {
            steps.extend(self.clear_chain(held, ids)?);
        }
        let holds = self
            .files
            .get(&file)
            .is_some_and(|f| ae::has_effects(f.channels));
        if !holds || (chain.is_empty() && self.heard.is_none()) {
            return Ok(steps);
        }
        let mut ops = Vec::new();
        self.order_channels(file, on.filter(|_| !chain.is_empty()), &mut ops);
        for graph in graphs {
            let name = graph["name"].as_str().unwrap_or_default().to_string();
            if self.sent.insert(name) {
                ops.push(Op::Def {
                    family: "graph".into(),
                    spec: graph.clone(),
                });
            }
        }
        let routes = chain.iter().flat_map(PlannedEffect::routes);
        self.chains.key_routes(routes, &mut ops);
        if !ops.is_empty() {
            ops.push(Op::Barrier);
        }
        // the slot keeps what the whole take is given, however many of its
        // channels the effects are on
        let mut chain = chain.to_vec();
        let width = self.files.get(&file).map_or(1, |f| f.channels);
        for effect in &mut chain {
            effect.channels = width;
        }
        self.chains.chain(&play_handle(file), &chain, &[], &mut ops);
        self.heard = (!chain.is_empty()).then_some(file);
        steps.extend(self.applier.apply(ops, ids)?);
        Ok(steps)
    }

    /// **`file`'s channels put in the order its effects are inserted in**:
    /// those of `first` before the others, each going out to the channel it
    /// is.
    fn order_channels(&mut self, file: u64, first: Option<&[u32]>, ops: &mut Vec<Op>) {
        let Some(f) = self.files.get_mut(&file) else {
            return;
        };
        let order = ordered(f.channels, first.unwrap_or_default());
        if order == f.order || f.channels < 2 {
            return;
        }
        f.order = order;
        for channel in 0..f.channels {
            ops.push(Op::Set {
                handle: reader_handle(file, channel),
                ports: ports(&[(ae::SHIFT, f.shift_of(channel))]),
            });
        }
        ops.push(Op::Set {
            handle: play_handle(file),
            ports: f.out_ports(),
        });
    }

    /// **Every effect heard**, by its id in the list, and the node it is:
    /// what a plugin's own editor opens over.
    pub fn effect_nodes(&self) -> Vec<(u64, i32)> {
        let Some(file) = self.heard else {
            return Vec::new();
        };
        self.chains
            .chain_handles(&play_handle(file))
            .into_iter()
            .filter_map(|(id, handle)| Some((id, self.applier.node(&handle)?)))
            .collect()
    }

    /// **What every effect heard says of its gain**, as a multitrack's
    /// playback says it of its own.
    pub fn effect_readings(&self) -> Vec<EffectReading> {
        let Some(file) = self.heard else {
            return Vec::new();
        };
        let said = self.chains.chain_readings(&play_handle(file)).into_iter();
        said.filter_map(|said| EffectReading::resolved(said, |at| self.applier.bus(at)))
            .collect()
    }

    /// The file heard through effects now, if one is.
    pub fn heard(&self) -> Option<u64> {
        self.heard
    }

    /// Frees the chain `file` holds, if it does.
    fn clear_chain(&mut self, file: u64, ids: &mut IdSpaces) -> Result<Vec<Step>, IdError> {
        if self.heard != Some(file) {
            return Ok(Vec::new());
        }
        self.heard = None;
        let mut ops = Vec::new();
        self.order_channels(file, None, &mut ops);
        self.chains.free_chain(&play_handle(file), true, &mut ops);
        self.applier.apply(ops, ids)
    }

    /// **Plays file `file` from frame `start`**, the pass ending as `pass`
    /// says: the file comes into focus (the one that was pauses), the loop or
    /// the end mark is set, the transport is located, **cued** and rolls.
    /// The cue has the readers read where the transport stands, and over the
    /// loop straight through, before it rolls, so the first frame played is
    /// the take's and not a silence while the disk catches up.
    pub fn play(&mut self, file: u64, start: u64, pass: Pass) -> Vec<Step> {
        self.play_with(file, &[], start, pass)
    }

    /// [`Self::play`] with **the files `with` sounding together** with
    /// `file`, on the same transport: each runs from the same position, and
    /// every other file pauses. `file` is the one in focus, so `start` and
    /// `pass` are in its frames; a file of `with` that is not open is left
    /// out.
    pub fn play_with(&mut self, file: u64, with: &[u64], start: u64, pass: Pass) -> Vec<Step> {
        let mut steps = self.sound(file, with);
        let Some(f) = self.files.get(&file).cloned() else {
            return steps;
        };
        let at = self.frames_of(&f);
        // the meter is not frozen by a stop: a pass begins with it empty
        let mut ops = vec![Op::Set {
            handle: OUTPUT.into(),
            ports: [(ae::METER_RESET_PORT.to_string(), Port::Number(1.0))].into(),
        }];
        ops.extend(self.passes.play(self.transport.get(), start, pass, &at));
        steps.extend(self.apply_plain(ops));
        steps
    }

    /// **The loop switch changed while the file plays**: the pass in progress
    /// ends as `pass` now says -- looping over its span, or going on to its end
    /// mark and back -- from where the transport stands, nothing located and
    /// nothing restarted. Stopped, it answers nothing: the next play reads the
    /// switch.
    pub fn set_pass(&mut self, pass: Pass) -> Vec<Step> {
        let at = self.focused_frames();
        let ops = self.passes.set_pass(self.transport.get(), pass, &at);
        self.apply_plain(ops)
    }

    /// **The selection of `file` was redrawn while it loops**: the loop is
    /// now over frames `[from, to)`, from where the transport stands, and
    /// with `place` the head goes to `from`. A sweep asks the span on every
    /// move and the place once, when it is let go: a transport past its
    /// loop's end runs on and never wraps, so a span drawn behind the head
    /// is one the head has to be put into.
    ///
    /// Nothing unless `file` is the one in focus, rolling, on a pass that
    /// loops. A pass that runs to its end keeps the end it was played with,
    /// and a stopped playback reads the selection on its next play.
    pub fn follow(&mut self, file: u64, from: u64, to: u64, place: bool) -> Vec<Step> {
        if self.focus != Some(file) {
            return Vec::new();
        }
        let Some(f) = self.files.get(&file).cloned() else {
            return Vec::new();
        };
        let at = self.frames_of(&f);
        let ops = self
            .passes
            .follow(self.transport.get(), (from, to), place, &at);
        self.apply_plain(ops)
    }

    /// Rolls the transport again from where it stands, the file in focus
    /// continuing where it paused.
    pub fn resume(&mut self) -> Vec<Step> {
        let ops = self.passes.resume(self.transport.get());
        self.apply_plain(ops)
    }

    /// **Pauses where it stands**: the stop rolls out its ramp, the output's
    /// declick falls to zero and the readers freeze with their state, so a
    /// resume continues. The meter falls on its own, since the output is not
    /// frozen; what an effect says it takes away does not, and is zeroed.
    pub fn pause(&mut self) -> Vec<Step> {
        let mut ops = self.passes.pause(self.transport.get());
        ops.extend(self.zeroed());
        self.apply_plain(ops)
    }

    /// What every effect of the files says it takes away, zeroed: they freeze
    /// as they are.
    fn zeroed(&self) -> Vec<Op> {
        let holders = self.files.keys().map(|file| play_handle(*file));
        holders
            .flat_map(|holder| self.chains.chain_readings(&holder))
            .filter_map(|(_, _, reduction)| Some(reduction?.0))
            .map(|handle| Op::FillBus { handle, value: 0.0 })
            .collect()
    }

    /// **Stops and goes back to `back`**, a frame of the file in focus: the
    /// next play starts from the position cursor, not from where the pass
    /// ended.
    pub fn stop(&mut self, back: u64) -> Vec<Step> {
        let at = self.focused_frames();
        let mut ops = self.passes.stop(self.transport.get(), back, &at);
        ops.extend(self.zeroed());
        self.apply_plain(ops)
    }

    /// **The window shows file `file` now, its position cursor at `frame`.**
    /// A pass in progress goes on, whichever file it plays: the window only
    /// looks elsewhere. Stopped, the file shown comes into focus and the
    /// transport stands on its cursor, so a play starts there and the play
    /// cursor is drawn on it.
    pub fn view(&mut self, file: u64, frame: u64) -> Vec<Step> {
        self.viewed = Some(file);
        if self.passes.rolling() {
            return Vec::new();
        }
        let mut steps = self.focus_on(file);
        steps.extend(self.locate(frame));
        steps
    }

    /// **Stops, from the window showing `file`**, and goes back to `back`, a
    /// frame of that file: whichever file was playing stops, and the one
    /// shown comes into focus, so the next play is over what is seen. It
    /// is a stop and no pause, so a play after it starts a pass.
    pub fn stop_viewing(&mut self, file: u64, back: u64) -> Vec<Step> {
        self.viewed = Some(file);
        let mut steps = self.pause();
        // a stop is no pause: the next play starts a pass from the cursor
        self.passes.end_pause();
        steps.extend(self.focus_on(file));
        steps.extend(self.locate(back));
        steps
    }

    /// **Whether the window draws the transport's line over the file it
    /// shows**: always, but while another file plays, since that line is a
    /// position in the other file's frames.
    pub fn follows(&self) -> bool {
        !self.passes.rolling() || self.viewed.is_none() || self.focus == self.viewed
    }

    /// The file a pass is playing, if one is.
    pub fn playing(&self) -> Option<u64> {
        self.focus.filter(|_| self.passes.rolling())
    }

    /// **The position cursor moved to `frame`** in a file that is not the
    /// one playing: a stopped transport is located there, so the play cursor
    /// stands on it, and a rolling one is left alone, as it plays another
    /// file. A cursor placed in the file that plays moves the music
    /// ([`Self::locate`]), which the caller decides.
    pub fn cue(&mut self, frame: u64) -> Vec<Step> {
        let at = self.focused_frames();
        let ops = self.passes.cue(self.transport.get(), frame, &at);
        self.apply_plain(ops)
    }

    /// **The position cursor was placed at `frame` of the file in focus**:
    /// rolling, the music goes on from it, its pass ending as `pass` says;
    /// stopped, the transport stands on it ([`Passes::place`]).
    pub fn place(&mut self, frame: u64, pass: Pass) -> Vec<Step> {
        let at = self.focused_frames();
        let ops = self.passes.place(self.transport.get(), frame, pass, &at);
        self.apply_plain(ops)
    }

    /// **The take under a pause changed**: it stands on `frame`, still a
    /// pause, and the pass a resume goes on with ends as `pass` says
    /// ([`Passes::keep`]).
    pub fn keep(&mut self, frame: u64, pass: Pass) -> Vec<Step> {
        let at = self.focused_frames();
        let ops = self.passes.keep(self.transport.get(), frame, pass, &at);
        self.apply_plain(ops)
    }

    /// The frame of the file in focus the transport's sample `at` plays.
    pub fn frame_at(&self, at: u64) -> u64 {
        let file = self.focus.and_then(|f| self.files.get(&f));
        file.map_or(at, |file| (at as f64 / self.ratio(file)).round() as u64)
    }

    /// Puts the transport at frame `frame` of the file in focus.
    pub fn locate(&mut self, frame: u64) -> Vec<Step> {
        let at = self.focused_frames();
        let ops = pass::locate(self.transport.get(), frame, &at);
        self.apply_plain(ops)
    }

    /// **Loops the transport over frames `[from, to)` of the file in focus**,
    /// or passes straight on with `None` -- what a selection redrawn while the
    /// file plays asks, without moving where it is. The frames are converted
    /// as a locate's are, so a file at another rate than the engine's loops
    /// over the span drawn.
    pub fn set_loop(&mut self, span: Option<(u64, u64)>) -> Vec<Step> {
        let at = self.focused_frames();
        let span = span.map(|(from, to)| (at(from), at(to)));
        self.transport_op(|transport| Op::TransportLoop { transport, span })
    }

    /// **The level its output is heard at**, a linear gain over every file it
    /// plays: glided to, so a hand on a fader is heard with no steps, and
    /// kept when the output is made again. The meter reads before it.
    pub fn set_level(&mut self, level: f64) -> Vec<Step> {
        if self.level == level || !level.is_finite() {
            return Vec::new();
        }
        self.level = level;
        if self.width == 0 {
            return Vec::new();
        }
        self.apply_plain(vec![Op::Set {
            handle: OUTPUT.into(),
            ports: ports(&[(ae::LEVEL, Port::from(level))]),
        }])
    }

    /// How fast its takes are read, times as fast as they were recorded.
    pub fn speed(&self) -> f64 {
        self.speed
    }

    /// **Its takes are read `speed` times as fast from here on**: every take
    /// lasts that much less on the transport, and it goes on from the frame
    /// it is at, or stands on it, its pass ending where it did. What the readers play is read at that speed by whoever
    /// holds the takes; this is where a frame of one is on the transport.
    pub fn set_speed(&mut self, speed: f64) -> Vec<Step> {
        if self.speed == speed || !speed.is_finite() || speed <= 0.0 {
            return Vec::new();
        }
        self.speed = speed;
        let mut ops = Vec::new();
        for (&file, f) in &self.files {
            let span = self.frames_to_samples(f, f.frames) as f64;
            ops.extend((0..f.channels).map(|channel| Op::Set {
                handle: reader_handle(file, channel),
                ports: ports(&[(ae::SPAN, Port::from(span))]),
            }));
        }
        let at = self.focused_frames();
        ops.extend(self.passes.recount(self.transport.get(), speed, &at));
        self.apply_plain(ops)
    }

    /// Frees everything the editor made, and the transport's marks with it,
    /// and releases the transport it allocated.
    pub fn close(&mut self, ids: &mut IdSpaces) -> Result<Vec<Step>, IdError> {
        let mut steps = self.clear(ids)?;
        // whoever takes the transport next counts at its own speed
        steps.extend(self.set_speed(1.0));
        self.give_back(ids)?;
        Ok(steps)
    }

    /// **Whether something else freed a node it made** -- a client's panic,
    /// a script's free ([`Medium::lost`]).
    pub fn lost(&self) -> bool {
        self.applier.lost()
    }

    /// **What it made was freed by something else**: forgets what is gone,
    /// frees what is left ([`Self::clear`]) and keeps its transport, so the
    /// next sync or play makes it all again.
    pub fn recover(&mut self, ids: &mut IdSpaces) -> Result<Vec<Step>, IdError> {
        self.applier.forget_lost();
        self.clear(ids)
    }

    /// **The pass under way, or the one a pause left**, its transport at
    /// sample `here`: the file, the frame of it and how it ends, which
    /// [`Self::go_on`] takes up on another engine.
    pub fn left(&self, here: u64) -> Option<LeftPass> {
        Some((
            self.focus?,
            self.frame_at(here),
            self.passes.left()?.clone(),
        ))
    }

    /// **What was left is paused where it was**, once its file is open again
    /// ([`Self::sync_streams`]): a resume goes on with it.
    pub fn go_on(&mut self, (file, frame, pass): LeftPass) -> Vec<Step> {
        if !self.files.contains_key(&file) {
            return Vec::new();
        }
        let mut steps = self.focus_on(file);
        let at = self.focused_frames();
        let ops = self.passes.leave(self.transport.get(), frame, pass, &at);
        steps.extend(self.apply_plain(ops));
        steps
    }

    /// Frees everything the editor made, and the transport's marks with it;
    /// the transport stays.
    pub fn clear(&mut self, ids: &mut IdSpaces) -> Result<Vec<Step>, IdError> {
        if self.width == 0 {
            return Ok(Vec::new());
        }
        let mut steps = Vec::new();
        if let Some(file) = self.heard {
            steps.extend(self.clear_chain(file, ids)?);
        }
        if self.passes.rolling() {
            steps.extend(self.pause());
        }
        steps.extend(self.transport_op(|transport| Op::TransportLoop {
            transport,
            span: None,
        }));
        steps.extend(self.transport_op(|transport| Op::TransportEnd {
            transport,
            mark: None,
        }));
        let mut forget = vec![GOVERNED.to_string(), OUTPUT.to_string()];
        for (&file, f) in &self.files {
            forget.push(play_handle(file));
            forget.extend((0..f.channels).map(|c| reader_handle(file, c)));
        }
        steps.extend(self.applier.apply(
            vec![
                Op::Free {
                    handle: EDITOR.into(),
                    forget,
                },
                Op::FreeBus { handle: BUS.into() },
                Op::FreeBus {
                    handle: METER.into(),
                },
            ],
            ids,
        )?);
        self.files.clear();
        self.focus = None;
        self.with.clear();
        self.width = 0;
        self.passes = Passes::default();
        Ok(steps)
    }

    /// Says whether the transport is rolling, when the caller learned it from
    /// the engine rather than from this -- a pass that ended on its mark.
    pub fn set_rolling(&mut self, rolling: bool) {
        self.passes.set_rolling(rolling);
    }

    /// Whether the transport was last told to roll.
    pub fn rolling(&self) -> bool {
        self.passes.rolling()
    }

    /// Whether the transport stands where a pause left the file in focus, so
    /// a play resumes it ([`Passes::paused`]).
    pub fn paused(&self) -> bool {
        self.passes.paused()
    }

    /// The files it holds, in order.
    pub fn files(&self) -> Vec<u64> {
        self.files.keys().copied().collect()
    }

    /// The file that plays.
    pub fn focus(&self) -> Option<u64> {
        self.focus
    }

    /// **Where the level is read from**: the first of the control buses the
    /// meter writes, only while the viewed file plays. The viewed file always
    /// sets the channel count; another file's playback shows zero levels.
    /// Allocated bus capacity does not set visible width.
    pub fn meters(&self) -> Option<(i32, usize)> {
        let (bus, _) = self.applier.bus(METER)?;
        let file = self.viewed.or(self.focus)?;
        let channels = self.files.get(&file)?.channels;
        Some((
            if self.passes.rolling() && self.focus == Some(file) {
                bus
            } else {
                -(channels as i32)
            },
            channels,
        ))
    }

    /// How many nodes it holds.
    pub fn node_count(&self) -> usize {
        self.applier.node_count()
    }

    /// How many samples of the transport a frame of `file` lasts.
    fn ratio(&self, file: &File) -> f64 {
        self.rate / file.rate / self.speed
    }

    /// Frame `frame` of `file` as a sample of the transport.
    fn frames_to_samples(&self, file: &File, frame: u64) -> i64 {
        (frame as f64 * self.ratio(file)).round() as i64
    }

    /// **A frame of `file` as the transport's sample**, the crossing the
    /// pass rules are handed.
    fn frames_of(&self, file: &File) -> impl Fn(u64) -> i64 + use<M> {
        let ratio = self.ratio(file);
        move |frame| (frame as f64 * ratio).round() as i64
    }

    /// [`Self::frames_of`] the file in focus, or frames as samples with none.
    fn focused_frames(&self) -> impl Fn(u64) -> i64 + use<M> {
        let ratio = self
            .focus
            .and_then(|f| self.files.get(&f))
            .map(|f| self.ratio(f));
        move |frame| match ratio {
            Some(ratio) => (frame as f64 * ratio).round() as i64,
            None => frame as i64,
        }
    }

    /// The defs a file of `channels` needs on a device of `outputs` that were
    /// not sent yet, and the barrier after them: the SynthDefs, then the graphs
    /// that name them.
    fn defs(&mut self, channels: usize, outputs: usize) -> Vec<Step> {
        let Ok(defs) = ae::defs_for(channels, outputs) else {
            return Vec::new();
        };
        let mut ops = Vec::new();
        let synth = defs.synth.into_iter().map(|d| ("synth", d));
        let graph = defs.graph.into_iter().map(|d| ("graph", d));
        for (family, spec) in synth.chain(graph) {
            let name = spec["name"].as_str().unwrap_or_default().to_string();
            if self.sent.insert(name) {
                ops.push(Op::Def {
                    family: family.into(),
                    spec,
                });
            }
        }
        if !ops.is_empty() {
            ops.push(Op::Barrier);
        }
        self.apply_plain(ops)
    }

    /// Ops that allocate nothing -- a def, a barrier, a `/node_run` -- as
    /// steps.
    fn apply_plain(&mut self, ops: Vec<Op>) -> Vec<Step> {
        self.applier.apply_plain(ops)
    }

    /// **The editor's structure, at least `width` wide**: the group that
    /// follows the transport, the governed group inside it, the transport's
    /// ramp, the editor's bus and the meter's, and the output after the
    /// governed group. A file wider than the bus rebuilds the output over a
    /// wider one and points every file at it.
    fn structure(&mut self, width: usize, ids: &mut IdSpaces) -> Result<Vec<Step>, IdError> {
        if width <= self.width {
            return Ok(Vec::new());
        }
        let mut steps = Vec::new();
        if self.width == 0 {
            let transport = self.alloc_transport(ids)?;
            steps.extend(self.applier.apply(
                pass::following_and_governed(EDITOR, GOVERNED, transport),
                ids,
            )?);
            let samples = (FADE_SECS * self.rate).round() as i64;
            steps.extend(self.transport_op(|transport| Op::TransportFade { transport, samples }));
            if self.speed != 1.0 {
                let speed = self.speed;
                steps.extend(self.transport_op(|transport| Op::TransportRecount {
                    transport,
                    speed,
                    span: None,
                    mark: None,
                }));
            }
        } else {
            steps.extend(self.applier.apply(
                vec![
                    Op::Free {
                        handle: OUTPUT.into(),
                        forget: Vec::new(),
                    },
                    Op::FreeBus { handle: BUS.into() },
                    Op::FreeBus {
                        handle: METER.into(),
                    },
                ],
                ids,
            )?);
        }
        self.width = width;
        let mut output = Ports::new();
        if self.level != 1.0 {
            output.insert(ae::LEVEL.into(), Port::from(self.level));
        }
        for channel in 0..width {
            output.insert(ae::bus_port("in", channel), bus(BUS, channel));
            output.insert(ae::meter_port(channel), bus(METER, channel));
        }
        // a bus past the device's outputs is somebody's: the rest is folded
        let outputs = ids.shape().outputs;
        for channel in 0..ae::outs(width, outputs) {
            output.insert(ae::bus_port("out", channel), Port::from(channel as f64));
        }
        let mut ops = vec![
            Op::AudioBus {
                handle: BUS.into(),
                channels: width,
            },
            Op::Bus {
                handle: METER.into(),
                channels: width,
            },
            Op::Graph {
                handle: OUTPUT.into(),
                parent: EDITOR.into(),
                graph: ae::output_name(width, outputs),
                ports: output,
                name: None,
            },
        ];
        for (&file, f) in &self.files {
            ops.push(Op::Set {
                handle: play_handle(file),
                ports: f.out_ports(),
            });
        }
        steps.extend(self.applier.apply(ops, ids)?);
        Ok(steps)
    }

    /// The ops that make file `file`: its play graph in the governed group,
    /// one reader per channel, and paused unless it is the focus.
    fn make_file(&self, file: u64, f: &File) -> Vec<Op> {
        let handle = play_handle(file);
        let mut ops = vec![Op::Graph {
            handle: handle.clone(),
            parent: GOVERNED.into(),
            graph: ae::play_name(f.channels),
            ports: f.out_ports(),
            name: None,
        }];
        let span = self.frames_to_samples(f, f.frames) as f64;
        for channel in 0..f.channels {
            ops.push(Op::Slot {
                handle: reader_handle(file, channel),
                target: handle.clone(),
                slot: ae::SOURCE_SLOT.into(),
                ports: ports(&[
                    (ae::BUF, Port::from(f64::from(f.buffer(channel)))),
                    (ae::CHAN, Port::from(channel as f64)),
                    (ae::SPAN, Port::from(span)),
                    (ae::SHIFT, f.shift_of(channel)),
                ]),
            });
        }
        if self.focus != Some(file) && !self.with.contains(&file) {
            ops.push(Op::Run { handle, run: false });
        }
        ops
    }

    /// The op that frees file `file`'s play graph, and its readers with it.
    fn free_file(&self, file: u64, channels: usize) -> Op {
        Op::Free {
            handle: play_handle(file),
            forget: (0..channels).map(|c| reader_handle(file, c)).collect(),
        }
    }

    /// The steps that bring `file` into focus: the one in focus pauses and
    /// this one runs.
    fn focus_on(&mut self, file: u64) -> Vec<Step> {
        self.sound(file, &[])
    }

    /// **Brings `file` into focus with `with` sounding beside it**: what runs
    /// now and did not is run, what ran and does not is paused, and a file
    /// that goes on running is left alone.
    fn sound(&mut self, file: u64, with: &[u64]) -> Vec<Step> {
        if !self.files.contains_key(&file) {
            return Vec::new();
        }
        let with: BTreeSet<u64> = with
            .iter()
            .copied()
            .filter(|f| *f != file && self.files.contains_key(f))
            .collect();
        if self.focus == Some(file) && self.with == with {
            return Vec::new();
        }
        if self.focus != Some(file) {
            // a pause was of the file that leaves focus
            self.passes.end_pause();
        }
        let was: BTreeSet<u64> = self.focus.iter().chain(&self.with).copied().collect();
        let now: BTreeSet<u64> = with.iter().copied().chain([file]).collect();
        let mut ops = Vec::new();
        for &gone in was.difference(&now) {
            ops.push(Op::Run {
                handle: play_handle(gone),
                run: false,
            });
        }
        for &came in now.difference(&was) {
            ops.push(Op::Run {
                handle: play_handle(came),
                run: true,
            });
        }
        self.focus = Some(file);
        self.with = with;
        self.apply_plain(ops)
    }

    /// A transport command on this playback's transport, awaited; nothing
    /// before it has one, since nothing of it is on the server yet.
    fn transport_op(&mut self, op: impl FnOnce(i32) -> Op) -> Vec<Step> {
        match self.transport.get() {
            Some(transport) => self.apply_plain(vec![op(transport)]),
            None => Vec::new(),
        }
    }
}

fn bus(handle: &str, offset: usize) -> Port {
    Port::Bus {
        bus: handle.into(),
        offset,
    }
}

fn ports(pairs: &[(&str, Port)]) -> Ports {
    pairs
        .iter()
        .map(|(name, port)| (name.to_string(), port.clone()))
        .collect()
}

/// The ports that point a play graph at the editor's bus: its channel `i` at
/// the bus's channel `order[i]`.
fn out_ports(order: &[usize]) -> Ports {
    let ports = order.iter().enumerate();
    ports
        .map(|(i, &channel)| (ae::bus_port("out", i), bus(BUS, channel)))
        .collect()
}

/// The channels of a take of `channels`, `first` before the others.
fn ordered(channels: usize, first: &[u32]) -> Vec<usize> {
    let first: Vec<usize> = first
        .iter()
        .map(|c| *c as usize)
        .filter(|c| *c < channels)
        .collect();
    let others = (0..channels).filter(|c| !first.contains(c));
    first.iter().copied().chain(others).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use clausters_core::wire::ids::{IdShare, ServerShape};
    use clausters_core::wire::osc::OscType;
    use serde_json::json;

    fn spaces() -> IdSpaces {
        IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE)
    }

    fn addrs(steps: &[Step]) -> Vec<String> {
        steps
            .iter()
            .filter_map(|step| match step {
                Step::Send(m) => Some(m.addr.clone()),
                _ => None,
            })
            .collect()
    }

    fn sent<'a>(steps: &'a [Step], addr: &str) -> Vec<&'a clausters_core::wire::osc::OscMessage> {
        steps
            .iter()
            .filter_map(|step| match step {
                Step::Send(m) if m.addr == addr => Some(m),
                _ => None,
            })
            .collect()
    }

    /// **The first file builds the structure**: the defs, the group that
    /// follows the transport, the governed group inside it, the ramp, the
    /// output, the play graph and one reader per channel.
    #[test]
    fn the_first_file_builds_the_editors_structure() {
        let mut playback = AudioEditorPlayback::new(Endpoint::default());
        let mut ids = spaces();
        let steps = playback
            .sync(7, 12, 2, 48_000, 48_000.0, 48_000.0, &mut ids)
            .unwrap();
        let order: Vec<String> = addrs(&steps)
            .into_iter()
            .filter(|a| a != "/def_send")
            .collect();
        assert_eq!(
            order,
            [
                "/group_new",
                "/transport_follow",
                "/group_sortMode",
                "/group_new",
                "/transport_group",
                "/transport_fade",
                "/graph_new",
                "/group_name",
                "/graph_new",
                "/group_name",
                "/graph_addSlot",
                "/graph_addSlot",
            ]
        );
        let fade = sent(&steps, "/transport_fade")[0];
        assert_eq!(fade.args, vec![OscType::Int(1), OscType::Long(240)]);
        let (bus, channels) = playback.meters().expect("a meter");
        assert_eq!(channels, 2);
        assert_eq!(bus, -2, "a stopped meter reads silence");
        assert_eq!(playback.focus(), Some(7));
        let slot = sent(&steps, "/graph_addSlot")[1];
        assert!(
            slot.args.contains(&OscType::String("span".into()))
                && slot.args.contains(&OscType::Float(48_000.0)),
            "the reader's window is the take: {:?}",
            slot.args
        );
    }

    /// **A pause and a stop zero what an effect says it takes away**, which
    /// freezes with it.
    #[test]
    fn a_pause_and_a_stop_zero_the_reduction_an_effect_says() {
        let mut playback = AudioEditorPlayback::new(Endpoint::default());
        let mut ids = spaces();
        playback
            .sync(7, 12, 2, 48_000, 48_000.0, 48_000.0, &mut ids)
            .unwrap();
        let chain = [PlannedEffect {
            name: String::new(),
            id: 1,
            def: "comp".into(),
            ports: Vec::new(),
            defaults: Default::default(),
            bypass: false,
            channels: 2,
            shows_given: false,
            widened: 0,
            key: None,
            sidechain: None,
            reduction: 2,
        }];
        playback.set_chain(7, &chain, &[], None, &mut ids).unwrap();
        let bus = playback.effect_readings()[0]
            .reduction
            .expect("a reduction")
            .0;
        for steps in [playback.pause(), playback.stop(0)] {
            let zeroed = sent(&steps, "/bus_fill")
                .iter()
                .any(|m| m.args[0] == OscType::Int(bus));
            assert!(zeroed, "{:?}", addrs(&steps));
        }
    }

    /// **An edit reaches the readers already there**: a new join is a new
    /// buffer and a new length, set, and nothing is rebuilt.
    #[test]
    fn an_edit_sets_the_readers_and_rebuilds_nothing() {
        let mut playback = AudioEditorPlayback::on(Endpoint::default(), 1);
        let mut ids = spaces();
        playback
            .sync(7, 12, 1, 100, 48_000.0, 48_000.0, &mut ids)
            .unwrap();
        let nodes = playback.node_count();
        let steps = playback
            .sync(7, 13, 1, 80, 48_000.0, 48_000.0, &mut ids)
            .unwrap();
        assert_eq!(addrs(&steps), ["/node_set"]);
        assert_eq!(playback.node_count(), nodes);
        let same = playback
            .sync(7, 13, 1, 80, 48_000.0, 48_000.0, &mut ids)
            .unwrap();
        assert!(same.is_empty(), "nothing moved, nothing sent");
    }

    /// **Files played together run together**, and a play of one of them
    /// alone pauses the rest again.
    #[test]
    fn files_played_together_run_together() {
        let mut playback = AudioEditorPlayback::on(Endpoint::default(), 1);
        let mut ids = spaces();
        for (file, buffer) in [(1, 10), (2, 11), (3, 12)] {
            playback
                .sync(file, buffer, 1, 100, 48_000.0, 48_000.0, &mut ids)
                .unwrap();
        }
        let runs = |steps: &[Step]| -> Vec<OscType> {
            sent(steps, "/node_run")
                .iter()
                .map(|m| m.args[1].clone())
                .collect()
        };
        let together = playback.play_with(1, &[2, 3], 0, Pass::Loop { from: 0, to: 50 });
        assert_eq!(
            runs(&together),
            [OscType::Int(1), OscType::Int(1)],
            "the two beside the focus run; the focus already did"
        );
        assert_eq!(playback.focus(), Some(1));
        let again = playback.play_with(1, &[2, 3], 0, Pass::Loop { from: 0, to: 50 });
        assert!(runs(&again).is_empty(), "nothing to switch the second time");
        let alone = playback.play(2, 0, Pass::Loop { from: 0, to: 50 });
        assert_eq!(
            runs(&alone),
            [OscType::Int(0), OscType::Int(0)],
            "the others pause; the one played already runs"
        );
        assert_eq!(playback.focus(), Some(2));
    }

    /// **A second file is made paused, and playing it switches the focus**:
    /// the one in focus pauses and this one runs.
    #[test]
    fn one_file_plays_and_the_rest_are_paused() {
        let mut playback = AudioEditorPlayback::on(Endpoint::default(), 1);
        let mut ids = spaces();
        playback
            .sync(1, 10, 1, 100, 48_000.0, 48_000.0, &mut ids)
            .unwrap();
        let second = playback
            .sync(2, 11, 2, 100, 48_000.0, 48_000.0, &mut ids)
            .unwrap();
        let paused = sent(&second, "/node_run");
        assert_eq!(paused.len(), 1);
        assert_eq!(paused[0].args[1], OscType::Int(0));
        let played = playback.play(2, 0, Pass::Loop { from: 0, to: 50 });
        let runs = sent(&played, "/node_run");
        assert_eq!(runs.len(), 2, "one paused, one run");
        assert_eq!(playback.focus(), Some(2));
        assert_eq!(
            addrs(&played)[2..],
            [
                "/node_set",
                "/transport_loop",
                "/transport_end",
                "/transport_locateSample",
                "/transport_play"
            ]
        );
        let set = sent(&played, "/node_set");
        assert_eq!(set[0].args[1], OscType::String("meter/reset".into()));
    }

    /// **At another speed a frame is where it is in the take**: the readers'
    /// span, a loop and a locate are as long as they last at that speed, and
    /// changing it locates nothing.
    #[test]
    fn a_take_at_another_speed_is_located_at_its_own_frames() {
        let mut playback = AudioEditorPlayback::on(Endpoint::default(), 1);
        let mut ids = spaces();
        playback
            .sync(1, 10, 1, 48_000, 48_000.0, 48_000.0, &mut ids)
            .unwrap();
        let pass = Pass::Loop {
            from: 0,
            to: 24_000,
        };
        playback.play(1, 0, pass);
        let steps = playback.set_speed(2.0);
        assert_eq!(addrs(&steps), ["/node_set"], "the span and nothing else");
        assert_eq!(sent(&steps, "/node_set")[0].args[2], OscType::Float(24e3));
        assert_eq!(playback.speed(), 2.0);
        assert!(playback.set_speed(2.0).is_empty(), "nothing changed");
        let steps = playback.set_loop(Some((0, 24_000)));
        assert_eq!(
            sent(&steps, "/transport_loop")[0].args[1..],
            [OscType::Long(0), OscType::Long(12_000)]
        );
        let steps = playback.locate(12_000);
        assert_eq!(
            sent(&steps, "/transport_locateSample")[0].args[1],
            OscType::Long(6_000)
        );
    }

    /// **Positions are the frame at the engine's rate**: a 44.1 kHz take in a
    /// 48 kHz engine ends where it ends.
    #[test]
    fn a_take_at_another_rate_is_located_at_the_engines_sample() {
        let mut playback = AudioEditorPlayback::on(Endpoint::default(), 1);
        let mut ids = spaces();
        playback
            .sync(1, 10, 1, 44_100, 44_100.0, 48_000.0, &mut ids)
            .unwrap();
        let steps = playback.play(
            1,
            0,
            Pass::Until {
                end: Some(44_100),
                back: 22_050,
            },
        );
        let end = sent(&steps, "/transport_end")[0];
        assert_eq!(
            end.args,
            vec![
                OscType::Int(1),
                OscType::Long(48_000),
                OscType::Long(24_000)
            ]
        );
    }

    /// **The loop switch changes the pass in progress**: the loop or the end
    /// mark it asks, from where the transport stands; stopped, nothing.
    #[test]
    fn the_loop_switch_changes_the_pass_in_progress() {
        let mut playback = AudioEditorPlayback::on(Endpoint::default(), 1);
        let mut ids = spaces();
        playback
            .sync(1, 10, 1, 48_000, 48_000.0, 48_000.0, &mut ids)
            .unwrap();
        assert!(
            playback
                .set_pass(Pass::Loop { from: 0, to: 100 })
                .is_empty()
        );
        playback.play(
            1,
            0,
            Pass::Until {
                end: Some(48_000),
                back: 0,
            },
        );
        let on = playback.set_pass(Pass::Loop { from: 100, to: 200 });
        assert_eq!(
            sent(&on, "/transport_loop")[0].args[1..],
            [OscType::Long(100), OscType::Long(200)]
        );
        assert!(sent(&on, "/transport_play").is_empty(), "nothing restarted");
        let off = playback.set_pass(Pass::Until {
            end: Some(200),
            back: 50,
        });
        assert_eq!(
            sent(&off, "/transport_end")[0].args[1..],
            [OscType::Long(200), OscType::Long(50)]
        );
    }

    /// **A selection redrawn while its loop plays moves the loop**, and the
    /// head goes into it when the sweep is let go; a pass that runs to its
    /// end, a stopped one and a file out of focus are left as they are.
    #[test]
    fn a_loop_follows_the_selection_redrawn_while_it_plays() {
        let mut playback = AudioEditorPlayback::on(Endpoint::default(), 1);
        let mut ids = spaces();
        for file in [1, 2] {
            playback
                .sync(file, 10, 1, 44_100, 44_100.0, 48_000.0, &mut ids)
                .unwrap();
        }
        assert!(playback.follow(1, 0, 100, true).is_empty(), "stopped");
        playback.play(1, 0, Pass::Loop { from: 0, to: 100 });
        // The span, in the engine's samples, and nothing located or restarted.
        let moved = playback.follow(1, 22_050, 44_100, false);
        assert_eq!(
            sent(&moved, "/transport_loop")[0].args[1..],
            [OscType::Long(24_000), OscType::Long(48_000)]
        );
        assert!(sent(&moved, "/transport_locateSample").is_empty());
        assert!(sent(&moved, "/transport_play").is_empty());
        // Let go: the head is put on the span's first frame.
        let placed = playback.follow(1, 22_050, 44_100, true);
        assert_eq!(
            sent(&placed, "/transport_locateSample")[0].args[1..],
            [OscType::Long(24_000)]
        );
        assert!(playback.follow(2, 0, 100, true).is_empty(), "not in focus");
        assert!(playback.follow(1, 100, 100, true).is_empty(), "no span");
        // A pass that runs to its end keeps the end it was played with.
        playback.set_pass(Pass::Until {
            end: Some(200),
            back: 0,
        });
        assert!(playback.follow(1, 0, 100, true).is_empty());
        let looped = playback.set_pass(Pass::Loop { from: 0, to: 100 });
        assert!(!sent(&looped, "/transport_loop").is_empty());
        let placed = playback.follow(1, 441, 882, true);
        assert!(!sent(&placed, "/transport_locateSample").is_empty());
    }

    /// **A loop set while playing is converted as a locate is**: a selection
    /// of a 44.1 kHz take in a 48 kHz engine loops over the span drawn, and
    /// `None` clears it.
    #[test]
    fn a_loop_set_while_playing_is_in_the_engines_samples() {
        let mut playback = AudioEditorPlayback::on(Endpoint::default(), 1);
        let mut ids = spaces();
        playback
            .sync(1, 10, 1, 44_100, 44_100.0, 48_000.0, &mut ids)
            .unwrap();
        playback.play(
            1,
            0,
            Pass::Until {
                end: Some(44_100),
                back: 0,
            },
        );
        let steps = playback.set_loop(Some((22_050, 44_100)));
        let set = sent(&steps, "/transport_loop")[0];
        assert_eq!(
            set.args,
            vec![
                OscType::Int(1),
                OscType::Long(24_000),
                OscType::Long(48_000)
            ]
        );
        let steps = playback.set_loop(None);
        assert_eq!(
            sent(&steps, "/transport_loop")[0].args,
            vec![OscType::Int(1)]
        );
    }

    /// **Closing the last file frees everything**, and nothing is held after.
    #[test]
    fn closing_the_last_file_frees_the_structure() {
        let mut playback = AudioEditorPlayback::on(Endpoint::default(), 1);
        let mut ids = spaces();
        playback
            .sync(1, 10, 1, 100, 48_000.0, 48_000.0, &mut ids)
            .unwrap();
        playback
            .sync(2, 11, 1, 100, 48_000.0, 48_000.0, &mut ids)
            .unwrap();
        let one = playback.close_file(1, &mut ids).unwrap();
        assert_eq!(addrs(&one), ["/node_free"]);
        let last = playback.close_file(2, &mut ids).unwrap();
        assert!(addrs(&last).contains(&"/node_free".to_string()));
        assert_eq!(playback.node_count(), 0);
        assert_eq!(playback.meters(), None);
    }

    /// **The transport a window reads outlives its last file**: it goes back
    /// to its start, the next file plays on it, and it is given back once the
    /// editor closes.
    #[test]
    fn the_next_file_plays_on_the_transport_of_the_last_one() {
        let mut playback = AudioEditorPlayback::new(Endpoint::default());
        let mut ids = spaces();
        let open = |playback: &mut AudioEditorPlayback, ids: &mut IdSpaces, file: u64| {
            playback
                .sync(file, 10, 1, 100, 48_000.0, 48_000.0, ids)
                .unwrap()
        };
        open(&mut playback, &mut ids, 1);
        let read = playback.transport();
        assert!(read.is_some());
        playback.play(
            1,
            40,
            Pass::Until {
                end: Some(100),
                back: 40,
            },
        );
        let last = playback.close_file(1, &mut ids).unwrap();
        assert_eq!(playback.transport(), read, "still the window's");
        assert_eq!(addrs(&last).last().unwrap(), "/transport_locateSample");
        assert!(!playback.rolling() && playback.playing().is_none());
        open(&mut playback, &mut ids, 2);
        assert_eq!(playback.transport(), read);
        playback.close(&mut ids).unwrap();
        assert_eq!(playback.transport(), None, "given back");
    }

    /// **A cue moves a stopped transport and leaves a rolling one alone.**
    #[test]
    fn a_cue_locates_only_a_stopped_transport() {
        let mut playback = AudioEditorPlayback::on(Endpoint::default(), 1);
        let mut ids = spaces();
        playback
            .sync(1, 10, 1, 100, 48_000.0, 48_000.0, &mut ids)
            .unwrap();
        assert_eq!(addrs(&playback.cue(40)), ["/transport_locateSample"]);
        playback.resume();
        assert!(
            playback.cue(40).is_empty(),
            "rolling: the mark moves, not the music"
        );
    }

    #[test]
    fn a_pass_goes_on_while_the_window_shows_another_file() {
        let mut playback = AudioEditorPlayback::on(Endpoint::default(), 1);
        let mut ids = spaces();
        playback
            .sync(1, 10, 1, 48000, 48000.0, 48000.0, &mut ids)
            .unwrap();
        playback
            .sync(2, 20, 2, 44100, 44100.0, 48000.0, &mut ids)
            .unwrap();
        playback.view(1, 0);
        playback.play(1, 0, Pass::Loop { from: 0, to: 48000 });
        assert!(playback.view(2, 22050).is_empty(), "the pass goes on");
        assert_eq!(playback.playing(), Some(1));
        assert!(!playback.follows(), "the line is the other file's");

        // Stopped from the window showing the other file: that one comes into
        // focus at its cursor, in its own frames.
        let stopped = crate::apply::steps_json(&playback.stop_viewing(2, 22050));
        let messages: Vec<_> = stopped
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|s| s.get("send"))
            .collect();
        assert_eq!(messages[0]["addr"], "/transport_stop");
        let runs: Vec<_> = messages
            .iter()
            .filter(|m| m["addr"] == "/node_run")
            .collect();
        assert_eq!(runs.len(), 2);
        assert_eq!(messages.last().unwrap()["addr"], "/transport_locateSample");
        assert_eq!(messages.last().unwrap()["args"][1], json!({"h": 24000}));
        assert_eq!(playback.playing(), None);
        assert!(playback.follows());
        assert_eq!(playback.focus(), Some(2));

        // Stopped, showing a file focuses it at its cursor.
        let viewed = playback.view(1, 100);
        assert_eq!(playback.focus(), Some(1));
        assert!(!viewed.is_empty());
    }
    #[test]
    fn meters_follow_the_viewed_file_and_only_read_its_playback() {
        let mut playback = AudioEditorPlayback::new(Endpoint::default());
        let mut ids = spaces();
        for (file, channels) in [(1, 1), (2, 2), (3, 6)] {
            playback
                .sync(
                    file,
                    file as i32 + 10,
                    channels,
                    48000,
                    48000.0,
                    48000.0,
                    &mut ids,
                )
                .unwrap();
        }
        for (file, channels) in [(3, 6), (2, 2), (1, 1), (2, 2), (3, 6)] {
            playback.view(file, 0);
            assert_eq!(playback.meters(), Some((-(channels as i32), channels)));
            playback.play(
                file,
                0,
                Pass::Until {
                    end: Some(48000),
                    back: 0,
                },
            );
            let (bus, count) = playback.meters().unwrap();
            assert!(bus >= 0);
            assert_eq!(count, channels);
            let other = if file == 1 { 3 } else { 1 };
            assert!(
                playback.view(other, 17).is_empty(),
                "viewing another file preserves the pass"
            );
            assert_eq!(playback.playing(), Some(file));
            assert!(!playback.follows());
            let count = if other == 1 { 1 } else { 6 };
            assert_eq!(playback.meters(), Some((-(count as i32), count)));
            assert!(playback.view(file, 0).is_empty());
            assert_eq!(playback.meters(), Some((bus, channels)));
            playback.view(other, 17);
            playback.stop_viewing(other, 17);
            assert_eq!(playback.meters(), Some((-(count as i32), count)));
        }
    }
}
