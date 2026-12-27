//! **A frame of parts**: the rects of the widgets that changed drawn again
//! over the picture the window kept, and the live layers over that.
//!
//! What changed is what the host's doors marked ([`super::super::damage`])
//! and what reads the host's state that changed since the picture was drawn
//! ([`Seen`]): the widgets the focus left and reached, the focused one when
//! its caret blinked, the members of a group whose view, cursor or
//! selection moved and the views under a pointer that moved, those last
//! where they say the change reaches them (`Element::reached`). Each is
//! drawn again where it is placed, clipped and padded for the focus ring
//! and the antialiasing's fringe, by every widget that reaches the rect
//! ([`super::rects`]), so the picture that comes of it is the whole
//! frame's.
//!
//! **A whole frame instead**, with nothing changed on the card, where the
//! marks say all of the window, a placement moved since the picture was
//! drawn, a dialog is up, what else the picture was drawn from changed (a
//! grab, a list open, the bar), the rects cover most of the window, or one
//! meets a band or a menu drawn over the picture.

use std::collections::HashMap;

use clausters_gui_draw::rect::Rect;
use clausters_gui_draw::theme::Theme;

use super::standing::Live;
use super::underlay::PxBox;
use super::{FrameInputs, Grab, OverKept, clear_color, lay_out, layout, rects, scroll};
use crate::host::timeline::{GroupKey, GroupTime, group_key};
use crate::host::widget::Widget;
use crate::host::widget::element::Read;

/// **What a picture was drawn from of the host's state, beside the tree**:
/// what a frame of parts compares with the picture it keeps. What a widget
/// reads of it, a change draws again where the widget is ([`Self::readers`]);
/// the rest is the window's, and a change of it draws a whole frame.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Seen {
    focused: Option<i32>,
    ring: Option<i32>,
    caret: bool,
    /// Each group's view, cursor, selection and extent: what its members
    /// draw in their pictures (the playhead is the live layer's).
    groups: HashMap<GroupKey, Looked>,
    /// The pointer, which the views under it read (a readout, a lit part).
    cursor: Option<(f64, f64)>,
    /// What the hand lights: the widget it is over and the part, a
    /// dialog's close mark, a section's fold mark, a carry's target.
    hover: [Option<i32>; 5],
    /// The rectangle a hand sweeps over a widget, which the frame draws.
    marquee: Option<(i32, Rect)>,
    /// What the status bar says, which is drawn in its band.
    said: Said,
    /// What no one widget reads: a change of it is a whole frame.
    rest: Rest,
}

/// **What a status bar says**: its last line, its progress, the reading a
/// host set on it and its sections.
#[derive(Clone, Debug, PartialEq)]
struct Said {
    line: Option<crate::host::status::Line>,
    progress: Option<(f32, String)>,
    reading: Option<String>,
    sections: Vec<(i32, crate::host::status::Section)>,
}

/// What a group's members draw of it in their pictures.
#[derive(Clone, Debug, PartialEq)]
struct Looked(GroupTime);

impl Looked {
    fn of(time: &GroupTime) -> Self {
        Self(GroupTime {
            playhead_at: None,
            playhead: None,
            ..*time
        })
    }

    /// **Whether its members draw it as they drew `was`**: the same but for
    /// the view, where a scroll moved the picture with it (`moved`), and for
    /// how long the axis runs past the end of what is shown before and now,
    /// which nothing draws (a box carried past the end lengthens it at every
    /// step).
    fn drawn_as(&self, was: &Self, moved: bool) -> bool {
        let (now, then) = (&self.0, &was.0);
        let nav = if moved { then.nav } else { now.nav };
        let shown = (now.nav.start + now.nav.len).max(then.nav.start + then.nav.len);
        let total = if shown <= now.total.min(then.total) {
            then.total
        } else {
            now.total
        };
        GroupTime { nav, total, ..*now } == *then
    }

