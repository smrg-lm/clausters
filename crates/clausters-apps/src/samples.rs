//! **The window a take is drawn in**, and the measures its picture stacks --
//! what the audio editor opens ([`crate::audio`]).
//!
//! A pane owns the time axis, with the take's signal body over the files its
//! list reads, measured as a stack -- what the signal reached (`peak`) with
//! what it held inside that (`rms`) -- and edited with the catalogue's
//! three-gesture plan (a drag selects, Alt draws, Ctrl grabs one sample). The
//! picture is the catalogue's (`crate::view::catalogue`); what is
//! the application's is the window it stands in, the measures it stacks and
//! the correction a write answers with. **The take's name is not part of the
//! view**: the window's title and the list of open files say which file it is,
//! and a strip over the picture pushed it below the meter beside it.
//!
//! # The measures are one prop, not a pile of widgets
//!
//! Every view of a signal paints its own field before it draws, so two of them
//! on one rectangle are not layers: the second hides the first. Measuring twice
//! into one body is also what keeps the rest of it one thing -- one axis, one
//! ruler, one selection, one playhead, one upload of the samples.
//!
//! # The ids are the caller's
//!
//! As in the multitrack's window, the widget ids are a running host's facts
//! and come in as arguments.

use crate::view::layers::Stack;
use serde_json::{Map, Value, json};

use crate::view::catalogue::{self, Waveform};

/// **A measure stack, checked.**
///
/// A stack is written by hand, so a silent typo is a layer that quietly does not
/// appear, and an empty one is a picture that measures nothing: both are
/// refused, with the reason.
pub fn measures<S: AsRef<str>>(stack: &[S]) -> Result<Vec<String>, String> {
    let value = json!(stack.iter().map(AsRef::as_ref).collect::<Vec<_>>());
    let checked = Stack::checked(&value)?;
    Ok(checked
        .layers()
        .iter()
        .map(|layer| layer.paint.name().to_string())
        .collect())
}

/// What a take is called where it is named (a client's binding): its name,
/// or `untitled` when it has none.
pub fn label(name: Option<&str>) -> String {
    match name {
        Some(name) if !name.is_empty() => name.to_string(),
        _ => "untitled".into(),
    }
}

/// Everything a window over a take is composed from.
pub struct Window<'a> {
    /// Its interleaved channel count.
    pub channels: u32,
    /// What the picture measures, innermost last, already checked
    /// (the shared layer validator).
    pub layers: &'a Stack,
    /// The rate the axis reads its numbers with.
    pub rate: f64,
    /// The id of the take's widget.
    pub widget: i32,
    /// The axis container id, when composed as a pane.
    pub pane: Option<i32>,
    /// **Where the position cursor stands**, a frame of the take: the
    /// editor's, stated with every window so that one drawn again leaves it
    /// where the hand put it.
    pub cursor: u64,
    /// The transport-position anchor; negative hides the play cursor.
    pub playhead_at: f64,
    /// How many times as fast as it was recorded the take is played.
    pub playhead_speed: f64,
    /// What stands on the toolbar after the clock: how the take is listened
    /// to ([`crate::audio::listening::controls`]).
    pub listening: Vec<Value>,
    /// The brush tool's own menu ([`crate::audio::spectral::brush_menu`]).
    pub brush: Value,
    /// The body currently in hand.
    pub layer: &'a str,
    /// The window's title.
    pub title: &'a str,
    /// The window's size, in logical pixels.
    pub size: (i64, i64),
    /// The level meter beside the picture, once something plays the take.
    pub meter: Option<MeterAt>,
    /// **A window with no chrome**: no menu bar and no tools, for a client
    /// that composes its own around it.
    pub bare: bool,
    /// The dialogs a menu entry opens, as the window holds them, when
    /// the caller numbered them.
    pub dialogs: Option<Vec<Value>>,
    /// The channels drawn folded.
    pub folded: &'a [u32],
    /// The channels an edit acts on, when they are not all of them.
    pub edited: &'a [u32],
    /// **The spectrogram's lane, for the stacked views**: the id it is
    /// numbered with, drawn under the take's lane on the same axis. `None`
    /// is the one lane, showing whichever view `layers` is.
    pub lane: Option<i32>,
    /// **No file is open**: the window keeps its chrome and its dialogs, and
    /// where the take would be it says how to open one.
    pub empty: bool,
    /// **The take as a list of segments over files**, which the picture
    /// draws from its files: an audio editor's take lives on disk.
    pub segments: &'a Value,
    /// **The spectrogram's props**: how it analyzes and draws the take,
    /// given to every picture of it.
    pub spectrogram: Option<&'a Value>,
    /// **What a hand does over each picture**, the take's and the lane's: its
    /// drag and the region of the spectrum selected in it.
    pub hands: (&'a Map<String, Value>, &'a Map<String, Value>),
    /// **The window's time ruler** ([`crate::ruler`]), under the take, when
    /// the caller numbered it: the views over it draw no strip of their own.
    pub ruler: Option<i32>,
    /// What the time ruler counts in, the window's choice.
    pub unit: crate::ruler::Unit,
    /// How the views follow the playing cursor, the window's choice.
    pub follow: crate::follow::Follow,
    /// The strip over the views with the whole take ([`crate::overview`]).
    pub overview: Option<crate::overview::Overview>,
    /// **The take's markers**, in seconds from its start: shown on the
    /// time ruler, or on the strip of the view that carries it where the
    /// window has none.
    pub markers: &'a [clausters_document::marker::Marker],
    /// **The value rulers, on the right of the views** ([`crate::ruler`]),
    /// when the caller numbered them: the take's (its pane's, which rules
    /// the body in hand) and the spectrogram lane's. The views beside them
    /// keep no value strip of their own.
    pub value_rulers: (Option<i32>, Option<i32>),
    /// What the take's counts an amplitude in, the window's choice.
    pub value_unit: crate::ruler::ValueUnit,
    /// The bit depth its sample values are counted at, the host's own where
    /// the file is not written in whole numbers.
    pub bit_depth: Option<u32>,
}

