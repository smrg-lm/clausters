//! **What a script says the multitrack is**: the props in, and the reports out.
//!
//! One direction is the wire's lists becoming this widget's own -- the tracks,
//! the boxes, the curves, the layers, the break-points and the names that tell
//! a minted word from the multitrack's own id -- and the other is every payload a
//! gesture leaves. They are one module because they are one contract read from
//! either end: a report is written in exactly the shape the prop it answers
//! would take, so applying what came back is the identity.

use super::*;

/// One JSON scalar as the OSC primitive it is -- **flat primitives at the
/// boundary**, which is what every edit-back payload here rides as.
pub(super) fn json_arg(v: Value) -> OscType {
    match v {
        Value::String(s) => OscType::String(s),
        Value::Number(n) if n.is_i64() => OscType::Int(n.as_i64().unwrap_or(0) as i32),
        // **A double, not a float**: these are positions in samples, and an
        // `f32` holds a whole sample only up to 2^24 of them -- under six
        // minutes at 48 kHz -- so a box past that came back somewhere else.
        other => OscType::Double(other.as_f64().unwrap_or(0.0)),
    }
}

/// The **body element** a box of samples is drawn through: the signal element
/// this build already has, named onto one server buffer and given the
/// presentation the widget asked for.
///
/// It is built through the ordinary constructor rather than by naming fields,
/// so a box's picture and a standalone `signal` are the same product of the
/// same props -- which is what keeps them from drifting when either grows a
/// prop. A body carries no chrome: the ruler, the gutter and the navigation
/// belong to the view that placed it.
pub(super) fn take_body(bufnum: i32, view: Presentation) -> SignalElement {
    let mut props = Map::new();
    props.insert("buffer".into(), Value::from(bufnum));
    props.insert("view".into(), Value::from(view.name()));
    crate::host::elements::build::signal_element(&props, &[]).unwrap_or_else(|_| {
        // The props above are this function's own and cannot be refused; the
        // fallback exists so a constructor that grows a rule does not take the
        // whole picture down with it.
        crate::host::elements::build::signal_element(&Map::new(), &[])
            .expect("a bare signal element")
    })
}

/// **The body a take drawn from its file is drawn through**: the signal
/// element over `list` (a `segments` list, the take's file and its peaks),
/// in the presentation the widget asked for, its analysis kept beside its
/// peaks where `keep` says so. `None` for a list that does not read.
pub(super) fn take_list_body(
    list: &Value,
    view: Presentation,
    keep: bool,
) -> Option<SignalElement> {
    let mut props = Map::new();
    if keep {
        props.insert("keep_analysis".into(), Value::from(true));
    }
    props.insert("segments".into(), list.clone());
    props.insert("view".into(), Value::from(view.name()));
    crate::host::elements::build::signal_element(&props, &[]).ok()
}

/// The `lists` prop: each source's list, by the number its boxes name it by.
pub(super) fn parse_lists(v: &Value) -> HashMap<i32, Value> {
    let v = match v {
        Value::String(text) => serde_json::from_str(text).unwrap_or(Value::Null),
        other => other.clone(),
    };
    v.as_object()
        .into_iter()
        .flatten()
        .filter_map(|(n, list)| Some((n.parse().ok()?, list.clone())))
        .collect()
}

pub(crate) fn build(
    props: &Map<String, Value>,
    _blobs: &[Vec<u8>],
) -> Result<Box<dyn Element>, String> {
    Ok(Box::new(from_props(props)))
}

/// The props a `multitrack` node carries, read once -- shared by the constructor
/// and by the tests beside it.
/// The `header_w` prop: logical pixels, held to its bounds.
fn header_w(v: &Value) -> Option<f32> {
    v.as_f64()
        .filter(|w| *w > 0.0)
        .map(|w| (w as f32).clamp(MIN_HEADER_W, MAX_HEADER_W))
}

/// The `header_controls` prop: the names of those shown.
fn header_controls(v: &Value) -> Option<Vec<String>> {
    (!v.is_null()).then(|| names_of(v))
}

