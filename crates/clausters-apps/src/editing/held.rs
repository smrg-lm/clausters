//! **An engine the application holds**: what an editing application's
//! members ask of the engine embedded in its own process.
//!
//! A member plays through its playback, which carries its ops out in a
//! [`Medium`]: an engine the application holds builds the engine's commands
//! at once. The take is the other half: the application reads its takes
//! itself and the engine plays what it is handed, so a member gives the
//! engine each **reader**'s take as it holds it -- its tree of parts, shared,
//! and the files they read ([`HeldTake`], `crate::takes`) -- and plays the buffers the engine
//! answers, one per channel. A reader is what the member names it by: an
//! audio editor's file, a multitrack's track. Handing a take over again
//! after an edit is a reference.

use clausters_core::timing::tempomap::TempoMap;
use clausters_core::wire::ids::IdSpaces;

use crate::editing::MemberId;
use crate::takes::HeldTake;
use clausters_editing::apply::Medium;

/// **A plugin's own editor moved one of its parameters**, as the engine
/// tells it (`/plugin_edit`): where the node is, the parameter by its
/// native id (the control `param:<id>`), what the hand did (`begin`,
/// `parameter`, `end`, `modulation`) and the value, in the plugin's own
/// units; or a step of the history asked for there (`undo`, `redo`), which
/// is no parameter's.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginEdit {
    /// The plugin's node, then the groups it is in, nearest first: the
    /// node a holder made for it (an effect's slot) is among them.
    pub within: Vec<i32>,
    /// The parameter's native id.
    pub param: i64,
    /// `begin`, `parameter`, `end`, `modulation`, `undo` or `redo`.
    pub action: String,
    /// The value; zero for a gesture's `begin` and `end`.
    pub value: f64,
}

/// **What came in at the MIDI input of a recording under way**, in samples
/// from its start: before it, what is held as it starts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Came {
    /// Where the transport is.
    pub now: i64,
    /// The messages, in the order they came.
    pub messages: Vec<(i64, [u8; 3])>,
}

/// **What the engine told of its plugins since it was last asked.**
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PluginNews {
    /// What their own editors moved.
    pub edits: Vec<PluginEdit>,
    /// Why an editor asked for did not open.
    pub refusals: Vec<String>,
    /// **The ones that failed while they played**, each silent since: its
    /// node and the groups it is in, as an edit's, and why.
    pub faults: Vec<(Vec<i32>, String)>,
}

/// **The takes an engine could not read**, and why: said once a window, and
/// again only where the reason is another or the take was read in between.
#[derive(Debug, Default)]
pub(super) struct Untaken {
    why: std::collections::BTreeMap<(MemberId, u64), String>,
    unsaid: Vec<(MemberId, String)>,
}

impl Untaken {
    /// Take `reader` of `member` was `taken`, or was not.
    pub(super) fn note<T>(&mut self, member: MemberId, reader: u64, taken: &Result<T, String>) {
        let Err(why) = taken else {
            self.why.remove(&(member, reader));
            return;
        };
        let known = (self.why.iter()).any(|((of, _), held)| *of == member && held == why);
        if !known {
            self.unsaid
                .push((member, format!("a take is not heard: {why}")));
        }
        self.why.insert((member, reader), why.clone());
    }

    pub(super) fn said(&mut self) -> Vec<(MemberId, String)> {
        std::mem::take(&mut self.unsaid)
    }
}

