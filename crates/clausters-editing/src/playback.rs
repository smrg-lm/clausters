//! **How a multitrack is played**: its instance, its applier and its transport, as
//! the steps that carry every verb out.
//!
//! [`crate::instance`] answers what has to change on a server for it to hold
//! what a multitrack says, and [`crate::apply`] what messages that is. What was left
//! over was *playing* it -- which sample a second of the multitrack is when the
//! transport is located, what play, pause, stop and cue send, and that a paused
//! meter is zeroed -- and it was written once in
//! each client's `Playback` and once more in the GUI host. A standalone host
//! and a script's editor are the same multitrack, so they are the same program:
//! this object, which every one of them holds.
//!
//! **It sends nothing.** Every verb answers [`Step`]s -- a message, a `/done` the
//! rest waits for, a barrier -- and the caller sends them and waits where they
//! say. That half is the only one a language, or a host's reply loop, owns.
//!
//! **The position is the engine's.** Every reader follows the transport, so a
//! locate is one `/transport_locateSample` and nothing is re-cued; what this
//! keeps is whether it last told the transport to roll, which is what a cue
//! asks, and a caller that learns otherwise (another client rolled it) says so
//! with [`MultitrackPlayback::set_rolling`].

use std::collections::{BTreeSet, HashMap};

use clausters_core::events::event::render::{self, Type};
use clausters_core::timing::tempoclock::{samples_to_secs, secs_to_samples};
use clausters_core::wire::ids::{IdError, IdSpaces};
use clausters_core::wire::osc::OscType;
use clausters_document::multitrack::Multitrack;
use clausters_document::multitrack::effects::ChainOwner;
use clausters_document::multitrack::nodes::{self, SourceInfo};
use clausters_document::multitrack::sections;
use clausters_document::multitrack::tables::Tables;
use clausters_document::{NodeId, SourceId};
use serde_json::{Value, json};

use crate::apply::{Applier, Endpoint, Medium, Step, steps_json};
use std::collections::BTreeMap;

use crate::instance::{Instance, Op, Place};
use crate::metronome::{Counts, Metronome};
use crate::note_curves::{self, NoteCurves};
use crate::notes_playback::Placement;
use crate::outputs::{self, Outputs};
use crate::pass::{self, Held, Left, Pass, Passes, samples};
use crate::recorder::{Input, Recorder, TakeOut};

/// **Where a pass ends**: the document's own type, since a file keeps it
/// ([`clausters_document::End`]). Both playbacks that end on the transport
/// take one -- the multitrack's and the notes editor's.
pub use clausters_document::End;

/// **What a pass is read off**, in samples of the multitrack.
pub use crate::pass::View;

/// What a multitrack was last synced from: what a plan is made of, kept so
/// the boxes that play notes can be planned when the notes say which they
/// are -- after the sync, and with no multitrack in hand.
#[derive(Debug, Clone)]
struct Synced {
    multitrack: Multitrack,
    sources: HashMap<SourceId, SourceInfo>,
    /// The tracks' takes, when the application reads them ([`MultitrackPlayback::sync_fed`]).
    feeds: Option<HashMap<NodeId, nodes::PlannedFeed>>,
    gain: f32,
}

impl Synced {
    /// The plan it makes at `rate`, with the boxes `voiced` names, its
    /// effects fitted to their buses as `defs` describes each def.
    fn plan(
        &self,
        rate: f64,
        voiced: &BTreeSet<NodeId>,
        defs: &HashMap<String, nodes::EffectDef>,
        tables: &mut Tables,
    ) -> (nodes::Plan, Vec<nodes::LeftOut>) {
        let mut plan = match &self.feeds {
            Some(feeds) => nodes::plan_fed(&self.multitrack, rate, voiced, feeds, tables),
            None => nodes::plan_voiced(&self.multitrack, rate, &self.sources, voiced, tables),
        };
        let left = plan.fit_effects(defs);
        (plan, left)
    }
}

/// The track whose instrument's node plays `event`, when that is what does
/// ([`crate::multitrack::TRACK`]).
fn track_of(event: &crate::notes_playback::Placed) -> Option<u64> {
    event.keys.get("instrument")?[crate::multitrack::TRACK].as_u64()
}

/// The box an event is of, when it is a note that sounds into one: a box of a
/// multitrack is its events' scope, by its region.
fn box_of(event: &crate::notes_playback::Placed) -> Option<u64> {
    let elsewhere = track_of(event).is_some() || outputs::output_of(event).is_some();
    (Type::of(&event.keys) == Type::Note && !elsewhere)
        .then(|| event.scope.parse().ok())
        .flatten()
}

/// **What a sounding effect says of its gain**
/// ([`MultitrackPlayback::effect_readings`], and the audio editor's playback's
/// for the process it hears).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EffectReading {
    /// Its id in its chain.
    pub id: u64,
    /// The first audio bus of what it is given, and how many channels, for
    /// one a view draws it of.
    pub given: Option<(i32, usize)>,
    /// The first control bus of its gain reduction, in decibels, and how
    /// many channels, for a def that says it.
    pub reduction: Option<(i32, usize)>,
}

impl EffectReading {
    /// What [`Instance::chain_readings`] names, resolved by `bus`; `None` for
    /// one with nothing to read, or until it is made.
    pub(crate) fn resolved(
        (id, given, reduction): crate::instance::Reads,
        bus: impl Fn(&crate::instance::Handle) -> Option<(i32, usize)>,
    ) -> Option<Self> {
        let given = given.and_then(|given| bus(&given));
        let reduction = reduction.and_then(|(at, channels)| Some((bus(&at)?.0, channels)));
        (given.is_some() || reduction.is_some()).then_some(Self {
            id,
            given,
            reduction,
        })
    }
}

/// **One multitrack, as it is playing**, its ops carried out in a
/// [`Medium`]: an endpoint's [`Applier`], whose steps a client walks, or an
/// engine the application holds, which answers none.
#[derive(Debug, Clone)]
pub struct MultitrackPlayback<M: Medium = Applier> {
    instance: Instance,
    applier: M,
    /// The space that ran out ([`Self::short`]), and whether something of it
    /// was given back since.
    short: Option<IdError>,
    room: bool,
    /// Whether its transport is kept open ([`Self::hear`]).
    open: bool,
    /// **The transport it plays on**: taken from the id spaces when the
    /// multitrack is first made and given back when it closes, as every
    /// editor's playback holds its own ([`Held`]).
    transport: Held,
    /// The rate the multitrack was last planned at.
    rate: f64,
    /// **Whether the transport rolls and its pass loops**: the rules every
    /// editor plays by ([`crate::pass`]), in samples at [`Self::rate`].
    passes: Passes,
    /// **What the pass in progress was read off**, the selection and the
    /// position cursor in samples: a pass over no selection ends where the
    /// multitrack does, so it is read again when that moves.
    view: Option<View>,
    /// The position cursor as last placed, in samples ([`Self::stands`]).
    cursor: u64,
    /// The pass in progress as last asked of the transport, so it is asked
    /// again only when it moves.
    pass: Option<Pass>,
    /// Whether a pass over no selection plays the chain of sections.
    chained: bool,
    /// Where a pass ends ([`Self::set_end`]).
    end: End,
    /// Where the contents end, in seconds of the multitrack: the last region's
    /// end on any track and any take lane, as of the last [`Self::sync`].
    content_end: f64,
    /// Whether a [`Self::sync`] has said where the contents end.
    measured: bool,
    /// The transport's ramp last sent, in samples.
    fade_sent: Option<i64>,
    /// **The event lane the boxes over sequences play from**, once made: its
    /// id, which is the tracks' group's, and the group its notes are made in
    /// -- the voices' group before the tracks', which follows the
    /// transport and which a stop does not freeze.
    lane: Option<(i32, i32)>,
    /// What that lane was given last.
    held: crate::notes_playback::LaneHeld,
    /// **The boxes that play notes**, by region, as the last [`Self::notes`]
    /// said: each is a clip of its track, over a bus its voices write.
    voiced: BTreeSet<NodeId>,
    /// What the last [`Self::sync`] was of.
    synced: Option<Synced>,
    /// The graphs, readers and tables the notes' curves play through.
    curves: NoteCurves,
    /// The nodes of the MIDI outputs the notes go out of.
    midi_outputs: Outputs,
    /// Whether a pass started since the notes were last planned: a note's
    /// old tables are given back then (`NoteCurves::ops`).
    passed: bool,
    /// **What each def an effect names is**, as the def store says
    /// ([`Self::set_effect_defs`]).
    effect_defs: HashMap<String, nodes::EffectDef>,
    /// **The effects the last plan left out**, by holder and id: a def the
    /// store does not hold, or one as wide as nothing its bus is.
    unplayed: Vec<nodes::LeftOut>,
    /// **The tables of its curves**, kept from a plan to the next, which makes
    /// the ones that moved ([`Tables`]).
    tables: Tables,
    /// Its metronome, and the bars before a recording.
    metronome: Metronome,
    /// How many outputs its device has.
    outputs: usize,
    /// What writes the inputs of its tracks and lets them be heard.
    recorder: Recorder,
    /// Whether an effect taken out fades out ([`Self::fade_effects`]).
    fades: bool,
}

impl MultitrackPlayback {
    /// A playback that has made nothing yet, carrying out its steps for
    /// `endpoint`.
    pub fn new(endpoint: Endpoint) -> MultitrackPlayback {
        MultitrackPlayback::in_medium(Applier::new(endpoint))
    }
}

