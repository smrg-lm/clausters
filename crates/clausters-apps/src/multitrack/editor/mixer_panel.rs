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

use super::comment::COMMENT_TRACK_VERB;
use super::parameters::{SAFE, SOLO};
use super::tracks_panel::{
    HIDE_TRACKS_VERB, HOLD_TRACKS_VERB, MOVE_TRACKS_VERB, SHOW_EVERY_TRACK_VERB,
};
use super::*;
use crate::effects::{EFFECTS, INSTRUMENTS};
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
];

/// The tracks one page of the mixer shows.
pub const STRIPS: usize = 8;

/// The sends a strip shows.
pub const SENDS: usize = 4;

/// The destinations the routing grid shows: the master and the buses.
pub const DESTINATIONS: usize = 9;

/// The loudness meters' scale, in LUFS.
const LUFS: (f64, f64) = (-60.0, 0.0);
/// The loudness range's scale, in LU: a range past it is a programme made of
/// parts to be measured apart.
const LU: (f64, f64) = (0.0, 20.0);
/// **The master's loudness meters**, in the order of their buses
/// (`clausters_core::graphs::mixer::LOUDNESS_PORTS`): the widget's part of the
/// name, its caption, what it reads and its scale. They are readings of one
/// signal, so each is a meter of its own, named as EBU Tech 3341 and 3342
/// name them, and never the columns of a stereo pair.
const LOUDNESS: [(&str, &str, &str, (f64, f64)); 4] = [
    (
        "momentary",
        "M",
        "Momentary loudness, the last 400 ms",
        LUFS,
    ),
    ("short_term", "S", "Short-term loudness, the last 3 s", LUFS),
    (
        "integrated",
        "I",
        "Integrated loudness, since playback started",
        LUFS,
    ),
    (
        "range",
        "LRA",
        "Loudness range in LU, since playback started",
        LU,
    ),
];
/// **How the loudness meter is coloured**, in LUFS: under EBU R 128's
/// programme loudness (-23) low, from it to 5 LU over it the middle, louder
/// the top.
const LUFS_ZONES: [(f64, &str); 3] = [
    (-60.0, "meter_low"),
    (-23.0, "meter_mid"),
    (-18.0, "meter_high"),
];

/// How tall a strip's fader and meter stand.
const FADER_HEIGHT: &str = "fader_h";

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

/// What a tap is called, in its order.
const TAPS: [(&str, Tap); 3] = [
    ("Pre effects", Tap::PreEffects),
    ("Pre fader", Tap::PreFader),
    ("Post fader", Tap::PostFader),
];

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
];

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

fn cell_name(n: usize, c: usize) -> String {
    format!("{PREFIX}:r{n}:{c}")
}

