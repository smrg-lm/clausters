//! **The standard verbs over the boxes held**: each one the document's
//! (`clausters_document::multitrack::regions`) over the regions the hand
//! holds, with what the window knows -- the position cursor, the time range,
//! the grid, the nudge value, the policies, the sources' widths and time
//! stamps, and for the verbs that read samples the peaks the window already
//! has of each take ([`clausters_core::analysis::envelope`]). One edit each,
//! which one undo puts back.

use clausters_core::analysis::envelope::Envelope;
use clausters_core::analysis::statistics::amplitude;
use clausters_document::multitrack::area::Policies;
use clausters_document::multitrack::behaviour::Facet;
use clausters_document::multitrack::regions::{self, Edge, Kin};
use clausters_document::multitrack::{Content, Lock, RealTimeStretch, Region, Timebase};
use clausters_document::timebase::Second;
use clausters_document::{NodeId, SourceId};
use clausters_editing::conversation::Correction;

use super::{MultitrackEditor, Outcome};

/// The verbs that find what they do in the samples, off the takes' peaks.
pub const MEASURING_VERBS: &[&str] = &["split_transients", "strip_silence", "normalize"];

/// **The verbs over the boxes held**, by name: what a menu, a key and a
/// client's member call. `repeat` and `strip_silence` ask their numbers in a
/// form first.
pub const VERBS: &[&str] = &[
    "nudge_earlier",
    "nudge_later",
    "spot",
    "spot_stamp",
    "duplicate",
    "repeat",
    "fill",
    "mute_regions",
    "lock_position",
    "lock_length",
    "lock_all",
    "unlock",
    "trim_to_range",
    "trim_start",
    "trim_end",
    "slip_earlier",
    "slip_later",
    "align_start",
    "align_end",
    "align_snap",
    "snap_point",
    "split_grid",
    "split_transients",
    "strip_silence",
    "fade_in_equal_power",
    "fade_in_linear",
    "fade_in_s_curve",
    "fade_in_squared",
    "fade_in_cubed",
    "fade_out_equal_power",
    "fade_out_linear",
    "fade_out_s_curve",
    "fade_out_squared",
    "fade_out_cubed",
    "reverse",
    "keep_pitch",
    "keep_formants",
    "channels_normal",
    "channels_swap",
    "channels_mono",
    "channels_left",
    "channels_right",
    "polarity",
    super::recording::REGION_MIDI_OUTPUT,
    "normalize",
    "paste_attributes",
    "propagate",
    "replace_source",
    "replace_source_all",
    "group",
    "ungroup",
    "regroup",
    "link",
    "unique",
    "timebase_time",
    "timebase_beats",
    "timebase_stretched",
];

/// The reason a quantize gives when the window has no grid.
pub const NO_GRID: &str = "this multitrack has no grid to quantize to";

/// Whether `tag` is a verb over regions: one of [`VERBS`]; a script's
/// `nudge`, `slip` and `align`, which name their distance or edge,
/// `stretch` and `transpose`, which name their factor and their semitones
/// (a hand stretches by an edge and transposes in the inspector), and
/// `fade_shape`, which names its fade, a shape and a curvature; or
/// `quantize`, the host's verb (Q) its multitrack hands to its owner.
pub fn is_verb(tag: &str) -> bool {
    VERBS.contains(&tag)
        || matches!(
            tag,
            "nudge" | "slip" | "align" | "stretch" | "transpose" | "fade_shape" | "quantize"
        )
        || real_time_stretch_of(tag).is_some()
}

/// **How a box kept at its pitch is read while the multitrack plays**, by
/// its verbs: the phase vocoder's real-time variant, or WSOLA, the simpler
/// algorithm. The multitrack's own default, so each is an edit.
pub const REAL_TIME_STRETCHES: [(&str, RealTimeStretch); 2] = [
    ("stretch_vocoder", RealTimeStretch::Vocoder),
    ("stretch_wsola", RealTimeStretch::Wsola),
];