impl<M: Medium> MultitrackPlayback<M> {
    /// A playback that has made nothing yet, carrying out its ops in
    /// `medium`.
    pub fn in_medium(medium: M) -> MultitrackPlayback<M> {
        MultitrackPlayback {
            instance: Instance::new(),
            applier: medium,
            transport: Held::taken(),
            rate: 48_000.0,
            passes: Passes::default(),
            view: None,
            cursor: 0,
            pass: None,
            end: End::Open,
            chained: false,
            measured: false,
            content_end: 0.0,
            fade_sent: None,
            lane: None,
            held: Default::default(),
            voiced: BTreeSet::new(),
            synced: None,
            curves: NoteCurves::new("mt/notes"),
            midi_outputs: Outputs::default(),
            passed: false,
            effect_defs: HashMap::new(),
            unplayed: Vec::new(),
            short: None,
            room: false,
            open: false,
            tables: Tables::default(),
            metronome: Metronome::default(),
            outputs: 2,
            recorder: Recorder::default(),
            fades: false,
        }
    }

    /// **How many outputs it plays through**: a device's width, which a
    /// master wider than it is folded down to ([`Instance::set_outputs`]);
    /// `None`, every channel of the master.
    pub fn set_outputs(&mut self, outputs: Option<usize>) {
        self.instance.set_outputs(outputs);
        self.outputs = outputs.unwrap_or(2);
        self.metronome.set_outputs(self.outputs);
    }

    /// **An effect taken out while it plays fades out**, as one put in fades
    /// in, for a holder that calls [`Self::let_go`] once it has: until then the
    /// effect is there, and no part of its chain.
    pub fn fade_effects(&mut self) {
        self.fades = true;
    }

    /// Whether an effect taken out fades out still.
    pub fn leaves(&self) -> bool {
        self.instance.leaves()
    }

    /// The effects that faded out, freed.
    pub fn let_go(&mut self, ids: &mut IdSpaces) -> Vec<Step> {
        let ops = self.instance.let_go();
        self.carry(ops, ids)
    }

    /// **What rings out of a track made again at another width**: each by its
    /// number, the first bus its level is written to and how many channels.
    pub fn tails(&self) -> Vec<(u64, i32, usize)> {
        let tails = self.instance.tails().into_iter();
        tails
            .filter_map(|(id, bus, channels)| Some((id, self.applier.bus(&bus)?.0, channels)))
            .collect()
    }

    /// Tail `id` fades out, to be silent and then freed.
    pub fn fade_tail(&mut self, id: u64, ids: &mut IdSpaces) -> Vec<Step> {
        let ops = self.instance.fade_tail(id);
        self.carry(ops, ids)
    }

    /// Tail `id` is silent, and freed.
    pub fn end_tail(&mut self, id: u64, ids: &mut IdSpaces) -> Vec<Step> {
        let ops = self.instance.end_tail(id);
        self.carry(ops, ids)
    }

    /// Whether region `region` is heard through effects of its own, one that
    /// fades out included.
    pub fn through_effects(&self, region: NodeId) -> bool {
        self.instance
            .holds_effects(&crate::instance::clip_handle(region.0))
    }

    /// The pass last played, in its samples.
    pub fn pass(&self) -> Option<Pass> {
        self.pass.clone()
    }

    /// Its metronome: its switch, and the bars before a recording.
    pub fn metronome(&self) -> &Metronome {
        &self.metronome
    }

    /// The bars before a recording, to set.
    pub fn metronome_mut(&mut self) -> &mut Metronome {
        &mut self.metronome
    }

    /// **The metronome's switch turned**: the beats sound from here on, or no
    /// more.
    pub fn turn_metronome(&mut self, ids: &mut IdSpaces) -> Result<Vec<Step>, IdError> {
        self.metronome.turn();
        self.clicks(0.0, ids)
    }

    /// **The metronome's clicks where the beats now are**, laid past second
    /// `at` and past the contents ([`Metronome::lay`]). Nothing before a
    /// [`Self::sync`].
    pub fn clicks(&mut self, at: f64, ids: &mut IdSpaces) -> Result<Vec<Step>, IdError> {
        let (Some(synced), Some(transport)) = (&self.synced, self.transport.get()) else {
            return Ok(Vec::new());
        };
        self.metronome.lay(
            &mut self.applier,
            ids,
            transport,
            crate::instance::TRANSPORT,
            || Counts::of_multitrack(&synced.multitrack),
            self.content_end.max(at),
            self.rate,
        )
    }

    /// **What each def an effect may name is**: how many channels it reads
    /// and what its controls are called, as the def store says. An effect
    /// over a def this does not name is not played ([`Self::unplayed`]).
    pub fn set_effect_defs(&mut self, defs: HashMap<String, nodes::EffectDef>) {
        self.effect_defs = defs;
    }

    /// **The space that ran out as the multitrack was made**, while something
    /// of it is not heard for that: the tracks and effects there was no room
    /// for are left out, whole, and everything else sounds.
    pub fn short(&self) -> Option<IdError> {
        self.short
    }

    /// **Whether there is room again for what was left out** ([`Self::short`]):
    /// something was freed since. The multitrack is then to be made again
    /// ([`Self::clear`] and a sync), which is not done over a pass.
    pub fn has_room_again(&self) -> bool {
        self.room && !self.passes.rolling()
    }

    /// `ops` carried out, what there was no room for left out of it
    /// ([`Self::short`]).
    fn carry(&mut self, ops: Vec<Op>, ids: &mut IdSpaces) -> Vec<Step> {
        self.room |= self.short.is_some() && ops.iter().any(|op| op.frees().is_some());
        self.applier.apply(ops, ids).unwrap_or_else(|short| {
            self.short = Some(short);
            self.applier.unsent()
        })
    }

    /// The effects the last sync left out, each with why: what a window says
    /// is not heard.
    pub fn unplayed(&self) -> &[nodes::LeftOut] {
        &self.unplayed
    }

    /// **What the boxes over sequences play**, as the event lane's data on the
    /// multitrack's transport: `placed` is `crate::multitrack::placed_notes`,
    /// in seconds of the multitrack, and the server plays it by the position --
    /// a locate, the loop and a stop are the transport's. The lane is made the
    /// first time there is something to play, named by the tracks' group, and
    /// given what changed of its data on every call; a multitrack that never had notes
    /// makes nothing.
    ///
    /// **A box of notes is a source of sound inside its track**, as a box of
    /// samples is. Each box with notes is a clip of its track over a bus of
    /// its own (`nodes::plan_voiced`), and its notes are told that bus as
    /// their `out` -- the control an event's `out` key sets, and the track's
    /// to say here, so a key of that name on a note of a box is not read. A
    /// note's def, its velocity and the curves inside it make its sound; the
    /// box's strip and then the track's -- gain, curves, mute, meter -- are
    /// after it, as after a take. A def with no `out` control sounds where it
    /// was written to, outside the track.
    ///
    /// The voices are made in a group before the tracks
    /// (`crate::instance::VOICES`), one of its track's in it, so a voice
    /// writes its bus in the block the clip reads it; and **the curves are heard through graphs**
    /// (`crate::note_curves`) made in the same group, allocating from `ids`.
    ///
    /// A MIDI message and a command are not voices of this: they go where
    /// they name, and no strip reaches them. Neither is what goes out of a
    /// MIDI port ([`crate::outputs`]).
    pub fn notes(&mut self, placed: Placement, ids: &mut IdSpaces) -> Result<Vec<Step>, IdError> {
        let (Some(group), Some(transport)) = (
            self.applier.node(crate::instance::TRACKS),
            self.transport.get(),
        ) else {
            return Ok(Vec::new());
        };
        if placed.events.is_empty() && self.lane.is_none() {
            return Ok(Vec::new());
        }
        let mut steps = self.voice(&placed, ids)?;
        // The voices' group, once a box of notes made it; before that -- a
        // lane of MIDI and commands alone -- the transport's group around
        // the multitrack. Either follows the transport and is not frozen by
        // a stop: a stop releases the notes, and their releases ring out.
        let parent = if self.applier.node(crate::instance::VOICES).is_some() {
            crate::instance::VOICES
        } else {
            crate::instance::TRANSPORT
        };
        let target = self.applier.node(parent).unwrap_or(group);
        if self.lane != Some((group, target)) {
            // A tracks' group made again is a new lane, and so is one whose
            // notes are made somewhere else.
            steps.extend(self.free_lane());
            steps.extend(self.plain(vec![Op::Lane {
                transport,
                lane: group,
                target,
            }]));
            self.lane = Some((group, target));
        }
        let made = self.midi_outputs.ops(&self.applier, &placed, parent);
        steps.extend(self.applier.apply(made, ids)?);
        let routed = self.routed(outputs::routed(&self.applier, placed));
        let plan = note_curves::plan(&routed, self.rate).scoped(group);
        let ops = self
            .curves
            .ops(&plan, parent, std::mem::take(&mut self.passed));
        steps.extend(self.applier.apply(ops, ids)?);
        let slots = self.curves.slots(&plan, &self.applier);
        let of_its_track = |event: &crate::notes_playback::Placed| {
            self.applier.node(&self.instance.voices_of(box_of(event)?)?)
        };
        let data = crate::notes_playback::data(&routed, self.rate, &slots, &of_its_track);
        let given = self.held.give(group, data);
        steps.extend(self.plain(given.into_iter().collect()));
        Ok(steps)
    }

