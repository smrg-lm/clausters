//! **What is being written while the transport rolls, drawn as it comes**:
//! the take a track records, the notes it is played and the curve a hand
//! writes into.
//!
//! The owner says what was added and nothing else (the `grown` prop, a list
//! of pieces), and each piece goes into the end of what is drawn: the
//! buckets of a stretch of samples, the notes from one on, the points of a
//! curve over a span of time. A piece says what its stretch **is**, so one
//! said twice changes nothing and a window composed again may be told all of
//! it. What draws them is what draws them once they land: a box's view of
//! its take, the roll's body, the curve's.
//!
//! **A piece costs what it adds, whatever is there.** The samples are kept in
//! stretches of [`STRETCH`] frames, each a summary of its own with a slot of
//! its own, so a piece writes into the last one and the others are neither
//! copied nor handed over again; and the widget says where the pieces are
//! drawn ([`Multitrack::grown_rects`]), so the frame that shows them draws
//! those rects of the picture and leaves the rest as it is.

use super::*;
use crate::host::elements::notes::played::{Run, numbers, pieces};
use crate::host::widget::element::{Loaded, SlotFill, SlotFrame, SlotKey, TimeSpace};
use crate::waveform::WaveformData;
use clausters_core::analysis::peaks::MultiPyramid;
use clausters_core::analysis::peaks::measure::SUMMARY_BUCKET;

/// The frames of a stretch of a take being recorded: about a minute and a
/// half at 48 kHz, two hundred kilobytes a channel, which is the most a
/// piece copies where the card's side still holds the stretch.
const STRETCH: usize = SUMMARY_BUCKET << 14;

/// A box growing: what a track is recording.
#[derive(Debug, Clone)]
pub(super) struct GrowingBox {
    name: String,
    track: String,
    /// Where it starts, on the timeline.
    at: f64,
    contents: Contents,
}

#[derive(Debug, Clone)]
enum Contents {
    /// A take's samples: frames of its file a timeline unit is, the frame
    /// the box starts at, the frames written so far and their stretches.
    Samples {
        rate: f64,
        start: f64,
        channels: usize,
        frames: usize,
        stretches: Vec<BoxView>,
    },
    /// Notes, in the timeline's units from the box's start, up to `to`.
    Notes {
        run: Run,
        to: f64,
        window: (f32, f32),
        body: Box<Notes>,
    },
}

impl GrowingBox {
    /// Where it ends, on the timeline.
    fn end(&self) -> f64 {
        self.at
            + match &self.contents {
                Contents::Samples {
                    rate,
                    start,
                    frames,
                    ..
                } => (*frames as f64 - start) / rate,
                Contents::Notes { to, .. } => *to,
            }
    }
}

/// Where a piece was added: over a track's body or a curve's, between two
/// instants of the timeline.
#[derive(Debug, Clone, PartialEq)]
struct Added {
    on: On,
    from: f64,
    to: f64,
}

#[derive(Debug, Clone, PartialEq)]
enum On {
    Track(String),
    Curve(String),
}

/// **What grows**: the boxes, by the names the owner says stand
/// (`growing`), and what was added since the picture was last drawn.
#[derive(Debug, Clone, Default)]
pub(super) struct Growing {
    stand: Vec<String>,
    boxes: Vec<GrowingBox>,
    added: Vec<Added>,
    /// The slots of stretches that are gone, to be let go of.
    gone: Vec<SlotKey>,
}

impl Growing {
    fn add(&mut self, on: On, from: f64, to: f64) {
        match self.added.iter_mut().find(|a| a.on == on) {
            Some(a) => (a.from, a.to) = (a.from.min(from), a.to.max(to)),
            None => self.added.push(Added { on, from, to }),
        }
    }

    /// The pictures of `old`, let go.
    fn let_go(&mut self, old: &[GrowingBox]) {
        for grown in old {
            if let Contents::Samples { stretches, .. } = &grown.contents {
                self.gone.extend(stretches.iter().map(|s| s.key));
            }
        }
    }
}

impl Multitrack {
    /// **The boxes that grow are `names`** (the `growing` prop): one no
    /// longer named is let go, its take having landed as a box of its own.
    pub(super) fn set_growing(&mut self, names: Vec<String>) {
        let (stay, gone) = std::mem::take(&mut self.growing.boxes)
            .into_iter()
            .partition(|b| names.contains(&b.name));
        self.growing.boxes = stay;
        self.growing.let_go(&gone);
        self.growing.stand = names;
    }

