//! **The multitrack editor**: the window a multitrack opens in.
//!
//! What the editor shows is three things composed in one window, and only one
//! of them is the multitrack:
//!
//! - a **time ruler** above it, on the multitrack's own axis, which is where the
//!   position cursor is placed and nowhere else;
//! - the **multitrack** widget, which draws the rows and the boxes and draws no
//!   ruler of its own;
//! - when the multitrack can be heard, the **transport row**: rewind, play/pause,
//!   stop, and a clock reading where the multitrack is.
//!
//! That arrangement is the application's and not the widget's. A widget draws
//! one structure; an editor is what puts a structure beside the controls that
//! act on it, and a window composed differently in two places is two editors.
//!
//! # The ids are the caller's
//!
//! A widget id is a running host's fact, so the window is composed around the
//! ids it is handed. The ruler and the multitrack are always numbered, because what a
//! hand does on them has to come back to the editor that drew them. The
//! transport row's widgets are addressed by **name** ([`REWIND`], [`PLAY`],
//! [`STOP`]), so a caller that numbers id-less widgets on the way out
//! -- both clients do -- leaves them unnumbered ([`Transport::Unnumbered`]), and
//! a host composing a window for itself numbers them here
//! ([`Transport::Numbered`]).

use serde::Deserialize;
use serde_json::{Map, Value, json};

use clausters_core::timing::tempoclock::secs_to_samples;
use clausters_core::timing::tempomap::TempoMap;
use clausters_document::multitrack::Multitrack;
use clausters_editing::multitrack::{self as projection, Look};

use crate::chrome::{self, App};

pub mod calls;
pub mod dialogs;
pub mod editor;
pub mod file;
pub mod import;
pub mod operations;
pub mod rendering;
pub mod sequences;
pub mod sources;
pub mod view;

/// A multitrack the editor and its holder edit together -- a script's handle
/// and the window over it are two holders of one tree.
pub type Shared = std::sync::Arc<std::sync::Mutex<Multitrack>>;

/// `multitrack`, shared.
pub fn shared(multitrack: Multitrack) -> Shared {
    std::sync::Arc::new(std::sync::Mutex::new(multitrack))
}

/// The name of the transport row's rewind button.
pub const REWIND: &str = "transport_rewind";
/// The name of the transport row's play/pause button.
pub const PLAY: &str = "transport_play";
/// The name of the transport row's stop button.
pub const STOP: &str = "transport_stop";

/// The ids of the transport row, for a caller that numbers them itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub struct TransportIds {
    /// The row that holds the others. A client that learns the others
    /// by name after opening the window has no name for this one, and nothing
    /// is addressed to it.
    #[serde(default)]
    pub row: i32,
    /// [`REWIND`].
    pub rewind: i32,
    /// [`PLAY`].
    pub play: i32,
    /// [`STOP`].
    pub stop: i32,
}

/// Whether the window carries the transport row, and who numbers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    /// A multitrack nobody can play: it still edits, and it has nothing to play
    /// with.
    Absent,
    /// The row, with its widgets named and unnumbered -- for a caller that
    /// numbers id-less widgets when it sends the window.
    Unnumbered,
    /// The row, numbered here.
    Numbered(TransportIds),
}

/// **The master's meter is the one whose `track` is this**: an id no track
/// has, so one list says where every strip's level is read from.
pub const MASTER_METER: u64 = clausters_editing::instance::MASTER_METER;

/// Where one track's meters are read from: the control buses its level and its
/// held mark are written to, `channels` of each, the level first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub struct Meter {
    /// The track, by its id in the multitrack.
    pub track: u64,
    /// The first bus of the level run.
    pub bus: i32,
    /// How many channels each run is.
    pub channels: usize,
}