/// What a window with no file open says where the take would be.
pub const NO_FILE: &str = "No file is open. File > New file... or File > Open file...";

/// **Where the level meter is read from**, and the id it is drawn under: the
/// first of the control buses the playback's meter writes, one per channel of
/// the editor's bus -- a running playback's facts, handed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MeterAt {
    /// The meter widget's id.
    pub widget: i32,
    /// The first control bus.
    pub bus: i32,
    /// How many channels, one column each.
    pub channels: usize,
}

/// **What the take takes when it is carried over**: sound files, which a
/// drop opens beside the ones open.
fn takes() -> Value {
    crate::kinds::takes(crate::kinds::AUDIO)
}

/// **The window**, as a GuiDef rooted at a `window` node.
///
/// The root carries no id: a GuiDef's id is the one its `/gui_def` names. A
/// script's own widgets are not composed here, for the multitrack's reason: they
/// are the client's objects, and a client appends them.
pub fn window(w: &Window<'_>) -> Value {
    if w.empty {
        return dressed(
            w,
            vec![json!({"type": "label", "id": w.widget, "text": NO_FILE,
                "align": "center", "weight": 1.0, "takes": takes()})],
        );
    }
    let mut picture = catalogue::waveform(&Waveform {
        channels: Some(w.channels.max(1)),
        measure: w.layers.to_wire(),
        ruler: w.unit.prop(),
        sample_rate: w.rate,
        // The application decides whether this file reads the transport.
        // Rebuilding a view must not re-enable another file's play cursor.
        cursor: Some(w.cursor as f64),
        playhead_at: Some(w.playhead_at),
        playhead_speed: Some(w.playhead_speed),
        ..Waveform::default()
    });
    picture.insert("id".into(), json!(w.widget));
    picture.insert("weight".into(), json!(1.0));
    picture.insert("segments".into(), w.segments.clone());
    picture.insert("takes".into(), takes());
    // A take drawn from a summary leaves the host no samples to copy: the
    // editor copies it, naming the takes the span is made of.
    picture.insert("copies".into(), json!("owner"));
    // what the secondary button opens over the take: the bar's verbs over
    // the selection
    let menu = crate::chrome::item_menu(crate::chrome::App::Audio);
    picture.insert("item_menu".into(), menu.clone());
    // the window over the take, kept with it
    crate::chrome::remember(&mut picture, "take", crate::chrome::Kept::Document);
    if !w.folded.is_empty() {
        picture.insert("folded".into(), json!(w.folded));
    }
    if !w.edited.is_empty() {
        picture.insert("edited".into(), json!(w.edited));
    }
    let spectrogram = |node: &mut serde_json::Map<String, Value>| {
        if let Some(props) = w.spectrogram.and_then(Value::as_object) {
            node.extend(props.clone());
        }
    };
    spectrogram(&mut picture);
    picture.extend(amplitude(w.layers, w.value_unit, w.bit_depth));
    picture.extend(w.hands.0.clone());
    // **The spectrogram's lane**, stacked under the take's: another view of the
    // same samples, a member of the take's axis (its selection, its cursor,
    // its play cursor) with a vertical of its own. It carries the time ruler,
    // at the bottom of the stack, and the take's lane carries none.
    let lane = w.lane.map(|id| {
        let mut lane = catalogue::waveform(&Waveform {
            channels: Some(w.channels.max(1)),
            measure: "spectrogram".into(),
            ruler: w.unit.prop(),
            sample_rate: w.rate,
            ..Waveform::default()
        });
        lane.insert("id".into(), json!(id));
        lane.insert("weight".into(), json!(1.0));
        lane.insert("segments".into(), w.segments.clone());
        lane.insert("link".into(), json!(w.pane.unwrap_or(w.widget)));
        lane.insert("takes".into(), takes());
        // A picture of the take, never a surface a hand edits samples on.
        lane.insert("editable".into(), json!(false));
        lane.insert("item_menu".into(), menu.clone());
        crate::chrome::remember(&mut lane, "spectrogram", crate::chrome::Kept::Document);
        if !w.folded.is_empty() {
            lane.insert("folded".into(), json!(w.folded));
        }
        if !w.edited.is_empty() {
            lane.insert("edited".into(), json!(w.edited));
        }
        spectrogram(&mut lane);
        lane.extend(w.hands.1.clone());
        Value::Object(lane)
    });
    // **The window's time ruler, under the take** and drawn as the mirror of
    // the multitrack's: the views over it on its axis, in its unit, with no
    // strip of their own. Without one, the bottom view carries its strip.
    let ruler = w.ruler.map(|id| {
        let mut axis = Map::new();
        axis.insert("playhead_at".into(), json!(w.playhead_at));
        let mut ruler = crate::ruler::TimeRuler {
            id,
            unit: w.unit,
            link: i64::from(w.pane.unwrap_or(w.widget)),
            rate: w.rate,
            side: crate::ruler::Side::Bottom,
            follow: w.follow,
            axis,
            menus: crate::chrome::ruler_menus(crate::chrome::App::Audio),
        };
        ruler.mark_seconds(w.markers);
        ruler
    });
    // **with no ruler of the window's, the view that carries the strip shows
    // the markers**: the spectrogram's lane at the bottom of a stack, else
    // the take's picture
    let marks = || {
        let axis = clausters_editing::markers::Seconds(w.rate);
        Value::Array(clausters_editing::markers::ruler(w.markers, &axis))
    };
    let (mut picture, mut lane) = (picture, lane);
    if ruler.is_none() {
        match lane.as_mut().and_then(Value::as_object_mut) {
            Some(lane) => {
                lane.insert("markers".into(), marks());
            }
            None => {
                picture.insert("markers".into(), marks());
            }
        }
    }
    let lane = match (lane, &ruler) {
        (Some(Value::Object(mut lane)), Some(ruler)) => {
            ruler.rule(&mut lane);
            Some(Value::Object(lane))
        }
        (lane, _) => lane,
    };
    let ruled = lane.is_none();
    let picture = if let Some(pane) = w.pane {
        let axes = picture.remove("axes").unwrap_or(Value::Null);
        // Only the horizontal axis moves to the pane. The body's vertical
        // scale is still its own, including the visual stack's domain.
        if let Some(y) = axes.get("y") {
            picture.insert("axes".into(), json!({"y": y}));
        }
        let x = axes.get("x").cloned().unwrap_or_else(|| json!({}));
        let mut pane = json!({"type": "pane", "id": pane, "weight": 1, "layer": w.layer,
            "axes": {"x": x}, "children": [picture]});
        match (&ruler, pane.as_object_mut()) {
            (Some(ruler), Some(pane)) => ruler.rule(pane),
            (None, _) if !ruled => pane["axes"]["x"]["ruler"] = json!(false),
            _ => {}
        }
        pane
    } else {
        match &ruler {
            Some(ruler) => ruler.rule(&mut picture),
            None if !ruled => {
                picture.insert("ruler".into(), json!(false));
            }
            None => {}
        }
        Value::Object(picture)
    };
    // **The value rulers, on the views' right**, beside the meter: each the
    // ruler of the view at its height, the views keeping no strip of their
    // own. They stand in a column of their own the height of the views', so
    // the time ruler under the views takes its slot in it too.
    let take_ruler = w.value_rulers.0.map(|id| crate::ruler::ValueRuler {
        id,
        rules: w.pane.unwrap_or(w.widget),
        side: crate::ruler::Side::Right,
        menu: value_menu(w.layers, w.layer),
    });
    let lane_ruler = w
        .value_rulers
        .1
        .zip(w.lane)
        .map(|(id, rules)| crate::ruler::ValueRuler {
            id,
            rules,
            side: crate::ruler::Side::Right,
            menu: crate::chrome::value_ruler_menu(
                crate::chrome::App::Audio,
                crate::ruler::Rules::Frequency,
            ),
        });
    let (mut picture, mut lane) = (picture, lane);
    if take_ruler.is_some() {
        rule_take(&mut picture);
    }
    if let (Some(_), Some(Value::Object(lane))) = (&lane_ruler, &mut lane) {
        crate::ruler::ValueRuler::rule(lane);
    }
    let overview = w.overview.map(crate::overview::Overview::widget);
    let mut stack: Vec<Value> = [overview, Some(picture), lane]
        .into_iter()
        .flatten()
        .collect();
    stack.extend(ruler.as_ref().map(|ruler| ruler.widget()));
    let picture = if stack.len() == 1 {
        stack.remove(0)
    } else {
        json!({"type": "layout", "flow": "col", "margin": 0, "weight": 1, "children": stack})
    };
    let mut children = vec![picture];
    if let Some(take_ruler) = take_ruler {
        // a slot beside the overview, so each ruler stands beside its view
        let over = w
            .overview
            .map(|_| json!({"type": "layout", "h": crate::overview::HEIGHT}));
        let mut column: Vec<Value> = over.into_iter().chain([take_ruler.widget()]).collect();
        // the lane's, or a slot for it where the lane has none
        if w.lane.is_some() {
            column.push(
                lane_ruler.map_or_else(|| json!({"type": "layout", "weight": 1}), |r| r.widget()),
            );
        }
        if let Some(ruler) = &ruler {
            column.push(json!({"type": "layout", "h": ruler.height()}));
        }
        children.push(
            json!({"type": "layout", "flow": "col", "margin": 0, "hug": true, "children": column}),
        );
    }
    // **The level, beside the take**: the editor's output measured before its
    // declick, one column per channel, read off the control buses the
    // playback's meter writes. The mark that waits is the widget's own
    // ballistics.
    if let Some(meter) = w.meter {
        let meter = json!({
            "type": "meter",
            "id": meter.widget,
            "bus": meter.bus,
            "rate": "control",
            // A control bus reads linearly unless told: this one carries an
            // amplitude, read in decibels with its ladder.
            "scale": "db",
            // its ladder on its right too, as the views' value rulers stand
            "ruler": "right",
            "channels": meter.channels,
            "frame": true,
            "weight": 1,
        });
        // a panel's margin round it, so it stands apart from the views' value
        // rulers and from the panels of the dock
        children.push(
            json!({"type": "layout", "flow": "col", "margin": "gap", "hug": true,
            "children": [meter]}),
        );
    }
    // The take, its ruler and its meter side by side, under the toolbar. The
    // ruler is an edge of the view it rules, so nothing stands between them,
    // and the meter's own margin keeps it apart.
    let body = if children.len() > 1 {
        vec![
            json!({"type": "layout", "flow": "row", "margin": 0, "gap": 0, "weight": 1,
            "children": children}),
        ]
    } else {
        children
    };
    dressed(w, body)
}

