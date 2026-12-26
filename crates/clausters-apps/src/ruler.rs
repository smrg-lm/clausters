//! **The time ruler**: one strip over every window with a time axis -- the
//! audio editor's, the multitrack's, the roll's -- written once.
//!
//! It is a free-standing `field` over the views -- or under them, drawn as
//! its mirror, where the window reads better so ([`Side`]) -- a member of the
//! window's navigation group, so it rules the axis every view under it is
//! drawn on, carries its play cursor and its position cursor, and a press or
//! a sweep on it is the window's (a locate, a time range). The views under it
//! draw no strip of their own (`ruler_strip` off) and still read their time
//! in its unit.
//!
//! **Its unit is the window's**, chosen from the View menu's Ruler or a
//! client's `ruler`: bars and beats, minutes and seconds, samples, or a
//! timecode at a standard frame rate. It is
//! window state, like the snap switch: recorded nowhere, and two windows
//! over one object may count differently.
//!
//! What an application adds is its own: a multitrack's tempo map and bars, a
//! roll's page bars, a take's rate alone, and the markers it names
//! ([`TimeRuler::mark`]). Each states it on a [`TimeRuler`], the one shape,
//! which this module turns into the strip and the props of the views under
//! it.
//!
//! **A value ruler is the same ruler on the other axis** ([`ValueRuler`]): a
//! free-standing `field` beside one view, ruling its vertical in the view's
//! own unit, on whichever side the window reads better -- the audio editor's
//! on the right of its take, beside the meter. The view under it keeps no
//! strip of its own, as the views under a time ruler keep none.

pub mod card;
pub mod list;

use clausters_core::timing::timecode::FrameRate;
use serde_json::{Map, Value, json};

/// The size role of the row of the strip's ticks.
pub const HEIGHT: &str = "time_ruler_h";

/// The keys of an axis the host keeps a lane for, stated even as an empty
/// list, and the size role of each lane: the markers' beside the ticks, a
/// numbered tag and its point; the changes' of its tempo and its meter; and
/// the spans' along the strip's far edge.
pub const LANES: [(&str, &str); 3] = [
    ("markers", "marker_lane_h"),
    ("changes", "change_lane_h"),
    ("spans", "span_lane_h"),
];

/// **What the ruler counts in.**
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Unit {
    /// Bars and beats, through the axis' tempo map.
    #[default]
    Beats,
    /// Minutes and seconds.
    Time,
    /// Samples.
    Samples,
    /// Hours, minutes, seconds and frames of a frame rate
    /// (`clausters_core::timing::timecode`).
    Timecode(FrameRate),
}

/// **The verbs that choose the unit**, by unit: the View menu's Ruler, its
/// timecode at each standard rate in a list of its own ([`TIMECODE`]).
pub const VERBS: &[(&str, Unit)] = &[
    ("ruler_beats", Unit::Beats),
    ("ruler_time", Unit::Time),
    ("ruler_samples", Unit::Samples),
    (
        "ruler_timecode_23_976",
        Unit::Timecode(FrameRate::STANDARD[0]),
    ),
    ("ruler_timecode_24", Unit::Timecode(FrameRate::STANDARD[1])),
    ("ruler_timecode_25", Unit::Timecode(FrameRate::STANDARD[2])),
    (
        "ruler_timecode_29_97",
        Unit::Timecode(FrameRate::STANDARD[3]),
    ),
    (
        "ruler_timecode_29_97_drop",
        Unit::Timecode(FrameRate::STANDARD[4]),
    ),
    ("ruler_timecode_30", Unit::Timecode(FrameRate::STANDARD[5])),
    ("ruler_timecode_50", Unit::Timecode(FrameRate::STANDARD[6])),
    (
        "ruler_timecode_59_94",
        Unit::Timecode(FrameRate::STANDARD[7]),
    ),
    (
        "ruler_timecode_59_94_drop",
        Unit::Timecode(FrameRate::STANDARD[8]),
    ),
    ("ruler_timecode_60", Unit::Timecode(FrameRate::STANDARD[9])),
];

