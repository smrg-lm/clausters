//! **The prop bundles**: the groups of props a widget carries beside its kind,
//! and the small vocabularies they are made of.
//!
//! A bundle is what several kinds share, named once. The layout props any
//! widget may carry ([`Place`], [`Flow`]); the editor chrome every timeline
//! view carries ([`EditorProps`], with [`Ruler`]/[`RulerY`]); the window a
//! `scroll` shows its content through ([`ScrollView`], with [`Axis`]); the
//! gesture table a container declares ([`GestureMap`], with [`GesturePlan`] and
//! [`GestureStep`]); the value the continuous controls share ([`Range`]); and
//! the two words the wire uses to say how a container arranges its children
//! ([`Layout`], [`Align`]) and how a data view reads its bus ([`Rate`]).
//!
//! They live here rather than beside [`WidgetKind`] for the same reason the
//! enum is worth reading on its own: a bundle is *not* part of the model's
//! shape -- it is a detail of a variant's payload -- and a reader looking for the
//! model should not walk 800 lines of them to reach it. Each one owns its own
//! `apply`/`parse` where it has one, so a new prop on a bundle is one edit.

use crate::host::diag;
use crate::host::held::{Hold, Thing};
use std::sync::Arc;

use clausters_core::analysis::measure::amplitude_of_db;
use clausters_core::dsp::spectral::Mask;
use clausters_core::timing::counting::TimeUnit;
use clausters_core::timing::tempomap::TempoMap;
use serde_json::Value;

use super::parse::*;
use super::{Length, WidgetKind};
pub use crate::host::graphics::selection::DrawnLine;
use crate::host::structures::boxes::Grid;
pub use crate::host::values::{Align, Range, Ruler, RulerDir, RulerY, SourceWindow, Warp};

/// How a container arranges its children.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    Row,
    Col,
    Grid,
    Free,
}

impl Layout {
    /// Parses the `flow` property; defaults to `Col`. (`flow`, not `layout`:
    /// the model spends that word on the container type itself.)
    pub(crate) fn parse(props: &serde_json::Map<String, Value>) -> Layout {
        flow(props)
            .and_then(Layout::from_str)
            .unwrap_or(Layout::Col)
    }

    pub(crate) fn from_str(s: &str) -> Option<Layout> {
        match s {
            "row" => Some(Layout::Row),
            "col" => Some(Layout::Col),
            "grid" => Some(Layout::Grid),
            "free" => Some(Layout::Free),
            _ => None,
        }
    }
}

impl Align {
    /// Parses the `align` property; defaults to `Start` (today's left edge).
    pub(crate) fn parse(props: &serde_json::Map<String, Value>) -> Align {
        props
            .get("align")
            .and_then(Value::as_str)
            .and_then(Align::from_str)
            .unwrap_or(Align::Start)
    }

    pub(crate) fn from_str(s: &str) -> Option<Align> {
        match s {
            "start" => Some(Align::Start),
            "center" => Some(Align::Center),
            "end" => Some(Align::End),
            _ => None,
        }
    }
}

impl Ruler {
    /// The timecode a `ruler` prop names: `timecode_` and a standard rate's
    /// key (`timecode_25`, `timecode_29_97_drop`).
    fn timecode(name: &str) -> Option<Ruler> {
        let key = name.strip_prefix("timecode_")?;
        clausters_core::timing::timecode::FrameRate::keyed(key).map(Ruler::Timecode)
    }

    pub(crate) fn parse(props: &serde_json::Map<String, Value>) -> Ruler {
        Self::parse_with(props, Ruler::Time)
    }

    /// The `ruler` prop over a presentation's own default -- absent keeps the
    /// default, and a **boolean** switches the strip off or back on, which is
    /// how the live views have always spelled it (their x unit is not
    /// selectable, so only on/off was ever meaningful there).
    pub(crate) fn parse_with(props: &serde_json::Map<String, Value>, default: Ruler) -> Ruler {
        match props.get("ruler") {
            None => default,
            Some(v) => match v.as_str() {
                Some("samples") => Ruler::Samples,
                Some("beats") => Ruler::Beats,
                Some("off") | Some("none") => Ruler::Off,
                Some(name) => Ruler::timecode(name).unwrap_or(Ruler::Time),
                None => match truthy(v) {
                    Some(false) => Ruler::Off,
                    _ => Ruler::Time,
                },
            },
        }
    }

    pub(crate) fn set(&mut self, v: &Value) -> bool {
        match v.as_str() {
            Some("samples") => *self = Ruler::Samples,
            Some("beats") => *self = Ruler::Beats,
            Some("off") | Some("none") => *self = Ruler::Off,
            Some("time") => *self = Ruler::Time,
            Some(name) if Ruler::timecode(name).is_some() => {
                *self = Ruler::timecode(name).unwrap_or(Ruler::Time);
            }
            // The live views' on/off spelling.
            None => match truthy(v) {
                Some(b) => *self = if b { Ruler::Time } else { Ruler::Off },
                None => return false,
            },
            _ => return false,
        }
        true
    }
}

impl RulerDir {
    pub(crate) fn parse(props: &serde_json::Map<String, Value>, default: RulerDir) -> RulerDir {
        props
            .get("dir")
            .and_then(Value::as_str)
            .and_then(Self::from_str)
            .unwrap_or(default)
    }

    fn from_str(s: &str) -> Option<RulerDir> {
        match s {
            "down" => Some(RulerDir::Down),
            "up" => Some(RulerDir::Up),
            "left" => Some(RulerDir::Left),
            "right" => Some(RulerDir::Right),
            _ => None,
        }
    }

    /// The axis a strip facing this way rules: a strip over or under its
    /// content rules the horizontal, one beside it the vertical.
    pub(crate) fn along(self) -> crate::host::ruler::Along {
        match self {
            RulerDir::Down | RulerDir::Up => crate::host::ruler::Along::Horizontal,
            RulerDir::Left | RulerDir::Right => crate::host::ruler::Along::Vertical,
        }
    }
}

/// The vertical (y) ruler of an editor-grade view: the unit its side strip
/// labels, or `Off` for no strip at all. The waveform reads the amplitude
/// units (`Norm`/`Db`/`Bits`/`Percent`, default `Norm`); the spectrogram uses
/// `Hz` (default) or `Off` -- its tick *positions* follow the widget's
/// `freq_scale`, the labels stay in hertz.
///
/// **The unit labels the axis; it never maps it.** The geometry is linear in
/// amplitude on every one of these, and `Db` is a ladder of rungs placed at the
/// amplitudes those decibels are (`ruler::amp_ticks`), not a logarithmic body.
/// So the value under a height is the same whichever unit is printed beside it,
/// and editing is in linear amplitude and only there -- a decision, recorded at
/// "A take is drawn in amplitude and heard in decibels" in the GUI plan and
/// held by `signal::tests::the_amplitude_unit_labels_the_axis_and_never_maps_it`.
/// **The quantity a vertical axis measures**: a value (an amplitude, a
/// curve's parameter) or a frequency. Two windows over two of them are two
/// windows, never one ([`EditorProps::measure_y`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum YMeasure {
    Value,
    Frequency,
}

/// The vertical of the quantity that is not on the axis: its window, its unit
/// and its headroom, as it was left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParkedY {
    pub measure: YMeasure,
    pub start: f64,
    pub len: f64,
    pub ruler_y: RulerY,
    pub headroom: f64,
}

impl RulerY {
    pub(crate) fn parse(props: &serde_json::Map<String, Value>, default: RulerY) -> RulerY {
        match props.get("ruler_y") {
            None => default,
            Some(v) => match v.as_str() {
                Some(s) => Self::from_str(s).unwrap_or(default),
                // A boolean switches the strip off or back on -- the live
                // views' spelling, where the unit is the presentation's.
                None => match truthy(v) {
                    Some(false) => RulerY::Off,
                    _ => default,
                },
            },
        }
    }

    pub(crate) fn from_str(s: &str) -> Option<RulerY> {
        Some(match s {
            "off" | "none" => RulerY::Off,
            "norm" | "amp" => RulerY::Norm,
            "db" | "dbfs" => RulerY::Db,
            "bits" | "samples" => RulerY::Bits,
            "percent" => RulerY::Percent,
            "hz" => RulerY::Hz,
            "value" => RulerY::Value,
            _ => return None,
        })
    }

    pub(crate) fn set(&mut self, v: &Value) -> bool {
        match v.as_str().and_then(Self::from_str) {
            Some(u) => {
                *self = u;
                true
            }
            None => false,
        }
    }
}

/// One view window as a valid display-axis slice: a non-positive length is the
/// whole axis, anything else clamps into `[0, 1]` with the shared zoom floor.
/// The one reading both of an element's own axes go through.
fn normalized_window(start: f64, len: f64, headroom: f64) -> (f64, f64) {
    let mut axis =
        crate::viewport::Axis::normalized(crate::viewport::Unit::Norm).with_headroom(headroom);
    axis.set_span(start, len);
    axis.span()
}

/// **A labelled point on the time axis** -- a cue, a section, a rehearsal
/// letter: three fields and nothing else, because that is what a marker is.
///
/// It is the ruler's, not a view's: a marker names a moment in the *multitrack*, so
/// every view of that axis shows the same ones and none of them owns them. It
/// draws no line down the picture (that is what a playhead and a selection band
/// are for) -- an arrow into the ruler's ticks, and a click on it puts the
/// transport at exactly the `time` it was placed at, not at the pixel the hand
/// landed on.
#[derive(Debug, Clone, PartialEq)]
pub struct Marker {
    /// Where it is, in timeline sample units -- the *exact* position, kept
    /// whatever the zoom.
    pub time: f64,
    /// What it says, written after its tag: optional, and empty for a
    /// marker a hand adds.
    pub label: String,
    /// Its own colour (`"#rrggbb"`/`"#rrggbbaa"`), or the series palette's by
    /// its place on the axis when it names none.
    pub color: Option<String>,
}

/// A marker has no name of its owner's: it is the one at its moment that says
/// what it says.
impl Thing for Marker {
    type Name<'a> = ();

    fn name(&self) -> Option<()> {
        None
    }

    fn stands_with(&self, other: &Self) -> bool {
        (self.time - other.time).abs() < 1.0 && self.label == other.label
    }

    fn put_as(&mut self, hand: &Self) {
        self.time = hand.time;
    }
}

impl Marker {
    /// The colour it draws in, resolved against the theme it is drawn under.
    pub fn color(
        &self,
        theme: &clausters_gui_draw::theme::Theme,
    ) -> clausters_gui_draw::theme::Color {
        self.color
            .as_deref()
            .and_then(clausters_gui_draw::theme::Tint::parse)
            .map(|tint| tint.on(theme))
            .unwrap_or(theme.flag)
    }
}

/// Parses the `markers` prop: a flat `[time, label, color, ...]` list, the
/// convention every list on this wire follows (a scalar array, so one
/// `/gui_set` can carry it as its JSON string). A trailing partial triple is
/// dropped, an empty colour means the theme's.
pub(crate) fn parse_markers(v: &Value) -> Option<Vec<Marker>> {
    let carried;
    let items = match v {
        Value::Array(items) => items,
        Value::String(s) => match serde_json::from_str::<Value>(s) {
            Ok(Value::Array(a)) => {
                carried = a;
                &carried
            }
            _ => return None,
        },
        _ => return None,
    };
    Some(
        items
            .as_chunks::<3>()
            .0
            .iter()
            .filter_map(|c| {
                Some(Marker {
                    time: c[0].as_f64()?.max(0.0),
                    label: c[1].as_str().unwrap_or_default().to_string(),
                    color: c[2].as_str().filter(|s| !s.is_empty()).map(str::to_string),
                })
            })
            .collect(),
    )
}

/// How wide a brush is where nothing says, in logical pixels.
pub const BRUSH: f64 = 16.0;

/// Parses a `sel_mask`: `{cols, rows, bits}`, the bits as bytes row by row
/// from the low edge, or its JSON string; an empty string is no mask. `None`
/// is a value that is not one.
fn parse_mask(v: &Value) -> Option<Option<Arc<Mask>>> {
    let mask: Mask = match v {
        Value::Null => return Some(None),
        Value::String(s) if s.is_empty() => return Some(None),
        Value::String(s) => serde_json::from_str(s).ok()?,
        v => serde_json::from_value(v.clone()).ok()?,
    };
    mask.is_well_formed().then(|| Some(Arc::new(mask)))
}

/// **A labelled span on the time axis** -- a section of a timeline: where it
/// starts and ends, in timeline sample units, what it is called and its own
/// colour (the theme's placed-object roles when it names none).
///
/// It is the ruler's, as a [`Marker`] is: a span names a stretch of the
/// multitrack, so the strip that rules the axis draws it, in a lane of its
/// own along the edge away from the ticks.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    /// Where it starts.
    pub start: f64,
    /// Where it ends.
    pub end: f64,
    /// What it says.
    pub label: String,
    /// Its own colour (`"#rrggbb"`/`"#rrggbbaa"`), or the theme's.
    pub color: Option<String>,
}

