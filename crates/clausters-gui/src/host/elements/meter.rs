//! `meter` -- a bus level as a column, with everything a meter is read by.
//!
//! The smallest thing that reads the **world**: one bus per channel, one read
//! per tick, nothing else. Which table that read lands in is the `rate` prop --
//! an audio bus publishes one block level, a control bus carries a value -- and
//! both are one atomic load out of the same source, so a meter costs neither a
//! message nor a recording. That is also the whole of what it declares: a
//! control-rate meter contributes its buses to the frame's stream
//! subscription, an audio-rate one contributes levels, and the window animates
//! because of that declaration rather than because a collector knew the word
//! `meter`.
//!
//! **What makes it a meter rather than a bar** is four things, and every one of
//! them is a rule the shared core owns rather than this drawing:
//!
//! - **The peak is the block's, not a sample of it.** The server walks every
//!   sample of every block and publishes the peak, held with a decay
//!   (`LEVEL_RELEASE_DB_PER_SEC`), so a reader running at a screen's rate -- a
//!   frame is a dozen blocks -- sees the transient instead of whatever sample it
//!   happened to look at. At control rate the `Meter` UGen does the same and
//!   the bus carries the answer.
//! - **A peak is held.** [`Ballistics`] keeps the loudest reading `hold`
//!   seconds and then lets it fall at `decay` decibels per second, which is the
//!   hairline across the column: the mark is still there when an eye gets to
//!   it.
//! - **The scale is decibels**, from a floor the reader states -- the 60 dB
//!   strip a mix is read on, or the dynamic range of the resolution the multitrack
//!   is rendered at (`bits`).
//! - **An over is latched.** Clipping is a handful of samples and a person is
//!   not, so the lamp over the column stays lit until a hand puts it out (a
//!   click) or the counter it watches starts again (a new pass). What counts as
//!   an over is a **run** of samples at full scale, which only something
//!   walking samples can see: the `ClipCount` UGen counts them onto a control
//!   bus and this widget differences it. With no such bus it lights on the
//!   level alone reaching the top, which is exact for exceeding full scale and
//!   blind to how many samples did.

use clausters_core::analysis::measure::{Ballistics, CLIP_CEILING, ClipLatch, floor_db_for_bits};
use serde_json::{Map, Value};

use crate::host::graphics::meters::{self, ChannelRead, MeterAxis, MeterView, Zones};
use crate::host::pointer::Pointer;
use crate::host::widget::RulerDir;
use crate::host::widget::element::{
    Claim, Ctx, Element, Input, Live, Metered, Needs, PointTip, Take,
};
use crate::host::widget::size::Natural;
use crate::host::widget::{Rate, parse};
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::font::{Family, width_in};

/// How many channels a meter will read adjacent buses for. A meter of a whole
/// mix is one or two; the cap is here so a typo cannot ask for a thousand
/// columns in a cell forty pixels wide.
const MAX_CHANNELS: usize = 64;

/// The seconds a peak mark waits before it begins to fall, unless told
/// otherwise. Long enough to be read at a glance, short enough that the mark
/// still follows the music.
const HOLD: f32 = 1.5;

/// A level meter over one or more adjacent buses.
#[derive(Debug, Clone)]
pub struct Meter {
    pub bus: i32,
    /// **What it is a meter of** (the `source` prop): a name of its owner's
    /// for what the buses carry -- a file, a track. Stated, the clip lamps
    /// are that source's and stay lit while the meter reads another bus or
    /// none; not stated, they are the bus's.
    pub source: Option<String>,
    /// Audio rate reads each bus's published block level; control rate reads
    /// the control bus's current value.
    pub rate: Rate,
    /// How many adjacent buses are metered, one column each.
    pub channels: usize,
    /// What the height measures.
    pub axis: MeterAxis,
    /// Seconds a peak is held before it falls; `0` draws no mark at all.
    pub hold: f32,
    /// The mark's fall, in decibels per second.
    pub decay: f32,
    /// The first control bus of the over counts (`ClipCount`), one per channel,
    /// or `None` for a meter that watches its own level.
    pub clip: Option<i32>,
    /// Which way the ladder faces the columns, `None` for no ladder: the
    /// wire's `left` stands it on their left, facing `Right`.
    pub ruler: Option<RulerDir>,
    /// Whether the meter writes **numbers over its columns**: the level at its
    /// foot, and how far past full scale a lit lamp went. On by default, since
    /// a lamp says that something clipped and the number says by how much,
    /// which is the question the lamp raises.
    ///
    /// Off is a **bare column**, and that is a real meter and not a degraded
    /// one: a strip of them down the edge of a track header carries no ladder
    /// and no figures, because there is no room for either and the picture is
    /// the whole of what it has to say.
    pub readout: bool,
    /// **Whether the level is also written at the foot** (the `reading`
    /// prop), under the columns: off unless asked for, since the columns and
    /// the ladder already say it and the number took a strip of the meter's
    /// height and a width of its own. Read only where `readout` is on.
    pub reading: bool,
    /// **What the level on the bus is** -- the largest sample, or the true peak
    /// of the reconstructed signal a `TruePeak` UGen writes.
    pub peak: Peak,
    /// What the columns are coloured by (the `zones` prop).
    pub zones: Zones,
    pub label: Option<String>,
    /// The `view` prop: `"figure"` writes the level alone, in a line of
    /// control after the meter's name, and draws no column.
    pub figure: bool,
    /// The `frame` prop: whether it stands on a ground of its own.
    pub frame: bool,
    /// The props its axis and its ladder are read from, as they were given
    /// ([`AXIS`] and `ruler`).
    stated: Map<String, Value>,
    /// What each channel reads, advanced once per tick. The element's own, so
    /// a window that repaints twice does not fall twice.
    state: Vec<ChannelState>,
    /// What the columns showed after the last tick, at the resolution a
    /// column is drawn at ([`Meter::shown`]): a tick that leaves it as it was
    /// asks for no frame.
    shown: Vec<[i32; 3]>,
    /// Whether the last tick left every column and mark at the floor. A meter
    /// that reads no bus keeps the tick only until it is: what it showed
    /// falls on its own, and then nothing moves it.
    quiet: bool,
}

/// One channel's running state: the mark that waits, and the lamp that stays.
#[derive(Debug, Clone, Copy, Default)]
struct ChannelState {
    level: f32,
    peak: Ballistics,
    latch: ClipLatch,
    /// Whether `level` was read, or is what the axis rests at.
    read: bool,
}

impl ChannelState {
    /// A channel nothing has been read on yet.
    fn at_rest(axis: MeterAxis) -> Self {
        ChannelState {
            level: axis.rest(),
            ..ChannelState::default()
        }
    }
}

/// **What a meter's level is a measurement of.**
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Peak {
    /// The largest sample: what the engine publishes for an audio bus and what
    /// the `Meter` UGen reads. The default, as it is in every meter.
    #[default]
    Sample,
    /// The peak of the reconstructed signal between the samples, in dBTP, as a
    /// `TruePeak` UGen writes it -- read against -1 dBTP rather than full scale.
    True,
}