    /// **What `was` had growing**, kept by the element built in its place:
    /// the boxes this one says stand.
    pub(super) fn carry_growing(&mut self, was: &Multitrack) {
        let stand = &self.growing.stand;
        let had = |b: &&GrowingBox| stand.contains(&b.name);
        for old in was.growing.boxes.iter().filter(had) {
            if !self.growing.boxes.iter().any(|b| b.name == old.name) {
                self.growing.boxes.push(old.clone());
            }
        }
    }

    /// **The pieces of `value` added** (the `grown` prop): an array of
    /// objects, each a stretch of a take's samples, a run of notes or a span
    /// of a curve. One of a box that no longer stands says nothing.
    pub(super) fn grow(&mut self, value: &Value) -> bool {
        let Some(pieces) = pieces(value) else {
            return false;
        };
        for piece in pieces.iter() {
            let text = |key: &str| piece.get(key).and_then(Value::as_str);
            let number = |key: &str| piece.get(key).and_then(Value::as_f64);
            let numbers = |key: &str| numbers(piece, key);
            if let Some(curve) = text("curve") {
                let (from, to) = (number("from").unwrap_or(0.0), number("to").unwrap_or(0.0));
                if let Some(body) = self.bodies.get_mut(curve) {
                    body.write_span(from, to, &numbers("points"));
                    self.growing.add(On::Curve(curve.into()), from, to);
                }
                continue;
            }
            let (Some(name), Some(track)) = (text("name"), text("track")) else {
                continue;
            };
            if !self.growing.stand.iter().any(|n| n == name) {
                continue;
            }
            let at = number("at").unwrap_or(0.0);
            let first = number("first").unwrap_or(0.0).max(0.0) as usize;
            let grown = self.growing.boxes.iter().position(|b| b.name == name);
            let grown = grown.unwrap_or_else(|| {
                self.growing.boxes.push(GrowingBox {
                    name: name.into(),
                    track: track.into(),
                    at,
                    contents: if piece.get("notes").is_some() {
                        Contents::Notes {
                            run: Run::default(),
                            to: 0.0,
                            window: (0.0, 0.0),
                            body: Box::new(props::roll_body(&[])),
                        }
                    } else {
                        Contents::Samples {
                            rate: number("rate").filter(|r| *r > 0.0).unwrap_or(1.0),
                            start: number("start").unwrap_or(0.0).max(0.0),
                            channels: number("channels").unwrap_or(1.0).max(1.0) as usize,
                            frames: 0,
                            stretches: Vec::new(),
                        }
                    },
                });
                self.growing.boxes.len() - 1
            });
            let grown = &mut self.growing.boxes[grown];
            let before = grown.end();
            let mut from = before;
            match &mut grown.contents {
                Contents::Samples {
                    channels,
                    frames,
                    stretches,
                    rate,
                    start,
                } => {
                    let stats: Vec<f32> = numbers("stats").iter().map(|n| *n as f32).collect();
                    let next = &mut self.next_view;
                    let Some(end) = write_stretches(stretches, *channels, first, &stats, || {
                        *next += 1;
                        SlotKey(*next)
                    }) else {
                        continue;
                    };
                    let began = first * SUMMARY_BUCKET;
                    *frames = (*frames).max(end);
                    from = from.min(at + (began as f64 - *start) / *rate);
                }
                Contents::Notes {
                    run,
                    to,
                    window,
                    body,
                } => {
                    let notes = numbers("notes");
                    let empty = run.len() == 0;
                    let (first, changed) = run.write(first, &notes);
                    if let Some((changed, _)) = changed {
                        from = from.min(at + changed);
                    }
                    *to = to.max(number("to").unwrap_or(0.0));
                    let fits = clausters_apps::view::catalogue::pitch_window(run.flat());
                    let fits = (fits.0 as f32, fits.1 as f32);
                    if empty || fits != *window {
                        // drawn against another window of pitch, all of it
                        *window = fits;
                        **body = props::roll_body(run.flat());
                        from = at;
                    } else {
                        body.write_from(first, &notes);
                    }
                }
            }
            let to = grown.end().max(before);
            let track = grown.track.clone();
            self.growing.add(On::Track(track), from, to);
        }
        true
    }

    /// What was added is in the picture now.
    pub(super) fn growth_drawn(&mut self) {
        self.growing.added.clear();
    }