/// Everything a window over a multitrack is composed from.
pub struct Window<'a> {
    /// The multitrack.
    pub multitrack: &'a Multitrack,
    /// The rate a second lands at and which buffer each source was read into.
    pub look: &'a Look<'a>,
    /// The tempo map the multitrack holds, which is what the ruler draws its beats
    /// and bars from. It places nothing: the multitrack is in seconds.
    pub tempo: &'a TempoMap,
    /// The id of the multitrack's own widget.
    pub widget: i32,
    /// The id of the strip that rules it.
    pub ruler: i32,
    /// What that strip counts in, the window's choice.
    pub unit: crate::ruler::Unit,
    /// How the views follow the playing cursor, the window's choice.
    pub follow: crate::follow::Follow,
    /// The strip over the ruler with the whole multitrack
    /// ([`crate::overview`]).
    pub overview: Option<crate::overview::Overview>,
    /// The navigation group the multitrack and its ruler share, when the caller names
    /// one.
    pub link: Option<i64>,
    /// The position cursor, in seconds.
    pub cursor: f64,
    /// Where each track's meters are read from; empty for a multitrack nobody plays.
    pub meters: &'a [Meter],
    /// **The parameter each control of the headers shows**: the flat
    /// `track port id` triple array.
    pub params: &'a [Value],
    /// The transport row.
    pub transport: Transport,
    /// The window's title.
    pub title: &'a str,
    /// The window's size, in logical pixels.
    pub size: (i64, i64),
    /// The close form's widgets, when the holder numbered them.
    pub close_form: Option<crate::closing::Ids>,
    /// Whether the window is the work's one holder ([`crate::closing`]).
    pub asks: bool,
    /// **Whether the window saves its multitrack itself**: File has Save and
    /// Save as then. Not a multitrack opened read-only.
    pub saves: bool,
    /// The dialogs ([`dialogs`]), when the holder numbered them.
    pub dialogs: Option<&'a [Value]>,
    /// **A window with no chrome**: no menu bar and no tools, for a client
    /// that composes its own around it. The transport row stays, under the
    /// multitrack, where a window with chrome holds it in the toolbar.
    pub bare: bool,
    /// Whether no multitrack is open: the window says so in the place of its
    /// tracks and their ruler ([`crate::chrome::nothing_open`]).
    pub empty: bool,
    /// The grid a box lands on, in beats; `0` for none.
    pub grid: f64,
    /// Whether a hand snaps to that grid.
    pub snap: bool,
    /// Whether a box moves by whole steps of it, rather than onto its lines.
    pub grid_relative: bool,
    /// Whether the grid's lines are drawn down the tracks.
    pub grid_lines: bool,
    /// Which controls the tracks' headers show.
    pub headers: &'a crate::track_headers::Shown,
    /// What the tracks show of recording: `armed`, `monitors`, `recording`.
    pub recording: &'a Map<String, Value>,
    /// **The tracks whose take lanes the window shows** as rows under them.
    pub lanes: &'a [clausters_document::NodeId],
}

impl Window<'_> {
    /// **The navigation group the multitrack and its ruler share.**
    ///
    /// A ruler rules by being on the same axis as what it is beside, and an
    /// unlinked widget is a group of one keyed by itself -- so the two would pan
    /// and zoom apart. The multitrack's own widget id names the group when the caller
    /// did not name one, which is the id nothing else can collide with.
    pub fn group(&self) -> i64 {
        self.link.unwrap_or(i64::from(self.widget))
    }

    /// The position cursor in timeline samples.
    pub fn cursor_units(&self) -> f64 {
        secs_to_samples(self.cursor, self.look.rate) as f64
    }

    /// The tempo map as the wire carries it: the JSON breakpoint list, as a
    /// string, because OSC carries no arrays and a `/gui_set` of it could not be
    /// spelled otherwise.
    fn tempo_map(&self) -> String {
        serde_json::to_string(self.tempo).unwrap_or_default()
    }

    /// The changes of its tempo and its meter, which the ruler shows in a lane.
    fn changes(&self) -> Value {
        let counted = crate::tempo_panel::Counted::of(self.multitrack, true);
        Value::Array(counted.changes(self.look.rate))
    }

    /// **How its time is counted in bars and beats**: the tempo map and the
    /// bars its meters make, which the ruler and the multitrack both state.
    fn count_into(&self, props: &mut Map<String, Value>) {
        props.insert("tempo_map".into(), json!(self.tempo_map()));
        props.insert("bars".into(), json!(projection::bars(self.multitrack)));
        props.insert(
            "meter_map".into(),
            json!(projection::meter_map(self.multitrack)),
        );
    }
}

