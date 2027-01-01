//! **A track as its reader reads it**: the regions of its active take lane,
//! each placed on the track's frames at a rate, as the arithmetic the core
//! reads a region with ([`clausters_core::takes::regions`]).
//!
//! A multitrack plays each track as one take the application reads from
//! disk: every region that sounds, summed where they overlap, through its
//! window, its playrate, its loop, its edges and its gain curve. This is
//! where a region becomes those numbers, once, at the rate the reader runs
//! at; what a source is on disk (a file, the parts of a join) is the
//! reader's to know, and a source this is not told the shape of is left out,
//! as a take still being measured is not playing yet.
//!
//! **A track is as wide as its widest region**: a region plays by the
//! implicit map, a mono source on every channel of its track and a wider one
//! channel by channel, so the track is as many channels as the widest source
//! it plays ([`track_width`]); a region that states a channel matrix is as
//! wide as the matrix, and reads its source through it first. A region read
//! backwards reads its window from its start toward the source's beginning.

use super::tables::{Of, Placed, Tables};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use clausters_core::dsp::channel_matrix::ChannelMatrix;
use clausters_core::dsp::stretch::{Stretch, Tier};
use clausters_core::graphs::mixer;
use clausters_core::takes::regions::{Curve, RegionCut};
use clausters_core::takes::segments::FadeShape;

use crate::multitrack::{Content, Multitrack, Track};
use crate::parts::{FileList, TakeFile};
use crate::{NodeId, SourceId};

/// **What a reader knows of a source**: how wide it is, how many frames it
/// holds and the rate they were written at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SourceShape {
    /// How many channels.
    pub channels: usize,
    /// How many frames, at its own rate.
    pub frames: u64,
    /// The rate it was written at.
    pub rate: f64,
}

/// **One region, placed on its track's frames**: the source it reads and
/// what it reads of it.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedRegion {
    /// The region, by its identity.
    pub region: NodeId,
    /// The source it reads.
    pub source: SourceId,
    /// What it reads of it, on the track's frames.
    pub cut: RegionCut,
}

/// **A track's take**: its width, its regions in the order they start, and
/// how long it lasts on the track.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackRead {
    /// The track.
    pub track: NodeId,
    /// How wide it is.
    pub channels: usize,
    /// The regions that sound, by where they start.
    pub regions: Vec<PlacedRegion>,
    /// One past the last frame any of them sounds on.
    pub frames: u64,
    /// **The regions read apart** ([`reads_apart`]): each one with effects
    /// or a pan, read alone so its effects process it and its clip pans it
    /// alone, and one past the last frame it sounds on. Not in
    /// [`Self::regions`].
    pub apart: Vec<(PlacedRegion, u64)>,
    /// How wide each of [`Self::apart`] is read: as the track, or on one
    /// channel where it is a pan that makes the track wider
    /// ([`played_width`]), so its clip pans it by the law of one.
    pub apart_channels: usize,
}

/// **A track as an engine reads it**: an application's, or a render's: its regions
/// placed on its frames at the engine's rate, and what each source is.
#[derive(Clone, Debug)]
pub struct PlacedList {
    /// The regions, by where they start.
    pub regions: Arc<[PlacedRegion]>,
    /// What each source the regions name is.
    pub sources: Arc<BTreeMap<SourceId, PlacedSource>>,
    /// One past the last frame any region sounds on.
    pub frames: u64,
    /// **Which algorithms read a region whose pitch is not its speed**:
    /// the real-time tier a playback reads, or the offline one a render may
    /// ask for.
    pub tier: Tier,
}

/// **What a region's source is**, as its reader reads it.
#[derive(Clone, Debug)]
pub enum PlacedSource {
    /// A sound file.
    File(TakeFile),
    /// A join: the parts of other sources, read back to back.
    Parts(FileList),
}