    /// **Where what was added since the last picture is drawn**: the span of
    /// each piece over its track's body or its curve's, in the window's
    /// pixels. None where it is off the screen.
    pub(super) fn grown_rects(&self, ctx: &Ctx) -> Vec<Rect> {
        let mut out = Vec::new();
        if self.growing.added.is_empty() {
            return out;
        }
        let pad = ctx.metrics.point_radius;
        let mut put = |body: Rect, view: &View, from: f64, to: f64| {
            let x = |t: f64| {
                let part = (t - view.start) / view.len.max(f64::EPSILON);
                body.x + part.clamp(0.0, 1.0) as f32 * body.w
            };
            if to >= view.start && from <= view.start + view.len {
                let (x0, x1) = (x(from) - pad, x(to) + pad);
                out.push(body.intersect(Rect::new(x0, body.y, x1 - x0, body.h)));
            }
        };
        let nav = self.view(ctx.time);
        let rows = self.track_rects(ctx.rect, ctx.metrics);
        let curves = self.curves_on_screen(ctx.rect, ctx.indent, ctx.metrics, ctx.time);
        for added in &self.growing.added {
            match &added.on {
                On::Track(name) => {
                    let row = self.track_named(name).map(|i| rows[i]);
                    if let Some(row) = row.filter(|r| Self::on_screen(*r, ctx.rect)) {
                        let body = track::track_body(row, false, ctx.indent, ctx.metrics);
                        put(body, &nav, added.from, added.to);
                    }
                }
                On::Curve(name) => {
                    for (_, body, space) in curves.iter().filter(|(n, ..)| n == name) {
                        put(*body, &space.view, added.from, added.to);
                    }
                }
            }
        }
        out
    }

    /// Each box growing that is on screen: its rect and its own time in it.
    fn growing_on_screen(&self, ctx: &Ctx) -> Vec<(&GrowingBox, Rect, View)> {
        if self.growing.boxes.is_empty() {
            return Vec::new();
        }
        let nav = self.view(ctx.time);
        let rows = self.track_rects(ctx.rect, ctx.metrics);
        self.growing
            .boxes
            .iter()
            .filter_map(|grown| {
                let row = rows[self.track_named(&grown.track)?];
                let body = track::track_body(row, false, ctx.indent, ctx.metrics);
                if !Self::on_screen(row, ctx.rect) || body.w <= 0.0 || body.h <= 0.0 {
                    return None;
                }
                let dur = grown.end() - grown.at;
                let (x0, x1) = track::clip_x_range(body, &nav, grown.at, dur, MIN_CLIP_W)?;
                let cr = track::clip_rect(body, x0, x1);
                let local = track::clip_local_view(body, &nav, grown.at, dur, cr);
                Some((grown, cr, local))
            })
            .collect()
    }

    /// **The boxes growing, drawn as boxes are**: their ground, and the
    /// notes of one that holds notes. Its samples are its stretches' slots
    /// ([`Self::growing_slots`]).
    pub(super) fn paint_growing(&self, d: &mut Draw, ctx: &Ctx) {
        for (grown, cr, local) in self.growing_on_screen(ctx) {
            if !draw::reaches(cr, ctx.clip) {
                continue;
            }
            track::draw_clip(d, cr, false, None);
            if let Contents::Notes { body, to, .. } = &grown.contents {
                body.draw_body(d, cr, &TimeSpace::of(local, *to));
            }
        }
    }

    /// **The stretches of the takes growing**, each drawn as a box's view of
    /// its take over the span it holds.
    pub(super) fn growing_slots(&self, ctx: &Ctx, out: &mut Vec<(SlotKey, SlotFrame)>) {
        let none = HashMap::new();
        for (grown, cr, local) in self.growing_on_screen(ctx) {
            let Contents::Samples {
                rate,
                start,
                frames,
                stretches,
                ..
            } = &grown.contents
            else {
                continue;
            };
            let x = |t: f64| cr.x + ((t - local.start) / local.len) as f32 * cr.w;
            for (n, view) in stretches.iter().enumerate() {
                let first = (n * STRETCH) as f64;
                let (a, b) = (
                    first.max(*start),
                    (first + STRETCH as f64).min(*frames as f64),
                );
                let offset = (a - start) / rate;
                let dur = (b - a) / rate;
                let (from, to) = (
                    offset.max(local.start),
                    (offset + dur).min(local.start + local.len),
                );
                if to <= from {
                    continue;
                }
                let clip = Clip {
                    name: grown.name.clone(),
                    track: grown.track.clone(),
                    place: Placement {
                        offset: grown.at + offset,
                        dur,
                        start: a - first,
                    },
                    label: String::new(),
                    source: -1,
                };
                // **Its columns stand where they stood as it grows**: a pixel
                // each from where it starts, never a share of a width that
                // changes with every piece, or what was drawn of it would be
                // of other columns than what is drawn now
                let w = (x(to) - x(from)).ceil().max(1.0);
                let rect = Rect::new(x(from), cr.y, w, cr.h);
                let seen = View {
                    start: from - offset,
                    len: f64::from(w) * local.len / f64::from(cr.w),
                };
                self.view_slots_of(view, &clip, *rate, rect, seen, &none, ctx, out);
            }
        }
    }