/// The real-time stretch `tag` chooses, if it is one of its verbs.
pub fn real_time_stretch_of(tag: &str) -> Option<RealTimeStretch> {
    REAL_TIME_STRETCHES
        .iter()
        .find(|(v, _)| *v == tag)
        .map(|(_, s)| *s)
}

/// **What a verb over regions is handed by a script**, beside its name: the
/// numbers the window would otherwise ask or read from what it shows.
#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct Args {
    /// The regions to act on; the boxes held when none are named.
    #[serde(default)]
    pub regions: Option<Vec<u64>>,
    /// Seconds: a nudge's or a slip's distance (signed), a spot's or an
    /// align's instant.
    #[serde(default)]
    pub at: Option<f64>,
    /// A repeat's count.
    #[serde(default)]
    pub times: Option<usize>,
    /// Whether a repeat's copies are linked.
    #[serde(default)]
    pub linked: bool,
    /// A strip of silence's threshold, in decibels.
    #[serde(default)]
    pub threshold: Option<f64>,
    /// A strip of silence's shortest silence, in seconds.
    #[serde(default)]
    pub shortest: Option<f64>,
    /// A strip of silence's pad, in seconds, kept at each edge of what stays.
    #[serde(default)]
    pub pad: Option<f64>,
    /// A normalize's target peak, in decibels.
    #[serde(default)]
    pub target: Option<f64>,
    /// A polarity's channel; every channel when none.
    #[serde(default)]
    pub channel: Option<usize>,
    /// The MIDI output of boxes of notes, by name; none or `""` for their
    /// track's.
    #[serde(default)]
    pub output: Option<String>,
    /// The facets paste attributes and propagate write.
    #[serde(default)]
    pub facets: Option<Vec<String>>,
    /// Propagate's kin: `"source"` or `"name"`.
    #[serde(default)]
    pub kin: Option<String>,
    /// The source a replacement reads.
    #[serde(default)]
    pub source: Option<u64>,
    /// An align's edge, `"start"`, `"end"` or `"snap"`, for the `align` verb;
    /// a fade's, `"in"` or `"out"`, for `fade_shape`.
    #[serde(default)]
    pub edge: Option<String>,
    /// A fade's shape, by the name an envelope's segment has.
    #[serde(default)]
    pub shape: Option<String>,
    /// A fade's curvature, which its `"curve"` shape reads.
    #[serde(default)]
    pub curve: Option<f64>,
    /// A stretch's factor: how many times as long.
    #[serde(default)]
    pub factor: Option<f64>,
    /// A transposition, in semitones.
    #[serde(default)]
    pub semitones: Option<f64>,
    /// Whether the pitch or the formants are kept; a toggle when none.
    #[serde(default)]
    pub on: Option<bool>,
}

/// A strip of silence's threshold when none is said, in decibels.
pub const SILENCE_THRESHOLD: f64 = -48.0;
/// Its shortest silence, in seconds.
pub const SILENCE_SHORTEST: f64 = 0.1;
/// Its pad, in seconds.
pub const SILENCE_PAD: f64 = 0.01;
/// A normalize's target when none is said, in decibels: full scale.
pub const NORMALIZE_TARGET: f64 = 0.0;
/// How far an onset rises over what was before it, in decibels.
const ONSET_RISE: f32 = 9.0;
/// The quietest an onset is, in decibels.
const ONSET_FLOOR: f64 = -40.0;
/// The closest two onsets are, in seconds.
const ONSET_GAP: f64 = 0.05;
/// The facets the window's paste attributes and propagate write: the
/// clip's strip and edges and curves, never what it reads or where it is.
const ATTRIBUTES: [Facet; 3] = [Facet::Level, Facet::Edges, Facet::Curves];