impl Peak {
    fn parse(name: &str) -> Option<Peak> {
        match name {
            "sample" => Some(Peak::Sample),
            "true" => Some(Peak::True),
            _ => None,
        }
    }
}

pub(super) fn build(
    props: &Map<String, Value>,
    _blobs: &[Vec<u8>],
) -> Result<Box<dyn Element>, String> {
    Ok(Box::new(from_props(props)))
}

/// The props [`axis_of`] reads, together.
const AXIS: [&str; 6] = ["min", "max", "scale", "floor_db", "bits", "origin"];

/// The axis the props describe. A **level is an amplitude**, so an audio bus is
/// read in decibels unless the widget was given a range of its own; a control
/// bus carries whatever the script put there, so it is read over `min..max`
/// unless the widget says `scale: "db"`. Stating `scale` settles it either way.
fn axis_of(props: &Map<String, Value>, rate: Rate) -> MeterAxis {
    let ranged = props.contains_key("min") || props.contains_key("max");
    let decibels = match props.get("scale").and_then(Value::as_str) {
        Some("db") | Some("decibels") => true,
        Some(_) => false,
        None => rate == Rate::Audio && !ranged,
    };
    if decibels {
        MeterAxis::Decibels {
            floor_db: floor_of(props),
        }
    } else {
        let (min, max) = (
            parse::number(props, "min", 0.0),
            parse::number(props, "max", 1.0),
        );
        match props.get("origin").and_then(Value::as_str) {
            Some("top") => MeterAxis::Hanging { min, max },
            _ => MeterAxis::Linear { min, max },
        }
    }
}

/// Where the scale bottoms out: `floor_db` as stated, or the dynamic range of
/// a resolution (`bits`), or the strip a mix is read on.
fn floor_of(props: &Map<String, Value>) -> f32 {
    if let Some(db) = parse::opt_number(props, "floor_db") {
        return db.min(-1.0);
    }
    match props.get("bits").and_then(Value::as_u64) {
        Some(bits) => floor_db_for_bits(bits as u32),
        None => clausters_core::analysis::measure::METER_FLOOR_DB,
    }
}

/// The props a `meter` node carries, read once -- shared by the constructor and
/// by the tests beside it.
fn from_props(props: &Map<String, Value>) -> Meter {
    let rate = Rate::parse(props.get("rate").and_then(Value::as_str));
    let axis = axis_of(props, rate);
    let channels = props
        .get("channels")
        .and_then(parse::channel_count)
        .map_or(1, |n| n.min(MAX_CHANNELS));
    let mut meter = Meter {
        bus: props.get("bus").and_then(parse::bus).unwrap_or(0),
        source: props.get("source").and_then(source_name),
        rate,
        channels,
        axis,
        hold: parse::number(props, "hold", HOLD).max(0.0),
        decay: parse::number(
            props,
            "decay",
            clausters_core::analysis::measure::METER_FALL_DB,
        )
        .max(0.0),
        clip: props.get("clip").and_then(Value::as_i64).map(|b| b as i32),
        ruler: ruler_of(props, axis),
        readout: props.get("readout").and_then(parse::truthy).unwrap_or(true),
        reading: props
            .get("reading")
            .and_then(parse::truthy)
            .unwrap_or(false),
        peak: props
            .get("peak")
            .and_then(Value::as_str)
            .and_then(Peak::parse)
            .unwrap_or_default(),
        zones: props
            .get("zones")
            .and_then(Zones::parse)
            .unwrap_or_default(),
        label: parse::label(props),
        figure: props.get("view").and_then(figured).unwrap_or(false),
        frame: props.get("frame").and_then(parse::truthy).unwrap_or(false),
        stated: AXIS
            .iter()
            .chain(&["ruler"])
            .filter_map(|key| Some((key.to_string(), props.get(*key)?.clone())))
            .collect(),
        state: vec![ChannelState::at_rest(axis); channels],
        shown: Vec::new(),
        quiet: true,
    };
    meter.resize();
    meter
}