    /// **What its members draw again of it against `was`**: nothing, only
    /// its marks (the selection, the position cursor, the loop), or more.
    fn change(&self, was: &Self, moved: bool) -> Change {
        if self.drawn_as(was, moved) {
            return Change::Same;
        }
        let then = &was.0;
        let marks_aside = Self(GroupTime {
            sel_start: then.sel_start,
            sel_len: then.sel_len,
            cursor: then.cursor,
            loop_start: then.loop_start,
            loop_len: then.loop_len,
            ..self.0
        });
        if marks_aside.drawn_as(was, moved) {
            Change::Marks
        } else {
            Change::Whole
        }
    }

    /// Its marks, `(selection, cursor)`, as a member reads them.
    fn marks(&self) -> (Option<(f64, f64)>, Option<f64>) {
        let frames = self.0.frames();
        (frames.selection(), frames.cursor())
    }
}

/// What a group's members draw again of a change of it ([`Looked::change`]).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Change {
    Same,
    Marks,
    Whole,
}

/// What is open over the window: lists, a tip, a card, a title of the
/// menu bar, a carry.
type Open = (
    Option<crate::host::popup::Stack>,
    Option<crate::host::popup::Tip>,
    Option<crate::host::popup::Card>,
    Option<crate::host::menubar::Title>,
    Option<crate::host::popup::Carried>,
);

#[derive(Clone, Debug, PartialEq)]
struct Rest {
    open: Open,
    selected: Option<crate::host::widget::element::Holding>,
    header: Option<crate::host::header::Place>,
    float: Option<Rect>,
    status_away: bool,
    entrance: bool,
    metrics: clausters_gui_draw::metrics::Metrics,
    theme: Theme,
    server_attached: bool,
    sample_rate: f64,
}

impl Seen {
    pub(super) fn of(inputs: &FrameInputs, theme: &Theme) -> Self {
        let popups = inputs.popups.cloned().unwrap_or_default();
        Self {
            focused: inputs.focused,
            ring: inputs.ring,
            caret: inputs.caret,
            groups: inputs
                .world
                .timelines
                .states
                .iter()
                .map(|(key, time)| (*key, Looked::of(time)))
                .collect(),
            cursor: inputs.world.cursor,
            hover: [
                popups.hover,
                popups.hover.filter(|_| popups.hover_part.is_some()),
                popups.close_hover,
                popups.fold_hover,
                popups.taking,
            ],
            marquee: match inputs.grab {
                Grab::Marquee(id, rect) => Some((id, rect)),
                _ => None,
            },
            said: Said {
                line: inputs.status.and_then(|s| s.last()).cloned(),
                progress: inputs.status_progress.clone(),
                reading: inputs.status_reading.clone(),
                sections: inputs.status_sections.clone(),
            },
            rest: Rest {
                open: (
                    popups.stack,
                    popups.tip,
                    popups.card,
                    popups.bar_hover,
                    popups.carried,
                ),
                selected: inputs.selected,
                header: inputs.header,
                float: inputs.float,
                status_away: inputs.status_away,
                entrance: inputs.entrance.is_some(),
                metrics: *inputs.metrics,
                theme: theme.clone(),
                server_attached: inputs.world.server_attached,
                sample_rate: inputs.world.sample_rate,
            },
        }
    }