impl MultitrackEditor {
    /// **The nudge value** the window states, in seconds: `0` for one step
    /// of its grid.
    #[must_use]
    pub fn nudge_value(&self) -> f64 {
        self.nudge.unwrap_or(0.0)
    }

    /// **States the nudge value**, in seconds; `0` (or less) is one step of
    /// the grid.
    pub fn set_nudge(&mut self, seconds: f64) {
        self.nudge = (seconds > 0.0).then_some(seconds);
    }

    /// **A verb over the boxes held**, from the window or a script: `None`
    /// for a tag that is none of them.
    pub(super) fn region_verb(
        &mut self,
        widget: i64,
        tag: &str,
        args: &Args,
        out: &mut Outcome,
    ) -> Option<(Option<String>, Vec<Correction>)> {
        if !is_verb(tag) {
            return None;
        }
        let ids: Vec<NodeId> = match &args.regions {
            Some(named) => named.iter().copied().map(NodeId).collect(),
            None => self.held.clone(),
        };
        // the copies a verb makes, which are what the hand holds after it
        let mut copies = Vec::new();
        let done = match self.copies(tag, &ids, args) {
            Some(made) => made.map(|(made, label)| {
                copies = made.regions;
                (made.intents, label)
            }),
            None => self.region_edits(tag, &ids, args),
        };
        Some(match done {
            // **a verb that changes nothing says so**, as a refusal does: a
            // menu entry that silently does nothing reads as broken
            Ok((intents, label)) if intents.is_empty() => {
                (Some(format!("{label}: nothing changes")), Vec::new())
            }
            Ok((intents, label)) => {
                let payloads = intents
                    .iter()
                    .map(|i| serde_json::to_value(i).unwrap_or_default())
                    .collect();
                let (reason, mut corrections) = self.edited(payloads, label.into(), out);
                if tag == "ungroup" {
                    self.ungrouped = ids;
                }
                // a script that names its regions leaves the hand's hold as
                // it is
                if reason.is_none() && args.regions.is_none() && !copies.is_empty() {
                    corrections.extend(self.fields_of(|editor| editor.held = copies));
                    self.of_made.extend(self.holds_told());
                }
                (reason, corrections)
            }
            Err(why) => (Some(why), self.resync(widget)),
        })
    }

    /// **The verbs that copy the boxes held**, and the words the entry of each
    /// has: `None` for a verb that copies none.
    fn copies(
        &self,
        tag: &str,
        ids: &[NodeId],
        args: &Args,
    ) -> Option<Result<(regions::Copies, &'static str), String>> {
        let multitrack = self.multitrack();
        let m = &*multitrack;
        let repeat = |times, linked| regions::repeat(m, ids, times, linked, &self.policies);
        Some(match tag {
            "duplicate" => repeat(1, false).map(|made| (made, "duplicate")),
            "repeat" => {
                repeat(args.times.unwrap_or(1).max(1), args.linked).map(|made| (made, "repeat"))
            }
            "fill" => match self.range {
                Some((_, end)) => regions::fill(m, ids, Second(end), &self.policies)
                    .map(|made| (made, "fill the range")),
                None => Err("no time range is selected to fill".into()),
            },
            _ => return None,
        })
    }