    /// **Makes the boxes that play notes be clips of their tracks**, when
    /// which boxes those are changed: the multitrack as it was last synced,
    /// planned again with them, and the difference as steps. A sync after
    /// this plans them itself.
    fn voice(&mut self, placed: &Placement, ids: &mut IdSpaces) -> Result<Vec<Step>, IdError> {
        let voiced: BTreeSet<NodeId> = placed
            .events
            .iter()
            .filter_map(box_of)
            .map(NodeId)
            .collect();
        if voiced == self.voiced {
            return Ok(Vec::new());
        }
        self.voiced = voiced;
        let (Some(synced), Some(transport)) = (&self.synced, self.transport.get()) else {
            return Ok(Vec::new());
        };
        let (plan, unplayed) =
            synced.plan(self.rate, &self.voiced, &self.effect_defs, &mut self.tables);
        self.unplayed = unplayed;
        let ops = self.instance.reconcile(&plan, synced.gain, transport);
        Ok(self.carry(ops, ids))
    }

    /// **`placed` with each note sounding into its box**: its `out` is the
    /// bus the box's clip reads. A note of no box, or of a box that has no
    /// bus yet, is left as it is. A note of a track's instrument is given the
    /// node that is, and one whose instrument does not sound is left out.
    fn routed(&self, mut routed: Placement) -> Placement {
        routed.events.retain_mut(|event| {
            let Some(track) = track_of(event) else {
                return true;
            };
            let node = self
                .applier
                .node(&crate::instance::instrument_handle(track));
            if let Some(node) = node {
                // a plugin's controls are the instance's, never a note's
                render::drop_own_controls(&mut event.keys);
                event
                    .keys
                    .insert("instrument".into(), json!({ "node": node }));
            }
            node.is_some()
        });
        for event in &mut routed.events {
            let bus = box_of(event)
                .and_then(|region| self.applier.bus(&crate::instance::voice_bus_handle(region)));
            if let Some((bus, _)) = bus {
                event.keys.insert("out".into(), json!(bus));
            }
        }
        routed
    }

    /// Frees the lane, when there is one: its notes are released.
    fn free_lane(&mut self) -> Vec<Step> {
        self.held.clear();
        let Some((lane, _)) = self.lane.take() else {
            return Vec::new();
        };
        self.plain(vec![Op::LaneFree { lane }])
    }

    /// **Makes what sounds be what the multitrack says**: the plan at `rate`, the
    /// difference from what is made, as steps, allocating from `ids`. It runs
    /// on every change of the multitrack, whoever made it; a node that did not
    /// change costs nothing.
    pub fn sync(
        &mut self,
        multitrack: &Multitrack,
        rate: f64,
        sources: &HashMap<SourceId, SourceInfo>,
        gain: f32,
        ids: &mut IdSpaces,
    ) -> Result<Vec<Step>, IdError> {
        self.synced_from(
            Synced {
                multitrack: multitrack.clone(),
                sources: sources.clone(),
                feeds: None,
                gain,
            },
            rate,
            ids,
        )
    }

    /// **[`Self::sync`] over a multitrack whose tracks the application
    /// reads**: each track's regions of samples are its take, read into the
    /// buffers `feeds` names by track (`nodes::plan_fed`), so an edit of
    /// its regions makes and frees no node -- the take is handed to the
    /// engine again and the buffers stay.
    pub fn sync_fed(
        &mut self,
        multitrack: &Multitrack,
        rate: f64,
        feeds: &HashMap<NodeId, nodes::PlannedFeed>,
        gain: f32,
        ids: &mut IdSpaces,
    ) -> Result<Vec<Step>, IdError> {
        self.synced_from(
            Synced {
                multitrack: multitrack.clone(),
                sources: HashMap::new(),
                feeds: Some(feeds.clone()),
                gain,
            },
            rate,
            ids,
        )
    }

    fn synced_from(
        &mut self,
        synced: Synced,
        rate: f64,
        ids: &mut IdSpaces,
    ) -> Result<Vec<Step>, IdError> {
        self.rate = rate;
        let transport = self.transport.alloc(ids)?;
        let (plan, unplayed) = synced.plan(rate, &self.voiced, &self.effect_defs, &mut self.tables);
        self.unplayed = unplayed;
        self.instance
            .set_fading(self.fades && self.passes.rolling());
        let ops = self.instance.reconcile(&plan, synced.gain, transport);
        let now = synced.multitrack.end().0;
        self.synced = Some(synced);
        let mut steps = self.carry(ops, ids);
        // **The transport's ramp**, so a stop rolls the tracks out while the
        // master's way out fades them and a play fades them in: the master is
        // outside the governed group, and this is what it declicks across.
        let fade = secs_to_samples(crate::audio_playback::FADE_SECS, rate);
        if self.fade_sent != Some(fade) {
            self.fade_sent = Some(fade);
            steps.extend(self.command("/transport_fade", vec![OscType::Long(fade)]));
        }
        // An edit that moves the last region moves where a pass stops -- and
        // takes an end marker with it when the contents grow past one
        // (`End::carried`). Not on the first sync: a marker read with the
        // multitrack was put where it is against these same contents.
        if self.measured {
            self.end = self.end.carried(self.content_end, now);
        }
        self.measured = true;
        self.content_end = now;
        steps.extend(self.remark());
        steps.extend(self.clicks(0.0, ids)?);
        Ok(steps)
    }

    /// The tables its curves are heard through, as the last plan left them.
    pub fn tables(&self) -> &Tables {
        &self.tables
    }

    /// **Where a pass ends** ([`End`]): open by default, or where the last
    /// region ends on any track and any take lane, or at an end marker in
    /// seconds -- going back to the position cursor. A pass in progress over
    /// no selection ends there from now on.
    pub fn set_end(&mut self, end: End) -> Vec<Step> {
        self.end = end;
        self.remark()
    }

    /// The transport this multitrack plays on -- what its transport commands
    /// name, and what a view drawing its play cursor reads -- or `None`
    /// before it has one.
    pub fn transport(&self) -> Option<i32> {
        self.transport.get()
    }

    /// **The transport it plays on, taken from `ids` the first time**: one no
    /// other playback of this endpoint holds, nor any other client of the
    /// server. [`IdError::Exhausted`] when every one is in use -- the server
    /// has a fixed number of them (`--transports`).
    pub fn alloc_transport(&mut self, ids: &mut IdSpaces) -> Result<i32, IdError> {
        self.transport.alloc(ids)
    }

    /// Where a pass ends.
    pub fn end(&self) -> End {
        self.end
    }

    /// **What the space bar plays over the multitrack**, read off the view
    /// in samples ([`pass::space`]). The end it hands the rule is its own:
    /// where [`End`] says a pass stops, and for a loop over no selection the
    /// contents, which it repeats whether or not a pass stops where they end.
    pub fn space(&self, looping: bool, view: View) -> (u64, Pass) {
        let end = if looping {
            (self.content_end > 0.0).then_some(self.content_end)
        } else {
            self.end.at(self.content_end)
        };
        let end = end.map(|secs| self.secs_to_samples(secs) as u64);
        pass::space(looping, view.selection, view.cursor, end)
    }

    /// The pass the view asks: [`Self::space`]'s, or the chain of sections
    /// where it is what plays and nothing is selected.
    fn asked(&self, looping: bool, view: View) -> (u64, Pass) {
        let spans = match (&self.synced, view.selection) {
            (Some(synced), None) if self.chained => sections::spans(&synced.multitrack),
            _ => Vec::new(),
        };
        let frame = |secs: f64| self.secs_to_samples(secs) as u64;
        let spans: Vec<_> = (spans.iter())
            .map(|span| (frame(span.start.0), frame(span.end.0)))
            .filter(|(from, to)| from < to)
            .collect();
        match spans.is_empty() {
            true => self.space(looping, view),
            false => pass::through(spans, looping, view.cursor),
        }
    }

    /// Whether a pass over no selection plays the chain of sections
    /// ([`Self::set_chained`]).
    pub fn chained(&self) -> bool {
        self.chained
    }

    /// **A pass over no selection plays the chain of sections**, in its order
    /// and over the timeline as it is, or the timeline itself. One in progress
    /// goes on so from `here`, where its transport stands, and from the
    /// chain's start where no section of it holds that. A multitrack with no
    /// chain plays its timeline.
    pub fn set_chained(&mut self, on: bool, here: Option<u64>) -> Vec<Step> {
        if on == self.chained {
            return Vec::new();
        }
        self.chained = on;
        let (Some(here), Some(view)) = (here, self.view) else {
            return Vec::new();
        };
        let looping = self.passes.looping();
        let from = View {
            cursor: here,
            ..view
        };
        match self.asked(looping, from) {
            (start, Pass::Chain { .. }) if start != here => self.place(start, view),
            _ => self.set_pass(looping, view),
        }
    }

    /// **The pass in progress is the timeline's from here on**, whatever its
    /// contents do: what is recorded into it is.
    pub fn leave_chain(&mut self) -> Vec<Step> {
        let (Some(Pass::Chain { .. }), Some(view)) = (&self.pass, self.view) else {
            return Vec::new();
        };
        let pass = self.space(self.passes.looping(), view).1;
        self.view = None;
        self.pass = Some(pass.clone());
        let ops = self.passes.set_pass(self.transport.get(), pass, &samples);
        self.plain(ops)
    }

    /// **Plays what the view asks**: the pass [`Self::space`] reads off it, or
    /// the chain of sections ([`Self::set_chained`]),
    /// located, cued -- tracks the application reads stream from disk, and
    /// the play waits until they hold the frames it starts on -- and rolled.
    pub fn play(&mut self, looping: bool, view: View) -> Vec<Step> {
        self.cursor = view.cursor;
        let (start, pass) = self.asked(looping, view);
        self.view = Some(view);
        self.pass = Some(pass.clone());
        self.passed = true;
        let mut ops = self.instance.measured_again();
        ops.extend(
            self.passes
                .play(self.transport.get(), start, pass, &samples),
        );
        self.plain(ops)
    }