pub(super) fn from_props(props: &Map<String, Value>) -> Multitrack {
    let curves = parse_curves(props);
    let layers = parse_layers(props);
    let mut made = Multitrack {
        unshown: std::collections::HashMap::new(),
        tracks: parse_tracks(props),
        drawn_px: std::cell::Cell::new(0.0),
        drawn_h: std::cell::Cell::new(0.0),
        covered: std::cell::Cell::new(0.0),
        revealed: Vec::new(),
        seen: std::cell::Cell::new((0.0, 1.0)),
        clips: parse_clips(props),
        track: None,
        bodies: curve_bodies(&curves, &layers, &parse_points(props)),
        curves,
        layers,
        layer: props.get("layer").and_then(Value::as_str).and_then(named),
        hidden: parse_hidden(props),
        off: parse_names(props, "off"),
        resting: parse_names(props, "resting"),
        loops: parse_names(props, "loops"),
        silent: parse_names(props, "silent").into_iter().collect(),
        locked: parse_names(props, "locked").into_iter().collect(),
        frozen: props.get("frozen").map(names_of),
        record_safe: props.get("record_safe").map(names_of).unwrap_or_default(),
        automating: parse_names(props, "automating"),
        curves_armed: props.get("curves_armed").map(names_of),
        effects: props.get("effects").map(chains_of),
        naming: None,
        boxless: parse_names(props, "boxless"),
        automated: props
            .get("automated")
            .map(parse_automated)
            .unwrap_or_default(),
        params: parse_params(props),
        rates: parse_rates(props),
        levels: parse_levels(props),
        pans: parse_pairs(props, "pans", |_| true),
        routes: props.get("routes").map(parse_routes).unwrap_or_default(),
        snaps: parse_pairs(props, "snaps", |n| n != 0.0),
        colors: parse_colors(props),
        targets: parse_targets(props.get("targets")),
        warps: parse_name_pairs("warps", props.get("warps")),
        stepped: parse_pairs(props, "stepped", |n| n >= 1.0),
        folders: parse_folders(props.get("folders")),
        folder_sums: parse_folder_sums(props.get("folder_sums")),
        reaching: props.get("reaching").map(parse_reaching),
        summed: props.get("summed").map(names_of),
        sums: parse_sums(props.get("sums")),
        heights: parse_name_pairs("heights", props.get("heights")),
        lanes: parse_lanes(props.get("lanes")),
        lane_clips: parse_clips(&parse::as_array_props(
            "clips",
            props.get("lane_clips").unwrap_or(&Value::Null),
        )),
        lanes_shown: props.get("lanes_shown").map(names_of),
        armed: props.get("armed").map(names_of),
        monitors: props.get("monitors").map(parse_monitors),
        inputs_wait: props.get("inputs_wait").map(names_of).unwrap_or_default(),
        recording: parse_recording(props.get("recording")),
        curve_regions: parse_curve_regions(props.get("curve_regions")),
        folded: props.get("folded").map(names_of),
        tracks_hidden: props.get("tracks_hidden").map(names_of).unwrap_or_default(),
        fx_ports: parse_fx_ports(props.get("fx_ports")),
        item_menus: super::context::ITEM_MENUS
            .iter()
            .filter_map(|key| {
                let menu = crate::host::menu::parse(props.get(*key)?);
                Some(((*key).to_string(), menu))
            })
            .collect(),
        fixed: props.get("fixed").and_then(parse::truthy).unwrap_or(false),
        tell_marks: props
            .get("tell_marks")
            .and_then(parse::truthy)
            .unwrap_or(false),
        told: None,
        held_tracks: Vec::new(),
        held_curves: Vec::new(),
        told_curves: None,
        told_tracks: None,
        meters: parse_meters(props),
        lamps: HashMap::new(),
        metered: Vec::new(),
        zoom: HashMap::new(),
        curve_zoom: HashMap::new(),
        header_px: props.get("header_w").and_then(header_w),
        controls: props.get("header_controls").and_then(header_controls),
        stated: HashMap::new(),
        curve_stated: HashMap::new(),
        holding: None,
        selected: Vec::new(),
        scroll: 0.0,
        gap: number(props, "gap", GAP).max(0.0),
        snap: number_f64(props, "snap", 0.0).max(0.0),
        editor: EditorProps::parse(props, RulerY::Off),
        sizing: None,
        carrying: None,
        comping: None,
        landing: None,
        label: label(props),
        view: props
            .get("view")
            .and_then(Value::as_str)
            .and_then(Presentation::parse)
            .unwrap_or(Presentation::Signal),
        keep_analysis: props
            .get("keep_analysis")
            .and_then(parse::truthy)
            .unwrap_or(false),
        takes: HashMap::new(),
        views: HashMap::new(),
        growing: Default::default(),
        next_view: 0,
        listed: HashMap::new(),
        asked: std::collections::HashSet::new(),
        rolls: parse_notes(props)
            .into_iter()
            .map(|(name, notes)| (name, roll_body(&notes)))
            .collect(),
        contents: 0,
        kept: Default::default(),
        grab: None,
        hold: Hold::default(),
        stretched: HashMap::new(),
        fading: None,
    };
    made.mark_ports();
    if let Some(lists) = props.get("lists") {
        made.set_lists(parse_lists(lists));
    }
    // **What the hand holds, as the owner states it**: a window composed
    // again keeps the boxes and the tracks held, and their owner's own hold
    // is not told back; and the tracks it last had brought into view, which
    // are again only where they are others
    // -- and what grows, which a window composed again is told of whole
    for key in [
        "selected",
        "held_tracks",
        "held_curves",
        "reveal",
        "growing",
        "grown",
    ] {
        if let Some(v) = props.get(key) {
            made.set(key, v);
        }
    }
    made.state_heights();
    made.state_curve_heights();
    made.name_ports(&[]);
    made
}

/// The `tracks` prop: the flat `name label height curves` quadruple array.
///
/// A trailing partial group is dropped rather than half-read, which is the rule
/// every flat payload here follows.
pub(super) fn parse_tracks(props: &Map<String, Value>) -> Vec<TrackRow> {
    let Some(Value::Array(items)) = props.get("tracks") else {
        return Vec::new();
    };
    items
        .as_chunks::<4>()
        .0
        .iter()
        .filter_map(|c| {
            Some(TrackRow {
                name: c[0].as_str()?.to_string(),
                label: c[1].as_str().unwrap_or_default().to_string(),
                height: c[2].as_f64().unwrap_or(f64::from(LANE_H)) as f32,
                curves: truthy(&c[3]).unwrap_or(true),
                ports: [None; model::PORTS.len()],
            })
        })
        .collect()
}

/// **What one track's meter is read out of**: two runs of control buses, one
/// value per channel each.
///
/// Two buses and not one because a meter shows two things -- the level, and the
/// mark that waits to be read -- and they are the same measurement with
/// different ballistics, which is why the server writes both rather than
/// letting two clients invent two falls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TrackMeter {
    /// The first control bus of the level run.
    pub(super) level: i32,
    /// The first control bus of the held-peak run; negative for no mark.
    pub(super) mark: i32,
    /// How many channels the track has, which is how long each run is.
    pub(super) channels: usize,
}