/// **What each reader of a multitrack reads**, out of its tracks' reads: a
/// track's take under the track's identity, and each region read apart as
/// a take of its own under the region's, with the frames each lasts and how
/// wide it is. What an engine is handed to play the tracks and what a
/// render reads, alike.
pub fn takes(reads: &[TrackRead]) -> Vec<(NodeId, Vec<PlacedRegion>, u64, usize)> {
    let mut out = Vec::new();
    for read in reads {
        if !read.regions.is_empty() {
            out.push((read.track, read.regions.clone(), read.frames, read.channels));
        }
        for (placed, end) in &read.apart {
            let channels = read.apart_channels;
            out.push((placed.region, vec![placed.clone()], *end, channels));
        }
    }
    out
}

/// **How wide `track` is**: as wide as the widest source its active take
/// lane plays, as `shapes` knows them; what it says it is when it plays none
/// this knows.
pub fn track_width(track: &Track, shapes: &HashMap<SourceId, SourceShape>) -> usize {
    width_over(track, |source| {
        shapes.get(&source).map(|shape| shape.channels)
    })
}

/// [`track_width`], with how wide each source is as `channels` says.
pub fn width_over(track: &Track, channels: impl Fn(SourceId) -> Option<usize>) -> usize {
    track
        .active_take_lane()
        .into_iter()
        .flat_map(|lane| &lane.regions)
        .filter_map(|region| match &region.content {
            Content::Window { window, .. } => channels(window.source.source).map(|channels| {
                (region.matrix.as_ref()).map_or(channels.max(1), |m| m.outputs().max(1))
            }),
            _ => None,
        })
        .max()
        .unwrap_or_else(|| track.channels.max(1))
}

/// **How wide a track of `width` plays** into a master of `out` channels: one
/// channel of width with a region `panned` in it plays two, since a pan has
/// nowhere to go on one, and into a master of one channel no pan is heard.
/// The rest of what it holds is then at the centre of the same law
/// ([`track_reads`]), so nothing else in the track changes for it.
pub fn played_width(width: usize, out: usize, panned: bool) -> usize {
    if width == 1 && out > 1 && panned {
        2
    } else {
        width
    }
}

/// Whether a region of samples `track` plays, over a source `shapes` knows,
/// is panned ([`is_panned`]).
fn pans(track: &Track, shapes: &HashMap<SourceId, SourceShape>) -> bool {
    let lane = track.active_take_lane();
    lane.is_some_and(|lane| {
        lane.regions.iter().any(|region| {
            let known = matches!(&region.content, Content::Window { window, .. }
                if shapes.contains_key(&window.source.source));
            known && is_panned(region) && !silenced(region)
        })
    })
}

/// **`multitrack` with each track as wide as what it reads**
/// ([`track_width`]): what a region is rendered over, a copy, since the width a
/// track is given by what it holds is never written into the document.
#[must_use]
pub fn as_wide_as_read(
    multitrack: &Multitrack,
    shapes: &HashMap<SourceId, SourceShape>,
) -> Multitrack {
    let mut out = multitrack.clone();
    for track in &mut out.tracks {
        track.channels = track_width(track, shapes);
    }
    out
}

/// **[`as_wide_as_read`], each track as wide as it plays** ([`played_width`]):
/// what a render of tracks is planned over.
#[must_use]
pub fn as_wide_as_played(
    multitrack: &Multitrack,
    shapes: &HashMap<SourceId, SourceShape>,
) -> Multitrack {
    let mut out = as_wide_as_read(multitrack, shapes);
    for track in &mut out.tracks {
        track.channels = played_width(track.channels, multitrack.channels, pans(track, shapes));
    }
    out
}

/// **Whether a region is silent**: muted, and under no curve over its
/// mute, which says when it sounds as a track's does over the track's.
pub fn silenced(region: &crate::multitrack::Region) -> bool {
    region.muted
        && !region.automation.iter().any(|curve| {
            curve.enabled
                && !curve.points.is_empty()
                && super::nodes::curve_port(curve) == Some(mixer::MUTE)
        })
}