    /// **A pass from `start` that records `takes`**, after `bars` bars
    /// counted: [`Self::play`]'s, each file's first frame the sample `start`
    /// plays on ([`Recorder`]). The pass ends as `pass` says and not where
    /// the contents do, however those move while it lasts.
    pub fn record(
        &mut self,
        start: u64,
        pass: Pass,
        bars: u32,
        takes: &[TakeOut],
        ids: &mut IdSpaces,
    ) -> Result<Vec<Step>, IdError> {
        let transport = self.transport.alloc(ids)?;
        self.view = None;
        self.pass = Some(pass.clone());
        self.passed = true;
        let mut ops = self.instance.measured_again();
        ops.extend(self.passes.stand(Some(transport), start, pass, &samples));
        let mut steps = self.plain(ops);
        steps.extend(self.write(start, takes, ids)?);
        if bars == 0 {
            steps.extend(self.resume());
            return Ok(steps);
        }
        let counts = self.synced.as_ref().map_or_else(
            || Counts::of_multitrack(&Multitrack::new()),
            |synced| Counts::of_multitrack(&synced.multitrack),
        );
        let at = self.samples_to_secs(start as i64);
        steps.extend(self.metronome.count(
            &mut self.applier,
            ids,
            transport,
            &counts,
            at,
            bars,
            self.rate,
        )?);
        Ok(steps)
    }

    /// **`takes` written from sample `at` of the pass in progress**, which
    /// has not come to it yet.
    pub fn write(
        &mut self,
        at: u64,
        takes: &[TakeOut],
        ids: &mut IdSpaces,
    ) -> Result<Vec<Step>, IdError> {
        let transport = self.transport.alloc(ids)?;
        self.recorder.open(
            &mut self.applier,
            ids,
            transport,
            crate::instance::TRANSPORT,
            at,
            takes,
            self.outputs,
        )
    }

    /// **The takes asked for started**, once the pass has played `played`
    /// samples from `from` ([`Recorder::started`]). Nothing before.
    pub fn takes_started(&mut self, from: u64, played: u64) -> Vec<Step> {
        match self.recorder.starts() {
            Some(at) if played > at.saturating_sub(from) => {
                self.recorder.started(&mut self.applier)
            }
            _ => Vec::new(),
        }
    }

    /// **The takes being written ended**, and their files closed.
    pub fn end_takes(&mut self, ids: &mut IdSpaces) -> Result<Vec<Step>, IdError> {
        self.recorder.close(&mut self.applier, ids)
    }

    /// **The inputs of its tracks metered and heard** as `inputs` says, and no
    /// other ([`Recorder::hear`]), each through its track: on what the track
    /// is given, ahead of its effects, so its sends, its bus, its fader and
    /// its mute are the input's too. Nothing before a [`Self::sync`].
    ///
    /// **A track with no strip has no input heard**: a folder that sums
    /// nothing, a VCA, one there was no room for. What it was given would
    /// reach the device past every fader and every mute. A MIDI output is
    /// heard with none, since its sound is not the server's.
    ///
    /// **While one is heard the transport is kept open**
    /// ([`Op::TransportOpen`]), since a stop freezes the tracks and the input
    /// goes on.
    pub fn hear(&mut self, inputs: &[Input], ids: &mut IdSpaces) -> Result<Vec<Step>, IdError> {
        if self.synced.is_none() {
            return Ok(Vec::new());
        }
        let strips = self.instance.meters();
        let meters = |track: u64| {
            let strip = strips.iter().find(|(id, ..)| *id == track);
            strip.map_or(0, |(_, _, channels)| *channels)
        };
        // by number, so a track made again is written where it is now
        let into: BTreeMap<u64, (i32, usize)> = strips
            .iter()
            .filter_map(|(id, _, channels)| {
                let (bus, _) = self.applier.bus(&crate::instance::taps_handle(*id))?;
                Some((*id, (bus, *channels)))
            })
            .collect();
        let midi_out =
            |input: &Input| (input.player.as_ref()).is_some_and(|player| player.channels == 0);
        let inputs: Vec<Input> = (inputs.iter())
            .filter(|input| midi_out(input) || into.contains_key(&input.track))
            .cloned()
            .collect();
        let open = (inputs.iter()).any(|input| input.heard && !midi_out(input));
        let mut steps = Vec::new();
        // open before the input is there, and shut once it is gone
        if open {
            steps.extend(self.keep_open(true));
        }
        steps.extend(self.recorder.hear(
            &mut self.applier,
            ids,
            &Place::Before(crate::instance::TRACKS.into()),
            &inputs,
            self.outputs,
            &meters,
            &|track| into.get(&track).copied(),
        )?);
        if !open {
            steps.extend(self.keep_open(false));
        }
        Ok(steps)
    }

    /// The transport kept open or no more, when it was the other.
    fn keep_open(&mut self, open: bool) -> Vec<Step> {
        let Some(transport) = self.transport.get().filter(|_| self.open != open) else {
            return Vec::new();
        };
        self.open = open;
        self.plain(vec![Op::TransportOpen { transport, open }])
    }

    /// **The nodes that play the notes that come in**, by track
    /// ([`Recorder::players`]).
    pub fn players(&self) -> Vec<(u64, i32)> {
        self.recorder.players(&self.applier)
    }

    /// The one node track `track`'s instrument is, where it is one that
    /// sounds.
    pub fn instrument_node(&self, track: u64) -> Option<i32> {
        (self.applier).node(&crate::instance::instrument_handle(track))
    }

    /// How many channels def `def` writes, as last told
    /// ([`Self::set_effect_defs`]).
    pub fn def_outputs(&self, def: &str) -> Option<usize> {
        let outputs = self.effect_defs.get(def)?.outputs;
        (outputs > 0).then_some(outputs)
    }

    /// **Whether a pass is under way**, as the engine says each transport
    /// rolls: its own, or the one that counts before it.
    pub fn under_way(&self, rolling: &dyn Fn(i32) -> bool) -> bool {
        let counting = self.metronome.count_transport();
        [self.transport.get(), counting]
            .into_iter()
            .flatten()
            .any(rolling)
    }

    /// **The loop switch changed while it plays**: the pass in progress ends
    /// as the view now says, from where the transport stands. Stopped,
    /// nothing: the next play reads the switch.
    pub fn set_pass(&mut self, looping: bool, view: View) -> Vec<Step> {
        if !self.passes.rolling() {
            return Vec::new();
        }
        let pass = self.asked(looping, view).1;
        self.view = Some(view);
        if self.pass.as_ref() == Some(&pass) {
            return Vec::new();
        }
        self.pass = Some(pass.clone());
        let ops = self.passes.set_pass(self.transport.get(), pass, &samples);
        self.plain(ops)
    }

    /// **A hand holds the parameter curve `curve` drives, or lets go of it**
    /// ([`Instance::hold`]).
    pub fn hold(&mut self, curve: u64, value: Option<f32>) -> Vec<Step> {
        let ops = self.instance.hold(curve, value);
        self.plain(ops)
    }

    /// **The selection was redrawn while the pass loops**: the loop is now
    /// over the span the view's loop covers -- the selection, or everything
    /// with none -- and with `place` the transport goes to its start
    /// ([`Passes::follow`]).
    pub fn follow(&mut self, view: View, place: bool) -> Vec<Step> {
        let (from, to) = match self.asked(true, view).1 {
            Pass::Loop { from, to } => (from, to),
            Pass::Until { .. } => return Vec::new(),
            // the selection gone, the chain is what loops again
            Pass::Chain { .. } if self.passes.looping() => return self.set_pass(true, view),
            Pass::Chain { .. } => return Vec::new(),
        };
        let ops = self
            .passes
            .follow(self.transport.get(), (from, to), place, &samples);
        if !ops.is_empty() {
            self.view = Some(view);
            self.pass = Some(Pass::Loop { from, to });
        }
        self.plain(ops)
    }

    /// **The position cursor was placed at `frame`**: rolling, the music goes
    /// on from it, its pass ending as the view says; stopped, the transport
    /// stands on it ([`Passes::place`]).
    pub fn place(&mut self, frame: u64, view: View) -> Vec<Step> {
        self.cursor = view.cursor;
        let pass = self.asked(self.passes.looping(), view).1;
        if self.passes.rolling() {
            self.view = Some(view);
            self.pass = Some(pass.clone());
        }
        let ops = self
            .passes
            .place(self.transport.get(), frame, pass, &samples);
        self.plain(ops)
    }

    /// Rolls the transport again from where it stands: a paused pass goes on.
    pub fn resume(&mut self) -> Vec<Step> {
        let ops = self.passes.resume(self.transport.get());
        self.plain(ops)
    }

    /// **Freezes the multitrack where it stands**, every node's state intact -- and
    /// zeroes its meters, because a frozen meter gets no time to fall and would
    /// go on claiming the last level it wrote.
    pub fn pause(&mut self) -> Vec<Step> {
        let mut ops = self.metronome.call_off();
        ops.extend(self.passes.pause(self.transport.get()));
        ops.extend(self.zeroed());
        self.plain(ops)
    }

    /// **Halts and goes back to `back`**, the position cursor in samples: the
    /// next play starts from it, not from where the pass got to.
    pub fn stop(&mut self, back: u64) -> Vec<Step> {
        let mut ops = self.metronome.call_off();
        self.cursor = back;
        ops.extend(self.passes.stop(self.transport.get(), back, &samples));
        ops.extend(self.zeroed());
        self.plain(ops)
    }

    /// **Puts the transport at sample `frame`** of the multitrack. The readers
    /// seek in the engine, so what is sounding carries on from there.
    pub fn locate(&mut self, frame: u64) -> Vec<Step> {
        let ops = pass::locate(self.transport.get(), frame, &samples);
        self.plain(ops)
    }