    /// **Where what changed since `before` is read**: the widgets of
    /// `placed` that read it (the focus's and the ring's before and now, the
    /// focused one when its caret blinked, what the hand lit and lights, the
    /// widget a sweep is over) and the rects it is drawn in beside them (the
    /// status bar's band, `bar`, when what it says changed). A view on a
    /// group whose marks moved and one under a pointer that moved say where
    /// the change reaches them ([`super::reached_at`]), and are drawn whole
    /// where they cannot say or the group changed more than its marks.
    fn readers(
        &self,
        before: &Self,
        placed: &[layout::Placed],
        inputs: &FrameInputs,
        bar: Option<Rect>,
        moved: &[GroupKey],
        held: &[i32],
    ) -> (Vec<i32>, Vec<Rect>) {
        let marked: Vec<i32> = inputs
            .damage
            .map(|d| d.widgets().iter().chain(d.held()).copied().collect())
            .unwrap_or_default();
        let mut out = Vec::new();
        if self.focused != before.focused || self.ring != before.ring {
            out.extend(
                [self.focused, before.focused, self.ring, before.ring]
                    .into_iter()
                    .flatten(),
            );
        }
        if self.caret != before.caret {
            out.extend(self.focused);
        }
        for (now, was) in self.hover.iter().zip(&before.hover) {
            if now != was {
                out.extend([*now, *was].into_iter().flatten());
            }
        }
        if self.marquee != before.marquee {
            out.extend(
                [self.marquee, before.marquee]
                    .into_iter()
                    .flatten()
                    .map(|(id, _)| id),
            );
        }
        let mut rects: Vec<Rect> = bar
            .filter(|_| self.said != before.said)
            .into_iter()
            .collect();
        // a view a scroll moves is drawn by moving the picture: what else
        // of its group changed is what its members read again
        let change = |key: &GroupKey| match (self.groups.get(key), before.groups.get(key)) {
            (Some(now), Some(was)) => now.change(was, moved.contains(key)),
            (None, None) => Change::Same,
            _ => Change::Whole,
        };
        let pointed = |p: &layout::Placed| {
            [self.cursor, before.cursor]
                .into_iter()
                .flatten()
                .any(|(x, y)| {
                    p.rect.contains(x, y) && p.clip.is_none_or(|clip| clip.contains(x, y))
                })
        };
        let pointer_moved = self.cursor != before.cursor;
        for p in placed {
            let Some(id) = p.widget.id else {
                continue;
            };
            // **An overview reads the view it names**: its window, moved by a
            // scroll too, whose rectangle is on it, and what it holds
            if let Some(shows) = p.widget.kind.as_element().and_then(|el| el.overviews()) {
                let view = placed.iter().position(|q| q.widget.id == Some(shows));
                let of_view = |q: &layout::Placed| q.widget.id.is_some_and(|q| marked.contains(&q));
                let held = view.is_some_and(|v| {
                    of_view(&placed[v]) || placed.iter().any(|q| q.parent == Some(v) && of_view(q))
                });
                let key = view
                    .and_then(|v| placed[v].widget.kind.editor())
                    .map(|e| group_key(shows, e.link));
                let window = |seen: &Self| {
                    let group = seen.groups.get(key.as_ref()?)?;
                    Some((group.0.nav, group.0.total))
                };
                if held || window(self) != window(before) {
                    out.push(id);
                }
                continue;
            }
            let editor = p.widget.kind.editor();
            let key = editor.map(|e| group_key(id, e.link));
            let group = key.as_ref().map_or(Change::Same, change);
            // one under the pointer that moved reads it (for a readout, for
            // what it lights) but for one a hand holds, whose step the
            // pointer moved, and which says what of it the step changes
            // (`Element::in_hand`)
            let pointer = pointer_moved
                && !held.contains(&id)
                && (editor.is_some() || p.widget.kind.as_element().is_some())
                && pointed(p);
            match group {
                Change::Whole => out.push(id),
                Change::Same if !pointer => {}
                _ => {
                    let marks = key
                        .and_then(|k| before.groups.get(&k))
                        .map(Looked::marks)
                        .unwrap_or_default();
                    let was = Read {
                        pointer: if pointer { before.cursor } else { self.cursor },
                        sel: marks.0,
                        cursor: marks.1,
                    };
                    match super::reached_at(p, inputs, &was) {
                        Some(reached) => rects.extend(
                            reached
                                .into_iter()
                                .map(|r| p.clip.map_or(r, |c| c.intersect(r))),
                        ),
                        None => out.push(id),
                    }
                }
            }
        }
        (out, rects)
    }

    /// Whether what no one widget reads is as it was `before`.
    fn rest_as(&self, before: &Self) -> bool {
        self.rest == before.rest
    }
}

