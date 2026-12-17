//! **A frame of parts**: the rects of the widgets that changed drawn again
//! over the picture the window kept, and the live layers over that.
//!
//! What changed is what the host's doors marked ([`super::super::damage`])
//! and what reads the host's state that changed since the picture was drawn
//! ([`Seen`]): the widgets the focus left and reached, the focused one when
//! its caret blinked, and the members of a group whose view, cursor or
//! selection moved. Each is drawn again where it is placed, clipped and
//! padded for the focus ring and the antialiasing's fringe, by every widget
//! that reaches the rect ([`super::rects`]), so the picture that comes of it
//! is the whole frame's.
//!
//! **A whole frame instead**, with nothing changed on the card, where the
//! marks say all of the window, a placement moved since the picture was
//! drawn, a dialog is up, what else the picture was drawn from changed (a
//! grab, a list open, the bar), the rects cover most of the window, or one
//! meets a band or a menu drawn over the picture.

use std::collections::HashMap;

use clausters_gui_draw::paint::Mesh;
use clausters_gui_draw::rect::Rect;
use clausters_gui_draw::theme::Theme;

use super::underlay::{self, PxBox};
use super::{
    FrameInputs, Grab, OverKept, clear_color, lay_out, layout, live_over_kept, rects, scroll,
};
use crate::host::timeline::{GroupKey, GroupTime, group_key};
use crate::host::widget::Widget;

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
    said: (
        Option<crate::host::status::Line>,
        Option<(f32, String)>,
        Option<String>,
    ),
    /// What no one widget reads: a change of it is a whole frame.
    rest: Rest,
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
    selected: Option<bool>,
    header: Option<crate::host::header::Place>,
    float: Option<Rect>,
    status_away: bool,
    status_sections: usize,
    entrance: bool,
    metrics: clausters_gui_draw::metrics::Metrics,
    theme: Theme,
    server_attached: bool,
    sample_rate: f64,
    totals: HashMap<i32, usize>,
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
            said: (
                inputs.status.and_then(|s| s.last()).cloned(),
                inputs.status_progress.clone(),
                inputs.status_reading.clone(),
            ),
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
                status_sections: inputs.status_sections.len(),
                entrance: inputs.entrance.is_some(),
                metrics: *inputs.metrics,
                theme: theme.clone(),
                server_attached: inputs.world.server_attached,
                sample_rate: inputs.world.sample_rate,
                totals: inputs.world.timelines.totals.clone(),
            },
        }
    }

    /// **Where what changed since `before` is read**: the widgets of
    /// `placed` that read it (the focus's and the ring's before and now, the
    /// focused one when its caret blinked, the members of a group that
    /// moved, what the hand lit and lights, the views under the pointer
    /// before and now, the widget a sweep is over) and the rects it is drawn
    /// in beside them (the status bar's band, `bar`, when what it says
    /// changed).
    fn readers(
        &self,
        before: &Self,
        placed: &[layout::Placed],
        bar: Option<Rect>,
    ) -> (Vec<i32>, Vec<Rect>) {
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
        let moved = |key: &GroupKey| self.groups.get(key) != before.groups.get(key);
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
            let editor = p.widget.kind.editor();
            // a view on a group that moved, and one under the pointer that moved
            // (an element reads it for its readout and what it lights)
            if editor.is_some_and(|e| moved(&group_key(id, e.link)))
                || (pointer_moved
                    && (editor.is_some() || p.widget.kind.as_element().is_some())
                    && pointed(p))
            {
                out.push(id);
            }
        }
        let rects = bar
            .filter(|_| self.said != before.said)
            .into_iter()
            .collect();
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
) -> Option<Mesh> {
    let kept = &over.batches.kept;
    if kept.inside.is_some() || kept.dialog.is_some() {
        return None;
    }
    if inputs.damage.is_some_and(|d| d.is_whole()) {
        return None;
    }
    let seen = Seen::of(inputs, theme);
    let before = kept.seen.as_ref()?;
    if !seen.rest_as(before) {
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
    let mut ids: Vec<i32> = inputs
        .damage
        .map(|d| d.widgets().to_vec())
        .unwrap_or_default();
    let (readers, around) = seen.readers(before, &laid.placed, laid.bar);
    ids.extend(readers);
    let pad = inputs.metrics.focus_ring + PAD;
    let rects = rects_of(&laid.placed, &ids, &around, pad, fb);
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
    let live = live_over_kept(
        over.batches,
        &over.batches.kept.places,
        over.waveforms,
        over.spectrograms,
        tree,
        inputs,
        theme,
    )?;
    // the frame after this one draws the live layers in boxes over the
    // picture, never the over.batches, which are behind it
    underlay::plan(&live, &over.batches.kept.over, fb)?;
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
        let uploaded = rects::draw(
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
        );
        over.batches.cost.uploaded = uploaded as u64;
        // a target that showed the picture before is out of date in the rects
        over.batches.underlay.drew_picture();
    }
    over.batches.cost.upload = uploading.elapsed();
    over.batches.kept.behind = true;
    over.batches.kept.seen = Some(seen);
    Some(live)
}

/// Device pixels a widget's rect is drawn again past, for its antialiased
/// fringe, beside its focus ring.
const PAD: f32 = 2.0;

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