    /// **The position cursor moved to `frame` where nothing plays**: a
    /// stopped transport stands on it, and a rolling one is left alone
    /// ([`Passes::cue`]).
    pub fn cue(&mut self, frame: u64) -> Vec<Step> {
        self.cursor = frame;
        let ops = self.passes.cue(self.transport.get(), frame, &samples);
        self.plain(ops)
    }

    /// **The position cursor is at `frame`, whose time may be another now**: a
    /// change of tempo keeps it on its beat, so a stopped transport goes where
    /// that beat is. One that rolls or is paused stays where it is, and goes
    /// back to the cursor's new place. Nothing where the time is the same.
    pub fn stands(&mut self, frame: u64) -> Vec<Step> {
        if frame == self.cursor {
            return Vec::new();
        }
        if !self.passes.rolling() && !self.passes.paused() {
            return self.cue(frame);
        }
        self.cursor = frame;
        match self.view {
            Some(view) => {
                let view = View {
                    cursor: frame,
                    ..view
                };
                self.view = Some(view);
                self.set_pass(self.passes.looping(), view)
            }
            None => Vec::new(),
        }
    }

    /// **A pass over no selection ends where the multitrack now does**: read
    /// again off the view it was played from, when the contents or the end
    /// moved while it plays.
    fn remark(&mut self) -> Vec<Step> {
        match self.view {
            Some(view) if view.selection.is_none() && self.passes.rolling() => {
                self.set_pass(self.passes.looping(), view)
            }
            _ => Vec::new(),
        }
    }

    /// The meters zeroed, as a pause leaves them, and what each effect says
    /// it takes away.
    fn zeroed(&self) -> Vec<Op> {
        let meters = self.instance.meters().into_iter().map(|(_, bus, _)| bus);
        let readings = self.instance.effect_readings().into_iter();
        let taken = readings.filter_map(|(_, (_, _, reduction))| Some(reduction?.0));
        meters
            .chain(taken)
            .map(|handle| Op::FillBus { handle, value: 0.0 })
            .collect()
    }

    /// Frees everything the multitrack made and gives back its transport
    /// ([`Self::clear`], then [`Self::give_back`]).
    pub fn close(&mut self, ids: &mut IdSpaces) -> Result<Vec<Step>, IdError> {
        let steps = self.clear(ids)?;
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
        self.forget_lost();
        self.clear(ids)
    }

    /// **The pass under way, or the one a pause left**, its transport at
    /// `here`: what [`Self::go_on`] takes up on another engine.
    pub fn left(&self, here: u64) -> Option<Left> {
        Some(Left {
            pass: self.passes.left()?.clone(),
            view: self.view,
            at: here,
            rate: self.rate,
        })
    }

    /// **`left` is paused where it was**, once the multitrack is made again
    /// ([`Self::sync`]): a resume goes on with it.
    pub fn go_on(&mut self, left: Left) -> Vec<Step> {
        let Left { pass, view, at, .. } = left.at_rate(self.rate);
        self.view = view;
        self.pass = Some(pass.clone());
        let ops = self.passes.leave(self.transport.get(), at, pass, &samples);
        self.plain(ops)
    }

    /// Forgets the nodes something else freed ([`Medium::forget_lost`]), so
    /// a [`Self::clear`] after it frees only what is left.
    pub fn forget_lost(&mut self) {
        self.applier.forget_lost();
    }

    /// Frees everything the multitrack made, and the transport's marks with
    /// it. The multitrack itself is untouched: what a playback holds is
    /// nodes, and nodes are not the document. **The transport stays**, since
    /// it is the window's and a window that opens another file plays it on
    /// the same one.
    pub fn clear(&mut self, ids: &mut IdSpaces) -> Result<Vec<Step>, IdError> {
        let mut steps = Vec::new();
        if self.passes.rolling() {
            steps.extend(self.pause());
        }
        steps.extend(self.command("/transport_loop", Vec::new()));
        steps.extend(self.command("/transport_end", Vec::new()));
        self.passes = Passes::default();
        self.view = None;
        self.pass = None;
        self.fade_sent = None;
        steps.extend(self.free_lane());
        steps.extend(self.metronome.clear(&mut self.applier, ids)?);
        steps.extend(self.recorder.clear(&mut self.applier, ids)?);
        steps.extend(self.keep_open(false));
        self.voiced.clear();
        self.synced = None;
        let mut ops = self.curves.teardown();
        ops.extend(self.midi_outputs.teardown());
        ops.extend(self.instance.teardown());
        steps.extend(self.applier.apply(ops, ids)?);
        self.short = None;
        self.room = false;
        Ok(steps)
    }

    /// **Gives back the transport it took**, once whatever played on it is
    /// cleared ([`Self::clear`]).
    pub fn give_back(&mut self, ids: &mut IdSpaces) -> Result<(), IdError> {
        self.transport.give_back(ids)
    }

    /// **A transport command on the multitrack's transport**, as the op
    /// that carries it out in the medium.
    fn command(&mut self, addr: &str, args: Vec<OscType>) -> Vec<Step> {
        self.applier.on_transport(self.transport.get(), addr, &args)
    }

    /// Ops that allocate nothing, carried out in the medium.
    fn plain(&mut self, ops: Vec<Op>) -> Vec<Step> {
        self.applier.apply_plain(ops)
    }

    /// The medium its ops are carried out in.
    pub fn medium(&self) -> &M {
        &self.applier
    }

    /// Says whether the transport is rolling, when the caller learned it from
    /// the engine rather than from this.
    pub fn set_rolling(&mut self, rolling: bool) {
        self.passes.set_rolling(rolling);
    }

    /// Whether the transport was last told to roll.
    pub fn rolling(&self) -> bool {
        self.passes.rolling()
    }

    /// Whether the pass last asked for loops.
    pub fn looping(&self) -> bool {
        self.passes.looping()
    }

    /// Whether the transport stands where a pause left it, so a play
    /// resumes ([`Passes::paused`]).
    pub fn paused(&self) -> bool {
        self.passes.paused()
    }

    /// Whether anything of the multitrack is made.
    pub fn is_sounding(&self) -> bool {
        self.instance.is_sounding()
    }

    /// **The transport's group**, once the multitrack has made it: the group
    /// that follows the transport, holding the tracks' group, which is the one
    /// the transport governs, and the master's graph.
    pub fn group(&self) -> Option<i32> {
        self.applier.node(crate::instance::TRANSPORT)
    }

    /// How many nodes the multitrack holds.
    pub fn node_count(&self) -> usize {
        self.applier.node_count()
    }

    /// **A second of the multitrack as a sample**, at the rate it was last
    /// planned at and with the core's seconds -> samples rounding.
    pub fn secs_to_samples(&self, secs: f64) -> i64 {
        secs_to_samples(secs.max(0.0), self.rate)
    }

    /// A sample as a second of the multitrack: the same rate, read the other
    /// way.
    pub fn samples_to_secs(&self, samples: i64) -> f64 {
        samples_to_secs(samples, self.rate)
    }

    /// **The bus the master's loudness is read from**: the first of its
    /// readings, the others after it in the order of
    /// `clausters_core::graphs::mixer::LOUDNESS_PORTS`.
    pub fn loudness(&self) -> Option<i32> {
        let handle = self.instance.loudness_bus()?;
        self.applier.bus(&handle).map(|(bus, _)| bus)
    }

    /// The meters the multitrack writes, as `(track id, first bus, channels)`: a run
    /// of `2 * channels`, the level first and the mark after it. A track whose
    /// input stands ([`Self::hear`]) is read on its input's.
    pub fn meters(&self) -> Vec<(u64, i32, usize)> {
        let inputs = self.recorder.metered(&self.applier);
        self.instance
            .meters()
            .into_iter()
            .filter_map(|(track, handle, channels)| {
                let input = inputs.get(&track).copied();
                let bus = input.or_else(|| Some(self.applier.bus(&handle)?.0))?;
                Some((track, bus, channels))
            })
            .collect()
    }

    /// **Every effect that sounds**, by the chain that holds it and its id
    /// there, and the node it is: what a plugin's state is read from and
    /// given back to.
    pub fn effect_nodes(&self) -> Vec<(ChainOwner, u64, i32)> {
        self.instance
            .effect_handles()
            .into_iter()
            .filter_map(|(owner, effect, handle)| {
                Some((owner, effect, self.applier.node(&handle)?))
            })
            .collect()
    }

    /// **The effect node `node` is**, by the chain that holds it and its id
    /// there: what a plugin's own editor names when it moves a parameter.
    pub fn effect_at(&self, node: i32) -> Option<(ChainOwner, u64)> {
        self.effect_nodes()
            .into_iter()
            .find(|(_, _, at)| *at == node)
            .map(|(owner, effect, _)| (owner, effect))
    }

    /// **The node effect `effect` of `owner`'s chain is**, while it sounds:
    /// what a plugin's own editor is opened on.
    pub fn effect_node(&self, owner: ChainOwner, effect: u64) -> Option<i32> {
        self.effect_nodes()
            .into_iter()
            .find(|(o, id, _)| *o == owner && *id == effect)
            .map(|(_, _, node)| node)
    }

    /// **What each sounding effect says of its gain**, by its chain and its id
    /// there: the first audio bus of what it is given with how many channels,
    /// and the first control bus of its reduction with how many
    /// (`Instance::effect_readings`).
    pub fn effect_readings(&self) -> Vec<(ChainOwner, EffectReading)> {
        let readings = self.instance.effect_readings().into_iter();
        readings
            .filter_map(|(owner, said)| {
                let reading = EffectReading::resolved(said, |at| self.applier.bus(at))?;
                Some((owner, reading))
            })
            .collect()
    }

