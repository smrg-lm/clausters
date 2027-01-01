//! **The mixer of the multitrack, under its tracks** (View > Mixer): a strip
//! per track in columns, and the master's, over the same document the
//! headers draw; the routing as a grid of sources against destinations; and
//! the verbs a script and the Track menu call over buses, outputs, inputs,
//! sends, folders and the solo.
//!
//! **A strip is the track's own state, never a copy**: its input, its
//! inserts, its sends at their taps, its pan, its fader, its meter, its
//! mute, its solo and its solo safe, its output and its name. Every change
//! is one edit of the document (`SetTracks`, `SetBuses`, `SetMaster`), so a
//! fader moved here is the header's fader moved, in every window over the
//! multitrack. What the panel shows (its page, the routing grid) and the
//! solo's mode are the window's and enter no history.
//!
//! **Every strip is the same lines whatever its track holds**: its input, its
//! effects and its sends are an icon each, which says how many there are, and
//! open one at a time over the strip's pan and fader ([`Section`]), as a page
//! of the same place. A long chain scrolls in it, so what a track holds makes
//! no strip taller.

use super::comment::COMMENT_TRACK_VERB;
use super::parameters::{SAFE, SOLO};
use super::tracks_panel::{
    HIDE_TRACKS_VERB, HOLD_TRACKS_VERB, MOVE_TRACKS_VERB, SHOW_EVERY_TRACK_VERB,
};
use super::*;
use crate::effects::{COPY_EFFECT, EFFECTS, INSTRUMENTS, PASTE_EFFECT_VERB, REPLACE_EFFECT};
use clausters_core::graphs::mixer::{GAIN, MAX_CHANNELS, MUTE, PAN, ports::strip_port};
use clausters_document::NodeId;
use clausters_document::multitrack::parameters::Parameter;
use clausters_document::multitrack::picture::{self, bus_label};
use clausters_document::multitrack::routing::{self, mint_send};

use super::sums::{FOLDER_VIEW_VERB, MEASURE_SUM_VERB};
use clausters_document::multitrack::{Bus, ChainOwner, Feed, Output, Send, Tap, Track};

/// The mixer, View > Mixer.
pub const MIXER_PANEL: &str = "mixer";

/// The routing grid, View > Routing.
pub const ROUTING_PANEL: &str = "routing";

/// The links, View > Links.
pub const LINKS_PANEL: &str = "links";

/// The verb that makes a solo exclusive: a track soloed lets go of every
/// other solo.
pub const SOLO_EXCLUSIVE_VERB: &str = "solo_exclusive";

/// **The verb that folds a folder**, or unfolds it: the tracks it holds
/// hidden from the stack, which is the window's state and no edit. A
/// script names the folder (`track`) and may say which (`folded`); with no
/// folder named, every folder is folded where any is open, and unfolded
/// where all are folded.
pub const FOLD_VERB: &str = "fold";

/// **The verb that makes a track beside another**, at its level
/// (`beside`, `below`): a track's menu's *New Track Above* and *Below*. The
/// Track menu's own *Add track* is the multitrack's, after the track held.
pub const ADD_TRACK_VERB: &str = "add_track";

/// **The verb that makes a track of notes**, placed as [`ADD_TRACK_VERB`]'s
/// or, with no track named, under them all: one with the instrument every
/// server has, so it records what is played at the MIDI input and not the
/// sound card. Another instrument is chosen in its chain.
pub const ADD_NOTES_TRACK_VERB: &str = "add_notes_track";

/// **The verb that names a track** (`track`, `name`): a header's name typed
/// over. An empty name gives it its kind's default, `Track N`, `Group N` or
/// `Folder N`.
pub const RENAME_TRACK_VERB: &str = "rename_track";

/// **The verb that makes a group**: a track that holds the tracks named
/// (`tracks`) or held, or none, and sums them through a bus of its own.
pub const MAKE_GROUP_VERB: &str = "make_group";

/// **The verb that makes a folder**: a group that does not sum, which only
/// holds the tracks named or held.
pub const MAKE_FOLDER_VERB: &str = "make_folder";

/// **The verb that puts tracks in a folder**, or takes them out of the one
/// that holds each when no folder is named: the tracks named (`tracks`), or
/// those the hand holds.
pub const SET_FOLDER_VERB: &str = "set_folder";

/// **The verb that turns a folder's sum on or off** (`sum`, the other state
/// when none is given): on, the folder is fed by a bus of its own and takes
/// the output of each track it holds that names none; off, it only holds
/// them, and has no strip.
pub const FOLDER_SUM_VERB: &str = "folder_sum";

/// **The mixer's verbs**, by name: the solo's mode chosen, the folders folded, and each edit of the routing, of
/// where a strip is metered and of the master's width, which a script names
/// with its numbers in one object (`track`, `bus`, `to`, `send`, `tap`, `level`, `pan`, `muted`,
/// `safe`, `tracks`, `channels`, `name`, `folded`, `folder`, `sum`, `view`, `before`, `hidden`,
/// `comment`).
pub const MIXER_VERBS: &[&str] = &[
    SOLO_EXCLUSIVE_VERB,
    "add_bus",
    "set_output",
    "set_input",
    "add_send",
    "set_send",
    "remove_send",
    NEW_BUS_VERB,
    ADD_TRACK_VERB,
    ADD_NOTES_TRACK_VERB,
    RENAME_TRACK_VERB,
    COMMENT_TRACK_VERB,
    MAKE_GROUP_VERB,
    MAKE_FOLDER_VERB,
    SET_FOLDER_VERB,
    FOLDER_SUM_VERB,
    FOLD_VERB,
    FOLDER_VIEW_VERB,
    MEASURE_SUM_VERB,
    HOLD_TRACKS_VERB,
    MOVE_TRACKS_VERB,
    HIDE_TRACKS_VERB,
    SHOW_EVERY_TRACK_VERB,
    "solo_safe",
    "set_meter_tap",
    "set_master_width",
    STRIP_SECTION_VERB,
];

/// **The verb that opens a section of a strip**, or closes it: its input,
/// its effects or its sends, over the strip's pan and fader, which is the
/// window's state and no edit. A script names the strip (`owner`, a track's
/// or the master's) and the `section`; with none, the strip shows its fader
/// again.
pub const STRIP_SECTION_VERB: &str = "strip_section";

/// **A section of a strip**, behind an icon of its first line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Section {
    /// What the track is fed by, and what plays its notes.
    Input,
    /// Its chain.
    Effects,
    /// Its sends.
    Sends,
}

impl Section {
    /// In the order of their icons, which is their pages' after the fader's.
    const ALL: [Section; 3] = [Section::Input, Section::Effects, Section::Sends];

    /// Its word, in a verb's object and in its widgets' names.
    const fn word(self) -> &'static str {
        match self {
            Section::Input => "input",
            Section::Effects => "effects",
            Section::Sends => "sends",
        }
    }

    const fn title(self) -> &'static str {
        match self {
            Section::Input => "Input",
            Section::Effects => "Effects",
            Section::Sends => "Sends",
        }
    }

    /// The page of its strip it is.
    fn page(self) -> usize {
        1 + Section::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }

    /// The section the part `kind` of a strip (`icon`, `card`, `close`) is of.
    fn of(part: &str, kind: &str) -> Option<Self> {
        let word = part.strip_prefix(kind)?.strip_prefix('_')?;
        Section::ALL.into_iter().find(|s| s.word() == word)
    }

    /// The name of its widget `kind` in the strip `who`.
    fn widget(self, who: &str, kind: &str) -> String {
        format!("{PREFIX}:{who}:{kind}_{}", self.word())
    }
}

/// The tracks one page of the mixer shows.
pub const STRIPS: usize = 16;

/// The sends a strip's card lists.
pub const SENDS: usize = 16;

/// The effects a strip's card lists, a slot each, scrolled; the last one says
/// how many more the chain has.
pub const EFFECT_SLOTS: usize = 16;

/// The destinations the routing grid shows: the master and the buses.
pub const DESTINATIONS: usize = 9;

/// The loudness readings' scale, in LUFS.
const LUFS: (f64, f64) = (-70.0, 0.0);
/// The loudness range's scale, in LU: a range past it is a programme made of
/// parts to be measured apart.
const LU: (f64, f64) = (0.0, 20.0);
/// **The master's loudness**, in the order of its buses
/// (`clausters_core::graphs::mixer::LOUDNESS_PORTS`): the widget's part of the
/// name, its caption, what it reads and its scale, each a number of its own,
/// named as EBU Tech 3341 and 3342 name them.
const LOUDNESS: [(&str, &str, &str, (f64, f64)); 4] = [
    (
        "momentary",
        "M",
        "Momentary loudness in LUFS, the last 400 ms",
        LUFS,
    ),
    (
        "short_term",
        "S",
        "Short-term loudness in LUFS, the last 3 s",
        LUFS,
    ),
    (
        "integrated",
        "I",
        "Integrated loudness in LUFS, since playback started",
        LUFS,
    ),
    (
        "range",
        "LRA",
        "Loudness range in LU, since playback started",
        LU,
    ),
];

/// **How a loudness is coloured**, in LUFS: under EBU R 128's programme
/// loudness (-23) low, from it to 5 LU over it the middle, louder the top.
const LUFS_ZONES: [(f64, &str); 3] = [
    (-70.0, "meter_low"),
    (-23.0, "meter_mid"),
    (-18.0, "meter_high"),
];

/// The least a strip's fader and meter stand: they take what the panel has.
const FADER_HEIGHT: &str = "fader_min_h";

/// What the parts of a strip stand on, a role of the theme.
const GROUND: &str = "field";

const PREFIX: &str = "mx";
const PAGE: &str = "mx:page";
/// **The verb that makes a bus from a send**, also the send menu's entry.
pub const NEW_BUS_VERB: &str = "new_bus";
/// A send menu's entry for a bus there is: this, then the bus's index.
const SEND_TO: &str = "send_to:";
/// What the entry that sends to a bus not made yet says in place of a bus's
/// place in the list: a word of the strip's own, since a verb of the window's
/// in a button's list is performed on the window.
const TO_NEW: &str = "new";
const MASTER: &str = "mx:m";

/// **What a master of each width is called**, by its width less one: the
/// layouts the downmix table names (`ChannelMatrix::downmix`).
const WIDTHS: [&str; clausters_core::graphs::mixer::MAX_TRACK_CHANNELS] = [
    "Mono",
    "Stereo",
    "3.0",
    "Quad",
    "5.0",
    "5.1",
    "7 channels",
    "7.1",
];

/// What a tap is called, in its order, and as a strip has room to say it.
const TAPS: [(&str, &str, Tap); 3] = [
    ("Pre effects", "Pre FX", Tap::PreEffects),
    ("Pre fader", "Pre", Tap::PreFader),
    ("Post fader", "Post", Tap::PostFader),
];

/// A menu's entry for a tap: this, then its place in [`TAPS`].
const TAP: &str = "tap:";
/// A send's menu's entry that takes the send away.
const SEND_REMOVE: &str = "send_remove";
/// The sends' menu's entry that takes every one away.
const SENDS_REMOVE: &str = "sends_remove";
/// The input's menu's entry for what feeds the track: this, then its place
/// in the input's choice.
const INPUT_TO: &str = "input_to:";
/// The input's menu's entry that shows what plays the track's notes.
const INPUT_INSTRUMENT: &str = "input_instrument";
/// The effects' menu's entries: the chain shown, where one is added, and
/// all of it bypassed.
const FX_ADD: &str = "fx_add";
const FX_BYPASS: &str = "fx_bypass";
/// An effect's menu's entries.
const EFFECT_SHOW: &str = "effect_show";
const EFFECT_BYPASS: &str = "effect_bypass";
const EFFECT_REMOVE: &str = "effect_remove";
/// The entry that shows an effect with the browser over what may replace it.
const EFFECT_REPLACE: &str = "effect_replace";

/// The parts of a strip, by the name its widget ends in.
const PARTS: &[&str] = &[
    "name",
    "input",
    "instrument",
    "fx",
    "send",
    "pan",
    "level",
    "db",
    "meter",
    "point",
    "mute",
    "solo",
    "safe",
    "output",
    PAGES,
];