/// **A region's gain curve with its mute curve folded in**: the gain,
/// silent wherever the mute is on, sampled at the step both are tabled at
/// from the first point of either to the last of either; `None` where it
/// has neither.
fn gain_and_mute(
    region: NodeId,
    planned: &[super::nodes::PlannedCurve],
    tables: &mut Tables,
) -> Option<Curve> {
    let port = |name: &str| {
        planned
            .iter()
            .find(|curve| curve.is_strip() && curve.port == name)
    };
    let heard = |curve: &super::nodes::PlannedCurve| Curve {
        at: curve.at,
        step: curve.step,
        table: curve.table.samples(),
    };
    let placed = |curve: &super::nodes::PlannedCurve| Placed {
        at: curve.at,
        step: curve.step,
        table: curve.table.clone(),
    };
    let gain = port(mixer::GAIN);
    let Some(muted) = port(mixer::MUTE) else {
        return gain.map(heard);
    };
    let (of_gain, of_mute) = (gain.map(placed), placed(muted));
    let (gain, mute) = (gain.map(heard), heard(muted));
    // **from the first point of either to the last of either**: a gain that
    // starts before the mute's first point, or ends after its last, is still
    // heard there (each curve holds its end values beyond its own span). The
    // table keeps the mute's own grid, so where it turns on and off does not
    // move with where the gain starts.
    let end = |c: &Curve| c.at + c.table.len().saturating_sub(1) as f64 * c.step;
    let first = gain.as_ref().map_or(mute.at, |g| {
        let before = ((mute.at - g.at) / mute.step).ceil().max(0.0);
        mute.at - before * mute.step
    });
    let last = gain.as_ref().map_or(end(&mute), |g| end(g).max(end(&mute)));
    let len = ((last - first) / mute.step).ceil() as usize + 1;
    let same =
        |of: &Of| matches!(of, Of::Gated { gain, mute } if *gain == of_gain && *mute == of_mute);
    let table = tables.table(region, same, || {
        let samples = (0..len)
            .map(|i| {
                let k = first + i as f64 * mute.step;
                let level = gain.as_ref().map_or(1.0, |g| g.at(k));
                if mute.at(k) >= 0.5 { 0.0 } else { level }
            })
            .collect();
        let of = Of::Gated {
            gain: of_gain.clone(),
            mute: of_mute.clone(),
        };
        (of, samples)
    });
    Some(Curve {
        at: first,
        step: mute.step,
        table: table.samples(),
    })
}

/// **Whether a region is read apart from its track's take**: one with
/// effects, which process it alone, and one with a pan of its own or a curve
/// over it, which the take has no place for -- its clip pans it, as a
/// client's playback does ([`super::nodes::plan_fed`]).
pub fn reads_apart(region: &crate::multitrack::Region) -> bool {
    !region.effects.is_empty() || is_panned(region)
}

/// Whether a region has a pan of its own or a curve over it.
pub fn is_panned(region: &crate::multitrack::Region) -> bool {
    let curve = |curve: &crate::multitrack::Automation<crate::timebase::Second>| {
        curve.enabled
            && !curve.points.is_empty()
            && super::nodes::curve_port(curve) == Some(mixer::PAN)
    };
    region.pan != 0.0 || region.automation.iter().any(curve)
}

/// **Every track of `multitrack` as a take**, at `rate` frames a second.
///
/// A region reads its source from its window's start (a second of the
/// source), at the source's rate over `rate` times its playrate, wrapping
/// when it loops; a region that does not loop ends where its source does. Its
/// edges are its own or the multitrack's default, each at most its span, and
/// its gain follows its own gain curve times its level, silent where its mute
/// curve is on. A silent region ([`silenced`]), a box of notes (in
/// `voiced`), a fill this build does not read and a source `shapes` does not
/// know are left out. A region with effects or a pan is read apart
/// ([`TrackRead::apart`], [`reads_apart`]). `tables` holds the curves' tables of
/// the reading before, as a plan's does.
pub fn track_reads(
    multitrack: &Multitrack,
    rate: f64,
    shapes: &HashMap<SourceId, SourceShape>,
    voiced: &std::collections::BTreeSet<NodeId>,
    tables: &mut Tables,
) -> Vec<TrackRead> {
    track_reads_keeping(
        multitrack,
        rate,
        shapes,
        voiced,
        &Default::default(),
        tables,
    )
}