impl TrackMeter {
    /// The buses its levels are read from.
    pub(super) fn metered(&self) -> Metered {
        Metered {
            rate: crate::host::widget::Rate::Control,
            bus: self.level,
            channels: self.channels,
        }
    }
}

/// The `params` prop: the flat `track port id` triple array, the declared
/// parameter each control of a header shows.
pub(super) fn parse_params(props: &Map<String, Value>) -> HashMap<ControlPart, i32> {
    let Some(Value::Array(items)) = props.get("params") else {
        return HashMap::new();
    };
    items
        .as_chunks::<3>()
        .0
        .iter()
        .filter_map(|c| {
            let id = i32::try_from(c[2].as_i64()?).ok()?;
            Some(((c[0].as_str()?.to_string(), c[1].as_str()?.to_string()), id))
        })
        .collect()
}

/// The `meters` prop: the flat `track level mark channels` quadruple array.
///
/// Its own prop rather than two more fields on `tracks`, because a meter is not
/// a thing this widget reports back: the `tracks` payload is an **edit** a hand
/// made, and a bus number in it would be a bus number the host was expected to
/// return unchanged.
pub(super) fn parse_meters(props: &Map<String, Value>) -> HashMap<String, TrackMeter> {
    let Some(Value::Array(items)) = props.get("meters") else {
        return HashMap::new();
    };
    items
        .as_chunks::<4>()
        .0
        .iter()
        .filter_map(|c| {
            let channels = c[3].as_i64().unwrap_or(0).max(0) as usize;
            if channels == 0 {
                return None;
            }
            Some((
                c[0].as_str()?.to_string(),
                TrackMeter {
                    level: c[1].as_i64().unwrap_or(-1) as i32,
                    mark: c[2].as_i64().unwrap_or(-1) as i32,
                    channels,
                },
            ))
        })
        .collect()
}

/// The `clips` prop: the flat `name track offset dur start label source`
/// septuple array.
pub(super) fn parse_clips(props: &Map<String, Value>) -> Vec<Clip> {
    let Some(Value::Array(items)) = props.get("clips") else {
        return Vec::new();
    };
    items
        .as_chunks::<7>()
        .0
        .iter()
        .filter_map(|c| {
            Some(Clip {
                name: c[0].as_str()?.to_string(),
                track: c[1].as_str().unwrap_or_default().to_string(),
                place: Placement {
                    offset: c[2].as_f64().unwrap_or(0.0).max(0.0),
                    dur: c[3].as_f64().unwrap_or(0.0).max(0.0),
                    start: c[4].as_f64().unwrap_or(0.0),
                },
                label: c[5].as_str().unwrap_or_default().to_string(),
                source: c[6].as_i64().unwrap_or(i64::from(model::NO_SOURCE)) as i32,
            })
        })
        .collect()
}

/// The `lanes` prop: the flat `lane track label height` quadruple array --
/// **a take lane a track does not play**, a row of its own under the track
/// when its lanes are shown.
pub(super) fn parse_lanes(value: Option<&Value>) -> Vec<LaneRow> {
    let Some(Value::Array(items)) = value
        .map(|v| parse::as_array_props("lanes", v))
        .and_then(|props| props.get("lanes").cloned())
    else {
        return Vec::new();
    };
    items
        .as_chunks::<4>()
        .0
        .iter()
        .filter_map(|c| {
            Some(LaneRow {
                name: c[0].as_str()?.to_string(),
                track: c[1].as_str().unwrap_or_default().to_string(),
                label: c[2].as_str().unwrap_or_default().to_string(),
                height: c[3].as_f64().unwrap_or(f64::from(TAKE_H)) as f32,
            })
        })
        .collect()
}

/// The `curves` prop: the flat `name track label min max height` sextuple array
/// -- a **track automation**, a row of its own under the track it names.
pub(super) fn parse_curves(props: &Map<String, Value>) -> Vec<model::Curve> {
    let Some(Value::Array(items)) = props.get("curves") else {
        return Vec::new();
    };
    items
        .as_chunks::<6>()
        .0
        .iter()
        .filter_map(|c| {
            Some(model::Curve {
                name: c[0].as_str()?.to_string(),
                owner: c[1].as_str().unwrap_or_default().to_string(),
                label: c[2].as_str().unwrap_or_default().to_string(),
                min: c[3].as_f64().unwrap_or(0.0) as f32,
                max: c[4].as_f64().unwrap_or(1.0) as f32,
                height: c[5].as_f64().unwrap_or(f64::from(CURVE_H)) as f32,
            })
        })
        .collect()
}

/// The `layers` prop: the flat `name box label min max` quintuple array -- a
/// **clip envelope**, drawn inside the box it names.
///
/// It carries no height, and that is the shape saying what it is: a layer is as
/// tall as the box it is on, and a row is as tall as it asks.
pub(super) fn parse_layers(props: &Map<String, Value>) -> Vec<model::Curve> {
    let Some(Value::Array(items)) = props.get("layers") else {
        return Vec::new();
    };
    items
        .as_chunks::<5>()
        .0
        .iter()
        .filter_map(|c| {
            Some(model::Curve {
                name: c[0].as_str()?.to_string(),
                owner: c[1].as_str().unwrap_or_default().to_string(),
                label: c[2].as_str().unwrap_or_default().to_string(),
                min: c[3].as_f64().unwrap_or(0.0) as f32,
                max: c[4].as_f64().unwrap_or(1.0) as f32,
                height: CURVE_H,
            })
        })
        .collect()
}