    /// The edits a verb makes, and the words its entry in the history has.
    fn region_edits(
        &self,
        tag: &str,
        ids: &[NodeId],
        args: &Args,
    ) -> Result<
        (
            Vec<clausters_document::multitrack::edit::MultitrackIntent>,
            &'static str,
        ),
        String,
    > {
        let multitrack = self.multitrack().clone();
        let m = &multitrack;
        let policies: Policies = self.policies;
        // the instant a script names, or the position cursor, which a window
        // always has
        let cursor = Second(args.at.unwrap_or(self.cursor()));
        let width = |source: SourceId| self.take(source).map(|t| t.channels as usize);
        Ok(match tag {
            "nudge" | "nudge_earlier" | "nudge_later" => {
                let by = match (tag, args.at) {
                    ("nudge", Some(by)) => by,
                    _ => {
                        let step = self.nudge_step(m, ids);
                        if tag == "nudge_earlier" { -step } else { step }
                    }
                };
                (regions::nudge(m, ids, by, &policies)?, "nudge")
            }
            "spot" => (regions::spot(m, ids, cursor, &policies)?, "spot"),
            "spot_stamp" => {
                let stamp = |source: SourceId| self.stamp(source);
                (
                    regions::spot_stamped(m, ids, &stamp, &policies)?,
                    "spot to the original time",
                )
            }
            "mute_regions" => (regions::mute(m, ids, None)?, "mute"),
            "lock_position" => (
                regions::lock(
                    m,
                    ids,
                    Lock {
                        position: true,
                        ..Lock::OPEN
                    },
                )?,
                "lock the position",
            ),
            "lock_length" => (
                regions::lock(
                    m,
                    ids,
                    Lock {
                        length: true,
                        ..Lock::OPEN
                    },
                )?,
                "lock the length",
            ),
            "lock_all" => (regions::lock(m, ids, Lock::ALL)?, "lock"),
            "unlock" => (regions::lock(m, ids, Lock::OPEN)?, "unlock"),
            "trim_to_range" => {
                let (start, end) = self.range.ok_or("no time range is selected")?;
                (
                    regions::trim_to(m, ids, Some(Second(start)), Some(Second(end)), &policies)?,
                    "trim to the range",
                )
            }
            "trim_start" => (
                regions::trim_to(m, ids, Some(cursor), None, &policies)?,
                "trim the start",
            ),
            "trim_end" => (
                regions::trim_to(m, ids, None, Some(cursor), &policies)?,
                "trim the end",
            ),
            "slip" | "slip_earlier" | "slip_later" => {
                let by = match (tag, args.at) {
                    ("slip", Some(by)) => by,
                    _ => {
                        let step = self.nudge_step(m, ids);
                        if tag == "slip_earlier" { -step } else { step }
                    }
                };
                (regions::slip(m, ids, by)?, "slip the content")
            }
            "align" | "align_start" | "align_end" | "align_snap" => {
                let edge = match tag {
                    "align_start" => Edge::Start,
                    "align_end" => Edge::End,
                    "align_snap" => Edge::Snap,
                    _ => Edge::named(args.edge.as_deref().unwrap_or("start"))?,
                };
                (regions::align(m, ids, edge, cursor, &policies)?, "align")
            }
            "snap_point" => {
                let first = *ids.first().ok_or("no box is held")?;
                (regions::snap_point(m, first, cursor)?, "set the snap point")
            }
            "quantize" => {
                if self.grid <= 0.0 {
                    return Err(NO_GRID.into());
                }
                let tempo = clausters_editing::multitrack::tempo_map(m);
                let bars = clausters_editing::multitrack::bars(m);
                let lines = crate::grid::of(self.grid, &bars);
                let grid = |secs: f64| lines.snap_secs(&tempo, secs);
                let moved = regions::quantize(m, ids, &grid, &policies)?;
                if moved.is_empty() {
                    return Err("these boxes are already on the grid".into());
                }
                (moved, "quantize")
            }
            "split_grid" => {
                let instants = self.grid_lines(m, ids);
                (regions::split_at(m, ids, &instants)?, "split at the grid")
            }
            "split_transients" => {
                let instants = self.onsets(m, ids)?;
                (
                    regions::split_at(m, ids, &instants)?,
                    "split at the transients",
                )
            }
            "strip_silence" => {
                let threshold = amplitude(args.threshold.unwrap_or(SILENCE_THRESHOLD)) as f32;
                let shortest = args.shortest.unwrap_or(SILENCE_SHORTEST);
                let pad = args.pad.unwrap_or(SILENCE_PAD);
                let silent = |id: NodeId| self.silences(m, id, threshold, shortest);
                (regions::strip(m, ids, &silent, pad)?, "strip silence")
            }
            "reverse" => {
                if ids.iter().any(|id| self.is_notes(*id)) {
                    return Err("a box of notes is not read backwards".into());
                }
                (regions::reverse(m, ids)?, "reverse")
            }
            "fade_shape" => {
                use clausters_core::math::envshape::{SHAPE_HOLD, SHAPE_STEP, shape_name};
                let rise = match args.edge.as_deref() {
                    Some("in") => true,
                    Some("out") => false,
                    _ => return Err("a fade's shape names its fade, in or out".into()),
                };
                let named = args.shape.as_deref().ok_or("a fade's shape is named")?;
                let shape = (SHAPE_STEP..=SHAPE_HOLD)
                    .find(|n| shape_name(*n) == named)
                    .ok_or_else(|| format!("no shape is called {named:?}"))?;
                let curve = args.curve.unwrap_or(0.0);
                (
                    regions::shape_fade(m, ids, rise, shape, curve)?,
                    "shape the fade",
                )
            }
            _ if let Some((rise, shape)) = clausters_editing::multitrack::fade_shape_of(tag) => (
                regions::shape_fade(m, ids, rise, shape, 0.0)?,
                "shape the fade",
            ),
            "stretch" | "transpose" | "keep_pitch" | "keep_formants"
                if ids.iter().any(|id| self.is_notes(*id)) =>
            {
                return Err("a box of notes has no pitch of its own to keep".into());
            }
            "stretch" => {
                let factor = args.factor.ok_or("a stretch names its factor")?;
                (regions::stretch(m, ids, factor, &policies)?, "stretch")
            }
            "transpose" => {
                let semitones = args
                    .semitones
                    .ok_or("a transposition names its semitones")?;
                (regions::transpose(m, ids, semitones)?, "transpose")
            }
            "keep_pitch" => (regions::keep_pitch(m, ids, args.on)?, "keep the pitch"),
            "keep_formants" => (
                regions::keep_formants(m, ids, args.on)?,
                "keep the formants",
            ),
            "channels_normal" | "channels_swap" | "channels_mono" | "channels_left"
            | "channels_right" => {
                let mode = &tag["channels_".len()..];
                (regions::channels(m, ids, mode, &width)?, "channels")
            }
            "polarity" => (
                regions::polarity(m, ids, args.channel, &width)?,
                "invert the polarity",
            ),
            super::recording::REGION_MIDI_OUTPUT => {
                if !ids.iter().all(|id| self.is_notes(*id)) {
                    return Err("a box of audio plays no notes".into());
                }
                let port = args.output.as_deref().filter(|name| !name.is_empty());
                (
                    regions::midi_output(m, ids, port)?,
                    "set a box's MIDI output",
                )
            }
            "normalize" => {
                let target = amplitude(args.target.unwrap_or(NORMALIZE_TARGET));
                let peak = |id: NodeId| self.peak(m, id);
                (regions::normalize(m, ids, &peak, target)?, "normalize")
            }
            "paste_attributes" => {
                let from = self.copied_region().ok_or("the clipboard holds no box")?;
                let facets = facets(args.facets.as_deref())?;
                (
                    regions::paste_attributes(m, ids, &from, &facets)?,
                    "paste attributes",
                )
            }
            "propagate" => {
                let first = *ids.first().ok_or("no box is held")?;
                let facets = facets(args.facets.as_deref())?;
                let kin = match args.kin.as_deref() {
                    None | Some("source") => Kin::Source,
                    Some("name") => Kin::Name,
                    Some(other) => return Err(format!("no region is kin by {other:?}")),
                };
                (regions::propagate(m, first, &facets, kin)?, "propagate")
            }
            "replace_source" | "replace_source_all" => {
                let source = args
                    .source
                    .map(SourceId)
                    .or_else(|| self.chosen.first().copied())
                    .ok_or("no source is chosen in the list to read instead")?;
                let take = self.take(source).ok_or("the source chosen is no take")?;
                let reference = self
                    .source_ref(source)
                    .ok_or("the source chosen is not the multitrack's")?;
                let duration = take.frames as f64 / take.rate.max(1.0);
                (
                    regions::replace_source(
                        m,
                        ids,
                        &reference,
                        duration,
                        tag == "replace_source_all",
                    )?,
                    "replace the source",
                )
            }
            "group" => (regions::group(m, ids)?.0, "group"),
            "ungroup" => (regions::ungroup(m, ids)?, "ungroup"),
            "regroup" => {
                if self.ungrouped.is_empty() {
                    return Err("no group was undone to make again".into());
                }
                (regions::group(m, &self.ungrouped)?.0, "regroup")
            }
            "link" => (regions::link(m, ids)?, "link the copies"),
            "unique" => (regions::unique(m, ids)?, "make unique"),
            "timebase_time" => (
                regions::timebase(m, ids, Some(Timebase::Time))?,
                "fix in time",
            ),
            "timebase_beats" => (
                regions::timebase(m, ids, Some(Timebase::Beats))?,
                "fix on the beats",
            ),
            "timebase_stretched" => (
                regions::timebase(m, ids, Some(Timebase::BeatsStretched))?,
                "fix on the beats, stretched",
            ),
            _ => return Err(format!("no verb over regions is called {tag}")),
        })
    }