/// What the close form asks, in a multitrack's window.
pub const UNSAVED: &str = "The multitrack has changes that are not saved.";

/// **The window**, as a GuiDef rooted at a `window` node.
///
/// The ruler first, the multitrack under it and the transport row under that. The
/// root carries no id: a GuiDef's id is the one its `/gui_def` names.
///
/// **A script's own widgets are not composed here.** A client may append some
/// after the picture, and they are its objects -- a widget built over a live
/// source keeps a binding no JSON carries -- so it appends them to the children
/// this answers.
pub fn window(w: &Window<'_>) -> Value {
    let mut multitrack = Map::new();
    multitrack.insert("type".into(), json!("multitrack"));
    multitrack.insert("id".into(), json!(w.widget));
    multitrack.extend(multitrack_props(w));
    // **what the secondary button opens over a box and over a track**: the
    // bar's Region and Track menus, which no edit changes, so they are in
    // the definition and never in a correction
    multitrack.extend(chrome::item_menus(App::Multitrack));
    // the window over the tracks, kept in the multitrack's file
    crate::chrome::remember(&mut multitrack, "tracks", crate::chrome::Kept::Document);
    let overview = w.overview.map(crate::overview::Overview::widget);
    let mut children: Vec<Value> = overview
        .into_iter()
        .chain(if w.empty {
            vec![chrome::nothing_open(w.widget, crate::kinds::MULTITRACKS)]
        } else {
            vec![ruler(w), Value::Object(multitrack)]
        })
        .collect();
    let ids = match w.transport {
        Transport::Absent => None,
        Transport::Unnumbered => Some(None),
        Transport::Numbered(ids) => Some(Some(ids)),
    };
    if w.bare
        && let Some(ids) = ids
    {
        children.push(transport(ids, w.ruler));
    }
    // **The close form, held**, where the holder numbered it -- and the
    // window asks before it closes only where it is the work's one holder
    if let Some(ids) = &w.close_form {
        children.push(crate::closing::held(ids, UNSAVED));
    }
    // **The dialogs, held**: the Save as and Open forms, closed
    if let Some(held) = w.dialogs {
        children.extend(held.iter().cloned());
    }
    let mut window = crate::chrome::window(
        w.title,
        w.size,
        json!({
            "ask_close": crate::closing::asks(w.asks, w.close_form.is_some()),
            // the window's own verbs, and the scope of the key table they are in
            "keys": [editor::KEYS],
            "verbs": editor::verbs(),
            "children": children,
        }),
    );
    chrome::address(&mut window, w.widget);
    // **The chrome**: the menu bar, and the toolbar on top -- the transport
    // first, where the multitrack can be heard, then the edit tools
    if !w.bare {
        let times = crate::times::Times {
            ruler: w.ruler,
            tempo: true,
        };
        let mut bar = chrome::toolbar(App::Multitrack, ids.is_some(), Some(times), Vec::new());
        if let (Some(Some(ids)), Some(map)) = (ids, bar.as_object_mut()) {
            map.insert("id".into(), json!(ids.row));
        }
        chrome::dress(
            &mut window,
            App::Multitrack,
            chrome::menu(App::Multitrack, true, w.saves),
            bar,
        );
    }
    window
}