/// The `points` prop: the flat `curve time value shape amount` quintuples,
/// gathered into the `time value shape amount` quads a curve reads.
///
/// **One list for every curve there is**, rows and layers alike, because a
/// break-point is a break-point wherever the curve hangs -- the same carrier a
/// roll's `notes` rides, with the curve's name in front the way a note names
/// its box. A point naming a curve that is not there is dropped.
pub(super) fn parse_points(props: &Map<String, Value>) -> HashMap<String, Vec<f64>> {
    let Some(Value::Array(items)) = props.get("points") else {
        return HashMap::new();
    };
    let mut out: HashMap<String, Vec<f64>> = HashMap::new();
    for q in items.as_chunks::<5>().0 {
        let Some(name) = q[0].as_str() else {
            continue;
        };
        out.entry(name.to_string())
            .or_default()
            .extend(q[1..].iter().map(|v| v.as_f64().unwrap_or(0.0)));
    }
    out
}

/// The `automated` prop: the flat `curve port` pairs.
fn parse_automated(value: &Value) -> Vec<(String, String)> {
    let text = |v: &Value| v.as_str().map(str::to_string);
    parse::as_array_props("automated", value)
        .get("automated")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .as_chunks::<2>()
                .0
                .iter()
                .filter_map(|[curve, port]| Some((text(curve)?, text(port)?)))
                .collect()
        })
        .unwrap_or_default()
}

/// The `hidden` prop: the layers that are not drawn, space-separated.
pub(super) fn parse_hidden(props: &Map<String, Value>) -> Vec<String> {
    parse_names(props, "hidden")
}

/// A **name set** prop: the space-separated names under `key`, which is how
/// this widget spells a flag that belongs to some of what it holds -- the layers
/// that are not drawn, the boxes that wrap.
pub(super) fn parse_names(props: &Map<String, Value>, key: &str) -> Vec<String> {
    props
        .get(key)
        .and_then(Value::as_str)
        .map(|s| s.split_whitespace().map(str::to_string).collect())
        .unwrap_or_default()
}

/// The `rates` prop: the flat `box rate` pairs -- how many frames of its source
/// one sample of that box is, negative for a box read backwards (which is
/// drawn mirrored).
///
/// A box not named reads one frame per sample, which is every box over a source
/// written at the rate the multitrack is measured in. A rate of zero is
/// dropped rather than read: it would read nothing, and a box whose rate
/// nobody stated is the ordinary box.
pub(super) fn parse_rates(props: &Map<String, Value>) -> HashMap<String, f64> {
    parse_pairs(props, "rates", |rate| rate != 0.0)
}

/// The `levels` prop: flat `box level` pairs, the linear gain each box
/// plays its samples at, above one where a box was raised. A box not named
/// plays them at one.
pub(super) fn parse_levels(props: &Map<String, Value>) -> HashMap<String, f64> {
    parse_pairs(props, "levels", |level| level >= 0.0)
}

/// The `routes` prop: flat `box route` pairs, a route the space separated
/// take channels the box's rows draw, or `mix` for a matrix that mixes.
pub(super) fn parse_routes(v: &Value) -> HashMap<String, Option<Vec<i32>>> {
    let Some(flat) = v.as_array() else {
        return HashMap::new();
    };
    flat.chunks(2)
        .filter_map(|pair| {
            let [name, route] = pair else { return None };
            let (name, route) = (name.as_str()?, route.as_str()?);
            let map = match route {
                "mix" => None,
                _ => Some(
                    route
                        .split_whitespace()
                        .map(str::parse)
                        .collect::<Result<Vec<i32>, _>>()
                        .ok()?,
                ),
            };
            Some((name.to_string(), map))
        })
        .collect()
}

/// **A prop of flat `box number` pairs**, each number `keep` keeps by box
/// name: the `rates`, the `snaps`; or by curve, the `stepped`.
pub(super) fn parse_pairs(
    props: &Map<String, Value>,
    key: &str,
    keep: fn(f64) -> bool,
) -> HashMap<String, f64> {
    let Some(Value::Array(items)) = props.get(key) else {
        return HashMap::new();
    };
    let mut out = HashMap::new();
    for pair in items.as_chunks::<2>().0 {
        let (Some(name), Some(n)) = (pair[0].as_str(), pair[1].as_f64()) else {
            continue;
        };
        if n.is_finite() && keep(n) {
            out.insert(name.to_string(), n);
        }
    }
    out
}

/// The `colors` prop: the flat `box color` pairs, each color `"#rrggbb"` or
/// `"#rrggbbaa"`. A color that does not parse is dropped, and the box is
/// drawn in the theme's.
/// The `targets` prop: flat `curve port` pairs, as a map by curve name.
/// The `fx_ports` prop: flat `owner port label` triples.
pub(super) fn parse_fx_ports(value: Option<&Value>) -> Vec<super::FxPort> {
    let Some(value) = value else {
        return Vec::new();
    };
    let Some(Value::Array(items)) = parse::as_array_props("fx_ports", value)
        .get("fx_ports")
        .cloned()
    else {
        return Vec::new();
    };
    items
        .as_chunks::<3>()
        .0
        .iter()
        .filter_map(|row| {
            Some(super::FxPort {
                owner: row[0].as_str()?.to_string(),
                port: row[1].as_str()?.to_string(),
                label: row[2].as_str()?.to_string(),
            })
        })
        .collect()
}

pub(super) fn parse_targets(value: Option<&Value>) -> HashMap<String, String> {
    parse_name_pairs("targets", value)
}