/// **What the take's ruler is told of an amplitude**: its unit, and the depth
/// its sample values are counted at; nothing while another quantity is
/// on the vertical, a spectrogram's hertz say.
pub fn amplitude(
    layers: &Stack,
    unit: crate::ruler::ValueUnit,
    bit_depth: Option<u32>,
) -> Map<String, Value> {
    let mut props = Map::new();
    if rules_of(layers) != crate::ruler::Rules::Amplitude {
        return props;
    }
    props.insert("ruler_y".into(), json!(unit.prop()));
    if let Some(depth) = bit_depth {
        props.insert("bit_depth".into(), json!(depth));
    }
    props
}

/// What is on the take's vertical, by the layer that claims it.
fn rules_of(layers: &Stack) -> crate::ruler::Rules {
    use crate::ruler::Rules;
    use crate::view::layers::Domain;
    match layers.axis_domain() {
        Ok(Some(Domain::Frequency)) => Rules::Frequency,
        // a loudness has a scale of its own, with no unit to choose
        Ok(Some(Domain::Loudness)) => Rules::Curve,
        _ => Rules::Amplitude,
    }
}

/// **The menu of the take's value ruler**, by what is on the vertical it
/// rules: the body in hand's, a curve's where `layer` is one.
pub fn value_menu(layers: &Stack, layer: &str) -> Value {
    let rules = match layer {
        "points" | "points:0" => crate::ruler::Rules::Curve,
        _ => rules_of(layers),
    };
    crate::chrome::value_ruler_menu(crate::chrome::App::Audio, rules)
}