/// **Every widget of the mixer, by name**, for the holder to number with
/// its dialogs.
#[must_use]
pub fn mixer_names() -> Vec<String> {
    let mut names = vec![PAGE.to_string()];
    names.extend(super::links_panel::names());
    for part in ["fx", "width", "pan", "level", "db", "meter"]
        .into_iter()
        .chain(LOUDNESS.map(|(part, ..)| part))
    {
        names.push(format!("{MASTER}:{part}"));
    }
    for n in 0..STRIPS {
        names.extend(PARTS.iter().map(|part| strip_name(n, part)));
        for k in 0..SENDS {
            names.push(send_name(n, k));
            names.push(tap_name(n, k));
        }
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
}

/// The tracks a verb names, when it names any.
fn named(args: &Args) -> Option<Vec<NodeId>> {
    let ids = args.tracks.as_ref()?;
    Some(ids.iter().copied().map(NodeId).collect())
}

/// One widget of the mixer: its name, its type and its props.
pub(super) type Shown = (String, &'static str, Map<String, Value>);

/// What the mixer's widgets are made from: each track of the page with the
/// sends its strip shows and whether it has an instrument's row, how many strips there are, and the routing's.
type Layout = (Vec<(u64, bool, Vec<u64>)>, usize, Vec<Option<NodeId>>);

/// A strip's switch: its part, its words, its tip and the port of the track
/// it shows.
type Switch = (&'static str, &'static str, &'static str, &'static str);

/// **A strip's switches**, in the order they stand; a VCA's has the first two.
const SWITCHES: [Switch; 3] = [
    ("mute", "M", "Mute", MUTE),
    ("solo", "S", "Solo", SOLO),
    ("safe", "Safe", "Solo safe", SAFE),
];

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

/// **A strip's fader**: its scale at its left, and its level read and typed in
/// the field under it.
fn fader(value: Value) -> Map<String, Value> {
    let mut fader = level(value);
    fader.insert("vertical".into(), json!(1));
    fader.insert("readout".into(), json!(0));
    fader.insert("ruler".into(), json!("left"));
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
        let fx_text = |effects: &[clausters_document::multitrack::Effect]| {
            if effects.is_empty() {
                "No effects".to_string()
            } else {
                effects
                    .iter()
                    .map(|e| e.name.clone().unwrap_or_else(|| e.def.clone()))
                    .collect::<Vec<_>>()
                    .join(", ")
            }
        };
        // a frozen track's are in its render
        let chain_text = |track: &Track| {
            let effects = fx_text(&track.effects);
            match track.frozen {
                Some(_) => format!("Frozen: {effects}"),
                None => effects,
            }
        };
        let meter = |bus: i64, channels: usize| {
            props(&[
                ("bus", json!(bus)),
                ("rate", json!("control")),
                ("scale", json!("db")),
                ("channels", json!(channels)),
            ])
        };
        let mut out: Vec<Shown> = Vec::new();
        let pages = self.multitrack().tracks.len().div_ceil(STRIPS).max(1);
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
        out.push((
            format!("{MASTER}:fx"),
            "button",
            props(&[
                ("label", json!(fx_text(&master.effects))),
                ("tip", json!("Effects")),
            ]),
        ));
        // how wide it is: what every track is mixed into and a render writes
        out.push((
            format!("{MASTER}:width"),
            "choice",
            props(&[
                ("options", json!(WIDTHS)),
                ("index", json!(self.multitrack().channels.max(1) - 1)),
            ]),
        ));
        out.push((
            format!("{MASTER}:pan"),
            "knob",
            props(&[
                ("label", json!("Pan")),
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
        out.push((format!("{MASTER}:meter"), "meter", meter(bus, channels)));
        // **the loudness of what it plays**, in LUFS graded around EBU R
        // 128's -23, and its range
        for (n, (part, caption, tip, (min, max))) in LOUDNESS.into_iter().enumerate() {
            let Some(bus) = self.loudness else { break };
            out.push((
                format!("{MASTER}:{part}"),
                "meter",
                props(&[
                    ("label", json!(caption)),
                    ("tip", json!(tip)),
                    ("bus", json!(bus + n as i32)),
                    ("rate", json!("control")),
                    ("scale", json!("linear")),
                    ("min", json!(min)),
                    ("max", json!(max)),
                    ("hold", json!(0.0)),
                    ("reading", json!(true)),
                    (
                        "zones",
                        if max > 0.0 {
                            json!([[min, "meter_low"]])
                        } else {
                            json!(LUFS_ZONES)
                        },
                    ),
                ]),
            ));
        }
        // each strip
        // **what a strip's input is**, said on its choice: a bus's track reads
        // its bus where a track reads its regions
        let mut inputs = vec!["In: regions".to_string()];
        inputs.extend(labels.iter().map(|l| format!("In: {l}")));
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
                let toggle = props(&[
                    ("label", json!(label)),
                    ("tip", json!(tip)),
                    ("value", self.shows_port(shown)),
                ]);
                (at(part), "toggle", toggle)
            };
            out.push((
                at("name"),
                "label",
                props(&[("text", json!(picture::label(&track)))]),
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
            let input = track.feed.bus().and_then(bus_index).map_or(0, |i| i + 1);
            out.push((
                at("input"),
                "choice",
                props(&[("options", json!(inputs)), ("index", json!(input))]),
            ));
            if let Some(instrument) = self.instrument_row(&self.multitrack(), track.id) {
                out.push((
                    at("instrument"),
                    "button",
                    props(&[
                        ("label", json!(crate::effects::called(&instrument))),
                        ("tip", json!("What plays the track's notes")),
                    ]),
                ));
            }
            out.push((
                at("fx"),
                "button",
                props(&[
                    ("label", json!(chain_text(&track))),
                    ("tip", json!("Effects")),
                ]),
            ));
            out.push((
                at("send"),
                "button",
                props(&[("label", json!("Add a send...")), ("menu", json!(adds))]),
            ));
            for (k, send) in track.sends.iter().take(SENDS).enumerate() {
                let to = bus_index(send.to).map_or_else(|| "?".to_string(), |i| labels[i].clone());
                out.push((
                    send_name(n, k),
                    "knob",
                    props(&[
                        ("label", json!(format!("To {to}"))),
                        ("min", json!(gain_min)),
                        ("max", json!(gain_max)),
                        ("warp", json!("fader")),
                        (
                            "value",
                            self.shows_port(Parameter::send(track.id, send.id, GAIN)),
                        ),
                    ]),
                ));
                let tap = TAPS.iter().position(|(_, t)| *t == send.tap).unwrap_or(2);
                out.push((
                    tap_name(n, k),
                    "choice",
                    props(&[
                        ("options", json!(TAPS.map(|(n, _)| n))),
                        ("index", json!(tap)),
                        ("tip", json!("Send point")),
                    ]),
                ));
            }
            out.push((
                at("pan"),
                "knob",
                props(&[
                    ("label", json!("Pan")),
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
            out.push((at("meter"), "meter", meter(bus, channels)));
            // where the meter reads the strip, one of the taps a send reads at
            let point = TAPS
                .iter()
                .position(|(_, t)| *t == track.meter_tap)
                .unwrap_or(2);
            out.push((
                at("point"),
                "choice",
                props(&[
                    ("options", json!(TAPS.map(|(n, _)| n))),
                    ("index", json!(point)),
                    ("tip", json!("Meter point")),
                ]),
            ));
            out.extend(SWITCHES.iter().map(|switch| switched(&track, switch)));
            let (goes, choices) = &reaches[&track.id];
            let options: Vec<String> = choices.iter().map(|(l, _)| format!("Out: {l}")).collect();
            out.push((
                at("output"),
                "choice",
                props(&[
                    ("options", json!(options)),
                    ("index", json!(output_at(choices, track.output, *goes))),
                    ("tip", json!("Output")),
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
        let strip = |title: Value, children: Vec<Option<Value>>| -> Value {
            let mut all = vec![title];
            all.extend(children.into_iter().flatten());
            json!({"type": "layout", "flow": "col", "frame": true, "hug": true,
                "margin": "pad", "gap": "gap_xs", "children": all})
        };
        // widgets side by side, as many as there are, **packed**: each as
        // wide as what it shows (a send's level beside its tap's choice),
        // never an equal share that cuts the wider one
        let row = |widgets: Vec<Option<Value>>| -> Value {
            json!({"type": "layout", "flow": "row", "margin": 0, "gap": "gap_xs", "hug": true,
                "pack": true, "children": (widgets.into_iter().flatten().collect::<Vec<_>>())})
        };
        let fader = |level: Option<Value>, meter: Option<Value>| -> Value {
            json!({"type": "layout", "flow": "row", "margin": 0, "gap": "gap_xs",
                "h": FADER_HEIGHT, "children": ([level, meter].into_iter().flatten().collect::<Vec<_>>())})
        };
        // **the master first**, on the left, where the strips begin
        let master = |part: &str| widget(&format!("{MASTER}:{part}"));
        let readings: Vec<Value> = LOUDNESS
            .iter()
            .filter_map(|(part, ..)| master(part))
            .collect();
        let lufs = (!readings.is_empty()).then(|| {
            json!({"type": "layout", "flow": "col", "margin": 0, "gap": 0, "hug": true,
                "h": FADER_HEIGHT, "children": [
                    {"type": "label", "text": "LUFS", "muted": 1},
                    {"type": "layout", "flow": "row", "margin": 0, "gap": "gap_xs",
                        "hug": true, "pack": true, "children": readings}]})
        });
        let mut strips: Vec<Value> = vec![strip(
            json!({"type": "label", "text": "Master"}),
            vec![
                master("fx"),
                master("width"),
                master("pan"),
                Some(row(vec![
                    Some(fader(master("level"), master("meter"))),
                    lufs,
                ])),
                master("db"),
            ],
        )];
        let page = self.mixer_page();
        let vcas = self.vca_tracks();
        for (n, (_, track)) in page.iter().enumerate() {
            let at = |part: &str| widget(&strip_name(n, part));
            if vcas.contains(&track.id) {
                strips.push(strip(
                    at("name").unwrap_or(Value::Null),
                    vec![
                        Some(json!({"type": "label", "text": "VCA", "muted": 1})),
                        Some(row(vec![at("mute"), at("solo")])),
                        Some(fader(at("level"), None)),
                        at("db"),
                    ],
                ));
                continue;
            }
            let mut children = vec![at("input"), at("instrument"), at("fx")];
            // each send its level and its tap
            for k in 0..track.sends.len().min(SENDS) {
                children.push(Some(row(vec![
                    widget(&send_name(n, k)),
                    widget(&tap_name(n, k)),
                ])));
            }
            children.extend([
                at("send"),
                Some(row(vec![
                    at("pan"),
                    Some(
                        json!({"type": "layout", "flow": "col", "margin": 0, "gap": "gap_xs",
                        "hug": true, "children": ([at("mute"), at("solo"), at("safe")]
                            .into_iter().flatten().collect::<Vec<_>>())}),
                    ),
                ])),
                Some(fader(at("level"), at("meter"))),
                at("db"),
                at("point"),
                at("output"),
            ]);
            strips.push(strip(at("name").unwrap_or(Value::Null), children));
        }
        let mut mixer = Vec::new();
        mixer.extend(widget(PAGE));
        mixer.push(
            json!({"type": "layout", "flow": "row", "margin": 0, "gap": "gap_sm",
            "hug": true, "children": strips}),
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
        let head = |text: String| json!({"type": "label", "text": text, "muted": 1});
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
            json!({"type": "label", "muted": 1,
                "text": "A lit cell: the track reaches it, by its output (Out) or a send (Send)"}),
            crate::panels::unstretched(
                json!({"type": "layout", "flow": "grid", "cols": columns + 1, "margin": 0,
                    "gap": "gap_sm", "hug": true, "children": grid}),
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
    /// sends each shows, the buses.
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
                    )
                })
                .collect(),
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
        let bus_at =
            |index: usize| -> Option<NodeId> { buses.get(index.checked_sub(1)?).map(|b| b.id) };
        let edited = match part {
            "fx" => return Some(self.show_chain(ChainOwner::Track(id), EFFECTS, out)),
            // the panel over the track, its instrument chosen and the
            // browser at what may take its place
            "instrument" => {
                let shown = self.show_chain(ChainOwner::Track(id), INSTRUMENTS, out);
                let rows = self.rows_of(ChainOwner::Track(id)).unwrap_or_default();
                self.fx.choose(&rows, 0);
                return Some(shown);
            }
            "input" => {
                let feed = bus_at(index?).map_or(Feed::Regions, Feed::Bus);
                self.tracks_with(id, |t| t.feed = feed)
                    .map(|p| (vec![p], "set a track's input"))
            }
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
                let picked = picked.strip_prefix(SEND_TO)?;
                if picked == TO_NEW {
                    return Some(self.new_bus(id, None, None, out));
                }
                let i: usize = picked.parse().ok()?;
                let to = buses.get(i)?.id;
                self.tracks_with(id, |t| {
                    let send = Send::new(mint_send(&t.sends), to);
                    t.sends.push(send);
                })
                .map(|p| (vec![p], "add a send"))
            }
            // where its meter reads it
            "point" => {
                let tap = TAPS[index?.min(TAPS.len() - 1)].1;
                self.tracks_with(id, |t| t.meter_tap = tap)
                    .map(|p| (vec![p], "set where a track is metered"))
            }
            // where a send reads its track
            send if send.starts_with('t') => {
                let k: usize = send[1..].parse().ok()?;
                let tap = TAPS[index?.min(TAPS.len() - 1)].1;
                self.tracks_with(id, |t| {
                    if let Some(send) = t.sends.get_mut(k) {
                        send.tap = tap;
                    }
                })
                .map(|p| (vec![p], "set a send"))
            }
            _ => None,
        };
        let (payloads, label) = edited?;
        Some(self.mixed(payloads, label, out))
    }

    /// **The effects' panel over `owner`'s chain**, shown from its top, its
    /// browser at `kind`: what the button asked of is what is seen, however
    /// the panel was left.
    fn show_chain(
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
    /// holds, in the folder that holds it ([`routing::place_beside`]). One
    /// edit.
    fn add_track(
        &mut self,
        beside: NodeId,
        below: bool,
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
        if let Err(why) = routing::place_beside(&mut tracks, track, beside, below) {
            return (Some(why), Vec::new());
        }
        let Ok(payload) = serde_json::to_value(MultitrackIntent::SetTracks { tracks }) else {
            return (None, Vec::new());
        };
        self.made(vec![payload], "add a track", NodeId(fresh), out)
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
                return self.add_track(NodeId(beside), args.below.unwrap_or(false), out);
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
            "set_input" => known(args.bus.bus()).map(|bus| {
                let feed = bus.map_or(Feed::Regions, Feed::Bus);
                (
                    self.tracks_with(id, |t| t.feed = feed),
                    "set a track's input",
                )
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