/// A span is the one between its two ends that says what it says.
impl Thing for Span {
    type Name<'a> = ();

    fn name(&self) -> Option<()> {
        None
    }

    fn stands_with(&self, other: &Self) -> bool {
        (self.start - other.start).abs() < 1.0
            && (self.end - other.end).abs() < 1.0
            && self.label == other.label
    }

    fn put_as(&mut self, hand: &Self) {
        (self.start, self.end) = (hand.start, hand.end);
    }
}

/// **A change of what the axis counts by**: a tempo or a meter from here on,
/// in timeline sample units, as its owner writes it. The ruler draws it in a
/// lane of its own (`host::changes`) and tells its owner what a hand does to
/// it; what counts the axis is its tempo map and its bars.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    /// Where it starts.
    pub time: f64,
    /// What it says.
    pub label: String,
    /// Whether a hand may carry it elsewhere.
    pub moves: bool,
    /// Whether the owner states it, or it is what stands with none.
    pub stated: bool,
    /// Whether it goes gradually to the next one, rising (`1`) or falling
    /// (`-1`); `0` where it holds.
    pub ramp: i8,
}

/// A change is the one at its time that says what it says.
impl Thing for Change {
    type Name<'a> = ();

    fn name(&self) -> Option<()> {
        None
    }

    fn stands_with(&self, other: &Self) -> bool {
        (self.time - other.time).abs() < 1.0 && self.label == other.label
    }

    fn put_as(&mut self, hand: &Self) {
        self.time = hand.time;
    }
}

/// Parses the `changes` prop: a flat `[time, label, state, ramp, ...]` list,
/// as [`parse_markers`] reads its triples. The state is `"moves"`, `"fixed"`,
/// or `"implied"` for one nobody stated.
pub(crate) fn parse_changes(v: &Value) -> Option<Vec<Change>> {
    let carried;
    let items = match v {
        Value::Array(items) => items,
        Value::String(s) => match serde_json::from_str::<Value>(s) {
            Ok(Value::Array(a)) => {
                carried = a;
                &carried
            }
            _ => return None,
        },
        _ => return None,
    };
    Some(
        items
            .as_chunks::<4>()
            .0
            .iter()
            .filter_map(|c| {
                Some(Change {
                    time: c[0].as_f64()?.max(0.0),
                    label: c[1].as_str().unwrap_or_default().to_string(),
                    moves: c[2] == "moves",
                    stated: c[2] != "implied",
                    ramp: c[3]
                        .as_f64()
                        .map_or(0, |r| r.signum() as i8 * i8::from(r != 0.0)),
                })
            })
            .collect(),
    )
}

/// Parses a `punch`: `[start, end]`, or its JSON string; an empty array is no
/// punch. `None` is a value that is not one.
fn parse_punch(v: &Value) -> Option<Vec<Span>> {
    let ends: Vec<f64> = match v {
        Value::String(s) => serde_json::from_str(s).ok()?,
        v => serde_json::from_value(v.clone()).ok()?,
    };
    match ends[..] {
        [] => Some(Vec::new()),
        [start, end] if end > start => Some(vec![Span {
            start: start.max(0.0),
            end,
            label: String::new(),
            color: None,
        }]),
        _ => None,
    }
}

/// Parses the `spans` prop: a flat `[start, end, label, color, ...]` list,
/// as [`parse_markers`] reads its triples. A span that ends before it starts
/// is dropped.
pub(crate) fn parse_spans(v: &Value) -> Option<Vec<Span>> {
    let carried;
    let items = match v {
        Value::Array(items) => items,
        Value::String(s) => match serde_json::from_str::<Value>(s) {
            Ok(Value::Array(a)) => {
                carried = a;
                &carried
            }
            _ => return None,
        },
        _ => return None,
    };
    Some(
        items
            .as_chunks::<4>()
            .0
            .iter()
            .filter_map(|c| {
                let (start, end) = (c[0].as_f64()?.max(0.0), c[1].as_f64()?);
                (end > start).then(|| Span {
                    start,
                    end,
                    label: c[2].as_str().unwrap_or_default().to_string(),
                    color: c[3].as_str().filter(|s| !s.is_empty()).map(str::to_string),
                })
            })
            .collect(),
    )
}

/// The markers as the flat list they arrived in -- what `/gui_query` reports and
/// what an edit-back carries, so what comes out is what a `/gui_set` takes.
pub fn markers_json(markers: &[Marker]) -> Value {
    let mut out = Vec::with_capacity(markers.len() * 3);
    for m in markers {
        out.push(Value::from(m.time));
        out.push(Value::from(m.label.clone()));
        out.push(Value::from(m.color.clone().unwrap_or_default()));
    }
    Value::Array(out)
}

/// **What a time axis counts in**: the unit of its ruler, its rate and its
/// tempo and bars, taken off an axis ([`EditorProps::count`]) for a time that
/// is written elsewhere as it writes one.
#[derive(Debug, Clone, Default)]
pub struct TimeCount {
    pub ruler: Ruler,
    pub sample_rate: f64,
    pub tempo: f64,
    pub tempo_map: Option<Arc<TempoMap>>,
    pub beat_at: f64,
    pub quant: f64,
    pub bars: Arc<Vec<[f64; 3]>>,
    /// The time signatures it states, `[beat, beats, unit]` each.
    pub meter_map: Arc<Vec<[f64; 3]>>,
}

/// A map is another by its entries: its count of edits is a cache's to read.
impl PartialEq for TimeCount {
    fn eq(&self, other: &Self) -> bool {
        let map = |count: &Self| count.tempo_map.as_ref().map(|map| map.breakpoints());
        self.ruler == other.ruler
            && self.sample_rate == other.sample_rate
            && self.tempo == other.tempo
            && self.beat_at == other.beat_at
            && self.quant == other.quant
            && self.bars == other.bars
            && self.meter_map == other.meter_map
            && map(self) == map(other)
    }
}

impl TimeCount {
    /// The props of an axis it is made of.
    pub const KEYS: [&str; 8] = [
        "ruler",
        "sample_rate",
        "tempo",
        "tempo_map",
        "beat_at",
        "quant",
        "bars",
        "meter_map",
    ];

    /// The unit as a time is written in it: clock time for an axis with no
    /// ruler.
    pub fn unit(&self) -> TimeUnit<'_> {
        let beats = TimeUnit::Beats {
            tempo: self.tempo,
            beat_at: self.beat_at,
            quant: self.quant,
            map: self.tempo_map.as_deref(),
            bars: &self.bars,
        };
        self.ruler.unit(beats)
    }

    /// The beat second `secs` falls on.
    fn beat(&self, secs: f64) -> f64 {
        match &self.tempo_map {
            Some(map) => map.beats_at(secs),
            None => self.beat_at + secs * self.tempo,
        }
    }

    /// **The tempo at second `secs`**, in beats a minute; `None` for an axis
    /// that states none.
    pub fn tempo_at(&self, secs: f64) -> Option<f64> {
        let tempo = match &self.tempo_map {
            Some(map) => map.tempo_at(map.beats_at(secs)),
            None => self.tempo,
        };
        (tempo > 0.0).then_some(tempo * 60.0)
    }

    /// **The time signature at second `secs`**, as it is written: the last
    /// one stated at or before it, and until the first the bars of `quant`
    /// quarters the axis is ruled in. `None` for an axis with no bars.
    pub fn meter_at(&self, secs: f64) -> Option<String> {
        // a place a hair before a change, for the arithmetic, is on it
        let beat = self.beat(secs) + 1e-9;
        let stated = self.meter_map.iter().rev().find(|[at, ..]| *at <= beat);
        let [beats, unit] = match stated {
            Some([_, beats, unit]) => [*beats, *unit],
            None => [self.quant, 4.0],
        };
        (beats > 0.0 && unit > 0.0).then(|| format!("{beats}/{unit}"))
    }
}