/// **The take's view keeps no value strip of its own**: the signal, or the
/// pane and every body in it.
fn rule_take(picture: &mut Value) {
    if let Some(props) = picture.as_object_mut() {
        crate::ruler::ValueRuler::rule(props);
    }
    if let Some(children) = picture.get_mut("children").and_then(Value::as_array_mut) {
        for child in children {
            if let Some(props) = child.as_object_mut() {
                crate::ruler::ValueRuler::rule(props);
            }
        }
    }
}

/// The window around `body`: its keys and verbs, its chrome and its dialogs.
fn dressed(w: &Window<'_>, body: Vec<Value>) -> Value {
    let mut window = crate::chrome::window(
        w.title,
        w.size,
        json!({
            // **The space bar and `L` are the application's**: it plays its own
            // take through its own playback, so the host's monitor stays out.
            "plays": true,
            "keys": [clausters_editing::verbs::AUDIO_SCOPE],
            "verbs": clausters_editing::verbs::declaration(&[(
                clausters_editing::verbs::AUDIO_SCOPE, clausters_editing::verbs::AUDIO,
            )]),
            "children": body,
        }),
    );
    crate::chrome::address(&mut window, w.widget);
    // how the take is heard, then which of its views is shown
    let mut after = w.listening.clone();
    after.push(crate::chrome::icon_tool(
        crate::chrome::App::Audio,
        "next_view",
        "audio-waveform",
    ));
    if !w.bare {
        let mut menu = crate::chrome::menu(crate::chrome::App::Audio, true, true);
        crate::chrome::channel_entries(&mut menu, w.channels);
        let times = w.ruler.map(|ruler| crate::times::Times {
            ruler,
            tempo: false,
        });
        let mut bar = crate::chrome::toolbar(crate::chrome::App::Audio, true, times, after);
        crate::chrome::tool_menu(&mut bar, "tool_brush", w.brush.clone());
        crate::chrome::dress(&mut window, crate::chrome::App::Audio, menu, bar);
    }
    if let (Some(held), Some(children)) = (
        w.dialogs.clone(),
        window.get_mut("children").and_then(Value::as_array_mut),
    ) {
        children.extend(held);
    }
    window
}