    /// **The nudge value**, in seconds: what the window states, or one step
    /// of its grid where the earliest of `ids` is, read through the tempo map
    /// -- the field's default, the nudge linked to the grid.
    fn nudge_step(&self, m: &clausters_document::multitrack::Multitrack, ids: &[NodeId]) -> f64 {
        if let Some(nudge) = self.nudge.filter(|n| *n > 0.0) {
            return nudge;
        }
        let at = ids
            .iter()
            .filter_map(|id| m.locate(*id))
            .map(|(_, _, r)| r.position.get())
            .fold(f64::INFINITY, f64::min);
        let at = if at.is_finite() { at } else { 0.0 };
        let grid = if self.grid > 0.0 {
            self.grid
        } else {
            crate::DEFAULT_GRID
        };
        let tempo = clausters_editing::multitrack::tempo_map(m);
        let from = tempo.beats_at(at);
        tempo.span_secs(from, from + grid)
    }

    /// **The grid's lines inside the regions of `ids`**, in seconds.
    fn grid_lines(
        &self,
        m: &clausters_document::multitrack::Multitrack,
        ids: &[NodeId],
    ) -> Vec<Second> {
        let grid = if self.grid > 0.0 {
            self.grid
        } else {
            crate::DEFAULT_GRID
        };
        let tempo = clausters_editing::multitrack::tempo_map(m);
        let bars = clausters_editing::multitrack::bars(m);
        let lines = crate::grid::of(grid, &bars);
        ids.iter()
            .filter_map(|id| m.locate(*id))
            .flat_map(|(_, _, r)| {
                let over = [r.position, r.end()].map(|at| tempo.beats_at(at.get()));
                // every line, however near the next
                lines.lines((over[0], over[1]), |_, _| 1.0, f64::MIN_POSITIVE)
            })
            .map(|(beat, _)| Second(tempo.secs_at(beat)))
            .collect()
    }

