//! **A box of samples is the audio editor's view of its take, placed.**
//!
//! Each box over a take holds a signal element -- the very one the audio
//! editor draws a file with -- and is drawn through that element's own slot,
//! at the box's window onto the take: the same layers, the same summary and
//! the same reads past it, so zooming a box to the samples, its spectral
//! picture and whatever that view learns next are the audio editor's and are
//! never written here again. What the multitrack keeps is what is its own:
//! where a box is, its frame, its fades, its label and its grips.
//!
//! The take's summary is read once, by the take's own body ([`Multitrack`]'s
//! `takes`), and every view of it shares that summary; what a view holds of
//! its own is what its zoom asked for -- the window of samples and the finer
//! grid under the span it shows.

use super::*;
use crate::host::frame;

/// The quietest a box's samples are drawn: a box turned all the way down
/// draws them flat, not out of an empty domain.
const LEVEL_FLOOR: f32 = 1.0e-3;

/// **One box's view of its take**: the signal element it is drawn through,
/// under the slot key that addresses its picture, and the take it is of.
#[derive(Debug, Clone)]
pub(super) struct BoxView {
    pub key: SlotKey,
    pub source: i32,
    pub body: SignalElement,
    /// Whether its spectrogram of a list was handed the dark column it
    /// starts from ([`frame::dark_columns`]).
    pub started: bool,
}

impl Multitrack {
    /// **Keeps a view per box of samples**: one made for a box that has a
    /// take to view and none yet (or one of another take), and the view of a
    /// box that is gone let go of.
    ///
    /// A view is made from its take's body as it stands, so a box drawn
    /// before its summary arrived is drawn once it does
    /// ([`Self::refresh_views`]).
    pub(super) fn sync_views(&mut self) {
        let names: HashSet<&str> = self
            .clips
            .iter()
            .chain(&self.lane_clips)
            .map(|c| c.name.as_str())
            .collect();
        self.views.retain(|name, _| names.contains(name.as_str()));
        for clip in self.clips.iter().chain(&self.lane_clips) {
            let Some(take) = self.takes.get(&clip.source) else {
                continue;
            };
            // a view of the take as it is named: the list a host keyed after
            // the view was made is what its reads are asked of
            let held = self.views.get(&clip.name);
            if held.is_some_and(|v| {
                v.source == clip.source && v.body.source_buffer() == take.source_buffer()
            }) {
                continue;
            }
            let (key, started) = match held {
                Some(view) => (view.key, view.started && view.source == clip.source),
                None => {
                    self.next_view += 1;
                    (SlotKey(self.next_view), false)
                }
            };
            self.views.insert(
                clip.name.clone(),
                BoxView {
                    key,
                    source: clip.source,
                    body: fresh(take),
                    started,
                },
            );
        }
    }

    /// **Every view of take `source` takes it as it now stands** -- its
    /// summary arrived, or arrived again after the take changed. What a view
    /// had read past the summary was of the take before, and goes with it.
    pub(super) fn refresh_views(&mut self, source: i32) {
        self.sync_views();
        let Some(take) = self.takes.get(&source) else {
            return;
        };
        for view in self.views.values_mut().filter(|v| v.source == source) {
            // what it had read was of the take before; the columns it holds
            // are kept until the ones it asks next replace them
            view.body = fresh(take);
        }
    }

    /// **Every box of samples drawn as `view`** now: each take's body made
    /// again in it, carrying what it had read of the same take as a redefine
    /// carries it -- a list's key always, and its summary where the new
    /// picture is of the same form -- and every view of it made afresh. A
    /// take whose picture changed form is asked for again.
    pub(super) fn set_view(&mut self, view: Presentation) {
        if view == self.view {
            return;
        }
        self.view = view;
        let sources: Vec<i32> = self.takes.keys().copied().collect();
        for source in sources {
            let made = match self.listed.get(&source) {
                Some(list) => props::take_list_body(list, view),
                None => self
                    .takes
                    .get(&source)
                    .and_then(|t| t.source_buffer())
                    .map(|bufnum| take_body(bufnum, view)),
            };
            let (Some(mut made), Some(was)) = (made, self.takes.get(&source)) else {
                continue;
            };
            if !made.carry_resolved(was)
                && let Some(bufnum) = made.source_buffer()
            {
                self.asked.remove(&bufnum);
            }
            self.takes.insert(source, made);
        }
        for view in self.views.values_mut() {
            if let Some(take) = self.takes.get(&view.source) {
                view.body = fresh(take);
                view.started = false;
            }
        }
    }

    /// The view slot `key` draws.
    pub(super) fn view_of(&self, key: SlotKey) -> Option<&BoxView> {
        self.views.values().find(|v| v.key == key)
    }

    /// [`view_of`](Self::view_of), mutably.
    pub(super) fn view_of_mut(&mut self, key: SlotKey) -> Option<&mut BoxView> {
        self.views.values_mut().find(|v| v.key == key)
    }

    /// **What each box's view draws this frame**: the view's own slot frame,
    /// in the box's rectangle and over the box's window onto the take -- one
    /// per run of it, since a box that loops reads its take once per lap.
    pub(super) fn view_slots(&self, ctx: &Ctx) -> Vec<(SlotKey, SlotFrame)> {
        let mut out = Vec::new();
        for (n, cr, local) in self.boxes_on_screen(ctx.rect, ctx.indent, ctx.metrics, ctx.time) {
            self.box_slots(n, cr, local, None, ctx, &mut out);
        }
        // **a group's row draws the samples of the boxes it sums**, each
        // box's own view again, over the row and greyed, since it is edited
        // on its track; a box held is drawn in full ([`super::summary`])
        for s in self.summaries(ctx.rect, ctx.indent, ctx.metrics, ctx.time) {
            if s.sums {
                let greyed = !self.selected.contains(&s.clip);
                self.box_slots(s.clip, s.rect, s.local, Some(greyed), ctx, &mut out);
            }
        }
        out
    }