/// **Everything a widget of this window should be drawing**, for a correction.
///
/// Not only what a gesture touched: a correction is the answer to an edit that
/// arrived too late or was refused, which is the one case where the host's
/// whole picture of a widget is in doubt. The ruler's own state is its cursor
/// and what it counts and names, and the multitrack's is the multitrack's.
/// **Any other id is answered with nothing**: a button of the transport row or
/// the close form holds nothing a history step moves, and the multitrack's
/// props set on it -- a `weight` above all -- would stretch it to fill the
/// window.
pub fn props(w: &Window<'_>, widget: i32) -> Map<String, Value> {
    if widget == w.ruler {
        let mut out = Map::new();
        out.insert("cursor".into(), json!(w.cursor_units()));
        out.insert("ruler".into(), json!(w.unit.prop()));
        out.insert("follow".into(), json!(w.follow.prop()));
        w.count_into(&mut out);
        out.insert(
            "markers".into(),
            Value::Array(projection::markers(w.multitrack, w.look)),
        );
        out.insert(
            "spans".into(),
            Value::Array(projection::spans(w.multitrack, w.look)),
        );
        out.insert(
            "punch".into(),
            Value::Array(projection::punch(w.multitrack, w.look)),
        );
        out.insert("changes".into(), w.changes());
        return out;
    }
    if widget != w.widget {
        return Map::new();
    }
    multitrack_props(w)
}

/// The multitrack widget's props: the projection's, and what the window adds to it.
fn multitrack_props(w: &Window<'_>) -> Map<String, Value> {
    // **The multitrack's own props are the projection's**: the rows, the boxes, the
    // automations over both, their break-points, which are hidden and which
    // boxes loop. What is added here is a function of something other than the
    // multitrack.
    // The take lanes are there too, and the boxes on those the window shows.
    let mut props = projection::props_with_lanes(w.multitrack, w.look, w.lanes);
    // **Where each track's level is read from**: the control buses its meters
    // write, read by the host every frame straight out of the shared segment.
    let meters: Vec<Value> = w
        .meters
        .iter()
        .filter(|m| m.track != MASTER_METER)
        .flat_map(|m| {
            [
                json!(m.track.to_string()),
                json!(m.bus),
                json!(m.bus + m.channels as i32),
                json!(m.channels),
            ]
        })
        .collect();
    props.insert("meters".into(), Value::Array(meters));
    props.insert("params".into(), Value::Array(w.params.to_vec()));
    props.insert("weight".into(), json!(1.0));
    props.insert("sample_rate".into(), json!(w.look.rate));
    // the markers a box's edge snaps to, the ruler's
    props.insert(
        "markers".into(),
        Value::Array(projection::markers(w.multitrack, w.look)),
    );
    // ruled by the window's strip, in its unit
    time_ruler(w).rule(&mut props);
    // **The window is the reader's.** In an editor a content change is mostly
    // the reader's own edit, so the axis does not re-frame itself on one.
    props.insert("autofit".into(), json!(false));
    // The head is anchored at 0 because the counter it sweeps from is already
    // the multitrack's position.
    props.insert("playhead_at".into(), json!(0.0));
    // The ruler's beats and bars are the multitrack's own tempo map drawn over its
    // seconds: the ruler's configuration, which moves no box.
    w.count_into(&mut props);
    // **The grid is a length in beats**, read through that same map: a line
    // is a beat wherever the tempo puts it.
    props.insert("grid".into(), json!(w.grid));
    props.insert("grid_snap".into(), json!(w.snap));
    props.insert("grid_relative".into(), json!(w.grid_relative));
    props.insert("grid_lines".into(), json!(w.grid_lines));
    props.insert("header_controls".into(), json!(w.headers.names().join(" ")));
    props.extend(w.recording.clone());
    props.insert("cursor".into(), json!(w.cursor_units()));
    props.insert("link".into(), json!(w.group()));
    props
}