/// The part of a strip that shows its fader or one of its sections.
const PAGES: &str = "pages";

/// **What a band shows**: `children` in a column, as wide as they are.
fn page(children: Vec<Value>) -> Value {
    json!({"type": "layout", "flow": "col", "margin": 0, "gap": "gap_sm", "hug": true,
        "children": children})
}

fn strip_name(n: usize, part: &str) -> String {
    format!("{PREFIX}:{n}:{part}")
}

fn send_name(n: usize, k: usize) -> String {
    format!("{PREFIX}:{n}:s{k}")
}

fn tap_name(n: usize, k: usize) -> String {
    format!("{PREFIX}:{n}:t{k}")
}

fn effect_name(who: &str, k: usize) -> String {
    format!("{PREFIX}:{who}:e{k}")
}

/// **The taps as a menu's entries**, the one at `chosen` checked.
fn taps(chosen: usize) -> Vec<Value> {
    let entry = |(i, (name, ..)): (usize, &(&str, &str, Tap))| json!({"label": name, "verb": format!("{TAP}{i}"), "checked": i == chosen, "group": "tap"});
    TAPS.iter().enumerate().map(entry).collect()
}

/// The tap an entry of [`taps`] names.
fn tap_of(entry: &str) -> Option<Tap> {
    let at: usize = entry.strip_prefix(TAP)?.parse().ok()?;
    Some(TAPS.get(at)?.2)
}

/// The widgets of the sections `sections` of the strip `who`.
fn section_names<'a>(who: &'a str, sections: &'a [Section]) -> impl Iterator<Item = String> + 'a {
    sections
        .iter()
        .flat_map(move |s| ["icon", "menu", "card", "close"].map(|kind| s.widget(who, kind)))
}

fn cell_name(n: usize, c: usize) -> String {
    format!("{PREFIX}:r{n}:{c}")
}

/// **Every widget of the mixer, by name**, for the holder to number with
/// its dialogs.
#[must_use]
pub fn mixer_names() -> Vec<String> {
    let mut names = vec![PAGE.to_string()];
    names.extend(super::links_panel::names());
    for part in ["fx", "width", "pan", "level", "db", "meter", PAGES]
        .into_iter()
        .chain(LOUDNESS.map(|(part, ..)| part))
    {
        names.push(format!("{MASTER}:{part}"));
    }
    names.extend((0..EFFECT_SLOTS).map(|k| effect_name("m", k)));
    names.extend(section_names("m", &[Section::Effects]));
    for n in 0..STRIPS {
        names.extend(PARTS.iter().map(|part| strip_name(n, part)));
        names.extend(section_names(&n.to_string(), &Section::ALL));
        for k in 0..SENDS {
            names.push(send_name(n, k));
            names.push(tap_name(n, k));
        }
        names.extend((0..EFFECT_SLOTS).map(|k| effect_name(&n.to_string(), k)));
        names.extend((0..DESTINATIONS).map(|c| cell_name(n, c)));
    }
    names
}

/// **What a mixer's verb is handed by a script**, beside its name.
#[derive(Debug, Clone, Default, serde::Deserialize)]
struct Args {
    /// The track, by id.
    #[serde(default)]
    track: Option<u64>,
    /// Where an output goes: a bus by id, `"master"`, `"none"`, or `null`,
    /// its parent; or the bus an input reads, `null` being the track's
    /// regions.
    #[serde(default)]
    bus: Output,
    /// The bus a send writes.
    #[serde(default)]
    to: Option<u64>,
    /// A send, by its id in its track.
    #[serde(default)]
    send: Option<u64>,
    /// A send's tap: `pre_effects`, `pre_fader`, `post_fader`.
    #[serde(default)]
    tap: Option<Tap>,
    /// A send's level.
    #[serde(default)]
    level: Option<f64>,
    /// A send's pan.
    #[serde(default)]
    pan: Option<f64>,
    /// A send muted.
    #[serde(default)]
    muted: Option<bool>,
    /// A track solo safe; the other state when none is given.
    #[serde(default)]
    safe: Option<bool>,
    /// The tracks a folder is made over, or put in a folder or taken out.
    #[serde(default)]
    tracks: Option<Vec<u64>>,
    /// The folder tracks are put in; `null` takes them out.
    #[serde(default)]
    folder: Option<u64>,
    /// A folder's sum on or off; the other state when none is given.
    #[serde(default)]
    sum: Option<bool>,
    /// A new bus's width.
    #[serde(default)]
    channels: Option<usize>,
    /// A new bus's, link's or folder's name.
    #[serde(default)]
    name: Option<String>,
    /// What is written about a track; none, or an empty text, for nothing.
    #[serde(default)]
    comment: Option<String>,
    /// A folder folded; the other state when none is given.
    #[serde(default)]
    folded: Option<bool>,
    /// What a folder's row shows; the other view when none is given.
    #[serde(default)]
    view: Option<FolderView>,
    /// The track others are put before; `null` puts them after every one.
    #[serde(default)]
    before: Option<u64>,
    /// Tracks hidden; the other state when none is given.
    #[serde(default)]
    hidden: Option<bool>,
    /// The track a new track, group or folder is made beside, at its level
    /// ([`routing::place_beside`]); with none, where the verb puts it
    /// otherwise.
    #[serde(default)]
    beside: Option<u64>,
    /// Below `beside` (and what it holds) rather than above it.
    #[serde(default)]
    below: Option<bool>,
    /// The strip a section is opened in: a track's, or the master's.
    #[serde(default)]
    owner: Option<ChainOwner>,
    /// The section opened; `null` shows the strip's fader.
    #[serde(default)]
    section: Option<Section>,
}

/// The tracks a verb names, when it names any.
fn named(args: &Args) -> Option<Vec<NodeId>> {
    let ids = args.tracks.as_ref()?;
    Some(ids.iter().copied().map(NodeId).collect())
}

/// One widget of the mixer: its name, its type and its props.
pub(super) type Shown = (String, &'static str, Map<String, Value>);

/// What the mixer's widgets are made from: each track of the page with the
/// sends and the effects its strip shows and whether it has an instrument's
/// row, the master's effects, how many buses there are, and the links' VCAs.
type Layout = (
    Vec<(u64, bool, Vec<u64>, Vec<u64>)>,
    Vec<u64>,
    usize,
    Vec<Option<NodeId>>,
);

/// A strip's switch: its part, its words, its tip and the port of the track
/// it shows.
type Switch = (&'static str, &'static str, &'static str, &'static str);

/// **A strip's switches**, in the order they stand; a VCA's has the first two.
const SWITCHES: [Switch; 3] = [
    ("mute", "M", "Mute", MUTE),
    ("solo", "S", "Solo", SOLO),
    ("safe", "", "Solo safe", SAFE),
];

/// **How a switch of a strip looks**: a box with an edge, filled while it is
/// on with the color of what it does.
fn switch_look(part: &str) -> Vec<(&'static str, Value)> {
    let mut look = vec![
        ("view", json!("button")),
        ("variant", json!("outline")),
        ("text_size", json!("caption_scale")),
    ];
    match part {
        "mute" => look.push(("lit", json!("mute"))),
        "solo" => look.push(("lit", json!("solo"))),
        _ => look.extend([("lit", json!("text")), ("icon", json!("shield"))]),
    }
    look
}

pub(super) fn props(pairs: &[(&str, Value)]) -> Map<String, Value> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), v.clone()))
        .collect()
}

pub(super) fn bus_labels(buses: &[Bus]) -> Vec<String> {
    (0..buses.len()).map(|i| bus_label(buses, i)).collect()
}

/// **What a track's output may be**, in the order its choice lists them, each
/// with its name: its parent, said by what that is (its group, or the
/// master), the master when that is not its parent, each bus it is not fed
/// by, and none.
fn outputs(multitrack: &Multitrack, track: &Track) -> Vec<(String, Output)> {
    let parent = routing::parent_of(multitrack, track);
    let buses = &multitrack.buses;
    let summed = parent
        .bus()
        .and_then(|bus| buses.iter().position(|b| b.id == bus));
    let mut out = vec![(
        summed.map_or_else(|| "Master".to_string(), |at| bus_label(buses, at)),
        Output::Parent,
    )];
    if summed.is_some() {
        out.push(("Master".to_string(), Output::Master));
    }
    out.extend(
        buses
            .iter()
            .enumerate()
            .filter(|(at, bus)| Some(*at) != summed && track.feed.bus() != Some(bus.id))
            .map(|(at, bus)| (bus_label(buses, at), Output::Bus(bus.id))),
    );
    out.push(("None".to_string(), Output::Off));
    out
}

/// **What a track's input may be**, in the order its choice lists them, each
/// with its name ([`routing::feeds`]): what the track holds, its `notes` or its
/// audio, and the buses; a group's is the tracks it sums.
fn inputs(multitrack: &Multitrack, track: &Track, notes: bool) -> Vec<(String, Feed)> {
    let buses = &multitrack.buses;
    let called = |feed: Feed| match feed.bus() {
        None if notes => "Notes".to_string(),
        None => "Audio".to_string(),
        Some(_) if track.sums() => "Tracks".to_string(),
        Some(bus) => (buses.iter().position(|b| b.id == bus))
            .map_or_else(|| "?".to_string(), |at| bus_label(buses, at)),
    };
    routing::feeds(multitrack, track)
        .into_iter()
        .map(|feed| (called(feed), feed))
        .collect()
}

/// Which of `outputs` a track that names `named`, heard at `heard`, is at.
fn output_at(outputs: &[(String, Output)], named: Output, heard: Output) -> usize {
    let at = |output: Output| outputs.iter().position(|(_, o)| *o == output);
    at(named).or_else(|| at(heard)).unwrap_or(0)
}

/// A fader's or a knob's range, as the strip's table states it.
fn range(port: &str) -> (f64, f64) {
    strip_port(port).map_or((0.0, 1.0), |p| (p.min, p.max))
}

/// **What a level's control is declared with**: the strip's range, turned by
/// a fader's law and read in decibels, over `value`.
fn level(value: Value) -> Map<String, Value> {
    let (min, max) = range(GAIN);
    props(&[
        ("tip", json!("Volume")),
        ("min", json!(min)),
        ("max", json!(max)),
        ("warp", json!("fader")),
        ("value", value),
    ])
}

/// **A strip's fader**: its cap over its marks, and its level read and typed in
/// the field under it. The numbers beside it are the meter's.
fn fader(value: Value) -> Map<String, Value> {
    let mut fader = level(value);
    fader.insert("vertical".into(), json!(1));
    fader.insert("readout".into(), json!(0));
    fader
}

/// **The tracks a mixer shows a strip of**, with their place in the
/// multitrack: those that have one, the ones out of sight left out.
fn strips(multitrack: &Multitrack) -> impl Iterator<Item = (usize, &Track)> {
    let away = routing::out_of_sight(multitrack);
    let tracks = multitrack.tracks.iter().enumerate();
    tracks.filter(move |(_, t)| t.has_strip() && !away.contains(&t.id))
}

impl MultitrackEditor {
    /// Whether the mixer is shown.
    #[must_use]
    pub fn mixer_panel(&self) -> bool {
        self.mixer_panel
    }

    /// Whether the mixer shows the routing grid.
    #[must_use]
    pub fn routing_panel(&self) -> bool {
        self.routing_panel
    }

    /// Whether the links' band is shown.
    #[must_use]
    pub fn links_panel(&self) -> bool {
        self.links_panel
    }

    /// Whether any of the mixer's bands is shown: the strips, the routing
    /// or the links, all drawn from what [`Self::mixer_shown`] says.
    fn mixer_shown_at_all(&self) -> bool {
        self.mixer_panel || self.routing_panel || self.links_panel
    }

    /// Whether a solo is exclusive.
    #[must_use]
    pub fn solo_exclusive(&self) -> bool {
        self.solo_exclusive
    }

    /// **The folders this window folds**, by their tracks' ids: those of
    /// the multitrack that still hold a track, a fold of one that no longer
    /// does being kept for nothing.
    #[must_use]
    pub fn folded(&self) -> Vec<NodeId> {
        let multitrack = self.multitrack();
        self.folded
            .iter()
            .copied()
            .filter(|id| multitrack.track(*id).is_some_and(Track::is_folder))
            .collect()
    }