impl Ruler {
    /// The unit this ruler counts in, `beats` being its axis' own: clock time
    /// for an axis with no ruler.
    pub(crate) fn unit(self, beats: TimeUnit<'_>) -> TimeUnit<'_> {
        match self {
            Ruler::Samples => TimeUnit::Samples,
            Ruler::Timecode(rate) => TimeUnit::Timecode(rate),
            Ruler::Beats => beats,
            Ruler::Time | Ruler::Off => TimeUnit::Seconds,
        }
    }
}

/// The editor chrome both heavy views share: the time-ruler (x) mode and the
/// vertical (y) ruler unit -- each independently switchable off, each drawn in
/// its own strip beside the body -- the sample rate placing the time labels
/// (0 = unknown), the beat grid of the `beats` ruler (`tempo` in beats per
/// second -- the client `Clock` convention -- `beat_at` the beat position of
/// buffer sample 0, `quant` the beats per bar), the `bit_depth` the `bits`
/// amplitude unit quantizes to, a `[sel_start, sel_len)` selection in sample
/// units (`sel_len <= 0` = none; drawn as an overlay, dragged with the
/// pointer, round-tripped as a `"selection"` event / `/gui_set`), and the
/// playhead origin `playhead_at` -- the engine sample-clock value that maps to
/// buffer sample 0 (negative = no playhead; the line then tracks
/// `sample_clock - playhead_at` with zero messages natively) -- and the
/// **vertical view window** `y_start`/`y_len` in normalized display units
/// (`0, 1` = the full axis, the default): the visible slice of the amplitude
/// axis (waveform) or of the frequency display axis (spectrogram), zoomed and
/// panned with the pointer on the y-ruler strip, settable via `/gui_set` and
/// reported live as a `"view_y"` event (a non-positive `y_len` resets to the
/// full axis).
///
/// `x_start`/`x_len` are the **horizontal** window of an element that owns its
/// own x axis -- a navigable spectrum, whose x measures frequency rather than
/// the window's time -- in the same normalized display units and with the same
/// rule (`0, 1` = the whole axis, a non-positive length resets to it), reported
/// as a `"view_x"` event. They arrive on the wire as the x axis' own
/// `view_start`/`view_len` (`axes.x.start`/`len`), which is the same *question*
/// a timeline member's window answers and the reason it is not a second pair of
/// names; what differs is who owns the answer. On a member of a navigation
/// group those keys never reach here -- the group model takes them, in samples
/// (see `host::timeline`) -- so exactly one of the two readings is ever live for
/// a given widget. Over a frequency axis this pair is the window that was
/// **asked** for and not necessarily the one on the screen: the analysis has a
/// resolution, and
/// [`SignalElement::freq_window`](crate::host::elements::signal::SignalElement::freq_window)
/// opens the request wherever it is finer than the bins are where it sits.
///
/// `link` is the widget's **navigation group** (see `host::timeline`): every
/// timeline view declaring the same link id shares one horizontal view,
/// selection and playhead -- a gesture or `/gui_set` on any member applies to
/// all of them. Without a `link` the widget navigates alone. The selection and
/// playhead fields here are the **def-time seed** of that group and nothing
/// more: once the group exists it holds those values, every reader takes them
/// from it, and these fields no longer move. Only the y axis stays per-widget.
///
/// `offset` is the widget's **placement** on its group's shared timeline (in
/// timeline sample units): the view's own data sample 0 sits at timeline
/// position `offset`, so a clip starting late draws shifted right and lengthens
/// its group's timeline to `offset + data_len`. It is per-member (unlike the
/// group-wide `link`/`sel_*`/`view_*`), but a change still re-clamps the group
/// window and repaints every member, so it routes through the group model too.
/// All members are at `offset = 0` until a multitrack layout places them.
#[derive(Debug, Clone)]
pub struct EditorProps {
    /// **The time unit**: what the readouts, the grid and the strip (where
    /// there is one) count in -- or `Off`, no strip and clock time read.
    pub ruler: Ruler,
    /// **Whether the view reserves its own strip** for that ruler (the
    /// `ruler_strip` prop, `axes.x.strip`), true unless told: an application
    /// that composes the one time ruler of its window over the view turns it
    /// off, and the view still reads its time in the unit.
    pub ruler_strip: bool,
    /// The `dir` prop: which edge of the ruler strip its ticks and labels hug
    /// ([`RulerDir`]). `Up` for every strip reserved *under* a view's body,
    /// which is where the host puts its own; a free-standing `timeruler` is
    /// placed by the document and defaults to `Down`, the ruler-above-the-
    /// lanes it is usually placed as.
    pub dir: RulerDir,
    pub ruler_y: RulerY,
    /// **Whether the view reserves its own strip** for its vertical ruler (the
    /// `ruler_y_strip` prop, `axes.y.strip`), true unless told: the twin of
    /// [`ruler_strip`](Self::ruler_strip). An application that stands a value
    /// ruler beside the view (a `field` that `rules` it) turns it off, and the
    /// view keeps its unit, which is what that ruler reads.
    pub ruler_y_strip: bool,
    pub sample_rate: f64,
    pub bit_depth: u32,
    pub tempo: f64,
    /// **The multitrack's beat-to-second map**, when the axis has one.
    ///
    /// `tempo` is the same statement with one segment in it, and the pair is
    /// not a duplication: a beat is a logical coordinate, and what turns one
    /// into a second is a function that a multitrack may change along its length.
    /// Held behind an `Arc` because the chrome is cloned per frame and a map
    /// is a list, not a number; shared rather than copied, so the ruler reads
    /// the same one the clip placements were computed from.
    ///
    /// Where it is present it **wins over `tempo` and `beat_at`**: it answers
    /// the same question with more of the multitrack in it, and it carries its own
    /// anchoring ([`TempoMap::anchored`]).
    pub tempo_map: Option<Arc<TempoMap>>,
    pub beat_at: f64,
    pub quant: f64,
    /// **The page's bars**, where the axis has them: runs of bars of one
    /// length, `[beat, length, number]` each ([`clausters_core::timing::counting::bars_in`]).
    /// Empty, every bar is `quant` beats.
    pub bars: Arc<Vec<[f64; 3]>>,
    /// **The time signatures stated on this axis**, `[beat, beats, unit]`
    /// each, in order: what a reading of the meter says
    /// ([`TimeCount::meter_at`]). They place nothing, which is the bars'.
    pub meter_map: Arc<Vec<[f64; 3]>>,
    /// **The grid a placement lands on, in beats** -- a quarter for a
    /// sixteenth -- read through `tempo_map` (else `tempo` and `beat_at`), so
    /// a line is a beat wherever the tempo puts it. `0` for none, where a
    /// view's own `snap` (a length in units) is what it lands on.
    pub grid: f64,
    /// **Whether a placement snaps to that grid** -- the snap-to-grid switch.
    /// Off, a drag, a paste, a split and step entry land where the hand put
    /// them; `quantize` still moves onto the grid, which is what it is for.
    pub grid_snap: bool,
    /// **Whether a box moves by whole grid steps** from where it was, rather
    /// than landing on a grid line: the relative grid. What a box off the
    /// grid keeps: its distance from the line before it.
    pub grid_relative: bool,
    /// **Whether the grid is drawn**: a line at each bar and at each step down
    /// a view that has one (`host::grid`), true unless told.
    pub grid_lines: bool,
    pub sel_start: f64,
    pub sel_len: f64,
    pub playhead_at: f64,
    /// A **static** playhead: the timeline position of the transport's cursor
    /// when nothing is playing (`< 0` = none). `playhead_at` anchors the line to
    /// the engine clock and *sweeps*; this one stands still -- a located, stopped
    /// transport has a cursor, and it must not drift with the clock.
    pub playhead: f64,
    /// **The position cursor** (`< 0` = none): where a playback starts and
    /// where a paste lands, in the same timeline samples as the playhead.
    ///
    /// The other line, and the one a hand *places* -- by a click on the time
    /// ruler and by nothing else. Neither of the playhead props is it: those
    /// two are one line in two states (swept from the clock, or parked where
    /// the transport stopped), and both say where the **music** is. This says
    /// where the **reader** is, so the content never moves it, playing never
    /// moves it, and it stays where it was put.
    ///
    /// Group-wide like the rest of the axis' state, because a paste anchor
    /// that differed between two lanes of one multitrack would not be an anchor.
    pub cursor: f64,
    /// The sweep's **loop region**, in the same sample units as `playhead`:
    /// with `playhead_loop_len > 0` the swept line wraps inside
    /// `[playhead_loop_start, + len)` instead of running straight past it, so
    /// a repeating region can be followed on the same one anchor and still
    /// costs no message per frame. A non-positive length is the straight pass.
    pub playhead_loop_start: f64,
    pub playhead_loop_len: f64,
    pub y_start: f64,
    pub y_len: f64,
    /// **How far past its domain the vertical window may be opened**, as a
    /// multiple of it. It is a property of what the axis *measures* and so it
    /// is set by the element rather than by the wire: an **amplitude** axis
    /// takes [`crate::viewport::AMP_HEADROOM`], because a floating-point
    /// signal can sit above full scale and has to be readable there; a
    /// **frequency** axis takes 1, because there is nothing above Nyquist to
    /// open onto.
    pub y_headroom: f64,
    /// **What the vertical measures right now**, which is what the window
    /// above is a window *of*. Set by the element from its stack's axis.
    pub y_measure: YMeasure,
    /// **The vertical window of the quantity that is not on the axis**: a
    /// stack that moves its axis from amplitude to frequency parks the
    /// amplitude window, its unit and its headroom here and takes up the
    /// frequency one where it was left, so each quantity keeps its own zoom.
    /// A zoom is a window over one quantity, and read over another it names
    /// nothing.
    pub y_parked: Option<ParkedY>,
    /// The selection's **second axis**: the value range it is restricted to, in
    /// the element's own units (`sel_max <= sel_min` = the whole domain, which
    /// is no restriction at all).
    ///
    /// Per-widget and not the group's, unlike `sel_start`/`sel_len`, for the
    /// reason the y window is: a group is one *time* axis shared by views that
    /// measure different things vertically, so a range in it would restrict a
    /// spectrogram in hertz by a waveform's amplitudes.
    pub sel_min: f64,
    pub sel_max: f64,
    /// **The shape inside that rectangle**, where a lasso drew one: a grid of
    /// cells over the span and the range, the first row at `sel_min`.
    pub sel_mask: Option<Arc<Mask>>,
    /// How wide the brush of the `brush` step is, in logical pixels.
    pub brush: f64,
    /// The analysis window an edit of the region selected is made with, in
    /// samples, where it is not the picture's own; `0` where nothing says.
    pub edit_window: f64,
    /// The line a lasso or a brush is drawing, while the hand holds it.
    pub drawn: Option<Arc<DrawnLine>>,
    pub x_start: f64,
    pub x_len: f64,
    pub link: Option<i32>,
    pub offset: f64,
    /// **Whether this view's window follows its content.** `true` -- the
    /// default, and what every view did before there was a switch -- refits a
    /// window that was showing the whole timeline when the content changes, so
    /// a lane that grows goes on showing all of it.
    ///
    /// `false` says the window is the **reader's**: the extent is still
    /// registered (the axis knows how far it can go) and nothing moves it. That
    /// is what an editor wants, and the reason is that a content change is
    /// mostly the reader's *own* edit -- undoing a trim, splitting a clip,
    /// dragging one onto another lane -- and an edit that re-frames the view is
    /// the window starting over under the hand that made it.
    pub autofit: bool,
    /// **The labelled points on this axis** ([`Marker`]), `None` when the
    /// axis states none. They are the ruler's, and a ruler is a strip every
    /// timeline view can reserve, so they ride here with the rest of the
    /// chrome rather than on one widget kind. A ruler given them, even an
    /// empty list, keeps a lane for them and takes them by hand
    /// (`ruler::lanes`); one given none has neither.
    pub markers: Option<Vec<Marker>>,
    /// **The labelled spans on this axis** ([`Span`]), `None` when the axis
    /// states none: a ruler given them, even an empty list, keeps a lane for
    /// them, so a span added or taken away moves nothing else on the strip.
    pub spans: Option<Vec<Span>>,
    /// **The changes of its tempo and its meter** ([`Change`]), `None` when the
    /// axis states none: a ruler given them keeps a lane for them.
    pub changes: Option<Vec<Change>>,
    /// **Where a recording is kept on this axis**, one span or none, drawn on
    /// the row of the ticks: the `punch` prop, `start end`.
    pub punch: Vec<Span>,
    /// **The marker a hand carries along the ruler**, and the one it left there
    /// until it is answered.
    pub held_marker: Hold<Marker>,
    /// The span an edge of which it moves, the same way.
    pub held_span: Hold<Span>,
    /// The punch an end of which it moves, the same way.
    pub held_punch: Hold<Span>,
    /// The change it carries, the same way.
    pub held_change: Hold<Change>,
    /// **The owner's list a ruler's secondary button opens**, after the
    /// ruler's own entries (`gestures::ruler_menu`): the bar's View > Ruler,
    /// performed as from the bar. The `ruler_menu` prop.
    pub ruler_menu: Vec<crate::host::menu::Entry>,
    /// **The owner's list over a span**, each entry acting on the span it
    /// was opened over: the `span_menu` prop.
    pub span_menu: Vec<crate::host::menu::Entry>,
}

impl EditorProps {
    /// What a hand left on the ruler is answered ([`Hold::answered`]).
    pub(crate) fn answered(&mut self) {
        self.held_marker.answered();
        self.held_span.answered();
        self.held_punch.answered();
        self.held_change.answered();
    }

    /// **The markers on this axis**, none where it states none.
    #[must_use]
    pub fn marks(&self) -> &[Marker] {
        self.markers.as_deref().unwrap_or_default()
    }

    /// **How thick the view's own time-ruler strip is**: none where it draws
    /// none, else the row of its ticks and a lane for each kind its axis
    /// states (`ruler::lanes`).
    #[must_use]
    pub(crate) fn strip_h(&self, m: &clausters_gui_draw::metrics::Metrics) -> f32 {
        if self.strip() {
            crate::host::ruler::lanes::thickness(&self.lanes(), m)
        } else {
            0.0
        }
    }

    /// **The lanes its time ruler keeps** beside its ticks, one for each
    /// kind the axis states even as an empty list, in the order they stack
    /// away from the ticks.
    #[must_use]
    pub(crate) fn lanes(&self) -> Vec<crate::host::ruler::lanes::Lane> {
        use crate::host::ruler::lanes::{self, Lane};
        lanes::of(|lane| match lane {
            Lane::Markers => self.markers.is_some(),
            Lane::Changes => self.changes.is_some(),
            Lane::Spans => self.spans.is_some(),
        })
    }

    /// **`strip` laid out** for this axis: the row of its ticks and its
    /// lanes, on the side its `dir` faces.
    #[must_use]
    pub(crate) fn split_strip(
        &self,
        strip: clausters_gui_draw::rect::Rect,
        m: &clausters_gui_draw::metrics::Metrics,
    ) -> crate::host::ruler::lanes::Split {
        crate::host::ruler::lanes::split(strip, self.dir, &self.lanes(), m)
    }

    /// The chrome of a **free-standing** ruler strip: the shared parse with
    /// `dir` defaulting to [`RulerDir::Down`], because a document that places
    /// a ruler of its own places it above what it rules.
    pub(crate) fn parse_ruler(props: &serde_json::Map<String, Value>) -> EditorProps {
        let mut editor = Self::parse(props, RulerY::Off);
        editor.dir = RulerDir::parse(props, RulerDir::Down);
        editor
    }

    /// Parses the shared chrome; `default_y` is the view's own default
    /// vertical unit (`Norm` for the waveform, `Hz` for the spectrogram).
    pub(crate) fn parse(props: &serde_json::Map<String, Value>, default_y: RulerY) -> EditorProps {
        EditorProps {
            ruler: Ruler::parse(props),
            ruler_strip: props.get("ruler_strip").and_then(truthy).unwrap_or(true),
            dir: RulerDir::parse(props, RulerDir::Up),
            ruler_y: RulerY::parse(props, default_y),
            ruler_y_strip: props.get("ruler_y_strip").and_then(truthy).unwrap_or(true),
            sample_rate: number_f64(props, "sample_rate", 0.0),
            bit_depth: props
                .get("bit_depth")
                .and_then(Value::as_u64)
                .map(|n| (n as u32).clamp(2, 32))
                .unwrap_or(16),
            tempo: number_f64(props, "tempo", 1.0),
            tempo_map: props.get("tempo_map").and_then(parse_tempo_map),
            beat_at: number_f64(props, "beat_at", 0.0),
            quant: number_f64(props, "quant", 4.0),
            bars: Arc::new(props.get("bars").map(parse_bars).unwrap_or_default()),
            meter_map: Arc::new(props.get("meter_map").map(parse_bars).unwrap_or_default()),
            grid: number_f64(props, "grid", 0.0).max(0.0),
            grid_snap: props.get("grid_snap").and_then(truthy).unwrap_or(true),
            grid_relative: props.get("grid_relative").and_then(truthy).unwrap_or(false),
            grid_lines: props.get("grid_lines").and_then(truthy).unwrap_or(true),
            sel_start: number_f64(props, "sel_start", 0.0),
            sel_len: number_f64(props, "sel_len", 0.0),
            playhead_at: number_f64(props, "playhead_at", -1.0),
            playhead: number_f64(props, "playhead", -1.0),
            cursor: number_f64(props, "cursor", -1.0),
            playhead_loop_start: number_f64(props, "playhead_loop_start", 0.0),
            playhead_loop_len: number_f64(props, "playhead_loop_len", 0.0),
            y_start: number_f64(props, "y_start", 0.0),
            y_len: number_f64(props, "y_len", 1.0),
            y_headroom: 1.0,
            y_measure: YMeasure::Value,
            y_parked: None,
            sel_min: number_f64(props, "sel_min", 0.0),
            sel_max: number_f64(props, "sel_max", 0.0),
            sel_mask: props.get("sel_mask").and_then(parse_mask).flatten(),
            brush: number_f64(props, "brush", BRUSH),
            edit_window: number_f64(props, "edit_window", 0.0),
            drawn: None,
            x_start: number_f64(props, "view_start", 0.0),
            x_len: number_f64(props, "view_len", 1.0),
            link: props
                .get("link")
                .and_then(Value::as_i64)
                .filter(|n| *n >= 0)
                .map(|n| n as i32),
            offset: number_f64(props, "offset", 0.0).max(0.0),
            autofit: props.get("autofit").and_then(truthy).unwrap_or(true),
            markers: props.get("markers").and_then(parse_markers),
            spans: props.get("spans").and_then(parse_spans),
            changes: props.get("changes").and_then(parse_changes),
            punch: props.get("punch").and_then(parse_punch).unwrap_or_default(),
            held_marker: Hold::default(),
            held_span: Hold::default(),
            held_punch: Hold::default(),
            held_change: Hold::default(),
            ruler_menu: props
                .get("ruler_menu")
                .map(crate::host::menu::parse)
                .unwrap_or_default(),
            span_menu: props
                .get("span_menu")
                .map(crate::host::menu::parse)
                .unwrap_or_default(),
        }
    }