/// How many of [`VERBS`] come before the timecodes: the units a menu lists
/// first, the timecodes in a submenu after them.
pub const TIMECODE: usize = 3;

impl Unit {
    /// **The unit as the host's `ruler` prop and a client spell it**:
    /// `beats`, `time`, `samples`, or `timecode_` and the rate's key
    /// (`timecode_25`, `timecode_29_97_drop`) -- the verb's name after
    /// `ruler_`.
    #[must_use]
    pub fn prop(self) -> String {
        match self {
            Unit::Beats => "beats".into(),
            Unit::Time => "time".into(),
            Unit::Samples => "samples".into(),
            Unit::Timecode(rate) => format!("timecode_{}", rate.key()),
        }
    }

    /// The unit a name says ([`Unit::prop`]), as a client sets it.
    #[must_use]
    pub fn named(name: &str) -> Option<Unit> {
        VERBS
            .iter()
            .map(|(_, unit)| *unit)
            .find(|unit| unit.prop() == name)
    }

    /// The unit a verb of [`VERBS`] chooses.
    #[must_use]
    pub fn of_verb(verb: &str) -> Option<Unit> {
        VERBS
            .iter()
            .find(|(v, _)| *v == verb)
            .map(|(_, unit)| *unit)
    }

    /// Whether `verb` is the one that chooses this unit: the choice in
    /// force, for the window's actions.
    #[must_use]
    pub fn chosen_by(self, verb: &str) -> Option<bool> {
        Unit::of_verb(verb).map(|unit| unit == self)
    }

    /// The answer to a client's `ruler` set to `name`: the unit, or why not.
    ///
    /// # Errors
    ///
    /// A name no unit has.
    pub fn parse(name: &str) -> Result<Unit, String> {
        Unit::named(name).ok_or_else(|| {
            format!("a ruler counts in beats, time, samples or a timecode, not {name:?}")
        })
    }
}

/// **Which side of the views the strip is on**, and so which way it faces:
/// its marks hug the edge the views are on, so a strip under them is the
/// mirror of one over them, and one on their right the mirror of one on
/// their left. A time ruler stands over or under; a value ruler beside.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    /// Over the views, its marks along its bottom edge: the multitrack's and
    /// the roll's.
    #[default]
    Top,
    /// Under them, its marks along its top edge: the audio editor's, under
    /// its take.
    Bottom,
    /// On the view's left, its marks along its right edge: where a view's
    /// own value strip stands.
    Left,
    /// On the view's right, its marks along its left edge: the audio
    /// editor's, beside the meter.
    Right,
}

impl Side {
    /// The way a strip on this side faces the views, as the host's `dir`
    /// prop spells it.
    #[must_use]
    pub fn dir(self) -> &'static str {
        match self {
            Side::Top => "down",
            Side::Bottom => "up",
            Side::Left => "right",
            Side::Right => "left",
        }
    }
}

/// **One window's time ruler**: the strip's id, its unit, and what the
/// application adds to the axis it rules. Each application states its own
/// and the strip is made here.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TimeRuler {
    /// The widget id the caller numbered the strip with.
    pub id: i32,
    /// What it counts in.
    pub unit: Unit,
    /// The navigation group it rules: the views' `link`.
    pub link: i64,
    /// Which side of the views it is on.
    pub side: Side,
    /// The axis' samples a second.
    pub rate: f64,
    /// How the views follow the playing cursor ([`crate::follow`]): the
    /// window's choice, stated on the axis the strip rules.
    pub follow: crate::follow::Follow,
    /// Everything else the application's axis states: a tempo map, bars, a
    /// cursor, a playhead's anchor -- the `axes.x` keys of the views it rules.
    pub axis: Map<String, Value>,
    /// **The owner's lists its secondary button opens**, after its own
    /// entries: `ruler_menu`, and `span_menu` over a span
    /// ([`crate::chrome::ruler_menus`]). Props of the strip, never of its
    /// corrections.
    pub menus: Map<String, Value>,
}