    /// [`Self::folded`], as the multitrack widget's `folded` names.
    pub(super) fn folded_names(&self) -> String {
        self.folded()
            .iter()
            .map(|id| id.0.to_string())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// **Fold the folder `track`, or unfold it** ([`FOLD_VERB`]): `folded`
    /// says which, the other state when it is `None`. With no folder named,
    /// every folder is folded where any is open, and unfolded where all are
    /// folded. The window's state, so nothing is recorded; the multitrack
    /// is corrected.
    pub(super) fn fold(
        &mut self,
        track: Option<NodeId>,
        folded: Option<bool>,
    ) -> (Option<String>, Vec<Correction>) {
        let folders: Vec<NodeId> = self
            .multitrack()
            .tracks
            .iter()
            .filter(|t| t.is_folder())
            .map(|t| t.id)
            .collect();
        let named = match track {
            Some(id) if folders.contains(&id) => vec![id],
            Some(id) if self.multitrack().track(id).is_some() => {
                return (Some("the track is not a folder".into()), Vec::new());
            }
            Some(_) => return (Some("no such track".into()), Vec::new()),
            None if folders.is_empty() => {
                return (Some("the multitrack has no folder".into()), Vec::new());
            }
            None => folders,
        };
        let on = folded.unwrap_or_else(|| !named.iter().all(|id| self.folded.contains(id)));
        for id in named {
            if on {
                self.folded.insert(id);
            } else {
                self.folded.remove(&id);
            }
        }
        let corrections = self
            .widget
            .map(|id| {
                vec![Correction {
                    widget: i64::from(id),
                    props: Value::Object(self.picture(id)),
                }]
            })
            .unwrap_or_default();
        (None, corrections)
    }

    /// The tracks of the page the mixer shows, with their place in the
    /// multitrack.
    /// A folder that does not sum has no strip, and takes no place, and
    /// neither does a track out of sight.
    fn mixer_page(&self) -> Vec<(usize, Track)> {
        let multitrack = self.multitrack();
        let strips = strips(&multitrack).count();
        let pages = strips.div_ceil(STRIPS).max(1);
        let page = self.mixer_page.min(pages - 1);
        self::strips(&multitrack)
            .skip(page * STRIPS)
            .take(STRIPS)
            .map(|(at, track)| (at, track.clone()))
            .collect()
    }

    /// Where `track`'s meter is read from, as the playback said.
    fn meter_of(&self, track: u64) -> (i64, usize) {
        self.meters
            .iter()
            .find(|m| m.track == track)
            .map_or((-1, 2), |m| (i64::from(m.bus), m.channels))
    }

    /// **Every widget of the mixer with what it shows**: the master's, each
    /// strip's of the page, and the routing grid's when it is shown.
    fn mixer_shown(&self) -> Vec<Shown> {
        let (buses, master) = {
            let multitrack = self.multitrack();
            (multitrack.buses.clone(), multitrack.master.clone())
        };
        let labels = bus_labels(&buses);
        let (gain_min, gain_max) = range(GAIN);
        let (pan_min, pan_max) = range(PAN);
        // **a section's icon**, which says how much is behind it, is lit in
        // the section's color while its card is open and is ringed with it
        // while something is set there, open or not, with the card and what closes it: a card
        // answers the secondary button with what its section does
        let section = |who: &str,
                       of: Section,
                       (icon, tip): (&str, &str),
                       (lit, count, set): (&str, Option<usize>, bool),
                       open: Option<Section>,
                       menu: Vec<Value>|
         -> [Shown; 4] {
            let label = count.filter(|n| *n > 0).map(|n| n.to_string());
            let quiet = count == Some(0) && open != Some(of);
            [
                (
                    of.widget(who, "icon"),
                    "toggle",
                    props(&[
                        ("view", json!("button")),
                        ("lit", json!(lit)),
                        ("ring", json!(u8::from(set))),
                        ("variant", json!("outline")),
                        ("text_size", json!("caption_scale")),
                        ("icon", json!(icon)),
                        ("label", json!(label.unwrap_or_default())),
                        ("tip", json!(tip)),
                        ("value", json!(u8::from(open == Some(of)))),
                        // nothing behind it: fainter, until it is opened
                        ("opacity", json!(if quiet { 0.5 } else { 1.0 })),
                    ]),
                ),
                (
                    of.widget(who, "menu"),
                    "layout",
                    props(&[("context", json!(menu))]),
                ),
                (
                    of.widget(who, "card"),
                    "layout",
                    props(&[("context", json!(menu))]),
                ),
                (
                    of.widget(who, "close"),
                    "button",
                    props(&[
                        ("icon", json!("x")),
                        ("tip", json!("Close")),
                        ("variant", json!("ghost")),
                    ]),
                ),
            ]
        };
        let pages_of = |owner: ChainOwner| {
            let open = self.strip_section(owner);
            let at = open.map_or(0, |section| match owner {
                // the master has its effects alone
                ChainOwner::Master => 1,
                _ => section.page(),
            });
            (open, props(&[("index", json!(at))]))
        };
        let pastes = self.fx.copied_effect().is_ok();
        // **a chain, a slot an effect**: each opens the chain at itself, and
        // the header's `+` where one is added
        let chain = |who: &str,
                     owner: ChainOwner,
                     effects: &[clausters_document::multitrack::Effect],
                     frozen: bool| {
            let slot = |label: String, tip: String| {
                props(&[
                    ("label", json!(label)),
                    ("tip", json!(tip)),
                    ("variant", json!("outline")),
                    ("text_size", json!("caption_scale")),
                ])
            };
            let called = |e: &clausters_document::multitrack::Effect| {
                e.name.clone().unwrap_or_else(|| e.def.clone())
            };
            let mut out: Vec<Shown> = Vec::new();
            for (k, effect) in effects.iter().take(EFFECT_SLOTS).enumerate() {
                let more = effects.len() - k;
                if k + 1 == EFFECT_SLOTS && more > 1 {
                    let rest: Vec<String> = effects[k..].iter().map(called).collect();
                    let shown = slot(format!("{more} more"), rest.join(", "));
                    out.push((effect_name(who, k), "button", shown));
                    break;
                }
                let mut shown = slot(called(effect), called(effect));
                // a bypassed one is quieter, as in its panel
                shown.insert(
                    "opacity".into(),
                    json!(if effect.bypass { 0.5 } else { 1.0 }),
                );
                shown.insert(
                    "context".into(),
                    json!([
                        {"label": "Edit", "verb": EFFECT_SHOW},
                        {"label": "Bypass", "verb": EFFECT_BYPASS, "checked": effect.bypass},
                        {"separator": true},
                        {"label": "Copy effect", "verb": COPY_EFFECT},
                        {"label": "Paste effect", "verb": PASTE_EFFECT_VERB, "enabled": pastes},
                        {"label": "Replace effect...", "verb": EFFECT_REPLACE},
                        {"label": "Replace with copied effect", "verb": REPLACE_EFFECT,
                         "enabled": pastes},
                        {"separator": true},
                        {"label": "Remove effect", "verb": EFFECT_REMOVE},
                    ]),
                );
                out.push((effect_name(who, k), "button", shown));
            }
            out.push((
                format!("{PREFIX}:{who}:fx"),
                "button",
                props(&[
                    ("icon", json!("plus")),
                    ("tip", json!("Add effect")),
                    ("variant", json!("ghost")),
                ]),
            ));
            // a frozen track's are in its render
            let face = if frozen {
                ("snowflake", "Effects: the track is frozen")
            } else {
                ("sliders-vertical", "Effects")
            };
            let bypassed = !effects.is_empty() && effects.iter().all(|e| e.bypass);
            let menu = vec![
                json!({"label": "Add effect...", "verb": FX_ADD}),
                json!({"label": "Paste effect", "verb": PASTE_EFFECT_VERB, "enabled": pastes}),
                json!({"label": "Bypass effects", "verb": FX_BYPASS, "checked": bypassed,
                    "enabled": !effects.is_empty()}),
            ];
            let (open, index) = pages_of(owner);
            let counted = ("effects", Some(effects.len()), !effects.is_empty());
            out.extend(section(who, Section::Effects, face, counted, open, menu));
            out.push((format!("{PREFIX}:{who}:{PAGES}"), "layout", index));
            out
        };
        // the clip lamps are the strip's, whatever buses it is given
        let meter = |of: &str, bus: i64, channels: usize| {
            props(&[
                ("source", json!(of)),
                ("bus", json!(bus)),
                ("rate", json!("control")),
                ("scale", json!("db")),
                ("channels", json!(channels)),
            ])
        };
        let mut out: Vec<Shown> = Vec::new();
        let pages = strips(&self.multitrack()).count().div_ceil(STRIPS).max(1);
        if pages > 1 {
            let options: Vec<String> = (1..=pages).map(|p| format!("Tracks, page {p}")).collect();
            out.push((
                PAGE.into(),
                "choice",
                props(&[
                    ("options", json!(options)),
                    ("index", json!(self.mixer_page.min(pages - 1))),
                ]),
            ));
        }
        // the master
        out.extend(chain("m", ChainOwner::Master, &master.effects, false));
        // how wide it is: what every track is mixed into and a render writes
        out.push((
            format!("{MASTER}:width"),
            "choice",
            props(&[
                ("options", json!(WIDTHS)),
                ("index", json!(self.multitrack().channels.max(1) - 1)),
                ("tip", json!("Channels")),
                ("text_size", json!("caption_scale")),
            ]),
        ));
        out.push((
            format!("{MASTER}:pan"),
            "knob",
            props(&[
                ("label", json!("Pan")),
                ("tip", json!("Pan")),
                ("size", json!("sm")),
                ("min", json!(pan_min)),
                ("max", json!(pan_max)),
                (
                    "value",
                    self.shows_port(Parameter::strip(ChainOwner::Master, PAN)),
                ),
                // past stereo a strip has no image to move
                (
                    "enabled",
                    json!(self.multitrack().channels.max(1) <= MAX_CHANNELS),
                ),
            ]),
        ));
        out.push((
            format!("{MASTER}:level"),
            "slider",
            fader(self.shows_port(Parameter::strip(ChainOwner::Master, GAIN))),
        ));
        out.push((
            format!("{MASTER}:db"),
            "number",
            level(self.shows_port(Parameter::strip(ChainOwner::Master, GAIN))),
        ));
        let (bus, channels) = self.meter_of(super::super::MASTER_METER);
        out.push((
            format!("{MASTER}:meter"),
            "meter",
            meter(MASTER, bus, channels),
        ));
        // **the loudness of what it plays**, in LUFS, and its range
        for (n, (part, caption, tip, (min, max))) in LOUDNESS.into_iter().enumerate() {
            let Some(bus) = self.loudness else { break };
            let mut reading = props(&[
                ("view", json!("figure")),
                ("label", json!(caption)),
                ("tip", json!(tip)),
                ("bus", json!(bus + n as i32)),
                ("rate", json!("control")),
                ("scale", json!("linear")),
                ("min", json!(min)),
                ("max", json!(max)),
            ]);
            if (min, max) == LUFS {
                reading.insert("zones".into(), json!(LUFS_ZONES));
            }
            out.push((format!("{MASTER}:{part}"), "meter", reading));
        }
        // each strip
        // **a send is added from a menu**: a new bus, or one there is; the
        // button's caption is what it does, never one of its entries
        let mut adds = vec![json!({"label": "New bus", "verb": format!("{SEND_TO}{TO_NEW}")})];
        adds.extend(
            labels
                .iter()
                .enumerate()
                .map(|(i, l)| json!({"label": l, "verb": format!("{SEND_TO}{i}")})),
        );
        let bus_index = |id: NodeId| buses.iter().position(|b| b.id == id);
        let vcas = self.vca_tracks();
        // **where each track's output goes**, as it is heard, and what it may
        // be ([`outputs`])
        let reaches: std::collections::HashMap<NodeId, (Output, Vec<(String, Output)>)> = {
            let multitrack = self.multitrack();
            multitrack
                .tracks
                .iter()
                .map(|t| {
                    let heard = routing::output_of(&multitrack, t);
                    (t.id, (heard, outputs(&multitrack, t)))
                })
                .collect()
        };
        for (n, (_, track)) in self.mixer_page().into_iter().enumerate() {
            let at = |part: &str| strip_name(n, part);
            let switched = |track: &Track, (part, label, tip, port): &Switch| -> Shown {
                let shown = Parameter::strip(ChainOwner::Track(track.id), *port);
                let mut toggle = props(&[("tip", json!(tip)), ("value", self.shows_port(shown))]);
                if !label.is_empty() {
                    toggle.insert("label".into(), json!(label));
                }
                toggle.extend(props(&switch_look(part)));
                (at(part), "toggle", toggle)
            };
            out.push((
                at("name"),
                "label",
                props(&[
                    ("text", json!(picture::label(&track))),
                    ("align", json!("center")),
                ]),
            ));
            // **a VCA's strip**: its fader, its mute and its solo, no audio
            if vcas.contains(&track.id) {
                out.push((
                    at("level"),
                    "slider",
                    fader(self.shows_port(Parameter::strip(ChainOwner::Track(track.id), GAIN))),
                ));
                out.push((
                    at("db"),
                    "number",
                    level(self.shows_port(Parameter::strip(ChainOwner::Track(track.id), GAIN))),
                ));
                out.extend(SWITCHES[..2].iter().map(|switch| switched(&track, switch)));
                continue;
            }
            let owner = ChainOwner::Track(track.id);
            let who = n.to_string();
            let open = self.strip_section(owner);
            let instrument = self.instrument_row(&self.multitrack(), track.id);
            let fed = inputs(&self.multitrack(), &track, instrument.is_some());
            let input = (fed.iter().position(|(_, feed)| *feed == track.feed)).unwrap_or(0);
            let options: Vec<&String> = fed.iter().map(|(label, _)| label).collect();
            out.push((
                at("input"),
                "choice",
                props(&[
                    ("options", json!(options)),
                    ("index", json!(input)),
                    ("tip", json!("Input")),
                    ("text_size", json!("caption_scale")),
                    // what it is fed by, said and not asked, where it has no
                    // other
                    ("enabled", json!(fed.len() > 1)),
                ]),
            ));
            let mut feeds: Vec<Value> = options
                .iter()
                .enumerate()
                .map(|(i, l)| {
                    json!({"label": l, "verb": format!("{INPUT_TO}{i}"),
                        "checked": i == input, "group": "input"})
                })
                .collect();
            // what feeds it, said by its icon: a bus, its notes or its audio
            let face = if track.sums() {
                ("folder", "Input: tracks".to_string())
            } else if track.feed.bus().is_some() {
                ("log-in", format!("Input: {}", options[input]))
            } else if instrument.is_some() {
                feeds.push(json!({"separator": true}));
                feeds.push(json!({"label": "Instrument...", "verb": INPUT_INSTRUMENT}));
                ("keyboard-music", "Input: notes".to_string())
            } else {
                ("audio-lines", "Input: audio".to_string())
            };
            let face = (face.0, face.1.as_str());
            // set by hand: a bus, or an instrument of its own
            let set = track.instrument.is_some() || (track.feed.bus().is_some() && !track.sums());
            let fed = ("accent", None, set);
            out.extend(section(&who, Section::Input, face, fed, open, feeds));
            if let Some(instrument) = instrument {
                out.push((
                    at("instrument"),
                    "button",
                    props(&[
                        ("label", json!(crate::effects::called(&instrument))),
                        ("tip", json!("Instrument")),
                        ("variant", json!("outline")),
                        ("text_size", json!("caption_scale")),
                    ]),
                ));
            }
            out.extend(chain(&who, owner, &track.effects, track.frozen.is_some()));
            let menu = vec![
                json!({"label": "Add send", "menu": adds}),
                json!({"label": "Remove all sends", "verb": SENDS_REMOVE,
                    "enabled": !track.sends.is_empty()}),
            ];
            let counted = ("sends", Some(track.sends.len()), !track.sends.is_empty());
            let face = ("corner-up-right", "Sends");
            out.extend(section(&who, Section::Sends, face, counted, open, menu));
            out.push((
                at("send"),
                "button",
                props(&[
                    ("icon", json!("plus")),
                    ("tip", json!("Add send")),
                    ("variant", json!("ghost")),
                    ("menu", json!(adds)),
                ]),
            ));
            for (k, send) in track.sends.iter().take(SENDS).enumerate() {
                let to = bus_index(send.to).map_or_else(|| "?".to_string(), |i| labels[i].clone());
                out.push((
                    send_name(n, k),
                    "knob",
                    props(&[
                        ("label", json!(format!("To {to}"))),
                        ("size", json!("xs")),
                        ("readout", json!(0)),
                        ("min", json!(gain_min)),
                        ("max", json!(gain_max)),
                        ("warp", json!("fader")),
                        (
                            "value",
                            self.shows_port(Parameter::send(track.id, send.id, GAIN)),
                        ),
                    ]),
                ));
                let tap = TAPS.iter().position(|(.., t)| *t == send.tap).unwrap_or(2);
                // **where it goes and where it is taken**: its bus's name, a P
                // after it where it does not follow the fader, and a menu to
                // take it elsewhere or away
                let mut menu = taps(tap);
                menu.push(json!({"separator": true}));
                menu.push(json!({"label": "Remove send", "verb": SEND_REMOVE}));
                let before = send.tap != Tap::PostFader;
                out.push((
                    tap_name(n, k),
                    "button",
                    props(&[
                        (
                            "label",
                            json!(if before {
                                format!("{to} P")
                            } else {
                                to.clone()
                            }),
                        ),
                        (
                            "tip",
                            json!(format!("Send to {to}, {}", TAPS[tap].0.to_lowercase())),
                        ),
                        ("variant", json!("ghost")),
                        ("text_size", json!("caption_scale")),
                        ("menu", json!(menu)),
                        ("context", json!(menu)),
                    ]),
                ));
            }
            out.push((
                at("pan"),
                "knob",
                props(&[
                    ("label", json!("Pan")),
                    ("tip", json!("Pan")),
                    ("size", json!("sm")),
                    ("min", json!(pan_min)),
                    ("max", json!(pan_max)),
                    (
                        "value",
                        self.shows_port(Parameter::strip(ChainOwner::Track(track.id), PAN)),
                    ),
                    (
                        "enabled",
                        json!(self.meter_of(track.id.0).1 <= MAX_CHANNELS),
                    ),
                ]),
            ));
            out.push((
                at("level"),
                "slider",
                fader(self.shows_port(Parameter::strip(ChainOwner::Track(track.id), GAIN))),
            ));
            out.push((
                at("db"),
                "number",
                level(self.shows_port(Parameter::strip(ChainOwner::Track(track.id), GAIN))),
            ));
            let (bus, channels) = self.meter_of(track.id.0);
            out.push((
                at("meter"),
                "meter",
                meter(&track.id.0.to_string(), bus, channels),
            ));
            // where the meter reads the strip, one of the taps a send reads at
            let point = TAPS
                .iter()
                .position(|(.., t)| *t == track.meter_tap)
                .unwrap_or(2);
            out.push((
                at("point"),
                "button",
                props(&[
                    ("label", json!(TAPS[point].1)),
                    ("tip", json!("Meter point")),
                    ("text_size", json!("caption_scale")),
                    ("variant", json!("outline")),
                    ("menu", json!(taps(point))),
                ]),
            ));
            out.extend(SWITCHES.iter().map(|switch| switched(&track, switch)));
            let (goes, choices) = &reaches[&track.id];
            let options: Vec<&str> = choices.iter().map(|(l, _)| l.as_str()).collect();
            out.push((
                at("output"),
                "choice",
                props(&[
                    ("options", json!(options)),
                    ("index", json!(output_at(choices, track.output, *goes))),
                    ("tip", json!("Output")),
                    ("text_size", json!("caption_scale")),
                ]),
            ));
            // the routing grid's row: the master, then each bus
            if self.routing_panel {
                for c in 0..DESTINATIONS.min(buses.len() + 1) {
                    let dest = (c > 0).then(|| buses[c - 1].id);
                    // **no cell to itself**: a bus's track reads that bus
                    if dest.is_some() && track.feed.bus() == dest {
                        continue;
                    }
                    // **how it reaches it**, said on the cell: its output or
                    // a send
                    let to = if c == 0 {
                        "Master"
                    } else {
                        labels[c - 1].as_str()
                    };
                    let by_output = *goes == dest.map_or(Output::Master, Output::Bus);
                    let by_send = dest.is_some_and(|bus| track.sends.iter().any(|s| s.to == bus));
                    let how = match (by_output, by_send) {
                        (true, _) => "Out",
                        (false, true) => "Send",
                        (false, false) => "",
                    };
                    out.push((
                        cell_name(n, c),
                        "toggle",
                        props(&[
                            ("value", json!(u8::from(by_output || by_send))),
                            ("label", json!(how)),
                            ("tip", json!(format!("{} to {to}", picture::label(&track)))),
                        ]),
                    ));
                }
            }
        }
        out.extend(self.links_shown());
        out
    }

    /// **The parameters the mixer shows that no header does**, while one of its
    /// bands is: the master's, and each strip's of the page's solo safe and
    /// sends.
    pub(super) fn mixer_parameters(&self) -> Vec<Parameter> {
        if !self.mixer_shown_at_all() {
            return Vec::new();
        }
        let mut out = vec![
            Parameter::strip(ChainOwner::Master, PAN),
            Parameter::strip(ChainOwner::Master, GAIN),
        ];
        for (_, track) in self.mixer_page() {
            out.push(Parameter::strip(ChainOwner::Track(track.id), SAFE));
            let sends = track.sends.iter().take(SENDS);
            out.extend(sends.map(|send| Parameter::send(track.id, send.id, GAIN)));
        }
        out
    }

    /// The tracks that are a VCA's.
    pub(super) fn vca_tracks(&self) -> Vec<NodeId> {
        let multitrack = self.multitrack();
        multitrack
            .tracks
            .iter()
            .filter(|t| clausters_document::multitrack::links::is_vca(&multitrack, t.id))
            .map(|t| t.id)
            .collect()
    }

    /// **What the mixer's bands show**: the strips, the master's first; the
    /// routing grid; the links. Each `None` while its band is hidden or the
    /// holder numbered none of the mixer's widgets.
    pub(super) fn mixer_contents(&self) -> [Option<Vec<Value>>; 3] {
        if !self.has_document() || !self.dialogs.ids.contains_key(PAGE) {
            return [None, None, None];
        }
        let shown = self.mixer_shown();
        let widget = |name: &str| -> Option<Value> {
            let (_, kind, props) = shown.iter().find(|(n, _, _)| n == name)?;
            let mut widget = props.clone();
            widget.insert("type".into(), json!(kind));
            widget.insert("id".into(), json!(self.dialogs.ids.get(name)?));
            Some(Value::Object(widget))
        };
        // a line of a strip that has nothing to show there: every strip has the
        // same lines, so their faders stand at one height
        let blank = || json!({"type": "label", "text": "", "h": "button_h"});
        let or_blank = |shown: Option<Value>| shown.unwrap_or_else(blank);
        // each as wide as its weight says of the line
        let weighed = |widgets: Vec<(Option<Value>, u32)>| -> Vec<Value> {
            let weighed = |(widget, weight): (Option<Value>, u32)| {
                let mut widget = widget?;
                widget["weight"] = json!(weight);
                Some(widget)
            };
            widgets.into_iter().filter_map(weighed).collect()
        };
        let line = |children: Vec<Value>| -> Value {
            json!({"type": "layout", "flow": "row", "margin": 0, "gap": "gap_xs",
                "h": "button_h", "children": children})
        };
        // widgets side by side in the one line they share, equally wide
        let row = |widgets: Vec<Option<Value>>| -> Value {
            line(weighed(widgets.into_iter().map(|w| (w, 1)).collect()))
        };
        // **a part of a strip**, told from the next by what it stands on
        let part = |children: Vec<Value>| -> Value {
            json!({"type": "layout", "flow": "col", "margin": "gap_xs", "gap": "gap_xs",
                "hug": true, "ground": GROUND, "children": children})
        };
        // a card's header: what it is, what adds to it, what closes it
        let header = |who: &str, of: Section, add: Option<Value>| -> Value {
            let mut children = vec![json!({"type": "label", "text": of.title(), "weight": 1,
                "variant": "caption", "text_size": "caption_scale"})];
            for mut tool in add.into_iter().chain(widget(&of.widget(who, "close"))) {
                tool["w"] = json!("button_h");
                children.push(tool);
            }
            json!({"type": "layout", "flow": "row", "margin": 0, "gap": 0, "h": "button_h",
                "children": children})
        };
        // **a section's card**: its header, and what it lists, scrolled where
        // it is longer than the strip lets it
        let card = |who: &str, of: Section, add: Option<Value>, list: Vec<Value>| -> Value {
            let mut card = widget(&of.widget(who, "card")).unwrap_or_else(|| json!({}));
            card["type"] = json!("layout");
            card["flow"] = json!("col");
            card["margin"] = json!("gap_xs");
            card["gap"] = json!("gap_xs");
            card["frame"] = json!(true);
            card["ground"] = json!(GROUND);
            card["children"] = json!([
                header(who, of, add),
                {"type": "plane", "flow": "col", "axis": "y", "zoom": false, "bars": true,
                    "margin": 0, "gap": "gap_xs", "weight": 1, "max_w": "master_w",
                    "children": list},
            ]);
            card
        };
        let effects = |who: &str| -> Value {
            let slots = (0..EFFECT_SLOTS).filter_map(|k| widget(&effect_name(who, k)));
            let add = widget(&format!("{PREFIX}:{who}:fx"));
            card(who, Section::Effects, add, slots.collect())
        };
        // **where the strip shows its pan and its fader, or a section over
        // them**: a page each of one place, so a card opened makes nothing
        // else move, and the ones behind it are neither laid out nor drawn
        let pages = |who: &str, mix: Value, cards: Vec<Value>| -> Value {
            let mut pages =
                widget(&format!("{PREFIX}:{who}:{PAGES}")).unwrap_or_else(|| json!({"index": 0}));
            pages["type"] = json!("layout");
            pages["flow"] = json!("stack");
            pages["margin"] = json!(0);
            pages["weight"] = json!(1);
            let mut children = vec![mix];
            children.extend(cards);
            pages["children"] = json!(children);
            pages
        };
        // the pan over the fader and its meter, which takes the width the
        // fader leaves, as tall as the panel lets them
        let mix = |pan: Option<Value>, level: Option<Value>, meter: Option<Value>| -> Value {
            let all: Vec<Value> = level.into_iter().chain(weighed(vec![(meter, 1)])).collect();
            json!({"type": "layout", "flow": "col", "margin": 0, "gap": "gap_xs",
            "children": [
                or_blank(pan),
                {"type": "layout", "flow": "row", "margin": 0, "gap": 0,
                    "weight": 1, "min_h": FADER_HEIGHT, "max_w": "strip_w", "anchor": "center",
                    "children": all},
            ]})
        };
        // **a strip**: its name, its sections' icons, what is heard of it,
        // and where it goes
        let strip = |width: &str, name: Value, top: Value, mut mixed: Vec<Value>, last: Value| {
            let mut name = name;
            name["h"] = json!("button_h");
            let mut heard = part(std::mem::take(&mut mixed));
            heard["weight"] = json!(1);
            json!({"type": "layout", "flow": "col", "w": width, "margin": "gap_xs",
                "gap": "gap_xs", "children": [name, part(vec![top]), heard, part(vec![last])]})
        };
        let page = self.mixer_page();
        let vcas = self.vca_tracks();
        // **the master first**, on the left, where the strips begin: its
        // loudness in the lines its strip has no switches and no output in,
        // so the four are read however low the panel stands
        let master = |part: &str| widget(&format!("{MASTER}:{part}"));
        let [near, long] = [0, 2].map(|from| {
            let pair = LOUDNESS[from..from + 2]
                .iter()
                .map(|(part, ..)| master(part));
            row(pair.collect())
        });
        // an icon stands in the box that has its menu, so its card's options
        // put no mark over what it counts
        let icon = |who: &str, of: Section| {
            let mut held = widget(&of.widget(who, "menu"))?;
            held["flow"] = json!("row");
            held["margin"] = json!(0);
            held["children"] = json!([widget(&of.widget(who, "icon"))?]);
            Some(held)
        };
        let mut strips: Vec<Value> = vec![strip(
            "master_w",
            json!({"type": "label", "text": "Master", "align": "center"}),
            line(weighed(vec![
                (master("width"), 3),
                (icon("m", Section::Effects), 2),
            ])),
            vec![
                near,
                pages(
                    "m",
                    mix(master("pan"), master("level"), master("meter")),
                    vec![effects("m")],
                ),
                or_blank(master("db")),
            ],
            long,
        )];
        for (n, (_, track)) in page.iter().enumerate() {
            let at = |part: &str| widget(&strip_name(n, part));
            let who = n.to_string();
            let fader = mix(at("pan"), at("level"), at("meter"));
            // **a VCA carries no audio**: no section, no meter and no output
            let (top, faders) = if vcas.contains(&track.id) {
                let kind = json!({"type": "label", "text": "VCA", "muted": 1, "align": "center",
                    "h": "button_h"});
                let mut fader = fader;
                fader["weight"] = json!(1);
                (kind, fader)
            } else {
                let mut input: Vec<Value> = at("input").into_iter().collect();
                if let Some(instrument) = at("instrument") {
                    input.push(json!({"type": "label", "text": "Instrument", "muted": 1,
                        "variant": "caption", "text_size": "caption_scale"}));
                    input.push(instrument);
                }
                // each send in one line: its dial, then where it goes
                let sends = (0..track.sends.len().min(SENDS)).map(|k| {
                    let to = weighed(vec![(widget(&tap_name(n, k)), 1)]);
                    line(widget(&send_name(n, k)).into_iter().chain(to).collect())
                });
                let cards = vec![
                    card(&who, Section::Input, None, input),
                    effects(&who),
                    card(&who, Section::Sends, at("send"), sends.collect()),
                ];
                // the two that count are wider, for two figures
                let icons = [
                    (Section::Input, 2),
                    (Section::Effects, 3),
                    (Section::Sends, 3),
                ];
                let icons = icons.map(|(of, weight)| (icon(&who, of), weight));
                (line(weighed(icons.into())), pages(&who, fader, cards))
            };
            // a line between one strip and the next
            strips.push(json!({"type": "separator"}));
            strips.push(strip(
                "strip_w",
                or_blank(at("name")),
                top,
                vec![
                    row(vec![at("mute"), at("solo"), at("safe")]),
                    faders,
                    row(vec![at("db"), at("point")]),
                ],
                or_blank(at("output")),
            ));
        }
        let mut mixer = Vec::new();
        mixer.extend(widget(PAGE));
        mixer.push(
            json!({"type": "layout", "flow": "row", "margin": 0, "gap": 0,
            "hug": true, "weight": 1, "children": strips}),
        );
        [
            self.mixer_panel.then(|| vec![self::page(mixer)]),
            self.routing_panel
                .then(|| vec![self::page(self.routing_part(&page, &widget))]),
            self.links_panel
                .then(|| vec![self::page(self.links_part(&widget))]),
        ]
    }

    /// **The routing grid**: a row per track of the page against a column
    /// per destination, the master and each bus, each named over its
    /// column; a cell is lit where the track reaches that destination, by
    /// its output or a send, and a press routes it there or takes it away.
    fn routing_part(
        &self,
        page: &[(usize, Track)],
        widget: &dyn Fn(&str) -> Option<Value>,
    ) -> Vec<Value> {
        let buses = self.multitrack().buses.clone();
        let columns = DESTINATIONS.min(buses.len() + 1);
        let head = |text: String| crate::panels::part_heading(&text);
        let mut grid = vec![head("From / To".into()), head("Master".into())];
        grid.extend(bus_labels(&buses).into_iter().take(columns - 1).map(head));
        let vcas = self.vca_tracks();
        for (n, (_, track)) in page.iter().enumerate() {
            // a VCA carries no audio, and reaches nothing
            if vcas.contains(&track.id) {
                continue;
            }
            grid.push(json!({"type": "label", "text": picture::label(track)}));
            // a cell that is not there (a bus to itself) keeps its place
            grid.extend((0..columns).map(|c| {
                widget(&cell_name(n, c)).unwrap_or_else(|| json!({"type": "label", "text": ""}))
            }));
        }
        vec![
            json!({"type": "label", "variant": "help",
                "text": "A lit cell: the track reaches it, by its output (Out) or a send (Send)"}),
            crate::panels::unstretched(
                json!({"type": "layout", "flow": "grid", "cols": columns + 1, "margin": 0,
                    "gap": "gap_lg", "hug": true, "children": grid}),
            ),
        ]
    }

    /// **What the mixer is corrected with**, when what it shows moved.
    #[must_use]
    pub fn mixer_corrections(&self) -> Vec<Correction> {
        if !self.mixer_shown_at_all() || !self.has_document() {
            return Vec::new();
        }
        crate::parameters::stated_apart(
            self.mixer_shown()
                .into_iter()
                .filter_map(|(name, _, props)| Some((*self.dialogs.ids.get(&name)?, props))),
        )
    }

    /// **The tracks a mixer's edit leaves**, `edit` applied to track `id`:
    /// one `SetTracks`.
    pub(super) fn tracks_with(&self, id: NodeId, edit: impl FnOnce(&mut Track)) -> Option<Value> {
        let mut tracks = self.multitrack().tracks.clone();
        edit(tracks.iter_mut().find(|t| t.id == id)?);
        serde_json::to_value(MultitrackIntent::SetTracks { tracks }).ok()
    }

    /// **One edit of the mixer**, `payloads` labelled `label`: applied (which
    /// corrects the mixer), and the mixer composed again when its strips
    /// changed.
    pub(super) fn mixed(
        &mut self,
        mut payloads: Vec<Value>,
        label: &str,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        self.quick_mix(&mut payloads);
        let before = self.mixer_layout();
        let answered = self.edited(payloads, label.into(), out);
        if self.mixer_layout() != before {
            out.restructure = true;
        }
        answered
    }

    /// **What the panels' composition depends on**, when the mixer, the
    /// arrangement's or the effects' panel is shown: a script's edit or an
    /// undo that moves it has the window composed again.
    #[must_use]
    pub fn panels_layout(&self) -> Option<String> {
        let mixer = self
            .mixer_shown_at_all()
            .then(|| format!("{:?} {}", self.mixer_layout(), self.loudness.is_some()));
        let arrange = self.arrange_layout();
        let effects = self.effects_layout();
        (mixer.is_some() || arrange.is_some() || effects.is_some())
            .then(|| format!("{mixer:?} {arrange:?} {effects:?}"))
    }

    /// What the mixer's composition depends on: the tracks of the page, the
    /// sends and the effects each shows, the master's, the buses.
    fn mixer_layout(&self) -> Layout {
        let multitrack = self.multitrack();
        (
            strips(&multitrack)
                .map(|(_, t)| {
                    let sends = t.sends.iter().take(SENDS).map(|s| s.id).collect();
                    (
                        t.id.0,
                        self.instrument_row(&multitrack, t.id).is_some(),
                        sends,
                        t.effects.iter().map(|e| e.id).collect(),
                    )
                })
                .collect(),
            multitrack.master.effects.iter().map(|e| e.id).collect(),
            multitrack.buses.len(),
            // a link added or gone is a row, a VCA a strip
            multitrack.links.iter().map(|l| l.vca).collect(),
        )
    }

    /// **A widget of the mixer spoke**: `None` for a widget that is not the
    /// mixer's.
    pub(super) fn mixer_event(
        &mut self,
        widget: i64,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> Option<(Option<String>, Vec<Correction>)> {
        let name = self.panel_widget(widget, PREFIX)?;
        if tag == "focus" {
            return Some((None, Vec::new()));
        }
        let value = crate::turn::spoken_number(tag, values);
        let index = value.map(|v| v.round().max(0.0) as usize);
        if name == PAGE {
            self.mixer_page = index.unwrap_or(0);
            out.restructure = true;
            return Some((None, Vec::new()));
        }
        if let Some(answered) = self.links_event(&name, tag, value, out) {
            return Some(answered);
        }
        let rest = &name[PREFIX.len() + 1..];
        let (who, part) = rest.split_once(':')?;
        // **a strip's chain button** shows the chain, on its click alone
        let slot = part.strip_prefix('e').and_then(|k| k.parse::<usize>().ok());
        let owner = if who == "m" {
            Some(ChainOwner::Master)
        } else {
            let page = self.mixer_page();
            let n = who.parse::<usize>().ok();
            n.and_then(|n| page.get(n))
                .map(|(_, t)| ChainOwner::Track(t.id))
        };
        if let Some(owner) = owner
            && let Some(answered) = self.section_event(owner, part, slot, tag, values, out)
        {
            return Some(answered);
        }
        if matches!(part, "fx" | "instrument") && !crate::panels::clicked(tag) {
            return Some((None, Vec::new()));
        }
        let buses = self.multitrack().buses.clone();
        if who == "m" {
            if part == "fx" {
                return Some(self.show_chain(ChainOwner::Master, EFFECTS, out));
            }
            if part == "width" {
                let channels = index?.min(WIDTHS.len() - 1) + 1;
                return Some(self.master_width(channels, out));
            }
            return Some((None, Vec::new()));
        }
        // a cell of the routing grid: `r<n>`, its destination
        if let Some(row) = who.strip_prefix('r') {
            let n: usize = row.parse().ok()?;
            let c: usize = part.parse().ok()?;
            let (_, track) = self.mixer_page().get(n)?.clone();
            let on = value? != 0.0;
            let dest = if c == 0 {
                None
            } else {
                Some(buses.get(c - 1)?.id)
            };
            return Some(self.routed(track.id, dest, on, out));
        }
        let n: usize = who.parse().ok()?;
        let (_, track) = self.mixer_page().get(n)?.clone();
        let id = track.id;
        let edited = match part {
            "fx" => return Some(self.show_chain(ChainOwner::Track(id), EFFECTS, out)),
            // the panel over the track, its instrument chosen and the
            // browser at what may take its place
            "instrument" => return Some(self.show_instrument(id, out)),
            "input" => return self.fed_by(id, index?, out),
            "output" => {
                let output = outputs(&self.multitrack(), &track).get(index?)?.1;
                self.tracks_with(id, |t| t.output = output)
                    .map(|p| (vec![p], "set a track's output"))
            }
            // **an entry of the send's menu**: a new bus, or a bus there is
            "send" => {
                if tag != "menu" {
                    return Some((None, Vec::new()));
                }
                let picked = values.first().and_then(Value::as_str)?;
                return self.send_added(id, picked, out);
            }
            // where its meter reads it
            "point" => {
                let picked = values.first().filter(|_| tag == "menu")?;
                let tap = tap_of(picked.as_str()?)?;
                self.tracks_with(id, |t| t.meter_tap = tap)
                    .map(|p| (vec![p], "set where a track is metered"))
            }
            // **an entry of a send's own menu**: where it reads its track, or
            // the send taken away
            send if send.starts_with('t') => {
                if tag != "menu" {
                    return Some((None, Vec::new()));
                }
                let k: usize = send[1..].parse().ok()?;
                let picked = values.first().and_then(Value::as_str)?;
                if picked == SEND_REMOVE {
                    self.tracks_with(id, |t| {
                        if k < t.sends.len() {
                            t.sends.remove(k);
                        }
                    })
                    .map(|p| (vec![p], "remove a send"))
                } else {
                    let tap = tap_of(picked)?;
                    self.tracks_with(id, |t| {
                        if let Some(send) = t.sends.get_mut(k) {
                            send.tap = tap;
                        }
                    })
                    .map(|p| (vec![p], "set a send"))
                }
            }
            _ => None,
        };
        let (payloads, label) = edited?;
        Some(self.mixed(payloads, label, out))
    }

    /// **What an icon, a card or a slot of the strip of `owner` said**: a
    /// section opened or closed, or an entry of a context menu, which is the
    /// verb a script has for it. `None` for what is none of them.
    fn section_event(
        &mut self,
        owner: ChainOwner,
        part: &str,
        slot: Option<usize>,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> Option<(Option<String>, Vec<Correction>)> {
        let picked = (tag == "menu")
            .then(|| values.first().and_then(Value::as_str))
            .flatten();
        let of_a_section = |kind: &str| Section::of(part, kind);
        if let Some(section) = of_a_section("icon")
            && picked.is_none()
        {
            let on = crate::turn::spoken_number(tag, values)?;
            return Some(self.open_section(owner, (on != 0.0).then_some(section)));
        }
        if of_a_section("close").is_some() {
            return Some(if crate::panels::clicked(tag) {
                self.open_section(owner, None)
            } else {
                (None, Vec::new())
            });
        }
        // an effect of the chain, by its slot, past a track's instrument
        let rows = || self.rows_of(owner).unwrap_or_default();
        let effect = slot.and_then(|k| {
            let rows = rows();
            let at = crate::effects::first_effect(&rows) + k;
            Some((at, rows.get(at)?.id))
        });
        of_a_section("icon")
            .or_else(|| of_a_section("menu"))
            .or_else(|| of_a_section("card"))
            .or(slot.map(|_| Section::Effects))?;
        let chain = |verb: &str, out: &mut Outcome, editor: &mut Self| {
            let effect = effect.map(|(_, id)| id);
            editor.effects_verb(verb, &[json!({"owner": owner, "effect": effect})], out)
        };
        let track = match owner {
            ChainOwner::Track(id) => Some(id),
            _ => None,
        };
        Some(match (picked, effect) {
            (Some(EFFECT_BYPASS), Some(_)) => chain("bypass_effect", out, self),
            (Some(EFFECT_REMOVE), Some(_)) => chain("remove_effect", out, self),
            (Some(verb @ (COPY_EFFECT | REPLACE_EFFECT)), Some(_)) => chain(verb, out, self),
            (Some(PASTE_EFFECT_VERB), _) => chain(PASTE_EFFECT_VERB, out, self),
            (Some(FX_BYPASS), _) => chain(BYPASS_EFFECTS, out, self),
            (Some(FX_ADD), _) => self.show_chain(owner, EFFECTS, out),
            (Some(INPUT_INSTRUMENT), _) => self.show_instrument(track?, out),
            (Some(SENDS_REMOVE), _) => {
                let payload = self.tracks_with(track?, |t| t.sends.clear())?;
                self.mixed(vec![payload], "remove the sends", out)
            }
            (Some(entry), _) if entry.starts_with(SEND_TO) => {
                self.send_added(track?, entry, out)?
            }
            (Some(entry), _) if entry.starts_with(INPUT_TO) => {
                let at: usize = entry.strip_prefix(INPUT_TO)?.parse().ok()?;
                self.fed_by(track?, at, out)?
            }
            // the chain, at the effect pressed
            (picked, _)
                if slot.is_some()
                    && (matches!(picked, Some(EFFECT_SHOW | EFFECT_REPLACE))
                        || crate::panels::clicked(tag)) =>
            {
                let shown = self.show_chain(owner, EFFECTS, out);
                if let Some((at, _)) = effect {
                    let rows = self.rows_of(owner).unwrap_or_default();
                    self.fx.choose(&rows, at);
                }
                shown
            }
            _ => (None, Vec::new()),
        })
    }

    /// **The section of the strip of `owner` that is open**, `None` while it
    /// shows its fader.
    #[must_use]
    pub fn strip_section(&self, owner: ChainOwner) -> Option<Section> {
        self.strip_sections.get(&owner).copied()
    }

    /// Every section open, as a list of `[owner, section]`, those of tracks
    /// the multitrack has.
    #[must_use]
    pub fn strip_sections(&self) -> Vec<(ChainOwner, Section)> {
        let multitrack = self.multitrack();
        let there = |owner: &ChainOwner| match owner {
            ChainOwner::Track(id) => multitrack.track(*id).is_some(),
            _ => true,
        };
        (self.strip_sections.iter())
            .filter(|(owner, _)| there(owner))
            .map(|(owner, section)| (*owner, *section))
            .collect()
    }

    /// **Open `section` in the strip of `owner`**, over its fader, or show
    /// the fader again with none ([`STRIP_SECTION_VERB`]). The window's state,
    /// so nothing is recorded: the strip's icons and its page are corrected.
    fn open_section(
        &mut self,
        owner: ChainOwner,
        section: Option<Section>,
    ) -> (Option<String>, Vec<Correction>) {
        match section {
            Some(section) => self.strip_sections.insert(owner, section),
            None => self.strip_sections.remove(&owner),
        };
        let who = match owner {
            ChainOwner::Master => Some("m".to_string()),
            _ => (self.mixer_page().iter())
                .position(|(_, t)| ChainOwner::Track(t.id) == owner)
                .map(|n| n.to_string()),
        };
        let (Some(who), true) = (who, self.mixer_panel) else {
            return (None, Vec::new());
        };
        let moved: Vec<String> = Section::ALL
            .map(|of| of.widget(&who, "icon"))
            .into_iter()
            .chain([format!("{PREFIX}:{who}:{PAGES}")])
            .collect();
        let corrections = (self.mixer_shown().into_iter())
            .filter(|(name, ..)| moved.contains(name))
            .filter_map(|(name, _, props)| {
                Some(Correction {
                    widget: i64::from(*self.dialogs.ids.get(&name)?),
                    props: Value::Object(props),
                })
            })
            .collect();
        (None, corrections)
    }

    /// The chain of `track` with its instrument chosen, the browser at what
    /// may take its place.
    fn show_instrument(
        &mut self,
        track: NodeId,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let shown = self.show_chain(ChainOwner::Track(track), INSTRUMENTS, out);
        let rows = self.rows_of(ChainOwner::Track(track)).unwrap_or_default();
        self.fx.choose(&rows, 0);
        shown
    }

    /// **`track` fed by what its input's choice lists at `at`** ([`inputs`]).
    fn fed_by(
        &mut self,
        track: NodeId,
        at: usize,
        out: &mut Outcome,
    ) -> Option<(Option<String>, Vec<Correction>)> {
        let feed = {
            let multitrack = self.multitrack();
            *routing::feeds(&multitrack, multitrack.track(track)?).get(at)?
        };
        let payload = self.tracks_with(track, |t| t.feed = feed)?;
        Some(self.mixed(vec![payload], "set a track's input", out))
    }

    /// **A send of `track` to what `entry` of the sends' menu names**: a new
    /// bus, or a bus there is.
    fn send_added(
        &mut self,
        track: NodeId,
        entry: &str,
        out: &mut Outcome,
    ) -> Option<(Option<String>, Vec<Correction>)> {
        let picked = entry.strip_prefix(SEND_TO)?;
        if picked == TO_NEW {
            return Some(self.new_bus(track, None, None, out));
        }
        let to = (self.multitrack().buses)
            .get(picked.parse::<usize>().ok()?)?
            .id;
        let payload = self.tracks_with(track, |t| {
            let send = Send::new(mint_send(&t.sends), to);
            t.sends.push(send);
        })?;
        Some(self.mixed(vec![payload], "add a send", out))
    }

    /// **The effects' panel over `owner`'s chain**, shown from its top, its
    /// browser at `kind`: what the button asked of is what is seen, however
    /// the panel was left.
    pub(super) fn show_chain(
        &mut self,
        owner: ChainOwner,
        kind: usize,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        self.chain_chosen(owner);
        self.fx.browse(kind);
        if !self.effects_panel {
            self.effects_panel = true;
            out.catalog = true;
        }
        out.restructure = true;
        let panel = crate::panels::id(&self.dialogs.ids, super::EFFECTS_PANEL);
        let top = panel.map(|widget| Correction {
            widget: i64::from(widget),
            props: json!({"view_y": 0.0}),
        });
        (None, top.into_iter().collect())
    }

    /// **A track soloed or let go**, and with an exclusive solo every other
    /// solo let go with it: one `SetTracks`.
    pub(super) fn soloed(&self, id: NodeId, on: bool) -> Option<Value> {
        let exclusive = self.solo_exclusive;
        let mut tracks = self.multitrack().tracks.clone();
        tracks.iter().find(|t| t.id == id)?;
        for track in &mut tracks {
            if track.id == id {
                track.soloed = on;
            } else if exclusive && on {
                track.soloed = false;
            }
        }
        serde_json::to_value(MultitrackIntent::SetTracks { tracks }).ok()
    }

    /// **A track's report of its rows, under an exclusive solo**: a track
    /// whose solo the report turned on lets go of every other one.
    pub(super) fn exclusive_solo(&self, payloads: &mut [Value]) {
        if !self.solo_exclusive {
            return;
        }
        let was: Vec<NodeId> = self
            .multitrack()
            .tracks
            .iter()
            .filter(|t| t.soloed)
            .map(|t| t.id)
            .collect();
        for payload in payloads {
            let Ok(MultitrackIntent::SetTracks { mut tracks }) =
                serde_json::from_value::<MultitrackIntent>(payload.clone())
            else {
                continue;
            };
            let Some(new) = tracks
                .iter()
                .find(|t| t.soloed && !was.contains(&t.id))
                .map(|t| t.id)
            else {
                continue;
            };
            for track in &mut tracks {
                track.soloed = track.id == new;
            }
            if let Ok(value) = serde_json::to_value(MultitrackIntent::SetTracks { tracks }) {
                *payload = value;
            }
        }
    }

    /// **A cell of the routing grid**: `dest` (`None`, the master) reached
    /// by the track or not. Its output is turned to the master or to the group
    /// that sums it; any other bus is reached by a send after the fader. A
    /// cell turned off takes its sends there away, and its output where that
    /// is what reaches it: the track is then heard by its sends alone. **A
    /// cell turns no other off**, but for the group's and the master's, which
    /// are the two places a sum may be: a bus the output went to is reached
    /// by a send once the output is turned to one of those.
    fn routed(
        &mut self,
        id: NodeId,
        dest: Option<NodeId>,
        on: bool,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let dest = dest.map_or(Output::Master, Output::Bus);
        let Some((goes, parent)) = ({
            let multitrack = self.multitrack();
            multitrack.track(id).map(|t| {
                (
                    routing::output_of(&multitrack, t),
                    routing::parent_of(&multitrack, t),
                )
            })
        }) else {
            return (Some("no such track".into()), Vec::new());
        };
        let sent = |t: &mut Track, to: Output| {
            if let Output::Bus(bus) = to
                && !t.sends.iter().any(|s| s.to == bus)
            {
                let send = Send::new(mint_send(&t.sends), bus);
                t.sends.push(send);
            }
        };
        let edit = self.tracks_with(id, |t| match (on, dest) {
            (true, _) if goes == dest => {}
            (true, Output::Bus(_)) if dest != parent => sent(t, dest),
            (true, _) => {
                if goes != parent {
                    sent(t, goes);
                }
                t.output = if dest == parent { Output::Parent } else { dest };
            }
            (false, _) => {
                t.sends.retain(|s| Some(s.to) != dest.bus());
                if goes == dest {
                    t.output = Output::Off;
                }
            }
        });
        match edit {
            Some(payload) => self.mixed(vec![payload], "route a track", out),
            None => (None, Vec::new()),
        }
    }

    /// **A new bus from a send**: a bus, a track fed by it, and the
    /// track's send `send` turned to it (a new send after the fader when
    /// none is named), one edit.
    fn new_bus(
        &mut self,
        id: NodeId,
        send: Option<u64>,
        name: Option<String>,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let (mut tracks, mut buses, fresh) = {
            let multitrack = self.multitrack();
            (
                multitrack.tracks.clone(),
                multitrack.buses.clone(),
                clausters_document::multitrack::ids::fresh(&multitrack),
            )
        };
        let Some(at) = tracks.iter().position(|t| t.id == id) else {
            return (Some("no such track".into()), Vec::new());
        };
        let bus = NodeId(fresh + 2);
        let name = name.unwrap_or_else(|| picture::fresh_bus_name(&buses));
        buses.push(Bus::new(bus, 2).named(&name));
        let source = &mut tracks[at];
        match send.and_then(|s| source.sends.iter_mut().find(|x| x.id == s)) {
            Some(send) => send.to = bus,
            None if send.is_some() => {
                return (Some("the track has no such send".into()), Vec::new());
            }
            None => {
                let send = Send::new(mint_send(&source.sends), bus);
                source.sends.push(send);
            }
        }
        let mut fed = Track::new(NodeId(fresh), NodeId(fresh + 1));
        fed.name = Some(name);
        fed.feed = Feed::Bus(bus);
        tracks.push(fed);
        let payloads = [
            serde_json::to_value(MultitrackIntent::SetBuses { buses }),
            serde_json::to_value(MultitrackIntent::SetTracks { tracks }),
        ]
        .into_iter()
        .filter_map(Result::ok)
        .collect();
        self.mixed(payloads, "new bus from a send", out)
    }

    /// **A group over `members`**, or an empty one with none: a track that
    /// holds them, above the first of them and in the folder that held it,
    /// or after every track. With `sum` it sums them ([`Self::sum_folder`]),
    /// and without it the group is a folder. One edit.
    fn make_folder(
        &mut self,
        members: &[NodeId],
        name: Option<String>,
        sum: bool,
        beside: Option<(NodeId, bool)>,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let (mut tracks, mut buses, fresh) = {
            let multitrack = self.multitrack();
            (
                multitrack.tracks.clone(),
                multitrack.buses.clone(),
                clausters_document::multitrack::ids::fresh(&multitrack),
            )
        };
        if members.iter().any(|m| !tracks.iter().any(|t| t.id == *m)) {
            return (Some("no such track".into()), Vec::new());
        }
        let kind = if sum { "Group" } else { "Folder" };
        let name = name.unwrap_or_else(|| picture::fresh_name(kind, tracks.iter()));
        let mut folder = Track::new(NodeId(fresh), NodeId(fresh + 1));
        folder.name = Some(name);
        folder.folder = true;
        let id = folder.id;
        let first = tracks.iter().position(|t| members.contains(&t.id));
        match (beside, first) {
            // **beside a track, at its level**, made from that track's menu
            (Some((beside, below)), _) => {
                if let Err(why) = routing::place_beside(&mut tracks, folder, beside, below) {
                    return (Some(why), Vec::new());
                }
            }
            _ => {
                let holder = first.and_then(|at| {
                    let member = tracks[at].id;
                    tracks
                        .iter()
                        .find(|t| t.children.contains(&member))
                        .map(|t| t.id)
                });
                tracks.insert(first.unwrap_or(tracks.len()), folder);
                // the folder that held the first member holds the new one
                if let Some(holder) = holder
                    && let Some(held) = tracks.iter_mut().find(|t| t.id == holder)
                {
                    held.children.push(id);
                }
            }
        }
        if let Err(why) = routing::put_in_folder(&mut tracks, members, Some(id)) {
            return (Some(why), Vec::new());
        }
        if sum {
            routing::sum_on(&mut tracks, &mut buses, id, NodeId(fresh + 2));
        }
        let payloads = [
            serde_json::to_value(MultitrackIntent::SetBuses { buses }),
            serde_json::to_value(MultitrackIntent::SetTracks { tracks }),
        ]
        .into_iter()
        .filter_map(Result::ok)
        .collect();
        let label = if sum { "make a group" } else { "make a folder" };
        self.made(payloads, label, id, out)
    }

    /// **Track `id` called `name`**, or its kind's default name where
    /// `name` is empty ([`picture::fresh_name`]). One edit; a name it has
    /// already is no edit.
    fn rename_track(
        &mut self,
        id: NodeId,
        name: &str,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let mut tracks = self.multitrack().tracks.clone();
        let Some(at) = tracks.iter().position(|t| t.id == id) else {
            return (Some("no such track".into()), Vec::new());
        };
        let name = match name.trim() {
            "" => {
                let kind = picture::kind_name(&tracks[at]);
                let others = tracks.iter().filter(|t| t.id != id);
                picture::fresh_name(kind, others)
            }
            typed => typed.to_string(),
        };
        if tracks[at].name.as_deref() == Some(&name) {
            return (None, Vec::new());
        }
        tracks[at].name = Some(name);
        let Ok(payload) = serde_json::to_value(MultitrackIntent::SetTracks { tracks }) else {
            return (None, Vec::new());
        };
        self.mixed(vec![payload], "rename a track", out)
    }

    /// **A track made beside `beside`**, above it or below it and what it
    /// holds, in the folder that holds it ([`routing::place_beside`]), or
    /// under them all with none; with `notes`, a track of them. One edit.
    fn add_track(
        &mut self,
        beside: Option<NodeId>,
        below: bool,
        notes: bool,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let (mut tracks, fresh) = {
            let multitrack = self.multitrack();
            (
                multitrack.tracks.clone(),
                clausters_document::multitrack::ids::fresh(&multitrack),
            )
        };
        let mut track = Track::new(NodeId(fresh), NodeId(fresh + 1));
        track.name = Some(picture::fresh_name("Track", tracks.iter()));
        if notes {
            use clausters_document::multitrack::effects::{DEFAULT_INSTRUMENT, INSTRUMENT};
            track.instrument = Some(clausters_document::multitrack::Effect::new(
                INSTRUMENT,
                DEFAULT_INSTRUMENT,
            ));
        }
        match beside {
            Some(beside) => {
                if let Err(why) = routing::place_beside(&mut tracks, track, beside, below) {
                    return (Some(why), Vec::new());
                }
            }
            None => tracks.push(track),
        }
        let Ok(payload) = serde_json::to_value(MultitrackIntent::SetTracks { tracks }) else {
            return (None, Vec::new());
        };
        let label = if notes {
            "add a track of notes"
        } else {
            "add a track"
        };
        let answered = self.made(vec![payload], label, NodeId(fresh), out);
        // the hand holds the track it asked for, as `Add track`'s in the host,
        // so the box of notes made next is on it
        if notes && self.multitrack().track(NodeId(fresh)).is_some() {
            let held = self.hold_tracks(vec![NodeId(fresh)]);
            self.of_made.extend(held);
        }
        answered
    }

    /// **An edit that makes track `made`**, brought into view once it is
    /// made ([`Self::reveal`]).
    fn made(
        &mut self,
        payloads: Vec<Value>,
        label: &str,
        made: NodeId,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let answered = self.mixed(payloads, label, out);
        if self.multitrack().track(made).is_some() {
            let seen = self.reveal(vec![made]);
            self.of_made.extend(seen);
        }
        answered
    }

    /// **`members` put in `folder`**, or taken out of the folder that holds
    /// each with none ([`routing::put_in_folder`]). One edit.
    fn set_folder(
        &mut self,
        members: &[NodeId],
        folder: Option<NodeId>,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        if members.is_empty() {
            return (Some("no track is held".into()), Vec::new());
        }
        let mut tracks = self.multitrack().tracks.clone();
        if let Err(why) = routing::put_in_folder(&mut tracks, members, folder) {
            return (Some(why), Vec::new());
        }
        if tracks == self.multitrack().tracks {
            return (None, Vec::new());
        }
        let Ok(payload) = serde_json::to_value(MultitrackIntent::SetTracks { tracks }) else {
            return (None, Vec::new());
        };
        let label = if folder.is_some() {
            "put in a group"
        } else {
            "take out of a group"
        };
        self.mixed(vec![payload], label, out)
    }

    /// **The sum of `folder` turned on or off** (the other state with
    /// `None`): on, a bus of its own named for it feeds it and the tracks it
    /// holds that name no output go to it; off, it only holds them, and the
    /// bus goes when nothing else reads or writes it. One edit.
    pub(super) fn sum_folder(
        &mut self,
        folder: NodeId,
        sum: Option<bool>,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let (mut tracks, mut buses, fresh) = {
            let multitrack = self.multitrack();
            (
                multitrack.tracks.clone(),
                multitrack.buses.clone(),
                clausters_document::multitrack::ids::fresh(&multitrack),
            )
        };
        let Some(held) = tracks.iter().find(|t| t.id == folder) else {
            return (Some("no such folder".into()), Vec::new());
        };
        if !held.is_folder() {
            return (Some("the track is not a folder".into()), Vec::new());
        }
        let on = sum.unwrap_or(!held.sums());
        if on == held.sums() {
            return (None, Vec::new());
        }
        if on {
            routing::sum_on(&mut tracks, &mut buses, folder, NodeId(fresh));
        } else {
            let at = tracks
                .iter()
                .position(|t| t.id == folder)
                .expect("found above");
            tracks[at].route_children = false;
            tracks[at].feed = clausters_document::multitrack::Feed::Regions;
            // the bus goes with the sum when nothing else listens to it
            let before = self.multitrack().clone();
            let mut after = clausters_document::multitrack::Multitrack {
                tracks,
                ..before.clone()
            };
            routing::leave_unheard(&before, &mut after);
            (tracks, buses) = (after.tracks, after.buses);
        }
        let payloads = [
            serde_json::to_value(MultitrackIntent::SetBuses { buses }),
            serde_json::to_value(MultitrackIntent::SetTracks { tracks }),
        ]
        .into_iter()
        .filter_map(Result::ok)
        .collect();
        let label = if on {
            "convert a folder to a group"
        } else {
            "convert a group to a folder"
        };
        self.mixed(payloads, label, out)
    }

    /// **The folder a verb names**, or the first folder the hand holds.
    fn folder_named(&self, track: Option<u64>) -> Result<NodeId, String> {
        match track.map(NodeId) {
            Some(id) => Ok(id),
            None => {
                let held = self.held_tracks();
                let multitrack = self.multitrack();
                held.into_iter()
                    .find(|id| multitrack.track(*id).is_some_and(Track::is_folder))
                    .ok_or_else(|| "no folder is held".to_string())
            }
        }
    }

    /// The first of `tracks` the multitrack has not.
    fn unknown_track(&self, tracks: &[NodeId]) -> Option<NodeId> {
        let multitrack = self.multitrack();
        let mut named = tracks.iter().copied();
        named.find(|id| multitrack.track(*id).is_none())
    }

    /// **A mixer's verb**, from the window or a script.
    pub(super) fn mixer_verb(
        &mut self,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        if !self.has_document() {
            return (Some("no file is open".into()), Vec::new());
        }
        let args: Args = verb_args(values).unwrap_or_default();
        match tag {
            SOLO_EXCLUSIVE_VERB => {
                self.solo_exclusive = !self.solo_exclusive;
                return (None, Vec::new());
            }
            "add_bus" => {
                let channels = args.channels.unwrap_or(2);
                let (mut buses, fresh) = {
                    let multitrack = self.multitrack();
                    (
                        multitrack.buses.clone(),
                        clausters_document::multitrack::ids::fresh(&multitrack),
                    )
                };
                let mut bus = Bus::new(NodeId(fresh), channels);
                let named = args.name.clone().filter(|name| !name.is_empty());
                bus.name = Some(named.unwrap_or_else(|| picture::fresh_bus_name(&buses)));
                buses.push(bus);
                let Ok(payload) = serde_json::to_value(MultitrackIntent::SetBuses { buses }) else {
                    return (None, Vec::new());
                };
                return self.mixed(vec![payload], "add a bus", out);
            }
            "set_master_width" => {
                let Some(channels) = args.channels else {
                    return (
                        Some("a master's width names its channels".into()),
                        Vec::new(),
                    );
                };
                return self.master_width(channels, out);
            }
            MAKE_GROUP_VERB | MAKE_FOLDER_VERB => {
                let members: Vec<NodeId> = named(&args).unwrap_or_else(|| self.held_tracks());
                let sum = tag == MAKE_GROUP_VERB;
                let beside = args
                    .beside
                    .map(|b| (NodeId(b), args.below.unwrap_or(false)));
                return self.make_folder(&members, args.name, sum, beside, out);
            }
            RENAME_TRACK_VERB => {
                let Some(track) = args.track else {
                    return (Some("no such track".into()), Vec::new());
                };
                return self.rename_track(NodeId(track), args.name.as_deref().unwrap_or(""), out);
            }
            COMMENT_TRACK_VERB => {
                let Some(track) = args.track else {
                    return (Some("no such track".into()), Vec::new());
                };
                let comment = args.comment.as_deref().unwrap_or("");
                return self.comment_track(NodeId(track), comment, out);
            }
            ADD_TRACK_VERB => {
                let Some(beside) = args.beside else {
                    return (Some("a track is made beside a track".into()), Vec::new());
                };
                let below = args.below.unwrap_or(false);
                return self.add_track(Some(NodeId(beside)), below, false, out);
            }
            ADD_NOTES_TRACK_VERB => {
                let below = args.below.unwrap_or(false);
                return self.add_track(args.beside.map(NodeId), below, true, out);
            }
            SET_FOLDER_VERB => {
                let members: Vec<NodeId> = named(&args).unwrap_or_else(|| self.held_tracks());
                return self.set_folder(&members, args.folder.map(NodeId), out);
            }
            FOLDER_SUM_VERB => {
                return match self.folder_named(args.track) {
                    Ok(folder) => self.sum_folder(folder, args.sum, out),
                    Err(why) => (Some(why), Vec::new()),
                };
            }
            STRIP_SECTION_VERB => {
                let owner = args.owner.unwrap_or(ChainOwner::Master);
                let track = match owner {
                    ChainOwner::Master => None,
                    ChainOwner::Track(id) => Some(id),
                    _ => {
                        return (
                            Some("a strip is a track's or the master's".into()),
                            Vec::new(),
                        );
                    }
                };
                if let Some(id) = track {
                    match self.multitrack().track(id) {
                        None => return (Some("no such track".into()), Vec::new()),
                        Some(t) if !t.has_strip() => {
                            return (Some("the folder has no strip".into()), Vec::new());
                        }
                        Some(_) => {}
                    }
                }
                let there = match track {
                    None => matches!(args.section, None | Some(Section::Effects)),
                    Some(id) => args.section.is_none() || !self.vca_tracks().contains(&id),
                };
                if !there {
                    return (Some("the strip has no such section".into()), Vec::new());
                }
                return self.open_section(owner, args.section);
            }
            FOLD_VERB => return self.fold(args.track.map(NodeId), args.folded),
            FOLDER_VIEW_VERB => return self.set_folder_view(args.track.map(NodeId), args.view),
            MEASURE_SUM_VERB => return self.measure_sum(args.track.map(NodeId), out),
            HOLD_TRACKS_VERB => {
                let tracks = named(&args).unwrap_or_default();
                if let Some(id) = self.unknown_track(&tracks) {
                    return (Some(format!("no track {}", id.0)), Vec::new());
                }
                return (None, self.hold_tracks(tracks));
            }
            MOVE_TRACKS_VERB => {
                let tracks = named(&args).unwrap_or_else(|| self.held_tracks());
                return self.move_tracks(&tracks, args.before.map(NodeId), out);
            }
            HIDE_TRACKS_VERB => {
                let tracks = named(&args).unwrap_or_else(|| self.held_tracks());
                return self.hide_tracks(&tracks, args.hidden, out);
            }
            SHOW_EVERY_TRACK_VERB => return self.show_every_track(out),
            _ => {}
        }
        let Some(id) = args.track.map(NodeId) else {
            return (Some("a mixer's verb names its track".into()), Vec::new());
        };
        let Some(track) = self.multitrack().track(id).cloned() else {
            return (Some("no such track".into()), Vec::new());
        };
        let known = |bus: Option<NodeId>| -> Result<Option<NodeId>, String> {
            match bus {
                None => Ok(None),
                Some(b) if self.multitrack().bus(b).is_some() => Ok(Some(b)),
                Some(b) => Err(format!("no bus {}", b.0)),
            }
        };
        let send_at = |send: Option<u64>| -> Result<u64, String> {
            match send {
                Some(s) if track.sends.iter().any(|x| x.id == s) => Ok(s),
                Some(s) => Err(format!("the track has no send {s}")),
                None => Err("a send's verb names its send".into()),
            }
        };
        let edited: Result<(Option<Value>, &str), String> = match tag {
            "set_output" => known(args.bus.bus()).map(|_| {
                (
                    self.tracks_with(id, |t| t.output = args.bus),
                    "set a track's output",
                )
            }),
            "set_input" => known(args.bus.bus()).and_then(|bus| {
                let feed = bus.map_or(Feed::Regions, Feed::Bus);
                routing::check_feed(&track, feed)?;
                Ok((
                    self.tracks_with(id, |t| t.feed = feed),
                    "set a track's input",
                ))
            }),
            "add_send" => match known(args.to.map(NodeId)) {
                Ok(Some(to)) => {
                    let mut send = Send::new(mint_send(&track.sends), to);
                    if let Some(tap) = args.tap {
                        send.tap = tap;
                    }
                    if let Some(level) = args.level {
                        send.level = level.max(0.0);
                    }
                    if let Some(pan) = args.pan {
                        send.pan = pan;
                    }
                    send.muted = args.muted.unwrap_or(false);
                    Ok((self.tracks_with(id, |t| t.sends.push(send)), "add a send"))
                }
                Ok(None) => Err("a send names the bus it goes to".into()),
                Err(why) => Err(why),
            },
            "set_send" => send_at(args.send).and_then(|s| {
                let to = known(args.to.map(NodeId))?;
                Ok((
                    self.tracks_with(id, |t| {
                        let Some(send) = t.sends.iter_mut().find(|x| x.id == s) else {
                            return;
                        };
                        if let Some(to) = to {
                            send.to = to;
                        }
                        if let Some(tap) = args.tap {
                            send.tap = tap;
                        }
                        if let Some(level) = args.level {
                            send.level = level.max(0.0);
                        }
                        if let Some(pan) = args.pan {
                            send.pan = pan;
                        }
                        if let Some(muted) = args.muted {
                            send.muted = muted;
                        }
                    }),
                    "set a send",
                ))
            }),
            "remove_send" => send_at(args.send).map(|s| {
                (
                    self.tracks_with(id, |t| t.sends.retain(|x| x.id != s)),
                    "remove a send",
                )
            }),
            NEW_BUS_VERB => {
                if let Some(s) = args.send
                    && let Err(why) = send_at(Some(s))
                {
                    return (Some(why), Vec::new());
                }
                return self.new_bus(id, args.send, args.name, out);
            }
            "solo_safe" => {
                let safe = args.safe.unwrap_or(!track.solo_safe);
                Ok((
                    self.tracks_with(id, |t| t.solo_safe = safe),
                    "make a track solo safe",
                ))
            }
            "set_meter_tap" => match args.tap {
                Some(tap) => Ok((
                    self.tracks_with(id, |t| t.meter_tap = tap),
                    "set where a track is metered",
                )),
                None => Err("a meter's verb names its tap".into()),
            },
            _ => return (None, Vec::new()),
        };
        match edited {
            Ok((Some(payload), label)) => self.mixed(vec![payload], label, out),
            Ok((None, _)) => (None, Vec::new()),
            Err(why) => (Some(why), Vec::new()),
        }
    }

    /// **The master made `channels` wide**: one edit, which every track's
    /// output is mixed into from then on and a render writes.
    fn master_width(
        &mut self,
        channels: usize,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        if channels == 0 || channels > WIDTHS.len() {
            return (
                Some(format!("a master is 1 to {} channels wide", WIDTHS.len())),
                Vec::new(),
            );
        }
        if self.multitrack().channels == channels {
            return (None, Vec::new());
        }
        let Ok(payload) = serde_json::to_value(MultitrackIntent::SetChannels { channels }) else {
            return (None, Vec::new());
        };
        self.mixed(vec![payload], "set the master's width", out)
    }

    /// **The tracks the hand holds**, in the multitrack's order: those it
    /// holds by their headers, or, with none, the tracks of the boxes it
    /// holds.
    pub fn held_tracks(&self) -> Vec<NodeId> {
        let multitrack = self.multitrack();
        let by_header: Vec<NodeId> = multitrack
            .tracks
            .iter()
            .filter(|t| self.held_by_header.contains(&t.id))
            .map(|t| t.id)
            .collect();
        if !by_header.is_empty() {
            return by_header;
        }
        multitrack
            .tracks
            .iter()
            .filter(|t| {
                t.take_lanes
                    .iter()
                    .any(|l| l.regions.iter().any(|r| self.held.contains(&r.id)))
            })
            .map(|t| t.id)
            .collect()
    }
}