/// The `folders` prop: flat `track folder` pairs, as a map from each track a
/// folder holds to that folder, both by name.
/// The `curve_regions` prop: flat `curve start end label` quadruples, each a
/// span of the curve it names, in timeline samples, as the ruler's spans.
pub(super) fn parse_curve_regions(
    value: Option<&Value>,
) -> HashMap<String, Vec<crate::host::widget::Span>> {
    let Some(value) = value else {
        return HashMap::new();
    };
    let Some(Value::Array(items)) = parse::as_array_props("curve_regions", value)
        .get("curve_regions")
        .cloned()
    else {
        return HashMap::new();
    };
    let mut out: HashMap<String, Vec<crate::host::widget::Span>> = HashMap::new();
    for q in items.as_chunks::<4>().0 {
        let (Some(curve), Some(start), Some(end)) = (q[0].as_str(), q[1].as_f64(), q[2].as_f64())
        else {
            continue;
        };
        if end > start {
            out.entry(curve.to_string())
                .or_default()
                .push(crate::host::widget::Span {
                    start,
                    end,
                    label: q[3].as_str().unwrap_or_default().to_string(),
                    color: None,
                });
        }
    }
    out
}

pub(super) fn parse_folders(value: Option<&Value>) -> HashMap<String, String> {
    parse_name_pairs("folders", value)
}

/// The `folder_sums` prop: the flat `folder 1|0` pairs, by name.
pub(super) fn parse_folder_sums(value: Option<&Value>) -> HashMap<String, bool> {
    let Some(value) = value else {
        return HashMap::new();
    };
    let Some(Value::Array(items)) = parse::as_array_props("folder_sums", value)
        .get("folder_sums")
        .cloned()
    else {
        return HashMap::new();
    };
    items
        .as_chunks::<2>()
        .0
        .iter()
        .filter_map(|pair| Some((pair[0].as_str()?.to_string(), pair[1].as_f64()? != 0.0)))
        .collect()
}

/// The `reaching` prop: the flat `track folder level fader` quadruples.
pub(super) fn parse_reaching(value: &Value) -> Vec<Reaching> {
    let props = parse::as_array_props("reaching", value);
    let items = props.get("reaching").and_then(Value::as_array);
    items
        .map_or(&[][..], |items| items.as_chunks::<4>().0)
        .iter()
        .filter_map(|[track, folder, level, fader]| {
            Some(Reaching {
                track: track.as_str()?.to_string(),
                folder: folder.as_str()?.to_string(),
                level: level.as_f64()? as f32,
                after_fader: fader.as_f64()? != 0.0,
            })
        })
        .collect()
}

/// The `sums` prop: the flat `folder source frames` triples, each a box over
/// the folder's row.
pub(super) fn parse_sums(value: Option<&Value>) -> Vec<Clip> {
    let props = value.map(|v| parse::as_array_props("sums", v));
    let items = props.as_ref().and_then(|p| p.get("sums")?.as_array());
    items
        .map_or(&[][..], |items| items.as_chunks::<3>().0)
        .iter()
        .filter_map(|[folder, source, frames]| {
            let folder = folder.as_str()?;
            let place = Placement {
                dur: frames.as_f64()?,
                ..Placement::default()
            };
            let mut clip = Clip::new(format!("sum:{folder}"), folder, place);
            clip.source = source.as_i64()? as i32;
            Some(clip)
        })
        .collect()
}

/// A prop of flat name pairs, as a map from the first of each to the second.
pub(super) fn parse_name_pairs(prop: &str, value: Option<&Value>) -> HashMap<String, String> {
    let Some(value) = value else {
        return HashMap::new();
    };
    let Some(Value::Array(items)) = parse::as_array_props(prop, value).get(prop).cloned() else {
        return HashMap::new();
    };
    items
        .as_chunks::<2>()
        .0
        .iter()
        .filter_map(|pair| Some((pair[0].as_str()?.to_string(), pair[1].as_str()?.to_string())))
        .collect()
}

/// The `monitors` prop: the flat `track way` pairs, one that names no way
/// dropped.
pub(super) fn parse_monitors(value: &Value) -> HashMap<String, Monitor> {
    parse_name_pairs("monitors", Some(value))
        .into_iter()
        .filter_map(|(track, way)| Some((track, serde_json::from_value(way.into()).ok()?)))
        .collect()
}

/// The `recording` prop: the flat `track from to` triples.
pub(super) fn parse_recording(value: Option<&Value>) -> Vec<(String, f64, f64)> {
    let Some(value) = value else {
        return Vec::new();
    };
    let props = parse::as_array_props("recording", value);
    let items = props.get("recording").and_then(Value::as_array);
    items
        .map_or(&[][..], |items| items.as_chunks::<3>().0)
        .iter()
        .filter_map(|t| Some((t[0].as_str()?.to_string(), t[1].as_f64()?, t[2].as_f64()?)))
        .collect()
}

pub(super) fn parse_colors(
    props: &Map<String, Value>,
) -> HashMap<String, clausters_gui_draw::theme::Tint> {
    let Some(Value::Array(items)) = props.get("colors") else {
        return HashMap::new();
    };
    items
        .as_chunks::<2>()
        .0
        .iter()
        .filter_map(|pair| {
            let color = clausters_gui_draw::theme::Tint::parse(pair[1].as_str()?)?;
            Some((pair[0].as_str()?.to_string(), color))
        })
        .collect()
}

/// A name set as a `/gui_set` value: the same space-separated list the prop
/// takes.
pub(super) fn names_of(v: &Value) -> Vec<String> {
    v.as_str()
        .map(|s| s.split_whitespace().map(str::to_string).collect())
        .unwrap_or_default()
}