/// **What an engine the application holds gives its members.**
pub trait HeldEngine: std::fmt::Debug + Send {
    /// A medium for one playback's ops, over this engine.
    fn medium(&mut self) -> Box<dyn Medium + Send>;
    /// The engine's sample rate.
    fn rate(&self) -> f64;
    /// **How many outputs it plays through**: its device's width, which a
    /// master wider than it is folded down to. `None` on an engine that
    /// cannot say, which plays every channel of the master as it is.
    fn outputs(&self) -> Option<usize> {
        None
    }
    /// **The take of member `member`'s `take.reader` is `take` now**: read
    /// from here on, faded into where a reader plays it. Answers the buffers
    /// its channels' readers play, one per channel, allocated from `ids` the
    /// first time.
    ///
    /// A reader is named by its member and the member's own name for it:
    /// two windows each number their files from one, and keyed by the file
    /// alone the second window's take was read into the first's buffers.
    fn take(
        &mut self,
        member: MemberId,
        take: &HeldTake,
        ids: &mut IdSpaces,
    ) -> Result<Vec<i32>, String>;
    /// **What the engine is asked from here on lands on one sample**, once
    /// [`Self::send_gathered`] sends it: a take read at another speed and the
    /// transport that counts it by.
    fn gather(&mut self) {}
    /// Sends what was gathered.
    fn send_gathered(&mut self) {}
    /// The revision the engine reads of member `member`'s `reader`, if it
    /// reads it at all.
    fn revision(&self, member: MemberId, reader: u64) -> Option<u64>;
    /// Member `member`'s `reader` is gone: its reading stops and its buffers
    /// go back to `ids`.
    fn close(&mut self, member: MemberId, reader: u64, ids: &mut IdSpaces);
    /// **Member `member` is gone**: every reading of its stops, as
    /// [`Self::close`] stops one.
    fn close_member(&mut self, member: MemberId, ids: &mut IdSpaces);
    /// Whether `transport` rolls, as the engine says now.
    fn rolling(&self, transport: i32) -> bool;
    /// **Where `transport` is**, in its samples; `None` on an engine that
    /// cannot tell.
    fn position(&self, _transport: i32) -> Option<u64> {
        None
    }
    /// **How many inputs the engine has**, or why it has none. A machine's are
    /// open from the start; a page's are a person's to allow, who is asked for
    /// them here, when a track is to be recorded or heard and not before.
    fn open_input(&mut self) -> Result<usize, String> {
        Err("the engine has no input to record".into())
    }
    /// How many inputs are open: none until [`Self::open_input`].
    fn inputs(&self) -> usize {
        0
    }
    /// **How late what is played along with the engine is read**, in its
    /// samples: out through its device and back in through its input. None
    /// where a device does not say.
    fn round_trip(&self) -> u64 {
        0
    }
    /// The part of [`Self::round_trip`] the effects that play add, which
    /// changes with what they are set to.
    fn late(&self) -> u64 {
        0
    }
    /// **The event bus what comes in at the MIDI input `only` names is
    /// written on**, or at every one for none, for the node that reads it to
    /// play, taken from `ids` the first time. An engine no input reaches has
    /// none.
    fn midi_bus(&mut self, _ids: &mut IdSpaces, _only: Option<&str>) -> Option<i32> {
        None
    }
    /// **Records the MIDI that comes in** at the input `only` names, or at
    /// every one, while `transport` rolls, from the first time it is at sample
    /// `at`, and answers the recording's number.
    fn record_midi(
        &mut self,
        _transport: i32,
        _at: u64,
        _only: Option<String>,
    ) -> Result<i64, String> {
        Err("the engine has no MIDI input to record".into())
    }
    /// **Recording `id` ended, as a Standard MIDI File**, each message at the
    /// place of the timeline that was heard as it was played: the beats
    /// counted by `tempo` from the file's start, and the recording begun
    /// `lead` samples into it.
    fn recorded_midi(
        &mut self,
        _id: i64,
        _tempo: &TempoMap,
        _lead: u64,
    ) -> Result<Vec<u8>, String> {
        Err("the engine has no MIDI input to record".into())
    }
    /// **What recording `id` took since its `n`th message**, for a view of
    /// what is being played: nothing until it has started.
    fn midi_since(&self, _id: i64, _n: usize) -> Option<Came> {
        None
    }
    /// Recording `id` ended and thrown away, if it is there.
    fn drop_midi(&mut self, _id: i64) {}
    /// The samples the engine has processed since it began.
    fn clock(&self) -> u64 {
        0
    }
    /// **The defs the last play of `transport` named and nobody has**, told
    /// once: their notes are silent. None on an engine that cannot tell.
    fn unfound(&mut self, _transport: i32) -> Vec<String> {
        Vec::new()
    }
    /// How many times the engine's node tree has changed: equal to an
    /// earlier reading, no node has come or gone since.
    fn tree_revision(&self) -> u64;
    /// **A stamp of the defs it holds**: equal to an earlier one, no def has
    /// come, gone or been sent again since. An engine that cannot say
    /// answers always the same, and a catalog then follows nothing.
    fn def_stamp(&self) -> u64 {
        0
    }
    /// **Makes the plugin def `name` from `reference`**, as `/def_send
    /// plugin` does: the def lands later, and [`Self::def_stamp`] says
    /// when. An engine that hosts no plugins does nothing.
    fn make_plugin_def(
        &mut self,
        name: &str,
        reference: &clausters_core::graphs::plugin_catalog::PluginReference,
    ) {
        let _ = (name, reference);
    }
    /// **Opens or raises the native editor of the plugin node `node`**, on
    /// the machine the engine runs on, or says why it cannot. An engine that
    /// hosts no plugins opens none.
    fn open_plugin_editor(&mut self, node: i32) -> Result<(), String> {
        let _ = node;
        Err("this engine hosts no plugin, so it opens no plugin's editor".into())
    }
    /// **The state plugin node `node` is in now**, opaque, as its plugin
    /// saves it: what a save of the document keeps of it. `node` may be a
    /// group the plugin is in. Refused on an engine that hosts no plugins.
    fn plugin_state(&mut self, _node: i32) -> Result<Vec<u8>, String> {
        Err("this engine hosts no plugins".into())
    }
    /// **Plugin node `node` put in `state`**, as its plugin loads it: what
    /// the document kept of it, given back to the node that plays it. The
    /// `values` the document has of its controls stand over what the state
    /// holds of them, but for one a bus drives: the state is what the
    /// controls do not say. Answers whether a plugin was there to take it:
    /// never on an engine that hosts no plugins.
    fn load_plugin_state(
        &mut self,
        _node: i32,
        _state: &[u8],
        _values: &std::collections::BTreeMap<String, f64>,
    ) -> bool {
        false
    }
    /// **What it was told of its plugins since it was last asked**, in the
    /// order told. None on an engine that hosts no plugins.
    fn plugin_news(&mut self) -> PluginNews {
        PluginNews::default()
    }
    /// What a client freed has been looked at: every playback that lost a
    /// node has made it again.
    fn settle_freed(&mut self);
    /// Control bus `bus` as the engine left it last: what a meter it plays
    /// through reads.
    fn control(&self, bus: usize) -> f32;
    /// **How many samples its readers played as silence** for want of a
    /// frame read in time, since it opened: a dropout, counted.
    fn starved(&self) -> u64;
    /// **The defs the engine holds, as a catalog reads them**: each one's
    /// entry (`clausters_core::graphs::plugin_catalog::DefEntry::to_entry`,
    /// its kind, its tags, its width) with its `controls` described as
    /// `/def_query` reports them. What a hand inserts an effect from, and
    /// what a chain is fitted to its bus with. None on an engine that holds
    /// no def store.
    fn defs(&self) -> Vec<serde_json::Value> {
        Vec::new()
    }
    /// **The presets kept beside its defs**, by def: every one the data
    /// folders hold. None on an engine that keeps no store.
    fn presets(&self) -> clausters_document::multitrack::presets::ByDef {
        Default::default()
    }
    /// **`preset` kept beside its defs**, in place of the one of its name,
    /// which moves [`Self::def_stamp`]: what lists the defs lists them. Or
    /// why it was not.
    fn keep_preset(
        &mut self,
        preset: &clausters_document::multitrack::presets::Preset,
    ) -> Result<(), String> {
        let _ = preset;
        Err("this engine keeps no data folder, so it keeps no preset".into())
    }
    /// **The defs `names` looked up again in the store the engine keeps
    /// them in**, or every def it holds with none: one another program kept
    /// since is read, as a play reads the defs its notes name. Nothing on an
    /// engine that keeps no store.
    fn read_defs(&mut self, _names: Option<&[String]>) {}
    /// **The `/def_send`s a render of what plays `names` carries**, from
    /// the store the engine keeps its defs in, and the names it holds no
    /// record of. None on an engine that keeps no store.
    fn def_sends(
        &self,
        names: &[String],
    ) -> (Vec<clausters_core::wire::osc::OscMessage>, Vec<String>) {
        (Vec::new(), names.to_vec())
    }
}