    /// **The bus each sounding curve writes**, as `(curve id, bus)`: what
    /// every view of the parameter it drives reads ([`Instance::curve_buses`]).
    pub fn curve_buses(&self) -> Vec<(u64, i32)> {
        self.instance
            .curve_buses()
            .into_iter()
            .filter_map(|(curve, handle)| Some((curve, self.applier.bus(&handle)?.0)))
            .collect()
    }

    /// **The master's meter**, as [`Self::meters`] says a track's: its first
    /// bus and how many channels; `None` until it is up.
    pub fn master_meter(&self) -> Option<(i32, usize)> {
        let (handle, channels) = self.instance.master_meter()?;
        let (bus, _) = self.applier.bus(&handle)?;
        Some((bus, channels))
    }
}

/// **Steps as the JSON a client is handed**: `{"steps": [...]}`, or
/// `{"error": "..."}` when an id space was exhausted.
pub fn answer_json(steps: Result<Vec<Step>, IdError>) -> String {
    match steps {
        Ok(steps) => json!({ "steps": steps_json(&steps) }).to_string(),
        Err(e) => json!({ "error": e.to_string() }).to_string(),
    }
}

/// [`MultitrackPlayback::sync`] over JSON: the multitrack as the document's own JSON and
/// the source table as [`crate::instance::sources_table`] reads it.
pub fn sync_json(
    playback: &mut MultitrackPlayback,
    multitrack: &str,
    rate: f64,
    sources: &str,
    gain: f32,
    ids: &mut IdSpaces,
) -> String {
    let multitrack = match serde_json::from_str::<Multitrack>(multitrack) {
        Ok(multitrack) => multitrack,
        Err(e) => return json!({ "error": format!("not a multitrack: {e}") }).to_string(),
    };
    let table = crate::instance::sources_table(sources);
    answer_json(playback.sync(&multitrack, rate, &table, gain, ids))
}

/// [`MultitrackPlayback::notes`] over JSON: the placed notes as
/// `crate::multitrack::placed_notes` answers them, `[{"start", "end",
/// "keys"}]`.
pub fn notes_json(playback: &mut MultitrackPlayback, placed: &str, ids: &mut IdSpaces) -> String {
    match serde_json::from_str::<Placement>(placed) {
        Ok(placed) => answer_json(playback.notes(placed, ids)),
        Err(e) => json!({ "error": format!("not placed notes: {e}") }).to_string(),
    }
}