/// A layer name, or `None` for the two spellings that mean the placement -- the
/// boxes themselves, which is what a multitrack owns when no curve is in hand.
pub(super) fn named(v: &str) -> Option<String> {
    (!v.is_empty() && v != "placement").then(|| v.to_string())
}

/// The **body element** every curve is drawn and edited through: the `curve`
/// element this build already has, over that curve's own points and value
/// domain, with no chrome of its own.
///
/// Built once per curve rather than per placement, because the element *is* the
/// curve: a row and a layer differ in the rectangle and the span they are
/// handed at draw time, and in nothing they hold.
pub(super) fn curve_bodies(
    rows: &[model::Curve],
    layers: &[model::Curve],
    points: &HashMap<String, Vec<f64>>,
) -> HashMap<String, crate::host::elements::curve::Curve> {
    rows.iter()
        .chain(layers)
        .map(|c| {
            let mut props = Map::new();
            props.insert("min".into(), Value::from(c.min));
            props.insert("max".into(), Value::from(c.max));
            // A box's fade envelope is edited by a trapezoid's rules.
            if c.name.starts_with("fade:") {
                props.insert("trapezoid".into(), Value::from(true));
            }
            if let Some(flat) = points.get(&c.name) {
                props.insert("points".into(), Value::from(flat.clone()));
            }
            (
                c.name.clone(),
                crate::host::elements::curve::body(&props).in_frames(),
            )
        })
        .collect()
}

/// The notes each box carries, by box name -- the flat
/// `box start dur pitch velocity channel` sextuples the wire takes, gathered
/// into the `start dur pitch velocity channel` quintuples a roll reads.
///
/// One list for the widget rather than one per box, because that is the shape
/// every payload here has: a flat list whose first fields are the identity. A
/// note naming a box that is not there is dropped -- unlike a clip, which is
/// kept and drawn nowhere, because a clip is what a report is *about* and a
/// note is what one holds.
pub(super) fn parse_notes(props: &Map<String, Value>) -> HashMap<String, Vec<f64>> {
    let Some(Value::Array(items)) = props.get("notes") else {
        return HashMap::new();
    };
    let mut out: HashMap<String, Vec<f64>> = HashMap::new();
    for n in items.as_chunks::<6>().0 {
        let Some(box_name) = n[0].as_str() else {
            continue;
        };
        out.entry(box_name.to_string())
            .or_default()
            .extend(n[1..].iter().map(|v| v.as_f64().unwrap_or(0.0)));
    }
    out
}