    /// What the stretches have for their slots, and the slots of the ones
    /// that are gone.
    pub(super) fn growing_fills(&mut self, out: &mut Vec<(SlotKey, SlotFill)>) {
        out.extend(self.growing.gone.drain(..).map(|key| (key, SlotFill::Gone)));
        for grown in &mut self.growing.boxes {
            if let Contents::Samples { stretches, .. } = &mut grown.contents {
                for view in stretches {
                    let key = view.key;
                    let fills = Slotted::fills(&mut view.body);
                    out.extend(fills.into_iter().map(|(_, fill)| (key, fill)));
                }
            }
        }
    }

    /// The card let go of the pictures of the stretches: each hands its own
    /// over again.
    pub(super) fn growing_dropped(&mut self) {
        for grown in &mut self.growing.boxes {
            if let Contents::Samples { stretches, .. } = &mut grown.contents {
                for view in stretches {
                    Slotted::slot_dropped(&mut view.body);
                }
            }
        }
    }
}

/// **`stats` written into the stretches from bucket `first` on**
/// (bucket-major, channel-minor: minimum, maximum and mean square), a
/// stretch made, under a key of `keys`, where they reach past the last.
/// Answers the frame they end at; `None` where they are no whole buckets of
/// `channels` channels, or leave a gap after what is there.
fn write_stretches(
    stretches: &mut Vec<BoxView>,
    channels: usize,
    first: usize,
    stats: &[f32],
    mut keys: impl FnMut() -> SlotKey,
) -> Option<usize> {
    let width = channels * 3;
    let per = STRETCH / SUMMARY_BUCKET;
    if stats.is_empty() || !stats.len().is_multiple_of(width) || first > stretches.len() * per {
        return None;
    }
    let mut at = first;
    let mut left = stats;
    while !left.is_empty() {
        let (n, within) = (at / per, at % per);
        if n == stretches.len() {
            let empty = MultiPyramid::empty(STRETCH, channels, SUMMARY_BUCKET);
            let mut body = props::take_body(-1, Presentation::Signal);
            let data = std::sync::Arc::new(WaveformData::with_multi_pyramid(empty));
            Samples::bulk(&mut body, Loaded::Peaks(data));
            stretches.push(BoxView {
                key: keys(),
                source: -1,
                body,
                begun: None,
            });
        }
        let run = (per - within).min(left.len() / width);
        let (now, later) = left.split_at(run * width);
        stretches[n]
            .body
            .write_buckets((within * SUMMARY_BUCKET) as u64, SUMMARY_BUCKET, now);
        at += run;
        left = later;
    }
    Some(at * SUMMARY_BUCKET)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// **A take stands across a window composed again**, its slot with it,
    /// and lets go of the slot when it lands; a piece of one that landed, or
    /// after a gap, says nothing.
    #[test]
    fn a_take_growing_is_kept_until_it_lands() {
        let made = || {
            let props = json!({"tracks": ["1", "a", 100, 1], "growing": "take"});
            props::from_props(props.as_object().unwrap())
        };
        let piece = |first: usize| {
            json!([{"name": "take", "track": "1", "at": 0, "rate": 1, "start": 0,
                "channels": 1, "first": first, "stats": [-0.5, 0.5, 0.1, -0.2, 0.2, 0.1]}])
        };
        let frames = |m: &Multitrack| match &m.growing.boxes[0].contents {
            Contents::Samples { frames, .. } => *frames,
            Contents::Notes { .. } => unreachable!("a take"),
        };
        let mut was = made();
        assert!(was.grow(&piece(0)) && was.grow(&piece(2)) && was.grow(&piece(2)));
        assert_eq!(frames(&was), 4 * SUMMARY_BUCKET);
        was.grow(&piece(STRETCH));
        assert_eq!(frames(&was), 4 * SUMMARY_BUCKET, "after a gap");
        let mut again = made();
        again.carry_growing(&was);
        assert_eq!(frames(&again), 4 * SUMMARY_BUCKET);
        again.set_growing(Vec::new());
        again.grow(&piece(4));
        assert!(again.growing.boxes.is_empty());
        let mut fills = Vec::new();
        again.growing_fills(&mut fills);
        assert!(matches!(fills[..], [(_, SlotFill::Gone)]), "{fills:?}");
    }
}