/// **A frame of parts**, the live layers to draw over the picture it drew
/// into, or `None`, having changed nothing, where it has to be a whole one.
pub(super) fn parts(
    over: OverKept<'_>,
    tree: &Widget,
    inputs: &FrameInputs,
    theme: &Theme,
) -> Option<Live> {
    let kept = &over.batches.kept;
    if kept.inside.is_some() || kept.dialog.is_some() {
        return None;
    }
    let fb = (over.gpu.config.width.max(1), over.gpu.config.height.max(1));
    let started = web_time::Instant::now();
    let laid = lay_out(tree, inputs, fb);
    let layout = laid.layout;
    // a widget placed elsewhere since the picture was drawn moved what is
    // around it too: a whole frame's
    if laid.placements() != kept.layout {
        return None;
    }
    let Changed { rects, seen, held } = changed(kept, &laid, inputs, theme, &[], &[])?;
    let area: u64 = rects
        .iter()
        .map(|b| u64::from(b[2]) * u64::from(b[3]))
        .sum();
    if area * 2 > u64::from(fb.0) * u64::from(fb.1) || rects.len() > rects::MAX_RECTS {
        return None;
    }
    // the bands and the menus are in the picture, over what changed
    if rects.iter().any(|b| scroll::meets_over(b, &kept.over)) {
        return None;
    }
    let limit = over.gpu.device.limits().max_texture_dimension_2d;
    let prepared = if rects.is_empty() {
        None
    } else {
        Some(rects::prepare(
            &laid,
            tree,
            inputs,
            theme,
            over.waveforms,
            over.spectrograms,
            &rects,
            limit,
        )?)
    };
    let live = over.live(&laid, &over.batches.kept.places, tree, inputs, theme)?;
    over.batches.cost.layout = layout;
    over.batches.cost.build = started.elapsed().saturating_sub(layout);
    let uploading = web_time::Instant::now();
    if let Some(prepared) = &prepared {
        let clear = over
            .batches
            .kept
            .clear
            .unwrap_or_else(|| clear_color(theme));
        let encoder = over
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("gui parts"),
            });
        let (uploaded, recorded) = rects::draw(
            over.gpu,
            over.renderers,
            &mut over.batches.underlay,
            &over.batches.base,
            over.spectrograms,
            over.canvases,
            inputs,
            prepared,
            clear,
            rects::Into::Held,
            encoder,
            true,
        );
        over.batches.recorded = recorded;
        over.batches.cost.uploaded = uploaded as u64;
        // a target that showed the picture before is out of date in the rects
        over.batches.underlay.drew_picture();
    }
    over.batches.cost.upload = uploading.elapsed();
    over.batches.kept.behind = true;
    over.batches.kept.seen = Some(seen);
    over.batches.kept.held = held;
    #[cfg(test)]
    {
        over.batches.kept.drew = rects
            .iter()
            .map(|b| u64::from(b[2]) * u64::from(b[3]))
            .sum();
    }
    Some(live)
}

/// **What changed of the picture kept, as rects of it to draw again**, the
/// host's state it was drawn from now, and where what each element's hand
/// holds is now; `None` where the frame has to be a whole one.
pub(super) struct Changed {
    pub(super) rects: Vec<PxBox>,
    pub(super) seen: Seen,
    pub(super) held: Vec<(i32, Vec<Rect>)>,
}