/// [`track_reads`], the regions `apart` names read apart whatever they hold: one
/// whose last effect fades out is still heard through it.
pub fn track_reads_keeping(
    multitrack: &Multitrack,
    rate: f64,
    shapes: &HashMap<SourceId, SourceShape>,
    voiced: &std::collections::BTreeSet<NodeId>,
    apart_still: &std::collections::BTreeSet<NodeId>,
    tables: &mut Tables,
) -> Vec<TrackRead> {
    tables.begin();
    // **a frozen track reads its render** in place of its regions
    let played = super::render::played(multitrack);
    let multitrack: &Multitrack = &played;
    let frames = |secs: f64| secs * rate;
    let reads = multitrack
        .tracks
        .iter()
        .map(|track| {
            let width = track_width(track, shapes);
            let channels = played_width(width, multitrack.channels, pans(track, shapes));
            // **at the centre of the pan's law**, where the track is wider
            // than what it reads for a pan alone
            let centre = if channels == width {
                1.0
            } else {
                std::f32::consts::FRAC_1_SQRT_2
            };
            let mut regions = Vec::new();
            let mut apart = Vec::new();
            if let Some(lane) = track.active_take_lane() {
                for region in &lane.regions {
                    if silenced(region) || voiced.contains(&region.id) {
                        continue;
                    }
                    let Content::Window {
                        window,
                        looping,
                        playrate,
                        ..
                    } = &region.content
                    else {
                        continue;
                    };
                    let source = window.source.source;
                    let Some(shape) = shapes.get(&source).copied() else {
                        continue;
                    };
                    let source_rate = if shape.rate > 0.0 { shape.rate } else { rate };
                    let at = frames(region.position.get());
                    let mut span = frames(region.length.get()).max(0.0);
                    // **The window ends where the source does**, when it does
                    // not loop: what is left past the window's start, read at
                    // the playrate, is as long as the region may sound -- and
                    // what is left before it, for a region read backwards.
                    if !*looping && *playrate > 0.0 {
                        let left = if region.reverse {
                            window.start.max(0.0)
                        } else {
                            (shape.frames as f64 / source_rate - window.start).max(0.0)
                        };
                        span = span.min(frames(left / *playrate));
                    }
                    // **Its channels**: the source's through the region's
                    // matrix where it states one, then onto the track's width
                    // by the implicit conversion; a routing where the two are
                    // one, a mix where they are not.
                    let inputs = shape.channels.max(1);
                    let apart_here = reads_apart(region) || apart_still.contains(&region.id);
                    let onto = if apart_here { width } else { channels };
                    let (map, mix) = match &region.matrix {
                        None => (RegionCut::implicit_map(inputs, onto), None),
                        Some(matrix) => {
                            let own = matrix.core(inputs);
                            let whole = own.then(&ChannelMatrix::implicit(own.outputs(), onto));
                            match whole.as_routing() {
                                Some(map) => (map, None),
                                None => (Vec::new(), Some(whole)),
                            }
                        }
                    };
                    let direction = if region.reverse { -1.0 } else { 1.0 };
                    let (edge_in, edge_out) = lane.edges(region, &multitrack.defaults);
                    let planned = crate::multitrack::nodes::curves(
                        &region.automation,
                        region.position.get(),
                        mixer::CURVE_STEP,
                        rate,
                        tables,
                    );
                    let gain = gain_and_mute(region.id, &planned, tables);
                    let cut = RegionCut {
                        at,
                        span,
                        start: window.start * source_rate,
                        step: direction * source_rate / rate * *playrate,
                        looping: *looping,
                        fade_in: frames(edge_in.length).min(span),
                        fade_out: frames(edge_out.length).min(span),
                        fade_in_shape: FadeShape {
                            shape: edge_in.shape,
                            curve: edge_in.curve as f32,
                        },
                        fade_out_shape: FadeShape {
                            shape: edge_out.shape,
                            curve: edge_out.curve as f32,
                        },
                        map,
                        mix,
                        gain,
                        level: region.level as f32 * if apart_here { 1.0 } else { centre },
                        // **a region whose pitch is not its speed** is read
                        // by the tier the list names, at the pitch it is
                        // heard at, in real time by the multitrack's choice
                        stretch: (!region.as_tape()).then(|| Stretch {
                            pitch: source_rate / rate * region.heard(),
                            formants: region.formants,
                            rate,
                            real_time: multitrack.defaults.real_time_stretch,
                        }),
                    };
                    let placed = PlacedRegion {
                        region: region.id,
                        source,
                        cut,
                    };
                    if !apart_here {
                        regions.push(placed);
                    } else {
                        let end = (placed.cut.at + placed.cut.span).max(0.0).ceil() as u64;
                        apart.push((placed, end));
                    }
                }
            }
            regions.sort_by(|a, b| a.cut.at.total_cmp(&b.cut.at));
            let end = regions
                .iter()
                .map(|r| (r.cut.at + r.cut.span).max(0.0).ceil() as u64)
                .max()
                .unwrap_or(0);
            TrackRead {
                track: track.id,
                channels,
                regions,
                frames: end,
                apart,
                apart_channels: width,
            }
        })
        .collect();
    tables.end();
    reads
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multitrack::{RealTimeStretch, Region, TakeLane, Window};
    use crate::timebase::Second;
    use crate::{Lifetime, SourceRef};

    fn region(id: u64, source: u64, at: f64, len: f64) -> Region {
        let content = Content::Window {
            window: Window {
                source: SourceRef {
                    source: SourceId(source),
                    lifetime: Lifetime::Session,
                    generation: 0,
                    range: None,
                },
                start: 0.5,
                duration: len,
            },
            playrate: 1.0,
            args: crate::Opaque::none(),
            looping: false,
        };
        Region::new(NodeId(id), Second(at), Second(len), content)
    }

    fn shapes() -> HashMap<SourceId, SourceShape> {
        HashMap::from([
            (
                SourceId(1),
                SourceShape {
                    channels: 1,
                    frames: 48_000,
                    rate: 48_000.0,
                },
            ),
            (
                SourceId(2),
                SourceShape {
                    channels: 2,
                    frames: 44_100 * 10,
                    rate: 44_100.0,
                },
            ),
        ])
    }

    /// A track is as wide as its widest region, and each region is placed
    /// in frames of the engine, its source read at the ratio of the rates and
    /// cut where its source ends.
    #[test]
    fn a_track_reads_its_regions_at_the_engine_s_rate() {
        let mut track = Track::new(NodeId(1), NodeId(2));
        track.channels = 2;
        track.take_lanes[0] = TakeLane {
            regions: vec![region(4, 2, 2.0, 2.0), region(3, 1, 0.0, 2.0)],
            ..TakeLane::new(NodeId(2))
        };
        let multitrack = Multitrack {
            tracks: vec![track],
            ..Multitrack::default()
        };
        let reads = track_reads(
            &multitrack,
            48_000.0,
            &shapes(),
            &Default::default(),
            &mut Tables::default(),
        );
        let read = &reads[0];
        assert_eq!(read.channels, 2);
        assert_eq!(read.regions[0].region, NodeId(3), "by where they start");
        let mono = &read.regions[0].cut;
        // half a second of a one-second source is left past its window's start
        assert_eq!(mono.span, 24_000.0);
        assert_eq!(mono.map, [0, 0], "a mono source on both channels");
        let stereo = &read.regions[1].cut;
        assert_eq!(stereo.at, 96_000.0);
        assert_eq!(stereo.start, 22_050.0);
        assert!((stereo.step - 44_100.0 / 48_000.0).abs() < 1e-12);
        assert_eq!(read.frames, 192_000);
    }

    /// **A region's level is read with it**: what the reader multiplies its
    /// edges and its gain curve by.
    #[test]
    fn a_region_s_level_is_read_with_it() {
        let mut track = Track::new(NodeId(1), NodeId(2));
        let mut quiet = region(3, 1, 0.0, 1.0);
        quiet.level = 0.5;
        track.take_lanes[0] = TakeLane {
            regions: vec![quiet],
            ..TakeLane::new(NodeId(2))
        };
        let multitrack = Multitrack {
            tracks: vec![track],
            ..Multitrack::default()
        };
        let reads = track_reads(
            &multitrack,
            48_000.0,
            &shapes(),
            &Default::default(),
            &mut Tables::default(),
        );
        assert_eq!(reads[0].regions[0].cut.level, 0.5);
    }

    /// **A region's mute curve is read with its gain**: silent where the
    /// curve is on, its gain where it is off; and a muted region under a
    /// mute curve is the curve's, read, where one with none is left out.
    #[test]
    fn a_region_s_mute_curve_silences_its_gain_where_it_is_on() {
        use crate::multitrack::Automation;
        use crate::multitrack::target::CurveTarget;
        // a mute's curve steps (shape 8): it holds until its next point
        let point = |at: f64, value: f64| crate::Point {
            at: crate::Second(at),
            value,
            data: crate::Opaque(serde_json::json!({"shape": 8})),
        };
        let curve = |id: u64, port: &str, points| {
            let mut c = Automation::new(NodeId(id), CurveTarget::strip(port).write());
            c.points = points;
            c
        };
        let mut track = Track::new(NodeId(1), NodeId(2));
        let mut muted = region(3, 1, 0.0, 1.0);
        muted.muted = true;
        muted.automation = vec![
            curve(10, "gain", vec![point(0.0, 0.5), point(1.0, 0.5)]),
            curve(11, "mute", vec![point(0.0, 0.0), point(0.5, 1.0)]),
        ];
        track.take_lanes[0] = TakeLane {
            regions: vec![muted],
            ..TakeLane::new(NodeId(2))
        };
        let mut multitrack = Multitrack {
            tracks: vec![track],
            ..Multitrack::default()
        };
        let rate = 48_000.0;
        let reads = track_reads(
            &multitrack,
            rate,
            &shapes(),
            &Default::default(),
            &mut Tables::default(),
        );
        let gain = reads[0].regions[0].cut.gain.clone().expect("a gain curve");
        assert_eq!(gain.at(0.25 * rate), 0.5, "the mute off: its gain");
        assert_eq!(gain.at(0.75 * rate), 0.0, "the mute on: silent");
        // with no mute curve, a muted region is left out
        let held = &mut multitrack.tracks[0].take_lanes[0].regions[0];
        held.automation.truncate(1);
        let reads = track_reads(
            &multitrack,
            rate,
            &shapes(),
            &Default::default(),
            &mut Tables::default(),
        );
        assert!(reads[0].regions.is_empty());
    }

    /// **The gain and the mute folded together reach as far as either**: a
    /// fade before the mute curve's first point and after its last is
    /// still the gain's; and the mute turns on and off where it does with
    /// no gain curve, wherever the gain starts.
    #[test]
    fn a_gain_and_mute_fold_spans_both_curves() {
        use crate::multitrack::Automation;
        use crate::multitrack::target::CurveTarget;
        let point = |at: f64, value: f64, shape: i64| crate::Point {
            at: crate::Second(at),
            value,
            data: crate::Opaque(serde_json::json!({"shape": shape})),
        };
        let curve = |id: u64, port: &str, points| {
            let mut c = Automation::new(NodeId(id), CurveTarget::strip(port).write());
            c.points = points;
            c
        };
        let mut track = Track::new(NodeId(1), NodeId(2));
        let mut held = region(3, 1, 0.0, 1.0);
        held.automation = vec![
            // a ramp over the whole box, linear (shape 1)
            curve(10, "gain", vec![point(0.0, 0.0, 1), point(1.0, 1.0, 1)]),
            // a mute off, held over the middle alone
            curve(11, "mute", vec![point(0.4, 0.0, 8), point(0.6, 0.0, 8)]),
        ];
        track.take_lanes[0] = TakeLane {
            regions: vec![held],
            ..TakeLane::new(NodeId(2))
        };
        let multitrack = Multitrack {
            tracks: vec![track],
            ..Multitrack::default()
        };
        let rate = 48_000.0;
        let reads = track_reads(
            &multitrack,
            rate,
            &shapes(),
            &Default::default(),
            &mut Tables::default(),
        );
        let gain = reads[0].regions[0].cut.gain.clone().expect("a gain curve");
        for at in [0.1, 0.5, 0.9] {
            assert!(
                (gain.at(at * rate) - at as f32).abs() < 1e-3,
                "{at}: {}",
                gain.at(at * rate)
            );
        }

        // a mute that turns on at 0.5, under a flat gain starting a few
        // frames before it (off the mute's grid) and under none
        let edges = |gain: bool| {
            let mut multitrack = multitrack.clone();
            let held = &mut multitrack.tracks[0].take_lanes[0].regions[0];
            held.automation = vec![curve(
                11,
                "mute",
                vec![point(0.4, 0.0, 8), point(0.5, 1.0, 8), point(0.6, 1.0, 8)],
            )];
            if gain {
                held.automation.push(curve(
                    10,
                    "gain",
                    vec![point(0.0001, 1.0, 1), point(1.0, 1.0, 1)],
                ));
            }
            let reads = track_reads(
                &multitrack,
                rate,
                &shapes(),
                &Default::default(),
                &mut Tables::default(),
            );
            let folded = reads[0].regions[0].cut.gain.clone().expect("a gain curve");
            (0..4800)
                .map(|i| folded.at(0.45 * rate + i as f64))
                .collect::<Vec<_>>()
        };
        assert_eq!(edges(true), edges(false), "the mute's edges stay put");
    }

    /// **A region kept at its pitch is read stretched, by the algorithm the
    /// multitrack chose for real time**; one read as a tape is not.
    #[test]
    fn a_region_kept_at_its_pitch_carries_the_multitrack_s_real_time_stretch() {
        let mut track = Track::new(NodeId(1), NodeId(2));
        let mut kept = region(3, 1, 0.0, 1.0);
        kept.keep_pitch = true;
        if let Content::Window { playrate, .. } = &mut kept.content {
            *playrate = 0.5;
        }
        track.take_lanes[0] = TakeLane {
            regions: vec![kept, region(4, 1, 2.0, 1.0)],
            ..TakeLane::new(NodeId(2))
        };
        let mut multitrack = Multitrack {
            tracks: vec![track],
            ..Multitrack::default()
        };
        for chosen in [RealTimeStretch::Vocoder, RealTimeStretch::Wsola] {
            multitrack.defaults.real_time_stretch = chosen;
            let reads = track_reads(
                &multitrack,
                48_000.0,
                &shapes(),
                &Default::default(),
                &mut Tables::default(),
            );
            let stretch = reads[0].regions[0].cut.stretch.expect("stretched");
            assert_eq!(stretch.real_time, chosen);
            assert_eq!(stretch.pitch, 1.0, "heard at its pitch");
            assert!(reads[0].regions[1].cut.stretch.is_none(), "a tape");
        }
    }

    /// **A region read backwards reads toward the source's start, and one
    /// with a matrix through it**: a swap is a routing, an inverted channel a
    /// mix.
    #[test]
    fn a_reversed_and_a_matrixed_region_read_as_they_say() {
        let mut track = Track::new(NodeId(1), NodeId(2));
        let mut backwards = region(3, 2, 0.0, 2.0);
        backwards.reverse = true;
        let mut swapped = region(4, 2, 4.0, 2.0);
        swapped.matrix = Some(crate::multitrack::Matrix::Routing(vec![1, 0]));
        let mut inverted = region(5, 2, 8.0, 2.0);
        inverted.matrix = Some(crate::multitrack::Matrix::Gains(vec![
            vec![-1.0, 0.0],
            vec![0.0, 1.0],
        ]));
        track.take_lanes[0] = TakeLane {
            regions: vec![backwards, swapped, inverted],
            ..TakeLane::new(NodeId(2))
        };
        let multitrack = Multitrack {
            tracks: vec![track],
            ..Multitrack::default()
        };
        let reads = track_reads(
            &multitrack,
            44_100.0,
            &shapes(),
            &Default::default(),
            &mut Tables::default(),
        );
        let [back, swap, inv] = &reads[0].regions[..] else {
            panic!("three regions");
        };
        assert_eq!(back.cut.step, -1.0);
        assert_eq!(back.cut.span, 22_050.0, "half a second before its start");
        assert_eq!(swap.cut.map, [1, 0]);
        assert!(swap.cut.mix.is_none());
        let mix = inv.cut.mix.as_ref().expect("a mix");
        assert_eq!((mix.gain(0, 0), mix.gain(1, 1)), (-1.0, 1.0));
    }

    /// A track of mono regions is mono.
    #[test]
    fn a_track_of_mono_regions_is_mono() {
        let mut track = Track::new(NodeId(1), NodeId(2));
        track.take_lanes[0] = TakeLane {
            regions: vec![region(3, 1, 0.0, 1.0)],
            ..TakeLane::new(NodeId(2))
        };
        assert_eq!(track_width(&track, &shapes()), 1);
        let empty = Track::new(NodeId(5), NodeId(6));
        assert_eq!(track_width(&empty, &shapes()), empty.channels);
        // a render is planned over a copy that wide
        let multitrack = Multitrack {
            tracks: vec![track, empty],
            ..Multitrack::default()
        };
        let wide = as_wide_as_played(&multitrack, &shapes());
        assert_eq!((wide.tracks[0].channels, wide.tracks[1].channels), (1, 2));
        assert_eq!(multitrack.tracks[0].channels, 2, "and it is not written");
    }

    /// **A pan on a track of one channel makes it play two**: the region is read
    /// apart on one, for its clip to pan it by the law of one, and the rest is
    /// at that law's centre. Into a master of one channel nothing changes.
    #[test]
    fn a_panned_region_widens_a_track_of_one_channel() {
        let mut panned = region(4, 1, 1.0, 1.0);
        panned.pan = 0.5;
        let mut track = Track::new(NodeId(1), NodeId(2));
        track.take_lanes[0] = TakeLane {
            regions: vec![region(3, 1, 0.0, 1.0), panned],
            ..TakeLane::new(NodeId(2))
        };
        let mut multitrack = Multitrack {
            channels: 2,
            tracks: vec![track],
            ..Multitrack::default()
        };
        let read = |multitrack: &Multitrack| {
            let tables = &mut Tables::default();
            track_reads(multitrack, 48_000.0, &shapes(), &Default::default(), tables).remove(0)
        };
        let wide = read(&multitrack);
        assert_eq!((wide.channels, wide.apart_channels), (2, 1));
        assert_eq!(wide.regions[0].cut.map, [0, 0]);
        assert_eq!(wide.regions[0].cut.level, std::f32::consts::FRAC_1_SQRT_2);
        assert_eq!(wide.apart[0].0.cut.map, [0]);
        assert_eq!(wide.apart[0].0.cut.level, 1.0);
        let channels = |of: Multitrack| of.tracks[0].channels;
        assert_eq!(channels(as_wide_as_played(&multitrack, &shapes())), 2);
        assert_eq!(channels(as_wide_as_read(&multitrack, &shapes())), 1);

        multitrack.channels = 1;
        let mono = read(&multitrack);
        assert_eq!((mono.channels, mono.apart_channels), (1, 1));
        assert_eq!(mono.regions[0].cut.level, 1.0);
        multitrack.channels = 2;
        multitrack.tracks[0].take_lanes[0].regions[1].muted = true;
        assert_eq!(
            read(&multitrack).channels,
            1,
            "one nobody hears pans nothing"
        );
    }
}