    /// **The grid a placement on this axis lands on**, on an axis of `rate`
    /// units a second: `grid` beats through the axis' tempo map when it has a
    /// grid and the snap-to-grid switch is on, whole units when it is off,
    /// else a view's own `snap` units (`0` for whole units).
    pub fn placement_grid(&self, rate: f64, snap: f64) -> Grid {
        if self.grid > 0.0 && !self.grid_snap {
            return Grid::None;
        }
        self.quantize_grid(rate, snap)
    }

    /// **The grid a quantize moves onto**: the axis' `grid` in beats whether
    /// or not placements snap to it, else a view's own `snap` units.
    pub fn quantize_grid(&self, rate: f64, snap: f64) -> Grid {
        if self.grid <= 0.0 {
            return Grid::units(snap);
        }
        let map = self.tempo_map.clone().unwrap_or_else(|| {
            Arc::new(
                TempoMap::anchored(self.tempo, self.beat_at, 0.0)
                    .unwrap_or_else(|_| TempoMap::new(1.0)),
            )
        });
        Grid::beats(self.grid, (self.bars.clone(), self.quant), map, rate)
    }

    /// The chrome of a **clip body**: none of it. A body is drawn against the
    /// axes of the clip holding it, so it owns no ruler, no selection, no
    /// playhead and no navigation group -- everything a container answers for.
    pub(crate) fn body() -> EditorProps {
        EditorProps {
            ruler: Ruler::Off,
            ruler_y: RulerY::Off,
            ..EditorProps::parse(&serde_json::Map::new(), RulerY::Off)
        }
    }

    /// The vertical view window as a valid display-axis slice: a non-positive
    /// length resets to the full axis, anything else clamps into `[0, 1]`
    /// (with the shared zoom floor). The raw `y_start`/`y_len` props are kept
    /// as set and validated only here, at read time -- clamping inside
    /// `apply` would make one `/gui_set` carrying both keys order-dependent
    /// (`y_start` would clamp against the *old* `y_len` before the new one
    /// lands).
    pub fn y_view(&self) -> (f64, f64) {
        normalized_window(self.y_start, self.y_len, self.y_headroom)
    }

    /// **The vertical, over `measure`**: nothing when it already measures
    /// that; else the window, the unit and the headroom of the quantity
    /// leaving the axis are parked ([`Self::y_parked`]) and the arriving one's
    /// are taken up -- where it was left, or whole, in `ruler_y` and with
    /// `headroom`, the first time it is on the axis.
    pub fn measure_y(&mut self, measure: YMeasure, ruler_y: RulerY, headroom: f64) {
        if self.y_measure == measure {
            return;
        }
        let leaving = self.parked();
        let arriving = self
            .y_parked
            .take()
            .filter(|p| p.measure == measure)
            .unwrap_or(ParkedY {
                measure,
                start: 0.0,
                len: 1.0,
                ruler_y,
                headroom,
            });
        self.y_parked = Some(leaving);
        self.take_up(arriving);
    }

    /// The vertical as it stands, to be parked.
    fn parked(&self) -> ParkedY {
        ParkedY {
            measure: self.y_measure,
            start: self.y_start,
            len: self.y_len,
            ruler_y: self.ruler_y,
            headroom: self.y_headroom,
        }
    }

    fn take_up(&mut self, y: ParkedY) {
        self.y_measure = y.measure;
        (self.y_start, self.y_len) = (y.start, y.len);
        // A ruler switched off stays off: the strip is the def's to ask for.
        if self.ruler_y != RulerY::Off {
            self.ruler_y = y.ruler_y;
        }
        self.y_headroom = y.headroom;
    }

    /// **The vertical a redefinition carries from `was`**: the window where
    /// both measure the same quantity, and otherwise the one `was` had parked
    /// for this quantity -- so a def that moved the axis to the other quantity
    /// neither reads one window over the other nor forgets either. `start`
    /// and `len` say which half of the window is carried at all: the half the
    /// def did not state.
    pub(crate) fn carry_y(&mut self, was: &EditorProps, (start, len): (bool, bool)) {
        let from = if was.y_measure == self.y_measure {
            self.y_parked = was.y_parked;
            Some((was.y_start, was.y_len))
        } else {
            let parked = was.y_parked.filter(|p| p.measure == self.y_measure);
            self.y_parked = Some(was.parked());
            parked.map(|p| (p.start, p.len))
        };
        if let Some((was_start, was_len)) = from {
            if start {
                self.y_start = was_start;
            }
            if len {
                self.y_len = was_len;
            }
        }
    }

    /// The selection's value range, or `None` where it is not restricted on
    /// that axis -- the pair read the way [`Self::y_view`] reads the window,
    /// with the ordering done here rather than in `apply`, so one `/gui_set`
    /// carrying both keys does not depend on their order.
    ///
    /// An empty or inverted pair is *no restriction*, deliberately the same
    /// convention `sel_len <= 0` uses on the time axis: a selection that names
    /// no range holds the whole domain, and travels as the plain two-number
    /// span the wire has always carried.
    pub fn value_range(&self) -> Option<(f64, f64)> {
        (self.sel_max > self.sel_min).then_some((self.sel_min, self.sel_max))
    }

    /// The horizontal view window of an element that owns its x axis, read the
    /// same way [`Self::y_view`] reads the vertical one -- validated here rather
    /// than in `apply`, for the same reason: one `/gui_set` carrying both keys
    /// must not depend on their order.
    /// **Whether the view draws its own time-ruler strip**: a unit, and no
    /// window ruler composed over it.
    #[must_use]
    pub fn strip(&self) -> bool {
        self.ruler != Ruler::Off && self.ruler_strip
    }

    /// **Whether the view draws its own value-ruler strip**: a vertical unit,
    /// and no value ruler standing beside it.
    #[must_use]
    pub fn y_strip(&self) -> bool {
        self.ruler_y != RulerY::Off && self.ruler_y_strip
    }

    /// **Whether the vertical measures plain values rather than audio**: a
    /// view ruled in [`RulerY::Value`], the one unit that is not a unit of full
    /// scale. Its samples have no full scale to leave and no band-limited
    /// signal between them, so a trace over them marks no overs, draws no
    /// reconstruction and fits its range to the data
    /// (`docs/decisions.md`, "A trace ruled in values is not audio").
    #[must_use]
    pub fn measures_values(&self) -> bool {
        self.ruler_y == RulerY::Value
    }

    pub fn x_view(&self) -> (f64, f64) {
        normalized_window(self.x_start, self.x_len, 1.0)
    }

    /// **What this axis counts in**, for a time written by it.
    #[must_use]
    pub fn count(&self) -> TimeCount {
        TimeCount {
            ruler: self.ruler,
            sample_rate: self.sample_rate,
            tempo: self.tempo,
            tempo_map: self.tempo_map.clone(),
            beat_at: self.beat_at,
            quant: self.quant,
            bars: self.bars.clone(),
            meter_map: self.meter_map.clone(),
        }
    }

    /// **Counting as the axis `of` does**: what a body placed in a pane says
    /// its times by, since the axis, its unit and its tempo are the pane's.
    pub(crate) fn counts_as(&mut self, of: &EditorProps) {
        self.ruler = of.ruler;
        // a pane that states no rate is on its body's
        if of.sample_rate > 0.0 {
            self.sample_rate = of.sample_rate;
        }
        self.tempo = of.tempo;
        self.tempo_map.clone_from(&of.tempo_map);
        self.beat_at = of.beat_at;
        self.quant = of.quant;
        self.bars.clone_from(&of.bars);
    }

    pub(crate) fn apply(&mut self, key: &str, v: &Value) -> bool {
        match key {
            "ruler" => self.ruler.set(v),
            "ruler_strip" => truthy(v).map(|on| self.ruler_strip = on).is_some(),
            "ruler_y_strip" => truthy(v).map(|on| self.ruler_y_strip = on).is_some(),
            "dir" => v
                .as_str()
                .and_then(RulerDir::from_str)
                .map(|d| self.dir = d)
                .is_some(),
            "ruler_y" => self.ruler_y.set(v),
            "sample_rate" => set_f64(&mut self.sample_rate, v),
            "bit_depth" => v
                .as_u64()
                .map(|n| self.bit_depth = (n as u32).clamp(2, 32))
                .is_some(),
            "tempo" => set_f64(&mut self.tempo, v),
            // A map arriving live replaces the axis' own; `null` (or any
            // malformed value) takes it away, which is how a multitrack goes back
            // to one tempo without the view being rebuilt.
            "tempo_map" => {
                self.tempo_map = parse_tempo_map(v);
                true
            }
            "beat_at" => set_f64(&mut self.beat_at, v),
            "quant" => set_f64(&mut self.quant, v),
            "bars" => {
                self.bars = Arc::new(parse_bars(v));
                true
            }
            "meter_map" => {
                self.meter_map = Arc::new(parse_bars(v));
                true
            }
            "grid" => v.as_f64().map(|g| self.grid = g.max(0.0)).is_some(),
            "grid_snap" => truthy(v).map(|on| self.grid_snap = on).is_some(),
            "grid_relative" => truthy(v).map(|on| self.grid_relative = on).is_some(),
            "grid_lines" => truthy(v).map(|on| self.grid_lines = on).is_some(),
            "autofit" => truthy(v).map(|b| self.autofit = b).is_some(),
            "sel_start" => set_f64(&mut self.sel_start, v),
            "sel_len" => set_f64(&mut self.sel_len, v),
            "playhead_at" => set_f64(&mut self.playhead_at, v),
            "playhead" => set_f64(&mut self.playhead, v),
            "cursor" => set_f64(&mut self.cursor, v),
            "playhead_loop_start" => set_f64(&mut self.playhead_loop_start, v),
            "playhead_loop_len" => set_f64(&mut self.playhead_loop_len, v),
            "y_start" => set_f64(&mut self.y_start, v),
            "y_len" => set_f64(&mut self.y_len, v),
            "sel_min" => set_f64(&mut self.sel_min, v),
            "sel_max" => set_f64(&mut self.sel_max, v),
            "sel_mask" => parse_mask(v).map(|mask| self.sel_mask = mask).is_some(),
            "brush" => set_f64(&mut self.brush, v),
            "edit_window" => set_f64(&mut self.edit_window, v),
            "markers" => match parse_markers(v) {
                Some(mut markers) => {
                    self.held_marker.adopt(&mut markers);
                    self.markers = Some(markers);
                    true
                }
                None => false,
            },
            "spans" => match parse_spans(v) {
                Some(mut spans) => {
                    self.held_span.adopt(&mut spans);
                    self.spans = Some(spans);
                    true
                }
                None => false,
            },
            "punch" => match parse_punch(v) {
                Some(mut punch) => {
                    self.held_punch.adopt(&mut punch);
                    self.punch = punch;
                    true
                }
                None => false,
            },
            "changes" => match parse_changes(v) {
                Some(mut changes) => {
                    self.held_change.adopt(&mut changes);
                    self.changes = Some(changes);
                    true
                }
                None => false,
            },
            "view_start" => set_f64(&mut self.x_start, v),
            "view_len" => set_f64(&mut self.x_len, v),
            "ruler_menu" => {
                self.ruler_menu = crate::host::menu::parse(v);
                true
            }
            "span_menu" => {
                self.span_menu = crate::host::menu::parse(v);
                true
            }
            _ => false,
        }
    }
}

/// A container's flow tuning: the inner `margin`, the `gap` between children,
/// and a fixed `cols` count for the `grid` layout. Absent values keep the
/// defaults the layout engine always used (margin 6, gap 6, near-square grid).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Flow {
    pub margin: Option<Length>,
    pub gap: Option<Length>,
    pub cols: Option<u32>,
    /// The `split` prop of a `row` or a `col`: the gap between two children is
    /// a **divider** a drag moves, trading room between the two
    /// ([`crate::host::chrome`]).
    pub split: bool,
    /// The `pack` prop of a `row` or a `col`: each child takes **what its
    /// content wants** along the strip -- a button as wide as what it says --
    /// and only a child that names a `weight` shares what is left. Without it
    /// the children with no size of their own share the strip evenly, which is
    /// right for a row of work surfaces and wrong for a row of tools.
    pub pack: bool,
    /// **The flow of a dialog's card**: with no `margin` or `gap` of its own
    /// it is inset by the dialog's inset and its parts stand the dialog's gap
    /// apart, where any other container takes the window's. Set with the
    /// `modal` prop, never on the wire.
    pub card: bool,
    /// The `divide` prop of a `col`: **a list of rows**, a line between each
    /// two, every row at least `list_row_h` tall -- the design system's
    /// divided list, which a frame around it closes.
    pub divide: bool,
}