/// The `source` prop: a name, or a number read as one; `None` for no source.
fn source_name(v: &Value) -> Option<String> {
    match v {
        Value::String(name) => Some(name.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// Whether a `view` names the figure alone; `None` for no view there is.
fn figured(v: &Value) -> Option<bool> {
    match v.as_str()? {
        "figure" => Some(true),
        "columns" => Some(false),
        _ => None,
    }
}

/// Which side the numbers fall on. A meter drawn in decibels carries them
/// unless told not to -- a scale nobody can read is a bar -- and one drawn over a
/// plain range carries them where it asks for them.
fn ruler_of(props: &Map<String, Value>, axis: MeterAxis) -> Option<RulerDir> {
    let default = matches!(axis, MeterAxis::Decibels { .. }).then_some(RulerDir::Right);
    match props.get("ruler") {
        None => default,
        Some(v) => side_of(v, default),
    }
}

/// The wire names the side the ladder **stands on**; the drawing is told
/// which way it **faces**, which is the other one.
///
/// A horizontal control names `"top"` or `"bottom"`.
pub(super) fn side_of(v: &Value, default: Option<RulerDir>) -> Option<RulerDir> {
    match v.as_str() {
        Some("left") => Some(RulerDir::Right),
        Some("right") => Some(RulerDir::Left),
        Some("top") => Some(RulerDir::Down),
        Some("bottom") => Some(RulerDir::Up),
        Some("off") | Some("none") => None,
        Some(_) => default,
        None => match parse::truthy(v) {
            Some(false) => None,
            Some(true) => default.or(Some(RulerDir::Right)),
            None => default,
        },
    }
}

impl Meter {
    /// **The axis read again from every prop that states it**, as the
    /// constructor reads it: one of them set is read beside the others as they
    /// were given, and never beside what they came to.
    fn read_axis(&mut self) {
        let axis = axis_of(&self.stated, self.rate);
        if std::mem::discriminant(&axis) != std::mem::discriminant(&self.axis) {
            self.state.fill(ChannelState::at_rest(axis));
        }
        self.axis = axis;
        self.ruler = ruler_of(&self.stated, axis);
    }

    /// Keeps one state per channel, so a `/gui_set channels` neither drops a
    /// column's mark nor reads past the end of the table.
    fn resize(&mut self) {
        self.state
            .resize(self.channels, ChannelState::at_rest(self.axis));
    }

    /// Where this meter's top is, in the units it reads: full scale on a
    /// decibel axis, the top of the range on a plain one. What an over is
    /// measured against.
    fn ceiling(&self) -> f32 {
        match self.axis {
            // A true-peak reading is read against the ceiling a true-peak
            // reading has: -1 dBTP, EBU R128's and every delivery
            // specification's, since a converter, a rate conversion and an
            // encoder downstream each move the peak by a fraction of a decibel.
            MeterAxis::Decibels { .. } if self.reads_true_peak() => {
                clausters_core::analysis::measure::amplitude_of_db(
                    clausters_core::dsp::resample::TRUE_PEAK_CEILING_DBTP,
                )
            }
            MeterAxis::Decibels { .. } => CLIP_CEILING,
            MeterAxis::Linear { max, .. } | MeterAxis::Hanging { max, .. } => max,
        }
    }

    /// **Whether this meter reads a true peak.** Only a control bus can carry
    /// one: at audio rate the level is the one the engine publishes, which is
    /// the block's largest *sample*, and calling that a true peak would read
    /// the lamp against a ceiling the number never meant. So `peak: "true"`
    /// takes effect with `rate: "control"` over a `TruePeak` bus, and an audio
    /// meter stays a sample meter whatever it was told.
    fn reads_true_peak(&self) -> bool {
        self.peak == Peak::True && self.rate == Rate::Control
    }

    /// Puts every lamp out. Answers whether one was lit.
    fn clear(&mut self) -> bool {
        let lit = self.state.iter().any(|ch| ch.latch.lit());
        for ch in &mut self.state {
            ch.latch.clear();
        }
        lit
    }

    /// **The levels and the held peaks at rest**, with the lamps kept or put
    /// out with them.
    fn rest(&mut self, lamps: bool) {
        for ch in &mut self.state {
            let latch = ch.latch;
            *ch = ChannelState::at_rest(self.axis);
            if lamps {
                ch.latch = latch;
            }
        }
        self.quiet = true;
    }

    /// The buses its columns read, or `None` while it reads none.
    fn metered(&self) -> Option<Metered> {
        (self.bus >= 0).then_some(Metered {
            rate: self.rate,
            bus: self.bus,
            channels: self.channels,
        })
    }

    /// **What the columns show**, by channel: the level's and the mark's
    /// height in steps of a column far finer than any is drawn, and the over
    /// a lit lamp reads in thousandths (`-1` for a lamp that is out). Two
    /// ticks that agree here draw the same picture.
    fn shown(&self) -> Vec<[i32; 3]> {
        self.reads()
            .iter()
            .map(|r| {
                [
                    self.step(r.level),
                    self.step(r.mark),
                    r.clipped.map_or(-1, |max| (max * 1000.0).round() as i32),
                ]
            })
            .collect()
    }

    /// How high `value` stands, in 1024ths of the column.
    fn step(&self, value: f32) -> i32 {
        (self.axis.fraction(value) * 1024.0).round() as i32
    }

    fn reads(&self) -> Vec<ChannelRead> {
        self.state
            .iter()
            .map(|ch| ChannelRead {
                level: ch.level,
                // A hold of zero is a meter with no mark, rather than a mark
                // sitting on the column it is supposed to be read against.
                mark: if self.hold > 0.0 {
                    ch.peak.level()
                } else {
                    0.0
                },
                clipped: ch.latch.lit().then(|| ch.latch.max()),
            })
            .collect()
    }

    fn paint(&self, d: &mut Draw, rect: clausters_gui_draw::rect::Rect) {
        let reads = self.reads();
        if self.figure {
            let loudest = self.axis.foremost(reads.iter().map(|ch| ch.level));
            let read = self.state.iter().any(|ch| ch.read);
            let text = read.then(|| self.axis.readout(loudest));
            // zones of its own color the number, and silence is in none
            let ink = match &self.zones {
                Zones::Stops(_) if read && loudest > self.axis.rest() => self
                    .zones
                    .paint(self.axis, d.theme)
                    .color(self.axis.fraction(loudest)),
                _ => d.theme.text,
            };
            meters::draw_figure(d, rect, self.label.as_deref(), text.as_deref(), ink);
            return;
        }
        meters::draw_meter_view(
            d,
            rect,
            &MeterView {
                channels: &reads,
                axis: self.axis,
                readout: self.readout,
                reading: self.readout && self.reading,
                // silence is what no signal reads; a plain range has no such
                // level, and its bottom is a figure like any other
                read: matches!(self.axis, MeterAxis::Decibels { .. })
                    || self.state.iter().any(|ch| ch.read),
                label: self.label.as_deref(),
                ruler: self.ruler,
                zones: &self.zones,
                frame: self.frame,
            },
        );
    }
}

impl Element for Meter {
    fn kept(&self) -> &'static [&'static str] {
        &[]
    }

    fn set(&mut self, key: &str, v: &Value) -> bool {
        match key {
            "bus" => match parse::bus(v) {
                Some(bus) => {
                    if self.bus != bus {
                        self.bus = bus;
                        // the levels are the bus's, and so are the lamps of
                        // a meter that names no source
                        self.rest(self.source.is_some());
                    }
                    true
                }
                None => false,
            },
            "source" => {
                let source = source_name(v);
                if self.source != source {
                    self.source = source;
                    self.rest(false);
                }
                true
            }
            "rate" => {
                let taken = parse::set_rate(&mut self.rate, v);
                self.read_axis();
                taken
            }
            "channels" => match parse::channel_count(v) {
                Some(n) => {
                    self.channels = n.min(MAX_CHANNELS);
                    self.resize();
                    true
                }
                None => false,
            },
            key if AXIS.contains(&key) => {
                if v.is_null() {
                    self.stated.remove(key);
                } else {
                    self.stated.insert(key.to_string(), v.clone());
                }
                self.read_axis();
                true
            }
            "hold" => parse::set_f(&mut self.hold, v),
            "decay" => parse::set_f(&mut self.decay, v),
            "clip" => {
                self.clip = v.as_i64().map(|b| b as i32).filter(|b| *b >= 0);
                true
            }
            "ruler" => {
                self.stated.insert(key.to_string(), v.clone());
                self.ruler = ruler_of(&self.stated, self.axis);
                true
            }
            "peak" => match v.as_str().and_then(Peak::parse) {
                Some(p) => {
                    self.peak = p;
                    true
                }
                None => false,
            },
            "readout" => match parse::truthy(v) {
                Some(b) => {
                    self.readout = b;
                    true
                }
                None => false,
            },
            "reading" => match parse::truthy(v) {
                Some(b) => {
                    self.reading = b;
                    true
                }
                None => false,
            },
            "zones" => match Zones::parse(v) {
                Some(zones) => {
                    self.zones = zones;
                    true
                }
                None => false,
            },
            "label" => parse::set_label(&mut self.label, v),
            "view" => figured(v).map(|on| self.figure = on).is_some(),
            "frame" => parse::truthy(v).map(|on| self.frame = on).is_some(),
            _ => false,
        }
    }

    /// One tick advances what a meter *keeps*: the level it shows, the mark
    /// that waits and the lamp that stays. All three are time-based, so they
    /// belong to the tick and not to the repaint -- a window that redraws twice
    /// must not let a peak fall twice.
    ///
    /// A meter that reads no bus (a negative `bus`) reads its axis at rest
    /// ([`MeterAxis::rest`]), so what it showed falls there and stays.
    fn tick(&mut self, live: &Live) -> bool {
        let ceiling = self.ceiling();
        let (decay, hold) = (self.decay, self.hold);
        let lamps = matches!(self.axis, MeterAxis::Decibels { .. });
        let reading = self.bus >= 0 && live.bus.is_some();
        let rest = self.axis.rest();
        for (i, ch) in self.state.iter_mut().enumerate() {
            let bus = if reading { self.bus + i as i32 } else { -1 };
            ch.level = if reading {
                live.level(bus, self.rate)
            } else {
                rest
            };
            ch.read = reading;
            ch.peak
                .tick(ch.level, live.dt as f32, decay, hold.max(f32::EPSILON));
            // only a level clips: a plain range draws no lamp
            if lamps {
                let overs = self.clip.map(|first| live.control(first + i as i32));
                ch.latch.tick(ch.level, overs, ceiling);
            }
        }
        let shown = self.shown();
        let floor = self.step(rest);
        self.quiet = shown
            .iter()
            .all(|s| s[0] == floor && (s[1] == floor || !self.axis.peaks()));
        let moved = shown != self.shown;
        self.shown = shown;
        moved
    }

    /// **A meter is thin, and says so.** It asks for one narrow column per
    /// channel (plus the ladder's strip when it carries one) and stays elastic
    /// on the height, which is the shape of the thing: a level is read by how
    /// far up it goes, so a meter given more width spends it on nothing while a
    /// meter given more height reads better. A widget that wants a wider one
    /// says `w`, the placement prop every widget has.
    fn natural(&self, m: &clausters_gui_draw::metrics::Metrics, _scale: f32) -> Natural {
        if self.figure {
            let widest = meters::figure_w(
                self.label.as_deref(),
                self.axis.widest_readouts().iter().map(String::as_str),
                m,
            );
            return (Some(widest), Some(m.control_h));
        }
        let column = m.meter_w;
        let columns =
            self.channels as f32 * column + (self.channels.saturating_sub(1)) as f32 * m.divider_w;
        // **The reading is written under the columns**, so the columns are
        // as wide as it is where it is asked for: a pair of thin columns under
        // a five-character number left it cut to `-...`. A lamp's number sets
        // no width: it is written smaller to fit its lamp (`font::fit_scale`).
        let reading = if self.readout && self.reading {
            self.axis
                .widest_readouts()
                .iter()
                .map(|text| width_in(Family::Figures, text, m.caption_scale))
                .fold(0.0, f32::max)
        } else {
            0.0
        };
        let columns = columns.max(reading);
        // The ladder the drawing takes (`meters::draw_meter_view`): the
        // strip its labels want, read at a height tall enough to carry every
        // label it can write.
        let ladder = self
            .ruler
            .map_or(0.0, |dir| self.axis.ladder(dir).thickness(m));
        // The body is inset by a pad on each side (`body_rect`). Every term is
        // a role of `m`, which is already at the placement's scale: the scale
        // resolves what the wire declares, and a meter declares no length.
        let inset = m.pad + meters::frame_inset(self.frame, m);
        (Some((columns + ladder + 2.0 * inset).round()), None)
    }

    /// Squeezed, a meter gives up the width of its columns and of the reading
    /// under them, and keeps its ladder: half the column of a track header's
    /// meter still reads as one.
    fn floor(&self, m: &clausters_gui_draw::metrics::Metrics, scale: f32) -> Natural {
        if self.figure {
            return self.natural(m, scale);
        }
        let n = self.channels as f32;
        let columns = n * m.header_meter_w * 0.5 + (n - 1.0).max(0.0) * m.divider_w;
        let ladder = self
            .ruler
            .map_or(0.0, |dir| self.axis.ladder(dir).thickness(m));
        let inset = m.pad + meters::frame_inset(self.frame, m);
        (Some((columns + ladder + 2.0 * inset).ceil()), None)
    }

    fn draw(&self, _d: &mut Draw, _ctx: &Ctx) {}

    /// **The whole meter**, columns, ladder and label: what it shows is what
    /// the last tick read, so a window with meters in keeps the rest of its
    /// picture while they move. Its ordinary draw draws nothing.
    fn draw_live(&self, d: &mut Draw, ctx: &Ctx) {
        self.paint(d, ctx.rect);
    }

    /// **How far past full scale each lit lamp's channel went**, whole, where
    /// a lamp may have no room to say it.
    fn tip_at(&self, _at: (f64, f64), input: &Input) -> Option<PointTip> {
        let overs: Vec<String> = self
            .reads()
            .iter()
            .filter_map(|read| meters::lamp_text(read.clipped?, 2))
            .collect();
        meters::overs_said(&overs).map(|text| PointTip {
            text,
            anchor: input.rect,
        })
    }

    /// The arrow: a press clears the peaks.
    fn pointer(&self, _at: (f64, f64), _input: &Input) -> Option<Pointer> {
        Some(Pointer::Default)
    }

    /// **A click puts the lamps out.** The one thing a hand does to a meter,
    /// and the reason the mark is latched at all: a reader clears it when they
    /// have seen it, and what happens after that is news. It reports nothing --
    /// the latch is the reader's state, not the multitrack's -- so a window full of
    /// meters is silent on the wire however much it is clicked. Whatever else
    /// shows the same buses puts its lamps out with it.
    fn press(&mut self, _at: (f64, f64), _input: &Input) -> Claim {
        self.clear();
        Claim::Take(Take {
            lamps_out: self.metered(),
            ..Take::default()
        })
    }

    fn lamps_out(&mut self, metered: Metered) -> bool {
        self.metered() == Some(metered) && self.clear()
    }

    /// **A new pass is listened to afresh.** The lamps stay through a pause,
    /// a stop and the end of a pass, which is when they are read.
    fn pass_began(&mut self) {
        self.clear();
    }

    /// The lamps lit, and what the columns showed, over the same source.
    fn carry_view(&mut self, from: &dyn Element) {
        if let Some(was) = from.as_any().and_then(|a| a.downcast_ref::<Meter>())
            && was.source == self.source
            && (self.source.is_some() || was.bus == self.bus)
            && was.rate == self.rate
        {
            self.state.clone_from(&was.state);
            self.resize();
            self.quiet = was.quiet;
        }
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn needs(&self) -> Needs {
        // The rate picks the table, so it picks the declaration: samples are
        // never recorded for a meter, at either rate. The clip counts are
        // control buses whatever the level's rate is -- they are a count, and a
        // count is a value.
        //
        // **A meter that reads no bus is fed by nothing**, so it declares no
        // bus: an editor's meter over a file that is not playing reads
        // silence, and a window holding it stops ticking once what the meter
        // showed has fallen ([`Meter::tick`]). Until then it is animated.
        let level: Vec<i32> = if self.bus >= 0 {
            (0..self.channels as i32).map(|i| self.bus + i).collect()
        } else {
            Vec::new()
        };
        let counts: Vec<i32> = self
            .clip
            .filter(|first| *first >= 0)
            .map(|first| (0..self.channels as i32).map(|i| first + i).collect())
            .unwrap_or_default();
        let animated = self.bus < 0 && !self.quiet;
        match self.rate {
            Rate::Audio => Needs {
                levels: level,
                buses: counts,
                animated,
                live: true,
                ..Default::default()
            },
            Rate::Control => Needs {
                buses: level.into_iter().chain(counts).collect(),
                animated,
                live: true,
                ..Default::default()
            },
        }
    }

    fn clone_box(&self) -> Box<dyn Element> {
        Box::new(self.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::seams::BusSource;
    use crate::host::widget::element::Mods;
    use clausters_gui_draw::metrics::Metrics;
    use clausters_gui_draw::rect::Rect;
    use std::collections::HashMap;

    fn props(json: &str) -> Map<String, Value> {
        serde_json::from_str(json).unwrap()
    }

    /// **`zones` is a prop and a `/gui_set`.** Read at build, replaced by a
    /// set that parses, and a set that does not is refused and leaves what
    /// was there.
    #[test]
    fn zones_are_read_and_set() {
        let mut m = from_props(&props(r#"{"rate":"control","min":-1,"max":1,"zones":1}"#));
        assert_eq!(m.zones, Zones::On);
        assert!(m.set("zones", &Value::String(r#"[[0,"meter_mid"]]"#.into())));
        assert!(matches!(m.zones, Zones::Stops(ref s) if s.len() == 1));
        assert!(!m.set("zones", &Value::String("[[0, 7]]".into())));
        assert!(
            matches!(m.zones, Zones::Stops(_)),
            "a refused set keeps the zones"
        );
        assert_eq!(from_props(&props("{}")).zones, Zones::Auto);
    }

    /// **A meter that hangs from its top** shows what is taken away: empty at
    /// zero and with no bus, down from the top by what its bus says, one
    /// colour, no mark, and the channel most is taken from at its foot.
    #[test]
    fn a_reduction_hangs_from_the_top() {
        let mut m = from_props(&props(
            r#"{"bus":-1,"rate":"control","min":-24,"max":0,"origin":"top","channels":2}"#,
        ));
        assert!(matches!(m.axis, MeterAxis::Hanging { .. }));
        assert_eq!(
            (m.axis.origin(), m.axis.fraction(m.axis.rest())),
            (1.0, 1.0)
        );
        assert_eq!(m.axis.fraction(-6.0), 0.75);
        assert!(!m.axis.peaks());
        assert_eq!(
            m.axis.readout(-0.0),
            m.axis.readout(0.0),
            "no sign on a zero"
        );
        assert_eq!(m.axis.readout(-0.01), "0.0");
        assert_eq!(m.axis.readout(-6.25), "-6.3");
        assert!(m.set("min", &Value::from(-12)));
        assert_eq!(m.axis.fraction(-6.0), 0.5, "it hangs still");
        assert!(m.set("origin", &Value::from("bottom")));
        assert!(matches!(m.axis, MeterAxis::Linear { .. }));
    }

    /// A source whose two tables answer differently, so a read that went to the
    /// wrong one is visible rather than plausible.
    struct Buses;

    impl BusSource for Buses {
        fn control(&self, index: usize) -> f32 {
            index as f32 / 10.0
        }

        fn level(&self, bus: i32) -> f32 {
            bus as f32 / 100.0
        }
    }

    /// **A scale wholly below zero rests at its bottom**, not on the number
    /// zero, which is its top: before the first read, and with no bus. It has
    /// no held mark, which is an amplitude's.
    #[test]
    fn a_scale_below_zero_rests_at_its_floor() {
        let mut m = from_props(&props(
            r#"{"bus":3,"rate":"control","scale":"linear","min":-60,"max":0,"hold":0}"#,
        ));
        assert_eq!(m.shown()[0][0], 0, "empty before the first read");
        assert!(!m.axis.peaks());
        tick(&mut m, &Fixed(0.0, -23.0), 1.0 / 30.0);
        assert_eq!(
            m.shown()[0],
            [(37.0f32 / 60.0 * 1024.0).round() as i32, 1024, -1]
        );
        m.set("bus", &Value::from(-1));
        tick(&mut m, &Fixed(0.0, -23.0), 1.0 / 30.0);
        assert_eq!(m.shown()[0][0], 0, "empty with no bus");
        assert!(!m.needs().animated, "and at rest");
        assert_eq!(m.axis.readout(-23.47), "-23.5");
    }

    /// A source answering one fixed level on every bus and one fixed count.
    struct Fixed(f32, f32);

    impl BusSource for Fixed {
        fn control(&self, _index: usize) -> f32 {
            self.1
        }

        fn level(&self, _bus: i32) -> f32 {
            self.0
        }
    }

    fn tick(meter: &mut Meter, source: &dyn BusSource, dt: f64) -> bool {
        let histories = HashMap::new();
        meter.tick(&Live {
            bus: Some(source),
            sample_rate: 48_000.0,
            dt,
            histories: &histories,
        })
    }

    /// **A steady level is a picture already drawn**: the first tick that
    /// reads it moves the column, the next ones do not, and a change moves
    /// it again.
    #[test]
    fn a_tick_moves_only_when_what_the_meter_shows_changes() {
        let mut m = from_props(&props(r#"{"bus":2,"rate":"audio","hold":0}"#));
        assert!(tick(&mut m, &Fixed(0.5, 0.0), 1.0 / 30.0), "the first read");
        assert!(
            !tick(&mut m, &Fixed(0.5, 0.0), 1.0 / 30.0),
            "the same level"
        );
        assert!(tick(&mut m, &Fixed(0.25, 0.0), 1.0 / 30.0), "a new level");
    }

    /// **A meter that reads no bus asks for no bus**: what an editor's meter
    /// does when the file it shows stops. Its source went with the bus, so
    /// there is nothing left to fall and nothing for a tick to read.
    #[test]
    fn a_meter_reading_no_bus_asks_for_nothing() {
        let mut m = from_props(&props(r#"{"bus":4,"rate":"control","channels":2}"#));
        // A control-rate meter reads the control table: the second number.
        tick(&mut m, &Fixed(0.0, 0.9), 1.0 / 30.0);
        assert_eq!(m.needs().buses, vec![4, 5], "a reading meter is fed");
        assert!(!m.needs().animated);
        m.set("bus", &Value::from(-2));
        let needs = m.needs();
        assert!(needs.buses.is_empty() && needs.levels.is_empty());
        assert!(!needs.animated, "the levels went with the source");
        assert!(
            tick(&mut m, &Fixed(0.9, 0.9), 1.0 / 30.0),
            "drawn empty once"
        );
        assert!(!tick(&mut m, &Fixed(0.9, 0.9), 1.0 / 30.0), "then settled");
    }

    /// **A mark still falling keeps the tick of a meter with no bus**, and
    /// lets it go at the floor.
    #[test]
    fn a_falling_mark_animates_until_the_floor() {
        let mut m = from_props(&props(r#"{"bus":-1,"hold":0.1}"#));
        m.state[0].peak.tick(0.9, 0.0, 20.0, 0.1);
        m.quiet = false;
        let mut ticks = 0;
        while m.needs().animated {
            tick(&mut m, &Fixed(0.9, 0.0), 1.0 / 30.0);
            ticks += 1;
            assert!(ticks < 30 * 10, "the mark falls to the floor in seconds");
        }
        assert!(ticks > 30, "it fell rather than vanished: {ticks}");
        assert!(!tick(&mut m, &Fixed(0.9, 0.0), 1.0 / 30.0), "settled");
    }

    #[test]
    fn props_parse_and_default() {
        let m = from_props(&props(
            r#"{"bus":4,"rate":"audio","channels":2,"hold":0.5,"decay":12,
                "clip":30,"ruler":"right","label":"out"}"#,
        ));
        assert_eq!((m.bus, m.rate, m.channels), (4, Rate::Audio, 2));
        assert_eq!((m.hold, m.decay, m.clip), (0.5, 12.0, Some(30)));
        assert_eq!(m.ruler, Some(RulerDir::Left), "stands on the right");
        assert_eq!(m.label.as_deref(), Some("out"));

        let m = from_props(&props("{}"));
        assert_eq!(
            (m.bus, m.rate, m.channels),
            (0, Rate::Audio, 1),
            "a meter watches one audio bus unless told"
        );
        assert_eq!(m.clip, None);
        assert_eq!(m.hold, HOLD);
        assert_eq!(m.decay, clausters_core::analysis::measure::METER_FALL_DB);
    }

    /// **A level is an amplitude**: an audio bus is read in decibels, a control
    /// bus over its range, and `scale` settles it either way.
    #[test]
    fn the_axis_follows_what_the_bus_carries() {
        let db = |json: &str| matches!(from_props(&props(json)).axis, MeterAxis::Decibels { .. });
        assert!(db("{}"), "an audio level is read in decibels");
        assert!(!db(r#"{"rate":"control"}"#), "a control bus carries values");
        assert!(
            !db(r#"{"min":0,"max":2}"#),
            "a range of its own is a range, not a floor"
        );
        assert!(db(r#"{"rate":"control","scale":"db"}"#));
        assert!(!db(r#"{"scale":"linear"}"#));
    }

    /// The floor is the reader's question: the mixing strip, a stated number,
    /// or the dynamic range of the resolution the multitrack is rendered at.
    #[test]
    fn the_floor_is_the_strip_a_number_or_a_resolution() {
        let floor = |json: &str| match from_props(&props(json)).axis {
            MeterAxis::Decibels { floor_db } => floor_db,
            _ => panic!("expected a decibel axis"),
        };
        assert_eq!(
            floor("{}"),
            clausters_core::analysis::measure::METER_FLOOR_DB
        );
        assert_eq!(floor(r#"{"floor_db":-90}"#), -90.0);
        assert!((floor(r#"{"bits":16}"#) + 96.3).abs() < 0.1);
        assert!((floor(r#"{"bits":24}"#) + 144.5).abs() < 0.1);
        assert_eq!(
            floor(r#"{"bits":16,"floor_db":-40}"#),
            -40.0,
            "a stated floor wins over a resolution's"
        );
    }

    /// **A meter set is the meter built**, whichever of the props its axis is
    /// read from comes last.
    #[test]
    fn an_axis_set_is_the_axis_built() {
        let given = [
            ("bits", Value::from(16)),
            ("floor_db", Value::from(-40)),
            ("min", Value::from(0.5)),
            ("max", Value::from(2.0)),
            ("scale", Value::from("linear")),
            ("scale", Value::from("db")),
            ("origin", Value::from("top")),
            ("rate", Value::from("control")),
            ("ruler", Value::from("left")),
        ];
        for (first, a) in &given {
            for (then, b) in &given {
                let mut set = from_props(&Map::new());
                assert!(set.set(first, a) && set.set(then, b), "{first} {then}");
                let mut props = Map::new();
                props.insert(first.to_string(), a.clone());
                props.insert(then.to_string(), b.clone());
                let built = from_props(&props);
                assert_eq!(
                    (format!("{:?}", set.axis), format!("{:?}", set.ruler)),
                    (format!("{:?}", built.axis), format!("{:?}", built.ruler)),
                    "{first} {a}, then {then} {b}"
                );
            }
        }
    }

    #[test]
    fn a_set_lands_on_its_own_key_and_declines_the_rest() {
        let mut m = from_props(&props("{}"));
        assert!(m.set("bus", &Value::from(7)));
        assert!(m.set("rate", &Value::from("control")));
        assert!(m.set("channels", &Value::from(3)));
        assert!(m.set("hold", &Value::from(0.25)));
        assert!(m.set("label", &Value::from("in")));
        assert_eq!(
            (m.bus, m.rate, m.channels, m.hold),
            (7, Rate::Control, 3, 0.25)
        );
        assert_eq!(m.state.len(), 3, "a column per channel, with its own mark");
        assert!(!m.set("nonesuch", &Value::from(1)));
    }

    /// A live `floor_db` moves the floor and leaves the axis a decibel axis;
    /// a live `min` makes it a plain range. The three props are read together,
    /// so one arriving alone is read against what the others now are.
    #[test]
    fn the_axis_can_be_set_live() {
        let mut m = from_props(&props("{}"));
        assert!(m.set("floor_db", &Value::from(-96.0)));
        assert!(matches!(m.axis, MeterAxis::Decibels { floor_db } if floor_db == -96.0));
        assert!(m.set("scale", &Value::from("linear")));
        assert!(matches!(m.axis, MeterAxis::Linear { min: 0.0, max: 1.0 }));
        assert!(m.set("max", &Value::from(4.0)));
        assert!(matches!(m.axis, MeterAxis::Linear { max, .. } if max == 4.0));
    }

    /// The declaration *is* the rate: a control-rate meter asks for its buses
    /// to be streamed, an audio-rate one asks for published levels, and neither
    /// ever asks the server to record samples. A clip count is a control bus at
    /// either rate -- it is a count, and a count is a value.
    #[test]
    fn the_rate_picks_what_is_declared() {
        let control = from_props(&props(r#"{"bus":3,"rate":"control","channels":2}"#)).needs();
        assert_eq!(control.buses, vec![3, 4]);
        assert!(control.levels.is_empty() && control.taps.is_empty());

        let audio = from_props(&props(r#"{"bus":3,"channels":2,"clip":20}"#)).needs();
        assert_eq!(audio.levels, vec![3, 4]);
        assert_eq!(audio.buses, vec![20, 21]);
        assert!(audio.taps.is_empty());
    }

    /// And the rate picks the table the *tick* reads, which is the same
    /// question asked of the source instead of of a collector.
    #[test]
    fn the_rate_picks_the_table_read() {
        let read = |json: &str| {
            let mut m = from_props(&props(json));
            tick(&mut m, &Buses, 0.0);
            m.state[0].level
        };
        assert_eq!(read(r#"{"bus":5,"rate":"control"}"#), 0.5);
        assert_eq!(read(r#"{"bus":5}"#), 0.05);
    }

    #[test]
    fn changing_the_bus_clears_the_previous_sources_levels_and_marks() {
        let mut m = from_props(&props(r#"{"bus":5,"channels":6}"#));
        tick(&mut m, &Fixed(1.2, 0.0), 0.1);
        assert!(m.set("bus", &Value::from(5)));
        assert!(
            m.reads()
                .iter()
                .all(|ch| ch.level > 0.0 && ch.clipped.is_some())
        );
        assert!(m.set("bus", &Value::from(-1)));
        assert!(m.set("channels", &Value::from(1)));
        assert_eq!(m.reads().len(), 1);
        for ch in m.reads() {
            assert_eq!(ch.level, 0.0);
            assert_eq!(ch.mark, 0.0);
            assert!(ch.clipped.is_none());
        }
        assert!(m.set("bus", &Value::from(5)));
        assert!(m.set("channels", &Value::from(6)));
        assert_eq!(m.reads().len(), 6);
        assert!(m.reads().iter().all(|ch| ch.level == 0.0 && ch.mark == 0.0));
        tick(&mut m, &Fixed(0.5, 0.0), 0.1);
        assert!(m.reads().iter().all(|ch| ch.level == 0.5 && ch.mark == 0.5));
    }

    /// The mark holds where the level was, then falls at the declared rate --
    /// the half of a meter that waits to be read.
    #[test]
    fn the_mark_holds_and_then_falls() {
        let mut m = from_props(&props(r#"{"hold":1.0,"decay":20}"#));
        tick(&mut m, &Fixed(0.5, 0.0), 0.0);
        assert_eq!(m.state[0].peak.level(), 0.5, "the attack is instantaneous");
        tick(&mut m, &Fixed(0.0, 0.0), 0.5);
        assert_eq!(m.state[0].peak.level(), 0.5, "still held");
        tick(&mut m, &Fixed(0.0, 0.0), 1.0);
        let fallen = m.state[0].peak.level();
        assert!(fallen < 0.5 && fallen > 0.0, "and then falls: {fallen}");
        // A hold of zero is a meter with no mark at all, rather than a mark
        // sitting on the column it is read against.
        let mut none = from_props(&props(r#"{"hold":0}"#));
        tick(&mut none, &Fixed(0.5, 0.0), 0.0);
        assert_eq!(none.reads()[0].mark, 0.0);
    }

    /// The lamp stays lit after the over has passed, and a click is what puts
    /// it out.
    #[test]
    fn the_lamp_latches_and_a_click_clears_it() {
        let mut m = from_props(&props("{}"));
        tick(&mut m, &Fixed(0.5, 0.0), 0.1);
        assert!(m.reads()[0].clipped.is_none());
        tick(&mut m, &Fixed(1.2, 0.0), 0.1);
        tick(&mut m, &Fixed(0.1, 0.0), 0.1);
        let read = m.reads()[0];
        assert!(read.clipped.is_some(), "the over is over; the lamp is not");
        assert!(
            (read.clipped.unwrap() - 1.2).abs() < 1e-6,
            "and by how much"
        );
        let metrics = Metrics::default();
        let input = Input {
            metrics: &metrics,
            indent: 0.0,
            rect: Rect::new(0.0, 0.0, 40.0, 120.0),
            scale: 1.0,
            mods: Mods::default(),
            viewport: (400.0, 300.0),
            clicks: 1,
            time: None,
            header: None,
        };
        let Claim::Take(take) = m.press((0.0, 0.0), &input) else {
            panic!("a press on a meter is its own");
        };
        assert!(m.reads()[0].clipped.is_none());
        // and whatever else shows that bus puts its own out
        let mut beside = from_props(&props("{}"));
        let mut other = from_props(&props(r#"{"bus":4}"#));
        for meter in [&mut beside, &mut other] {
            tick(meter, &Fixed(1.2, 0.0), 0.1);
        }
        let metered = take.lamps_out.expect("the bus it reads");
        assert!(beside.lamps_out(metered) && beside.reads()[0].clipped.is_none());
        assert!(!other.lamps_out(metered) && other.reads()[0].clipped.is_some());
    }

    /// **The lamps of a meter that names its source are the source's**: they
    /// stay while it reads no bus, which is an editor's meter once its file
    /// stops, and go with another source or a pass that begins.
    #[test]
    fn a_source_s_lamps_outlive_the_bus() {
        let mut m = from_props(&props(r#"{"bus":5,"source":"7"}"#));
        tick(&mut m, &Fixed(1.2, 0.0), 0.1);
        assert!(m.set("bus", &Value::from(-1)));
        assert!(m.set("source", &Value::from(7)), "a number is its name");
        tick(&mut m, &Fixed(1.2, 0.0), 0.1);
        let read = m.reads()[0];
        assert_eq!(read.level, 0.0, "the level is the bus's");
        assert!(read.clipped.is_some());
        assert!(m.set("source", &Value::from(8)));
        assert!(m.reads()[0].clipped.is_none(), "another file's meter");
        assert!(m.set("bus", &Value::from(5)));
        tick(&mut m, &Fixed(1.2, 0.0), 0.1);
        m.pass_began();
        assert!(m.reads()[0].clipped.is_none());
    }

    /// **A meter is thin**: it asks for its columns and its ladder and nothing
    /// else, and stays elastic on the height. A wider one is asked for with
    /// `w`, which is the placement prop every widget has.
    #[test]
    fn a_meter_asks_for_a_narrow_column_and_no_height() {
        let m = Metrics::default();
        let one = from_props(&props(r#"{"ruler":false,"readout":false}"#)).natural(&m, 1.0);
        let two =
            from_props(&props(r#"{"channels":2,"ruler":false,"readout":false}"#)).natural(&m, 1.0);
        let (Some(one_w), Some(two_w)) = (one.0, two.0) else {
            panic!("a meter states its width");
        };
        assert!(
            one.1.is_none() && two.1.is_none(),
            "the height is the cell's"
        );
        assert!(one_w < m.header_w, "narrower than a name: {one_w}");
        assert!(two_w > one_w, "a second channel is a second column");
        let ruled = from_props(&props(r#"{"readout":false}"#))
            .natural(&m, 1.0)
            .0
            .unwrap();
        assert!(ruled > one_w, "the ladder asks for its strip too");
    }

    /// **A window's scale widens a meter once.** The size table it is asked
    /// with is already at that scale, so its width is the one those roles give
    /// and the scale handed beside them adds nothing: two columns and their
    /// ladder at 133 % are not a third wider than their own table says.
    #[test]
    fn a_scaled_meter_is_as_wide_as_its_own_table_says() {
        for scale in [1.0, 4.0 / 3.0, 1.5, 2.0] {
            let m = Metrics::default().at(scale);
            let bare = from_props(&props(r#"{"channels":2,"scale":"db"}"#));
            let column = m.meter_w;
            assert_eq!(
                bare.natural(&m, scale).0.unwrap(),
                (2.0 * column + m.divider_w + m.ruler_w + 2.0 * m.pad).round(),
                "at {scale}"
            );
            let read = from_props(&props(
                r#"{"rate":"control","scale":"linear","min":-60,"max":0,"reading":true}"#,
            ));
            assert_eq!(read.natural(&m, scale), read.natural(&m, 1.0), "at {scale}");
        }
    }

    /// **The reading fits under the columns it is written under**, where it
    /// is asked for: a stereo meter at its natural width, ladder and all,
    /// leaves the columns the width of its widest reading, so the number is
    /// not cut to `-...`. Unasked, the meter is its thin columns and its
    /// ladder: the lamps' numbers shrink to fit them and set no width.
    #[test]
    fn a_meter_is_as_wide_as_its_reading() {
        let m = Metrics::default();
        let bare = from_props(&props(r#"{"channels":2,"scale":"db"}"#));
        assert!(!bare.reading, "off unless asked for");
        let column = m.meter_w;
        assert_eq!(
            bare.natural(&m, 1.0).0.unwrap(),
            clausters_gui_draw::metrics::snap_px(
                2.0 * column + m.divider_w + m.ruler_w + 2.0 * m.pad,
                1.0
            ),
            "two columns and the ladder"
        );
        let meter = from_props(&props(r#"{"channels":2,"scale":"db","reading":true}"#));
        let width = meter.natural(&m, 1.0).0.unwrap();
        let widest = meter
            .axis
            .widest_readouts()
            .iter()
            .map(|t| width_in(Family::Figures, t, m.caption_scale))
            .fold(0.0, f32::max);
        // What the drawing leaves the columns at that width: the body, less
        // the ladder's strip.
        let body = crate::host::graphics::controls::body_rect(
            clausters_gui_draw::rect::Rect::new(0.0, 0.0, width, 300.0),
            false,
            &m,
        );
        let MeterAxis::Decibels { floor_db } = meter.axis else {
            panic!("a decibel meter");
        };
        let strip = meters::ladder(floor_db, crate::host::widget::RulerDir::Right).thickness(&m);
        assert!(
            body.w - strip >= widest,
            "columns of {} hold a reading of {widest}",
            body.w - strip
        );
        // a reading past its scale, in any digits, over the two scales a
        // loudness is read on
        for scale in [r#""min":-60,"max":0"#, r#""min":0,"max":20"#] {
            let json = format!(r#"{{"rate":"control","reading":true,{scale}}}"#);
            let meter = from_props(&props(&json));
            let rect = Rect::new(0.0, 0.0, meter.natural(&m, 1.0).0.unwrap(), 300.0);
            let room = crate::host::graphics::controls::body_rect(rect, false, &m).w;
            let low = if scale.contains("-60") { -700 } else { 0 };
            for tenths in low..=700 + low {
                let text = meter.axis.readout(tenths as f32 / 10.0);
                let wide = width_in(Family::Figures, &text, m.caption_scale);
                assert!(wide <= room, "{text} in {room} over {scale}");
            }
        }
    }

    /// **A meter writes no figure before it has read**: what its columns rest
    /// at is the scale's bottom, and nothing its bus held.
    #[test]
    fn a_meter_writes_no_figure_before_it_has_read() {
        let mut meter = from_props(&props(
            r#"{"rate":"control","bus":3,"reading":true,"min":-60,"max":0}"#,
        ));
        let theme = clausters_gui_draw::theme::Theme::default();
        let drawn = |meter: &Meter| {
            let mut mesh = clausters_gui_draw::paint::Mesh::new();
            let m = Metrics::default();
            let mut d = Draw::new(&mut mesh, &m, &theme);
            meter.paint(&mut d, Rect::new(0.0, 0.0, 60.0, 300.0));
            mesh.vertex_count()
        };
        let before = drawn(&meter);
        tick(&mut meter, &Fixed(0.0, -60.0), 1.0 / 30.0);
        assert!(drawn(&meter) > before, "the figure, once it is read");
    }

    /// The numbers are a prop: a strip of meters in a header carries no ladder
    /// and no figures, which is a meter and not a degraded one.
    #[test]
    fn the_lamps_number_can_be_turned_off() {
        assert!(from_props(&props("{}")).readout, "on unless told");
        let mut m = from_props(&props(r#"{"readout":false}"#));
        assert!(!m.readout);
        assert!(m.set("readout", &Value::from(1)));
        assert!(m.readout);
        assert!(!m.set("readout", &Value::from("yes")), "a flag is a flag");
    }

    /// **A meter reads the sample peak unless told otherwise**, and a true peak
    /// is read against -1 dBTP: a level of -0.5 dBTP lights the lamp that a
    /// sample reading of the same number would leave dark.
    #[test]
    fn a_true_peak_meter_lights_at_minus_one_dbtp() {
        let near = clausters_core::analysis::measure::amplitude_of_db(-0.5);
        assert_eq!(
            from_props(&props("{}")).peak,
            Peak::Sample,
            "sample by default"
        );

        // At control rate the level is the control bus's value, which is the
        // second field of the fixed source.
        let mut sample = from_props(&props(r#"{"rate":"control","scale":"db"}"#));
        tick(&mut sample, &Fixed(0.0, near), 0.1);
        assert!(sample.reads().iter().all(|c| c.clipped.is_none()));

        let mut truth = from_props(&props(r#"{"rate":"control","scale":"db","peak":"true"}"#));
        tick(&mut truth, &Fixed(0.0, near), 0.1);
        assert!(
            truth.reads()[0].clipped.is_some(),
            "over the true-peak ceiling"
        );
    }

    /// **An audio meter is a sample meter whatever it is told**, because the
    /// level the engine publishes is the largest sample and nothing else.
    #[test]
    fn an_audio_meter_cannot_be_told_it_reads_a_true_peak() {
        let near = clausters_core::analysis::measure::amplitude_of_db(-0.5);
        let mut m = from_props(&props(r#"{"peak":"true"}"#));
        assert!(!m.reads_true_peak());
        tick(&mut m, &Fixed(near, 0.0), 0.1);
        assert!(m.reads()[0].clipped.is_none());
        assert!(m.set("peak", &Value::from("sample")));
        assert!(
            !m.set("peak", &Value::from("loud")),
            "an unknown word is declined"
        );
    }

    /// With a counting bus the lamp follows the count and not the level, which
    /// is what makes a **run** at full scale distinguishable from a sample that
    /// merely touched it.
    #[test]
    fn a_counting_bus_is_what_lights_it() {
        let mut m = from_props(&props(r#"{"clip":9}"#));
        // A level at full scale with the count standing still lights nothing.
        tick(&mut m, &Fixed(1.0, 4.0), 0.1);
        tick(&mut m, &Fixed(1.0, 4.0), 0.1);
        assert!(m.reads()[0].clipped.is_none());
        tick(&mut m, &Fixed(0.3, 5.0), 0.1);
        assert!(m.reads()[0].clipped.is_some(), "the count moved");
        // And a count that starts again is a new pass, which clears it.
        tick(&mut m, &Fixed(0.3, 0.0), 0.1);
        assert!(m.reads()[0].clipped.is_none());
    }

    /// **A meter that is a figure** is one line of control, and a meter with
    /// columns gives up their width before its ladder.
    #[test]
    fn a_figure_is_a_line_and_columns_shrink() {
        let m = Metrics::default();
        let figure = from_props(&props(
            r#"{"view":"figure","label":"LRA","rate":"control","min":0,"max":20}"#,
        ));
        assert!(figure.figure);
        assert_eq!(figure.natural(&m, 1.0).1, Some(m.control_h));
        assert_eq!(figure.floor(&m, 1.0), figure.natural(&m, 1.0));
        let columns = from_props(&props(r#"{"channels":2}"#));
        let (least, wants) = (columns.floor(&m, 1.0).0, columns.natural(&m, 1.0).0);
        assert!(least < wants, "{least:?} {wants:?}");
        let ladder = columns.axis.ladder(columns.ruler.unwrap()).thickness(&m);
        assert!(least.unwrap() > ladder + m.header_meter_w);
    }
}