    /// **Box `n`'s view, drawn in `cr`** over `local`, its window onto its
    /// own time: the slots of each run of its take it reads. `summed` draws
    /// it as a group's row does: its channels overlaid in one row, greyed
    /// when it is `Some(true)`.
    fn box_slots(
        &self,
        n: usize,
        cr: Rect,
        local: View,
        summed: Option<bool>,
        ctx: &Ctx,
        out: &mut Vec<(SlotKey, SlotFrame)>,
    ) {
        let clip = self.drawn_box(n);
        let Some(view) = self.views.get(&clip.name) else {
            return;
        };
        let Some(frames) = take_frames(&view.body) else {
            return;
        };
        let window = SourceWindow {
            start: clip.place.start,
            rate: self.rate_of(&clip.name),
            looping: self.wraps(&clip.name),
            ..SourceWindow::default()
        };
        let x = |t: f64| cr.x + ((t - local.start) / local.len) as f32 * cr.w;
        // **A box read backwards is drawn mirrored**: each run shows the
        // span of the take it reads, its first frame at the run's right
        let rate = window.signed_rate();
        // **A box turned down draws its samples turned down**: its level,
        // the top of its fade envelope, scales the view's value domain,
        // as the audio editor's vertical zoom does.
        let level = self
            .fade_edges(&clip.name)
            .map_or(1.0, |(_, _, top)| top.max(LEVEL_FLOOR));
        // **A box draws its channels as its matrix routes them**: its
        // rows are the matrix's, each drawing the take's channel it
        // reads; a matrix that mixes is drawn as recorded and named
        let route = self.routes.get(&clip.name).cloned().flatten();
        let rows = route
            .as_ref()
            .map_or_else(|| view.body.channels(), Vec::len);
        for (from, to, source) in
            window.runs(local.start, local.start + local.len, clip.place.dur, frames)
        {
            let rect = Rect::new(x(from), cr.y, x(to) - x(from), cr.h);
            if rect.w <= 0.0 {
                continue;
            }
            let inside = Ctx {
                world: ctx.world,
                metrics: ctx.metrics,
                rect,
                indent: 0.0,
                clip: ctx.clip,
                scale: ctx.scale,
                time: None,
                focused: false,
                hovered: false,
                clock: ctx.clock,
                text_fit: 1.0,
                header: None,
            };
            for (_, frame) in view.body.slots(&inside) {
                if let SlotFrame::Signal {
                    layers,
                    axis,
                    domain,
                    y,
                    overlay,
                    lanes,
                    loudness,
                    look,
                    ..
                } = frame
                {
                    // a group's row overlays the channels in one row, the
                    // way a sum reads, with no line between them
                    let overlay = overlay || summed.is_some();
                    // The box's rows, as its waveform lays them: the
                    // view's folds at a floor of one control and no
                    // scroll; a picture that cannot be overlaid shares
                    // the box evenly when they do not fit.
                    let lanes = if overlay {
                        lanes
                    } else {
                        lanes.placed(rows, cr.h, ctx.metrics.control_h).unwrap_or(
                            crate::host::bands::Lanes {
                                min: 0.0,
                                scroll: 0.0,
                                ..lanes
                            },
                        )
                    };
                    out.push((
                        view.key,
                        SlotFrame::Signal {
                            body: rect,
                            layers,
                            axis,
                            domain: (domain.0 / level, domain.1 / level),
                            y,
                            overlay,
                            lanes,
                            loudness,
                            look,
                            placed: Some(View {
                                start: source.min(source + (to - from) * rate),
                                len: (to - from) * rate.abs(),
                            }),
                            mirrored: rate < 0.0,
                            route: route.clone(),
                            greyed: summed == Some(true),
                        },
                    ));
                }
            }
        }
    }

    /// **What the views have for their slots**, each under its own key.
    ///
    /// The views are kept here first: a fill is what runs before every
    /// repaint, so a box a hand just made -- the tail of a split, a paste --
    /// has its view by the frame that draws it.
    pub(super) fn view_fills(&mut self) -> Vec<(SlotKey, SlotFill)> {
        self.sync_views();
        let mut out = Vec::new();
        for view in self.views.values_mut() {
            let key = view.key;
            out.extend(view.body.fills().into_iter().map(|(_, fill)| (key, fill)));
            // **A spectrogram of a list starts from the dark column**, as a
            // window's view of a list does: its first draw asks the columns
            // of what it shows, under this view's key
            if !view.started
                && let Some(SlotKind::Texture {
                    window_size,
                    sample_rate,
                    ..
                }) = view.body.slot_kind()
                && let Some(list) = view.body.segments()
            {
                let rate = if sample_rate > 0.0 {
                    sample_rate as f32
                } else {
                    list.sample_rate as f32
                };
                let dark = frame::dark_columns(window_size, rate, list.frames, list.channels);
                out.push((key, SlotFill::Texture(dark)));
                view.started = true;
            }
        }
        out
    }
}

/// **How many frames `take` is**: what its samples say, or -- for a take
/// drawn from its files, before its summary has arrived -- what its list
/// does, which is known the moment the list is named.
pub(super) fn take_frames(take: &SignalElement) -> Option<f64> {
    take.sample_shape()
        .map(|(_, frames)| frames as f64)
        .or_else(|| take.segments().map(|list| list.frames as f64))
}

/// A view of `take` as it stands, owing its slot the picture: a view is
/// filled when it is made, as a window's view is when it opens.
fn fresh(take: &SignalElement) -> SignalElement {
    let mut body = take.clone();
    Slotted::slot_dropped(&mut body);
    body
}