/// What a `layout` shows of itself: a title strip, a frame, whether it is
/// folded to its title, and whether it stands over the window as a dialog.
///
/// Props of the container, like its flow -- and like its flow they are state
/// nobody keeps for it: a folded group is a prop set live and reported when a
/// hand changes it, for whoever owns the session to keep.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Group {
    /// The `title` prop: a strip along the top naming the group.
    pub title: Option<String>,
    /// The `frame` prop: a line around the group.
    pub frame: bool,
    /// The `ground` prop: **what the group stands on**, and all it holds with
    /// it -- a role of the theme, or a color -- its corners rounded, so a
    /// section reads apart from what is beside it.
    pub ground: Option<clausters_gui_draw::theme::Tint>,
    /// The `collapsed` prop. `None` is a plain group; `Some` makes it a
    /// **section** -- its title strip folds it and unfolds it -- and says which
    /// it is now.
    pub collapsed: Option<bool>,
    /// The `modal` prop: a **dialog**. It is placed over the window instead of
    /// in its parent's flow, and takes every press while it exists.
    pub modal: bool,
    /// A dialog's `description`: a sentence under its title, quieter, wrapped
    /// to the card.
    pub description: Option<String>,
    /// A dialog's `alert` prop: the **alert dialog**, which asks before
    /// something is done -- narrower, its title larger, no close button, and
    /// a press off it does not close it.
    pub alert: bool,
    /// A dialog's `wide` prop: a dialog of settings, which grows wider than
    /// one that asks a question.
    pub wide: bool,
    /// A dialog's `large` prop: one that holds a browser (a file dialog),
    /// as large as the window lets it, its content sharing what it gets.
    pub large: bool,
    /// A dialog's `popover` prop: it stands **where the gesture that asked
    /// for it was** ([`Group::anchor`]) rather than centred, as wide as its
    /// content, with no close button and nothing dimmed behind it. A press
    /// off it asks it to go, as off any dialog.
    pub popover: bool,
    /// **Where a popover stands**: the point of the last press in its window
    /// when it came up, in the window's pixels. The host's, set as it comes
    /// up (`Host::settle_dialog`) and carried across a def; `None` until
    /// then, and a popover with none is placed as a dialog is.
    pub anchor: Option<(f32, f32)>,
    /// **A dialog that is not up**: its `open` prop false. It stays in the
    /// tree, numbered and corrected like any widget, and is not placed --
    /// nothing draws it, nothing hits it, a reader does not see it -- until
    /// its `open` is set. A dialog says nothing of it is up, as it always
    /// was: from the moment it is defined.
    pub closed: bool,
    /// **A panel of a dock**: its title is its panel's bar, which the dock
    /// draws, so the group draws no strip of its own.
    pub docked: bool,
    /// **The work of a dock**: it stands on the window's ground, as the
    /// work it holds did before its dock gathered it into one leaf, so the
    /// group draws no wash of its own.
    pub work: bool,
}

/// The color a `ground` names, `None` for anything that names none.
fn ground(v: &Value) -> Option<clausters_gui_draw::theme::Tint> {
    v.as_str().and_then(clausters_gui_draw::theme::Tint::parse)
}

impl Group {
    pub(crate) fn parse(props: &serde_json::Map<String, Value>) -> Group {
        Group {
            title: props
                .get("title")
                .and_then(Value::as_str)
                .map(str::to_string),
            frame: props.get("frame").and_then(truthy).unwrap_or(false),
            ground: props.get("ground").and_then(ground),
            collapsed: props.get("collapsed").and_then(truthy),
            modal: props.get("modal").and_then(truthy).unwrap_or(false),
            description: props
                .get("description")
                .and_then(Value::as_str)
                .map(str::to_string),
            alert: props.get("alert").and_then(truthy).unwrap_or(false),
            wide: props.get("wide").and_then(truthy).unwrap_or(false),
            large: props.get("large").and_then(truthy).unwrap_or(false),
            popover: props.get("popover").and_then(truthy).unwrap_or(false),
            anchor: None,
            closed: !props.get("open").and_then(truthy).unwrap_or(true),
            docked: false,
            work: false,
        }
    }

    /// Applies one `/gui_set` key. `true` if the key is a group prop.
    pub fn apply(&mut self, key: &str, v: &Value) -> bool {
        match key {
            "title" => {
                self.title = v.as_str().map(str::to_string);
                true
            }
            "frame" => truthy(v).map(|b| self.frame = b).is_some(),
            "ground" => {
                self.ground = ground(v);
                true
            }
            "collapsed" => {
                self.collapsed = truthy(v);
                true
            }
            "modal" => truthy(v).map(|b| self.modal = b).is_some(),
            "description" => {
                self.description = v.as_str().map(str::to_string);
                true
            }
            "alert" => truthy(v).map(|b| self.alert = b).is_some(),
            "wide" => truthy(v).map(|b| self.wide = b).is_some(),
            "large" => truthy(v).map(|b| self.large = b).is_some(),
            "popover" => truthy(v).map(|b| self.popover = b).is_some(),
            "open" => truthy(v).map(|b| self.closed = !b).is_some(),
            _ => false,
        }
    }

    /// The height of the title strip -- a panel's bar, one line of control
    /// of the bar's text ([`crate::host::graphics::bar`]) -- or zero for a
    /// group with no title. A dialog has none: its title is part of its
    /// header, inside its card ([`crate::host::chrome::Head`]).
    pub fn strip_h(&self, m: &clausters_gui_draw::metrics::Metrics) -> f32 {
        if self.title.is_some() && !self.modal && !self.docked {
            crate::host::widget::size::control_box(crate::host::graphics::bar::text_size(m), m)
        } else {
            0.0
        }
    }

    /// Whether the group is folded to its title strip.
    pub fn folded(&self) -> bool {
        self.title.is_some() && self.collapsed == Some(true) && !self.docked
    }

    pub fn info(&self) -> Vec<(String, serde_json::Value)> {
        self.collapsed
            .map(|c| vec![("collapsed".into(), serde_json::Value::from(c))])
            .unwrap_or_default()
    }
}

impl Flow {
    /// The inset a container takes when it names no `margin`: a dialog's
    /// card its own, any other the window's.
    pub fn default_margin(&self, m: &clausters_gui_draw::metrics::Metrics) -> f32 {
        if self.card { m.dialog_inset } else { m.margin }
    }

    /// The gap a container takes when it names no `gap`: a dialog's card its
    /// own, any other the window's.
    pub fn default_gap(&self, m: &clausters_gui_draw::metrics::Metrics) -> f32 {
        if self.card {
            m.dialog_gap
        } else if self.divide {
            0.0
        } else {
            m.gap
        }
    }

    /// The least a child of this flow stands along it: a divided list's row
    /// height down a column, nothing anywhere else.
    pub fn least_row(
        &self,
        layout: super::Layout,
        m: &clausters_gui_draw::metrics::Metrics,
    ) -> f32 {
        if self.divide && layout == super::Layout::Col {
            m.list_row_h
        } else {
            0.0
        }
    }

    pub(crate) fn parse(props: &serde_json::Map<String, Value>) -> Flow {
        Flow {
            margin: Length::of(props, "margin"),
            gap: Length::of(props, "gap"),
            cols: props
                .get("cols")
                .and_then(Value::as_u64)
                .map(|n| (n as u32).max(1)),
            split: props.get("split").and_then(truthy).unwrap_or(false),
            pack: props.get("pack").and_then(truthy).unwrap_or(false),
            card: props.get("modal").and_then(truthy).unwrap_or(false),
            divide: props.get("divide").and_then(truthy).unwrap_or(false),
        }
    }

    /// Applies one `/gui_set` key. `true` if the key is a flow prop.
    pub fn apply(&mut self, key: &str, v: &Value) -> bool {
        match key {
            "margin" => {
                self.margin = Length::parse(v);
                true
            }
            "gap" => {
                self.gap = Length::parse(v);
                true
            }
            "cols" => {
                self.cols = v.as_u64().map(|n| (n as u32).max(1));
                true
            }
            "split" => truthy(v).map(|b| self.split = b).is_some(),
            "pack" => truthy(v).map(|b| self.pack = b).is_some(),
            "divide" => truthy(v).map(|b| self.divide = b).is_some(),
            _ => false,
        }
    }
}

/// Which axes a `scroll` workspace pans along. The default is the full 2D
/// workspace (`Both`); the constrained scroll views degrade from it by
/// configuration -- `axis: "y"` is a plain vertical scroll view, `axis: "x"` a
/// horizontal strip. One widget, one gesture path; the axis only gates the
/// *panning* gestures, never the layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    Both,
    X,
    Y,
}

impl Axis {
    /// The overscroll this axis configuration allows past the content edges
    /// (a fraction of the visible size, for [`super::super::scroll::clamp_pan`]). The
    /// free plane is unbounded and gets slack; a constrained scroll view is a
    /// bounded document and gets none.
    pub fn slack(self) -> f64 {
        match self {
            Axis::Both => super::super::scroll::SLACK,
            Axis::X | Axis::Y => 0.0,
        }
    }

    pub(crate) fn parse(props: &serde_json::Map<String, Value>) -> Axis {
        props
            .get("axis")
            .and_then(Value::as_str)
            .and_then(Axis::from_str)
            .unwrap_or(Axis::Both)
    }

    pub(crate) fn from_str(s: &str) -> Option<Axis> {
        match s {
            "both" | "xy" => Some(Axis::Both),
            "x" => Some(Axis::X),
            "y" => Some(Axis::Y),
            _ => None,
        }
    }
}

/// One thing a **container** does with a pointer press on it, independent of
/// what is drawn inside it.
///
/// These are the gestures that belong to the coordinate system rather than to
/// the element: panning is panning whether the axis carries a waveform, a lane
/// of clips or a piano-roll, and a container that owns an axis owns them all.
/// [`GestureStep::Element`] is where the element under the cursor gets its
/// turn -- a note dragged, a clip grabbed, a knob turned -- which is why a plan
/// is an *order* rather than a single action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GestureStep {
    /// Hand the press to whatever is under the cursor: the widget the hit
    /// found, or -- inside a container that draws its contents rather than
    /// laying them out -- the clip, note or box it placed there. It may decline
    /// (empty space), and then the plan goes on.
    Element,
    /// Pan the container's axis: time on a timeline, the plane on a workspace.
    Pan,
    /// Sweep a **time range**: the shared selection of the navigation group,
    /// the span every linked view draws and the transport loops inside.
    ///
    /// It is *not* the same gesture as [`Marquee`](GestureStep::Marquee), and
    /// the difference is what the sweep is a selection **of**. This one selects
    /// a stretch of the axis -- what a drag over a waveform has always meant --
    /// and it is a state that outlives the gesture, because the span itself is
    /// the thing selected. The other selects the objects a rectangle covered
    /// and leaves nothing drawn behind it.
    ///
    /// A view that holds contents of its own is still asked what fell inside
    /// (a roll's notes, in the band of semitones it reports), because there the
    /// span and the notes under it are one hand's one meaning.
    Select,
    /// Sweep a **time range and nothing else**, over a view whose plain drag is
    /// already spoken for -- a roll's notes, a multitrack's boxes: the span of
    /// [`Select`](GestureStep::Select), with nothing drawn in it asked what
    /// fell inside, since the objects there are the other selection. A press
    /// that never moves is a **click on what is under it**, handed to the
    /// element as the same press would have been, and a place where the
    /// element declines is an ordinary click. A ruler gives it Shift, so a
    /// roll's and a multitrack's range is swept on their ruler alone.
    Range,
    /// Sweep a **marquee**: the objects a rectangle covered -- a lane's clips, a
    /// patcher's boxes -- and nothing else. The rectangle is the gesture's own
    /// picture and is gone when the hand lets go; what stays is what is
    /// selected, drawn as selected.
    ///
    /// The other half of the pair above, and the one a **multitrack** carries:
    /// what a hand sweeps over a stack of lanes is the clips it covered, the
    /// way a hand sweeping a patcher's canvas covers boxes. A time range over
    /// the same lanes is a real and separate selection, and it is `select`.
    Marquee,
    /// Sweep a selection **restricted on the container's second axis** -- a
    /// rectangle rather than a stripe, over a view that measures a value.
    ///
    /// A step of its own rather than a widening of [`GestureStep::Select`],
    /// because a plain drag over a waveform means *this stretch of time* in
    /// every editor there has ever been, and a marquee that also cut a band of
    /// amplitudes out of it would be answering a question nobody asked. What is
    /// a band of values good for is a script's business -- gate this range,
    /// copy only these peaks -- so the script asks for it, which is the track's
    /// own rule: a mode is a plan, not a state the host decides.
    ///
    /// It **declines** where the view under it measures no value, so
    /// `"select_box select"` is the honest plan for a mixed stack: a rectangle
    /// where the picture has two axes, the plain span where it has one.
    SelectBox,
    /// Draw a selection **free-hand** over the container's two axes: the cells
    /// inside the closed line, which the selection keeps as a mask in the
    /// rectangle that bounds them. It declines where [`GestureStep::SelectBox`]
    /// does.
    Lasso,
    /// **Paint** over a time-frequency picture: the cells a brush as wide as
    /// the view's `brush` passed over leave as one intent on release
    /// (`"paint"`), and what is done to them is the owner's. It declines over
    /// any other picture.
    Brush,
    /// Grab the **sample** under the pointer and drag it vertically -- the
    /// smallest destructive edit there is, and the one that proves the whole
    /// route (gesture to intent to owner to redraw).
    ///
    /// It **declines where a sample is not a thing on screen**: below the zoom
    /// at which the trace marks each sample with a disc there is nothing to
    /// grab, and a plan naming it falls through to whatever it names next.
    /// That is the same rule as the drawing's, read from the same place, so
    /// what can be grabbed is exactly what is drawn.
    Sample,
    /// **Draw** over the samples: a press-drag writes the value under the
    /// pointer for every sample it passes, and one intent leaves on release.
    ///
    /// Stricter than [`GestureStep::Sample`]: it is refused where a pixel is
    /// more than one sample, because a stroke there would write values the
    /// reader cannot see. The refusal is **visible** (`"refused" "draw" ...`)
    /// rather than a silent decline -- a pencil that sometimes does nothing
    /// teaches that it sometimes does not work.
    Draw,
    /// Put the transport's cursor under the pointer (a timeline locate).
    Locate,
    /// **Add a marker under the pointer, or remove the one already there**:
    /// the ruler's edit, reported at once. A new marker has no text, and the
    /// ruler numbers its markers itself, which is what makes the gesture
    /// usable with no text entry in front of it. A double click on a marker
    /// opens its card, where its text, its time and its colour are edited
    /// (`host::ruler_card`).
    ///
    /// It **declines where there is no ruler to put one on**, so a plan naming
    /// it over a plain body falls through to whatever it names next.
    Marker,
}