/// [`MultitrackPlayback::meters`] as JSON: `[{"track", "bus", "channels"}]`,
/// and the master's last as `{"master": true, "bus", "channels"}`.
pub fn meters_json(playback: &MultitrackPlayback) -> String {
    Value::Array(
        playback
            .meters()
            .into_iter()
            .map(|(track, bus, channels)| json!({"track": track, "bus": bus, "channels": channels}))
            .chain(
                playback.master_meter().map(
                    |(bus, channels)| json!({"master": true, "bus": bus, "channels": channels}),
                ),
            )
            .collect(),
    )
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apply::send;
    use clausters_core::wire::ids::{IdShare, ServerShape, Space};
    use clausters_document::multitrack::{Tempo, Track};
    use clausters_document::{Beat, NodeId};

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

    fn multitrack() -> Multitrack {
        Multitrack {
            tracks: vec![Track::new(NodeId(10), NodeId(11))],
            ..Multitrack::default()
        }
    }

    /// A multitrack whose one region ends at `end` seconds.
    fn ending_at(end: f64) -> Multitrack {
        use clausters_document::multitrack::Window;
        use clausters_document::multitrack::{Content, Region};
        use clausters_document::{Lifetime, Second, SourceRef};

        let mut multitrack = multitrack();
        let window = Window {
            source: SourceRef {
                source: SourceId(1),
                lifetime: Lifetime::Session,
                generation: 0,
                range: None,
            },
            start: 0.0,
            duration: end,
        };
        multitrack.tracks[0].take_lanes[0].place(Region::new(
            NodeId(20),
            Second(0.0),
            Second(end),
            Content::window(window),
        ));
        multitrack
    }

    /// **More tracks than the server has buses for**: the ones there is room
    /// for are made, nothing is told to use a bus that was not allocated, the
    /// space that ran out is said, and once tracks go the ones left out are
    /// made.
    #[test]
    fn what_there_is_no_room_for_is_left_out_whole_and_made_once_there_is() {
        use clausters_core::graphs::mixer::Tap;
        let wide = |tracks: std::ops::Range<u64>| Multitrack {
            tracks: tracks
                .map(|n| Track::new(NodeId(10 + 2 * n), NodeId(11 + 2 * n)))
                .collect(),
            ..Multitrack::default()
        };
        // room for the taps of some of eight tracks
        let mut ids = IdSpaces::new(
            ServerShape {
                audio_buses: 64,
                ..ServerShape::DEFAULT
            },
            IdShare::WHOLE,
        );
        let mut playback = MultitrackPlayback::new(Endpoint::default());
        let empty = HashMap::new();
        let steps = playback
            .sync_fed(&wide(0..8), 48_000.0, &empty, 1.0, &mut ids)
            .unwrap();
        let made = |steps: &[Step]| -> Vec<Vec<OscType>> {
            let sent = steps.iter().filter_map(|step| match step {
                Step::Send(m) if m.addr == "/graph_new" => Some(m.args.clone()),
                _ => None,
            });
            sent.collect()
        };
        let told = |args: &[OscType]| {
            Tap::ALL.iter().all(|tap| {
                let named =
                    |a: &OscType| matches!(a, OscType::String(s) if s.starts_with(tap.bus()));
                args.iter().any(named)
            })
        };
        let tracks: Vec<_> = made(&steps).into_iter().filter(|args| told(args)).collect();
        assert!(!tracks.is_empty() && tracks.len() < 8, "{}", tracks.len());
        assert_eq!(
            playback.short(),
            Some(IdError::Exhausted(Space::AudioBuses))
        );
        assert!(!playback.has_room_again());
        let left = 8 - tracks.len() as u64;
        // an edit that frees nothing leaves it as it is
        playback
            .sync_fed(&wide(0..8), 48_000.0, &empty, 1.0, &mut ids)
            .unwrap();
        assert!(!playback.has_room_again());
        // as many tracks fewer, the first ones
        playback
            .sync_fed(&wide(left..8), 48_000.0, &empty, 1.0, &mut ids)
            .unwrap();
        assert!(playback.has_room_again());
        playback.clear(&mut ids).unwrap();
        assert_eq!(playback.short(), None);
        let steps = playback
            .sync_fed(&wide(left..8), 48_000.0, &empty, 1.0, &mut ids)
            .unwrap();
        let tracks = made(&steps).into_iter().filter(|args| told(args)).count();
        assert_eq!((tracks as u64, playback.short()), (8 - left, None));
    }

    /// The `/transport_end` among `steps`, as its arguments.
    fn end_mark(steps: &[Step]) -> Option<Vec<OscType>> {
        steps.iter().find_map(|step| match step {
            Step::Send(m) if m.addr == "/transport_end" => Some(m.args[1..].to_vec()),
            _ => None,
        })
    }

    /// The arguments of the message to `addr` among `steps`, past the
    /// transport.
    fn args_of(steps: &[Step], addr: &str) -> Option<Vec<OscType>> {
        steps.iter().find_map(|step| match step {
            Step::Send(m) if m.addr == addr => Some(m.args[1..].to_vec()),
            _ => None,
        })
    }

    /// A playback synced to a multitrack whose contents end at `end` seconds.
    fn synced(end: f64) -> MultitrackPlayback {
        let mut playback = MultitrackPlayback::new(Endpoint::default());
        playback
            .sync(
                &ending_at(end),
                48_000.0,
                &HashMap::new(),
                1.0,
                &mut spaces(),
            )
            .unwrap();
        playback
    }

    /// The view with the position cursor at `cursor` seconds and no selection.
    fn at(cursor: f64) -> View {
        View {
            selection: None,
            cursor: (cursor * 48_000.0) as u64,
        }
    }

    /// **A pause and a stop zero what an effect says it takes away**, which
    /// freezes with it.
    #[test]
    fn a_pause_and_a_stop_zero_the_reduction_an_effect_says() {
        use clausters_document::multitrack::Effect;

        let mut multitrack = multitrack();
        multitrack.tracks[0].channels = 2;
        multitrack.tracks[0].effects = vec![Effect::new(1, "comp")];
        let comp = nodes::EffectDef {
            inputs: 2,
            outputs: 2,
            controls: vec!["in".into(), "out".into()],
            reduction: 2,
            ..Default::default()
        };
        let mut playback = MultitrackPlayback::new(Endpoint::default());
        playback.set_effect_defs(HashMap::from([("comp".into(), comp)]));
        playback
            .sync(&multitrack, 48_000.0, &HashMap::new(), 1.0, &mut spaces())
            .unwrap();
        let bus = playback.effect_readings()[0]
            .1
            .reduction
            .expect("a reduction")
            .0;
        for steps in [playback.pause(), playback.stop(0)] {
            let zeroed = steps.iter().any(|step| match step {
                Step::Send(m) => m.addr == "/bus_fill" && m.args[0] == OscType::Int(bus),
                _ => false,
            });
            assert!(zeroed, "{:?}", addrs(&steps));
        }
    }

    /// **A pass is open by default**; at the contents it ends where the last
    /// region does and goes back to the position cursor, and a pass in
    /// progress over no selection follows an edit that moves them, or an end
    /// marker put in their place.
    #[test]
    fn a_pass_ends_where_it_is_asked_to() {
        let mut playback = synced(5.0);
        assert!(playback.set_end(End::Contents).is_empty(), "stopped");
        playback.set_end(End::Open);
        let open = playback.play(false, at(1.0));
        assert_eq!(end_mark(&open), Some(vec![]), "open: nothing is marked");
        assert_eq!(
            end_mark(&playback.set_end(End::Contents)),
            Some(vec![OscType::Long(240_000), OscType::Long(48_000)]),
            "the last region's end, back to the cursor"
        );
        let sync = |playback: &mut MultitrackPlayback, secs: f64| {
            playback
                .sync(
                    &ending_at(secs),
                    48_000.0,
                    &HashMap::new(),
                    1.0,
                    &mut spaces(),
                )
                .unwrap()
        };
        assert_eq!(
            end_mark(&sync(&mut playback, 7.0)),
            Some(vec![OscType::Long(336_000), OscType::Long(48_000)]),
            "an edit that moves the last region moves it"
        );
        assert_eq!(
            end_mark(&playback.set_end(End::At(2.5))),
            Some(vec![OscType::Long(120_000), OscType::Long(48_000)]),
            "an end marker is where it says"
        );
        // **A region placed past an end marker takes the marker with it**: one
        // at or past the contents' end is carried forward when they grow past
        // it, and one put inside them is an early stop that stays.
        sync(&mut playback, 9.0);
        assert_eq!(playback.end(), End::At(2.5), "inside: it stays");
        playback.set_end(End::At(10.0));
        sync(&mut playback, 9.5);
        assert_eq!(playback.end(), End::At(10.0), "not reached");
        assert_eq!(
            end_mark(&sync(&mut playback, 12.0)),
            Some(vec![OscType::Long(576_000), OscType::Long(48_000)]),
            "passed: the marker is where the contents end"
        );
        assert_eq!(playback.end(), End::At(12.0));
        sync(&mut playback, 6.0);
        assert_eq!(playback.end(), End::At(12.0), "shrinking leaves it");
        assert_eq!(
            end_mark(&playback.set_end(End::Open)),
            Some(vec![]),
            "open clears it"
        );
        assert_eq!(End::from_json(&json!("contents")), Some(End::Contents));
        assert_eq!(End::from_json(&json!(3.0)), Some(End::At(3.0)));
        assert_eq!(End::from_json(&Value::Null), Some(End::Open));
        assert_eq!(End::from_json(&json!("nope")), None);
    }

    /// **The space bar's pass over a selection** starts at it, ends at its
    /// end and goes back to the position cursor; the loop switch loops the
    /// selection, or with none the whole contents, whatever the end says; and
    /// a pass with neither puts back the end asked for.
    #[test]
    fn a_pass_over_a_range_ends_there_and_the_loop_switch_loops_it() {
        let mut playback = synced(5.0);
        let range = View {
            selection: Some((48_000, 96_000)),
            cursor: 24_000,
        };
        let steps = playback.play(false, range);
        assert_eq!(
            args_of(&steps, "/transport_end"),
            Some(vec![OscType::Long(96_000), OscType::Long(24_000)])
        );
        assert_eq!(
            args_of(&steps, "/transport_locateSample"),
            Some(vec![OscType::Long(48_000)])
        );
        assert_eq!(
            addrs(&steps).last().map(String::as_str),
            Some("/transport_play")
        );
        let looped = playback.play(true, at(0.5));
        assert_eq!(
            args_of(&looped, "/transport_loop"),
            Some(vec![OscType::Long(0), OscType::Long(240_000)]),
            "the whole contents, though a pass runs on"
        );
        let plain = playback.play(false, at(0.5));
        assert_eq!(args_of(&plain, "/transport_loop"), Some(vec![]));
        assert_eq!(
            args_of(&plain, "/transport_end"),
            Some(vec![]),
            "the selection's end was for its pass: open again"
        );
    }

    /// **The loop switch changes the pass in progress**: on, it loops the
    /// selection or the whole contents from where it stands; off, it ends at
    /// the selection's end and goes back to the cursor; stopped, nothing.
    #[test]
    fn the_loop_switch_changes_the_pass_in_progress() {
        let mut playback = synced(5.0);
        let range = View {
            selection: Some((48_000, 96_000)),
            cursor: 24_000,
        };
        assert!(playback.set_pass(true, range).is_empty(), "nothing playing");
        playback.play(false, range);
        let on = playback.set_pass(true, range);
        assert_eq!(
            args_of(&on, "/transport_loop"),
            Some(vec![OscType::Long(48_000), OscType::Long(96_000)])
        );
        assert!(
            args_of(&on, "/transport_play").is_none(),
            "nothing restarted"
        );
        let off = playback.set_pass(false, range);
        assert_eq!(args_of(&off, "/transport_loop"), Some(vec![]));
        assert_eq!(
            args_of(&off, "/transport_end"),
            Some(vec![OscType::Long(96_000), OscType::Long(24_000)])
        );
        let whole = playback.set_pass(true, at(0.5));
        assert_eq!(
            args_of(&whole, "/transport_loop"),
            Some(vec![OscType::Long(0), OscType::Long(240_000)])
        );
    }

    /// **The cursor moves the music where it plays**: placed while it rolls,
    /// the head goes there and the pass ends as the view says from there; a
    /// selection redrawn while it loops is the loop, and the head goes into
    /// it when the sweep is let go.
    #[test]
    fn a_cursor_placed_while_it_plays_moves_the_music() {
        let mut playback = synced(5.0);
        assert_eq!(
            addrs(&playback.place(48_000, at(1.0))),
            ["/transport_locateSample"],
            "stopped: it stands there"
        );
        playback.play(false, at(1.0));
        let placed = playback.place(96_000, at(2.0));
        assert_eq!(
            args_of(&placed, "/transport_locateSample"),
            Some(vec![OscType::Long(96_000)])
        );
        assert!(args_of(&placed, "/transport_play").is_none());
        assert!(
            playback.follow(at(2.0), true).is_empty(),
            "the pass does not loop"
        );
        playback.play(true, at(2.0));
        let swept = View {
            selection: Some((48_000, 72_000)),
            cursor: 96_000,
        };
        let drawn = playback.follow(swept, false);
        assert_eq!(
            args_of(&drawn, "/transport_loop"),
            Some(vec![OscType::Long(48_000), OscType::Long(72_000)])
        );
        assert!(args_of(&drawn, "/transport_locateSample").is_none());
        let let_go = playback.follow(swept, true);
        assert_eq!(
            args_of(&let_go, "/transport_locateSample"),
            Some(vec![OscType::Long(48_000)])
        );
    }

    /// **A cursor whose beat changed its time takes a stopped transport with
    /// it**, and leaves one that rolls or is paused where it is.
    #[test]
    fn a_stopped_transport_stands_where_the_cursor_s_beat_went() {
        let mut playback = synced(5.0);
        playback.place(48_000, at(1.0));
        assert!(playback.stands(48_000).is_empty(), "its time is the same");
        let stood = playback.stands(96_000);
        assert_eq!(
            args_of(&stood, "/transport_locateSample"),
            Some(vec![OscType::Long(96_000)])
        );
        playback.play(false, at(2.0));
        assert!(args_of(&playback.stands(24_000), "/transport_locateSample").is_none());
        playback.pause();
        assert!(playback.stands(72_000).is_empty());
        assert!(playback.paused(), "a pause goes on");
    }

    /// **A locate is the second's sample**, and a tempo in the multitrack
    /// changes nothing about it: the tempo map only draws a ruler.
    #[test]
    fn a_locate_is_the_seconds_sample_whatever_the_tempo() {
        let mut playback = MultitrackPlayback::new(Endpoint::default());
        playback
            .sync(&multitrack(), 48_000.0, &HashMap::new(), 1.0, &mut spaces())
            .unwrap();
        assert_eq!(playback.secs_to_samples(2.0), 96_000);
        let steps = playback.locate(96_000);
        assert_eq!(
            steps[0],
            send(
                "/transport_locateSample",
                vec![
                    OscType::Int(playback.transport().unwrap()),
                    OscType::Long(96_000)
                ]
            )
        );
        assert!(
            matches!(steps[1], Step::AwaitDone { .. }),
            "and waits for it"
        );

        let mut faster = multitrack();
        faster.tempo = vec![Tempo::at(Beat(0.0), 2.0)];
        playback
            .sync(&faster, 48_000.0, &HashMap::new(), 1.0, &mut spaces())
            .unwrap();
        assert_eq!(playback.secs_to_samples(2.0), 96_000, "no tempo moves it");
        assert_eq!(playback.samples_to_secs(48_000), 1.0);
    }

    /// **A cue moves a stopped transport and leaves a rolling one alone**, a
    /// stop goes back to the cursor, and a play after a pause resumes.
    #[test]
    fn a_cue_waits_for_a_stopped_transport_and_a_stop_returns_to_the_mark() {
        let mut playback = MultitrackPlayback::new(Endpoint::default());
        playback.alloc_transport(&mut spaces()).unwrap();
        assert_eq!(addrs(&playback.cue(48_000)), ["/transport_locateSample"]);
        assert_eq!(
            addrs(&playback.play(false, View::default())),
            [
                "/transport_loop",
                "/transport_end",
                "/transport_locateSample",
                "/transport_play"
            ]
        );
        assert!(
            playback.cue(48_000).is_empty(),
            "rolling: the mark moves, not the music"
        );
        playback.pause();
        assert!(playback.paused());
        assert_eq!(addrs(&playback.resume()), ["/transport_play"]);
        assert_eq!(
            addrs(&playback.stop(144_000)),
            ["/transport_stop", "/transport_locateSample"]
        );
        assert!(!playback.rolling());
        assert!(!playback.paused(), "a stop is not a pause");
        playback.set_rolling(true);
        assert!(playback.cue(48_000).is_empty(), "another client rolled it");
    }

    /// **The metronome is a lane of its own on the multitrack's transport**,
    /// made beside the multitrack and freed with its switch, and laid again
    /// when the meter moves -- never by an edit that leaves the beats alone.
    #[test]
    fn the_metronome_is_a_lane_beside_the_multitrack() {
        let mut playback = synced(4.0);
        let mut ids = spaces();
        ids.alloc(clausters_core::wire::ids::Space::Nodes, 400)
            .unwrap();
        let laid = playback.turn_metronome(&mut ids).unwrap();
        assert!(addrs(&laid).contains(&"/lane_new".to_string()));
        assert!(playback.metronome().on());
        assert!(
            playback.clicks(0.0, &mut ids).unwrap().is_empty(),
            "nothing moved"
        );
        let mut edited = ending_at(4.0);
        edited.meter.push(clausters_document::multitrack::Meter::at(
            clausters_document::Beat(0.0),
            3,
            4,
        ));
        let again = playback
            .sync(&edited, 48_000.0, &HashMap::new(), 1.0, &mut ids)
            .unwrap();
        assert!(addrs(&again).contains(&"/lane_set".to_string()));
        let off = playback.turn_metronome(&mut ids).unwrap();
        assert_eq!(addrs(&off)[0], "/lane_free");
    }

    /// **The boxes over sequences play from one lane in the tracks' group**,
    /// made the first time there are notes and sent its data after that; a
    /// close frees it.
    #[test]
    fn the_notes_are_a_lane_in_the_tracks_group() {
        let mut playback = MultitrackPlayback::new(Endpoint::default());
        let mut ids = spaces();
        playback
            .sync(&multitrack(), 48_000.0, &HashMap::new(), 1.0, &mut ids)
            .unwrap();
        assert!(
            playback
                .notes(Placement::default(), &mut ids)
                .unwrap()
                .is_empty(),
            "no notes, no lane"
        );
        let note = crate::notes_playback::Placed {
            start: 1.0,
            end: 1.5,
            keys: serde_json::from_value(json!({"midinote": 60})).unwrap(),
            id: String::new(),
            scope: String::new(),
            curves: Vec::new(),
        };
        let placement = Placement {
            events: vec![note],
            curves: Vec::new(),
        };
        let steps = playback.notes(placement.clone(), &mut ids).unwrap();
        assert_eq!(addrs(&steps), ["/lane_new", "/lane_set"]);
        let group = playback.applier.node(crate::instance::TRACKS).unwrap();
        let around = playback.applier.node(crate::instance::TRANSPORT).unwrap();
        let Step::Send(made) = &steps[0] else {
            panic!("a send");
        };
        assert_eq!(
            made.args,
            vec![
                OscType::Int(playback.transport().unwrap()),
                OscType::Int(group),
                OscType::Int(around)
            ],
            "named by the tracks' group, its notes made where a stop does not freeze them"
        );
        let again = playback.notes(placement.clone(), &mut ids).unwrap();
        assert!(again.is_empty(), "made once, and given once");
        let closed = addrs(&playback.close(&mut ids).unwrap());
        assert_eq!(
            closed[..3],
            ["/transport_loop", "/transport_end", "/lane_free"],
            "the transport's marks cleared, then the lane freed"
        );
    }

    /// **A box of notes sounds into its track.** The notes say which box they
    /// are of; the box becomes a clip of its track over a bus of its own, the
    /// lane's notes are made in the voices' group before the tracks', and
    /// each note's `out` is its box's bus -- whatever its own keys said. A
    /// note of no box is left as it was.
    #[test]
    fn a_box_s_notes_sound_into_its_track() {
        let mut playback = MultitrackPlayback::new(Endpoint::default());
        let mut ids = spaces();
        let multitrack = ending_at(4.0);
        playback
            .sync(&multitrack, 48_000.0, &HashMap::new(), 1.0, &mut ids)
            .unwrap();
        let note = |scope: &str, keys: Value| crate::notes_playback::Placed {
            start: 1.0,
            end: 1.5,
            keys: serde_json::from_value(keys).unwrap(),
            id: String::new(),
            scope: scope.into(),
            curves: Vec::new(),
        };
        let placement = Placement {
            events: vec![
                note("20", json!({"midinote": 60, "out": 0})),
                note("", json!({"midinote": 62})),
            ],
            curves: Vec::new(),
        };
        let steps = playback.notes(placement.clone(), &mut ids).unwrap();
        let (bus, _) = playback
            .applier
            .bus(&crate::instance::voice_bus_handle(20))
            .expect("the box has a bus");
        let voices = playback
            .applier
            .node(crate::instance::VOICES)
            .expect("the voices' group");
        let slot = steps
            .iter()
            .find_map(|step| match step {
                Step::Send(m)
                    if m.addr == "/graph_addSlot"
                        && m.args.get(1)
                            == Some(&OscType::String(
                                clausters_core::graphs::mixer::VOICE_SLOT.into(),
                            )) =>
                {
                    Some(m.args.clone())
                }
                _ => None,
            })
            .expect("the box is a slot of its track");
        let track = playback.applier.node("track:10").unwrap();
        assert_eq!(slot[0], OscType::Int(track));
        assert!(
            slot.windows(2)
                .any(|pair| pair == [OscType::String("in0".into()), OscType::Float(bus as f32)]),
            "over its bus: {slot:?}"
        );
        let made = steps
            .iter()
            .find_map(|step| match step {
                Step::Send(m) if m.addr == "/lane_new" => Some(m.args.clone()),
                _ => None,
            })
            .expect("the lane");
        assert_eq!(
            made[2],
            OscType::Int(voices),
            "its notes are made before the tracks"
        );
        let data: Value = steps
            .iter()
            .find_map(|step| match step {
                Step::Send(m) if m.addr == "/lane_set" => match &m.args[1] {
                    OscType::String(data) => serde_json::from_str(data).ok(),
                    _ => None,
                },
                _ => None,
            })
            .expect("the lane's data");
        let notes = data["notes"].as_array().unwrap();
        assert_eq!(
            notes[0][3]["out"],
            json!(f64::from(bus)),
            "the box's note sounds into the box, not where its key said"
        );
        let of_its_track = playback.applier.node("voices:10").unwrap();
        assert_eq!(
            notes[0][2],
            json!({"def": "default", "group": of_its_track}),
            "made in its track's group, which runs beside the others'"
        );
        assert!(
            notes[1][3].get("out").is_none(),
            "a note of no box is left alone"
        );

        // The same notes again: nothing of the box is made twice.
        let again = playback.notes(placement.clone(), &mut ids).unwrap();
        assert!(again.is_empty());
        // And a sync after it plans the box itself.
        let synced = playback
            .sync(&multitrack, 48_000.0, &HashMap::new(), 1.0, &mut ids)
            .unwrap();
        assert!(
            !addrs(&synced).iter().any(|a| a == "/node_free"),
            "the box stays: {synced:?}"
        );

        // No notes: the box is no clip any more, and its bus is given back.
        let cleared = playback.notes(Placement::default(), &mut ids).unwrap();
        assert!(addrs(&cleared).iter().any(|a| a == "/node_free"));
        assert!(
            playback
                .applier
                .bus(&crate::instance::voice_bus_handle(20))
                .is_none()
        );
    }

    /// **Each multitrack plays on a transport of its own**, taken when it is
    /// first made: two of them on one server never move each other, and
    /// neither is the transport addressed by number. A clear keeps it for
    /// the next file; a close gives it back.
    #[test]
    fn each_multitrack_takes_a_transport_of_its_own() {
        let mut ids = spaces();
        let mut first = MultitrackPlayback::new(Endpoint::default());
        let mut second = MultitrackPlayback::new(Endpoint::default());
        assert_eq!(first.transport(), None, "none before it is made");
        first
            .sync(&multitrack(), 48_000.0, &HashMap::new(), 1.0, &mut ids)
            .unwrap();
        second
            .sync(&multitrack(), 48_000.0, &HashMap::new(), 1.0, &mut ids)
            .unwrap();
        let (a, b) = (first.transport().unwrap(), second.transport().unwrap());
        assert_ne!(a, b);
        assert!(a > 0 && b > 0, "transport 0 is the one addressed by number");
        first.clear(&mut ids).unwrap();
        assert_eq!(first.transport(), Some(a), "kept for the next file");
        first.close(&mut ids).unwrap();
        assert_eq!(first.transport(), None);
        let free: Vec<i64> = std::iter::from_fn(|| {
            ids.alloc(clausters_core::wire::ids::Space::Transports, 1)
                .ok()
        })
        .collect();
        assert!(free.contains(&i64::from(a)), "given back");
        assert!(!free.contains(&i64::from(b)), "still the second's");
    }

    /// The JSON doors answer steps with 64-bit samples, and an error for what
    /// is not a multitrack.
    #[test]
    fn the_json_doors_answer_steps_or_an_error() {
        let mut playback = MultitrackPlayback::new(Endpoint::default());
        let transport = playback.alloc_transport(&mut spaces()).unwrap();
        let answer: Value =
            serde_json::from_str(&answer_json(Ok(playback.locate(48_000)))).unwrap();
        assert_eq!(
            answer["steps"][0]["send"]["args"][0],
            json!({"i": transport})
        );
        assert_eq!(answer["steps"][0]["send"]["args"][1], json!({"h": 48_000}));
        let refused: Value = serde_json::from_str(&sync_json(
            &mut playback,
            "no",
            48_000.0,
            "{}",
            1.0,
            &mut spaces(),
        ))
        .unwrap();
        assert!(refused["error"].is_string());
        assert_eq!(meters_json(&playback), "[]");
    }
}