/// **The window's time ruler** ([`crate::ruler`]), over the multitrack: its
/// beats and bars the multitrack's tempo map, and its position cursor.
fn time_ruler(w: &Window<'_>) -> crate::ruler::TimeRuler {
    let mut axis = Map::new();
    w.count_into(&mut axis);
    // **The same anchor as the multitrack's**, because the ruler comes first:
    // a linked group is seeded by its first member, so a ruler with no
    // anchor left the whole window's head parked and only a client's later
    // `/gui_set` ever swept it.
    axis.insert("playhead_at".into(), json!(0.0));
    axis.insert("cursor".into(), json!(w.cursor_units()));
    // **what the multitrack names on its timeline**: its sections, its punch,
    // the changes of its tempo and its meter, and its markers, drawn by the
    // strip that rules it
    axis.insert(
        "spans".into(),
        Value::Array(projection::spans(w.multitrack, w.look)),
    );
    axis.insert(
        "punch".into(),
        Value::Array(projection::punch(w.multitrack, w.look)),
    );
    axis.insert("changes".into(), w.changes());
    let mut ruler = crate::ruler::TimeRuler {
        id: w.ruler,
        unit: w.unit,
        link: w.group(),
        rate: w.look.rate,
        side: crate::ruler::Side::Top,
        follow: w.follow,
        axis,
        menus: crate::chrome::ruler_menus(crate::chrome::App::Multitrack),
    };
    ruler.mark_seconds(&w.multitrack.markers);
    ruler
}

/// The free-standing strip that rules the multitrack from above.
fn ruler(w: &Window<'_>) -> Value {
    time_ruler(w).widget()
}