impl GestureStep {
    pub(crate) fn from_str(s: &str) -> Option<GestureStep> {
        Some(match s {
            "element" => GestureStep::Element,
            "pan" => GestureStep::Pan,
            "select" => GestureStep::Select,
            "range" => GestureStep::Range,
            "marquee" => GestureStep::Marquee,
            "select_box" => GestureStep::SelectBox,
            "lasso" => GestureStep::Lasso,
            "brush" => GestureStep::Brush,
            "sample" => GestureStep::Sample,
            "draw" => GestureStep::Draw,
            "marker" => GestureStep::Marker,
            "locate" => GestureStep::Locate,
            _ => return None,
        })
    }
}

/// What one modifier does on a container: an ordered plan of up to three
/// steps, each of which may decline, the first that consumes the press winning.
///
/// The order is the whole point. `[Element, Locate]` is a multitrack lane --
/// grab the clip under the cursor, and if there is none, locate the transport;
/// `[Select]` is a waveform, which has nothing under the cursor to grab. A plan
/// that consumes nothing falls **outward** to the enclosing container's plan,
/// which is how Shift+drag on a patcher's empty canvas still pans the workspace
/// around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GesturePlan([Option<GestureStep>; 3]);

impl GesturePlan {
    /// The plan's steps, in order.
    pub fn steps(&self) -> impl Iterator<Item = GestureStep> + '_ {
        self.0.iter().flatten().copied()
    }

    /// A plan from its steps (a longer list is truncated).
    pub(crate) fn of(steps: &[GestureStep]) -> GesturePlan {
        let mut plan = GesturePlan::default();
        for (slot, step) in plan.0.iter_mut().zip(steps) {
            *slot = Some(*step);
        }
        plan
    }

    /// Parses a plan's wire form: the step names in order, separated by
    /// whitespace or commas (`"element locate"`). `"none"` (or an empty
    /// string) is the plan that does nothing, so a container's default can be
    /// switched off. An unknown name makes the whole value invalid.
    pub(crate) fn parse(s: &str) -> Option<GesturePlan> {
        let mut plan = GesturePlan::default();
        let mut slots = plan.0.iter_mut();
        for name in s.split([' ', ',', '\t']).filter(|t| !t.is_empty()) {
            if name == "none" {
                continue;
            }
            *slots.next()? = Some(GestureStep::from_str(name)?);
        }
        Some(plan)
    }
}

/// A container's **gesture table**: which plan each modifier runs.
///
/// Every container has one, defaulted from what it is ([`GestureMap::of_kind`])
/// and overridable from the wire (the `gestures` prop), so a timeline can be
/// made to pan on a plain drag without touching any element's code. The
/// modifiers
/// are read in order -- `ctrl`, `alt`, `shift`, then plain -- so a press with
/// several modifiers held resolves to exactly one plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GestureMap {
    pub plain: GesturePlan,
    pub shift: GesturePlan,
    pub ctrl: GesturePlan,
    pub alt: GesturePlan,
}

impl GestureMap {
    /// The plan for a modifier (`ctrl` and `alt` win over `shift`, which wins over
    /// the plain drag).
    pub fn plan(&self, shift: bool, ctrl: bool, alt: bool) -> GesturePlan {
        if ctrl {
            self.ctrl
        } else if alt {
            self.alt
        } else if shift {
            self.shift
        } else {
            self.plain
        }
    }

    /// A table from its four plans, one per modifier -- how an element declares
    /// the drag it wants when the wire says nothing
    /// ([`Element::gesture_map`](super::Element::gesture_map)).
    pub fn of_plans(
        plain: &[GestureStep],
        shift: &[GestureStep],
        ctrl: &[GestureStep],
        alt: &[GestureStep],
    ) -> GestureMap {
        GestureMap {
            plain: GesturePlan::of(plain),
            shift: GesturePlan::of(shift),
            ctrl: GesturePlan::of(ctrl),
            alt: GesturePlan::of(alt),
        }
    }

    /// The table a container of this kind carries unless the wire replaces it.
    ///
    /// The timeline views differ only in what a plain drag is for: a waveform
    /// has nothing placed on its axis, so it selects; a multitrack and a roll
    /// hand the press to the box or note first; a free-standing ruler is a
    /// scrub strip. Shift pans on all of them -- that is the convention the
    /// whole track shares -- and a workspace pans with whatever is left over.
    /// The heavy views answer for themselves through
    /// `Element::gesture_map`;
    /// the arms below are what is left, which is the containers.
    pub fn of_kind(kind: &WidgetKind) -> GestureMap {
        use GestureStep::*;
        // An element answers for itself; the arms below are the containers'.
        if let Some(map) = kind.element_gesture_map() {
            return map;
        }
        let (plain, shift, ctrl, alt): (&[_], &[_], &[_], &[_]) = match kind {
            // **A ruler is nothing but the axis, which is why the time range
            // is its gesture.** Two selections live at once over a stack of
            // lanes or a roll -- the **data** one (the clips, the boxes, the
            // notes a rectangle covered: what gets edited) and the **time
            // range** (a span the group keeps, drawn as a band, looped by the
            // transport: what gets played) -- and they are told apart by where
            // the gesture began, not by a mode: the body sweeps the first, the
            // ruler the second.
            //
            // So the plain drag **scrolls** the axis, as it does over any view,
            // Shift sweeps the range and nothing else -- the one place a range
            // is swept on a stack or a roll, and over the whole of it, the
            // lanes to come included -- and
            // `locate` is the **click**, the precedent a lane already set, a
            // sweep that never left the slop being where the hand pointed and
            // nothing else.
            //
            // On a signal the range is not a second thing: the frames and the
            // span are one selection there (the datum is the frame), so the
            // ruler is another hand onto the selection the view already has.
            WidgetKind::TimeRuler { .. } => (&[Pan], &[Range], &[Marker], &[Pan]),
            WidgetKind::Pane { .. } => (
                &[Element, Select],
                &[Pan],
                &[Element, Select],
                &[Element, Select],
            ),
            // A workspace claims nothing: whatever no element and no inner
            // container took pans the plane.
            WidgetKind::Scroll { .. } => (
                &[Element, Pan],
                &[Element, Pan],
                &[Element, Pan],
                &[Element, Pan],
            ),
            _ => (&[Element], &[Element], &[Element], &[Element]),
        };
        GestureMap::of_plans(plain, shift, ctrl, alt)
    }

    /// Overlays the `gestures` prop on this table: an object keyed by modifier
    /// (`drag`/`shift`/`ctrl`/`alt`), each value a plan (`"element locate"`).
    /// A bare string sets the plain drag alone. Returns whether the value was
    /// usable at all; an unreadable modifier is warned about and skipped, so one
    /// typo does not drop the rest of the table.
    pub(crate) fn overlay(&mut self, v: &Value) -> bool {
        // A string is either a bare plan for the plain drag or the **scalar
        // carrier** of the table (the `theme`/`points` convention, which is how
        // a `/gui_set` sends an object).
        let carried;
        let table = match v {
            Value::Object(table) => table,
            Value::String(s) => match serde_json::from_str::<Value>(s) {
                Ok(Value::Object(t)) => {
                    carried = t;
                    &carried
                }
                _ => {
                    return match GesturePlan::parse(s) {
                        Some(plan) => {
                            self.plain = plan;
                            true
                        }
                        None => false,
                    };
                }
            },
            _ => return false,
        };
        for (modifier, value) in table {
            let Some(plan) = value.as_str().and_then(GesturePlan::parse) else {
                diag::warn!("gestures: unreadable plan for {modifier:?}");
                continue;
            };
            match modifier.as_str() {
                "drag" | "plain" => self.plain = plan,
                "shift" => self.shift = plan,
                "ctrl" => self.ctrl = plan,
                "alt" => self.alt = plan,
                other => diag::warn!("gestures: unknown modifier {other:?}"),
            }
        }
        true
    }
}