    /// **The envelope of what region `id` shows**, read off its take's peaks,
    /// with how to put a frame of it back on the timeline; `None` for a box
    /// that is no window onto a take with peaks.
    fn envelope(
        &self,
        m: &clausters_document::multitrack::Multitrack,
        id: NodeId,
    ) -> Option<(Envelope, impl Fn(f64) -> f64)> {
        let (_, _, r) = m.locate(id)?;
        let Content::Window { window, .. } = &r.content else {
            return None;
        };
        let take = self.take(window.source.source)?;
        let peaks = take.peaks.as_deref()?;
        let pyramid = clausters_core::analysis::peaks::MultiPyramid::read_cache(peaks).ok()??;
        let rate = r.rate();
        let src = take.rate.max(1.0);
        let (a, b) = (window.start, window.start + r.length.get() * rate);
        let envelope = Envelope::of(&pyramid, a.min(b) * src, a.max(b) * src);
        let (position, start) = (r.position.get(), window.start);
        // a frame of the source, on the timeline: where the region reads it
        let back = move |frame: f64| position + (frame / src - start) / rate;
        Some((envelope, back))
    }

    /// The loudest sample region `id` shows, at a level of one.
    fn peak(&self, m: &clausters_document::multitrack::Multitrack, id: NodeId) -> Option<f64> {
        self.envelope(m, id).map(|(e, _)| f64::from(e.peak()))
    }