/// **The transport row**: rewind, play/pause, stop, and where the multitrack is.
///
/// **Rewind is not stop.** Stop goes back to the *mark* -- which is what tells
/// it from pause -- and the mark is wherever a hand last put it, so with nothing
/// else the way back to the top is finding beat zero on screen and clicking it.
/// Rewind puts the mark there, which is a statement about the cursor and not
/// about the transport.
fn transport(ids: Option<TransportIds>, ruler: i32) -> Value {
    let numbered = |mut node: Value, id: Option<i32>| {
        if let (Some(id), Some(map)) = (id, node.as_object_mut()) {
            map.insert("id".into(), json!(id));
        }
        node
    };
    let button = |label: &str, name: &str, width: f64, id: Option<i32>| {
        numbered(
            json!({"type": "button", "label": label, "name": name, "w": width,
                   "variant": "outline"}),
            id,
        )
    };
    // where the play cursor is, as on the toolbar of a window with chrome
    let clock = crate::times::Times {
        ruler,
        tempo: false,
    }
    .clock()
    .remove(0);
    let children = vec![
        button("|<", REWIND, 44.0, ids.map(|i| i.rewind)),
        button("play/pause", PLAY, 110.0, ids.map(|i| i.play)),
        button("stop", STOP, 110.0, ids.map(|i| i.stop)),
        clock,
    ];
    numbered(
        json!({"type": "layout", "flow": "row", "h": "bar_h", "gap": "gap", "children": children}),
        ids.map(|i| i.row),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use clausters_document::multitrack::{Content, Region, Tempo, Track};
    use clausters_document::{Beat, NodeId, Second, SourceId};
    use std::collections::HashMap;

    /// One track holding one box, at a tempo of two beats a second.
    fn multitrack() -> Multitrack {
        let region = Region::new(
            NodeId(3),
            Second(4.0),
            Second(4.0),
            Content::Unknown(Value::Null),
        );
        let mut track = Track::new(NodeId(1), NodeId(2));
        track.take_lanes[0].regions.push(region);
        let mut multitrack = Multitrack::default();
        multitrack.tracks.push(track);
        multitrack.tempo.push(Tempo::at(Beat(0.0), 2.0));
        multitrack
    }

    fn compose<T>(transport: Transport, cursor: f64, f: impl FnOnce(&Window<'_>) -> T) -> T {
        let multitrack = multitrack();
        let tempo = projection::tempo_map(&multitrack);
        let table: HashMap<SourceId, i64> = HashMap::new();
        let look = Look {
            rate: 48_000.0,
            sources: &table,
            policies: Default::default(),
        };
        let meters = [Meter {
            track: 1,
            bus: 20,
            channels: 2,
        }];
        f(&Window {
            multitrack: &multitrack,
            look: &look,
            tempo: &tempo,
            widget: 7,
            ruler: 8,
            unit: crate::ruler::Unit::Beats,
            follow: crate::follow::Follow::Off,
            overview: None,
            link: None,
            cursor,
            meters: &meters,
            params: &[],
            transport,
            title: "multitrack",
            size: (1080, 560),
            close_form: None,
            asks: false,
            saves: false,
            dialogs: None,
            bare: false,
            empty: false,
            grid: crate::DEFAULT_GRID,
            snap: true,
            grid_relative: false,
            grid_lines: true,
            headers: &crate::track_headers::Shown::default(),
            recording: &Map::new(),
            lanes: &[],
        })
    }

    /// **A window with no file open says so where its tracks would be**, and
    /// takes the files they would.
    #[test]
    fn a_window_with_no_file_says_so_in_the_place_of_its_tracks() {
        let bare = compose(Transport::Unnumbered, 0.0, |w| {
            window(&Window { empty: true, ..*w })
        });
        let children = bare["children"].as_array().unwrap();
        assert!(
            children
                .iter()
                .all(|c| c["type"] != "multitrack" && c["type"] != "field")
        );
        let line = children.last().unwrap();
        assert_eq!(
            (&line["id"], &line["text"]),
            (&json!(7), &json!(chrome::NO_FILE))
        );
        assert!(
            line["takes"].is_object() || line["takes"].is_array(),
            "{line}"
        );
    }

    /// **A ruler above the multitrack, on its axis, and the transport under it.**
    #[test]
    fn the_window_is_a_ruler_above_the_multitrack_and_the_transport_below() {
        let def = compose(Transport::Unnumbered, 0.0, window);
        assert_eq!(def["type"], "window");
        assert_eq!(def["flow"], "col");
        let children = def["children"].as_array().unwrap();
        assert_eq!(children.len(), 4);
        let (bar, ruler, multitrack) = (&children[0], &children[2], &children[3]);
        assert_eq!(children[1]["type"], "separator", "the tools end in a line");
        assert_eq!(ruler["type"], "field");
        assert_eq!(ruler["id"], 8);
        assert_eq!(multitrack["type"], "multitrack");
        assert_eq!(multitrack["id"], 7);
        assert_eq!(
            ruler["axes"]["x"]["link"], multitrack["link"],
            "one axis, not two"
        );
        assert_eq!(ruler["axes"]["x"]["unit"], "beats");
        assert_eq!(
            ruler["axes"]["x"]["playhead_at"], multitrack["playhead_at"],
            "the first member seeds the group's anchor, so the ruler states it too"
        );
        // **The transport heads the toolbar**, every application's by its
        // verbs, then where a pass ends, the clock and the edit tools
        let tools = bar["children"].as_array().unwrap();
        let shown: Vec<&str> = tools.iter().filter_map(|c| c["shows"].as_str()).collect();
        assert_eq!(
            shown,
            [
                "playhead",
                "tempo",
                "meter",
                "sel_start",
                "sel_end",
                "sel_len"
            ]
        );
        let verbs: Vec<&str> = tools.iter().filter_map(|c| c["verb"].as_str()).collect();
        assert_eq!(
            verbs,
            [
                "to_start",
                "pause",
                "stop",
                "record",
                "to_end",
                "loop",
                "stop_at_end",
                "metronome",
                "count_in",
                "pre_roll",
                "punch",
                "snap",
                "zoom_time_out",
                "zoom_time_in",
                "zoom_height_out",
                "zoom_height_in",
            ]
        );
        assert!(
            bar.get("id").is_none() && tools[0].get("id").is_none(),
            "numbered by whoever sends it"
        );
        assert_eq!(def["main"], 7, "the menu's verbs address the multitrack");
        assert!(def["menu"].is_array());
        // **Bare, there is no chrome**, and the row is under the multitrack
        let bare = compose(Transport::Unnumbered, 0.0, |w| {
            window(&Window { bare: true, ..*w })
        });
        assert!(bare.get("menu").is_none());
        assert_eq!(bare["main"], 7, "a script's verbs address the multitrack");
        let children = bare["children"].as_array().unwrap();
        assert_eq!(children[1]["type"], "multitrack");
        let names: Vec<&str> = children[2]["children"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|c| c["name"].as_str())
            .collect();
        assert_eq!(names, [REWIND, PLAY, STOP]);
    }

    /// A multitrack nobody can play has no transport row.
    #[test]
    fn a_multitrack_nobody_plays_has_no_transport() {
        let def = compose(Transport::Absent, 0.0, window);
        let names = def["children"][0]["children"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c.get("name").is_some())
            .count();
        assert_eq!(names, 0, "the toolbar holds the edit tools alone");
    }

    /// **A host composing a window for itself numbers the transport**, which
    /// the editor reads by id; the tools it numbers on the way out, as a
    /// client does.
    #[test]
    fn a_window_numbered_here_leaves_no_widget_without_an_id() {
        let ids = TransportIds {
            row: 9,
            rewind: 10,
            play: 11,
            stop: 12,
        };
        let def = compose(Transport::Numbered(ids), 0.0, window);
        fn unnumbered(node: &Value) -> usize {
            let own = usize::from(node.get("id").is_none());
            own + node["children"]
                .as_array()
                .map_or(0, |c| c.iter().map(unnumbered).sum())
        }
        fn named_unnumbered(node: &Value) -> usize {
            let own = usize::from(node.get("name").is_some() && node.get("id").is_none());
            own + node["children"]
                .as_array()
                .map_or(0, |c| c.iter().map(named_unnumbered).sum())
        }
        assert_eq!(named_unnumbered(&def), 0, "the transport, numbered here");
        // **The tools are not**: what a tool does is the host's to perform, so
        // it is numbered as any id-less widget is, by whoever sends the window
        assert!(unnumbered(&def) > 1);
    }

    /// **The multitrack's props are the projection's and the window's**: the rows
    /// and boxes, the meters as the widget's quadruples, and a cursor in
    /// seconds that crosses to samples by the rate alone, whatever the tempo.
    #[test]
    fn the_multitrack_is_drawn_from_the_projection_and_the_window() {
        let props = compose(Transport::Absent, 2.0, |w| props(w, w.widget));
        assert!(props.contains_key("tracks") && props.contains_key("clips"));
        assert_eq!(props["meters"], json!(["1", 20, 22, 2]));
        assert_eq!(
            props["cursor"],
            json!(96_000.0),
            "two seconds, at two beats a second or at any other tempo"
        );
        assert_eq!(
            props["link"],
            json!(7),
            "the multitrack's own id names the group"
        );
        assert_eq!(
            props["grid"],
            json!(crate::DEFAULT_GRID),
            "a grid in beats, read through the tempo map beside it"
        );
        let other = compose(Transport::Absent, 0.0, |w| super::props(w, w.widget + 50));
        assert!(
            other.is_empty(),
            "a widget that is neither the multitrack nor its ruler is answered with nothing"
        );
        let ruler = compose(Transport::Absent, 0.0, |w| super::props(w, w.ruler));
        assert_eq!(
            Value::Object(ruler),
            json!({"cursor": 0.0, "ruler": "beats", "follow": "off", "markers": [], "spans": [],
                   "punch": [],
                   "changes": [0.0, "120", "fixed", 0, 0.0, "4/4", "implied", 0],
                   "tempo_map": props["tempo_map"], "bars": [], "meter_map": []}),
            "the ruler's state is its cursor, the top as a multitrack opens, its unit, \
             how the views follow the cursor, how its time is counted and where that \
             changes, and the markers, the sections and the punch it names"
        );
    }
}