/// A `scroll` container's 2D window onto its virtual content area: the pan
/// offsets and the scale (all view state, settable via `/gui_set` and emitted
/// as the `"view"` payload when a gesture moves them), plus the configuration
/// that constrains the workspace -- the pannable [`Axis`], whether wheel zoom
/// is enabled (`zoom: 0` disables it), and an explicit content size (absent,
/// the content area sizes from the children's free-placement extents, or the
/// widget's own area).
/// What a plane's `zoom` says: whether the wheel zooms at all, and whether it
/// waits for Ctrl to (`"ctrl"`).
fn zoom_of(v: &Value) -> Option<(bool, bool)> {
    match v.as_str() {
        Some("ctrl") => Some((true, true)),
        _ => truthy(v).map(|on| (on, false)),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollView {
    pub axis: Axis,
    /// Whether the wheel zooms (`zoom: 0` degrades the workspace to a plain
    /// scroll view; the wheel then pans along the axis).
    pub zoom_enabled: bool,
    /// Whether the zoom waits for **Ctrl** (`zoom: "ctrl"`): the wheel then
    /// pans along the axis and Ctrl with the wheel zooms -- what a page wants,
    /// where turning the wheel is turning the pages.
    pub zoom_ctrl: bool,
    pub content_w: Option<f32>,
    pub content_h: Option<f32>,
    /// The content coordinate at the widget's left edge.
    pub view_x: f64,
    /// The content coordinate at the widget's top edge.
    pub view_y: f64,
    /// Physical pixels per content unit (uniform on both axes), > 0 --
    /// `None` until something names one, which is not the same as `1.0`; see
    /// [`zoom`](Self::zoom). A `/gui_set view_zoom` of `0` (or of any
    /// non-number) puts it back to `None`.
    pub view_zoom: Option<f64>,
    /// The `bars` prop: scroll bars along the axes the plane pans, shown where
    /// the content is larger than the view ([`crate::host::chrome`]).
    pub bars: bool,
    /// The `center` prop: a content shorter than the view on an axis stands
    /// in its middle there, rather than at its start
    /// ([`crate::host::scroll::settle_pan`]), which is what a page or a system of
    /// music smaller than its window wants.
    pub center: bool,
    /// The `hug` prop, of a plane that pans along one axis and flows its
    /// children: it wants to be as long as they are and gives all of it
    /// back, so it scrolls only where its container has no room for them.
    pub hug: bool,
    /// Whether what it holds is one row, side by side: a strip, whose height
    /// is its children's ([`moves`](Self::moves)).
    pub row: bool,
}

impl ScrollView {
    /// **Which ways it scrolls**, across and down: along its `axis`, and a
    /// strip that scrolls across goes down too, since one held shorter than
    /// its row (a band over a short work) has no other way to its foot. What
    /// there is to scroll is the contents' to say
    /// ([`crate::host::layout::scroll_content`]): a strip as tall as its row
    /// has nothing below.
    pub fn moves(&self) -> (bool, bool) {
        (self.axis != Axis::Y, self.axis != Axis::X || self.row)
    }

    /// The navigation a gesture wrote -- where the plane is and how far in it is
    /// zoomed, under the keys that set them.
    ///
    /// `view_zoom` is reported only when something named one: `None` is "the
    /// density of the screen it is drawn on", which is not a number the plane
    /// holds and not one a script has to send back.
    pub fn info(&self) -> Vec<(String, serde_json::Value)> {
        let mut out = vec![
            ("view_x".into(), serde_json::Value::from(self.view_x)),
            ("view_y".into(), serde_json::Value::from(self.view_y)),
        ];
        if let Some(zoom) = self.view_zoom {
            out.push(("view_zoom".into(), serde_json::Value::from(zoom)));
        }
        out
    }

    /// This plane's scale in physical pixels per content unit, resolved against
    /// the window's metrics.
    ///
    /// The default is the window's **UI scale**, not `1.0`, because a plane's
    /// content unit is a *display* unit: a patcher's box is 96 units wide
    /// because that is how wide a box should look, so one content unit is one
    /// **logical** pixel and the plane starts at the density it is drawn on.
    /// (The alternative -- fitting the zoom to the content -- was rejected: it
    /// would make a box's apparent size follow *how many boxes there are*, and
    /// re-zoom the plane on every edit. Zoom-to-fit is a command, not a
    /// default.)
    ///
    /// Naming one -- in the wire, or by turning the wheel -- makes it literal
    /// from then on: this number is physical pixels, the unit the pan and the
    /// hit math are written in.
    pub fn zoom(&self, m: &clausters_gui_draw::metrics::Metrics) -> f64 {
        super::super::scroll::clamp_zoom(self.view_zoom.unwrap_or(m.ui_scale as f64))
    }

    /// **Where the plane stands**, from the pan `(x, y)` asked of it: held
    /// inside its content ([`crate::host::scroll::settle_pan`]), and centred
    /// on an axis where it centres and the content is shorter than `area`.
    /// The one answer the layout, the scroll bars and every gesture's write
    /// read, so what is drawn and what a drag starts from never disagree.
    pub fn settled(
        &self,
        (x, y): (f64, f64),
        area: clausters_gui_draw::rect::Rect,
        zoom: f64,
        content: (f32, f32),
    ) -> (f64, f64) {
        let slack = self.axis.slack();
        let settle =
            |at, px, len| super::super::scroll::settle_pan(at, px, zoom, len, slack, self.center);
        (settle(x, area.w, content.0), settle(y, area.h, content.1))
    }

    pub(crate) fn parse(props: &serde_json::Map<String, Value>) -> ScrollView {
        let f = |k: &str| props.get(k).and_then(Value::as_f64).map(|v| v as f32);
        ScrollView {
            axis: Axis::parse(props),
            zoom_enabled: props.get("zoom").and_then(zoom_of).is_none_or(|z| z.0),
            zoom_ctrl: props.get("zoom").and_then(zoom_of).is_some_and(|z| z.1),
            content_w: f("content_w"),
            content_h: f("content_h"),
            view_x: number_f64(props, "view_x", 0.0),
            view_y: number_f64(props, "view_y", 0.0),
            // Same rule as the setter: a positive number names the scale,
            // anything else leaves the plane at its default.
            view_zoom: props
                .get("view_zoom")
                .and_then(Value::as_f64)
                .filter(|n| n.is_finite() && *n > 0.0)
                .map(super::super::scroll::clamp_zoom),
            bars: props.get("bars").and_then(truthy).unwrap_or(false),
            center: props.get("center").and_then(truthy).unwrap_or(false),
            hug: props.get("hug").and_then(truthy).unwrap_or(false),
            row: false,
        }
    }

    /// The view of a plane that arranges its children as `layout`.
    pub(crate) fn over(self, layout: Layout) -> ScrollView {
        ScrollView {
            row: layout == Layout::Row,
            ..self
        }
    }

    /// Applies one `/gui_set` key. `true` if the key is a scroll-view prop.
    pub(crate) fn apply(&mut self, key: &str, v: &Value) -> bool {
        match key {
            "axis" => v
                .as_str()
                .and_then(Axis::from_str)
                .map(|a| self.axis = a)
                .is_some(),
            "zoom" => zoom_of(v)
                .map(|(on, ctrl)| (self.zoom_enabled, self.zoom_ctrl) = (on, ctrl))
                .is_some(),
            "bars" => truthy(v).map(|b| self.bars = b).is_some(),
            "center" => truthy(v).map(|b| self.center = b).is_some(),
            "hug" => truthy(v).map(|b| self.hug = b).is_some(),
            "content_w" => {
                self.content_w = v.as_f64().map(|n| n as f32);
                true
            }
            "content_h" => {
                self.content_h = v.as_f64().map(|n| n as f32);
                true
            }
            "view_x" => set_f64(&mut self.view_x, v),
            "view_y" => set_f64(&mut self.view_y, v),
            // A positive number names the scale; **anything else clears it** --
            // `0`, an empty string, a null -- and the plane goes back to its
            // default (the window's density). The wire has no other way to ask
            // for a default it cannot name, the same shape `theme` uses for
            // dropping an overlay.
            "view_zoom" => {
                self.view_zoom = v
                    .as_f64()
                    .filter(|n| n.is_finite() && *n > 0.0)
                    .map(super::super::scroll::clamp_zoom);
                true
            }
            _ => false,
        }
    }
}

/// The generic layout props **any** widget may carry, applied by the layout
/// engine: a fixed size (`w`/`h`), a `weight` for the shared remainder
/// (absent = 1), bounds on the size it is given (`min_w`/`min_h`,
/// `max_w`/`max_h`), where it stands in a cell its maximum keeps it smaller
/// than (`anchor`), and a `free`-layout position (`x`/`y`, with `w`/`h` as
/// the size). Every length is logical pixels or a size role ([`Length`]). All
/// optional; a widget with none of
/// them takes an even share, or the full free overlay.
///
/// **A widget's floor wins over all of them**: a declared `w`, `h` or `max_*`
/// under it resolves to it ([`Widget::min_size`](super::Widget::min_size)), so
/// no prop can draw a widget smaller than it still reads at.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Place {
    pub w: Option<Length>,
    pub h: Option<Length>,
    pub weight: Option<f32>,
    pub x: Option<Length>,
    pub y: Option<Length>,
    /// A floor larger than the widget's own, on either axis.
    pub min_w: Option<Length>,
    pub min_h: Option<Length>,
    /// The most the widget takes of what it is given, on either axis: a
    /// button that would fill its cell stays this wide and stands where its
    /// `anchor` puts it.
    pub max_w: Option<Length>,
    pub max_h: Option<Length>,
    /// Where the widget stands in a cell larger than it is.
    pub anchor: Anchor,
    /// Whether a hand moved a divider beside this widget, rewriting its
    /// `weight` or its fixed size -- what makes a query answer them, since they
    /// are then no longer what the def said.
    pub split_moved: bool,
    /// The `shown` prop: off, the widget **takes no room at all** -- its
    /// container's flow leaves it out, with the gap beside it, and it is
    /// neither drawn nor hit -- and back on it is where it was. On by
    /// default: a status line with nothing to say yet is not a blank row.
    pub shown: bool,
}

impl Place {
    pub(crate) fn parse(props: &serde_json::Map<String, Value>) -> Place {
        Place {
            w: Length::of(props, "w"),
            h: Length::of(props, "h"),
            weight: props
                .get("weight")
                .and_then(Value::as_f64)
                .map(|v| v as f32),
            x: Length::of(props, "x"),
            y: Length::of(props, "y"),
            min_w: Length::of(props, "min_w"),
            min_h: Length::of(props, "min_h"),
            max_w: Length::of(props, "max_w"),
            max_h: Length::of(props, "max_h"),
            anchor: Anchor::parse(props.get("anchor").and_then(Value::as_str)),
            split_moved: false,
            shown: props
                .get("shown")
                .and_then(super::parse::truthy)
                .unwrap_or(true),
        }
    }

    /// Applies one `/gui_set` key. `true` if the key is a place prop.
    pub fn apply(&mut self, key: &str, v: &Value) -> bool {
        let slot = match key {
            "w" => &mut self.w,
            "h" => &mut self.h,
            "weight" => {
                self.weight = v.as_f64().map(|n| n as f32);
                return true;
            }
            "x" => &mut self.x,
            "y" => &mut self.y,
            "min_w" => &mut self.min_w,
            "min_h" => &mut self.min_h,
            "max_w" => &mut self.max_w,
            "max_h" => &mut self.max_h,
            "anchor" => {
                self.anchor = Anchor::parse(v.as_str());
                return true;
            }
            "shown" => {
                self.shown = super::parse::truthy(v).unwrap_or(true);
                return true;
            }
            _ => return false,
        };
        *slot = Length::parse(v); // no length (e.g. "auto") releases the prop
        true
    }
}
/// **Where a widget stands in a cell larger than it is** -- the `anchor`
/// prop. A widget fills its cell unless a maximum (`max_w`/`max_h`) keeps it
/// smaller; then this says where in the cell it goes, on each axis.
///
/// The words are the cell's sides and corners: `center` (the default),
/// `top`, `bottom`, `left`, `right`, `top_left`, `top_right`, `bottom_left`,
/// `bottom_right`. An unknown word reads as the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Anchor {
    /// Across: `0` the left side, `1` the centre, `2` the right side.
    pub x: u8,
    /// Down: `0` the top, `1` the centre, `2` the bottom.
    pub y: u8,
}

impl Default for Anchor {
    fn default() -> Self {
        Anchor::CENTER
    }
}

impl Anchor {
    /// The centre, on both axes.
    pub const CENTER: Anchor = Anchor { x: 1, y: 1 };

    /// Parses the wire's `anchor` prop.
    pub fn parse(word: Option<&str>) -> Anchor {
        let (x, y) = match word.unwrap_or("center") {
            "top" => (1, 0),
            "bottom" => (1, 2),
            "left" => (0, 1),
            "right" => (2, 1),
            "top_left" => (0, 0),
            "top_right" => (2, 0),
            "bottom_left" => (0, 2),
            "bottom_right" => (2, 2),
            _ => (1, 1),
        };
        Anchor { x, y }
    }

    /// Where an extent of `size` starts in a span of `room` from `at`, along
    /// one axis whose side is `side` (`0`, `1` or `2`).
    pub fn offset(side: u8, at: f32, room: f32, size: f32) -> f32 {
        let slack = (room - size).max(0.0);
        at + match side {
            0 => 0.0,
            2 => slack,
            _ => (slack * 0.5).round(),
        }
    }
}

/// The rate a data view reads its bus at. A bus is a bus -- the rate says how
/// its values are obtained, not what kind of thing it is: audio-rate buses are
/// recorded into the segment by the server on demand, control-rate buses live
/// in the segment permanently.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Rate {
    /// The default for every live data view: the meters, the oscilloscope, the
    /// goniometer and the spectroscope all watch audio unless told otherwise.
    #[default]
    Audio,
    Control,
}

impl Rate {
    /// Parses the wire's `rate` prop. Absent or unrecognized reads as the
    /// default, audio rate -- so a typo shows the common case rather than
    /// nothing.
    pub fn parse(value: Option<&str>) -> Self {
        match value {
            Some("control") | Some("kr") => Rate::Control,
            _ => Rate::Audio,
        }
    }

    pub fn is_audio(self) -> bool {
        self == Rate::Audio
    }
}

/// What a control's value is written with after it, as its `suffix` prop says.
pub(crate) fn suffix(v: Option<&Value>) -> String {
    v.and_then(Value::as_str).unwrap_or_default().to_string()
}

impl Range {
    pub(crate) fn parse(props: &serde_json::Map<String, Value>) -> Range {
        let min = number(props, "min", 0.0);
        let max = number(props, "max", 1.0);
        let value = number(props, "value", min).clamp(min.min(max), min.max(max));
        Range {
            value,
            min,
            max,
            curve: number(props, "curve", 0.0),
            warp: props
                .get("warp")
                .and_then(Value::as_str)
                .map_or(Warp::Curve, Warp::from_name),
            step: number(props, "step", 0.0),
            default: props
                .get("default")
                .and_then(Value::as_f64)
                .map(|v| v as f32),
            reads: None,
            suffix: suffix(props.get("suffix")),
            label: label(props),
            text_size: text_size(props),
        }
    }

    /// The value as a 0..1 fraction of the range (for rendering): where the
    /// handle sits along the bend the drag reads.
    ///
    /// The **exact inverse** of [`set_fraction`](Self::set_fraction), curve and
    /// all, so the handle is drawn where a drag would have to leave it -- which
    /// a reversed range (`min > max`, a legitimate control) did not use to get:
    /// this read the value off a normalized axis while the write read it off
    /// the declared ends, and the handle came out mirrored.
    pub fn fraction(&self) -> f32 {
        self.warp.unit(self.value, self.min, self.max, self.curve)
    }

    /// **The law it travels by**: its `warp` where its range has that one
    /// (ratios over a positive range, a fader's from zero up), else its
    /// `curve`.
    pub fn law(&self) -> Warp {
        self.warp.over(self.min, self.max)
    }