    /// **The silent spans of region `id`** on the timeline, each at least
    /// `shortest` seconds.
    fn silences(
        &self,
        m: &clausters_document::multitrack::Multitrack,
        id: NodeId,
        threshold: f32,
        shortest: f64,
    ) -> Vec<(Second, Second)> {
        let Some((envelope, back)) = self.envelope(m, id) else {
            return Vec::new();
        };
        let Some(take) = m
            .locate(id)
            .and_then(|(_, _, r)| r.content.source())
            .and_then(|s| self.take(s))
        else {
            return Vec::new();
        };
        let frames = shortest * take.rate.max(1.0);
        envelope
            .silences(threshold, frames)
            .into_iter()
            .map(|(a, b)| {
                let (a, b) = (back(a), back(b));
                (Second(a.min(b)), Second(a.max(b)))
            })
            .collect()
    }

    /// **Where something starts in the regions of `ids`**, on the timeline.
    fn onsets(
        &self,
        m: &clausters_document::multitrack::Multitrack,
        ids: &[NodeId],
    ) -> Result<Vec<Second>, String> {
        let mut out = Vec::new();
        let mut measured = false;
        for id in ids {
            let Some((envelope, back)) = self.envelope(m, *id) else {
                continue;
            };
            measured = true;
            let rate = m
                .locate(*id)
                .and_then(|(_, _, r)| r.content.source())
                .and_then(|s| self.take(s))
                .map_or(1.0, |t| t.rate.max(1.0));
            out.extend(
                envelope
                    .onsets(ONSET_RISE, amplitude(ONSET_FLOOR) as f32, ONSET_GAP * rate)
                    .into_iter()
                    .map(|f| Second(back(f))),
            );
        }
        if !measured {
            return Err("none of these boxes is a take whose peaks are measured".into());
        }
        Ok(out)
    }

    /// Whether region `id` is a box of notes.
    pub(super) fn is_notes(&self, id: NodeId) -> bool {
        self.multitrack()
            .locate(id)
            .and_then(|(_, _, r)| r.content.source())
            .is_some_and(|s| self.doc.sequences.contains_key(&s))
    }

    /// **The time stamp of `source`**: the instant of the timeline it was
    /// recorded at, as an import read it or the file's source table says.
    fn stamp(&self, source: SourceId) -> Option<f64> {
        if let Some(stamp) = self.doc.stamps.get(&source) {
            return Some(*stamp);
        }
        self.file().doc.as_ref()?.file.sources.get(&source)?.stamp
    }

    /// The reference a region over `source` names it by: the one a region
    /// already reading it has, or a new one of the session.
    fn source_ref(&self, source: SourceId) -> Option<clausters_document::SourceRef> {
        let m = self.multitrack();
        if let Some(r) = m.regions().find(|r| r.content.source() == Some(source)) {
            return r.content.as_window().map(|w| w.source.clone());
        }
        self.take(source)?;
        Some(clausters_document::SourceRef {
            source,
            lifetime: clausters_document::Lifetime::Session,
            generation: 0,
            range: None,
        })
    }