/// The **body element** a box of notes is drawn through: the roll this build
/// already has, over the notes of that one box and with every track it draws on
/// its own turned off.
///
/// The pitch window is the crate's rule
/// ([`pitch_window`](clausters_apps::view::catalogue::pitch_window)), the
/// same one a standalone roll's picture is fitted with -- so a box and a window
/// over the same notes agree about how tall they are.
pub(super) fn roll_body(notes: &[f64]) -> Notes {
    let (min, max) = clausters_apps::view::catalogue::pitch_window(notes);
    let mut props = Map::new();
    props.insert("notes".into(), Value::from(notes.to_vec()));
    props.insert("min".into(), Value::from(min));
    props.insert("max".into(), Value::from(max));
    // A body has no chrome: no markers, no ruler.
    props.insert("osc_markers".into(), Value::from(false));
    props.insert("ruler".into(), Value::from("off"));
    // Read-only here, which is the line the whole widget is drawn on: the
    // multitrack places, and never edits what a box holds.
    props.insert("editable".into(), Value::from(false));
    crate::host::elements::notes::from_props(&props)
}
impl Multitrack {
    pub(super) fn apply_prop(&mut self, key: &str, v: &Value) -> bool {
        match key {
            // A non-scalar rides a `/gui_set` as its JSON string, the carrier
            // every structure on this wire uses.
            "tracks" => {
                let was = std::mem::replace(
                    &mut self.tracks,
                    parse_tracks(&parse::as_array_props("tracks", v)),
                );
                self.rename_made(&was);
                // the track selected is the same one, wherever it is now
                let selected = self.track.and_then(|i| was.get(i)).map(|t| t.name.clone());
                self.track = selected
                    .and_then(|name| self.track_named(&name))
                    .or_else(|| self.track.filter(|&i| self.is_made(&was, i)));
                // a row still in the hand stays where the hand has it; one let
                // go stands where the owner now says, which is its answer
                match &self.carrying {
                    Some(carried) if carried.held => self.place_carried(),
                    _ => self.carrying = None,
                }
                self.name_ports(&was);
                self.state_heights();
                self.zoom_rows();
                true
            }
            "selected" => {
                // The clips to hold, by name -- the regions' ids, as strings
                // or numbers.
                let named: Vec<String> = parse::as_array_props("selected", v)
                    .get("selected")
                    .and_then(Value::as_array)
                    .map(|list| {
                        list.iter()
                            .map(|n| n.as_str().map_or_else(|| n.to_string(), str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                self.selected = (0..self.clips.len())
                    .filter(|&i| named.contains(&self.clips[i].name))
                    .collect();
                // a hold set from outside is the owner's own, not told back
                self.told = Some(self.held_names());
                true
            }
            "held_tracks" => {
                // The tracks to hold by their headers, by name, as `selected`
                // holds boxes
                let was = self.held_track_names();
                self.held_tracks = parse::as_array_props("held_tracks", v)
                    .get("held_tracks")
                    .and_then(Value::as_array)
                    .map(|list| {
                        list.iter()
                            .map(|n| n.as_str().map_or_else(|| n.to_string(), str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                // one kind of thing held at a time
                if !self.held_tracks.is_empty() {
                    self.held_curves.clear();
                    self.told_curves = None;
                }
                // the one a verb acts on is one of those held, the first in
                // the stack unless the hand pointed at another of them
                let held = self.held_track_names();
                let pointed = self.track.and_then(|i| self.tracks.get(i));
                let pointed = pointed.map(|t| &t.name);
                if pointed.is_none_or(|name| !held.contains(name))
                    && let Some(first) = held.first()
                {
                    self.track = self.track_named(first);
                } else if held.is_empty() && pointed.is_some_and(|name| was.contains(name)) {
                    self.track = None;
                }
                // a hold set from outside is the owner's own, not told back
                self.told_tracks = Some(self.held_track_names());
                true
            }
            // The curves to hold by the headers of their rows, the same way
            "held_curves" => {
                let named = parse::as_array_props("held_curves", v);
                let named = named.get("held_curves").and_then(Value::as_array);
                self.held_curves = named
                    .into_iter()
                    .flatten()
                    .map(|n| n.as_str().map_or_else(|| n.to_string(), str::to_string))
                    .collect();
                self.told_curves = Some(self.held_curve_names());
                true
            }
            // **Tracks to bring into view**, by name: an act, where every other
            // prop is what the multitrack is
            "reveal" => {
                self.revealed = parse::as_array_props("reveal", v)
                    .get("reveal")
                    .and_then(Value::as_array)
                    .map(|list| {
                        list.iter()
                            .map(|n| n.as_str().map_or_else(|| n.to_string(), str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                self.reveal_tracks(&self.revealed.clone());
                true
            }
            "fixed" => {
                self.fixed = parse::truthy(v).unwrap_or(false);
                true
            }
            "tell_marks" => {
                self.tell_marks = parse::truthy(v).unwrap_or(false);
                true
            }
            "clips" => {
                // **A correction does not empty the hand.** The list is
                // replaced whole, so the places the selection holds mean
                // nothing afterwards -- but the boxes are the same boxes, and
                // are found again ([`crate::host::held`]); one a gesture has is
                // where the gesture has it.
                let parsed = parse_clips(&parse::as_array_props("clips", v));
                let was = std::mem::replace(&mut self.clips, parsed);
                self.hold.adopt(&mut self.clips);
                self.selected = held::carried(&was, &self.selected, &self.clips)
                    .into_iter()
                    .flatten()
                    .collect();
                true
            }
            // **The track automations**: rows of their own under the tracks
            // they name, replaced whole like every other list here.
            "curves" => {
                self.curves = parse_curves(&parse::as_array_props("curves", v));
                self.state_curve_heights();
                // A curve payload states a height on every row for the reason a
                // track payload does, so a reader who zoomed one must not lose it
                // to the next point somebody drags.
                self.zoom_rows();
                self.bodies = self.rebuilt(&self.curves, &self.layers);
                self.mark_ports();
                true
            }
            // **The clip envelopes**: layers inside the boxes they name.
            "layers" => {
                self.layers = parse_layers(&parse::as_array_props("layers", v));
                self.bodies = self.rebuilt(&self.curves, &self.layers);
                self.mark_ports();
                true
            }
            // The break-points of every curve there is, in one list: a curve
            // the list says nothing about is emptied, because the payload is
            // the whole of them and its own inverse is what was there.
            "points" => {
                let points = parse_points(&parse::as_array_props("points", v));
                for (name, body) in &mut self.bodies {
                    let flat = points.get(name).cloned().unwrap_or_default();
                    body.set("points", &Value::from(flat));
                }
                true
            }
            "layer" => {
                self.layer = v.as_str().and_then(named);
                true
            }
            "hidden" => {
                self.hidden = names_of(v);
                true
            }
            "off" => {
                self.off = names_of(v);
                true
            }
            "resting" => {
                self.resting = names_of(v);
                true
            }
            "loops" => {
                self.loops = names_of(v);
                true
            }
            "silent" => {
                self.silent = names_of(v).into_iter().collect();
                true
            }
            "locked" => {
                self.locked = names_of(v).into_iter().collect();
                true
            }
            "curves_armed" => {
                self.curves_armed = (!v.is_null()).then(|| names_of(v));
                true
            }
            "automating" => {
                self.automating = names_of(v);
                true
            }
            "effects" => {
                self.effects = (!v.is_null()).then(|| chains_of(v));
                true
            }
            "record_safe" => {
                self.record_safe = names_of(v);
                true
            }
            "frozen" => {
                self.frozen = (!v.is_null()).then(|| names_of(v));
                true
            }
            "boxless" => {
                self.boxless = names_of(v);
                true
            }
            "automated" => {
                self.automated = parse_automated(v);
                true
            }
            "rates" => {
                self.rates = parse_rates(&parse::as_array_props("rates", v));
                let hand = self.stretched.iter();
                self.rates
                    .extend(hand.map(|(name, (_, rate))| (name.clone(), *rate)));
                true
            }
            "pans" => {
                self.pans = parse_pairs(&parse::as_array_props("pans", v), "pans", |_| true);
                true
            }
            "levels" => {
                self.levels = parse_levels(&parse::as_array_props("levels", v));
                true
            }
            "routes" => {
                self.routes = parse_routes(v);
                true
            }
            "snaps" => {
                self.snaps = parse_pairs(&parse::as_array_props("snaps", v), "snaps", |n| n != 0.0);
                true
            }
            "colors" => {
                self.colors = parse_colors(&parse::as_array_props("colors", v));
                true
            }
            "targets" => {
                self.targets = parse_targets(Some(v));
                self.mark_ports();
                true
            }
            "stepped" => {
                self.stepped = parse_pairs(&parse::as_array_props("stepped", v), "stepped", |n| {
                    n >= 1.0
                });
                self.mark_ports();
                true
            }
            "warps" => {
                self.warps = parse_name_pairs("warps", Some(v));
                self.mark_ports();
                true
            }
            "folders" => {
                self.folders = parse_folders(Some(v));
                true
            }
            "folder_sums" => {
                self.folder_sums = parse_folder_sums(Some(v));
                true
            }
            "reaching" => {
                self.reaching = Some(parse_reaching(v));
                true
            }
            "summed" => {
                self.summed = Some(names_of(v));
                true
            }
            "sums" => {
                self.sums = parse_sums(Some(v));
                self.sync_views();
                true
            }
            "heights" => {
                self.heights = parse_name_pairs("heights", Some(v));
                true
            }
            "curve_regions" => {
                self.curve_regions = parse_curve_regions(Some(v));
                true
            }
            // **How wide the headers are**, and what they show: `null` as
            // wide as what they carry, and everything
            "header_w" => {
                self.header_px = header_w(v);
                true
            }
            "header_controls" => {
                self.controls = header_controls(v);
                true
            }
            "folded" => {
                self.folded = (!v.is_null()).then(|| names_of(v));
                true
            }
            "tracks_hidden" => {
                self.tracks_hidden = names_of(v);
                true
            }
            // **The take lanes, the boxes on those shown, and whose are
            // shown**, each replaced whole like every other list here
            "lanes" => {
                self.lanes = parse_lanes(Some(v));
                true
            }
            "lane_clips" => {
                self.lane_clips = parse_clips(&parse::as_array_props("clips", v));
                true
            }
            "armed" => {
                self.armed = (!v.is_null()).then(|| names_of(v));
                true
            }
            "inputs_wait" => {
                self.inputs_wait = names_of(v);
                true
            }
            "monitors" => {
                self.monitors = (!v.is_null()).then(|| parse_monitors(v));
                true
            }
            "recording" => {
                self.recording = parse_recording(Some(v));
                true
            }
            "lanes_shown" => {
                self.lanes_shown = (!v.is_null()).then(|| names_of(v));
                true
            }
            "fx_ports" => {
                self.fx_ports = parse_fx_ports(Some(v));
                true
            }
            key if super::context::ITEM_MENUS.contains(&key) => {
                self.item_menus
                    .insert(key.to_string(), crate::host::menu::parse(v));
                true
            }
            // **The takes drawn from their files**, replaced whole
            "lists" => {
                self.set_lists(parse_lists(v));
                true
            }
            // **The notes the boxes over a sequence draw**, replaced whole
            // like every other list here: an edit in a roll opened on one of
            // them comes back as this, so the box follows the roll.
            "notes" => {
                self.rolls = parse_notes(&parse::as_array_props("notes", v))
                    .into_iter()
                    .map(|(name, notes)| (name, roll_body(&notes)))
                    .collect();
                self.contents += 1;
                true
            }
            // **How a box of samples is drawn**: its take's waveform or its
            // spectrogram, the audio editor's two pictures of a take
            "view" => match v.as_str().and_then(Presentation::parse) {
                Some(view) => {
                    self.set_view(view);
                    true
                }
                None => false,
            },
            "growing" => {
                self.set_growing(names_of(v));
                true
            }
            "grown" => self.grow(v),
            "keep_analysis" => {
                self.keep_analysis = parse::truthy(v).unwrap_or(false);
                let views = self.views.values_mut().map(|view| &mut view.body);
                for body in (self.takes.values_mut())
                    .chain(self.unshown.values_mut())
                    .chain(views)
                {
                    body.set(key, v);
                }
                true
            }
            // **The spans a join is drawn from**, replaced whole like every
            // other list here.
            // **Where each track's level is read from.** Set like every other
            // list here, and it has to be: the buses are allocated when a track
            // reaches the server, so a track made *after* the window opened --
            // a double click under the last header -- names buses this element was
            // never built with. Read only at construction, its strip never
            // appeared, and since the strip's width is what the header lays the
            // name out against, the name spread over the space the meters
            // should have had.
            "meters" => {
                self.meters = parse_meters(&parse::as_array_props("meters", v));
                true
            }
            "params" => {
                self.params = parse_params(&parse::as_array_props("params", v));
                let was = self.tracks.clone();
                self.name_ports(&was);
                true
            }
            "gap" => {
                self.gap = v.as_f64().unwrap_or(f64::from(GAP)).max(0.0) as f32;
                true
            }
            "snap" => {
                self.snap = v.as_f64().unwrap_or(0.0).max(0.0);
                true
            }
            "label" => {
                self.label = v.as_str().map(str::to_string);
                true
            }
            _ => self.editor.apply(key, v),
        }
    }
}

/// The `effects` prop: flat `name heard` pairs, `heard` a `1` or a `0`.
fn chains_of(v: &Value) -> HashMap<String, bool> {
    let pairs = parse::as_array_props("effects", v);
    let flat = pairs.get("effects").and_then(Value::as_array);
    flat.map(Vec::as_slice)
        .unwrap_or_default()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            let name = pair[0]
                .as_str()
                .map_or_else(|| pair[0].to_string(), str::to_string);
            (name, pair[1].as_f64().is_some_and(|heard| heard != 0.0))
        })
        .collect()
}