impl TimeRuler {
    /// **The markers it shows**: an application's named instants on its own
    /// axis, stated on the strip through `axis` the one way every
    /// application states them (`clausters_editing::markers::ruler`), and
    /// read back from the strip's `"markers"` report through
    /// `clausters_editing::markers::read`. The host draws, hits and names
    /// them by one component, whichever application's ruler they are on.
    pub fn mark<T: Copy>(
        &mut self,
        markers: &[clausters_document::marker::Marker<T>],
        axis: &impl clausters_editing::markers::Axis<T>,
    ) {
        self.axis.insert(
            "markers".into(),
            Value::Array(clausters_editing::markers::ruler(markers, axis)),
        );
    }

    /// [`TimeRuler::mark`] for markers in seconds, on this ruler's rate.
    pub fn mark_seconds(&mut self, markers: &[clausters_document::marker::Marker]) {
        let axis = clausters_editing::markers::Seconds(self.rate);
        self.mark(markers, &axis);
    }

    /// **The strip**, as the window's first child.
    #[must_use]
    pub fn widget(&self) -> Value {
        let mut x = self.axis.clone();
        x.insert("unit".into(), json!(self.unit.prop()));
        x.insert("sample_rate".into(), json!(self.rate));
        x.insert("link".into(), json!(self.link));
        x.insert("dir".into(), json!(self.side.dir()));
        x.insert("follow".into(), json!(self.follow.prop()));
        let mut strip = json!({
            "type": "field",
            "id": self.id,
            "h": self.height(),
            "axes": {"x": x},
        });
        if let Some(props) = strip.as_object_mut() {
            props.extend(self.menus.clone());
        }
        strip
    }

    /// **How tall the strip is**: the row of its ticks and a lane for each
    /// kind its axis states, markers, changes or spans, even with none of them yet,
    /// so the first one added moves nothing, and a slot beside the strip
    /// that keeps its rows in line is as tall.
    #[must_use]
    pub fn height(&self) -> Value {
        let lanes = LANES.iter().filter(|(key, _)| self.axis.contains_key(*key));
        std::iter::once(HEIGHT)
            .chain(lanes.map(|(_, role)| *role))
            .collect()
    }

    /// **A view under the strip**: in its unit, on its group, with no strip
    /// of its own. `props` are the view's, its axis flat or under `axes.x`.
    pub fn rule(&self, props: &mut Map<String, Value>) {
        let unit = json!(self.unit.prop());
        if let Some(Value::Object(x)) = props.get_mut("axes").and_then(|a| a.get_mut("x")) {
            x.insert("unit".into(), unit);
            x.insert("strip".into(), json!(false));
            x.insert("link".into(), json!(self.link));
            return;
        }
        props.insert("ruler".into(), unit);
        props.insert("ruler_strip".into(), json!(false));
        props.insert("link".into(), json!(self.link));
    }
}

/// **What a value ruler counts an amplitude in**: the window's, as a time
/// ruler's [`Unit`] is, chosen from the View menu's Amplitude ruler, the
/// ruler's own menu or a client's `amplitude_ruler`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ValueUnit {
    /// A fraction of full scale, `-1.00` to `1.00`.
    #[default]
    Norm,
    /// A percentage of full scale.
    Percent,
    /// Decibels below full scale.
    Db,
    /// Sample values, at the file's bit depth.
    Bits,
}

/// **The verbs that choose the unit of an amplitude**, by unit.
pub const VALUE_VERBS: &[(&str, ValueUnit)] = &[
    ("amplitude_norm", ValueUnit::Norm),
    ("amplitude_percent", ValueUnit::Percent),
    ("amplitude_db", ValueUnit::Db),
    ("amplitude_bits", ValueUnit::Bits),
];