    /// Sets the value from a 0..1 fraction of the range (for interaction):
    /// along the curve, then onto the step's grid.
    pub fn set_fraction(&mut self, t: f32) {
        let v = self.warp.value(t, self.min, self.max, self.curve);
        self.value = self.snap(v);
    }

    /// **The number `text` types into it**: the value itself, or, on a fader,
    /// the level in decibels it is read as (`-inf` for silence). Its suffix may
    /// follow it. `None` for what is no number.
    pub fn typed(&self, text: &str) -> Option<f32> {
        let text = text.trim();
        let figure = text.strip_suffix(self.suffix.as_str()).unwrap_or(text);
        let v = figure.trim().parse::<f32>().ok().filter(|v| !v.is_nan())?;
        match self.law() {
            Warp::Fader if v == f32::NEG_INFINITY => Some(0.0),
            Warp::Fader => Some(amplitude_of_db(v)),
            _ => v.is_finite().then_some(v),
        }
    }

    /// Sets the value from a number given whole (a paste): inside the range,
    /// then onto the step's grid.
    pub fn set_value(&mut self, v: f32) {
        let (lo, hi) = (self.min.min(self.max), self.min.max(self.max));
        self.value = self.snap(v.clamp(lo, hi));
    }

    /// `v` on the step's grid, counted from `min` and never past `max` -- the
    /// clamp is a step count rather than a clamp on the value, so a grid that
    /// does not divide the range (`0..10` by `3`) ends on `9` instead of an
    /// off-grid `10`. Unstepped, `v` unchanged.
    fn snap(&self, v: f32) -> f32 {
        let step = self.step.abs().copysign(self.max - self.min);
        if step == 0.0 || !step.is_finite() {
            return v;
        }
        let last = ((self.max - self.min) / step).floor().max(0.0);
        let n = ((v - self.min) / step).round().clamp(0.0, last);
        self.min + n * step
    }
}

impl SourceWindow {
    /// The window a placement's props declare, or `None` when they declare
    /// none -- which is what "the container's window, or the identity" means and
    /// the difference between a body that reads its own segment and one that is
    /// drawn through the clip's.
    pub(crate) fn declared(props: &serde_json::Map<String, Value>) -> Option<Self> {
        ["start", "loop", "fit", "rate"]
            .iter()
            .any(|k| props.contains_key(*k))
            .then(|| Self::parse(props))
    }

    /// The window a placement's props declare.
    pub(crate) fn parse(props: &serde_json::Map<String, Value>) -> Self {
        Self {
            start: number_f64(props, "start", 0.0),
            looping: props.get("loop").and_then(truthy).unwrap_or(false),
            fit: props.get("fit").and_then(truthy).unwrap_or(false),
            rate: number_f64(props, "rate", 1.0),
        }
    }

    /// The source frame a placement-local time `t` reads, over `total` frames
    /// of samples and a placement spanning `dur`.
    ///
    /// `None` where the window is off the samples -- which only a window that
    /// neither loops nor fits can be, and which is the honest answer there:
    /// nothing was recorded at that time, so nothing is drawn and nothing is
    /// read.
    pub fn source_at(&self, t: f64, dur: f64, total: f64) -> Option<f64> {
        if total <= 0.0 {
            return None;
        }
        if self.fit {
            return (dur > 0.0).then(|| (t / dur * total).clamp(0.0, total));
        }
        let s = self.start + t * self.signed_rate();
        if self.looping {
            return Some(s.rem_euclid(total));
        }
        (s >= 0.0 && s <= total).then_some(s)
    }

    /// The placement-local time a source frame is drawn at -- the inverse of
    /// [`source_at`](Self::source_at) **within one pass over the samples**,
    /// which is what a looping window is drawn as (see [`runs`](Self::runs)).
    pub fn time_at(&self, source: f64, dur: f64, total: f64) -> f64 {
        match self.fit {
            true if total > 0.0 => source / total * dur,
            true => 0.0,
            false => (source - self.start) / self.signed_rate(),
        }
    }

    /// [`rate`](Self::rate), never zero or negative: how many frames one unit
    /// of the placement's time covers, whichever way they are read. A bad
    /// number is one frame per unit, which is what a window that states
    /// nothing means.
    pub fn frames_per_unit(&self) -> f64 {
        self.signed_rate().abs()
    }

    /// [`rate`](Self::rate) **with its sign**: negative for a window read
    /// backwards, from its `start` toward the samples' first frame (a region
    /// reversed). Never zero: a bad number is one frame per unit.
    pub fn signed_rate(&self) -> f64 {
        if self.rate.is_finite() && self.rate != 0.0 {
            self.rate
        } else {
            1.0
        }
    }

    /// Whether the window reads its samples backwards.
    pub fn backwards(&self) -> bool {
        self.signed_rate() < 0.0
    }

    /// The **runs** a placement's `[from, to]` local span breaks into, each one
    /// a stretch of time over which the window stays inside the samples: the
    /// local time it begins at, the local time it ends at, and the source frame
    /// its beginning reads.
    ///
    /// A window that fits, or one that stays inside the samples, is one run.
    /// A **looping** one is a run per iteration, which is what lets the same
    /// affine drawing be used for all of them; a window running off samples it
    /// does not loop contributes only the part that is on it, so the picture
    /// stops where the samples end instead of clamping into a flat line
    /// nothing recorded.
    pub fn runs(&self, from: f64, to: f64, dur: f64, total: f64) -> Vec<(f64, f64, f64)> {
        if total <= 0.0 || to <= from {
            return Vec::new();
        }
        if self.fit {
            return vec![(from, to, self.source_at(from, dur, total).unwrap_or(0.0))];
        }
        let rate = self.signed_rate();
        if !self.looping {
            // The part of the window that is on the samples, and nothing else:
            // between the times it reads frame zero and the last, whichever
            // way it reads.
            let (a, b) = (-self.start / rate, (total - self.start) / rate);
            let lo = from.max(a.min(b));
            let hi = to.min(a.max(b));
            return if hi > lo {
                vec![(lo, hi, self.start + lo * rate)]
            } else {
                Vec::new()
            };
        }
        let mut runs = Vec::new();
        let mut t = from;
        // A window whose span is many iterations long is drawn as many; the
        // count is bounded by the pixels the caller will draw it into, since a
        // run thinner than a pixel is still one run.
        while t < to && runs.len() < MAX_LOOP_RUNS {
            let mut source = (self.start + t * rate).rem_euclid(total);
            // backwards, a lap runs down to frame zero, and one that stands
            // on it begins again at the end
            if rate < 0.0 && source == 0.0 {
                source = total;
            }
            let left = if rate > 0.0 { total - source } else { source };
            let end = (t + left / rate.abs()).min(to);
            runs.push((t, end, source));
            t = end;
        }
        runs
    }
}

/// The most iterations a looping window is drawn as. A placement stretched over
/// thousands of loops of a short buffer is a picture of a texture, not of the
/// samples: past this it is drawn as far as it goes and the rest is left
/// blank, which is visible and cheap, rather than pretending to draw a million
/// runs of two pixels each.
const MAX_LOOP_RUNS: usize = 512;

/// An edge of the dock a window may stand along (its `dock_edge`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockEdge {
    /// Along the top: an application's bar.
    Top,
    /// Along the bottom, under the page strip: an application's footer.
    Bottom,
}

impl DockEdge {
    /// The edge a `dock_edge` prop names.
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "top" => Some(Self::Top),
            "bottom" => Some(Self::Bottom),
            _ => None,
        }
    }

    /// Its name on the wire.
    pub fn name(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Bottom => "bottom",
        }
    }
}

/// **Where a window's bar shows a menu from**, in a dock whose top edge
/// holds an application's bar ([`Host::show_menus`](crate::host::Host::show_menus)): the window's own, by
/// default; none, for an application's window whose menu the edge bar
/// shows (`Away`); or another window's, for the edge bar showing it
/// (`From`). The host's state, never a prop: the dock decides it from the
/// page shown and where the keyboard is.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum MenuShown {
    #[default]
    Own,
    Away,
    From {
        window: i32,
        entries: Vec<crate::host::menu::Entry>,
    },
}

/// **A fresh group from the editor props of its first member**: written
/// beside the props it reads, so the groups' model names no widget.
impl crate::host::timeline::GroupState {
    /// A fresh group seeded from a member's editor props -- the def-time
    /// selection and playhead -- over the window `nav` of an axis `total` long,
    /// which is what the group holds and never the window's length.
    pub(crate) fn seed(editor: &EditorProps, nav: crate::viewport::View, total: usize) -> Self {
        Self {
            nav,
            // Whole samples from the def's own numbers too: the seed is a
            // selection like any other.
            sel_start: editor.sel_start.round(),
            sel_len: editor.sel_len.round(),
            playhead_at: editor.playhead_at,
            playhead: editor.playhead,
            cursor: if editor.cursor < 0.0 {
                editor.cursor
            } else {
                editor.cursor.round()
            },
            playhead_loop_start: editor.playhead_loop_start,
            playhead_loop_len: editor.playhead_loop_len,
            total,
        }
    }
}

#[cfg(test)]
mod window_tests {
    use super::*;

    /// **A clip is a window onto a segment of data.** Trimming it shows less of
    /// the samples and moves nothing; the frames it hides are still there and
    /// come back when the window is opened again -- which is the property split
    /// and join are built on.
    #[test]
    fn a_window_reads_the_samples_frame_for_sample() {
        let w = SourceWindow {
            start: 200.0,
            ..SourceWindow::default()
        };
        assert_eq!(w.source_at(0.0, 300.0, 1000.0), Some(200.0));
        assert_eq!(w.source_at(300.0, 300.0, 1000.0), Some(500.0));
        // Off the samples: nothing was recorded there, so there is no frame to
        // name -- not the last one over and over.
        assert_eq!(w.source_at(900.0, 300.0, 1000.0), None);
        // A **fitted** window is the other statement: the samples scaled into
        // the span, which is the picture a time stretch would make.
        let fitted = SourceWindow {
            fit: true,
            ..SourceWindow::default()
        };
        assert_eq!(fitted.source_at(150.0, 300.0, 1000.0), Some(500.0));
    }

    /// A **looping** window wraps both ways: past the end is the beginning
    /// again, and before frame zero is the samples' own tail -- the samples of
    /// the iteration before this one.
    #[test]
    fn a_looping_window_wraps_at_both_ends() {
        let w = SourceWindow {
            start: -100.0,
            looping: true,
            fit: false,
            rate: 1.0,
        };
        assert_eq!(w.source_at(0.0, 400.0, 1000.0), Some(900.0));
        assert_eq!(w.source_at(100.0, 400.0, 1000.0), Some(0.0));
        assert_eq!(w.source_at(1200.0, 400.0, 1000.0), Some(100.0));
    }

    /// The **runs** are what makes one affine renderer draw all of it: a run per
    /// pass over the samples, the part that is on it when there is no loop, and
    /// nothing at all where there is no samples under the window.
    #[test]
    fn the_runs_break_a_window_where_the_samples_do() {
        let plain = SourceWindow::default();
        assert_eq!(
            plain.runs(0.0, 500.0, 500.0, 1000.0),
            vec![(0.0, 500.0, 0.0)]
        );
        // Past the end without a loop: only the part that is on the samples.
        let late = SourceWindow {
            start: 800.0,
            ..plain
        };
        assert_eq!(
            late.runs(0.0, 500.0, 500.0, 1000.0),
            vec![(0.0, 200.0, 800.0)]
        );
        // Entirely past it: no runs, so nothing is drawn.
        let past = SourceWindow {
            start: 2000.0,
            ..plain
        };
        assert!(past.runs(0.0, 500.0, 500.0, 1000.0).is_empty());
        // Looping: one run per iteration, each starting where the samples begin.
        let looped = SourceWindow {
            start: 900.0,
            looping: true,
            fit: false,
            rate: 1.0,
        };
        assert_eq!(
            looped.runs(0.0, 2100.0, 2100.0, 1000.0),
            vec![
                (0.0, 100.0, 900.0),
                (100.0, 1100.0, 0.0),
                (1100.0, 2100.0, 0.0)
            ]
        );
    }

    /// **A window read backwards** reads from its start toward frame zero:
    /// its runs are the stretches between the times it reads the samples'
    /// two ends, each starting at the frame its beginning reads, and a
    /// looping one begins again at the end.
    #[test]
    fn a_window_read_backwards_runs_toward_frame_zero() {
        let back = SourceWindow {
            start: 300.0,
            rate: -1.0,
            ..SourceWindow::default()
        };
        assert_eq!(back.source_at(100.0, 500.0, 1000.0), Some(200.0));
        assert_eq!(
            back.runs(0.0, 500.0, 500.0, 1000.0),
            vec![(0.0, 300.0, 300.0)]
        );
        let looped = SourceWindow {
            looping: true,
            ..back
        };
        assert_eq!(
            looped.runs(0.0, 1500.0, 1500.0, 1000.0),
            vec![
                (0.0, 300.0, 300.0),
                (300.0, 1300.0, 1000.0),
                (1300.0, 1500.0, 1000.0)
            ]
        );
    }
}