    /// The first region the clipboard holds, when it holds boxes.
    fn copied_region(&self) -> Option<Region> {
        let clipboard = self.copied.as_ref()?;
        let doc = clausters_document::clipboard::Clipboard::parse(clipboard);
        match doc.content {
            clausters_document::clipboard::Content::Regions { rows, .. } => {
                rows.into_iter().flat_map(|row| row.regions).next()
            }
            _ => None,
        }
    }
}

/// The facets a word list names; the window's (the clip's strip, edges and
/// curves) when none.
fn facets(names: Option<&[String]>) -> Result<Vec<Facet>, String> {
    let Some(names) = names else {
        return Ok(ATTRIBUTES.to_vec());
    };
    names
        .iter()
        .map(|name| match name.as_str() {
            "identity" => Ok(Facet::Identity),
            "placement" => Ok(Facet::Placement),
            "content" => Ok(Facet::Content),
            "level" => Ok(Facet::Level),
            "edges" => Ok(Facet::Edges),
            "curves" => Ok(Facet::Curves),
            "effects" => Ok(Facet::Effects),
            "state" => Ok(Facet::State),
            other => Err(format!("a region has no facet called {other:?}")),
        })
        .collect()
}

/// **The form a verb from the window asks its numbers in**, if it asks.
pub fn asks(tag: &str) -> Option<super::dialogs::Form> {
    match tag {
        "repeat" => Some(super::dialogs::Form::Repeat),
        "strip_silence" => Some(super::dialogs::Form::Strip),
        _ => None,
    }
}

/// **The verb a form answered, and its numbers**.
pub fn answered(open: &crate::forms::Open<super::dialogs::Form>) -> (&'static str, Args) {
    use super::dialogs::{COPIES, Form, LINKED, PAD, SHORTEST, THRESHOLD, TIMES};
    let number = |name: &str| open.value(name).trim().parse::<f64>().ok();
    match open.form {
        Form::Repeat => (
            "repeat",
            Args {
                times: number(TIMES).map(|n| n.round().max(1.0) as usize),
                linked: open.value(COPIES) == LINKED,
                ..Args::default()
            },
        ),
        _ => (
            "strip_silence",
            Args {
                threshold: number(THRESHOLD),
                shortest: number(SHORTEST).map(|ms| ms / 1000.0),
                pad: number(PAD).map(|ms| ms / 1000.0),
                ..Args::default()
            },
        ),
    }
}

impl MultitrackEditor {
    /// **A verb's form, up**, holding what it asks when nobody said.
    pub(super) fn ask_region(
        &mut self,
        form: super::dialogs::Form,
    ) -> (Option<String>, Vec<Correction>) {
        use super::dialogs::{COPIES, INDEPENDENT, PAD, SHORTEST, THRESHOLD, TIMES};
        if self.held.is_empty() {
            return (Some("no box is held".into()), Vec::new());
        }
        if !self.dialogs.numbered(super::dialogs::forms()) {
            return (Some("this window has no dialogs".into()), Vec::new());
        }
        let values: std::collections::BTreeMap<String, String> = match form {
            super::dialogs::Form::Repeat => {
                [(TIMES, "2".to_string()), (COPIES, INDEPENDENT.into())]
                    .into_iter()
                    .map(|(k, v)| (k.to_string(), v))
                    .collect()
            }
            _ => [
                (THRESHOLD, format!("{SILENCE_THRESHOLD}")),
                (SHORTEST, format!("{}", SILENCE_SHORTEST * 1000.0)),
                (PAD, format!("{}", SILENCE_PAD * 1000.0)),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect(),
        };
        let shown = self.dialogs.open(form, values);
        (None, crate::forms::corrections(shown))
    }
}