impl ValueUnit {
    /// The unit as the host's `ruler_y` prop and a client spell it: the
    /// verb's name after `amplitude_`.
    #[must_use]
    pub fn prop(self) -> &'static str {
        match self {
            ValueUnit::Norm => "norm",
            ValueUnit::Percent => "percent",
            ValueUnit::Db => "db",
            ValueUnit::Bits => "bits",
        }
    }

    /// The unit a name says ([`ValueUnit::prop`]).
    #[must_use]
    pub fn named(name: &str) -> Option<ValueUnit> {
        VALUE_VERBS
            .iter()
            .map(|(_, unit)| *unit)
            .find(|unit| unit.prop() == name)
    }

    /// The unit a verb of [`VALUE_VERBS`] chooses.
    #[must_use]
    pub fn of_verb(verb: &str) -> Option<ValueUnit> {
        VALUE_VERBS
            .iter()
            .find(|(v, _)| *v == verb)
            .map(|(_, unit)| *unit)
    }

    /// Whether `verb` is the one that chooses this unit.
    #[must_use]
    pub fn chosen_by(self, verb: &str) -> Option<bool> {
        ValueUnit::of_verb(verb).map(|unit| unit == self)
    }
}

/// **The verbs that choose what a value ruler counts a frequency on**, each
/// with the name of its scale: the View menu's Frequency scale, which sets
/// the spectrogram's own (`crate::audio::settings`).
pub const SCALE_VERBS: &[(&str, &str)] = &[
    ("frequency_linear", "linear"),
    ("frequency_log", "log"),
    ("frequency_mel", "mel"),
    ("frequency_bark", "bark"),
    ("frequency_note", "note"),
];

/// The scale a verb of [`SCALE_VERBS`] chooses.
#[must_use]
pub fn scale_of_verb(verb: &str) -> Option<&'static str> {
    SCALE_VERBS
        .iter()
        .find(|(v, _)| *v == verb)
        .map(|(_, scale)| *scale)
}

/// **What a value ruler rules**, which is what its menu offers
/// ([`crate::chrome::value_ruler_menu`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rules {
    /// A waveform's amplitude, in a [`ValueUnit`].
    Amplitude,
    /// A spectrogram's frequency, on one of its scales.
    Frequency,
    /// A curve's values in the curve's own range, or a loudness: nothing to
    /// choose.
    Curve,
}

/// **One view's value ruler**: the strip's id, the view it rules and the
/// side of it it stands on. The unit, the window and the rows are the
/// view's, which the host reads from the view itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValueRuler {
    /// The widget id the caller numbered the strip with.
    pub id: i32,
    /// The widget id of the view it rules: a take, a lane, or the pane whose
    /// body in hand it rules.
    pub rules: i32,
    /// Which side of the view it stands on.
    pub side: Side,
    /// The owner's list its secondary button opens
    /// ([`crate::chrome::value_ruler_menu`]).
    pub menu: Value,
}

impl ValueRuler {
    /// **The strip**, elastic along the view and as wide as its labels.
    #[must_use]
    pub fn widget(&self) -> Value {
        json!({
            "type": "field",
            "id": self.id,
            "weight": 1,
            "item_menu": self.menu,
            "axes": {"y": {"rules": self.rules, "dir": self.side.dir()}},
        })
    }