/// **What changed since the picture in `kept` was drawn**, laid out as
/// `laid`: the widgets the doors marked, the readers of the host's state
/// that changed ([`Seen::readers`]) and, for a widget a hand's step marked
/// held, where what it holds was and is ([`super::in_hand_of`]). A scroll
/// frame names the groups whose view it moved (`moved`), which it draws by
/// moving the picture, and the rects it moved (`shifts`), which carry what
/// a hand held with them. `None` where the frame has to be a whole one:
/// the marks say all of the window, or what no one widget reads changed.
pub(super) fn changed(
    kept: &super::Kept,
    laid: &super::Laid<'_>,
    inputs: &FrameInputs,
    theme: &Theme,
    moved: &[GroupKey],
    shifts: &[scroll::Shift],
) -> Option<Changed> {
    if inputs.damage.is_some_and(|d| d.is_whole()) {
        return None;
    }
    let seen = Seen::of(inputs, theme);
    let before = kept.seen.as_ref()?;
    if !seen.rest_as(before) {
        return None;
    }
    let mut ids: Vec<i32> = inputs
        .damage
        .map(|d| d.widgets().to_vec())
        .unwrap_or_default();
    let held_marks = inputs.damage.map_or(&[][..], |d| d.held());
    let (readers, mut around) =
        seen.readers(before, &laid.placed, inputs, laid.bar, moved, held_marks);
    ids.extend(readers);
    // what a hand holds, where it was in the picture (moved with it by a
    // scroll) and where it is now; a widget that says nothing is drawn whole
    let was = |id: i32| {
        kept.held
            .iter()
            .find(|(h, _)| *h == id)
            .map_or(&[][..], |(_, rects)| rects.as_slice())
    };
    for &id in held_marks {
        let now = super::in_hand_of(&laid.placed, inputs, id);
        let was = was(id);
        if now.is_empty() && was.is_empty() {
            ids.push(id);
            continue;
        }
        around.extend(now);
        for &r in was {
            around.push(r);
            around.extend(shifts.iter().filter_map(|s| s.carries(r)));
        }
    }
    // what was added to one, where it was; a widget that cannot say is drawn
    // whole
    for &id in inputs.damage.map_or(&[][..], |d| d.grown()) {
        if ids.contains(&id) {
            continue;
        }
        match super::grown_of(&laid.placed, inputs, id) {
            Some(rects) => around.extend(rects),
            None => ids.push(id),
        }
    }
    let held = super::in_hand_all(&laid.placed, inputs);
    // **the bar says what is under the pointer**, which whatever else the
    // frame draws may change: an element's state, the pointer, the view
    if let Some(bar) = laid.bar
        && !(ids.is_empty()
            && around.is_empty()
            && moved.is_empty()
            && seen.cursor == before.cursor)
    {
        around.push(bar);
    }
    let fb = (laid.window.w as u32, laid.window.h as u32);
    let pad = fringe(inputs);
    Some(Changed {
        rects: rects_of(&laid.placed, &ids, &around, pad, fb),
        seen,
        held,
    })
}

/// Device pixels a widget's rect is drawn again past, for its antialiased
/// fringe, beside its focus ring.
const PAD: f32 = 2.0;

/// **How far past its rect a widget draws**: its focus ring and its
/// antialiased fringe, which a control's shadow lies within. What a frame
/// of parts draws again of a widget that changed, and what a rect of the
/// window asks of one ([`draws_in`]).
fn fringe(inputs: &FrameInputs) -> f32 {
    inputs.metrics.focus_ring + PAD
}

/// **Whether the widget placed at `p` draws anything in `rect`**: in its
/// own rect grown by its [`fringe`], or in the header's slot when the
/// window's header is its strip. A rect of the window drawn again asks
/// nothing of one that does not ([`super::picture_of`]).
pub(super) fn draws_in(p: &layout::Placed<'_>, inputs: &FrameInputs, rect: Rect) -> bool {
    let pad = fringe(inputs);
    let meets = |r: Rect| {
        r.x - pad < rect.x + rect.w
            && rect.x < r.x + r.w + pad
            && r.y - pad < rect.y + rect.h
            && rect.y < r.y + r.h + pad
    };
    let header = inputs
        .header
        .filter(|h| p.widget.id == Some(h.id))
        .map(|h| h.slot);
    meets(p.rect) || header.is_some_and(meets)
}

/// **Where the widgets `ids` are drawn**, each where it is placed and cut by
/// its clip, and the rects `around` them, padded by `pad`, joined and in
/// whole pixels.
fn rects_of(
    placed: &[layout::Placed],
    ids: &[i32],
    around: &[Rect],
    pad: f32,
    fb: (u32, u32),
) -> Vec<PxBox> {
    let rects = placed
        .iter()
        .filter(|p| p.widget.id.is_some_and(|id| ids.contains(&id)))
        .map(|p| p.clip.map_or(p.rect, |c| c.intersect(p.rect)))
        .chain(around.iter().copied())
        .filter(|r| r.w > 0.0 && r.h > 0.0)
        .map(|r| [r.x - pad, r.y - pad, r.x + r.w + pad, r.y + r.h + pad])
        .collect();
    scroll::pixel_boxes(rects, fb)
}