/// **What a widget of this window is corrected with**: read the take again.
///
/// The picture is the server's buffer. A stroke needs nothing from here -- the
/// host wrote those cells itself and its picture moved with them -- but a write
/// made from the other side (an undo, a script) is one the host never saw, so
/// the window would keep drawing the stroke until some other reason made it
/// resolve the source again. `reload` makes the element forget what it resolved
/// and read it on the next pass. The generation pairs `/gui_ack` carries would
/// say the same more cheaply, but no client sends one and the host acts on none,
/// so this is the door that is open.
pub fn props(_widget: i32) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert("reload".into(), json!(1));
    out
}

/// [`measures`] over JSON: `{"stack": [...]}` answers `{"layers": [...]}`, or
/// `{"error"}` naming what is wrong.
pub fn measures_json(request: &str) -> String {
    let stack = serde_json::from_str::<Value>(request)
        .ok()
        .and_then(|r| r.get("stack").cloned())
        .unwrap_or(Value::Null);
    match Stack::checked(&stack) {
        Ok(layers) => json!({ "layers": layers.to_value() }).to_string(),
        Err(error) => json!({ "error": error }).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compose() -> Value {
        let layers = Stack::checked(&json!(["peak", "rms"])).unwrap();
        window(&Window {
            channels: 2,
            layers: &layers,
            rate: 48_000.0,
            widget: 9,
            pane: None,
            cursor: 0,
            playhead_at: 0.0,
            playhead_speed: 1.0,
            listening: Vec::new(),
            brush: Value::Null,
            layer: "take",
            title: "take",
            meter: None,
            size: (1000, 520),
            bare: true,
            dialogs: None,
            folded: &[],
            edited: &[],
            lane: None,
            empty: false,
            segments: &json!({"shared": 1}),
            spectrogram: None,
            hands: (&Map::new(), &Map::new()),
            ruler: None,
            unit: crate::ruler::Unit::Time,
            follow: crate::follow::Follow::Off,
            overview: None,
            markers: &[],
            value_rulers: (None, None),
            value_unit: crate::ruler::ValueUnit::Db,
            bit_depth: Some(24),
        })
    }

    /// **The value rulers stand on the views' right**, before the meter: the
    /// take's rules its pane and the lane's the lane, in a column the height
    /// of the views with the time ruler's slot under them, and no view keeps
    /// a value strip of its own.
    #[test]
    fn the_value_rulers_stand_on_the_right_of_the_views() {
        let layers = Stack::checked(&json!(["peak"])).unwrap();
        let def = window(&Window {
            channels: 2,
            layers: &layers,
            rate: 48_000.0,
            widget: 9,
            pane: Some(8),
            cursor: 0,
            playhead_at: 0.0,
            playhead_speed: 1.0,
            listening: Vec::new(),
            brush: Value::Null,
            layer: "take",
            title: "take",
            meter: Some(MeterAt {
                widget: 7,
                bus: 0,
                channels: 2,
            }),
            size: (1000, 520),
            bare: true,
            dialogs: None,
            folded: &[],
            edited: &[],
            lane: Some(10),
            empty: false,
            segments: &json!({"shared": 1}),
            spectrogram: None,
            hands: (&Map::new(), &Map::new()),
            ruler: Some(11),
            markers: &[],
            unit: crate::ruler::Unit::Time,
            follow: crate::follow::Follow::Off,
            overview: None,
            value_rulers: (Some(12), Some(13)),
            value_unit: crate::ruler::ValueUnit::Db,
            bit_depth: Some(24),
        });
        assert_eq!(def["children"][0]["gap"], 0, "an edge of the view it rules");
        let row = &def["children"][0]["children"];
        let (views, rulers, meter) = (&row[0], &row[1], &row[2]["children"][0]);
        assert_eq!(meter["frame"], true, "a ground of its own in a margin");
        assert_eq!(meter["type"], "meter", "the meter stays last");
        assert_eq!(meter["ruler"], "right", "its ladder on the right too");
        assert_eq!(meter["ruler"], "right", "its ladder on the right too");
        assert_eq!(rulers["hug"], true, "as wide as its rulers");
        let column = rulers["children"].as_array().unwrap();
        assert_eq!(column[0]["axes"]["y"]["rules"], 8, "the pane's");
        assert_eq!(column[1]["axes"]["y"]["rules"], 10, "the lane's");
        assert_eq!(column[0]["axes"]["y"]["dir"], "left", "facing the views");
        assert_eq!(
            column[2]["h"],
            json!([crate::ruler::HEIGHT, "marker_lane_h"]),
            "the time ruler's slot, its markers' lane with it"
        );
        let (pane, lane) = (&views["children"][0], &views["children"][1]);
        assert_eq!(pane["children"][0]["axes"]["y"]["strip"], false);
        assert_eq!(pane["children"][0]["ruler_y"], "db", "in the window's unit");
        assert_eq!(pane["children"][0]["bit_depth"], 24);
        assert!(lane.get("ruler_y").is_none(), "hertz, by its own scale");
        // each opens the options of what it rules
        let offers = |ruler: &Value, verb: &str| ruler["item_menu"].to_string().contains(verb);
        assert!(offers(&column[0], "amplitude_db") && !offers(&column[0], "frequency_"));
        assert!(offers(&column[1], "frequency_mel") && !offers(&column[1], "amplitude_"));
        assert!(offers(&column[0], "zoom_height_in") && offers(&column[1], "zoom_height_in"));
        assert_eq!(lane["axes"]["y"]["strip"], false);
    }

    /// **One waveform in a column**, numbered with the id it was handed, on a
    /// time ruler, with the three gestures and both measures.
    #[test]
    fn the_window_is_one_waveform_over_the_take() {
        let def = compose();
        assert_eq!(def["type"], "window");
        assert_eq!(def["flow"], "col");
        assert_eq!(def["keys"], json!(["audio"]));
        assert_eq!(def["verbs"]["audio"]["view_wave"]["keys"], json!(["W"]));
        assert_eq!(
            def["verbs"]["audio"]["view_spectrogram"]["keys"],
            json!(["S"])
        );
        assert_eq!(def["verbs"]["audio"]["view_both"]["keys"], json!(["B"]));
        assert_eq!(
            (def["w"].clone(), def["h"].clone()),
            (json!(1000), json!(520))
        );
        let children = def["children"].as_array().unwrap();
        assert_eq!(children.len(), 1);
        let take = &children[0];
        assert_eq!(take["type"], "signal");
        assert_eq!(take["id"], 9);
        assert!(take.get("buffer").is_none(), "drawn from its files");
        assert_eq!(take["segments"], json!({"shared": 1}));
        assert_eq!(take["channels"], 2);
        assert_eq!(take["measure"], "peak rms");
        assert_eq!(
            take["axes"]["x"]["cursor"], 0.0,
            "the position cursor, placed"
        );
        assert_eq!(
            take["axes"]["x"]["playhead_at"], 0.0,
            "the play cursor, anchored"
        );
        assert!(take.get("label").is_none(), "the view carries no name");
        assert_eq!(take["axes"]["x"]["unit"], "time");
        assert!(
            take["axes"]["x"].get("tempo").is_none(),
            "a take holds no tempo"
        );
        assert_eq!(
            take["gestures"],
            json!({"drag": "select", "alt": "draw", "ctrl": "sample"})
        );
    }

    /// A take with no name is called untitled.
    #[test]
    fn a_nameless_take_is_untitled() {
        assert_eq!(label(None), "untitled");
        assert_eq!(label(Some("")), "untitled");
        assert_eq!(label(Some("glide")), "glide");
    }

    /// **A correction is "read it again"**, whichever widget it names.
    #[test]
    fn a_correction_reloads_the_picture() {
        assert_eq!(Value::Object(props(9)), json!({"reload": 1}));
    }

    /// A typo and an empty stack are refused with their reason; a good stack
    /// comes back in the order it was written.
    #[test]
    fn a_measure_stack_is_checked() {
        assert_eq!(measures(&["rms", "peak"]).unwrap(), ["rms", "peak"]);
        let typo = measures(&["peak", "rsm"]).unwrap_err();
        assert!(
            typo.contains("'rsm'") && typo.contains("peak, rms"),
            "{typo}"
        );
        let empty = measures::<&str>(&[]).unwrap_err();
        assert!(empty.contains("measures something"), "{empty}");
        assert_eq!(
            measures_json(r#"{"stack": ["peak"]}"#),
            r#"{"layers":["peak"]}"#
        );
        assert!(measures_json(r#"{"stack": []}"#).contains("error"));
    }
}