    /// **A view beside the strip**: it keeps no value strip of its own.
    /// `props` are the view's, its vertical flat or under `axes.y`.
    pub fn rule(props: &mut Map<String, Value>) {
        let axes = props
            .entry("axes")
            .or_insert_with(|| json!({}))
            .as_object_mut();
        if let Some(axes) = axes {
            let y = axes.entry("y").or_insert_with(|| json!({}));
            if let Some(y) = y.as_object_mut() {
                y.insert("strip".into(), json!(false));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A value ruler is a field beside its view**, facing it, and the view
    /// beside it keeps no strip of its own -- whatever its vertical already
    /// said.
    #[test]
    fn a_value_ruler_faces_its_view_and_the_view_keeps_no_strip() {
        let ruler = ValueRuler {
            id: 30,
            rules: 18,
            side: Side::Right,
            menu: json!([{"label": "Decibels", "verb": "amplitude_db"}]),
        };
        let strip = ruler.widget();
        assert_eq!(strip["item_menu"], ruler.menu, "its own menu");
        assert_eq!(strip["type"], "field");
        assert_eq!(strip["axes"]["y"]["rules"], 18);
        assert_eq!(
            strip["axes"]["y"]["dir"], "left",
            "it faces the view on its left"
        );
        let left = ValueRuler {
            side: Side::Left,
            ..ruler
        };
        assert_eq!(left.widget()["axes"]["y"]["dir"], "right", "the mirror");
        let mut view = Map::new();
        view.insert("axes".into(), json!({"y": {"unit": "db"}}));
        ValueRuler::rule(&mut view);
        assert_eq!(view["axes"]["y"]["unit"], "db");
        assert_eq!(view["axes"]["y"]["strip"], false);
    }

    /// **The strip is a field over its group, in its unit**, and a view
    /// under it counts in the same unit and draws no strip of its own.
    #[test]
    fn the_strip_rules_its_group_and_the_views_under_it_draw_none() {
        let mut axis = Map::new();
        axis.insert("playhead_at".into(), json!(0.0));
        let ruler = TimeRuler {
            id: 7,
            unit: Unit::Samples,
            link: 40,
            rate: 48_000.0,
            side: Side::Top,
            follow: crate::follow::Follow::Page,
            axis,
            menus: crate::chrome::ruler_menus(crate::chrome::App::Multitrack),
        };
        let strip = ruler.widget();
        assert_eq!(strip["axes"]["x"]["follow"], "page", "the window's follow");
        // the owner's lists ride on the strip, beside its axis
        assert!(
            strip["ruler_menu"]
                .to_string()
                .contains("ruler_timecode_25")
        );
        assert!(strip["span_menu"].to_string().contains("delete_section"));
        assert_eq!(strip["type"], "field");
        assert_eq!(strip["axes"]["x"]["unit"], "samples");
        assert_eq!(strip["axes"]["x"]["link"], 40);
        assert_eq!(strip["axes"]["x"]["playhead_at"], 0.0);
        assert_eq!(strip["axes"]["x"]["dir"], "down", "over the views");
        let under = TimeRuler {
            side: Side::Bottom,
            ..ruler.clone()
        };
        assert_eq!(under.widget()["axes"]["x"]["dir"], "up", "the mirror");
        let mut view = Map::new();
        view.insert("axes".into(), json!({"x": {"unit": "beats"}}));
        ruler.rule(&mut view);
        assert_eq!(view["axes"]["x"]["unit"], "samples");
        assert_eq!(view["axes"]["x"]["strip"], false);
        let mut flat = Map::new();
        flat.insert("ruler".into(), json!("beats"));
        ruler.rule(&mut flat);
        assert_eq!(flat["ruler"], "samples");
        assert_eq!(flat["ruler_strip"], false);
    }

    /// The verbs and the names round trip, and a name no unit has is refused.
    #[test]
    fn a_unit_is_chosen_by_its_verb_or_its_name() {
        for (verb, unit) in VERBS {
            assert_eq!(Unit::of_verb(verb), Some(*unit));
            assert_eq!(Unit::named(&unit.prop()), Some(*unit));
            assert_eq!(unit.chosen_by(verb), Some(true));
        }
        assert!(Unit::parse("bars").is_err());
        assert_eq!(
            Unit::named("timecode_29_97_drop"),
            Unit::of_verb("ruler_timecode_29_97_drop")
        );
        for (verb, unit) in &VERBS[TIMECODE..] {
            assert_eq!(format!("ruler_{}", unit.prop()), *verb);
        }
    }
}
